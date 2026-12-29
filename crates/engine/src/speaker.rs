//! Hands the sound to the system.

use crate::{meter::WINDOW, youtube::lock};
use cpal::{
    BufferSize, ErrorKind, FromSample, OutputCallbackInfo, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::Consumer;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// Changes in volume take this many seconds, because sudden ones click.
const FADE: f32 = 0.012;

/// What the player needs from the speakers. Tests have their own.
pub trait Speaker: Send {
    /// How many moments of sound per second they want.
    fn rate(&self) -> u32;
    /// Plays something else from now on, once [`Self::play`] is called.
    fn load(&mut self, sound: Option<Consumer<f32>>, gain: f32);
    fn play(&mut self) -> Result<(), String>;
    fn pause(&mut self);
    /// From 0 to 1.
    fn set_volume(&mut self, volume: f32);
    /// How many seconds of what was loaded last could be heard so far.
    fn heard(&self) -> f64;
    /// The latest sound, before the volume changes it.
    fn look(&self, sound: &mut [f32; WINDOW]);
}

/// Where a [`Mixer`] sends the sound. While it is paused, it asks for none.
pub trait Output: Send {
    fn play(&self) -> Result<(), String>;
    fn pause(&self) -> Result<(), String>;
}

pub struct System {
    output: Box<dyn Output>,
    rate: u32,
    shared: Arc<Shared>,
    is_running: bool,
}

/// What both the player and the system's own thread use. That one must never wait.
pub struct Shared {
    voice: Mutex<Option<Voice>>,
    is_open: AtomicBool,
    is_quiet: AtomicBool,
    volume: AtomicU32,
    /// Counts the moments of the voice that were handed out.
    played: AtomicU64,
    /// How many microseconds later they can be heard.
    pub delay: AtomicU64,
    latest: Vec<AtomicU32>,
    latest_at: AtomicUsize,
}

struct Voice {
    sound: Consumer<f32>,
    gain: f32,
}

impl System {
    /// Opens the speakers that the system uses. `lost` is called when they are gone.
    pub fn open(is_muted: bool, lost: impl Fn() + Clone + Send + 'static) -> Result<Self, String> {
        let shared = Arc::new(Shared::new());
        #[cfg(target_os = "linux")]
        match crate::pulse::open(shared.clone(), is_muted, lost.clone()) {
            Ok((output, rate)) => return Ok(Self { output: Box::new(output), rate, shared, is_running: false }),
            Err(error) => eprintln!("no PulseAudio or PipeWire, only ALSA: {error}"),
        }
        let device = cpal::default_host().default_output_device().ok_or("this computer has no sound output")?;
        let problem = |error: cpal::Error| format!("the sound output does not work: {error}");
        let choice = device.default_output_config().map_err(problem)?;
        let config = StreamConfig {
            channels: choice.channels(),
            sample_rate: choice.sample_rate(),
            buffer_size: BufferSize::Default,
        };
        let mixer = Mixer::new(shared.clone(), config.sample_rate, usize::from(config.channels), is_muted);
        let mut lost = Some(lost);
        let failed = move |error: cpal::Error| match error.kind() {
            // The system has taken care of these.
            ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {}
            _ => {
                // Some systems repeat it until the output is closed.
                if let Some(lost) = lost.take() {
                    eprintln!("the sound output stopped: {error}");
                    lost();
                }
            }
        };
        let output = match choice.sample_format() {
            SampleFormat::F32 => mixer.start::<f32>(&device, config, failed),
            SampleFormat::I16 => mixer.start::<i16>(&device, config, failed),
            SampleFormat::I32 => mixer.start::<i32>(&device, config, failed),
            SampleFormat::U8 => mixer.start::<u8>(&device, config, failed),
            other => return Err(format!("the sound output wants an unusual format, {other}")),
        };
        let output = Box::new(output.map_err(problem)?);
        Ok(Self { output, rate: config.sample_rate, shared, is_running: false })
    }

    /// Fades out, so that whatever comes next does not click.
    fn hush(&self) {
        self.shared.is_quiet.store(false, Relaxed);
        self.shared.is_open.store(false, Relaxed);
        let limit = Instant::now() + Duration::from_millis(60);
        while self.is_running && !self.shared.is_quiet.load(Relaxed) && Instant::now() < limit {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Speaker for System {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn load(&mut self, sound: Option<Consumer<f32>>, gain: f32) {
        self.hush();
        let mut voice = lock(&self.shared.voice);
        *voice = sound.map(|sound| Voice { sound, gain });
        self.shared.played.store(0, Relaxed);
    }

    fn play(&mut self) -> Result<(), String> {
        self.shared.is_open.store(true, Relaxed);
        if !self.is_running {
            self.output.play().map_err(|error| format!("the sound output does not start: {error}"))?;
            self.is_running = true;
        }
        Ok(())
    }

    fn pause(&mut self) {
        self.hush();
        // Speakers that can't pause get silence.
        self.is_running = self.is_running && self.output.pause().is_err();
    }

    fn set_volume(&mut self, volume: f32) {
        self.shared.volume.store(volume.to_bits(), Relaxed);
    }

    fn heard(&self) -> f64 {
        let played = self.shared.played.load(Relaxed) as f64 / f64::from(self.rate);
        (played - self.shared.delay.load(Relaxed) as f64 / 1e6).max(0.0)
    }

    fn look(&self, sound: &mut [f32; WINDOW]) {
        self.shared.look(sound);
    }
}

impl Output for Stream {
    fn play(&self) -> Result<(), String> {
        StreamTrait::play(self).map_err(|error| error.to_string())
    }

    fn pause(&self) -> Result<(), String> {
        StreamTrait::pause(self).map_err(|error| error.to_string())
    }
}

impl Shared {
    fn new() -> Self {
        Self {
            voice: Mutex::new(None),
            is_open: AtomicBool::new(false),
            is_quiet: AtomicBool::new(true),
            volume: AtomicU32::new(1f32.to_bits()),
            played: AtomicU64::new(0),
            delay: AtomicU64::new(0),
            latest: (0..WINDOW).map(|_| AtomicU32::new(0)).collect(),
            latest_at: AtomicUsize::new(0),
        }
    }

    fn look(&self, sound: &mut [f32; WINDOW]) {
        let first = self.latest_at.load(Relaxed);
        for (at, sound) in sound.iter_mut().enumerate() {
            *sound = f32::from_bits(self.latest[(first + at) % WINDOW].load(Relaxed));
        }
    }
}

/// Runs on the system's own thread.
pub struct Mixer {
    shared: Arc<Shared>,
    channels: usize,
    is_muted: bool,
    /// How far a fade gets from one moment to the next.
    step: f32,
    fade: f32,
    volume: f32,
}

impl Mixer {
    pub fn new(shared: Arc<Shared>, rate: u32, channels: usize, is_muted: bool) -> Self {
        Self { shared, channels, is_muted, step: 1.0 / (FADE * rate as f32), fade: 0.0, volume: 0.0 }
    }

    fn start<T: SizedSample + FromSample<f32>>(
        mut self,
        device: &cpal::Device,
        config: StreamConfig,
        failed: impl FnMut(cpal::Error) + Send + 'static,
    ) -> Result<Stream, cpal::Error> {
        let fill = move |out: &mut [T], info: &OutputCallbackInfo| {
            let time = info.timestamp();
            let delay = time.playback.saturating_duration_since(time.callback);
            self.shared.delay.store(delay.as_micros() as u64, Relaxed);
            self.fill(out);
        };
        device.build_output_stream(config, fill, failed, Some(Duration::from_secs(5)))
    }

    pub fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T]) {
        let shared = self.shared.clone();
        // The player is just putting something else in.
        let mut voice = shared.voice.try_lock().ok();
        let mut voice = voice.as_mut().and_then(|voice| voice.as_mut());
        let volume = if self.is_muted { 0.0 } else { f32::from_bits(shared.volume.load(Relaxed)) };
        let fade = if shared.is_open.load(Relaxed) { 1.0 } else { 0.0 };
        let mut latest_at = shared.latest_at.load(Relaxed);
        let mut played = 0;
        for moment in out.chunks_mut(self.channels) {
            self.fade += (fade - self.fade).clamp(-self.step, self.step);
            self.volume += (volume - self.volume).clamp(-self.step, self.step);
            let mut sound = [0.0; 2];
            if let Some(Voice { sound: next, gain }) = voice.as_mut().filter(|_| self.fade > 0.0) {
                // Both sides of a moment are put in together.
                if let (Ok(left), Ok(right)) = (next.pop(), next.pop()) {
                    played += 1;
                    shared.latest[latest_at].store(((left + right) / 2.0).to_bits(), Relaxed);
                    latest_at = (latest_at + 1) % WINDOW;
                    sound = [left, right].map(|side| side * *gain * self.fade * self.volume);
                }
            }
            match moment {
                [both] => *both = T::from_sample((sound[0] + sound[1]) / 2.0),
                [left, right, others @ ..] => {
                    (*left, *right) = (T::from_sample(sound[0]), T::from_sample(sound[1]));
                    others.fill(T::EQUILIBRIUM);
                }
                [] => {}
            }
        }
        shared.latest_at.store(latest_at, Relaxed);
        if voice.is_some() {
            shared.played.fetch_add(played, Relaxed);
        }
        if self.fade == 0.0 {
            shared.is_quiet.store(true, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::{Producer, RingBuffer};

    /// 1,000 moments per second, so that a fade takes 12 of them.
    fn mixer(channels: usize) -> (Mixer, Producer<f32>) {
        let shared = Arc::new(Shared::new());
        let (mut send, sound) = RingBuffer::new(1000);
        (0..500).for_each(|_| send.push_entire_slice(&[0.5, 0.25]).unwrap());
        *lock(&shared.voice) = Some(Voice { sound, gain: 0.5 });
        (Mixer::new(shared, 1000, channels, false), send)
    }

    #[test]
    fn sound_fades_in_and_out() {
        let (mut mixer, _send) = mixer(2);
        let mut out = [9.0; 100];
        mixer.fill(&mut out);
        assert_eq!(out, [0.0; 100]);
        assert_eq!(mixer.shared.played.load(Relaxed), 0);
        mixer.shared.is_open.store(true, Relaxed);
        mixer.fill(&mut out);
        assert!(out[0] < 0.03 && out[2] > out[0]);
        assert_eq!(out[98..], [0.25, 0.125]);
        assert_eq!(mixer.shared.played.load(Relaxed), 50);
        mixer.shared.is_open.store(false, Relaxed);
        mixer.shared.is_quiet.store(false, Relaxed);
        mixer.fill(&mut out);
        assert!(out[0] > 0.2 && out[99] == 0.0);
        assert!(mixer.shared.is_quiet.load(Relaxed));
        // What was not heard is still there.
        assert!(mixer.shared.played.load(Relaxed) < 65);
    }

    #[test]
    fn every_kind_of_speaker_gets_its_channels() {
        for (channels, expected) in [(1, vec![0.1875]), (2, vec![0.25, 0.125]), (4, vec![0.25, 0.125, 0.0, 0.0])] {
            let (mut mixer, _send) = mixer(channels);
            mixer.shared.is_open.store(true, Relaxed);
            let mut out = vec![9.0; 50 * channels];
            mixer.fill(&mut out);
            assert_eq!(out[49 * channels..], expected);
        }
        let (mut mixer, _send) = mixer(2);
        mixer.shared.is_open.store(true, Relaxed);
        let mut out = [9i16; 100];
        mixer.fill(&mut out);
        assert_eq!(out[98..], [8192, 4096]);
    }

    #[test]
    fn missing_sound_is_silence_and_does_not_count() {
        let (mut mixer, mut send) = mixer(2);
        mixer.shared.is_open.store(true, Relaxed);
        mixer.fill(&mut [0.0; 1200]);
        assert_eq!(mixer.shared.played.load(Relaxed), 500);
        send.push_entire_slice(&[0.5, 0.5]).unwrap();
        let mut out = [9.0; 4];
        mixer.fill(&mut out);
        assert_eq!(out, [0.25, 0.25, 0.0, 0.0]);
    }

    #[test]
    fn the_meter_sees_the_sound_whatever_the_volume_is() {
        let (mut mixer, _send) = mixer(2);
        mixer.is_muted = true;
        mixer.shared.is_open.store(true, Relaxed);
        let mut out = [9.0; 200];
        mixer.fill(&mut out);
        assert_eq!(out, [0.0; 200]);
        let mut sound = [9.0; WINDOW];
        mixer.shared.look(&mut sound);
        assert_eq!((sound[WINDOW - 101], sound[WINDOW - 100], sound[WINDOW - 1]), (0.0, 0.375, 0.375));
    }
}
