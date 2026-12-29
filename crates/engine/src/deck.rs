//! Turns the parts of a song into sound for the speakers.

use crate::{
    parts::{self, FRAME, Format, Frame},
    resample::Resampler,
    source::{Piece, Source},
    youtube::Failure,
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{sync::Arc, vec};
use symphonia_codec_aac::AacDecoder;
use symphonia_core::{
    audio::layouts,
    codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions, well_known::CODEC_ID_AAC},
    packet::PacketRef,
    units::{Duration, Timestamp},
};

/// How many seconds of sound are ready at any time.
const RESERVE: usize = 2;

/// A song, from a certain moment on.
pub struct Deck {
    source: Arc<Source>,
    /// The moment in the song that the first sound belongs to.
    start: f64,
    has_started: bool,
    rate: u32,
    out: Producer<f32>,
    /// The part after the current one.
    next: usize,
    part: Arc<[u8]>,
    frames: vec::IntoIter<Frame>,
    decoder: Option<Decoder>,
    /// A frame only sounds right after the one before it. That one has to be
    /// decoded as well, but nobody should hear it.
    skips_frame: bool,
}

struct Decoder {
    format: Format,
    decoder: AacDecoder,
    /// Not needed if the speakers run at the song's own rate.
    resampler: Option<Resampler>,
    sound: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    /// There is enough sound for now.
    Full,
    Loading,
    /// The rest of the song is on its way to the speakers.
    End,
    Failed(Failure),
}

impl Deck {
    /// Returns the deck, and where its sound comes out.
    pub fn new(source: Arc<Source>, start: f64, rate: u32) -> (Self, Consumer<f32>) {
        let (out, sound) = RingBuffer::new(RESERVE * rate as usize * 2);
        let (next, _) = source.find(start);
        let deck = Self {
            source,
            start,
            has_started: false,
            rate,
            out,
            next,
            part: Arc::new([]),
            frames: Vec::new().into_iter(),
            decoder: None,
            skips_frame: false,
        };
        (deck, sound)
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn start(&self) -> f64 {
        self.start
    }

    pub fn has_started(&self) -> bool {
        self.has_started
    }

    /// How many seconds of sound the speakers still have.
    pub fn left(&self) -> f64 {
        (self.out.buffer().capacity() - self.out.slots()) as f64 / 2.0 / f64::from(self.rate)
    }

    /// Decodes until there is enough sound. Never waits for anything.
    pub fn fill(&mut self) -> Fill {
        // Even the slowest rate gets a frame into this.
        while self.out.slots() > self.rate as usize / 3 {
            if let Some(frame) = self.frames.next() {
                self.play(&frame);
                continue;
            }
            match self.source.piece(self.next) {
                Piece::Ready(part) => self.open(part),
                Piece::Loading => return Fill::Loading,
                Piece::End => return Fill::End,
                Piece::Failed(failure) => return Fill::Failed(failure),
            }
        }
        Fill::Full
    }

    fn open(&mut self, part: Arc<[u8]>) {
        let mut frames = parts::frames(&part, self.source.format);
        if let (false, Some(first)) = (self.has_started, frames.first()) {
            let length = FRAME as f64 / f64::from(first.format.rate);
            let (_, start) = self.source.find(self.start);
            let at = ((self.start - start) / length).max(0.0) as usize;
            if (self.next, at) == (0, 0) {
                self.start = 0.0;
            } else {
                let at = at.clamp(1, frames.len());
                self.start = start + at as f64 * length;
                self.skips_frame = true;
                frames.drain(..at - 1);
            }
            self.has_started = true;
        }
        (self.part, self.frames) = (part, frames.into_iter());
        self.next += 1;
    }

    fn play(&mut self, frame: &Frame) {
        if self.decoder.as_ref().is_none_or(|decoder| decoder.format != frame.format) {
            self.decoder = Decoder::new(frame.format, self.rate);
        }
        let Some(decoder) = &mut self.decoder else { return };
        let is_skipped = std::mem::take(&mut self.skips_frame);
        decoder.decode(&self.part[frame.data.clone()], is_skipped, |sound| {
            let _ = self.out.push_entire_slice(&sound);
        });
    }
}

impl Decoder {
    fn new(format: Format, rate: u32) -> Option<Self> {
        let layout = if format.channels == 1 { layouts::CHANNEL_LAYOUT_MONO } else { layouts::CHANNEL_LAYOUT_STEREO };
        let mut parameters = AudioCodecParameters::new();
        parameters.for_codec(CODEC_ID_AAC).with_sample_rate(format.rate).with_channels(layout);
        let decoder = AacDecoder::try_new(&parameters, &AudioDecoderOptions::default());
        let decoder = decoder.inspect_err(|error| eprintln!("cannot play {format:?}: {error}")).ok()?;
        let resampler = (format.rate != rate).then(|| Resampler::new(format.rate, rate));
        Some(Self { format, decoder, resampler, sound: Vec::new() })
    }

