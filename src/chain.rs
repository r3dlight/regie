//! The plugins of a track: which ones it needs, how they are set, and the sound once it has been
//! through them.
//!
//! Nothing here imitates a plugin. The sound goes through the code of Tessiture, Épure and Relief
//! themselves, with the settings that are then written to the project, so that what is measured
//! and heard here is what the host plays, as far as the host loads them as they are written.
//! Without the `plugins` feature nothing is treated and no plugin is written.

use crate::dawproject::Band;
use crate::roles::Role;
use crate::wav::Audio;

/// What is wanted of a voice. The figures behind each are choices, written in [`Recipe::of`]:
/// none comes from a published study, and none has been tuned by ear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Cleaned and held lightly: the take, tidier.
    Natural,
    /// Close, bright and steady, as on a pop record of today.
    Modern,
    /// Round, with a compressor that breathes with the phrase.
    Vintage,
    /// Very close, the breaths kept, the quiet ends of the phrases brought up.
    Intimate,
    /// Speech or rap: firm, every word at the same level.
    Spoken,
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::Natural,
        Style::Modern,
        Style::Vintage,
        Style::Intimate,
        Style::Spoken,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Style::Natural => "natural",
            Style::Modern => "modern",
            Style::Vintage => "vintage",
            Style::Intimate => "intimate",
            Style::Spoken => "spoken",
        }
    }

    pub fn from_key(key: &str) -> Option<Style> {
        Some(match key {
            "natural" | "naturel" | "naturelle" => Style::Natural,
            "modern" | "moderne" | "pop" => Style::Modern,
            "vintage" | "chaud" | "warm" => Style::Vintage,
            "intimate" | "intime" | "close" | "proche" => Style::Intimate,
            "spoken" | "parle" | "parlé" | "rap" | "speech" => Style::Spoken,
            _ => return None,
        })
    }
}

/// How a compressor reads the level; the three styles of Relief.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Clean,
    Velvet,
    Vintage,
}

/// How a compressor is asked to work: everything but its threshold, which is found on the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Squeeze {
    pub reading: Reading,
    pub ratio: f64,
    pub knee_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    /// Gain taken off the loud moments, in decibels (the mean over the sound, each instant
    /// counting for the power it carries): the threshold goes where this is what the compressor
    /// does.
    pub reduction_db: f64,
    /// Most gain given to what is under the threshold, in decibels.
    pub lift_db: f64,
}

/// What a style does to a voice, at an amount of one.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// Most that Épure takes off the noise, the breaths, the sibilants and the pops, in decibels,
    /// and how readily it takes a spike for a mouth click.
    pub noise_db: f64,
    pub breath_db: f64,
    pub sibilance_db: f64,
    pub pop_db: f64,
    pub click: f64,
    pub squeeze: Squeeze,
    /// The colour of the style, on the equaliser.
    pub tone: Vec<Band>,
}

impl Recipe {
    pub fn of(style: Style) -> Recipe {
        let bell = |frequency, gain_db, q| Band::Bell { frequency, q, gain_db };
        let shelf = |frequency, gain_db, high| Band::Shelf {
            frequency,
            gain_db,
            high,
        };
        let squeeze = |reading, ratio, knee_db, attack_ms, release_ms, reduction_db, lift_db| Squeeze {
            reading,
            ratio,
            knee_db,
            attack_ms,
            release_ms,
            reduction_db,
            lift_db,
        };
        match style {
            Style::Natural => Recipe {
                noise_db: 6.0,
                breath_db: 4.0,
                sibilance_db: 4.0,
                pop_db: 12.0,
                click: 0.5,
                squeeze: squeeze(Reading::Velvet, 2.5, 9.0, 15.0, 150.0, 3.0, 0.0),
                tone: Vec::new(),
            },
            Style::Modern => Recipe {
                noise_db: 12.0,
                breath_db: 9.0,
                sibilance_db: 8.0,
                pop_db: 12.0,
                click: 0.6,
                squeeze: squeeze(Reading::Clean, 4.0, 6.0, 5.0, 80.0, 6.0, 0.0),
                tone: vec![
                    bell(300.0, -2.0, 1.0),
                    bell(4_000.0, 2.0, 1.0),
                    shelf(10_000.0, 3.0, true),
                ],
            },
            Style::Vintage => Recipe {
                noise_db: 6.0,
                breath_db: 6.0,
                sibilance_db: 6.0,
                pop_db: 12.0,
                click: 0.5,
                squeeze: squeeze(Reading::Vintage, 3.0, 9.0, 20.0, 250.0, 4.0, 0.0),
                tone: vec![
                    shelf(150.0, 1.5, false),
                    bell(2_500.0, 1.5, 0.8),
                    shelf(9_000.0, -1.5, true),
                ],
            },
            Style::Intimate => Recipe {
                noise_db: 9.0,
                breath_db: 0.0,
                sibilance_db: 5.0,
                pop_db: 12.0,
                click: 0.6,
                squeeze: squeeze(Reading::Velvet, 3.0, 9.0, 10.0, 120.0, 5.0, 3.0),
                tone: vec![bell(250.0, -2.0, 1.0), shelf(12_000.0, 2.5, true)],
            },
            Style::Spoken => Recipe {
                noise_db: 12.0,
                breath_db: 12.0,
                sibilance_db: 6.0,
                pop_db: 12.0,
                click: 0.6,
                squeeze: squeeze(Reading::Clean, 5.0, 6.0, 3.0, 60.0, 7.0, 0.0),
                tone: vec![bell(250.0, -2.0, 1.0), bell(3_000.0, 2.0, 1.0)],
            },
        }
    }

    /// The recipe at another amount: 0 does nothing, 1 is the recipe, up to [`MOST`].
    pub fn at(mut self, amount: f64) -> Recipe {
        let amount = amount.clamp(0.0, MOST);
        let half = |value: f64| (value * amount * 2.0).round() / 2.0;
        self.noise_db = half(self.noise_db).min(30.0);
        self.breath_db = half(self.breath_db).min(30.0);
        self.sibilance_db = half(self.sibilance_db).min(12.0);
        self.pop_db = half(self.pop_db).min(24.0);
        self.squeeze.reduction_db = half(self.squeeze.reduction_db);
        self.squeeze.lift_db = half(self.squeeze.lift_db);
        for band in &mut self.tone {
            match band {
                Band::Bell { gain_db, .. } | Band::Shelf { gain_db, .. } => *gain_db = half(*gain_db),
                Band::HighPass { .. } => {}
            }
        }
        self.tone.retain(
            |band| !matches!(band, Band::Bell { gain_db, .. } | Band::Shelf { gain_db, .. } if *gain_db == 0.0),
        );
        self
    }
}

/// The highest amount of a style.
pub const MOST: f64 = 1.5;

/// How wide the level of a track must range for a compressor to be put on it, in decibels, and
/// how the compressor is asked to work then. `None` for the tracks that are left alone: the
/// drums, whose attacks a compressor set blind would blunt. Choices.
pub fn need(role: Role) -> Option<(f64, Squeeze)> {
    let squeeze = |ratio, attack_ms, release_ms, reduction_db| Squeeze {
        reading: Reading::Velvet,
        ratio,
        knee_db: 9.0,
        attack_ms,
        release_ms,
        reduction_db,
        lift_db: 0.0,
    };
    match role {
        Role::Bass => Some((6.0, squeeze(4.0, 20.0, 120.0, 3.0))),
        Role::Guitar | Role::Keys | Role::Other => Some((10.0, squeeze(2.5, 20.0, 150.0, 2.0))),
        Role::Kick | Role::Snare | Role::Drums | Role::Lead | Role::Backing => None,
    }
}

/// What a plugin was set to do, for the report.
#[derive(Clone, Debug, PartialEq)]
pub enum Summary {
    /// Tessiture: the scale the notes were read in (its root, 0 for C, or `None` for every
    /// semitone), the notes found and those that were moved.
    Tuned {
        root: Option<u8>,
        notes: usize,
        moved: usize,
        strength: f64,
        /// The notes whose shaking pitch was steadied, and by how much of the way.
        steadied: usize,
        steady: f64,
    },
    /// Épure: the most it takes off each thing, in decibels.
    Cleaned {
        noise_db: f64,
        breath_db: f64,
        sibilance_db: f64,
    },
    /// Bobine, on the master: which of its settings, the level sent to the tape and what
    /// comes out, in decibels.
    Taped {
        master: Master,
        input_db: f64,
        output_db: f64,
    },
    /// Tôle: the plate, how long it lasts and how much of it there is.
    Reverbed {
        decay_s: f64,
        predelay_ms: f64,
        mix: f64,
        /// Where the share of the plate moves along the song, in seconds and as a share: less
        /// where the voice is alone. None if it stays put.
        moves: Vec<(f64, f64)>,
    },
    /// Relief.
    Compressed {
        reading: Reading,
        threshold_db: f64,
        ratio: f64,
        /// Gain taken off the loud moments, as measured, in decibels.
        reduction_db: f64,
        makeup_db: f64,
    },
    /// Relief set fast on the blows of a hand: how many there are, and where the loud ones
    /// peaked and peak now, in dBFS.
    Tamed {
        taps: usize,
        threshold_db: f64,
        ratio: f64,
        loud_db: f64,
        tamed_db: f64,
    },
}

/// A plugin on a track, set.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// Its CLAP identifier.
    pub id: &'static str,
    pub name: &'static str,
    /// Its state as a `.clap-preset` file.
    pub preset: Vec<u8>,
    pub summary: Summary,
}

/// What was done to a track before it was measured.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Treatment {
    /// In the order the sound goes through them.
    pub devices: Vec<Device>,
    /// Bands for the equaliser, which comes after them.
    pub tone: Vec<Band>,
    /// Where the voice breathes, from and to in seconds, when the fader is to take the breaths.
    pub breaths: Vec<(f64, f64)>,
    /// What was found of a voice that shakes, and what was done about it.
    pub shake: Option<Shake>,
}

