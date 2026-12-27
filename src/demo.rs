//! A small synthetic song, badly balanced on purpose: stems to try the tool on, and to test it.
//!
//! Nothing in it is meant to sound good. It has what a mix has to deal with: a voice that is too
//! quiet in the verses and louder in the chorus, with rumble under it; two guitars that sit where
//! the voice lives; a bass and a kick drum that share the bottom; a stereo piano.

use crate::filters::{Biquad, Coeffs};
use crate::wav::{self, Audio};
use std::f64::consts::TAU;
use std::path::Path;

pub const RATE: u32 = 48_000;
const BEAT: f64 = 0.6;
/// The tempo of the song.
pub const BPM: f64 = 60.0 / BEAT;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 as f64 / u32::MAX as f64 * 2.0 - 1.0
    }
}

/// A sawtooth made of its first harmonics under `top` hertz: no aliasing.
fn saw(frequency: f64, time: f64, top: f64) -> f64 {
    let count = (top / frequency) as usize;
    (1..=count)
        .map(|n| (TAU * frequency * n as f64 * time).sin() / n as f64)
        .sum::<f64>()
        * 0.6
}

/// Whether the song is in its chorus: the middle third.
fn chorus(time: f64, seconds: f64) -> bool {
    (seconds / 3.0..seconds * 2.0 / 3.0).contains(&time)
}

fn track(seconds: f64, mut sample: impl FnMut(f64) -> f64) -> Vec<f32> {
    (0..(seconds * RATE as f64) as usize)
        .map(|n| sample(n as f64 / RATE as f64) as f32)
        .collect()
}

fn mono(name: &str, samples: Vec<f32>) -> (String, Audio) {
    (
        name.to_string(),
        Audio {
            channels: vec![samples],
            rate: RATE,
        },
    )
}

/// The stems, by name, for a song of this many seconds.
pub fn stems(seconds: f64) -> Vec<(String, Audio)> {
    let rate = RATE as f64;
    // Four chords, two beats each: roots for the bass, and the notes above.
    let roots = [55.0, 65.41, 49.0, 73.42];
    let chord = |time: f64| (time / (2.0 * BEAT)) as usize % 4;

    let kick = track(seconds, |time| {
        let since = time % (2.0 * BEAT);
        let pitch = 50.0 + 70.0 * (-since * 30.0).exp();
        0.7 * (TAU * pitch * since).sin() * (-since * 14.0).exp()
    });

    let mut noise = Noise(1);
    let mut snare_filter = Biquad::new(Coeffs::high_pass(rate, 1_200.0, 0.7));
    let snare = track(seconds, |time| {
        let since = (time + BEAT) % (2.0 * BEAT);
        let body = 0.4 * (TAU * 190.0 * since).sin() * (-since * 25.0).exp();
        body + 0.3 * snare_filter.process(noise.next()) * (-since * 18.0).exp()
    });

    let mut noise = Noise(2);
    let mut hat_filter = Biquad::new(Coeffs::high_pass(rate, 7_000.0, 0.7));
    let hat = track(seconds, |time| {
        0.15 * hat_filter.process(noise.next()) * (-(time % (BEAT / 2.0)) * 60.0).exp()
    });

    let bass = track(seconds, |time| {
        let since = time % BEAT;
        0.5 * saw(roots[chord(time)], time, 900.0) * (0.4 + 0.6 * (-since * 4.0).exp())
    });

    // Two guitars, strummed, with most of their weight between 1 and 3 kHz.
    let guitar = |detune: f64, shift: f64| {
        let mut presence = Biquad::new(Coeffs::bell(rate, 2_000.0, 0.8, 9.0));
        track(seconds, move |time| {
            let root = roots[chord(time)] * 4.0 * detune;
            let since = (time + shift) % (BEAT / 2.0);
            let notes = saw(root, time, 5_000.0) + saw(root * 1.5, time, 5_000.0) + saw(root * 1.26, time, 5_000.0);
            0.07 * presence.process(notes) * (0.3 + 0.7 * (-since * 6.0).exp())
        })
    };

    // A stereo piano: the same notes, struck a little apart on each side.
    let piano = |delay: f64, tilt: f64| {
        track(seconds, move |time| {
            let since = (time + delay) % (2.0 * BEAT);
            let root = roots[chord(time)] * 8.0 * 1.002;
            let tone = |f: f64| {
                (TAU * f * time).sin() + tilt * (TAU * 2.0 * f * time).sin() + 0.2 * (TAU * 3.0 * f * time).sin()
            };
            0.12 * (tone(root) + tone(root * 1.5)) * (-since * 3.0).exp()
        })
    };

    // A voice: a buzz through three formants, in phrases of three beats out of four, far too
    // quiet in the verses, with rumble under it.
    let voice = |pitch: f64, verse: f64, refrain: f64| {
        let mut formants = [
            Biquad::new(Coeffs::bell(rate, 700.0, 6.0, 18.0)),
            Biquad::new(Coeffs::bell(rate, 1_200.0, 6.0, 15.0)),
            Biquad::new(Coeffs::bell(rate, 2_600.0, 6.0, 14.0)),
        ];
        track(seconds, move |time| {
            let phrase = time % (4.0 * BEAT);
            let singing = if phrase < 3.0 * BEAT {
                (phrase * 20.0).min(1.0) * ((3.0 * BEAT - phrase) * 20.0).min(1.0)
            } else {
                0.0
            };
            let note = pitch * [1.0, 1.122, 1.26, 1.122][(time / BEAT) as usize % 4];
            let vibrato = 1.0 + 0.004 * (TAU * 5.5 * time).sin();
            let buzz = saw(note * vibrato, time, 6_000.0);
            let sung = formants.iter_mut().fold(buzz, |x, formant| formant.process(x));
            let level = if chorus(time, seconds) { refrain } else { verse };
            level * sung * singing + 0.02 * (TAU * 28.0 * time).sin()
        })
    };

    vec![
        mono("01 Kick", kick),
        mono("02 Snare", snare),
        mono("03 HiHat", hat),
        mono("04 Basse", bass),
        mono("05 Guitare rythmique", guitar(0.996, 0.0)),
        mono("06 Guitare solo", guitar(1.003, 0.07)),
        (
            "07 Piano".to_string(),
            Audio {
                channels: vec![piano(0.0, 0.5), piano(0.012, 0.3)],
                rate: RATE,
            },
        ),
        mono("08 Voix", voice(220.0, 0.03, 0.06)),
        mono("09 Choeurs", voice(277.2, 0.0, 0.02)),
    ]
}

/// Writes the stems as WAV files into `folder`.
pub fn write(folder: &Path, seconds: f64) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, audio) in stems(seconds) {
        wav::write(&folder.join(format!("{name}.wav")), &audio)?;
    }
    Ok(())
}
