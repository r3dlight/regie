//! A song whose mix is liked, measured, to hold the mix against: how its sound is shared out from
//! the lows to the highs, how wide it is, how far its loudness ranges and how far its peaks stand
//! above it. Only these figures are kept, never the sound.
//!
//! The song comes from a file, or is listened to while something else plays it, see
//! [`crate::listen`]. Nothing here says how loud the reference is: a stream is not played at the
//! level of its master, and the mix is not judged on that.

use crate::loudness::{self, Measure};
use crate::report::Lang;
use crate::spectrum::{self, BANDS};
use crate::wav::{self, Audio};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The bands the two are held against each other in: from 50 Hz to 12.5 kHz. Under, few
/// speakers and few songs have anything; above, a stream that was compressed has lost some.
pub const COMPARED: (usize, usize) = (3, 27);
/// A stretch more than this far under the loudest of the song is not the song. In decibels.
const GATE_DB: f64 = 40.0;
/// Seconds the loudness is read over for its range, as the recommendation EBU R 128 has it.
const SHORT_TERM_TENTHS: usize = 30;
/// Less than this is not a song to judge a mix on. In seconds.
pub const LEAST_SECONDS: f64 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub seconds: f64,
    /// Share of the sound in each third of an octave, in decibels under the whole of what is
    /// compared.
    pub tones: [f32; BANDS],
    /// What differs between left and right against what they share, in decibels: about −60 for
    /// one channel, −12 for a usual mix, 0 when they have nothing in common.
    pub width_db: f64,
    /// How far the loudness ranges over the song, in LU: between the tenth and the ninety-fifth
    /// hundredth of the loudness read over three seconds.
    pub range_lu: f64,
    /// How far the highest sample stands above the loudness, in decibels: low for a dense
    /// master, high for one that was left its peaks.
    pub crest_db: f64,
}

impl Profile {
    /// Measures a song. `None` for silence or for less than [`LEAST_SECONDS`].
    pub fn of(name: &str, audio: &Audio) -> Option<Profile> {
        if audio.seconds() < LEAST_SECONDS {
            return None;
        }
        let frames = spectrum::bands(&audio.channels, audio.rate);
        let whole = |frame: &[f32; BANDS]| frame.iter().map(|power| *power as f64).sum::<f64>();
        let loudest = frames.iter().map(whole).fold(0.0, f64::max);
        if loudest <= 0.0 {
            return None;
        }
        let gate = loudest * 10f64.powf(-GATE_DB / 10.0);
        let mut total = [0.0f64; BANDS];
        for frame in frames.iter().filter(|frame| whole(frame) > gate) {
            for (sum, power) in total.iter_mut().zip(frame.iter()) {
                *sum += *power as f64;
            }
        }
        let compared: f64 = total[COMPARED.0..=COMPARED.1].iter().sum();
        if compared <= 0.0 {
            return None;
        }
        let mut tones = [0.0f32; BANDS];
        for (tone, power) in tones.iter_mut().zip(total) {
            *tone = (10.0 * (power / compared).max(1e-12).log10()) as f32;
        }

        let (mut middle, mut side) = (0.0f64, 0.0f64);
        match audio.channels.as_slice() {
            [left, right, ..] => {
                for (l, r) in left.iter().zip(right) {
                    middle += ((l + r) as f64).powi(2);
                    side += ((l - r) as f64).powi(2);
                }
            }
            _ => middle = 1.0,
        }
        let width_db = (10.0 * (side / middle.max(1e-30)).max(1e-6).log10()).min(20.0);

        let power = loudness::weighted_power(&audio.channels, audio.rate, Measure::PROGRAMME);
        let integrated = loudness::integrated(&power, Measure::PROGRAMME)?;
        let mut short: Vec<f64> = loudness::windows(&power, SHORT_TERM_TENTHS)
            .into_iter()
            .skip(SHORT_TERM_TENTHS - 1)
            .map(loudness::lufs)
            .filter(|level| *level > integrated - 20.0)
            .collect();
        short.sort_by(f64::total_cmp);
        let at = |share: f64| short[((short.len() - 1) as f64 * share).round() as usize];
        let range_lu = if short.is_empty() { 0.0 } else { at(0.95) - at(0.10) };
        let peak = audio
            .channels
            .iter()
            .flatten()
            .fold(0f32, |peak, sample| peak.max(sample.abs()));
        let crest_db = 20.0 * (peak.max(1e-9) as f64).log10() - integrated;

        Some(Profile {
            name: name.to_string(),
            seconds: audio.seconds(),
            tones,
            width_db,
            range_lu,
            crest_db,
        })
    }

