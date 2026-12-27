//! Measures how loud the music is, for the level meter on the deck.
//!
//! It listens to a copy of what the page plays. It never changes or stores it.

use crate::{dom, levels::bands, music};
use wasm_bindgen::JsCast;
use web_sys::{
    AnalyserNode, AudioContext, HtmlMediaElement, MediaStream, MediaStreamAudioSourceNode, MediaStreamTrack,
    MediaStreamTrackState,
};

#[derive(Default)]
pub struct Meter {
    source: Option<Source>,
    was_silent: bool,
}

struct Source {
    context: AudioContext,
    analyser: AnalyserNode,
    media: HtmlMediaElement,
    stream: MediaStream,
    /// The page adds an audio track for every song and advert.
    tracks: Vec<(MediaStreamTrack, MediaStreamAudioSourceNode)>,
}

impl Meter {
    /// The level of each band from 0 to 100, or `None` while nothing changes.
    pub fn read(&mut self) -> Option<Vec<u8>> {
        let media = music::media()?;
        if self.source.as_ref().is_none_or(|source| source.media != media) {
            self.source = Source::new(media);
        }
        let levels = self.source.as_mut()?.levels();
        let is_silent = levels.iter().all(|level| *level == 0);
        let is_news = !(is_silent && self.was_silent);
        self.was_silent = is_silent;
        is_news.then_some(levels)
    }
}

impl Source {
    fn new(media: HtmlMediaElement) -> Option<Self> {
        let stream = dom::call(&media, "captureStream", &[])?.dyn_into().ok()?;
        let context = AudioContext::new().ok()?;
        let analyser = context.create_analyser().ok()?;
        analyser.set_fft_size(2048);
        analyser.set_smoothing_time_constant(0.6);
        analyser.set_min_decibels(-78.0);
        analyser.set_max_decibels(-18.0);
        Some(Self { context, analyser, media, stream, tracks: Vec::new() })
    }

    fn levels(&mut self) -> Vec<u8> {
        self.follow_tracks();
        let mut bins = vec![0; self.analyser.frequency_bin_count() as usize];
        self.analyser.get_byte_frequency_data(&mut bins);
        bands(&bins, self.context.sample_rate())
    }

    fn follow_tracks(&mut self) {
        let is_live = |track: &MediaStreamTrack| track.ready_state() == MediaStreamTrackState::Live;
        self.tracks.retain(|(track, node)| {
            let keep = is_live(track);
            if !keep {
                let _ = node.disconnect();
            }
            keep
        });
        for track in self.stream.get_audio_tracks().iter().filter_map(|track| track.dyn_into::<MediaStreamTrack>().ok())
        {
            if !is_live(&track) || self.tracks.iter().any(|(known, _)| *known == track) {
                continue;
            }
            let Ok(alone) = MediaStream::new() else { continue };
            alone.add_track(&track);
            if let Ok(node) = self.context.create_media_stream_source(&alone) {
                let _ = node.connect_with_audio_node(&self.analyser);
                self.tracks.push((track, node));
            }
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.context.close();
    }
}