/// A voice whose held notes shake: how many of them, and what was done.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shake {
    /// Notes held long enough to tell.
    pub held: usize,
    /// Those whose pitch or level shakes.
    pub shaky: usize,
    /// Those whose pitch was steadied in Tessiture.
    pub steadied: usize,
    /// What the voice was given at [`WARM_HZ`] to warm it, in decibels.
    pub warmth_db: f64,
}

/// Where a fragile voice is warmed: its body, under the muddy low mids.
pub const WARM_HZ: f64 = 220.0;
/// The share of shaky notes from which a voice gets all the warmth it is allowed.
const FRAGILE: f64 = 0.4;

/// What the whole mix goes through at the end: the tape machine Bobine, on the master.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Master {
    /// Nothing on the master.
    #[default]
    Off,
    /// A light glue: 15 ips, the soft compressor before the tape.
    Glue,
    /// 30 ips on modern tape: the cleanest.
    Clean,
    /// The valve limiter before the tape, on its slow position.
    Valves,
}

impl Master {
    pub const ALL: [Master; 4] = [Master::Off, Master::Glue, Master::Clean, Master::Valves];

    /// The preset of Bobine it stands for.
    fn preset(self) -> Option<usize> {
        match self {
            Master::Off => None,
            Master::Glue => Some(1),
            Master::Clean => Some(2),
            Master::Valves => Some(14),
        }
    }
}

/// Puts the mix through Bobine as `master` says, the loud passages at the level the setting is
/// made for, and brings its peak back to `peak_db`. Done once for a mix and a setting.
#[cfg(feature = "plugins")]
pub fn master(audio: &mut Audio, master: Master, peak_db: f64) -> Option<Device> {
    let preset = master.preset()?;
    // Enough of the sound to tell one mix from another: a sample every millisecond or so.
    let print: Vec<u32> = audio
        .channels
        .iter()
        .flat_map(|channel| channel.iter().step_by(61).map(|sample| sample.to_bits()))
        .collect();
    let mut id = crate::cache::key(&(print, audio.frames()));
    step(audio, &mut id, "master", format!("{master:?} {peak_db}"), |audio| {
        real::tape(audio, master, preset, peak_db)
    })
}

/// Without the plugins, the master is left as it is.
#[cfg(not(feature = "plugins"))]
pub fn master(_audio: &mut Audio, _master: Master, _peak_db: f64) -> Option<Device> {
    None
}

/// Whether the plugins are built in.
pub const AVAILABLE: bool = cfg!(feature = "plugins");

/// The blows of a hand on an instrument, as when the thumb beats the time on a guitar: short
/// spikes that stand far above the notes around them.
#[derive(Clone, Debug, PartialEq)]
pub struct Taps {
    /// Where each blow peaks, in frames.
    pub at: Vec<usize>,
    pub per_minute: f64,
    /// The peak of a usual blow (the median) and of a loud one (nine in ten are under), dBFS.
    pub usual_db: f64,
    pub loud_db: f64,
    /// How far a usual blow stands above the notes that follow it, in decibels.
    pub over_db: f64,
}

/// A blow is twice as high as anything in the 30 ms before it.
const TAP_RISE: f32 = 2.0;
/// Quieter spikes than this are not blows, whatever stands around them (−20 dBFS).
const TAP_LEAST: f32 = 0.1;
/// Blows at least this often, this far above the notes and this uneven make a track played
/// with them: under that, the usual compressor does. Choices.
const TAPS_PER_MINUTE: f64 = 30.0;
const TAPS_OVER_DB: f64 = 8.0;
const TAPS_UNEVEN_DB: f64 = 3.0;

/// The highest sample of each millisecond.
fn crests(channels: &[Vec<f32>], rate: u32) -> Vec<f32> {
    let width = (rate as usize / 1000).max(1);
    let frames = channels.first().map_or(0, Vec::len);
    (0..frames / width)
        .map(|n| {
            channels
                .iter()
                .flat_map(|channel| &channel[n * width..(n + 1) * width])
                .fold(0.0f32, |top, x| top.max(x.abs()))
        })
        .collect()
}

/// The peak around each of these blows, in dBFS, a little before to a little after: what treats
/// them may move them by a few milliseconds.
fn tap_peaks(channels: &[Vec<f32>], rate: u32, at: &[usize]) -> Vec<f64> {
    let (crests, width) = (crests(channels, rate), (rate as usize / 1000).max(1));
    at.iter()
        .map(|frame| {
            let n = frame / width;
            let top = crests[n.saturating_sub(5)..(n + 20).min(crests.len())]
                .iter()
                .fold(0.0f32, |top, x| top.max(*x));
            20.0 * (top.max(1e-9) as f64).log10()
        })
        .collect()
}

fn part(values: &[f64], share: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * share) as usize]
}

/// The blows of a hand in this sound, if it is played with them; `None` otherwise.
pub fn taps(audio: &Audio) -> Option<Taps> {
    let crests = crests(&audio.channels, audio.rate);
    let width = (audio.rate as usize / 1000).max(1);
    let mut found = Vec::new();
    let mut n = 40;
    while n + 200 < crests.len() {
        let before = crests[n - 35..n - 3].iter().fold(0.0f32, |top, x| top.max(*x));
        if crests[n] > TAP_LEAST && crests[n] > TAP_RISE * before {
            let top = (n..n + 15)
                .max_by(|a, b| crests[*a].total_cmp(&crests[*b]))
                .unwrap_or(n);
            found.push(top);
            n = top + 80;
        } else {
            n += 1;
        }
    }
    if found.len() < 8 {
        return None;
    }
    let level = |x: f64| 20.0 * x.max(1e-9).log10();
    let peaks: Vec<f64> = found.iter().map(|n| level(crests[*n] as f64)).collect();
    // The notes that follow a blow: from 30 to 180 ms after it.
    let over: Vec<f64> = found
        .iter()
        .zip(&peaks)
        .map(|(n, peak)| {
            let body = &audio.channels[0][(n + 30) * width..(n + 180) * width];
            let power = body.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / body.len() as f64;
            peak - level(power.sqrt())
        })
        .collect();
    let minutes = audio.frames() as f64 / audio.rate as f64 / 60.0;
    let taps = Taps {
        at: found.iter().map(|n| n * width).collect(),
        per_minute: found.len() as f64 / minutes,
        usual_db: part(&peaks, 0.5),
        loud_db: part(&peaks, 0.9),
        over_db: part(&over, 0.5),
    };
    (taps.per_minute >= TAPS_PER_MINUTE
        && taps.over_db >= TAPS_OVER_DB
        && taps.loud_db - taps.usual_db >= TAPS_UNEVEN_DB)
        .then_some(taps)
}

/// How wide the level of a sound ranges while it plays, in decibels: from what it is above nine
/// tenths of the time to what it is above one tenth, read over 300 ms.
pub fn range_db(audio: &Audio) -> f64 {
    let mono = crate::align::mono(&audio.channels);
    let envelope = crate::align::envelope(&mono, audio.rate);
    // 300 ms of readings every 5 ms.
    let window = 60;
    let mut levels: Vec<f32> = envelope
        .chunks(window)
        .map(|chunk| {
            let power = chunk.iter().map(|db| 10f64.powf(*db as f64 / 10.0)).sum::<f64>() / chunk.len() as f64;
            (10.0 * power.log10()) as f32
        })
        .collect();
    levels.sort_by(f32::total_cmp);
    let Some(&top) = levels.last() else { return 0.0 };
    let playing: Vec<f32> = levels.into_iter().filter(|level| *level > top - 40.0).collect();
    let at = |share: f64| playing[((playing.len() - 1) as f64 * share).round() as usize];
    (at(0.9) - at(0.1)) as f64
}

/// Treats a voice: tuned by Tessiture (`tune` of the way to the scale, 0 for not at all; `key`
/// is the root of its major scale, or `None` to read the scale from what is sung), cleaned by
/// Épure, held by Relief, then coloured, as the style says. With `breaths`, Épure leaves the
/// breaths alone and says where they are, for the fader to come down on them. `plate` is the
/// share of the plate reverb Tôle put last (0 for none), set to the tempo `bpm`.
/// One step of the treatment of a track, done once for a sound and a setting: `id` names the
/// sound that comes in and, afterwards, the one that goes out.
#[cfg(feature = "plugins")]
fn step<T: Clone + Send + Sync + 'static>(
    audio: &mut Audio,
    id: &mut u64,
    name: &str,
    setting: String,
    run: impl FnOnce(&mut Audio) -> T,
) -> T {
    use crate::cache;
    *id = cache::key(&(*id, name, setting));
    let mut made = false;
    let kept = cache::kept(
        *id,
        |(channels, _): &(Vec<Vec<f32>>, T)| cache::weight(channels),
        || {
            made = true;
            let out = run(audio);
            (audio.channels.clone(), out)
        },
    );
    if !made {
        audio.channels.clone_from(&kept.0);
    }
    kept.1.clone()
}

#[cfg(feature = "plugins")]
#[allow(clippy::too_many_arguments)]
pub fn voice(
    audio: &mut Audio,
    mut id: u64,
    style: Style,
    amount: f64,
    tune: f64,
    key: Option<u8>,
    breaths: bool,
    plate: f64,
    moves: &[(f64, f64)],
    bpm: f64,
    steady: f64,
    warmth: f64,
) -> Treatment {
    let mut recipe = Recipe::of(style).at(amount);
    if breaths {
        recipe.breath_db = 0.0;
    }
    let mut devices = Vec::new();
    let mut shake = None;
    if tune > 0.0 || steady > 0.0 || warmth > 0.0 {
        let (tune, steady) = (tune.min(1.0), steady.clamp(0.0, 1.0));
        let (device, found) = step(audio, &mut id, "tune", format!("{tune} {key:?} {steady}"), |audio| {
            real::tune(audio, tune, key, steady)
        });
        devices.extend(device);
        shake = found.filter(|found| found.shaky > 0);
    }
    // A voice that shakes is a voice that sounds thin: a little body steadies what is heard.
    if let Some(shake) = &mut shake {
        let share = shake.shaky as f64 / shake.held.max(1) as f64;
        shake.warmth_db = (warmth * (share / FRAGILE).min(1.0) * 2.0).round() / 2.0;
        if shake.warmth_db > 0.0 {
            recipe.tone.push(Band::Bell {
                frequency: WARM_HZ,
                gain_db: shake.warmth_db,
                q: 0.8,
            });
        }
    }
    let (cleaner, found) = step(audio, &mut id, "clean", format!("{recipe:?} {breaths}"), |audio| {
        real::clean(audio, &recipe, breaths)
    });
    devices.extend(cleaner);
    devices.extend(step(
        audio,
        &mut id,
        "compress",
        format!("{:?}", recipe.squeeze),
        |audio| real::compress(audio, &recipe.squeeze),
    ));
    if plate > 0.0 {
        devices.extend(step(
            audio,
            &mut id,
            "plate",
            format!("{plate} {bpm} {moves:?}"),
            |audio| real::reverb(audio, plate, moves, bpm),
        ));
    }
    Treatment {
        devices,
        tone: recipe.tone,
        breaths: found,
        shake,
    }
}

