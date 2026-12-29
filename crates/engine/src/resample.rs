//! Converts sound to the speed that the speakers want.
//!
//! The curve between two moments is known exactly, because the sound has nothing
//! above half its rate. So every new moment is a weighted sum of its neighbours.

use std::f64::consts::PI;

/// How many neighbours count.
const REACH: usize = 48;
/// How finely the weights are known between two moments.
const STEPS: usize = 512;
/// Suppresses false tones by about 90 decibels.
const SHARPNESS: f64 = 8.9;

pub struct Resampler {
    /// How far apart the new moments are, measured in old ones.
    step: f64,
    /// Where the next new moment is within `sound`, minus the reach before it.
    at: f64,
    sound: Vec<[f32; 2]>,
    /// The weights of all neighbours, for every step from one moment to the next.
    weights: Vec<[f32; REACH]>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        // Going down, everything that the new rate can't hold has to go.
        let limit = (f64::from(to) / f64::from(from)).min(1.0);
        let half = REACH as f64 / 2.0;
        let weight = |distance: f64| {
            let angle = PI * distance * limit;
            let wave = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
            let edge = 1.0 - (distance / half).powi(2);
            let window = if edge <= 0.0 { 0.0 } else { bessel(SHARPNESS * edge.sqrt()) / bessel(SHARPNESS) };
            (limit * wave * window) as f32
        };
        let row = |step: usize| {
            let share = step as f64 / STEPS as f64;
            std::array::from_fn(|at| weight(at as f64 - (half - 1.0) - share))
        };
        Self {
            step: f64::from(from) / f64::from(to),
            at: 0.0,
            // Silence before the start lets the first moment have neighbours too.
            sound: vec![[0.0; 2]; REACH / 2 - 1],
            weights: (0..=STEPS).map(row).collect(),
        }
    }

    /// Takes the next bit of sound and hands out as much as can be known by then.
    pub fn convert(&mut self, sound: impl IntoIterator<Item = [f32; 2]>, mut out: impl FnMut([f32; 2])) {
        self.sound.extend(sound);
        while let Some(neighbours) = self.sound.get(self.at as usize..self.at as usize + REACH) {
            let place = self.at.fract() * STEPS as f64;
            let (row, share) = (place as usize, place.fract() as f32);
            let (low, high) = (&self.weights[row], &self.weights[row + 1]);
            let mut sum = [0.0; 2];
            for ((low, high), sound) in low.iter().zip(high).zip(neighbours) {
                let weight = low + (high - low) * share;
                sum[0] += sound[0] * weight;
                sum[1] += sound[1] * weight;
            }
            out(sum);
            self.at += self.step;
        }
        let used = (self.at as usize).min(self.sound.len());
        self.sound.drain(..used);
        self.at -= used as f64;
    }
}

/// The modified Bessel function of order zero, for the Kaiser window.
fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    let next = |n: u32| {
        term *= (x / 2.0 / f64::from(n)).powi(2);
        term
    };
    1.0 + (1..40).map(next).sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Converts a tone in uneven pieces, and returns the largest deviation from
    /// the same tone at the new rate.
    fn error(from: u32, to: u32, hertz: f64) -> f64 {
        let tone = |at: usize, rate: u32| (2.0 * PI * hertz * at as f64 / f64::from(rate)).sin();
        let sound: Vec<[f32; 2]> = (0..from as usize / 4).map(|at| [tone(at, from) as f32, 0.5]).collect();
        let mut resampler = Resampler::new(from, to);
        let mut result = Vec::new();
        for piece in sound.chunks(1000) {
            resampler.convert(piece.iter().copied(), |sound| result.push(sound));
        }
        assert!(result.len().abs_diff(to as usize / 4) < 2 * REACH);
        let middle = REACH * 2..result.len();
        middle
            .map(|at| (f64::from(result[at][0]) - tone(at, to)).abs().max(f64::from(result[at][1] - 0.5).abs()))
            .fold(0.0, f64::max)
    }

    #[test]
    fn tones_stay_the_same_and_in_place() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (44_100, 96_000), (44_100, 44_100)] {
            for hertz in [100.0, 1_000.0, 15_000.0] {
                let error = error(from, to, hertz);
                assert!(error < 2e-4, "{from} to {to} at {hertz} Hz: {error}");
            }
        }
    }

    #[test]
    fn tones_that_do_not_fit_disappear() {
        let mut loudest = 0f32;
        let sound = (0..44_100).map(|at| [(2.0 * PI * 15_000.0 * f64::from(at) / 44_100.0).sin() as f32; 2]);
        let mut count = 0;
        Resampler::new(44_100, 16_000).convert(sound, |sound| {
            count += 1;
            if count > 100 {
                loudest = loudest.max(sound[0].abs());
            }
        });
        assert!(loudest < 0.001, "{loudest}");
    }
}
