//! Hands the sound to PulseAudio, or to PipeWire, which speaks the same language.
//!
//! Unlike a stream to a certain device, this one follows the user from the
//! speakers to the headphones.

use crate::speaker::{Mixer, Output, Shared};
use futures_executor::block_on;
use pulseaudio::{
    AsPlaybackSource, Client, ClientError, PlaybackStream,
    protocol::{
        ChannelMap, PlaybackLatency, PlaybackStreamParams, Prop, Props, SampleFormat, SampleSpec,
        stream::{BufferAttr, StreamFlags},
    },
};
use std::{
    fs,
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::channel,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the server may take to answer at first.
const PATIENCE: Duration = Duration::from_secs(2);
/// How much sound is on its way to the speakers, and how much of it the server
/// asks for at once.
const AHEAD: u32 = 100;
const ASKED: u32 = 25;
/// How often to measure how much is really on its way.
const CHECK: Duration = Duration::from_secs(1);
/// No headphones need longer than this.
const LONGEST: Duration = Duration::from_millis(400);
/// Two numbers of four bytes each.
const MOMENT: u32 = 8;

pub struct Pulse {
    stream: PlaybackStream,
    shared: Arc<Shared>,
    is_closed: Arc<AtomicBool>,
}

/// Opens a stream. Returns how many moments of sound per second it wants, too.
pub fn open(
    shared: Arc<Shared>,
    is_muted: bool,
    lost: impl Fn() + Send + 'static,
) -> Result<(Pulse, u32), ClientError> {
    let socket = UnixStream::connect(pulseaudio::socket_path_from_env().ok_or(ClientError::ServerUnavailable)?)?;
    socket.set_read_timeout(Some(PATIENCE))?;
    let cookie = pulseaudio::cookie_path_from_env().and_then(|path| fs::read(path).ok());
    let client = Client::new_unix(c"ytmcli", socket, cookie)?;
    let rate = block_on(client.server_info())?.sample_spec.sample_rate;

    let (wake, wakes) = channel();
    let mut mixer = Mixer::new(shared.clone(), rate, 2, is_muted);
    let mut sound = Vec::new();
    let mut last_check = Instant::now();
    let fill = move |out: &mut [u8]| {
        sound.resize(out.len() / size_of::<f32>(), 0.0);
        mixer.fill(&mut sound);
        for (out, sound) in out.as_chunks_mut().0.iter_mut().zip(&sound) {
            *out = f32::to_le_bytes(*sound);
        }
        // Right after this, the delay fits to what the mixer has counted.
        if last_check.elapsed() >= CHECK {
            last_check = Instant::now();
            let _ = wake.send(());
        }
        out.len()
    };
    let stream = block_on(client.create_playback_stream(settings(rate), fill.as_playback_source()))?;

    let pulse = Pulse { stream, shared, is_closed: Arc::default() };
    let (stream, shared, is_closed) = (pulse.stream.clone(), pulse.shared.clone(), pulse.is_closed.clone());
    thread::spawn(move || {
        loop {
            // Without music, or without a server, nobody sends anything.
            let _ = wakes.recv_timeout(2 * CHECK);
            match block_on(stream.timing_info()) {
                Ok(timing) => shared.delay.store(on_its_way(&timing, rate), Relaxed),
                Err(_) if is_closed.load(Relaxed) => return,
                Err(error) => {
                    eprintln!("the sound output stopped: {error}");
                    return lost();
                }
            }
        }
    });
    Ok((pulse, rate))
}

fn settings(rate: u32) -> PlaybackStreamParams {
    let bytes = |milliseconds| rate * milliseconds / 1000 * MOMENT;
    let mut props = Props::new();
    props.set(Prop::MediaName, c"Music");
    props.set(Prop::MediaRole, c"music");
    PlaybackStreamParams {
        sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: rate },
        channel_map: ChannelMap::stereo(),
        buffer_attr: BufferAttr {
            target_length: bytes(AHEAD),
            minimum_request_length: bytes(ASKED),
            ..BufferAttr::default()
        },
        props,
        flags: StreamFlags { start_corked: true, adjust_latency: true, ..StreamFlags::default() },
        ..PlaybackStreamParams::default()
    }
}

/// How many microseconds later the latest sound can be heard.
fn on_its_way(timing: &PlaybackLatency, rate: u32) -> u64 {
    let waiting = u64::try_from(timing.write_offset - timing.read_offset).unwrap_or_default();
    timing.sink_usec + waiting * 1_000_000 / u64::from(rate * MOMENT)
}

impl Output for Pulse {
    fn play(&self) -> Result<(), String> {
        block_on(self.stream.uncork()).map_err(|error| error.to_string())
    }

    fn pause(&self) -> Result<(), String> {
        // Otherwise, the end of what was playing would be heard after the pause.
        thread::sleep(Duration::from_micros(self.shared.delay.load(Relaxed)).min(LONGEST));
        block_on(self.stream.cork()).map_err(|error| error.to_string())
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.is_closed.store(true, Relaxed);
        let _ = block_on(self.stream.clone().delete());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn the_delay_covers_the_whole_way() {
        let timing = |write_offset, read_offset| PlaybackLatency {
            sink_usec: 20_000,
            source_usec: 0,
            playing: true,
            local_time: SystemTime::UNIX_EPOCH,
            remote_time: SystemTime::UNIX_EPOCH,
            write_offset,
            read_offset,
            underrun_for: 0,
            playing_for: 0,
        };
        assert_eq!(on_its_way(&timing(48_000 * 8 + 3840, 48_000 * 8), 48_000), 30_000);
        assert_eq!(on_its_way(&timing(0, 3840), 48_000), 20_000);
    }
}