/// Without the plugins, a voice is left as it is.
#[cfg(not(feature = "plugins"))]
pub fn voice(
    _audio: &mut Audio,
    _id: u64,
    _style: Style,
    _amount: f64,
    _tune: f64,
    _key: Option<u8>,
    _breaths: bool,
    _plate: f64,
    _moves: &[(f64, f64)],
    _bpm: f64,
    _steady: f64,
    _warmth: f64,
) -> Treatment {
    Treatment::default()
}

/// Puts a compressor on an instrument if its level ranges widely enough to need one.
#[cfg(feature = "plugins")]
pub fn instrument(audio: &mut Audio, mut id: u64, role: Role, plate: f64, bpm: f64) -> Treatment {
    let mut devices = Vec::new();
    // A track played with blows of the hand gets a compressor for them, in place of the usual
    // one, which lets them through and pulls down the notes that follow.
    let tamed: Option<Device> = need(role).and_then(|_| {
        step(audio, &mut id, "taps", String::new(), |audio| {
            taps(audio).and_then(|taps| real::tame(audio, &taps))
        })
    });
    if let Some(device) = tamed {
        devices.push(device);
    } else if let Some((least, squeeze)) = need(role) {
        devices.extend(step(
            audio,
            &mut id,
            "instrument",
            format!("{least} {squeeze:?}"),
            |audio| {
                (range_db(audio) >= least)
                    .then(|| real::compress(audio, &squeeze))
                    .flatten()
            },
        ));
    }
    if plate > 0.0 {
        devices.extend(step(audio, &mut id, "plate", format!("{plate} {bpm}"), |audio| {
            real::reverb(audio, plate, &[], bpm)
        }));
    }
    Treatment {
        devices,
        tone: Vec::new(),
        breaths: Vec::new(),
        shake: None,
    }
}

/// Without the plugins, an instrument is left as it is.
#[cfg(not(feature = "plugins"))]
pub fn instrument(_audio: &mut Audio, _id: u64, _role: Role, _plate: f64, _bpm: f64) -> Treatment {
    Treatment::default()
}

#[cfg(feature = "plugins")]
mod real {
    use super::{Device, Master, Reading, Recipe, Shake, Squeeze, Summary};
    use crate::loudness::{self, Measure};
    use crate::wav::Audio;
    use bobine::machine::{Formula, Limiter, Machine, Settings as Taping, Speed};
    use epure::clean::{kind, Cleaner, Settings as Cleaning};
    use relief::compress::{Compressor, Settings as Compression, Style as Law};
    use serde_json::{json, Map, Value};
    use tessiture::analysis::{analyze_channels, Analysis};
    use tessiture::persist::{self, SavedTake};
    use tessiture::scale::{Scale, ScaleKind};
    use tessiture::shift::{self, NoteEdit, Segment};
    use tole::plate::{Plate, Settings as Plating};

    const BLOCK: usize = 1024;

    /// A `.clap-preset` file: the word `clap`, the identifier of the plugin with its length
    /// before it, then the state as the plugin saves it. The plugins are built on NIH-plug, which
    /// saves the length of the state and then the state as JSON, compressed or not.
    fn preset(id: &str, params: Map<String, Value>, fields: Map<String, Value>, compressed: bool) -> Vec<u8> {
        let state = json!({ "version": env!("CARGO_PKG_VERSION"), "params": params, "fields": fields }).to_string();
        let mut state = state.into_bytes();
        if compressed {
            // Writing to memory does not fail.
            state = zstd::encode_all(state.as_slice(), zstd::DEFAULT_COMPRESSION_LEVEL).unwrap_or(state);
        }
        let mut file = b"clap".to_vec();
        file.extend((id.len() as u32).to_be_bytes());
        file.extend(id.as_bytes());
        file.extend((state.len() as u64).to_le_bytes());
        file.extend(state);
        file
    }

    fn params(values: &[(&str, Value)]) -> Map<String, Value> {
        values
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    fn float(value: f64) -> Value {
        json!({ "f32": value as f32 })
    }

    fn switch(value: bool) -> Value {
        json!({ "bool": value })
    }

    /// Runs the channels through a process that hands the sound back `latency` samples late, and
    /// puts it back in step.
    fn run(channels: &mut [Vec<f32>], latency: usize, mut process: impl FnMut(&mut [&mut [f32]])) {
        let frames = channels.first().map_or(0, Vec::len);
        for channel in channels.iter_mut() {
            channel.resize(frames + latency, 0.0);
        }
        let mut from = 0;
        while from < frames + latency {
            let to = (from + BLOCK).min(frames + latency);
            let mut block: Vec<&mut [f32]> = channels.iter_mut().map(|channel| &mut channel[from..to]).collect();
            process(&mut block);
            from = to;
        }
        for channel in channels.iter_mut() {
            channel.drain(..latency);
        }
    }

    /// Share of what is sung that a scale has to hold to be taken for the scale of the song. A
    /// choice: a voice that needs tuning sings out of its scale, and asking for more left a take
    /// with 11 % of wrong notes tuned to every semitone, wrong notes included.
    const HELD: f64 = 0.8;

    /// The major scale (or its relative minor: the same notes) that holds the most of what is
    /// sung, if it holds most of it; otherwise every semitone.
    fn key(analysis: &Analysis) -> Scale {
        let mut sung = [0.0f64; 12];
        for note in &analysis.notes {
            sung[(note.pitch.round() as i32).rem_euclid(12) as usize] += (note.end - note.start) as f64;
        }
        let total: f64 = sung.iter().sum();
        let held = |root: u8| {
            let scale = Scale {
                root,
                kind: ScaleKind::Major,
            };
            (0..12)
                .filter(|class| scale.contains(*class))
                .map(|class| sung[class as usize])
                .sum::<f64>()
        };
        let best = (0..12u8).max_by(|a, b| held(*a).total_cmp(&held(*b))).unwrap_or(0);
        if total > 0.0 && held(best) >= HELD * total {
            Scale {
                root: best,
                kind: ScaleKind::Major,
            }
        } else {
            Scale::default()
        }
    }

    /// A note nearer to its target than this is in tune: a tenth of a semitone.
    const IN_TUNE: f32 = 0.1;

    /// A note is held, for what follows, from this long, in seconds.
    const HELD_NOTE: f32 = 0.35;
    /// What is slower than this window is the drift of the note, not its shaking. As Tessiture.
    const DRIFT_WINDOW: f32 = 0.25;
    /// The start and the end of a note are left out: the pitch is on its way there. In seconds.
    const EDGE: f32 = 0.05;
    /// From this likeness to itself one period later, the movement is a vibrato, not a tremble.
    const REGULAR: f32 = 0.5;
    /// A vibrato faster than this, in hertz, is a bleat.
    const BLEAT_HZ: f32 = 7.0;
    /// A vibrato is wide past this, in cents (effective: about a semitone each way).
    const WIDE: f32 = 70.0;
    /// What trembles without being a vibrato is brought down to this, in cents (effective).
    const STEADY: f32 = 20.0;
    /// And never under this share of itself: a voice ironed flat is no longer a voice.
    const KEPT_LEAST: f32 = 0.4;
    /// The level of a held note trembles from this, in decibels (effective).
    const TREMOR_DB: f32 = 1.0;

    /// What the pitch of a held note does around its centre once its slow drift is left out.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) struct Wobble {
        /// How far, in cents (effective value).
        pub cents: f32,
        /// How fast, in hertz, when it is regular.
        pub rate: f32,
        /// Whether it comes back the same period after period: a vibrato.
        pub regular: bool,
    }

    /// Two moving averages in a row over `2 * half + 1` values.
    fn smooth(values: &[f32], half: usize) -> Vec<f32> {
        let once = |values: &[f32]| -> Vec<f32> {
            (0..values.len())
                .map(|index| {
                    let (from, to) = (index.saturating_sub(half), (index + half + 1).min(values.len()));
                    values[from..to].iter().sum::<f32>() / (to - from) as f32
                })
                .collect()
        };
        once(&once(values))
    }

    /// What is left of `values`, `per_second` of them a second, without its slow part and
    /// without the edges of the note; `None` when the note is too short to tell.
    fn shaking(values: &[f32], per_second: f32) -> Option<Vec<f32>> {
        let half = ((DRIFT_WINDOW * per_second / 2.0).round() as usize).max(1);
        let edge = (EDGE * per_second).round() as usize;
        if (values.len() as f32) < HELD_NOTE * per_second || values.len() <= 2 * edge + 4 {
            return None;
        }
        let slow = smooth(values, half);
        Some(
            (edge..values.len() - edge)
                .map(|index| values[index] - slow[index])
                .collect(),
        )
    }

    fn effective(values: &[f32]) -> f32 {
        (values.iter().map(|value| value * value).sum::<f32>() / values.len().max(1) as f32).sqrt()
    }

