//! Everything on the deck that moves.

use crate::app::Action;
use std::time::{Duration, Instant};

pub const BANDS: usize = 16;
const PRESS: Duration = Duration::from_millis(160);
const WIND: Duration = Duration::from_millis(550);
/// How long a new cassette takes to go in.
pub const LOADING: Duration = Duration::from_millis(850);
const TURNING: Duration = Duration::from_millis(450);
/// How many times faster than playing the reels wind.
const WIND_SPEED: f64 = 9.0;

pub struct Motion {
    now: Instant,
    /// How far each reel has turned, in full turns.
    pub reels: [f64; 2],
    /// 1 while playing, 0 at rest. Reels take a moment to start and stop.
    speed: f64,
    wind: Option<(f64, Instant)>,

    heard: [f64; BANDS],
    heard_at: Option<Instant>,
    /// The bars of the level meter, from 0 to 1, and the marks they push up.
    pub levels: [f64; BANDS],
    pub peaks: [(f64, f64); BANDS],

    /// When the current cassette went in, and the label of the one before.
    pub loaded: Option<Instant>,
    pub label: String,
    pub old_label: Option<String>,

    pressed: Option<(Action, Instant)>,
    pub volume_changed: Option<Instant>,
    /// When the visible list or tab last changed.
    turned_page: Option<Instant>,
    /// The row in the middle of the lyrics, which follows the music smoothly.
    lyrics_row: Option<f64>,
    /// Whether the lyrics are on their way to another row.
    pub lyrics_move: bool,
    seconds: f64,
}

impl Motion {
    pub fn new(now: Instant) -> Self {
        Self {
            now,
            reels: [0.0; 2],
            speed: 0.0,
            wind: None,
            heard: [0.0; BANDS],
            heard_at: None,
            levels: [0.0; BANDS],
            peaks: [(0.0, 0.0); BANDS],
            loaded: None,
            label: String::new(),
            old_label: None,
            pressed: None,
            volume_changed: None,
            turned_page: None,
            lyrics_row: None,
            lyrics_move: false,
            seconds: 0.0,
        }
    }

    /// Moves everything on. `progress` is how much of the song has played.
    pub fn advance(&mut self, now: Instant, playing: bool, progress: f64) {
        // After a pause, everything continues from where it stood.
        let seconds = now.duration_since(self.now).as_secs_f64().min(0.2);
        (self.now, self.seconds) = (now, seconds);
        self.wind = self.wind.filter(|(_, since)| now.duration_since(*since) < WIND);
        let target = self.wind.map_or(f64::from(playing), |(direction, _)| direction * WIND_SPEED);
        self.speed += (target - self.speed) * (1.0 - (-seconds * 7.0).exp());
        // The tape runs at a constant speed, so the fuller reel turns slower.
        for (reel, fullness) in self.reels.iter_mut().zip([1.0 - progress, progress]) {
            *reel = (*reel + self.speed * seconds * 0.45 / (0.45 + 0.55 * fullness)).rem_euclid(1.0);
        }

        if self.heard_at.is_none_or(|since| now.duration_since(since) > Duration::from_millis(300)) {
            self.heard = [0.0; BANDS];
        }
        for ((level, peak), heard) in self.levels.iter_mut().zip(&mut self.peaks).zip(self.heard) {
            *level = if heard > *level {
                *level + (heard - *level) * (seconds * 30.0).min(1.0)
            } else {
                (*level - seconds * 2.4).max(heard)
            };
            let (height, age) = peak;
            if *level >= *height {
                (*height, *age) = (*level, 0.0);
            } else {
                *age += seconds;
                if *age > 0.35 {
                    *height = (*height - seconds * 1.1).max(*level);
                }
            }
        }
    }

    pub fn hear(&mut self, levels: &[u8]) {
        self.heard_at = Some(self.now);
        for (heard, level) in self.heard.iter_mut().zip(levels) {
            *heard = f64::from((*level).min(100)) / 100.0;
        }
    }

    /// Spins the reels, forwards or backwards.
    pub fn wind(&mut self, direction: f64) {
        self.wind = Some((direction.signum(), self.now));
    }

