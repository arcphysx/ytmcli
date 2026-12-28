//! Listens to the music to find out which timing of the lyrics fits it.
//!
//! LRCLIB often has several for a song, and some are too early or too late. When
//! someone starts to sing, the music gets louder, and the level meter shows that. So
//! the right timing is the one whose lines begin there. What it hears stays in
//! memory, and only until the next song.
//!
//! The numbers below come from comparing LRCLIB's timings with 25 songs. Moving the
//! lines of a timing to where they fit best did not help: the next beat often looks
//! right as well.

use crate::{lyrics::Words, motion::BANDS};

/// The bass, which voices don't have.
const BASS: usize = 2;
const VOICES: usize = BANDS - BASS;
/// How much later the level meter hears something than it is played, in seconds.
const DELAY: f64 = 0.08;
/// By how much a good timing may be off, in steps of `STEP` seconds.
const STEPS: i32 = 3;
const STEP: f64 = 0.05;
/// What a timing loses for every second that it is off, and for every one that its
/// recording is longer or shorter than the song.
const COST: f64 = 1.0;
const LENGTH_COST: f64 = 0.15;
/// Fewer lines prove nothing.
const LINES: usize = 8;
/// How well a timing must fit after one line, and how much better than the current
/// one. The more lines there are, the less can be chance.
const PROOF: f64 = 2.0;
const ADVANTAGE: f64 = 1.0;
/// How many comparisons in a row a timing must win. A single one can be chance.
const WINS: u32 = 3;
/// The meter works 15 times per second. A longer silence means that the user has
/// jumped to another place.
const GAP: f64 = 0.3;
/// More than 20 minutes.
const MOMENTS: usize = 20_000;

/// Where in the song it was, in seconds, and how much louder each band became.
type Moment = (f64, [f64; VOICES]);

#[derive(Debug, Default)]
pub struct Ear {
    heard: Vec<Moment>,
    last: [f64; VOICES],
    /// The version that won the last comparison, and how many in a row.
    winner: Option<(usize, u32)>,
}

impl Ear {
    pub fn hear(&mut self, position: f64, levels: &[u8]) {
        // After a jump back, it hears the same part again.
        let known = self.heard.partition_point(|(at, _)| *at < position);
        self.heard.truncate(known);
        if self.heard.len() >= MOMENTS {
            return;
        }
        let is_next = self.heard.last().is_some_and(|(at, _)| position - at < GAP);
        let mut rises = [0.0; VOICES];
        for (voice, (rise, last)) in rises.iter_mut().zip(&mut self.last).enumerate() {
            let level = levels.get(BASS + voice).copied().map_or(0.0, f64::from);
            *rise = if is_next { (level - *last).max(0.0) } else { 0.0 };
            *last = level;
        }
        self.heard.push((position, rises));
    }

    /// Names a better version than the current one, once it has won often enough.
    pub fn choose(&mut self, versions: &[Words], current: usize) -> Option<usize> {
        let won = self.winner.take();
        let best = self.compare(versions, current)?;
        let wins = won.map_or(1, |(version, wins)| if version == best { wins + 1 } else { 1 });
        if wins >= WINS {
            return Some(best);
        }
        self.winner = Some((best, wins));
        None
    }

    /// The version that fits better than the current one. There is none if the current
    /// one may well be right.
    fn compare(&self, versions: &[Words], current: usize) -> Option<usize> {
        let starts = self.starts();
        let scores: Vec<_> = versions.iter().map(|words| self.score(words, &starts)).collect();
        let (best, (score, lines)) =
            scores.iter().enumerate().filter_map(|(version, score)| Some((version, (*score)?))).reduce(
                |best, next| {
                    // The first ones have the most similar length.
                    if next.1.0 > best.1.0 { next } else { best }
                },
            )?;
        let chance = 1.0 / (lines as f64).sqrt();
        let now = scores.get(current).copied().flatten().map_or(f64::MIN, |(now, _)| now);
        let is_proven = |score| score >= PROOF * chance;
        (is_proven(score) && !is_proven(now) && score > now + ADVANTAGE * chance).then_some(best)
    }

    /// How well a version fits, and how many of its lines say so.
    fn score(&self, words: &Words, starts: &[(f64, f64)]) -> Option<(f64, usize)> {
        let lines = words.lines.iter().filter(|line| !line.text.is_empty()).map(|line| line.start);
        let lines: Vec<_> = lines.filter(|start| self.has_heard(*start)).collect();
        let fit = |step: i32| {
            let off = f64::from(step) * STEP;
            let sum: f64 = lines.iter().map(|start| at(starts, start + off + DELAY)).sum();
            sum / lines.len() as f64 - COST * off.abs()
        };
        let best = (-STEPS..=STEPS).map(fit).fold(f64::MIN, f64::max);
        (lines.len() >= LINES).then_some((best - LENGTH_COST * words.length_off, lines.len()))
    }

    /// Whether it listened when something begins, and shortly before and after.
    fn has_heard(&self, start: f64) -> bool {
        let index = |at: f64| self.heard.partition_point(|(position, _)| *position < at);
        // Most of the 15 moments in this second.
        index(start + 0.6) - index(start - 0.4) >= 10
    }