    /// Reads the shaking of a note from its pitch, frame by frame, in semitones.
    pub(super) fn wobble(pitch: &[f32], per_second: f32) -> Option<Wobble> {
        let moves = shaking(pitch, per_second)?;
        let energy: f32 = moves.iter().map(|value| value * value).sum();
        // How much the movement looks like itself one period later, from 3.5 to 10 Hz.
        let (least, most) = (
            ((per_second / 10.0) as usize).max(1),
            ((per_second / 3.5) as usize).min(moves.len() / 2),
        );
        let alike: Vec<f32> = (least..=most)
            .map(|lag| {
                let same: f32 = (0..moves.len() - lag)
                    .map(|index| moves[index] * moves[index + lag])
                    .sum();
                same / energy.max(1e-9) * moves.len() as f32 / (moves.len() - lag) as f32
            })
            .collect();
        let likeness = alike.iter().copied().fold(0.0f32, f32::max);
        // The first period that does about as well: two periods later the movement is alike too.
        let rate = alike
            .iter()
            .position(|same| *same >= 0.9 * likeness)
            .map_or(0.0, |index| per_second / (least + index) as f32);
        Some(Wobble {
            cents: effective(&moves) * 100.0,
            rate,
            regular: likeness >= REGULAR,
        })
    }

    /// The share of its shaking a note keeps at most: all of it for a vibrato that is one, less
    /// for a bleat, for a vibrato too wide, and for what trembles with no period.
    pub(super) fn kept(wobble: Wobble) -> f32 {
        let down_to = |cents: f32, least: f32| (cents / wobble.cents.max(1e-3)).clamp(least, 1.0);
        match wobble {
            Wobble {
                regular: true, rate, ..
            } if rate > BLEAT_HZ => down_to(STEADY, KEPT_LEAST),
            Wobble { regular: true, .. } => down_to(WIDE, 0.5),
            Wobble { regular: false, .. } => down_to(STEADY, KEPT_LEAST),
        }
    }

