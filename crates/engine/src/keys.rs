//! The play and pause keys, and what the system shows about the song.

#[cfg_attr(target_os = "macos", path = "keys_mac.rs")]
#[cfg_attr(target_os = "linux", path = "keys_linux.rs")]
#[cfg_attr(windows, path = "keys_windows.rs")]
mod system;

use std::time::Instant;
use ytmcli_protocol::{Player, Track};

pub use system::Keys;

/// Requests from the keys have no terminal that waits for an answer.
const NOBODY: u64 = 0;
/// The system counts on by itself. It only has to hear about larger jumps.
const JUMP: f64 = 1.5;

/// What the system knows about the music.
#[derive(Clone)]
struct Shown {
    track: Option<Track>,
    is_playing: bool,
    position: f64,
    duration: f64,
    volume: u8,
    since: Instant,
}

impl Shown {
    fn new(player: &Player) -> Self {
        Self {
            track: player.track.clone().filter(|track| !track.title.is_empty()),
            is_playing: player.playing,
            position: player.position,
            duration: player.duration,
            volume: player.volume,
            since: Instant::now(),
        }
    }

    /// The address of the song's picture.
    fn cover(&self) -> &str {
        self.track.as_ref().map(|track| track.cover.as_str()).unwrap_or_default()
    }

    fn position(&self) -> f64 {
        self.position + if self.is_playing { self.since.elapsed().as_secs_f64() } else { 0.0 }
    }

    fn has_jumped(&self, last: &Self) -> bool {
        (self.position() - last.position()).abs() > JUMP
    }

    fn is_news(&self, last: &Self) -> bool {
        let about = |shown: &Self| (shown.track.clone(), shown.is_playing, shown.duration, shown.volume);
        about(self) != about(last) || self.has_jumped(last)
    }
}
