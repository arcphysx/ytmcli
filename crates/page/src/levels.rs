//! Turns a frequency analysis into the bands of the level meter.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

const BANDS: usize = 16;
/// The lowest and highest frequency shown, in hertz.
const RANGE: (f32, f32) = (45.0, 13_000.0);

/// Sums up the analyser's evenly spaced bins the way ears hear: every band
/// covers the same musical interval.
pub fn bands(bins: &[u8], sample_rate: f32) -> Vec<u8> {
    let hertz_per_bin = sample_rate / 2.0 / bins.len().max(1) as f32;
    let edge = |band: usize| {
        let share = band as f32 / BANDS as f32;
        (RANGE.0 * (RANGE.1 / RANGE.0).powf(share) / hertz_per_bin) as usize
    };
    let level = |band: usize| {
        let first = edge(band).min(bins.len().saturating_sub(1));
        let last = edge(band + 1).clamp(first + 1, bins.len().max(first + 1));
        let loudest = bins.get(first..last).into_iter().flatten().max().copied().unwrap_or_default();
        (u16::from(loudest) * 100 / 255) as u8
    };
    (0..BANDS).map(level).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_own_band() {
        let mut bins = vec![0; 1024];
        assert_eq!(bands(&bins, 48_000.0), [0; BANDS]);
        // 94 Hz.
        bins[4] = 255;
        let levels = bands(&bins, 48_000.0);
        assert_eq!(levels.iter().max(), Some(&100));
        assert!(levels.iter().position(|level| *level == 100).unwrap() < 4);
        // Nothing above the range is shown.
        bins = vec![0; 1024];
        bins[1000] = 255;
        assert_eq!(bands(&bins, 48_000.0), [0; BANDS]);
    }
}