    fn decode(&mut self, data: &[u8], is_skipped: bool, out: impl FnMut([f32; 2])) {
        let packet = PacketRef::new(0, Timestamp::new(0), Duration::new(FRAME as u64), data);
        let channels = usize::from(self.format.channels);
        match self.decoder.decode_ref(&packet) {
            Ok(sound) => sound.copy_to_vec_interleaved(&mut self.sound),
            // Silence keeps everything after it at its place.
            Err(_) => self.sound = vec![0.0; FRAME * channels],
        }
        if is_skipped {
            return;
        }
        let sound = self.sound.chunks_exact(channels).map(|moment| [moment[0], moment[channels - 1]]);
        match &mut self.resampler {
            Some(resampler) => resampler.convert(sound, out),
            None => sound.for_each(out),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{parts::tests::frame, source::tests::Shelf};
    use std::{sync::mpsc::channel, time};

    /// How many frames 5 seconds have.
    pub const FRAMES: usize = 215;

    /// Parts of 5 seconds, without a sound.
    pub fn silence(parts: usize) -> Vec<Vec<u8>> {
        // The shortest frame in stereo that there is.
        let part = frame(&[0x21, 0x00, 0x49, 0x90, 0x02, 0x19, 0x00, 0x23, 0x80]).repeat(FRAMES);
        vec![part; parts]
    }

    fn fill(deck: &mut Deck, sound: &mut Consumer<f32>) -> usize {
        let mut count = 0;
        let limit = time::Instant::now() + time::Duration::from_secs(5);
        loop {
            let result = deck.fill();
            while sound.pop().is_ok() {
                count += 1;
            }
            match result {
                Fill::End => return count,
                Fill::Failed(failure) => panic!("{failure}"),
                Fill::Full => {}
                Fill::Loading => std::thread::sleep(time::Duration::from_millis(1)),
            }
            assert!(time::Instant::now() < limit);
        }
    }

    #[test]
    fn a_song_comes_out_whole() {
        for (rate, expected) in [(44_100, 3 * FRAMES * FRAME * 2), (48_000, 3 * FRAMES * FRAME * 2 * 160 / 147)] {
            let source = Source::open(Shelf::new(silence(3)), "x", || {}).unwrap();
            let (mut deck, mut sound) = Deck::new(Arc::new(source), 0.0, rate);
            assert!(fill(&mut deck, &mut sound).abs_diff(expected) < 100);
            assert_eq!((deck.start(), deck.left()), (0.0, 0.0));
        }
    }

    #[test]
    fn a_jump_lands_on_the_right_frame() {
        let length = FRAME as f64 / 44_100.0;
        for (start, exact, frames) in [
            (7.0, 5.0 + 86.0 * length, FRAMES - 86 + FRAMES),
            (5.0, 5.0 + length, 2 * FRAMES - 1),
            (99.0, 10.0 + FRAMES as f64 * length, 0),
        ] {
            let source = Source::open(Shelf::new(silence(3)), "x", || {}).unwrap();
            let (mut deck, mut sound) = Deck::new(Arc::new(source), start, 44_100);
            assert_eq!(fill(&mut deck, &mut sound), frames * FRAME * 2, "from {start}");
            assert!((deck.start() - exact).abs() < 1e-9, "from {start}");
        }
    }

    #[test]
    fn no_more_is_decoded_than_needed() {
        let (send, receive) = channel();
        let source = Source::open(Shelf::new(silence(10)), "x", move || send.send(()).unwrap_or_default()).unwrap();
        let (mut deck, _sound) = Deck::new(Arc::new(source), 0.0, 44_100);
        receive.recv().unwrap();
        assert_eq!(deck.fill(), Fill::Full);
        assert!((1.5..2.0).contains(&deck.left()), "{}", deck.left());
        assert!(deck.has_started());
    }

    #[test]
    fn damaged_parts_do_not_stop_the_song() {
        let mut parts = silence(3);
        parts[1] = b"<html>".to_vec();
        parts[2] = [frame(&[0xff; 40]), parts[2].clone()].concat();
        let source = Source::open(Shelf::new(parts), "x", || {}).unwrap();
        let (mut deck, mut sound) = Deck::new(Arc::new(source), 0.0, 44_100);
        assert_eq!(fill(&mut deck, &mut sound), (2 * FRAMES + 1) * FRAME * 2);
    }
}