    /// Tunes the voice by `strength` of the way and steadies by `steady` of the way the held
    /// notes that shake; says what it found of those, when the voice has notes.
    pub fn tune(audio: &mut Audio, strength: f64, given: Option<u8>, steady: f64) -> (Option<Device>, Option<Shake>) {
        let analysis = analyze_channels(audio.channels.clone(), audio.rate as f32, 0);
        if analysis.notes.is_empty() {
            return (None, None);
        }
        let scale = match given {
            Some(root) => Scale {
                root: root % 12,
                kind: ScaleKind::Major,
            },
            None => key(&analysis),
        };
        let per_second = analysis.sample_rate / analysis.hop.max(1) as f32;
        let mut shake = Shake::default();
        let edits: Vec<NoteEdit> = analysis
            .notes
            .iter()
            .map(|note| {
                let away = scale.snap(note.pitch) - note.pitch;
                let mut edit = NoteEdit::NONE;
                if strength > 0.0 && away.abs() >= IN_TUNE {
                    edit.shift = away * strength as f32;
                }
                let (from, to) = (note.start.min(analysis.pitch.len()), note.end.min(analysis.pitch.len()));
                let pitch: Vec<f32> = analysis.pitch[from..to]
                    .iter()
                    .map(|pitch| if pitch.is_nan() { 0.0 } else { pitch - note.pitch })
                    .collect();
                if let Some(wobble) = wobble(&pitch, per_second) {
                    shake.held += 1;
                    let keep = kept(wobble);
                    let level: Vec<f32> = analysis.rms[from..to.min(analysis.rms.len())]
                        .iter()
                        .map(|level| 20.0 * level.max(1e-6).log10())
                        .collect();
                    let tremor = shaking(&level, per_second).is_some_and(|moves| effective(&moves) > TREMOR_DB);
                    if keep < 1.0 || tremor {
                        shake.shaky += 1;
                    }
                    if steady > 0.0 && keep < 1.0 {
                        edit.vibrato = 1.0 - steady as f32 * (1.0 - keep);
                        shake.steadied += 1;
                    }
                }
                edit
            })
            .collect();
        if strength <= 0.0 && steady <= 0.0 {
            return (None, Some(shake));
        }
        let tuned = edits.iter().filter(|edit| edit.shift != 0.0).count();
        let moved = edits.iter().filter(|edit| !edit.is_none()).count();
        if moved > 0 {
            let plan = shift::plan(&analysis, &edits);
            let segments: Vec<Segment> = std::thread::scope(|scope| {
                let threads = std::thread::available_parallelism().map_or(2, |count| count.get());
                let share = plan.groups.len().div_ceil(threads).max(1);
                let handles: Vec<_> = plan
                    .groups
                    .chunks(share)
                    .map(|groups| {
                        let (analysis, edits, map) = (&analysis, &edits, &plan.map);
                        scope.spawn(move || {
                            groups
                                .iter()
                                .map(|group| shift::render_group(analysis, group, edits, map))
                                .collect::<Vec<Segment>>()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|handle| handle.join().unwrap_or_default())
                    .collect()
            });
            let (wet, _) = shift::mix(&analysis, &segments.iter().collect::<Vec<_>>());
            // Tessiture takes two channels that carry the same sound for a mono take, and hands
            // one back: it goes to both sides.
            if let Some(last) = wet.len().checked_sub(1) {
                for (index, channel) in audio.channels.iter_mut().enumerate() {
                    channel.clone_from(&wet[index.min(last)]);
                }
            }
        }
        // The take and its corrections, as Tessiture saves them: it opens on these notes.
        let saved = SavedTake {
            version: persist::VERSION,
            sample_rate: analysis.sample_rate,
            start_pos: 0,
            pcm: String::new(),
            channels: analysis.channels().into_iter().map(persist::encode).collect(),
            notes: analysis.notes.iter().map(|note| (note.start, note.end)).collect(),
            shifts: edits.iter().map(|edit| edit.shift).collect(),
            drift: edits.iter().map(|edit| edit.drift).collect(),
            vibrato: edits.iter().map(|edit| edit.vibrato).collect(),
            time: edits.iter().map(|edit| edit.time).collect(),
            timbre: edits.iter().map(|edit| edit.timbre).collect(),
            breath: edits.iter().map(|edit| edit.breath).collect(),
            hop: analysis.hop,
            pitch: persist::encode_bits(&analysis.pitch),
            rms: persist::encode_bits(&analysis.rms),
            gate: analysis.gate,
            note_pitches: analysis.notes.iter().map(|note| note.pitch).collect(),
            note_levels: analysis.notes.iter().map(|note| note.level).collect(),
        };
        let mut fields = Map::new();
        fields.insert(
            "take".into(),
            Value::String(serde_json::to_string(&saved).unwrap_or_default()),
        );
        fields.insert(
            "scale".into(),
            Value::String(serde_json::to_string(&scale).unwrap_or_default()),
        );
        let device = Device {
            id: "org.r3dlight.tessiture",
            name: "Tessiture",
            preset: preset("org.r3dlight.tessiture", Map::new(), fields, true),
            summary: Summary::Tuned {
                root: (!scale.is_chromatic()).then_some(scale.root),
                notes: analysis.notes.len(),
                moved: tuned,
                strength,
                steadied: shake.steadied,
                steady,
            },
        };
        (Some(device), Some(shake))
    }

    /// The stretch of the mix the level of its loud passages is read on, in seconds.
    const PROBE: f64 = 12.0;
    /// The tape runs over the mix in pieces of this length, several at once; each starts this
    /// long before its place, for the compressor and the tape to be where they would be, and
    /// is joined to the one before over this long. All in seconds.
    const REEL: f64 = 12.0;
    const REEL_LEAD: f64 = 4.0;
    const REEL_JOIN: f64 = 0.03;

    /// The sound through the tape machine, set by `settings`, in step with what went in.
    fn spooled(channels: &[Vec<f32>], rate: f64, settings: &Taping) -> Vec<Vec<f32>> {
        let frames = channels.first().map_or(0, Vec::len);
        let (reel, lead, join) = (
            ((REEL * rate) as usize).max(1),
            (REEL_LEAD * rate) as usize,
            (REEL_JOIN * rate) as usize,
        );
        let through = |from: usize, to: usize| -> Vec<Vec<f32>> {
            let mut machine = Machine::new(rate, channels.len());
            let latency = machine.latency();
            let mut piece: Vec<Vec<f32>> = channels.iter().map(|channel| channel[from..to].to_vec()).collect();
            run(&mut piece, latency, |block| machine.process(settings, block));
            piece
        };
        let starts: Vec<usize> = (0..frames).step_by(reel).collect();
        if starts.len() < 2 {
            return through(0, frames);
        }
        // Each piece: from a little before its place to a little after its end.
        let pieces: Vec<(usize, Vec<Vec<f32>>)> = std::thread::scope(|scope| {
            let threads = std::thread::available_parallelism().map_or(2, |count| count.get());
            let handles: Vec<_> = starts
                .chunks(starts.len().div_ceil(threads).max(1))
                .map(|starts| {
                    let through = &through;
                    scope.spawn(move || {
                        starts
                            .iter()
                            .map(|&start| {
                                let from = start.saturating_sub(lead);
                                let to = (start + reel + join).min(frames);
                                let mut piece = through(from, to);
                                for channel in &mut piece {
                                    channel.drain(..start - from);
                                }
                                (start, piece)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_default())
                .collect()
        });
        let mut out = vec![vec![0.0f32; frames]; channels.len()];
        for (start, piece) in pieces {
            for (out, piece) in out.iter_mut().zip(&piece) {
                for (index, sample) in piece.iter().enumerate().take(frames - start) {
                    // Over the join, the piece before fades out as this one fades in.
                    let share = if start > 0 && index < join {
                        index as f32 / join as f32
                    } else {
                        1.0
                    };
                    let at = start + index;
                    out[at] = if index >= reel {
                        // Past its place: only what the next piece will fade out.
                        *sample
                    } else {
                        out[at] * (1.0 - share) + sample * share
                    };
                }
            }
        }
        out
    }

    /// Puts the mix through Bobine on its preset `preset`. The input is set as its "Auto"
    /// button would: the loud passages of the mix reach the level the preset was made for; the
    /// gain link takes that off afterwards, and the output puts the peak back at `peak_db`.
    pub fn tape(audio: &mut Audio, master: Master, number: usize, peak_db: f64) -> Option<Device> {
        let chosen = bobine::presets::PRESETS.get(number)?;
        let (rate, channels) = (audio.rate as f64, audio.channels.len());
        let mut settings = Taping {
            input_db: 0.0,
            output_db: 0.0,
            speed: chosen.speed,
            formula: chosen.formula,
            bump: chosen.lows as f64,
            highs: chosen.highs as f64,
            flutter: chosen.flutter as f64,
            hiss: chosen.hiss as f64,
            mix: chosen.mix as f64,
            warmth: chosen.warmth as f64,
            glue: chosen.glue as f64,
            limiter: chosen.limiter,
            ..Taping::default()
        };
        // How loud the loud passages are, as the machine reads them (1 is 0 VU): read on the
        // loudest stretch of the mix, which is where they are.
        let frames = audio.frames();
        let stretch = ((PROBE * rate) as usize).min(frames);
        let second = (rate as usize).max(1);
        let energy: Vec<f64> = (0..frames.div_ceil(second))
            .map(|index| {
                let (from, to) = (index * second, ((index + 1) * second).min(frames));
                audio
                    .channels
                    .iter()
                    .flat_map(|channel| &channel[from..to])
                    .map(|sample| (*sample as f64).powi(2))
                    .sum()
            })
            .collect();
        let seconds = (stretch / second).clamp(1, energy.len().max(1));
        let loudest = (0..energy.len().saturating_sub(seconds) + 1)
            .max_by(|a, b| {
                let held = |from: &usize| energy[*from..(*from + seconds).min(energy.len())].iter().sum::<f64>();
                held(a).total_cmp(&held(b))
            })
            .unwrap_or(0)
            * second;
        let mut loud = 0.0f32;
        {
            let mut machine = Machine::new(rate, channels);
            let mut heard: Vec<Vec<f32>> = audio
                .channels
                .iter()
                .map(|channel| channel[loudest..(loudest + stretch).min(frames)].to_vec())
                .collect();
            run(&mut heard, 0, |block| {
                machine.process(&settings, block);
                loud = loud.max(machine.source_level());
            });
        }
        if loud <= 1e-4 {
            return None;
        }
        let half = |db: f64| (db * 2.0).round() / 2.0;
        let input_db = half((chosen.input_db as f64 - 20.0 * (loud as f64).log10()).clamp(-12.0, 24.0));
        settings.input_db = input_db;
        settings.output_db = -input_db;
        audio.channels = spooled(&audio.channels, rate, &settings);
        let peak = audio
            .channels
            .iter()
            .flatten()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs())) as f64;
        let output_db = half(peak_db - 20.0 * peak.max(1e-9).log10()).clamp(-24.0, 12.0);
        let gain = 10f64.powf(output_db / 20.0) as f32;
        for sample in audio.channels.iter_mut().flatten() {
            *sample *= gain;
        }
        let text = |value: &str| json!({ "string": value });
        let values = params(&[
            ("input", float(input_db)),
            ("output", float(output_db)),
            ("link", switch(true)),
            (
                "speed",
                text(match settings.speed {
                    Speed::Slow => "7.5",
                    Speed::Medium => "15",
                    Speed::Fast => "30",
                }),
            ),
            (
                "formula",
                text(match settings.formula {
                    Formula::Modern => "modern",
                    Formula::Classic => "classic",
                    Formula::Vintage => "vintage",
                }),
            ),
            ("lows", float(settings.bump)),
            ("highs", float(settings.highs)),
            ("flutter", float(settings.flutter)),
            ("hiss", float(settings.hiss)),
            ("mix", float(settings.mix)),
            ("warmth", float(settings.warmth)),
            ("glue", float(settings.glue)),
            (
                "limiter",
                text(&match settings.limiter {
                    Limiter::Soft => "soft".to_string(),
                    Limiter::Valve(position) => format!("valve{}", position + 1),
                }),
            ),
            ("iron", float(settings.iron)),
        ]);
        Some(Device {
            id: "org.r3dlight.bobine",
            name: "Bobine",
            preset: preset("org.r3dlight.bobine", values, Map::new(), false),
            summary: Summary::Taped {
                master,
                input_db,
                output_db,
            },
        })
    }

    /// How long the plate lasts on a voice: two beats, so that the tail has fallen before the
    /// next phrase, within what a plate is good at. A choice.
    pub fn plate_decay(bpm: f64) -> f64 {
        let beats = 120.0 / bpm.clamp(30.0, 300.0);
        ((beats * 20.0).round() / 20.0).clamp(0.9, 2.5)
    }

    /// Puts the voice through the plate reverb Tôle: its "close vocal" start, the decay set to
    /// the tempo, `mix` of plate in what comes out. The plate goes on a little after the take.
    ///
    /// With `moves` (seconds and share, joined by straight lines) the share follows them, as the
    /// host does when it automates the control: the plate alone is made once, and mixed with
    /// the take by the law of the plugin, equal power.
    pub fn reverb(audio: &mut Audio, mix: f64, moves: &[(f64, f64)], bpm: f64) -> Option<Device> {
        if mix <= 0.0 {
            return None;
        }
        let settings = Plating {
            decay_s: plate_decay(bpm),
            mix: mix.min(1.0),
            ..tole::presets::PRESETS[0].settings
        };
        let mut plate = Plate::new(audio.rate as f64);
        if moves.is_empty() {
            run(&mut audio.channels, 0, |block| plate.process(&settings, block, |_| {}));
        } else {
            let alone = Plating { mix: 1.0, ..settings };
            let mut wet = audio.channels.clone();
            run(&mut wet, 0, |block| plate.process(&alone, block, |_| {}));
            let rate = audio.rate as f64;
            let mut next = 0;
            for frame in 0..audio.frames() {
                let time = frame as f64 / rate;
                while next < moves.len() && moves[next].0 <= time {
                    next += 1;
                }
                let share = match (next.checked_sub(1).map(|n| moves[n]), moves.get(next)) {
                    (Some(from), Some(to)) => from.1 + (to.1 - from.1) * (time - from.0) / (to.0 - from.0).max(1e-9),
                    (Some(only), None) | (None, Some(&only)) => only.1,
                    (None, None) => settings.mix,
                };
                let turn = share.clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2;
                let (plate, take) = (turn.sin() as f32, turn.cos() as f32);
                for (channel, wet) in audio.channels.iter_mut().zip(&wet) {
                    channel[frame] = take * channel[frame] + plate * wet[frame];
                }
            }
        }
        let values = params(&[
            ("predelay", float(settings.predelay_ms)),
            ("decay", float(settings.decay_s)),
            ("low", float(settings.low)),
            ("high", float(settings.high)),
            ("lowcut", float(settings.low_cut_hz)),
            ("highcut", float(settings.high_cut_hz)),
            ("modulation", float(settings.modulation)),
            ("width", float(settings.width)),
            ("duck", float(settings.duck_db)),
            ("mix", float(settings.mix)),
            ("bypass", switch(false)),
        ]);
        Some(Device {
            id: "org.r3dlight.tole",
            name: "Tole",
            preset: preset("org.r3dlight.tole", values, Map::new(), false),
            summary: Summary::Reverbed {
                decay_s: settings.decay_s,
                predelay_ms: settings.predelay_ms,
                mix: settings.mix,
                moves: moves.to_vec(),
            },
        })
    }

    /// Breaths that a gap shorter than this parts are one, and one shorter than that is left
    /// alone: a fader does not come down for a tenth of a second.
    const BREATH_GAP: f64 = 0.08;
    const BREATH_LEAST: f64 = 0.12;

    /// A breath is followed back to its start and on to its end over what is neither a note nor
    /// silence, this far at most, in seconds: the hiss an intake of air starts with is its
    /// loudest part, and too loud and too bright for Épure to call it a breath as it comes.
    const BREATH_BACK: f64 = 0.15;
    const BREATH_ON: f64 = 0.10;
    /// Silence, for that, is what stands this far under the breath, in decibels.
    const BREATH_OVER_SILENCE_DB: f32 = 15.0;
    /// A sibilant this close after a note belongs to the word, not to the breath. In seconds.
    const WORD_END: f64 = 0.04;

    /// What Épure read in one of its columns.
    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Mark {
        pub breath: bool,
        pub voice: bool,
        pub sibilant: bool,
        pub level_db: f32,
    }

    /// Where the voice breathes, from the columns of Épure: one every `step` seconds, `late`
    /// seconds behind the sound. Each breath it heard is followed to its true start and end.
    pub(super) fn breaths(marks: &[Mark], step: f64, late: f64) -> Vec<(f64, f64)> {
        // First and last column of each breath, the short gaps bridged.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (index, _) in marks.iter().enumerate().filter(|(_, mark)| mark.breath) {
            match runs.last_mut() {
                Some(last) if (index - last.1) as f64 * step <= BREATH_GAP => last.1 = index,
                _ => runs.push((index, index)),
            }
        }
        let columns = |seconds: f64| (seconds / step).round() as usize;
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for (first, last) in runs {
            if (last + 1 - first) as f64 * step < BREATH_LEAST {
                continue;
            }
            let held = &marks[first..=last];
            let mean = held.iter().map(|mark| mark.level_db).sum::<f32>() / held.len() as f32;
            let air = |mark: &Mark| !mark.voice && mark.level_db > mean - BREATH_OVER_SILENCE_DB;
            let mut from = first;
            while from > 0 && first - from < columns(BREATH_BACK) && air(&marks[from - 1]) {
                from -= 1;
            }
            // The "s" a word ends on, straight after its last note, is left to the word.
            let word = |index: usize| {
                marks[index.saturating_sub(columns(WORD_END))..index]
                    .iter()
                    .any(|mark| mark.voice)
            };
            if from < first && marks[from].sibilant && word(from) {
                while from < first && marks[from].sibilant {
                    from += 1;
                }
            }
            let mut to = last;
            while to + 1 < marks.len()
                && to - last < columns(BREATH_ON)
                && air(&marks[to + 1])
                && !marks[to + 1].sibilant
            {
                to += 1;
            }
            let span = ((from as f64 * step - late).max(0.0), (to + 1) as f64 * step - late);
            match spans.last_mut() {
                Some(before) if span.0 <= before.1 => before.1 = span.1,
                _ => spans.push(span),
            }
        }
        spans
    }

    /// Cleans the voice, and with `find` says where it breathes.
    pub fn clean(audio: &mut Audio, recipe: &Recipe, find: bool) -> (Option<Device>, Vec<(f64, f64)>) {
        let settings = Cleaning {
            low_cut_hz: 0.0,
            noise_db: recipe.noise_db,
            breath_db: recipe.breath_db,
            sibilance_db: recipe.sibilance_db,
            pop_db: recipe.pop_db,
            click: recipe.click,
            gap_db: 0.0,
            delta: false,
            bypass: false,
            centre: true,
        };
        let idle = settings.noise_db + settings.breath_db + settings.sibilance_db + settings.pop_db == 0.0;
        if idle && !find {
            return (None, Vec::new());
        }
        let mut cleaner = Cleaner::new(audio.rate as f64, audio.channels.len());
        let latency = cleaner.latency();
        let mut marks = Vec::new();
        // With nothing to clean, the voice is only listened to.
        let mut heard = idle.then(|| audio.channels.clone());
        let frames = audio.frames() + latency;
        run(heard.as_mut().unwrap_or(&mut audio.channels), latency, |block| {
            cleaner.process(&settings, block, |column| {
                marks.push(Mark {
                    breath: column.kinds & kind::BREATH != 0,
                    voice: column.kinds & kind::VOICE != 0,
                    sibilant: column.kinds & kind::SIBILANT != 0,
                    level_db: column.level_db,
                })
            })
        });
        let found = if find && !marks.is_empty() {
            let rate = audio.rate as f64;
            breaths(&marks, frames as f64 / rate / marks.len() as f64, latency as f64 / rate)
        } else {
            Vec::new()
        };
        if idle {
            return (None, found);
        }
        let amount = |name: &str, value: f64| {
            [
                (format!("{name}_on"), switch(value > 0.0)),
                (name.to_string(), float(value)),
            ]
        };
        let mut values: Map<String, Value> = [
            amount("noise", settings.noise_db),
            amount("breath", settings.breath_db),
            amount("sibilance", settings.sibilance_db),
            amount("pop", settings.pop_db),
            amount("click", settings.click),
        ]
        .into_iter()
        .flatten()
        .collect();
        values.extend(params(&[
            ("lowcut_on", switch(false)),
            ("gap_on", switch(false)),
            ("delta", switch(false)),
            ("bypass", switch(false)),
            ("centre", switch(true)),
        ]));
        let device = Device {
            id: "org.r3dlight.epure",
            name: "Epure",
            preset: preset("org.r3dlight.epure", values, Map::new(), false),
            summary: Summary::Cleaned {
                noise_db: settings.noise_db,
                breath_db: settings.breath_db,
                sibilance_db: settings.sibilance_db,
            },
        };
        (Some(device), found)
    }

    /// The loudest minute of a sound, in stretches of ten seconds: enough to set a threshold on.
    fn excerpt(channels: &[Vec<f32>], rate: u32) -> Vec<Vec<f32>> {
        let stretch = 10 * rate as usize;
        let frames = channels.first().map_or(0, Vec::len);
        if frames <= 6 * stretch {
            return channels.to_vec();
        }
        let energy = |n: usize| -> f64 {
            channels
                .iter()
                .flat_map(|channel| &channel[n * stretch..(n + 1) * stretch])
                .map(|x| (*x as f64) * (*x as f64))
                .sum()
        };
        let mut loudest: Vec<usize> = (0..frames / stretch).collect();
        loudest.sort_by(|a, b| energy(*b).total_cmp(&energy(*a)));
        loudest.truncate(6);
        loudest.sort_unstable();
        channels
            .iter()
            .map(|channel| {
                loudest
                    .iter()
                    .flat_map(|n| channel[n * stretch..(n + 1) * stretch].iter().copied())
                    .collect()
            })
            .collect()
    }

    /// Compresses in place and returns the gain taken off on average, in decibels, each instant
    /// counting for the power it carries: what the loud moments lose, which is what is heard.
    fn compressed(channels: &mut [Vec<f32>], rate: u32, settings: &Compression) -> f64 {
        let mut compressor = Compressor::new(rate as f64);
        let latency = compressor.latency(settings);
        let (mut taken, mut playing) = (0.0f64, 0.0f64);
        run(channels, latency, |block| {
            compressor.process(settings, block, |frame| {
                let power = (frame.heard as f64) * (frame.heard as f64);
                taken -= power * frame.reduction_db.min(0.0) as f64;
                playing += power;
            })
        });
        taken / playing.max(1e-12)
    }

    fn loudness_of(channels: &[Vec<f32>], rate: u32) -> Option<f64> {
        loudness::integrated(
            &loudness::weighted_power(channels, rate, Measure::TRACK),
            Measure::TRACK,
        )
    }

    pub fn compress(audio: &mut Audio, squeeze: &Squeeze) -> Option<Device> {
        if squeeze.reduction_db <= 0.0 {
            return None;
        }
        let mut settings = Compression {
            style: match squeeze.reading {
                Reading::Clean => Law::Clean,
                Reading::Velvet => Law::Velvet,
                Reading::Vintage => Law::Vintage,
            },
            ratio: squeeze.ratio,
            knee_db: squeeze.knee_db,
            attack_ms: squeeze.attack_ms,
            release_ms: squeeze.release_ms,
            lift_db: squeeze.lift_db,
            // The lows of a voice or of a bass do not get to pull the gain down by themselves.
            sidechain_hz: 100.0,
            ..Compression::default()
        };
        // The lower the threshold, the more is taken off: the threshold that takes off what is
        // asked is found by halving, on the loudest minute.
        let sample = excerpt(&audio.channels, audio.rate);
        let (mut low, mut high) = (-60.0, 0.0);
        for _ in 0..8 {
            settings.threshold_db = (low + high) / 2.0;
            if compressed(&mut sample.clone(), audio.rate, &settings) > squeeze.reduction_db {
                low = settings.threshold_db;
            } else {
                high = settings.threshold_db;
            }
        }
        settings.threshold_db = (low + high).round() / 2.0;
        // What the compressor takes off the loudness is given back, to the half decibel, so that
        // switching it off compares like with like.
        let before = loudness_of(&audio.channels, audio.rate)?;
        let mut after = audio.channels.clone();
        let reduction_db = compressed(&mut after, audio.rate, &settings);
        let makeup = ((before - loudness_of(&after, audio.rate)?) * 2.0).round() / 2.0;
        settings.makeup_db = makeup.clamp(0.0, 12.0);
        let gain = 10f32.powf(settings.makeup_db as f32 / 20.0);
        for (channel, after) in audio.channels.iter_mut().zip(after) {
            *channel = after.into_iter().map(|x| x * gain).collect();
        }
        Some(Device {
            id: "org.r3dlight.relief",
            name: "Relief",
            preset: preset("org.r3dlight.relief", relief_values(&settings), Map::new(), false),
            summary: Summary::Compressed {
                reading: squeeze.reading,
                threshold_db: settings.threshold_db,
                ratio: settings.ratio,
                reduction_db,
                makeup_db: settings.makeup_db,
            },
        })
    }

    /// Relief on the blows of a hand: it reads the peaks, a few milliseconds ahead, and is as
    /// fast as they are. Its threshold sits on a usual blow, so that those are left as played
    /// and the louder ones are brought near them; the notes between are not touched.
    pub fn tame(audio: &mut Audio, taps: &super::Taps) -> Option<Device> {
        let settings = Compression {
            style: Law::Clean,
            threshold_db: (taps.usual_db * 2.0).floor() / 2.0,
            ratio: 6.0,
            knee_db: 3.0,
            attack_ms: 0.5,
            release_ms: 60.0,
            lookahead_ms: 3.0,
            sidechain_hz: 100.0,
            ..Compression::default()
        };
        compressed(&mut audio.channels, audio.rate, &settings);
        let tamed = super::tap_peaks(&audio.channels, audio.rate, &taps.at);
        Some(Device {
            id: "org.r3dlight.relief",
            name: "Relief",
            preset: preset("org.r3dlight.relief", relief_values(&settings), Map::new(), false),
            summary: Summary::Tamed {
                taps: taps.at.len(),
                threshold_db: settings.threshold_db,
                ratio: settings.ratio,
                loud_db: taps.loud_db,
                tamed_db: super::part(&tamed, 0.9),
            },
        })
    }

    fn relief_values(settings: &Compression) -> Map<String, Value> {
        params(&[
            ("style", json!({ "i32": settings.style as i32 })),
            ("threshold", float(settings.threshold_db)),
            ("ratio", float(settings.ratio)),
            ("knee", float(settings.knee_db)),
            ("attack", float(settings.attack_ms)),
            ("release", float(settings.release_ms)),
            ("sync", json!({ "i32": 0 })),
            ("hold", float(settings.hold_ms)),
            ("range", float(settings.range_db)),
            ("lookahead", float(settings.lookahead_ms)),
            ("sidechain", float(settings.sidechain_hz)),
            ("lift", float(settings.lift_db)),
            ("makeup", float(settings.makeup_db)),
            ("mix", float(settings.mix)),
            ("delta", switch(false)),
            ("bypass", switch(false)),
        ])
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::chain::{Recipe, Style};
        use std::f64::consts::TAU;

        const RATE: u32 = 48_000;

        /// The state inside a preset file, and the identifier before it.
        fn opened(file: &[u8], compressed: bool) -> (String, Value) {
            assert_eq!(&file[..4], b"clap");
            let id_length = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize;
            let id = String::from_utf8(file[8..8 + id_length].to_vec()).unwrap();
            let rest = &file[8 + id_length..];
            let length = u64::from_le_bytes(rest[..8].try_into().unwrap()) as usize;
            assert_eq!(rest.len(), 8 + length, "the state fills the rest of the file");
            let state = if compressed {
                zstd::decode_all(&rest[8..]).unwrap()
            } else {
                rest[8..].to_vec()
            };
            (id, serde_json::from_slice(&state).unwrap())
        }

        /// Notes that swell and die, of uneven loudness, with some hiss.
        fn phrases(seconds: f64) -> Audio {
            let mut seed = 3u32;
            let channel = (0..(seconds * RATE as f64) as usize)
                .map(|n| {
                    let time = n as f64 / RATE as f64;
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let hiss = ((seed >> 8) as f64 / (1u32 << 23) as f64 - 1.0) * 0.002;
                    let note = (time / 0.5) as usize;
                    let level = [0.5, 0.12, 0.3, 0.06][note % 4];
                    let within = time % 0.5;
                    let shape = (within / 0.02).min(1.0) * (-within / 0.25).exp();
                    (level * shape * (TAU * 196.0 * time).sin() + hiss) as f32
                })
                .collect();
            Audio {
                channels: vec![channel],
                rate: RATE,
            }
        }

        #[test]
        fn the_compressor_takes_off_what_is_asked_and_gives_the_loudness_back() {
            let mut audio = phrases(12.0);
            let before = loudness_of(&audio.channels, RATE).unwrap();
            let squeeze = Recipe::of(Style::Modern).squeeze;
            let device = compress(&mut audio, &squeeze).unwrap();
            let Summary::Compressed {
                threshold_db,
                reduction_db,
                makeup_db,
                ..
            } = device.summary
            else {
                panic!("a compressor")
            };
            assert!((reduction_db - squeeze.reduction_db).abs() < 0.75, "{reduction_db}");
            assert_eq!((threshold_db * 2.0).fract(), 0.0);
            assert_eq!((makeup_db * 2.0).fract(), 0.0);
            assert!(makeup_db > 0.0);
            let after = loudness_of(&audio.channels, RATE).unwrap();
            assert!((after - before).abs() <= 0.3, "{before} then {after}");
            // The state says what was done, under the names Relief gives its controls.
            let (id, state) = opened(&device.preset, false);
            assert_eq!(id, "org.r3dlight.relief");
            assert_eq!(state["params"]["threshold"]["f32"].as_f64().unwrap(), threshold_db);
            assert_eq!(state["params"]["ratio"]["f32"].as_f64().unwrap(), squeeze.ratio);
            assert_eq!(state["params"]["style"]["i32"], 0);
            assert_eq!(state["params"]["makeup"]["f32"].as_f64().unwrap(), makeup_db);
        }

        #[test]
        fn the_cleaner_takes_the_hiss_down_between_the_notes_and_stays_in_step() {
            let mut audio = phrases(8.0);
            let dry = audio.channels[0].clone();
            let device = clean(&mut audio, &Recipe::of(Style::Modern), false).0.unwrap();
            assert_eq!(audio.channels[0].len(), dry.len());
            // In step: a loud note comes out where it went in, sample for sample or nearly.
            let note = 2_000..12_000;
            let energy = |channel: &[f32]| channel.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            let apart: Vec<f32> = note.clone().map(|n| audio.channels[0][n] - dry[n]).collect();
            assert!(
                energy(&apart) < 0.05 * energy(&dry[note]),
                "{} of {}",
                energy(&apart),
                energy(&dry[2_000..12_000])
            );
            // And the hiss between two notes is lower than it was.
            let between = 90_000..95_000;
            assert!(energy(&audio.channels[0][between.clone()]) < 0.5 * energy(&dry[between]));
            let (id, state) = opened(&device.preset, false);
            assert_eq!(id, "org.r3dlight.epure");
            assert_eq!(state["params"]["noise_on"]["bool"], true);
            assert_eq!(state["params"]["noise"]["f32"], 12.0);
            assert_eq!(state["params"]["sibilance"]["f32"], 8.0);
        }

        #[test]
        fn a_voice_out_of_tune_is_brought_to_its_scale_and_the_take_is_handed_to_tessiture() {
            // A scale of C major sung 40 cents flat.
            let melody: Vec<(f32, f32, f32)> = [60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0]
                .iter()
                .map(|note| (note - 0.4, 0.4, 0.5))
                .collect();
            let sung = tessiture::analysis::synth_melody(RATE as f32, &melody, 0.0);
            let mut audio = Audio {
                channels: vec![sung.clone()],
                rate: RATE,
            };
            let device = tune(&mut audio, 1.0, None, 0.0).0.unwrap();
            let Summary::Tuned { root, notes, moved, .. } = device.summary else {
                panic!("a tuner")
            };
            assert_eq!(root, Some(0), "C major");
            assert!(notes >= 8 && moved >= 8, "{notes} notes, {moved} moved");
            assert_eq!(audio.channels[0].len(), sung.len());
            let heard = analyze_channels(audio.channels.clone(), RATE as f32, 0);
            for note in &heard.notes {
                assert!((note.pitch - note.pitch.round()).abs() < 0.12, "{}", note.pitch);
            }
            // The state holds the take as it was sung and a correction for each note.
            let (id, state) = opened(&device.preset, true);
            assert_eq!(id, "org.r3dlight.tessiture");
            let saved: SavedTake = serde_json::from_str(state["fields"]["take"].as_str().unwrap()).unwrap();
            assert_eq!(saved.audio().unwrap()[0], sung);
            assert_eq!(saved.shifts.len(), saved.notes.len());
            assert!(
                saved.reading(sung.len()).is_some(),
                "Tessiture takes the notes as they are written"
            );
            assert!(
                saved.shifts.iter().all(|shift| (shift - 0.4).abs() < 0.15),
                "{:?}",
                saved.shifts
            );
        }

        #[test]
        fn a_voice_on_two_channels_that_carry_the_same_sound_is_tuned_on_both() {
            // As a mono take comes out of a project of the host: the same signal on each side.
            let melody: Vec<(f32, f32, f32)> = [60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0]
                .iter()
                .map(|note| (note - 0.4, 0.4, 0.5))
                .collect();
            let sung = tessiture::analysis::synth_melody(RATE as f32, &melody, 0.0);
            let mut audio = Audio {
                channels: vec![sung.clone(), sung.clone()],
                rate: RATE,
            };
            tune(&mut audio, 1.0, None, 0.0).0.unwrap();
            assert_eq!(audio.channels.len(), 2);
            assert_eq!(audio.channels[0], audio.channels[1]);
            assert_eq!(audio.channels[0].len(), sung.len());
            let heard = analyze_channels(vec![audio.channels[0].clone()], RATE as f32, 0);
            assert!(!heard.notes.is_empty());
            for note in &heard.notes {
                assert!((note.pitch - note.pitch.round()).abs() < 0.12, "{}", note.pitch);
            }
        }

        /// A tune in C major, well in tune, but for its first `wrong` notes, sung a semitone off:
        /// on C sharp, E flat, F sharp and A flat.
        fn with_wrong_notes(wrong: usize) -> Audio {
            let melody: Vec<(f32, f32, f32)> = [60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0, 67.0, 64.0]
                .iter()
                .enumerate()
                .map(|(index, note)| {
                    (
                        if index < wrong {
                            [61.0, 63.0, 66.0, 68.0][index]
                        } else {
                            *note
                        },
                        0.4,
                        0.5,
                    )
                })
                .collect();
            Audio {
                channels: vec![tessiture::analysis::synth_melody(RATE as f32, &melody, 0.0)],
                rate: RATE,
            }
        }

        /// Notes sung out of C major.
        fn wrong(audio: &Audio) -> usize {
            analyze_channels(audio.channels.clone(), RATE as f32, 0)
                .notes
                .iter()
                .filter(|note| [1, 3, 6, 8, 10].contains(&(note.pitch.round() as i32).rem_euclid(12)))
                .count()
        }

        #[test]
        fn a_wrong_note_does_not_hide_the_scale_and_is_taken_out_of_it() {
            let mut audio = with_wrong_notes(1);
            assert_eq!(wrong(&audio), 1);
            let device = tune(&mut audio, 1.0, None, 0.0).0.unwrap();
            let Summary::Tuned { root, .. } = device.summary else {
                panic!("a tuner")
            };
            assert_eq!(root, Some(0), "C major, in spite of the C sharp");
            assert_eq!(wrong(&audio), 0, "the C sharp went to a note of the scale");
        }

        #[test]
        fn the_plate_is_set_to_the_tempo_and_rings_after_the_voice() {
            assert_eq!(plate_decay(120.0), 1.0);
            assert_eq!(plate_decay(100.0), 1.2);
            assert_eq!(plate_decay(50.0), 2.4);
            assert_eq!(plate_decay(200.0), 0.9);
            let mut audio = Audio {
                channels: vec![vec![0.0; RATE as usize * 2]; 2],
                rate: RATE,
            };
            for channel in &mut audio.channels {
                for (n, sample) in channel.iter_mut().take(4_800).enumerate() {
                    *sample = (n as f32 * 0.06).sin() * 0.4;
                }
            }
            assert!(reverb(&mut audio.clone(), 0.0, &[], 120.0).is_none());
            // A share that is told to stay at 10 % all along is the plate at 10 %, and one that
            // comes down leaves less plate at the end than one that stays.
            let (mut put, mut held, mut falling) = (audio.clone(), audio.clone(), audio.clone());
            reverb(&mut put, 0.1, &[], 100.0);
            let moved = reverb(&mut held, 0.2, &[(0.0, 0.1), (2.0, 0.1)], 100.0).unwrap();
            let apart = put.channels[0]
                .iter()
                .zip(&held.channels[0])
                .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));
            assert!(apart < 1e-3, "{apart}");
            assert!(matches!(moved.summary, Summary::Reverbed { ref moves, .. } if moves.len() == 2));
            reverb(&mut falling, 0.2, &[(0.0, 0.2), (0.4, 0.05)], 100.0);
            let tail = |audio: &Audio| {
                audio.channels[0][RATE as usize / 2..]
                    .iter()
                    .map(|x| x * x)
                    .sum::<f32>()
            };
            assert!(tail(&falling) < tail(&held) * 0.5);
            let device = reverb(&mut audio, 0.2, &[], 100.0).unwrap();
            assert_eq!(audio.frames(), RATE as usize * 2);
            // Half a second after the sound has stopped, the plate is still heard.
            let later = &audio.channels[0][RATE as usize / 2..RATE as usize];
            assert!(later.iter().any(|sample| sample.abs() > 1e-4));
            let (id, state) = opened(&device.preset, false);
            assert_eq!(id, "org.r3dlight.tole");
            assert!((state["params"]["decay"]["f32"].as_f64().unwrap() - 1.2).abs() < 1e-6);
            assert!((state["params"]["mix"]["f32"].as_f64().unwrap() - 0.2).abs() < 1e-6);
        }

        #[test]
        fn a_breath_is_followed_back_to_the_hiss_it_starts_with() {
            let mark = |breath, voice, sibilant, level_db| Mark {
                breath,
                voice,
                sibilant,
                level_db,
            };
            let step = 0.005;
            // A note, 60 ms of silence, a bright loud intake of 30 ms, 20 ms of air, then the
            // breath as Épure hears it for 300 ms, a faint tail, and the next note.
            let mut marks = vec![mark(false, true, false, -18.0); 40];
            marks.extend(vec![mark(false, false, false, -62.0); 12]);
            marks.extend(vec![mark(false, false, true, -30.0); 6]);
            marks.extend(vec![mark(false, false, false, -42.0); 4]);
            marks.extend(vec![mark(true, false, false, -40.0); 60]);
            marks.extend(vec![mark(false, false, false, -44.0); 6]);
            marks.extend(vec![mark(false, true, false, -20.0); 40]);
            let spans = breaths(&marks, step, 0.0);
            assert_eq!(spans.len(), 1);
            assert!(
                (spans[0].0 - 0.26).abs() < 1e-9,
                "from the intake, not before: {:?}",
                spans[0]
            );
            assert!(
                (spans[0].1 - 0.64).abs() < 1e-9,
                "to the note, not into it: {:?}",
                spans[0]
            );
            // The "s" a word ends on, right before a breath, stays with the word.
            let mut marks = vec![mark(false, true, false, -18.0); 40];
            marks.extend(vec![mark(false, false, true, -30.0); 10]);
            marks.extend(vec![mark(true, false, false, -40.0); 60]);
            let spans = breaths(&marks, step, 0.0);
            assert!((spans[0].0 - 0.25).abs() < 1e-9, "{:?}", spans[0]);
            // What is too short for a fader is left alone.
            let mut marks = vec![mark(false, false, false, -70.0); 20];
            marks.extend(vec![mark(true, false, false, -40.0); 10]);
            marks.extend(vec![mark(false, false, false, -70.0); 20]);
            assert!(breaths(&marks, step, 0.0).is_empty());
        }

        #[test]
        fn a_vibrato_is_kept_and_a_tremble_is_steadied() {
            let per_second = 200.0;
            let wave = |hertz: f32, cents: f32| -> Vec<f32> {
                (0..300)
                    .map(|index| cents / 100.0 * (std::f32::consts::TAU * hertz * index as f32 / per_second).sin())
                    .collect()
            };
            // A vibrato of 5.5 Hz, 40 cents each way: regular, and left whole.
            let vibrato = wobble(&wave(5.5, 40.0), per_second).unwrap();
            assert!(vibrato.regular && (vibrato.rate - 5.5).abs() < 0.5, "{vibrato:?}");
            assert!((vibrato.cents - 28.0).abs() < 4.0, "{vibrato:?}");
            assert_eq!(kept(vibrato), 1.0);
            // The same at 8.5 Hz is a bleat, and one of 150 cents each way is too wide.
            let bleat = wobble(&wave(8.5, 60.0), per_second).unwrap();
            assert!(bleat.regular && bleat.rate > BLEAT_HZ, "{bleat:?}");
            assert!(kept(bleat) < 0.6 && kept(bleat) >= KEPT_LEAST);
            let wide = wobble(&wave(5.0, 150.0), per_second).unwrap();
            assert!(
                (kept(wide) - WIDE / wide.cents).abs() < 1e-3 && kept(wide) >= 0.5,
                "{wide:?}"
            );
            // What trembles with no period is brought down, never flat.
            let mut seed = 7u32;
            let mut noise = move || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            };
            let rough: Vec<f32> = (0..300).map(|_| noise()).collect();
            let trembling = wobble(
                &smooth(&rough, 3).iter().map(|value| value * 4.0).collect::<Vec<_>>(),
                per_second,
            )
            .unwrap();
            assert!(!trembling.regular && trembling.cents > STEADY, "{trembling:?}");
            assert!(kept(trembling) < 1.0 && kept(trembling) >= KEPT_LEAST);
            // A steady note keeps all of the little it has, and a short one is not judged.
            assert_eq!(kept(wobble(&wave(5.5, 5.0), per_second).unwrap()), 1.0);
            assert!(wobble(&wave(5.5, 40.0)[..40], per_second).is_none());
        }

        #[test]
        fn the_blows_of_a_hand_are_found_and_the_loud_ones_brought_near_the_others() {
            let rate = 48_000u32;
            let frames = 20 * rate as usize;
            let note = |index: usize| 0.05 * (std::f32::consts::TAU * 196.0 * index as f32 / rate as f32).sin();
            let plain = Audio {
                channels: vec![(0..frames).map(note).collect()],
                rate,
            };
            assert_eq!(super::super::taps(&plain), None);
            // Two blows a second, 10 ms of a decaying thump; one in four is three times as high.
            let mut struck = plain.clone();
            for blow in 1..39 {
                let (start, height) = (blow * rate as usize / 2, if blow % 4 == 0 { 0.9 } else { 0.3 });
                for index in 0..480 {
                    let fade = (-(index as f32) / 120.0).exp();
                    struck.channels[0][start + index] +=
                        height * fade * (std::f32::consts::TAU * 900.0 * index as f32 / rate as f32).sin();
                }
            }
            let taps = super::super::taps(&struck).expect("blows");
            assert_eq!(taps.at.len(), 38);
            assert!(taps.loud_db - taps.usual_db > 6.0, "{taps:?}");
            let device = tame(&mut struck, &taps).expect("a compressor");
            let Summary::Tamed {
                loud_db,
                tamed_db,
                threshold_db,
                ..
            } = device.summary
            else {
                panic!("not the compressor of the blows");
            };
            assert!(tamed_db < loud_db - 4.0, "{loud_db} → {tamed_db}");
            // A usual blow is left as played, and so are the notes.
            let after = super::super::tap_peaks(&struck.channels, rate, &taps.at);
            assert!((super::super::part(&after, 0.5) - taps.usual_db).abs() < 1.5);
            assert!(threshold_db <= taps.usual_db);
            let quiet = &struck.channels[0][rate as usize / 4 + 4800..rate as usize / 4 + 9600];
            let top = quiet.iter().fold(0.0f32, |top, x| top.max(x.abs()));
            assert!((top - 0.05).abs() < 0.005, "{top}");
        }

        #[test]
        fn the_tape_in_pieces_is_the_tape_in_one_go() {
            let rate = 48_000.0;
            let frames = (30.0 * rate) as usize;
            // A chord that swells and fades, for the compressor to have something to follow.
            let sound: Vec<f32> = (0..frames)
                .map(|index| {
                    let time = index as f32 / rate as f32;
                    let swell = 0.15 + 0.1 * (time * 0.7).sin();
                    let turn = std::f32::consts::TAU * time;
                    swell * ((turn * 220.0).sin() + 0.5 * (turn * 331.0).sin())
                })
                .collect();
            let settings = Taping {
                flutter: 0.0,
                hiss: 0.0,
                glue: 0.45,
                input_db: 6.0,
                output_db: -6.0,
                ..Taping::default()
            };
            let channels = vec![sound.clone(), sound];
            let pieces = spooled(&channels, rate, &settings);
            let mut machine = Machine::new(rate, 2);
            let latency = machine.latency();
            let mut whole = channels.clone();
            run(&mut whole, latency, |block| machine.process(&settings, block));
            assert_eq!(pieces[0].len(), frames);
            // Past the first seconds, where both settle the same way, the two are the same sound:
            // what differs stays 40 dB under it, joins included.
            let from = (1.0 * rate) as usize;
            let level =
                |values: &[f32]| (values.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / values.len() as f64).sqrt();
            let apart: Vec<f32> = pieces[0][from..]
                .iter()
                .zip(&whole[0][from..])
                .map(|(a, b)| a - b)
                .collect();
            let under = 20.0 * (level(&apart) / level(&whole[0][from..])).log10();
            assert!(under < -40.0, "the pieces differ from the whole by {under:.1} dB");
            let worst = apart.iter().fold(0.0f32, |worst, value| worst.max(value.abs()));
            assert!(worst < 0.01, "a jump of {worst} at a join");
        }

        #[test]
        fn the_scale_given_is_used_whatever_is_sung() {
            // Too many wrong notes for the scale to be read: every semitone, and they stay.
            let mut audio = with_wrong_notes(4);
            let device = tune(&mut audio, 1.0, None, 0.0).0.unwrap();
            let Summary::Tuned { root, .. } = device.summary else {
                panic!("a tuner")
            };
            assert_eq!(root, None);
            assert_eq!(wrong(&audio), 4);
            // Told the scale, the same notes leave it.
            let mut audio = with_wrong_notes(4);
            let device = tune(&mut audio, 1.0, Some(0), 0.0).0.unwrap();
            let Summary::Tuned { root, .. } = device.summary else {
                panic!("a tuner")
            };
            assert_eq!(root, Some(0));
            assert_eq!(wrong(&audio), 0);
        }
    }
}
