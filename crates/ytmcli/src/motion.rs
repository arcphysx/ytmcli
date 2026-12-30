//! Everything on the deck that moves.

use crate::{app::Action, covers::Cover};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const BANDS: usize = 16;
const PRESS: Duration = Duration::from_millis(160);
const WIND: Duration = Duration::from_millis(550);
/// How long the machines take to change what is in them.
pub const LOADING: Duration = Duration::from_millis(1200);
/// How long one machine takes to make room for another.
pub const SWAPPING: Duration = Duration::from_millis(500);
/// How long the cover takes to come in front of the machine, or to go.
const COVERING: Duration = Duration::from_millis(420);
/// How long one cover takes to turn into the next.
pub const FADING: Duration = Duration::from_millis(500);
const TURNING: Duration = Duration::from_millis(450);
/// How many times faster than playing the reels wind.
const WIND_SPEED: f64 = 9.0;
/// Turns per second of a long-playing record.
const RECORD_SPEED: f64 = 33.3 / 60.0;

/// What is in the machine on the deck.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Medium {
    /// Empty if there is nothing in it.
    pub title: String,
    /// The address of its cover.
    pub cover: String,
}

pub struct Motion {
    now: Instant,
    /// How far each reel has turned, in full turns.
    pub reels: [f64; 2],
    /// The same for a record.
    pub disc: f64,
    /// Where the tone arm is: 0 is beside the record, 1 is at the end of the song.
    pub arm: f64,
    arm_moves: bool,
    /// 1 while playing, 0 at rest. Reels take a moment to start and stop.
    speed: f64,
    wind: Option<(f64, Instant)>,

    heard: [f64; BANDS],
    heard_at: Option<Instant>,
    /// The bars of the level meter, from 0 to 1, and the marks they push up.
    pub levels: [f64; BANDS],
    pub peaks: [(f64, f64); BANDS],

    /// When the current medium went in, and the one before.
    pub loaded: Option<Instant>,
    pub medium: Medium,
    pub old_medium: Medium,
    /// How many there have been. Two turntables take turns.
    pub changes: usize,
    /// When another machine took its place on the deck.
    pub swapped: Option<Instant>,

    /// Whether the cover is in front of the machine, or on its way there.
    has_cover: bool,
    /// Where it was when it last changed its direction, and when that was.
    covered_from: f64,
    covered: Option<Instant>,
    /// Whole turns of the disc that don't matter, so that the cover takes the
    /// shortest way to stand upright.
    pub spare_turns: f64,
    /// The cover of the current song, and the one it replaces. `None` is the plain sleeve.
    pub face: Option<Arc<Cover>>,
    pub old_face: Option<Arc<Cover>>,
    pub faced: Option<Instant>,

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
            disc: 0.0,
            arm: 0.0,
            arm_moves: false,
            speed: 0.0,
            wind: None,
            heard: [0.0; BANDS],
            heard_at: None,
            levels: [0.0; BANDS],
            peaks: [(0.0, 0.0); BANDS],
            loaded: None,
            medium: Medium::default(),
            old_medium: Medium::default(),
            changes: 0,
            swapped: None,
            has_cover: false,
            covered_from: 0.0,
            covered: None,
            spare_turns: 0.0,
            face: None,
            old_face: None,
            faced: None,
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
        self.disc += self.speed * seconds * RECORD_SPEED;
        let is_down = !self.medium.title.is_empty() && self.share(self.loaded, LOADING) > 0.8;
        let place = if is_down { 0.4 + 0.6 * progress } else { 0.0 };
        self.arm_moves = (place - self.arm).abs() > 0.003;
        self.arm += (place - self.arm) * (1.0 - (-seconds * 6.0).exp());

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

    pub fn load(&mut self, medium: Medium) {
        if self.medium.title == medium.title {
            // The cover may only be known a moment later.
            self.medium = medium;
            return;
        }
        self.old_medium = std::mem::replace(&mut self.medium, medium);
        self.loaded = Some(self.now);
        self.changes += 1;
    }

    /// Lets another machine appear.
    pub fn swap(&mut self) {
        self.swapped = Some(self.now);
    }

    /// Lets the cover come or go. It can turn back at any moment.
    pub fn show_cover(&mut self, is_shown: bool) {
        if self.has_cover == is_shown {
            return;
        }
        self.covered_from = self.cover_share();
        if [0.0, 1.0].contains(&self.covered_from) {
            self.spare_turns = self.disc.round();
        }
        (self.has_cover, self.covered) = (is_shown, Some(self.now));
    }

    /// How much of the way the cover has come: 0 is hidden, 1 is in front.
    pub fn cover_share(&self) -> f64 {
        let way = self.share(self.covered, COVERING);
        if self.has_cover { (self.covered_from + way).min(1.0) } else { (self.covered_from - way).max(0.0) }
    }