    pub fn load(&mut self, label: &str) {
        if self.label == label {
            return;
        }
        let old = std::mem::replace(&mut self.label, label.into());
        self.old_label = (!old.is_empty()).then_some(old);
        self.loaded = Some(self.now);
    }

    pub fn press(&mut self, action: Action) {
        self.pressed = Some((action, self.now));
    }

    pub fn is_pressed(&self, action: Action) -> bool {
        self.pressed.is_some_and(|(pressed, since)| pressed == action && self.now.duration_since(since) < PRESS)
    }

    pub fn turn_page(&mut self) {
        self.turned_page = Some(self.now);
        self.lyrics_row = None;
    }

    /// How visible a row of a new list is, from 0 to 1. They appear one by one.
    pub fn arrival(&self, row: usize) -> f64 {
        let Some(since) = self.turned_page else { return 1.0 };
        let delay = 0.018 * row.min(12) as f64;
        ((self.now.duration_since(since).as_secs_f64() - delay) / 0.2).clamp(0.0, 1.0)
    }

    /// Moves the lyrics towards this row and returns the row to show now.
    pub fn scroll_lyrics(&mut self, target: f64) -> f64 {
        let from = self.lyrics_row.filter(|row| (row - target).abs() < 40.0).unwrap_or(target);
        let row = from + (target - from) * (1.0 - (-self.seconds * 9.0).exp());
        self.lyrics_move = (row - target).abs() >= 0.05;
        self.lyrics_row = Some(if self.lyrics_move { row } else { target });
        row
    }

    /// How far something that began then has come, from 0 to 1.
    pub fn share(&self, since: Option<Instant>, length: Duration) -> f64 {
        since.map_or(1.0, |since| (self.now.duration_since(since).as_secs_f64() / length.as_secs_f64()).min(1.0))
    }

    pub fn is_moving(&self) -> bool {
        let is_recent = |since: Option<Instant>, length| self.share(since, length) < 1.0;
        self.speed.abs() > 0.02
            || self.peaks.iter().any(|(height, _)| *height > 0.01)
            || is_recent(self.loaded, LOADING)
            || is_recent(self.pressed.map(|(_, since)| since), PRESS)
            || is_recent(self.volume_changed, Duration::from_millis(700))
            || is_recent(self.turned_page, TURNING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(motion: &mut Motion, seconds: f64, playing: bool, progress: f64) {
        for _ in 0..(seconds / 0.05) as usize {
            motion.advance(motion.now + Duration::from_millis(50), playing, progress);
        }
    }

    #[test]
    fn reels_start_turn_and_come_to_rest() {
        let mut motion = Motion::new(Instant::now());
        assert!(!motion.is_moving());
        run(&mut motion, 0.5, true, 0.0);
        assert!(motion.is_moving());
        // At the start of a song, the empty right reel turns faster.
        assert!(motion.reels[1] > motion.reels[0]);
        run(&mut motion, 2.0, false, 0.0);
        assert!(!motion.is_moving());
    }

    #[test]
    fn levels_jump_up_and_fall_back() {
        let mut motion = Motion::new(Instant::now());
        motion.hear(&[100; BANDS]);
        run(&mut motion, 0.1, true, 0.5);
        assert!(motion.levels[0] > 0.9);
        run(&mut motion, 0.6, true, 0.5);
        assert!(motion.levels[0] < 0.6 && motion.peaks[0].0 > motion.levels[0]);
        run(&mut motion, 3.0, false, 0.5);
        assert_eq!((motion.levels[0], motion.is_moving()), (0.0, false));
    }

    #[test]
    fn a_new_song_changes_the_cassette_once() {
        let mut motion = Motion::new(Instant::now());
        motion.load("One");
        assert_eq!(motion.old_label, None);
        motion.load("Two");
        assert_eq!(motion.old_label.as_deref(), Some("One"));
        let loaded = motion.loaded;
        motion.advance(motion.now + Duration::from_secs(1), true, 0.0);
        motion.load("Two");
        assert_eq!(motion.loaded, loaded);
    }
}
