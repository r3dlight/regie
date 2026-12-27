//! What a track holds in each third of an octave, ten times a second.

use crate::loudness::HOP;
use realfft::RealFftPlanner;

/// Third-octave bands from 25 Hz to 16 kHz.
pub const BANDS: usize = 29;

/// Centre of a band, in hertz.
pub fn centre(band: usize) -> f64 {
    1_000.0 * 2f64.powf((band as f64 - 16.0) / 3.0)
}

/// The band a frequency falls in, if any.
pub fn band_of(frequency: f64) -> Option<usize> {
    let band = (3.0 * (frequency / 1_000.0).log2() + 16.0).round();
    (0.0..BANDS as f64).contains(&band).then_some(band as usize)
}

/// Mean square of the sound in each band (all channels added), in each tenth of a second: the
/// same time grid as [`crate::loudness::weighted_power`].
pub fn bands(channels: &[Vec<f32>], rate: u32) -> Vec<[f32; BANDS]> {
    let hop = (rate as f64 * HOP).round() as usize;
    let size = ((rate as f64 * 0.08) as usize).next_power_of_two();
    let frames = channels.first().map_or(0, Vec::len) / hop.max(1);
    let window: Vec<f32> = (0..size)
        .map(|n| 0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / size as f32).cos())
        .collect();
    let scale = 2.0 / (size as f32 * window.iter().map(|w| w * w).sum::<f32>());
    let band_of_bin: Vec<Option<usize>> = (0..=size / 2)
        .map(|bin| band_of(bin as f64 * rate as f64 / size as f64))
        .collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
    let (mut input, mut output) = (fft.make_input_vec(), fft.make_output_vec());
    let mut out = vec![[0.0f32; BANDS]; frames];
    for channel in channels {
        for (frame, slot) in out.iter_mut().enumerate() {
            // The window sits on the middle of its tenth of a second.
            let start = (frame * hop + hop / 2) as isize - (size / 2) as isize;
            for (n, value) in input.iter_mut().enumerate() {
                let at = start + n as isize;
                let sample = if at >= 0 {
                    channel.get(at as usize).copied().unwrap_or(0.0)
                } else {
                    0.0
                };
                *value = sample * window[n];
            }
            fft.process(&mut input, &mut output)
                .expect("buffers of the planned size");
            for (bin, band) in output.iter().zip(&band_of_bin) {
                if let Some(band) = band {
                    slot[*band] += bin.norm_sqr() * scale;
                }
            }
        }
    }
    out
}

/// Decibels of a mean square.
pub fn db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_are_the_standard_thirds_of_an_octave() {
        assert!((centre(0) - 24.8).abs() < 0.1);
        assert!((centre(16) - 1_000.0).abs() < 1e-9);
        assert!((centre(BANDS - 1) - 16_000.0).abs() < 1.0);
        assert_eq!(band_of(1_000.0), Some(16));
        assert_eq!(band_of(1_100.0), Some(16));
        assert_eq!(band_of(1_130.0), Some(17));
        assert_eq!(band_of(10.0), None);
        assert_eq!(band_of(20_000.0), None);
    }

    #[test]
    fn a_sine_lands_in_its_band_with_its_power() {
        for rate in [44_100u32, 48_000, 96_000] {
            let tone: Vec<f32> = (0..rate as usize * 2)
                .map(|n| 0.5 * (std::f32::consts::TAU * 2_000.0 * n as f32 / rate as f32).sin())
                .collect();
            let frames = bands(&[tone], rate);
            assert_eq!(frames.len(), 20);
            let frame = frames[10];
            let band = band_of(2_000.0).unwrap();
            assert!((frame[band] - 0.125).abs() < 0.004, "{rate}: {}", frame[band]);
            let rest: f32 = frame.iter().sum::<f32>() - frame[band];
            assert!(rest < 1e-4, "{rest}");
        }
    }

    #[test]
    fn two_channels_add_their_powers() {
        let tone: Vec<f32> = (0..48_000)
            .map(|n| 0.5 * (std::f32::consts::TAU * 500.0 * n as f32 / 48_000.0).sin())
            .collect();
        let one = bands(std::slice::from_ref(&tone), 48_000)[5][band_of(500.0).unwrap()];
        let two = bands(&[tone.clone(), tone], 48_000)[5][band_of(500.0).unwrap()];
        assert!((two / one - 2.0).abs() < 1e-3);
    }
}