    /// Changes the cover of the current song. Only one change happens at a time, and a
    /// cover that is still on its way gets a moment to arrive.
    pub fn turn_face(&mut self, wanted: Option<Arc<Cover>>) {
        // At first, nobody can see what has just gone in.
        if self.cover_share() == 0.0 && self.share(self.loaded, LOADING) < 0.15 {
            (self.face, self.old_face, self.faced) = (wanted, None, None);
            return;
        }
        if self.share(self.faced, FADING) < 1.0 {
            return;
        }
        self.old_face = None;
        let may_come = !self.medium.cover.is_empty() && self.share(self.loaded, LOADING) < 1.0;
        let is_same = self.face.as_ref().map(Arc::as_ptr) == wanted.as_ref().map(Arc::as_ptr);
        if is_same || (wanted.is_none() && may_come) {
            return;
        }
        self.old_face = std::mem::replace(&mut self.face, wanted);
        self.faced = Some(self.now);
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

    fn is_recent(&self, since: Option<Instant>, length: Duration) -> bool {
        self.share(since, length) < 1.0
    }

    /// Whether something moves a long way, which needs more frames to look smooth.
    pub fn is_gliding(&self) -> bool {
        self.is_recent(self.loaded, LOADING)
            || self.is_recent(self.swapped, SWAPPING)
            || self.is_recent(self.covered, COVERING)
            || self.is_recent(self.faced, FADING)
    }

    pub fn is_moving(&self) -> bool {
        let is_recent = |since, length| self.is_recent(since, length);
        self.speed.abs() > 0.02
            || self.peaks.iter().any(|(height, _)| *height > 0.01)
            || self.arm_moves
            || self.is_gliding()
            || is_recent(self.pressed.map(|(_, since)| since), PRESS)
            || is_recent(self.volume_changed, Duration::from_millis(700))
            || is_recent(self.turned_page, TURNING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::tests::quarters;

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
    fn the_arm_waits_for_the_record() {
        let mut motion = Motion::new(Instant::now());
        motion.load(Medium { title: "One".into(), ..Medium::default() });
        run(&mut motion, 0.8, true, 0.0);
        assert_eq!(motion.arm, 0.0);
        run(&mut motion, 3.0, true, 0.5);
        assert!((motion.arm - 0.7).abs() < 0.01 && motion.disc > 1.0);
        // It stays there during a pause, and nothing moves.
        run(&mut motion, 3.0, false, 0.5);
        assert!((motion.arm - 0.7).abs() < 0.01 && !motion.is_moving());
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
    fn the_cover_turns_back_from_where_it_is() {
        let mut motion = Motion::new(Instant::now());
        (motion.disc, motion.spare_turns) = (7.8, 0.0);
        motion.show_cover(true);
        assert_eq!((motion.cover_share(), motion.spare_turns), (0.0, 8.0));
        run(&mut motion, 0.25, false, 0.0);
        let there = motion.cover_share();
        assert!((0.5..0.7).contains(&there));
        motion.show_cover(false);
        assert_eq!(motion.cover_share(), there);
        run(&mut motion, 0.1, false, 0.0);
        assert!((0.1..there).contains(&motion.cover_share()));
        run(&mut motion, 0.5, false, 0.0);
        assert_eq!((motion.cover_share(), motion.is_moving()), (0.0, false));
    }

    #[test]
    fn covers_turn_into_each_other_one_at_a_time() {
        let covers = [(); 3].map(|()| Some(Arc::new(quarters())));
        let is_shown = |motion: &Motion, cover: &Option<Arc<Cover>>| {
            motion.face.as_ref().map(Arc::as_ptr) == cover.as_ref().map(Arc::as_ptr)
        };
        let mut motion = Motion::new(Instant::now());
        motion.load(Medium { title: "One".into(), cover: "a".into() });
        motion.show_cover(true);
        motion.turn_face(covers[0].clone());
        assert!(is_shown(&motion, &covers[0]) && motion.faced.is_none());
        run(&mut motion, 2.0, true, 0.0);
        motion.turn_face(covers[1].clone());
        run(&mut motion, 0.2, true, 0.0);
        motion.turn_face(covers[2].clone());
        assert!(is_shown(&motion, &covers[1]) && motion.old_face.is_some());
        run(&mut motion, 0.4, true, 0.0);
        motion.turn_face(covers[2].clone());
        assert!(is_shown(&motion, &covers[2]));

        // The next one is still on its way, so the old one waits a moment for it.
        motion.load(Medium { title: "Two".into(), cover: "b".into() });
        run(&mut motion, 0.6, true, 0.0);
        motion.turn_face(None);
        assert!(is_shown(&motion, &covers[2]));
        run(&mut motion, 0.7, true, 0.0);
        motion.turn_face(None);
        assert!(motion.face.is_none() && motion.old_face.is_some());
    }

    #[test]
    fn a_new_song_changes_the_cassette_once() {
        let medium = |title: &str, cover: &str| Medium { title: title.into(), cover: cover.into() };
        let mut motion = Motion::new(Instant::now());
        motion.load(medium("One", ""));
        assert_eq!(motion.old_medium, Medium::default());
        motion.load(medium("Two", ""));
        assert_eq!((motion.old_medium.title.as_str(), motion.changes), ("One", 2));
        let loaded = motion.loaded;
        motion.advance(motion.now + Duration::from_secs(1), true, 0.0);
        motion.load(medium("Two", "a cover"));
        assert_eq!((motion.loaded, motion.medium.cover.as_str()), (loaded, "a cover"));
    }
}
