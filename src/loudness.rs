//! Loudness after ITU-R BS.1770: the K weighting, the 400 ms blocks and the two gates.
//!
//! The filters are those of the recommendation, recomputed for the sample rate from their
//! analogue description (the recommendation only prints their coefficients at 48 kHz).
//!
//! The recommendation was written for whole programmes. On single tracks it reads bright and
//! short sounds too low; Pestana, Reiss and Barbosa ("Loudness measurement of multitrack audio
//! content using modifications of ITU-R BS.1770", AES 134, 2013) found that a shelf of 10 dB
//! in place of 4 and blocks of 280 ms in place of 400 agree better with what listeners hear.
//! [`Measure::TRACK`] is that variant, with blocks of 300 ms.

use crate::filters::{Biquad, Coeffs};
use std::f64::consts::PI;

/// Seconds between two blocks: a block lasts four of them.
pub const HOP: f64 = 0.1;
/// Blocks quieter than this are silence, and count for nothing.
pub const ABSOLUTE_GATE: f64 = -70.0;
const RELATIVE_GATE: f64 = -10.0;

/// Which variant of the measure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    /// Gain of the high shelf, in decibels.
    pub shelf_db: f64,
    /// Length of a block, in tenths of a second.
    pub tenths: usize,
}

impl Measure {
    /// The recommendation as it is: for a whole mix.
    pub const PROGRAMME: Measure = Measure {
        shelf_db: 3.999_843_853_973_347,
        tenths: 4,
    };
    /// The variant for single tracks.
    pub const TRACK: Measure = Measure {
        shelf_db: 10.0,
        tenths: 3,
    };
}

fn shelf(rate: f64, gain_db: f64) -> Coeffs {
    let k = (PI * 1_681.974_450_955_533 / rate).tan();
    let (vh, q) = (10f64.powf(gain_db / 20.0), 0.707_175_236_955_419_6);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / q + k * k;
    Coeffs {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    }
}

fn low_cut(rate: f64) -> Coeffs {
    let k = (PI * 38.135_470_876_024_44 / rate).tan();
    let q = 0.500_327_037_323_877_3;
    let a0 = 1.0 + k / q + k * k;
    Coeffs {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    }
}

/// Mean square of the weighted sound, all channels added, in each tenth of a second.
/// Four of these in a row make a block of the recommendation.
pub fn weighted_power(channels: &[Vec<f32>], rate: u32, measure: Measure) -> Vec<f64> {
    let hop = (rate as f64 * HOP).round() as usize;
    let frames = channels.first().map_or(0, Vec::len);
    let mut out = vec![0.0; frames / hop.max(1)];
    for channel in channels {
        let (mut first, mut second) = (
            Biquad::new(shelf(rate as f64, measure.shelf_db)),
            Biquad::new(low_cut(rate as f64)),
        );
        for (slot, chunk) in out.iter_mut().zip(channel.chunks_exact(hop)) {
            let mut sum = 0.0;
            for &x in chunk {
                let y = second.process(first.process(x as f64));
                sum += y * y;
            }
            *slot += sum / hop as f64;
        }
    }
    out
}

/// Loudness of a mean square, in LUFS.
pub fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.max(1e-12).log10()
}

/// Mean power over windows of `tenths` tenths of a second, one per tenth: the window that ends
/// with each tenth, shorter at the very start.
pub fn windows(power: &[f64], tenths: usize) -> Vec<f64> {
    let mut sum = 0.0;
    (0..power.len())
        .map(|n| {
            sum += power[n];
            if n >= tenths {
                sum -= power[n - tenths];
            }
            sum.max(0.0) / tenths.min(n + 1) as f64
        })
        .collect()
}