    /// The profile as it is kept: a few lines of text.
    fn to_text(&self) -> String {
        let tones: Vec<String> = self.tones.iter().map(|tone| format!("{tone:.2}")).collect();
        format!(
            "name={}\nseconds={:.1}\nwidth_db={:.2}\nrange_lu={:.2}\ncrest_db={:.2}\ntones={}\n",
            self.name.replace('\n', " "),
            self.seconds,
            self.width_db,
            self.range_lu,
            self.crest_db,
            tones.join(" ")
        )
    }

    fn from_text(text: &str) -> Option<Profile> {
        let value = |key: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
                .map(str::trim)
        };
        let number = |key: &str| value(key)?.parse::<f64>().ok();
        let read: Vec<f32> = value("tones")?
            .split_whitespace()
            .map(|tone| tone.parse().ok())
            .collect::<Option<_>>()?;
        Some(Profile {
            name: value("name")?.to_string(),
            seconds: number("seconds")?,
            tones: read.try_into().ok()?,
            width_db: number("width_db")?,
            range_lu: number("range_lu")?,
            crest_db: number("crest_db")?,
        })
    }
}

/// Where the mix stands against the reference: the mix minus the reference, everywhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    /// By third of an octave, in decibels; zero outside [`COMPARED`].
    pub tones: [f32; BANDS],
    pub width_db: f64,
    pub range_lu: f64,
    pub crest_db: f64,
}

/// The four parts of the spectrum the gap is told in: the first and last band of each.
pub const ZONES: [(usize, usize); 4] = [(3, 6), (7, 13), (14, 22), (23, 27)];

/// A gap under these says nothing: two masters of the same song differ by as much. In decibels
/// and in LU.
const TONE_WORTH: f64 = 1.5;
const OTHER_WORTH: f64 = 2.0;

impl Gap {
    pub fn between(mix: &Profile, reference: &Profile) -> Gap {
        let mut tones = [0.0f32; BANDS];
        for band in COMPARED.0..=COMPARED.1 {
            tones[band] = mix.tones[band] - reference.tones[band];
        }
        Gap {
            tones,
            width_db: mix.width_db - reference.width_db,
            range_lu: mix.range_lu - reference.range_lu,
            crest_db: mix.crest_db - reference.crest_db,
        }
    }

    /// The gap over one of the [`ZONES`], in decibels, to the half: the sound of the mix there
    /// against that of the reference.
    pub fn zone(&self, mix: &Profile, reference: &Profile, zone: usize) -> f64 {
        let (from, to) = ZONES[zone];
        let held = |profile: &Profile| -> f64 {
            profile.tones[from..=to]
                .iter()
                .map(|tone| 10f64.powf(*tone as f64 / 10.0))
                .sum()
        };
        let gap = 10.0 * (held(mix) / held(reference).max(1e-12)).max(1e-12).log10();
        (gap * 2.0).round() / 2.0
    }