    /// How much every moment sounds like the start of something. Zero is usual, and
    /// one is far from it. Every band counts the same, however lively it is.
    fn starts(&self) -> Vec<(f64, f64)> {
        let count = self.heard.len().max(1) as f64;
        let mut starts: Vec<_> = self.heard.iter().map(|(at, _)| (*at, 0.0)).collect();
        for voice in 0..VOICES {
            let rises = || self.heard.iter().map(|(_, rises)| rises[voice]);
            let usual = rises().sum::<f64>() / count;
            let spread = (rises().map(|rise| (rise - usual).powi(2)).sum::<f64>() / count).sqrt().max(0.001);
            for ((_, start), rise) in starts.iter_mut().zip(rises()) {
                *start += (rise - usual) / spread;
            }
        }
        let spread = (starts.iter().map(|(_, start)| start.powi(2)).sum::<f64>() / count).sqrt().max(0.001);
        starts.iter_mut().for_each(|(_, start)| *start /= spread);
        starts
    }
}

/// The value between the two moments around a position.
fn at(starts: &[(f64, f64)], position: f64) -> f64 {
    let next = starts.partition_point(|(at, _)| *at < position);
    match (next.checked_sub(1).and_then(|before| starts.get(before)), starts.get(next)) {
        (Some((from, a)), Some((to, b))) => a + (b - a) * (position - from) / (to - from).max(0.001),
        (Some((_, value)), None) | (None, Some((_, value))) => *value,
        (None, None) => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Line;

    /// Lines at uneven times, each this much later than it is sung.
    fn words(late: impl Fn(usize) -> f64) -> Words {
        let sung = |line: usize| 5.0 + line as f64 * 3.0 + scatter(line) * 1.5;
        let lines = (0..12).map(|line| Line { start: sung(line) + late(line), end: 0.0, text: "la".into() });
        Words { lines: lines.collect(), is_timed: true, source: String::new(), length_off: 0.0 }
    }

    fn scatter(number: usize) -> f64 {
        ((number as f64 * 12.9898).sin() * 43_758.547).rem_euclid(1.0)
    }

    /// Hears a voice at every line of the song, over drums that never stop.
    fn listen(ear: &mut Ear, song: &Words, from: f64, to: f64) {
        for moment in 0..((to - from) * 15.0) as usize {
            let position = from + moment as f64 / 15.0;
            let is_sung = song.lines.iter().any(|line| (0.0..1.0).contains(&(position - DELAY - line.start)));
            let drums = 25.0 * (1.0 - position * 2.0 % 1.0);
            let voice = if is_sung { 45.0 } else { 0.0 };
            let levels: Vec<_> = (0..BANDS)
                .map(|band| {
                    let noise = 15.0 * scatter(moment * BANDS + band);
                    (drums + noise + if band < BASS { 0.0 } else { voice }) as u8
                })
                .collect();
            ear.hear(position, &levels);
        }
    }

    #[test]
    fn it_picks_the_timing_that_fits_the_music() {
        let song = words(|_| 0.0);
        let versions = [words(|_| -1.2), words(|line| scatter(line + 50) - 0.5), song.clone(), song.clone()];
        let mut ear = Ear::default();
        listen(&mut ear, &song, 0.0, 15.0);
        assert_eq!(ear.compare(&versions, 0), None, "it is too early to say");
        listen(&mut ear, &song, 15.0, 45.0);
        assert_eq!((ear.compare(&versions, 0), ear.compare(&versions, 1)), (Some(2), Some(2)));
        assert_eq!((ear.compare(&versions, 2), ear.compare(&versions, 3)), (None, None), "both are right");
    }

    #[test]
    fn it_only_changes_after_several_wins_in_a_row() {
        let song = words(|_| 0.0);
        let (bad, good) = ([words(|_| -1.2), song.clone()], [song.clone(), words(|_| -1.2)]);
        let mut ear = Ear::default();
        listen(&mut ear, &song, 0.0, 45.0);
        let choices = [&bad, &bad, &good, &bad, &bad, &bad].map(|versions| ear.choose(versions, 0));
        assert_eq!(choices, [None, None, None, None, None, Some(1)]);
    }

    #[test]
    fn it_leaves_a_good_timing_alone() {
        let song = words(|_| 0.0);
        let mut ear = Ear::default();
        listen(&mut ear, &song, 0.0, 45.0);
        assert_eq!(ear.compare(&[words(|_| -0.1), song.clone()], 0), None);
        // From another recording, however well it seems to fit.
        assert_eq!(ear.compare(&[words(|_| -1.2), Words { length_off: 20.0, ..song }], 0), None);
        // And without a better one, there is nothing to do.
        assert_eq!(ear.compare(&[words(|_| -1.2), words(|_| 1.2)], 0), None);
        assert_eq!(ear.compare(&[], 0), None);
    }

    #[test]
    fn it_only_counts_what_it_has_heard() {
        let song = words(|_| 0.0);
        let versions = [words(|_| -1.2), song.clone()];
        let mut ear = Ear::default();
        listen(&mut ear, &song, 0.0, 12.0);
        // The user jumps ahead, over most of the lines.
        listen(&mut ear, &song, 32.0, 45.0);
        assert_eq!(ear.compare(&versions, 0), None);
        // And back, where it hears everything again.
        listen(&mut ear, &song, 5.0, 45.0);
        assert!(ear.heard.is_sorted_by(|a, b| a.0 < b.0));
        assert_eq!(ear.compare(&versions, 0), Some(1));
        // Silence says nothing.
        let mut deaf = Ear::default();
        (0..600).for_each(|moment| deaf.hear(f64::from(moment) / 15.0, &[0; BANDS]));
        assert_eq!(deaf.compare(&versions, 0), None);
    }
}