/// Integrated loudness in LUFS, gated: silence does not count, nor what is more than 10 LU under
/// the rest. `None` when there is nothing but silence.
pub fn integrated(power: &[f64], measure: Measure) -> Option<f64> {
    let blocks: Vec<f64> = windows(power, measure.tenths)
        .into_iter()
        .skip(measure.tenths - 1)
        .collect();
    let mean = |gate: f64| {
        let kept: Vec<f64> = blocks.iter().copied().filter(|&block| lufs(block) > gate).collect();
        (!kept.is_empty()).then(|| kept.iter().sum::<f64>() / kept.len() as f64)
    };
    let ungated = mean(ABSOLUTE_GATE)?;
    mean((lufs(ungated) + RELATIVE_GATE).max(ABSOLUTE_GATE)).map(lufs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, frequency: f64, peak: f64, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize)
            .map(|n| (peak * (2.0 * PI * frequency * n as f64 / rate as f64).sin()) as f32)
            .collect()
    }

    #[test]
    fn the_filters_are_those_printed_in_the_recommendation_at_48_khz() {
        let shelf = shelf(48_000.0, Measure::PROGRAMME.shelf_db);
        let printed = [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85];
        for (ours, theirs) in shelf.b.iter().zip(printed) {
            assert!((ours - theirs).abs() < 1e-9, "{ours} {theirs}");
        }
        assert!((shelf.a[0] + 1.690_659_293_182_41).abs() < 1e-9);
        assert!((shelf.a[1] - 0.732_480_774_215_85).abs() < 1e-9);
        let low_cut = low_cut(48_000.0);
        assert!((low_cut.a[0] + 1.990_047_454_833_98).abs() < 1e-9);
        assert!((low_cut.a[1] - 0.990_072_250_366_21).abs() < 1e-9);
    }

    #[test]
    fn a_stereo_sine_at_997_hz_reads_its_level_at_every_sample_rate() {
        // The compliance signal of EBU Tech 3341: −23 dBFS in both channels reads −23 LUFS.
        for rate in [44_100, 48_000, 96_000] {
            let tone = sine(rate, 997.0, 10f64.powf(-23.0 / 20.0), 5.0);
            let loudness = integrated(
                &weighted_power(&[tone.clone(), tone], rate, Measure::PROGRAMME),
                Measure::PROGRAMME,
            )
            .unwrap();
            assert!((loudness + 23.0).abs() < 0.1, "{rate}: {loudness}");
        }
    }

    #[test]
    fn silence_between_the_notes_does_not_lower_the_reading() {
        let rate = 48_000;
        let mut sparse = sine(rate, 997.0, 0.1, 2.0);
        sparse.extend(vec![0.0; rate as usize * 6]);
        sparse.extend(sine(rate, 997.0, 0.1, 2.0));
        let steady = sine(rate, 997.0, 0.1, 4.0);
        let sparse = integrated(&weighted_power(&[sparse], rate, Measure::PROGRAMME), Measure::PROGRAMME).unwrap();
        let steady = integrated(&weighted_power(&[steady], rate, Measure::PROGRAMME), Measure::PROGRAMME).unwrap();
        // The blocks that straddle the edges of a note are half empty and still within the gate.
        assert!((sparse - steady).abs() < 0.5, "{sparse} {steady}");
    }

    #[test]
    fn the_lows_weigh_less_than_the_mids() {
        let rate = 48_000;
        let low = integrated(
            &weighted_power(&[sine(rate, 50.0, 0.1, 3.0)], rate, Measure::PROGRAMME),
            Measure::PROGRAMME,
        )
        .unwrap();
        let mid = integrated(
            &weighted_power(&[sine(rate, 1_000.0, 0.1, 3.0)], rate, Measure::PROGRAMME),
            Measure::PROGRAMME,
        )
        .unwrap();
        let high = integrated(
            &weighted_power(&[sine(rate, 3_000.0, 0.1, 3.0)], rate, Measure::PROGRAMME),
            Measure::PROGRAMME,
        )
        .unwrap();
        assert!(low < mid - 3.0 && high > mid + 1.0, "{low} {mid} {high}");
    }

    #[test]
    fn the_variant_for_tracks_reads_a_bright_sound_higher() {
        let rate = 48_000;
        let read = |frequency: f64, measure: Measure| {
            integrated(
                &weighted_power(&[sine(rate, frequency, 0.1, 3.0)], rate, measure),
                measure,
            )
            .unwrap()
        };
        let low = read(100.0, Measure::TRACK) - read(100.0, Measure::PROGRAMME);
        let high = read(8_000.0, Measure::TRACK) - read(8_000.0, Measure::PROGRAMME);
        assert!(low.abs() < 0.2 && (high - 6.0).abs() < 0.5, "{low} {high}");
    }

    #[test]
    fn nothing_but_silence_has_no_loudness() {
        assert_eq!(
            integrated(
                &weighted_power(&[vec![0.0; 96_000]], 48_000, Measure::TRACK),
                Measure::TRACK
            ),
            None
        );
        assert_eq!(integrated(&[], Measure::PROGRAMME), None);
    }
}