    /// What is worth saying, in sentences; nothing when the mix is close everywhere.
    pub fn advice(&self, lang: Lang, mix: &Profile, reference: &Profile) -> Vec<String> {
        let mut lines = Vec::new();
        let names = [
            lang.pick("Graves (sous 120 Hz)", "Lows (under 120 Hz)"),
            lang.pick("Bas-médiums (120 à 500 Hz)", "Low mids (120 to 500 Hz)"),
            lang.pick("Médiums (500 Hz à 4 kHz)", "Mids (500 Hz to 4 kHz)"),
            lang.pick("Aigus (au-dessus de 4 kHz)", "Highs (above 4 kHz)"),
        ];
        for (zone, name) in names.into_iter().enumerate() {
            let gap = self.zone(mix, reference, zone);
            if gap.abs() >= TONE_WORTH {
                lines.push(format!(
                    "{name} : {} dB {}",
                    lang.plain(gap.abs()),
                    if gap > 0.0 {
                        lang.pick("de plus que la référence", "more than the reference")
                    } else {
                        lang.pick("de moins que la référence", "less than the reference")
                    }
                ));
            }
        }
        if self.width_db.abs() >= OTHER_WORTH {
            lines.push(
                if self.width_db > 0.0 {
                    lang.pick(
                        "Largeur : le mix est plus large que la référence ; vérifiez qu'il tient en mono.",
                        "Width: the mix is wider than the reference; check that it holds in mono.",
                    )
                } else {
                    lang.pick(
                        "Largeur : le mix est plus étroit que la référence ; il y a de la place sur les côtés.",
                        "Width: the mix is narrower than the reference; there is room on the sides.",
                    )
                }
                .to_string(),
            );
        }
        if self.range_lu.abs() >= OTHER_WORTH {
            lines.push(format!(
                "{} {} LU {}",
                lang.pick(
                    "Nuances : le volume du mix varie de",
                    "Dynamics: the loudness of the mix ranges"
                ),
                lang.plain((self.range_lu.abs() * 2.0).round() / 2.0),
                if self.range_lu > 0.0 {
                    lang.pick(
                        "de plus que celui de la référence : un suivi du fader plus ample le resserrerait.",
                        "more than that of the reference: deeper fader moves would even it out.",
                    )
                } else {
                    lang.pick(
                        "de moins que celui de la référence : le morceau respire moins.",
                        "less than that of the reference: the song breathes less.",
                    )
                }
            ));
        }
        if self.crest_db >= OTHER_WORTH {
            lines.push(format!(
                "{} {} dB {}",
                lang.pick(
                    "Densité : les crêtes du mix dépassent de",
                    "Density: the peaks of the mix stand"
                ),
                lang.plain((self.crest_db * 2.0).round() / 2.0),
                lang.pick(
                    "de plus que celles de la référence. C'est normal avant le mastering, qui s'en charge.",
                    "higher than those of the reference. That is expected before mastering, which sees to it.",
                )
            ));
        }
        lines
    }
}

/// What a proposal would change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lever {
    /// One of the [`ZONES`]: decibels to give the whole mix there.
    Tone(usize),
    /// How far the faders follow: what to add to the depth of the rides, 1 being the usual.
    Ride,
}

/// A change to the mix that would bring it towards the reference: to take or to leave.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub lever: Lever,
    pub change: f64,
    pub text: String,
}

/// The most one proposal moves a part of the spectrum, in decibels: a step towards the
/// reference, measured again before the next.
const TONE_STEP: f64 = 3.0;
const RIDE_STEP: f64 = 0.25;

impl Lever {
    /// What the lever is, and what it moves in the mix.
    pub fn name(self, lang: Lang) -> &'static str {
        match self {
            Lever::Tone(0) => lang.pick("Graves : étagère sous 110 Hz", "Lows: shelf under 110 Hz"),
            Lever::Tone(1) => lang.pick("Bas-médiums : cloche à 250 Hz", "Low mids: bell at 250 Hz"),
            Lever::Tone(2) => lang.pick("Médiums : cloche à 1,4 kHz", "Mids: bell at 1.4 kHz"),
            Lever::Tone(_) => lang.pick("Aigus : étagère au-dessus de 4,5 kHz", "Highs: shelf above 4.5 kHz"),
            Lever::Ride => lang.pick(
                "Nuances : ampleur du suivi du fader",
                "Dynamics: depth of the fader moves",
            ),
        }
    }
}

