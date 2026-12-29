//! Measures how loud each band of the music is, for the level meter.
//!
//! It works like the analyser in browsers: ytmcli's timing of lyrics is tuned to
//! what that one shows.

use std::f32::consts::TAU;

/// How many moments of sound one look covers.
pub const WINDOW: usize = 2048;
pub const BANDS: usize = 16;
/// The lowest and highest frequency shown, in hertz.
const RANGE: (f32, f32) = (45.0, 13_000.0);
/// What counts as silence and as full, in decibels.
const LOUDNESS: (f32, f32) = (-78.0, -18.0);
/// How much of the last look stays in the next one.
const INERTIA: f32 = 0.6;

pub struct Meter {
    window: Vec<f32>,
    smooth: Vec<f32>,
}

impl Default for Meter {
    fn default() -> Self {
        // The Blackman window.
        let weight = |at: usize| {
            let turn = TAU * at as f32 / WINDOW as f32;
            0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos()
        };
        Self { window: (0..WINDOW).map(weight).collect(), smooth: vec![0.0; WINDOW / 2] }
    }
}

impl Meter {
    /// The level of each band from 0 to 100, for the latest sound.
    pub fn read(&mut self, sound: &[f32; WINDOW], rate: u32) -> Vec<u8> {
        let mut real: Vec<f32> = sound.iter().zip(&self.window).map(|(sound, weight)| sound * weight).collect();
        let mut imaginary = vec![0.0; WINDOW];
        transform(&mut real, &mut imaginary);
        for (at, smooth) in self.smooth.iter_mut().enumerate() {
            let strength = real[at].hypot(imaginary[at]) / WINDOW as f32;
            *smooth = INERTIA * *smooth + (1.0 - INERTIA) * strength;
        }
        let share = |strength: &f32| (20.0 * strength.log10() - LOUDNESS.0) / (LOUDNESS.1 - LOUDNESS.0);
        let bins: Vec<u8> = self.smooth.iter().map(|strength| (255.0 * share(strength)) as u8).collect();
        bands(&bins, rate as f32)
    }
}

/// Sums up the evenly spaced bins the way ears hear: every band covers the same
/// musical interval.
fn bands(bins: &[u8], rate: f32) -> Vec<u8> {
    let hertz_per_bin = rate / 2.0 / bins.len() as f32;
    let edge = |band: usize| {
        let share = band as f32 / BANDS as f32;
        (RANGE.0 * (RANGE.1 / RANGE.0).powf(share) / hertz_per_bin) as usize
    };
    let level = |band: usize| {
        let first = edge(band).min(bins.len() - 1);
        let last = edge(band + 1).clamp(first + 1, bins.len().max(first + 1));
        let loudest = bins[first..last].iter().max().copied().unwrap_or_default();
        (u16::from(loudest) * 100 / 255) as u8
    };
    (0..BANDS).map(level).collect()
}

/// The fast Fourier transform, in place. The length has to be a power of two.
fn transform(real: &mut [f32], imaginary: &mut [f32]) {
    let count = real.len();
    let shift = usize::BITS - count.trailing_zeros();
    for at in 0..count {
        let mirrored = at.reverse_bits() >> shift;
        if at < mirrored {
            real.swap(at, mirrored);
            imaginary.swap(at, mirrored);
        }
    }
    let mut half = 1;
    while half < count {
        for step in 0..half {
            let (sine, cosine) = (-TAU * step as f32 / (2 * half) as f32).sin_cos();
            for even in (step..count).step_by(2 * half) {
                let odd = even + half;
                let x = real[odd] * cosine - imaginary[odd] * sine;
                let y = real[odd] * sine + imaginary[odd] * cosine;
                (real[odd], imaginary[odd]) = (real[even] - x, imaginary[even] - y);
                (real[even], imaginary[even]) = (real[even] + x, imaginary[even] + y);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, strength: f32) -> [f32; WINDOW] {
        std::array::from_fn(|at| strength * (TAU * hertz * at as f32 / 48_000.0).sin())
    }

    /// The levels after everything has settled.
    fn levels(sound: &[f32; WINDOW]) -> Vec<u8> {
        let mut meter = Meter::default();
        (0..30).map(|_| meter.read(sound, 48_000)).last().unwrap()
    }

    #[test]
    fn a_tone_lights_its_own_band() {
        assert_eq!(levels(&[0.0; WINDOW]), [0; BANDS]);
        let loudest = |hertz| {
            let levels = levels(&tone(hertz, 0.5));
            (0..BANDS).max_by_key(|band| levels[*band]).unwrap()
        };
        // Each band is about 1.42 times as high as the one before.
        assert_eq!((loudest(30.0), loudest(1_000.0), loudest(11_000.0)), (0, 8, 15));
    }

    #[test]
    fn levels_match_the_decibels_that_browsers_show() {
        // A full tone reads as 0.42 / 2 in a Blackman window: -13.6 decibels.
        let tone = |decibels: f32| tone(1_007.8, 10f32.powf((decibels + 13.56) / 20.0));
        let level = |decibels| i32::from(*levels(&tone(decibels)).iter().max().unwrap());
        assert!((level(-48.0) - 50).abs() <= 1, "{}", level(-48.0));
        assert!((level(-24.0) - 90).abs() <= 1, "{}", level(-24.0));
        assert_eq!(level(-13.0), 100);
        assert_eq!(level(-90.0), 0);
    }
}
