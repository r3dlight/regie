//! Two microphones on one instrument, played once: the two files carry the same performance,
//! one a little later than the other since its microphone stood further away, and sometimes the
//! other way up. Mixed as two instruments, their lows partly cancel and each is treated for
//! itself; found, they are set against each other and kept together.

/// How far apart two microphones on one instrument are looked for, in seconds: 5 ms is 1.7 m.
const REACH: f64 = 0.005;
/// Length of a stretch that is compared, in seconds, and how many are.
const STRETCH: f64 = 5.0;
const STRETCHES: usize = 8;
/// The attacks of two microphones on one performance line up at least this well, at a delay that
/// stays within [`STEADY`] seconds along the song: two performances of one part do neither.
/// Choices, from one guitar under two microphones (0.54 to 0.70, within 0.4 ms).
const SAME_ATTACKS: f64 = 0.4;
const STEADY: f64 = 0.001;
/// Under this, the waves of the two files have too little in common for one to be set against
/// the other: only the attacks say they are one performance.
const SAME_WAVE: f64 = 0.3;

/// What two files of one performance have between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// By how many samples the second file is late on the first; negative if it is early. Zero
    /// when the waves say nothing.
    pub lag: i64,
    /// The second file is the other way up.
    pub inverted: bool,
    /// How well the attacks line up, and the waves at that delay: 1 for the same sound.
    pub attacks: f64,
    pub wave: f64,
}

/// Where a file gets louder: its level, smoothed over half a millisecond, where it rises.
fn rises(sound: &[f32], rate: u32) -> Vec<f32> {
    let span = (rate as f64 * 0.0005).round().max(1.0) as usize;
    let keep = (-1.0 / span as f32).exp();
    let mut level = 0.0f32;
    let smooth: Vec<f32> = sound
        .iter()
        .map(|sample| {
            level = keep * level + (1.0 - keep) * sample.abs();
            level
        })
        .collect();
    (0..smooth.len())
        .map(|n| {
            if n >= span {
                (smooth[n] - smooth[n - span]).max(0.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// How alike `first` and `second` are with `second` read `lag` samples later, from −1 to 1.
fn alike(first: &[f32], second: &[f32], from: usize, length: usize, lag: i64) -> f64 {
    let a = &first[from..from + length];
    let b = &second[(from as i64 + lag) as usize..(from as i64 + lag) as usize + length];
    let (mut both, mut one, mut other) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        both += (x * y) as f64;
        one += (x * x) as f64;
        other += (y * y) as f64;
    }
    both / (one * other).sqrt().max(1e-20)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Whether two files are one performance under two microphones, and what stands between them.
pub fn compare(first: &[f32], second: &[f32], rate: u32) -> Option<Found> {
    let reach = (REACH * rate as f64) as i64;
    let length = (STRETCH * rate as f64) as usize;
    let frames = first.len().min(second.len());
    let room = reach as usize + 1;
    if frames < length + 2 * room {
        return None;
    }
    let (up, down) = (rises(first, rate), rises(second, rate));
    let loud = |sound: &[f32]| sound.iter().map(|x| (x * x) as f64).sum::<f64>() / sound.len() as f64;
    let whole = loud(&first[..frames]).min(loud(&second[..frames]));
    let free = frames - length - 2 * room;
    let mut found: Vec<(i64, f64, i64, f64)> = Vec::new();
    for n in 0..STRETCHES {
        let from = room + free * n / (STRETCHES - 1);
        // A stretch where one of the two hardly plays says nothing.
        if loud(&first[from..from + length]).min(loud(&second[from..from + length])) < whole * 0.01 {
            continue;
        }
        let best = |a: &[f32], b: &[f32], lags: &mut dyn Iterator<Item = i64>| {
            lags.map(|lag| (lag, alike(a, b, from, length, lag)))
                .max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
        };
        // The attacks first, four samples at a time, then the waves around where they met.
        let Some((near, attacks)) = best(&up, &down, &mut (-reach..=reach).step_by(4)) else {
            continue;
        };
        let around = (rate as f64 * 0.0005) as i64;
        let (low, high) = ((near - around).max(-reach), (near + around).min(reach));
        let Some((lag, wave)) = best(first, second, &mut (low..=high)) else {
            continue;
        };
        found.push((near, attacks, lag, wave));
    }
    if found.len() < 3 {
        return None;
    }
    let attacks = median(found.iter().map(|stretch| stretch.1).collect());
    let nears: Vec<i64> = found.iter().map(|stretch| stretch.0).collect();
    let wander = (nears.iter().max()? - nears.iter().min()?) as f64 / rate as f64;
    if attacks < SAME_ATTACKS || wander > STEADY {
        return None;
    }
    let wave = median(found.iter().map(|stretch| stretch.3).collect());
    let lag = median(found.iter().map(|stretch| stretch.2 as f64).collect()) as i64;
    let told = wave.abs() >= SAME_WAVE;
    Some(Found {
        lag: if told { lag } else { 0 },
        inverted: told && wave < 0.0,
        attacks,
        wave,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plucked string every 0.4 s, with a noise at each attack: what a guitar gives a microphone.
    fn played(rate: u32, seconds: f64, seed: u32, late: f64) -> Vec<f32> {
        let mut state = seed;
        let mut noise = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let notes = [110.0, 164.8, 220.0, 146.8, 196.0];
        (0..(seconds * rate as f64) as usize)
            .map(|n| {
                let time = n as f64 / rate as f64 - late;
                if time < 0.0 {
                    return 0.0;
                }
                let since = time % 0.4;
                let note = notes[(time / 0.4) as usize % notes.len()];
                let ring = (std::f64::consts::TAU * note * since).sin() * (-since * 6.0).exp();
                let blow = if since < 0.004 { noise() as f64 * 0.5 } else { 0.0 };
                (0.5 * ring + blow) as f32
            })
            .collect()
    }

    #[test]
    fn a_second_microphone_late_and_upside_down_is_found_as_such() {
        let rate = 48_000;
        let first = played(rate, 30.0, 1, 0.0);
        let second: Vec<f32> = (0..first.len())
            .map(|n| if n >= 52 { -0.7 * first[n - 52] } else { 0.0 })
            .collect();
        let found = compare(&first, &second, rate).expect("one performance");
        assert_eq!(found.lag, 52);
        assert!(found.inverted);
        assert!(found.wave < -0.9 && found.attacks > 0.9);
        // The same the right way up, and early.
        let found = compare(&second, &first, rate).expect("one performance");
        assert_eq!((found.lag, found.inverted), (-52, true));
    }

    #[test]
    fn two_performances_of_one_part_are_not_one() {
        let rate = 48_000;
        let first = played(rate, 30.0, 1, 0.0);
        // The same part played again: other noises, and a hand that is 8 ms late.
        let again = played(rate, 30.0, 7, 0.008);
        assert_eq!(compare(&first, &again, rate), None);
        assert_eq!(compare(&first, &vec![0.0; first.len()], rate), None);
    }
}