impl Gap {
    /// What could be changed in the mix to bring it towards the reference, where they differ
    /// enough to be worth it. The width and the height of the peaks are told by
    /// [`Gap::advice`] and have no proposal: the first is a matter of arrangement and of pans
    /// that are the mixer's to choose, the second of mastering.
    pub fn proposals(&self, lang: Lang, mix: &Profile, reference: &Profile) -> Vec<Proposal> {
        let mut proposals = Vec::new();
        for zone in 0..ZONES.len() {
            let name = Lever::Tone(zone).name(lang);
            let gap = self.zone(mix, reference, zone);
            if gap.abs() >= TONE_WORTH {
                let change = (-gap).clamp(-TONE_STEP, TONE_STEP);
                proposals.push(Proposal {
                    lever: Lever::Tone(zone),
                    change,
                    text: format!(
                        "{name}, {} dB {}",
                        lang.signed(change),
                        lang.pick("sur toutes les pistes", "on every track")
                    ),
                });
            }
        }
        if self.range_lu.abs() >= OTHER_WORTH {
            let change = if self.range_lu > 0.0 { RIDE_STEP } else { -RIDE_STEP };
            proposals.push(Proposal {
                lever: Lever::Ride,
                change,
                text: if change > 0.0 {
                    lang.pick(
                        "Nuances : suivi du fader plus ample (+25 %), pour resserrer le volume",
                        "Dynamics: deeper fader moves (+25 %), to even the loudness out",
                    )
                } else {
                    lang.pick(
                        "Nuances : suivi du fader moins ample (−25 %), pour laisser respirer",
                        "Dynamics: shallower fader moves (−25 %), to let the song breathe",
                    )
                }
                .to_string(),
            });
        }
        proposals
    }
}

/// A name that can be the name of a file.
fn slug(name: &str) -> String {
    let kept: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let kept = kept.trim_matches('-').to_lowercase();
    if kept.is_empty() {
        "reference".to_string()
    } else {
        kept
    }
}

/// Where the references are kept: in the data of the user, so that one measured once serves
/// every song.
pub fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(base.join("regie").join("references"))
}

/// Keeps a profile in `folder`, in place of one of the same name.
pub fn save(folder: &Path, profile: &Profile) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(format!("{}.txt", slug(&profile.name)));
    std::fs::write(&path, profile.to_text())?;
    Ok(path)
}

/// The profiles kept in `folder`, by name.
pub fn list(folder: &Path) -> Vec<Profile> {
    let mut found: Vec<Profile> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "txt"))
        .filter_map(|entry| Profile::from_text(&std::fs::read_to_string(entry.path()).ok()?))
        .collect();
    found.sort_by_key(|profile| profile.name.to_lowercase());
    found
}

pub fn remove(folder: &Path, name: &str) -> std::io::Result<()> {
    std::fs::remove_file(folder.join(format!("{}.txt", slug(name))))
}

/// Reads a song from a file: a WAV file as it is, anything else through `ffmpeg` if it is
/// installed. The error is a sentence.
pub fn read(path: &Path, lang: Lang) -> Result<Audio, String> {
    let wav = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
    if wav {
        if let Ok(audio) = wav::read(path) {
            return Ok(audio);
        }
    }
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-ac", "2", "-ar", "48000", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| {
            lang.pick(
                "Ce fichier n'est pas un WAV lisible, et ffmpeg n'est pas installé pour lire les autres formats.",
                "This file is not a WAV that can be read, and ffmpeg is not installed to read other formats.",
            )
            .to_string()
        })?;
    if !decoded.status.success() || decoded.stdout.len() < 8 {
        return Err(lang
            .pick(
                "Ce fichier n'a pas pu être lu comme du son.",
                "This file could not be read as sound.",
            )
            .to_string());
    }
    Ok(interleaved(&decoded.stdout, 48_000))
}

