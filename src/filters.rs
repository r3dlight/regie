//! Second-order filters: those of an equaliser, and the two of the loudness measure.

use std::f64::consts::PI;

/// Coefficients of a second-order section, normalised so that `a0` is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coeffs {
    pub b: [f64; 3],
    pub a: [f64; 2],
}

impl Coeffs {
    /// High-pass, 12 dB per octave. A `q` of 0.707 has no bump at the corner.
    pub fn high_pass(rate: f64, frequency: f64, q: f64) -> Self {
        let (cosine, alpha) = angle(rate, frequency, q);
        let a0 = 1.0 + alpha;
        Self {
            b: [
                (1.0 + cosine) / 2.0 / a0,
                -(1.0 + cosine) / a0,
                (1.0 + cosine) / 2.0 / a0,
            ],
            a: [-2.0 * cosine / a0, (1.0 - alpha) / a0],
        }
    }

    /// Bell of `gain_db` at `frequency`; the higher `q`, the narrower.
    pub fn bell(rate: f64, frequency: f64, q: f64, gain_db: f64) -> Self {
        let (cosine, alpha) = angle(rate, frequency, q);
        let amount = 10f64.powf(gain_db / 40.0);
        let a0 = 1.0 + alpha / amount;
        Self {
            b: [
                (1.0 + alpha * amount) / a0,
                -2.0 * cosine / a0,
                (1.0 - alpha * amount) / a0,
            ],
            a: [-2.0 * cosine / a0, (1.0 - alpha / amount) / a0],
        }
    }

    /// Shelf of `gain_db` above `frequency` (`high`) or below it, with the gentlest slope that has
    /// no bump.
    pub fn shelf(rate: f64, frequency: f64, gain_db: f64, high: bool) -> Self {
        let (cosine, alpha) = angle(rate, frequency, std::f64::consts::FRAC_1_SQRT_2);
        let amount = 10f64.powf(gain_db / 40.0);
        let root = 2.0 * amount.sqrt() * alpha;
        // The two shelves are mirror images: the sign of the cosine terms turns one into the other.
        let side = if high { -1.0 } else { 1.0 };
        let (more, less) = (amount + 1.0, amount - 1.0);
        let a0 = more + side * less * cosine + root;
        Self {
            b: [
                amount * (more - side * less * cosine + root) / a0,
                side * 2.0 * amount * (less - side * more * cosine) / a0,
                amount * (more - side * less * cosine - root) / a0,
            ],
            a: [
                -side * 2.0 * (less + side * more * cosine) / a0,
                (more + side * less * cosine - root) / a0,
            ],
        }
    }

    /// Gain at `frequency`, in decibels.
    pub fn gain_db(&self, rate: f64, frequency: f64) -> f64 {
        let w = 2.0 * PI * frequency / rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let top = (self.b[0] + self.b[1] * c1 + self.b[2] * c2).hypot(self.b[1] * s1 + self.b[2] * s2);
        let bottom = (1.0 + self.a[0] * c1 + self.a[1] * c2).hypot(self.a[0] * s1 + self.a[1] * s2);
        20.0 * (top / bottom).max(1e-12).log10()
    }
}

fn angle(rate: f64, frequency: f64, q: f64) -> (f64, f64) {
    let w = 2.0 * PI * frequency.clamp(1.0, rate * 0.49) / rate;
    (w.cos(), w.sin() / (2.0 * q.max(0.05)))
}

/// A filter and its memory (transposed direct form II).
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    coeffs: Coeffs,
    s1: f64,
    s2: f64,
}

impl Biquad {
    pub fn new(coeffs: Coeffs) -> Self {
        Self {
            coeffs,
            s1: 0.0,
            s2: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.coeffs.b[0] * x + self.s1;
        self.s1 = self.coeffs.b[1] * x - self.coeffs.a[0] * y + self.s2;
        self.s2 = self.coeffs.b[2] * x - self.coeffs.a[1] * y;
        y
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shelf_gives_its_gain_on_its_side_and_nothing_on_the_other() {
        for (gain, high) in [(4.0, true), (-3.0, true), (2.5, false), (-6.0, false)] {
            let shelf = Coeffs::shelf(48_000.0, 1_000.0, gain, high);
            let (far, other) = if high { (16_000.0, 40.0) } else { (40.0, 16_000.0) };
            assert!((shelf.gain_db(48_000.0, far) - gain).abs() < 0.1, "{gain} {high}");
            assert!(shelf.gain_db(48_000.0, other).abs() < 0.1, "{gain} {high}");
            assert!(
                (shelf.gain_db(48_000.0, 1_000.0) - gain / 2.0).abs() < 0.1,
                "{gain} {high}"
            );
        }
    }

    use super::*;

    #[test]
    fn a_high_pass_is_three_decibels_down_at_its_corner_and_flat_above() {
        let filter = Coeffs::high_pass(48_000.0, 100.0, std::f64::consts::FRAC_1_SQRT_2);
        assert!((filter.gain_db(48_000.0, 100.0) + 3.01).abs() < 0.05);
        assert!(filter.gain_db(48_000.0, 1_000.0).abs() < 0.01);
        assert!((filter.gain_db(48_000.0, 50.0) + 12.3).abs() < 0.3);
    }

    #[test]
    fn a_bell_has_its_gain_at_its_centre_and_none_far_from_it() {
        let filter = Coeffs::bell(44_100.0, 2_500.0, 1.4, -3.0);
        assert!((filter.gain_db(44_100.0, 2_500.0) + 3.0).abs() < 0.01);
        assert!(filter.gain_db(44_100.0, 100.0).abs() < 0.05);
        assert!(filter.gain_db(44_100.0, 15_000.0).abs() < 0.3);
    }

    #[test]
    fn the_filter_does_what_its_curve_says() {
        let rate = 48_000.0;
        let coeffs = Coeffs::bell(rate, 1_000.0, 2.0, -6.0);
        let mut filter = Biquad::new(coeffs);
        let (mut input, mut output) = (0.0, 0.0);
        for n in 0..48_000 {
            let x = (2.0 * PI * 1_000.0 * n as f64 / rate).sin();
            let y = filter.process(x);
            if n >= 24_000 {
                input += x * x;
                output += y * y;
            }
        }
        assert!((10.0 * (output / input).log10() + 6.0).abs() < 0.01);
    }
}