/// Sound from 32-bit floats, left and right in turn.
pub fn interleaved(bytes: &[u8], rate: u32) -> Audio {
    let frames = bytes.len() / 8;
    let mut channels = vec![Vec::with_capacity(frames), Vec::with_capacity(frames)];
    for frame in bytes.chunks_exact(8) {
        channels[0].push(f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]));
        channels[1].push(f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]));
    }
    Audio { channels, rate }
}

/// The comparison as the report gives it.
pub fn lines(lang: Lang, mix: &Profile, reference: &Profile) -> Vec<String> {
    let gap = Gap::between(mix, reference);
    let mut lines = vec![format!(
        "{} « {} » ({}:{:02})",
        lang.pick("Référence :", "Reference:"),
        reference.name,
        (reference.seconds / 60.0) as u32,
        (reference.seconds % 60.0) as u32
    )];
    let advice = gap.advice(lang, mix, reference);
    if advice.is_empty() {
        lines.push(
            lang.pick(
                "    Le mix en est proche partout : équilibre, largeur et nuances.",
                "    The mix is close to it everywhere: balance, width and dynamics.",
            )
            .to_string(),
        );
    }
    lines.extend(advice.into_iter().map(|line| format!("    {line}")));
    let proposals = gap.proposals(lang, mix, reference);
    if !proposals.is_empty() {
        lines.push(
            lang.pick("  Pour s'en rapprocher :", "  To come closer to it:")
                .to_string(),
        );
        lines.extend(proposals.iter().map(|proposal| format!("    {}", proposal.text)));
        let mut tone = [0.0; 4];
        for proposal in &proposals {
            if let Lever::Tone(zone) = proposal.lever {
                tone[zone] = proposal.change;
            }
        }
        if tone != [0.0; 4] {
            lines.push(format!(
                "    {} --tone {}",
                lang.pick("Pour appliquer le timbre :", "To apply the tone:"),
                tone.map(|gain| format!("{gain}")).join(",")
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise for `seconds`, the left and right sharing `shared` of it, lows or highs taken off.
    fn song(seconds: f64, shared: f32, dark: bool, swell: bool) -> Audio {
        let rate = 48_000u32;
        let frames = (seconds * rate as f64) as usize;
        let mut seed = 3u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 8_388_608.0 - 1.0
        };
        let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
        let (mut kept_l, mut kept_r) = (0.0f32, 0.0f32);
        for n in 0..frames {
            let (both, a, b) = (noise(), noise(), noise());
            let (mut l, mut r) = (shared * both + (1.0 - shared) * a, shared * both + (1.0 - shared) * b);
            if dark {
                kept_l += 0.05 * (l - kept_l);
                kept_r += 0.05 * (r - kept_r);
                (l, r) = (kept_l * 4.0, kept_r * 4.0);
            }
            let level = if swell && (n / (rate as usize * 5)) % 2 == 0 {
                0.05
            } else {
                0.25
            };
            left.push(l * level);
            right.push(r * level);
        }
        Audio {
            channels: vec![left, right],
            rate,
        }
    }

    #[test]
    fn a_song_held_against_itself_shows_no_gap_whatever_its_level() {
        let audio = song(30.0, 0.7, false, false);
        let mut quiet = audio.clone();
        for sample in quiet.channels.iter_mut().flatten() {
            *sample *= 0.25;
        }
        let (mix, reference) = (Profile::of("mix", &quiet).unwrap(), Profile::of("ref", &audio).unwrap());
        let gap = Gap::between(&mix, &reference);
        assert!(gap.tones.iter().all(|tone| tone.abs() < 0.05), "{:?}", gap.tones);
        assert!(gap.width_db.abs() < 0.05 && gap.range_lu.abs() < 0.05 && gap.crest_db.abs() < 0.05);
        assert!(gap.advice(Lang::Fr, &mix, &reference).is_empty());
    }

    #[test]
    fn a_dark_narrow_mix_is_told_so() {
        let reference = Profile::of("ref", &song(30.0, 0.5, false, false)).unwrap();
        let mix = Profile::of("mix", &song(30.0, 0.95, true, false)).unwrap();
        let gap = Gap::between(&mix, &reference);
        assert!(
            gap.zone(&mix, &reference, 3) < -6.0,
            "{}",
            gap.zone(&mix, &reference, 3)
        );
        assert!(gap.zone(&mix, &reference, 0) > 3.0);
        assert!(gap.width_db < -6.0, "{}", gap.width_db);
        let advice = gap.advice(Lang::Fr, &mix, &reference);
        assert!(
            advice
                .iter()
                .any(|line| line.starts_with("Aigus") && line.contains("de moins")),
            "{advice:?}"
        );
        assert!(advice.iter().any(|line| line.contains("plus étroit")), "{advice:?}");
    }

    #[test]
    fn what_is_proposed_goes_towards_the_reference_by_steps() {
        let reference = Profile::of("ref", &song(30.0, 0.5, false, false)).unwrap();
        let mix = Profile::of("mix", &song(30.0, 0.5, true, false)).unwrap();
        let gap = Gap::between(&mix, &reference);
        let proposals = gap.proposals(Lang::Fr, &mix, &reference);
        let highs = proposals
            .iter()
            .find(|proposal| proposal.lever == Lever::Tone(3))
            .unwrap();
        assert_eq!(highs.change, 3.0, "a step, not the whole gap at once");
        assert!(highs.text.contains("+3,0 dB"), "{}", highs.text);
        let lows = proposals
            .iter()
            .find(|proposal| proposal.lever == Lever::Tone(0))
            .unwrap();
        assert!(lows.change < 0.0);
        // Nothing to propose against itself.
        assert!(Gap::between(&mix, &mix).proposals(Lang::Fr, &mix, &mix).is_empty());
        let swelling = Profile::of("swelling", &song(40.0, 0.5, false, true)).unwrap();
        let even = Profile::of("even", &song(40.0, 0.5, false, false)).unwrap();
        let ride = Gap::between(&swelling, &even).proposals(Lang::Fr, &swelling, &even);
        assert!(ride
            .iter()
            .any(|proposal| proposal.lever == Lever::Ride && proposal.change > 0.0));
    }

    #[test]
    fn a_song_that_swells_ranges_further() {
        let even = Profile::of("even", &song(40.0, 0.7, false, false)).unwrap();
        let swelling = Profile::of("swelling", &song(40.0, 0.7, false, true)).unwrap();
        assert!(even.range_lu < 1.0, "{}", even.range_lu);
        assert!((swelling.range_lu - 14.0).abs() < 2.0, "{}", swelling.range_lu);
    }

    #[test]
    fn too_short_or_silent_is_no_reference() {
        assert!(Profile::of("short", &song(5.0, 0.7, false, false)).is_none());
        let silent = Audio {
            channels: vec![vec![0.0; 48_000 * 30]; 2],
            rate: 48_000,
        };
        assert!(Profile::of("silent", &silent).is_none());
    }

    #[test]
    fn a_profile_is_kept_and_found_again() {
        let folder = std::env::temp_dir().join(format!("regie-references-{}", std::process::id()));
        let profile = Profile::of("Mon titre / essai", &song(25.0, 0.6, false, false)).unwrap();
        let path = save(&folder, &profile).unwrap();
        assert_eq!(path.file_name().unwrap(), "mon-titre---essai.txt");
        let found = list(&folder);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, profile.name);
        assert!((found[0].width_db - profile.width_db).abs() < 0.01);
        assert!(found[0]
            .tones
            .iter()
            .zip(&profile.tones)
            .all(|(a, b)| (a - b).abs() < 0.01));
        remove(&folder, &profile.name).unwrap();
        assert!(list(&folder).is_empty());
        let _ = std::fs::remove_dir(&folder);
    }
}
