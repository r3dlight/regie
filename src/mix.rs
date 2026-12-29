//! The decisions: from the stems of a song to a fader, a pan, filters and fader moves for each.
//!
//! Everything is measured on the whole song before anything is decided, which is what working
//! offline buys. The order is that of a mixer who starts from nothing: clean the bottom of each
//! track, set the balance, make room for the voice where another track covers it, set the balance
//! again, then ride the voice against what plays behind it, and spread the tracks left and right.
//!
//! Nothing here judges whether the result sounds good. The rules bring a mix to a balanced
//! starting point by the measures of the literature; the figures they aim at are in [`Rules`].

use crate::align::{self, Aligned, Grid};
use crate::cache;
use crate::chain::{self, Device, Master, Style};
use crate::dawproject::{Band, HIGH_PASS_Q};
use crate::filters::{Biquad, Coeffs};
use crate::loudness::{self, lufs, Measure};
use crate::roles::Role;
use crate::spectrum::{self, db, BANDS};
use crate::stretch::{self, Map};
use crate::twins;
use crate::wav::{self, Audio, WavError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Which tracks get fader moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ride {
    None,
    /// The lead vocal, held against what plays behind it.
    Lead,
    /// The lead vocal, and every other track evened out a little around its own level.
    All,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub ride: Ride,
    /// How far the rides go: 1 is the measure of [`Rules`], 0.5 half of it, 2 twice.
    pub ride_depth: f64,
    pub filters: bool,
    pub masking: bool,
    pub pan: bool,
    /// Whether the tracks that belong behind are made a little duller, and the bands where
    /// several tracks pile up are thinned.
    pub depth: bool,
    pub build_up: bool,
    /// Where the highest peak of the mix is put, in dBFS.
    pub peak_db: f64,
    /// Tempo of the song, for the grid the voices are put on.
    pub bpm: f64,
    /// How far the voices are slid to the grid: 0 for not at all, 1 for all the way.
    pub align: f64,
    /// Lines of the grid in a beat: 2 for eighth notes, 4 for sixteenths.
    pub per_beat: u32,
    /// How far the instruments are brought back to the grid where they drift from it along the
    /// song, by a slight stretch: 0 for not at all, 1 for all the way. The voices go with them.
    pub tight: f64,
    /// How far the fader of a voice comes down on its breaths, in decibels: 0 leaves them to
    /// the plugin that cleans the voice. The breaths stay, lower: needs the plugins to find them.
    pub breaths: f64,
    /// How far the held notes of a voice that shake are steadied (0 for not at all, 1 for all
    /// the way the rule allows), and the most a shaky voice is warmed, in decibels.
    pub steady: f64,
    pub warmth: f64,
    /// What the whole mix goes through at the end, if the plugins are there.
    pub master: Master,
    /// What the whole mix is given in the lows, the low mids, the mids and the highs, in
    /// decibels, to bring its balance towards a reference: the same band on every track, which
    /// is what one equaliser on the mix would do, and can be undone track by track.
    pub toward: [f64; 4],
    /// Whether the takes of a voice made of several (a comp) are brought to one level before
    /// the fader follows it.
    pub takes: bool,
    /// Share of the plate reverb Tôle on the voices, from 0 (none) to 1; it needs the plugins.
    pub plate: f64,
    /// What is kept of that share where the voice is alone, from 0 to 1: with nothing behind
    /// it to cover the plate, the same share sounds like more. 1 leaves it the same everywhere.
    pub plate_alone: f64,
    /// Whether the tracks go through the plugins they need, which are then written on them.
    pub plugins: bool,
    /// What is wanted of the voices, how much of it, and how far they are tuned to their scale
    /// (0 for not at all, 1 for all the way).
    pub voice: Style,
    pub amount: f64,
    pub tune: f64,
    /// The scale the voices are tuned to: the major scale on this root (0 for C), which is also
    /// its relative minor, or `None` to read it from what is sung.
    pub key: Option<u8>,
}

/// The most the mix is given in a part of the spectrum to meet a reference, in decibels. A
/// choice: past that, the difference is in the arrangement or the mastering, not in the mix.
pub const TOWARD_MOST: f64 = 6.0;

impl Options {
    /// The bands that give the mix what [`Options::toward`] says, the same on every track: a
    /// shelf under 110 Hz, bells around 250 Hz and 1.4 kHz, a shelf above 4.5 kHz.
    pub fn toward_bands(&self) -> Vec<Band> {
        let gains = self.toward.map(|gain| half(gain.clamp(-TOWARD_MOST, TOWARD_MOST)));
        let mut bands = Vec::new();
        if gains[0] != 0.0 {
            bands.push(Band::Shelf {
                frequency: 110.0,
                gain_db: gains[0],
                high: false,
            });
        }
        if gains[1] != 0.0 {
            bands.push(Band::Bell {
                frequency: 250.0,
                q: 0.9,
                gain_db: gains[1],
            });
        }
        if gains[2] != 0.0 {
            bands.push(Band::Bell {
                frequency: 1_400.0,
                q: 0.6,
                gain_db: gains[2],
            });
        }
        if gains[3] != 0.0 {
            bands.push(Band::Shelf {
                frequency: 4_500.0,
                gain_db: gains[3],
                high: true,
            });
        }
        bands
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ride: Ride::All,
            ride_depth: 1.0,
            filters: true,
            masking: true,
            pan: true,
            depth: false,
            build_up: false,
            peak_db: -6.0,
            bpm: 120.0,
            align: 0.0,
            breaths: 6.0,
            plate: 0.15,
            plate_alone: 0.5,
            takes: true,
            toward: [0.0; 4],
            per_beat: 4,
            tight: 0.0,
            plugins: false,
            voice: Style::Natural,
            amount: 1.0,
            tune: 0.0,
            key: None,
            steady: 0.0,
            warmth: 0.0,
            master: Master::Off,
        }
    }
}

impl Options {
    /// Everything Régie can do, as the programs offer it: the mix of [`Options::default`], with
    /// the voices put in time and tuned half of the way, and the plugins where they are needed.
    pub fn assisted() -> Self {
        Self {
            align: 0.5,
            tight: 1.0,
            plugins: chain::AVAILABLE,
            tune: 0.5,
            steady: 0.5,
            warmth: 1.5,
            master: Master::Glue,
            depth: true,
            build_up: true,
            ..Self::default()
        }
    }
}

/// The figures the decisions aim at, and where each comes from. Those marked as a choice have no
/// published figure behind them.
pub struct Rules;

impl Rules {
    /// Loudness of the lead vocal against the sum of everything else, in LU. "On average the
    /// vocals are equally loud to the sum of all other tracks" (Pestana and Reiss, "Intelligent
    /// audio production strategies informed by best practices", AES 53rd conference, 2014);
    /// De Man, Leonard, King and Reiss measured −2.7 ± 1.6 LU against the whole mix on 64 mixes
    /// by engineers ("An analysis and evaluation of audio features for multitrack music
    /// mixtures", ISMIR 2014), which is +0.6 LU against the rest.
    pub const LEAD_OVER_BACKING: f64 = 0.0;

    /// Loudness of a track of each role against the average track, in LU. The lead is set apart,
    /// by [`Self::LEAD_OVER_BACKING`].
    ///
    /// The start is equal loudness, which listeners rated close to a manual balance (Mansbridge,
    /// Finn and Reiss, "Implementation and evaluation of autonomous multi-track fader control",
    /// AES 132, 2012). The offsets are the mean differences of the ISMIR 2014 study: bass −9.5 LU
    /// against the mix, kick −13.2, snare −16.8, rest of the drums −12.7, for an average of −11.
    /// That study found them not significantly different from one another, with spreads of 3.5
    /// to 6 LU between engineers: they are a place to start from. Backing vocals are a choice.
    pub fn offset(role: Role) -> f64 {
        match role {
            Role::Bass => 1.5,
            Role::Kick => -2.0,
            Role::Snare => -6.0,
            Role::Drums => -1.5,
            Role::Backing => -3.0,
            Role::Lead | Role::Guitar | Role::Keys | Role::Other => 0.0,
        }
    }

    /// What each track of a role loses when there are `count` of them, in LU: a role played by
    /// four tracks is louder than by one, but not four times. A choice.
    pub fn shared(count: usize) -> f64 {
        -5.0 * (count.max(1) as f64).log10()
    }

    /// Whether a role may get a high-pass filter. "100 Hz, 12 dB per octave, on every track
    /// except bass and kick" is the rule of De Man and Reiss ("A knowledge-engineered autonomous
    /// mixing system", AES 135, 2013); Pestana and Reiss found no ground for filtering everything
    /// alike, so the corner here goes under what each track holds, and 100 Hz is only its
    /// ceiling.
    pub fn filtered(role: Role) -> bool {
        !matches!(role, Role::Kick | Role::Bass)
    }

    /// The highest corner a high-pass filter may take, in hertz.
    pub const HIGHEST_CORNER: f64 = 100.0;
    /// The corner of a voice is at least this, in hertz: the lowest note of a bass singer is at
    /// 82 Hz, and what a vocal microphone picks up under it is rumble and breath. A choice.
    pub const UNDER_THE_VOICE: f64 = 80.0;
    /// Share of the energy of a track a high-pass filter may sit above. A choice.
    pub const LOW_SHARE: f64 = 0.003;
    /// No filter is worth putting in under this corner, in hertz. A choice.
    pub const LOWEST_CORNER: f64 = 30.0;

    /// Band in which the lead vocal is protected from the others, in hertz. That the vocal is
    /// protected from masking is a rule of Pestana and Reiss; the band is a choice.
    pub const VOICE_BAND: (f64, f64) = (300.0, 5_000.0);
    /// Band in which the kick drum is protected from the bass. A choice, after common practice.
    pub const KICK_BAND: (f64, f64) = (40.0, 160.0);
    /// A track is taken to cover the protected one in a band when it comes within this many
    /// decibels of it there, while both play. A choice.
    pub const MASKING_MARGIN: f64 = -6.0;
    /// Deepest cut made against masking, in decibels: the 3 dB of the rule-based system of
    /// De Man and Reiss.
    pub const DEEPEST_CUT: f64 = 3.0;
    /// Width of these cuts: the Q of 2 of Hafezi and Reiss ("Autonomous multitrack equalization
    /// based on masking reduction", JAES, 2015).
    pub const CUT_Q: f64 = 2.0;
    /// Where an instrument drones: between these frequencies, a band that stands more than
    /// [`Rules::HUMP`] decibels above the slope of the track's own spectrum (the line through
    /// its bands from 100 Hz to 4 kHz) is cut by half of what it stands out by,
    /// [`Rules::HUMP_MOST`] at most, over the octave it fills. Choices, from an acoustic guitar
    /// played with the thumb on the strings, whose 220 Hz stood 6 dB out.
    pub const HUMP_BAND: (f64, f64) = (150.0, 350.0);
    pub const HUMP: f64 = 4.0;
    pub const HUMP_MOST: f64 = 4.0;
    pub const HUMP_Q: f64 = 1.4;
    /// The spectrum must keep to its slope within this, in decibels, outside that range: the
    /// guitar did within 3, and a sound made of a few notes does not within 7. A choice.
    pub const HUMP_SCATTER: f64 = 5.0;
    /// Where the two microphones of one instrument go, either side of the middle. A choice:
    /// wide enough to open the instrument, not so wide that it leaves a hole in the middle.
    pub const TWINS: f64 = 0.5;

    /// How far the fader of the lead vocal may move either way, in decibels. Vocals are "kept at
    /// a constant loudness differential to the backing elements" (Pestana and Reiss), who found
    /// no published figure for how fast or how far; ±3 dB is what the corrections by segment of
    /// Ward, Reiss and Athwal stayed within (AES 133, 2012).
    pub const LEAD_RIDE: f64 = 3.0;
    /// Share of the wandering of the vocal against its backing that the ride takes back. A choice.
    pub const LEAD_RIDE_SHARE: f64 = 0.7;
    /// The same for the other tracks, around their own level. Choices.
    pub const OTHER_RIDE: f64 = 1.5;
    pub const OTHER_RIDE_SHARE: f64 = 0.4;
    /// The deepest and the shallowest the rides can be asked to go, as a factor on the reaches and
    /// the shares above. A share never passes the whole of the wandering.
    pub const RIDE_DEPTHS: (f64, f64) = (0.5, 2.0);
    /// Seconds of sound the loudness is read over for the rides: the short-term loudness of
    /// EBU R 128, as in the fader control of Mansbridge, Finn and Reiss.
    pub const RIDE_WINDOW: f64 = 3.0;

    /// Tracks whose weight sits under this frequency stay in the middle, in hertz (Perez-Gonzalez
    /// and Reiss, DAFx-07; Mansbridge, Finn and Reiss, AES 133, 2012).
    pub const CENTRE_BELOW: f64 = 200.0;
    /// A track with more than this share of its power under [`Rules::CENTRE_BELOW`] stays in the
    /// middle, whatever its role.
    pub const MOSTLY_LOW: f64 = 0.5;
    /// A wide file is said to lean to a side from this difference between its channels, as a
    /// share of their power (about 2 dB).
    pub const LEANS: f64 = 0.2;
    /// A file of two channels is placed like one of a single channel when what differs between
    /// its channels is this far under what they share, as a ratio of powers (20 dB). A choice.
    pub const NARROW: f64 = 0.01;
    /// One side is taken for clearer than the other when a track would cover this share less of
    /// what plays there; under it, the track goes to the side that carries less. A choice.
    pub const CLEARER: f64 = 0.1;

    /// How much less a track covers another for being elsewhere between the speakers, in
    /// decibels, when one is hard to a side and the other in the middle. That a sound masks less
    /// from another direction is well established; this figure for a pair of speakers is a
    /// choice.
    pub const APART: f64 = 3.0;

    /// The top of a track that belongs behind is turned down by this much above
    /// [`Rules::DULL_ABOVE`], in decibels: far sounds are duller, and what is duller is heard
    /// further back. Only the backing vocals and the keys are put behind; without a reverb,
    /// which Régie does not place, this and the level are all the depth there is. Choices.
    pub fn behind(role: Role) -> f64 {
        match role {
            Role::Backing => 1.5,
            Role::Keys | Role::Other => 1.0,
            _ => 0.0,
        }
    }
    pub const DULL_ABOVE: f64 = 8_000.0;

    /// A band of the mix piles up when it stands this far above the bands around it, in
    /// decibels, with at least two tracks each bringing a quarter of it. The track that matters
    /// least there is cut by half of what goes over, [`Rules::THINNEST`] at most. Choices.
    pub const PILE: f64 = 4.0;
    pub const PILE_SHARE: f64 = 0.25;
    pub const THINNEST: f64 = 2.0;
    /// Where piles are looked for, in hertz: under it the bass and the kick drum are alone and
    /// meant to stand out, above it there is little but air.
    pub const PILE_BAND: (f64, f64) = (120.0, 6_000.0);

    /// How far from the middle a role is put, 0 to 1. Zero keeps it there: kick, snare, bass and
    /// lead vocal are "the back-bone" of a mix and stay in the middle (Pestana and Reiss). The
    /// widths of the others are a choice.
    pub fn width(role: Role) -> f64 {
        match role {
            Role::Lead | Role::Kick | Role::Snare | Role::Bass => 0.0,
            Role::Drums => 0.35,
            Role::Guitar => 0.6,
            Role::Keys | Role::Backing => 0.5,
            Role::Other => 0.4,
        }
    }
}

/// A stem, as found on disk.
#[derive(Clone, Debug)]
pub struct Source {
    pub name: String,
    pub path: PathBuf,
    pub role: Role,
    /// The role was read from a word of the name that is only close to a known one.
    pub near: bool,
    /// Where the person who mixes wants the track, from −1 (left) to 1 (right); none to let the
    /// spectra decide.
    pub pan: Option<f64>,
    /// Where the track goes from one take to another, in seconds, when it is a comp.
    pub joins: Vec<f64>,
}

/// What can stop the work before it starts.
#[derive(Debug)]
pub enum MixError {
    NoTracks,
    /// Every file is silent.
    Silence,
    File(PathBuf, WavError),
    /// The rate of this file and that of the first one.
    Rates(PathBuf, u32, u32),
}

/// A remark for the person who mixes.
#[derive(Clone, Debug, PartialEq)]
pub enum Remark {
    /// Nothing but silence in the file: left out of the mix.
    Silent,
    /// The file reaches full scale: it may have been clipped before it got here.
    FullScale,
    /// The role was guessed from the sound and not read from the name.
    Guessed,
    /// The role was read from a word that is one letter away from a known one.
    Near,
    /// The file is this many seconds shorter than the longest.
    Shorter(f64),
    /// The fader would have gone above what a mixer has (+6 dB), and stops there.
    FaderAtTop,
    /// Kept in the middle because this share of its power is low, where a track to one side
    /// tilts the mix.
    KeptLow(f64),
    /// The two channels of the file differ, and it already leans to a side by this many
    /// decibels, counted to the right: its pan was left alone.
    Leans(f64),
}

/// The other microphone, for a track that is one of two on one performance, and what was done
/// to set the two against each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Twin {
    /// The file and the name of the other track.
    pub with: PathBuf,
    pub name: String,
    /// The first of the two in the order of the tracks: it goes to the left.
    pub first: bool,
    /// What this track was moved earlier by, in samples, and whether it was turned over.
    pub advance: usize,
    pub inverted: bool,
    /// The same for the other track.
    pub other: (usize, bool),
    pub found: twins::Found,
}

impl Twin {
    fn moved(&self) -> bool {
        self.advance > 0 || self.inverted
    }
}

/// Moves a sound earlier and turns it over, as its twin asks.
fn set_against(audio: &mut Audio, advance: usize, inverted: bool) {
    for channel in &mut audio.channels {
        let frames = channel.len();
        channel.drain(..advance.min(frames));
        channel.resize(frames, 0.0);
        if inverted {
            for sample in channel.iter_mut() {
                *sample = -*sample;
            }
        }
    }
}

/// A sound brought back to the grid. With a twin, the two are stretched as one sound: stretched
/// each for itself, they would be cut at different places and no longer add up.
fn stretched(audio: &Audio, twin: Option<&Twin>, map: &Map) -> Vec<Vec<f32>> {
    let Some((twin, mut other)) = twin.and_then(|twin| load(&twin.with).ok().map(|other| (twin, other))) else {
        return stretch::render(&audio.channels, audio.rate, map);
    };
    set_against(&mut other, twin.other.0, twin.other.1);
    let own = audio.channels.len();
    let mut all = audio.channels.clone();
    if twin.first {
        all.extend(other.channels);
    } else {
        all.splice(0..0, other.channels);
    }
    let mut out = stretch::render(&all, audio.rate, map);
    if twin.first {
        out.truncate(own);
    } else {
        out.drain(..out.len() - own);
    }
    for channel in &mut out {
        channel.resize(audio.frames(), 0.0);
    }
    out
}

/// The sound of a track as the project plays it before the plugins, where that is not its file:
/// set against its twin, and brought back to the grid.
pub fn placed(track: &Track) -> Result<Option<Audio>, MixError> {
    let moved = track.twin.as_ref().is_some_and(Twin::moved);
    if track.timed.is_none() && !moved {
        return Ok(None);
    }
    let mut audio = load(&track.path)?;
    if let Some(twin) = &track.twin {
        set_against(&mut audio, twin.advance, twin.inverted);
    }
    if let Some(map) = &track.timed {
        audio.channels = stretched(&audio, track.twin.as_ref(), map);
    }
    Ok(Some(audio))
}

/// Finds the tracks that are two microphones on one performance, and says how each is set
/// against the other: the later one is moved earlier, and turned over if it is the other way up.
fn pair_up(tracks: &mut [Track]) -> Result<(), MixError> {
    let able: Vec<usize> = (0..tracks.len())
        .filter(|&index| tracks[index].sounds() && !matches!(tracks[index].role, Role::Lead | Role::Backing))
        .collect();
    let together = |a: &Track, b: &Track| a.role == b.role && (a.seconds - b.seconds).abs() < 0.5;
    let wanted: Vec<usize> = able
        .iter()
        .copied()
        .filter(|&index| {
            able.iter()
                .any(|&other| other != index && together(&tracks[index], &tracks[other]))
        })
        .collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let sounds = in_parallel(&wanted, |&index| {
        load(&tracks[index].path).map(|audio| align::mono(&audio.channels))
    });
    let sounds: Vec<Vec<f32>> = sounds.into_iter().collect::<Result<_, _>>()?;
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for a in 0..wanted.len() {
        for b in a + 1..wanted.len() {
            if together(&tracks[wanted[a]], &tracks[wanted[b]]) {
                pairs.push((a, b));
            }
        }
    }
    let rate = tracks[wanted[0]].rate;
    let mut found: Vec<((usize, usize), twins::Found)> = in_parallel(&pairs, |&(a, b)| {
        twins::compare(&sounds[a], &sounds[b], rate).map(|found| ((wanted[a], wanted[b]), found))
    })
    .into_iter()
    .flatten()
    .collect();
    found.sort_by(|a, b| b.1.attacks.total_cmp(&a.1.attacks));
    for ((first, second), found) in found {
        if tracks[first].twin.is_some() || tracks[second].twin.is_some() {
            continue;
        }
        let late = found.lag.unsigned_abs() as usize;
        // The one that is late is the one moved, and turned over if one must be.
        let (one, other) = if found.lag >= 0 {
            ((0, false), (late, found.inverted))
        } else {
            ((late, found.inverted), (0, false))
        };
        for (index, with, is_first, own, theirs) in
            [(first, second, true, one, other), (second, first, false, other, one)]
        {
            tracks[index].twin = Some(Twin {
                with: tracks[with].path.clone(),
                name: tracks[with].name.clone(),
                first: is_first,
                advance: own.0,
                inverted: own.1,
                other: theirs,
                found,
            });
        }
    }
    Ok(())
}

/// What an instrument has too much of where instruments drone, against the slope of its own
/// spectrum: the cut that takes half of it away, if there is enough of it.
fn hump(total: &[f64; BANDS], role: Role) -> Option<Band> {
    if matches!(role, Role::Lead | Role::Backing | Role::Kick | Role::Bass) {
        return None;
    }
    let line: Vec<(f64, f64)> = (0..BANDS)
        .filter(|&band| (100.0..=4_000.0).contains(&spectrum::centre(band)) && total[band] > 0.0)
        .map(|band| (spectrum::centre(band).log2(), db(total[band])))
        .collect();
    if line.len() < 8 {
        return None;
    }
    let count = line.len() as f64;
    let (mean_x, mean_y) = (
        line.iter().map(|point| point.0).sum::<f64>() / count,
        line.iter().map(|point| point.1).sum::<f64>() / count,
    );
    let slope = line.iter().map(|(x, y)| (x - mean_x) * (y - mean_y)).sum::<f64>()
        / line.iter().map(|(x, _)| (x - mean_x).powi(2)).sum::<f64>().max(1e-9);
    let over: Vec<(f64, f64)> = line
        .iter()
        .filter(|(x, _)| (Rules::HUMP_BAND.0.log2()..=Rules::HUMP_BAND.1.log2()).contains(x))
        .map(|(x, y)| (*x, y - (mean_y + slope * (x - mean_x))))
        .collect();
    // The slope only says something of a sound that fills the range: a single note, or a drum,
    // stands out of any line, and is not a drone.
    let beside: Vec<f64> = line
        .iter()
        .filter(|(x, _)| !(Rules::HUMP_BAND.0.log2()..=Rules::HUMP_BAND.1.log2()).contains(x))
        .map(|(x, y)| (y - (mean_y + slope * (x - mean_x))).powi(2))
        .collect();
    let scatter = (beside.iter().sum::<f64>() / beside.len().max(1) as f64).sqrt();
    if scatter > Rules::HUMP_SCATTER {
        return None;
    }
    let most = over.iter().map(|point| point.1).fold(f64::MIN, f64::max);
    let cut = half(((most * 0.5).min(Rules::HUMP_MOST) * 2.0).floor() / 2.0);
    if most < Rules::HUMP || cut < 1.0 {
        return None;
    }
    // In the middle of the bands that stand out nearly as much.
    let high: Vec<&(f64, f64)> = over.iter().filter(|point| point.1 >= most - 2.0).collect();
    let middle = high.iter().map(|point| point.0).sum::<f64>() / high.len() as f64;
    Some(Band::Bell {
        frequency: (2f64.powf(middle) / 5.0).round() * 5.0,
        q: Rules::HUMP_Q,
        gain_db: -cut,
    })
}

/// What was measured on a track and decided for it.
#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    pub path: PathBuf,
    pub role: Role,
    pub channels: usize,
    pub rate: u32,
    pub seconds: f64,
    /// Loudness of the file as it is, played in the middle, in LUFS. `None` for silence.
    pub loudness: Option<f64>,
    /// Highest sample, in dBFS.
    pub peak_db: f64,
    /// Where the weight of the spectrum sits, in hertz.
    pub centroid: f64,
    pub volume_db: f64,
    pub pan: f64,
    /// The pan that was asked for, if one was: `pan` is then that one.
    pub given_pan: Option<f64>,
    pub bands: Vec<Band>,
    pub ride: Vec<(f64, f64)>,
    pub remarks: Vec<Remark>,
    /// How the voice was cut and slid to the grid, if it was looked at.
    pub aligned: Option<Aligned>,
    /// How the instrument was brought back to the grid, if it was: the project then plays the
    /// sound as this map gives it, see [`stretch::render`].
    pub timed: Option<Map>,
    /// The other microphone of the instrument, if the track is one of two on one performance.
    pub twin: Option<Twin>,
    /// Where the voice breathes, from and to in seconds: the fader comes down there.
    pub breaths: Vec<(f64, f64)>,
    /// What was found of a voice that shakes, and what was done about it.
    pub shake: Option<chain::Shake>,
    /// Where the track goes from one take to another, in seconds, and what the fader gives each
    /// take to bring them to one level, in decibels: one more than there are joins, or none.
    pub joins: Vec<f64>,
    pub takes: Vec<f64>,
    /// The plugins of the track, set, in the order the sound goes through them; the equaliser
    /// comes after.
    pub devices: Vec<Device>,
    /// The sound as the pieces and the plugins leave it, if they changed it.
    treated: Option<Arc<Audio>>,
    /// Where the sounds of the track start, in seconds, with a weight each.
    starts: Vec<(f64, f64)>,
    /// K-weighted power in each tenth of a second, filters in, fader at zero.
    power: Vec<f64>,
    /// The same by band.
    spectrum: Vec<[f32; BANDS]>,
    /// One channel, or two that carry nearly the same sound: a track that can be placed.
    narrow: bool,
    /// Where the sound of the file already leans, from −1 (all on the left) to 1.
    lean: f64,
}

/// How the mix measures, before and after.
#[derive(Clone, Copy, Debug, Default)]
pub struct Figures {
    /// Integrated loudness of the mix, in LUFS.
    pub loudness: f64,
    /// Highest sample of the mix, in dBFS.
    pub peak_db: f64,
    /// Loudness of the lead vocal against the rest, in LU, and how much it wanders (the spread
    /// that holds two thirds of the time). `None` without a lead vocal.
    pub lead: Option<(f64, f64)>,
    /// Loudness of the left channel against the right one, in LU.
    pub left_over_right: f64,
    /// How much the other tracks cover the voice where it lives: their level against it in the
    /// worst band, in decibels, for the worst track. `None` without a lead vocal.
    pub covered: Option<f64>,
}

pub struct Mix {
    pub tracks: Vec<Track>,
    pub rate: u32,
    pub seconds: f64,
    /// The stems added as they are, brought to the loudness of the proposed mix.
    pub before: Audio,
    pub after: Audio,
    pub was: Figures,
    pub is: Figures,
    /// What the stems add up to with every fader at zero: its peak in dBFS.
    pub raw_peak_db: f64,
    /// The grid the voices were put on, or would have been had the other tracks sat on it;
    /// `None` if that was not asked.
    pub grid: Option<Grid>,
    /// What sits on the master, if anything: the tape machine, set.
    pub master: Option<Device>,
}

fn amplitude_db(value: f64) -> f64 {
    20.0 * value.max(1e-9).log10()
}

fn gain(db: f64) -> f64 {
    10f64.powf(db / 10.0)
}

fn half(db: f64) -> f64 {
    (db * 2.0).round() / 2.0
}

/// The filters of a track, applied to one channel.
fn filtered(channel: &[f32], bands: &[Band], rate: u32) -> Vec<f32> {
    let mut filters: Vec<Biquad> = bands
        .iter()
        .map(|band| {
            Biquad::new(match *band {
                Band::HighPass { frequency } => Coeffs::high_pass(rate as f64, frequency, HIGH_PASS_Q),
                Band::Bell { frequency, q, gain_db } => Coeffs::bell(rate as f64, frequency, q, gain_db),
                Band::Shelf {
                    frequency,
                    gain_db,
                    high,
                } => Coeffs::shelf(rate as f64, frequency, gain_db, high),
            })
        })
        .collect();
    channel
        .iter()
        .map(|&x| filters.iter_mut().fold(x as f64, |x, filter| filter.process(x)) as f32)
        .collect()
}

/// A file as the mixer hears it with the pan in the middle: a mono file plays in both speakers.
fn as_heard(audio: &Audio, bands: &[Band]) -> Vec<Vec<f32>> {
    let mut channels: Vec<Vec<f32>> = audio
        .channels
        .iter()
        .map(|channel| filtered(channel, bands, audio.rate))
        .collect();
    if channels.len() == 1 {
        channels.push(channels[0].clone());
    }
    channels
}

fn load(source: &Path) -> Result<Audio, MixError> {
    wav::read(source).map_err(|error| MixError::File(source.to_path_buf(), error))
}

/// Runs `work` on every item, on as many threads as the machine has cores, and keeps the order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |count| count.get())
        .min(items.len().max(1));
    let mut results: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots = std::sync::Mutex::new(&mut results);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(index) else { break };
                let result = work(item);
                slots.lock().expect("no thread panics while it holds the results")[index] = Some(result);
            });
        }
    });
    results
        .into_iter()
        .map(|result| result.expect("every item was worked on"))
        .collect()
}

/// The corner of the high-pass filter a track can take without losing anything: under the
/// lowest band that holds some of its energy, and no higher than its role allows.
fn corner(total: &[f64; BANDS], role: Role) -> Option<f64> {
    let energy: f64 = total.iter().sum();
    if energy <= 0.0 || !Rules::filtered(role) {
        return None;
    }
    let mut below = 0.0;
    let mut first = BANDS - 1;
    for (band, &power) in total.iter().enumerate() {
        below += power;
        if below > energy * Rules::LOW_SHARE {
            first = band;
            break;
        }
    }
    // The lower edge of that band, and a third of an octave of margin under it, where the
    // filter is already 3 dB down.
    let mut frequency = (spectrum::centre(first) * 2f64.powf(-0.5)).min(Rules::HIGHEST_CORNER);
    if matches!(role, Role::Lead | Role::Backing) {
        // Whatever a microphone picked up under the lowest note a voice sings is not the voice.
        frequency = frequency.max(Rules::UNDER_THE_VOICE);
    }
    let rounded = if frequency < 100.0 {
        (frequency / 5.0).round() * 5.0
    } else {
        (frequency / 10.0).round() * 10.0
    };
    (rounded >= Rules::LOWEST_CORNER).then_some(rounded)
}

fn totals(spectrum: &[[f32; BANDS]]) -> [f64; BANDS] {
    let mut total = [0.0; BANDS];
    for frame in spectrum {
        for (sum, &power) in total.iter_mut().zip(frame) {
            *sum += power as f64;
        }
    }
    total
}

fn centroid(total: &[f64; BANDS]) -> f64 {
    let energy: f64 = total.iter().sum();
    if energy <= 0.0 {
        return 0.0;
    }
    let mean_log: f64 = total
        .iter()
        .enumerate()
        .map(|(band, power)| power * spectrum::centre(band).ln())
        .sum::<f64>()
        / energy;
    mean_log.exp()
}

/// A role for a track whose name says nothing, when its sound leaves little doubt: nearly all of
/// it at the bottom is a bass, or a kick drum if it comes in short hits.
fn guessed(total: &[f64; BANDS], power: &[f64]) -> Option<Role> {
    let energy: f64 = total.iter().sum();
    let low: f64 = total
        .iter()
        .enumerate()
        .filter(|(band, _)| spectrum::centre(*band) < 180.0)
        .map(|(_, p)| p)
        .sum();
    if energy <= 0.0 || low / energy < 0.75 {
        return None;
    }
    let loudest = power.iter().copied().fold(0.0, f64::max);
    let sounding = power.iter().filter(|&&p| p > loudest * 0.05).count() as f64;
    let mean = power.iter().sum::<f64>() / power.len().max(1) as f64;
    // Hits: the loudest tenth of a second far above the average, and most of the time near silence.
    Some(if loudest > mean * 6.0 && sounding < power.len() as f64 * 0.4 {
        Role::Kick
    } else {
        Role::Bass
    })
}

/// First pass over a file: what it is, what it holds, and its high-pass filter.
fn measured(source: &Source, options: &Options) -> Result<(Track, Audio), MixError> {
    let audio = load(&source.path)?;
    let raw = as_heard(&audio, &[]);
    let raw_spectrum = spectrum::bands(&raw, audio.rate);
    let total = totals(&raw_spectrum);
    let raw_power = loudness::weighted_power(&raw, audio.rate, Measure::TRACK);
    let peak = audio
        .channels
        .iter()
        .flatten()
        .fold(0.0f32, |peak, x| peak.max(x.abs())) as f64;
    let mut remarks = Vec::new();
    if source.near {
        remarks.push(Remark::Near);
    }
    let mut role = source.role;
    if role == Role::Other {
        if let Some(guess) = guessed(&total, &raw_power) {
            role = guess;
            remarks.push(Remark::Guessed);
        }
    }
    let loudness = loudness::integrated(&raw_power, Measure::TRACK);
    if loudness.is_none() {
        remarks.push(Remark::Silent);
    }
    if peak >= 0.999 {
        remarks.push(Remark::FullScale);
    }
    let mut bands = Vec::new();
    if options.filters && loudness.is_some() {
        if let Some(frequency) = corner(&total, role) {
            bands.push(Band::HighPass { frequency });
        }
    }
    if options.masking && loudness.is_some() {
        bands.extend(hump(&total, role));
    }
    if options.depth && loudness.is_some() && Rules::behind(role) > 0.0 {
        bands.push(Band::Shelf {
            frequency: Rules::DULL_ABOVE,
            gain_db: -Rules::behind(role),
            high: true,
        });
    }
    if loudness.is_some() {
        bands.extend(options.toward_bands());
    }
    let (power, spectrum) = if bands.is_empty() {
        (raw_power, raw_spectrum)
    } else {
        let heard = as_heard(&audio, &bands);
        (
            loudness::weighted_power(&heard, audio.rate, Measure::TRACK),
            spectrum::bands(&heard, audio.rate),
        )
    };
    // What plays the rhythm says where the grid is.
    let mut starts = Vec::new();
    if (options.align > 0.0 || options.tight > 0.0) && loudness.is_some() && !matches!(role, Role::Lead | Role::Backing)
    {
        let level = align::envelope(&align::mono(&audio.channels), audio.rate);
        starts = align::starts(&level)
            .iter()
            .map(|start| (start.at as f64 * align::HOP, start.rise as f64))
            .collect();
    }
    let track = Track {
        name: source.name.clone(),
        path: source.path.clone(),
        role,
        channels: audio.channels.len(),
        rate: audio.rate,
        seconds: audio.seconds(),
        loudness,
        peak_db: amplitude_db(peak),
        centroid: centroid(&totals(&spectrum)),
        volume_db: 0.0,
        pan: 0.0,
        given_pan: source.pan.map(|pan| pan.clamp(-1.0, 1.0)),
        bands,
        ride: Vec::new(),
        remarks,
        aligned: None,
        timed: None,
        twin: None,
        breaths: Vec::new(),
        shake: None,
        joins: source.joins.clone(),
        takes: Vec::new(),
        devices: Vec::new(),
        treated: None,
        starts,
        power,
        spectrum,
        narrow: narrow(&audio),
        lean: lean(&audio),
    };
    Ok((track, audio))
}

/// A track holds sound in the bands that are within this of its strongest one, in decibels. A
/// choice: what is further down is there, but is not what the track is heard for.
pub const RANGE_UNDER: f32 = 20.0;

impl Track {
    /// The power of the track in each third of an octave over the whole song, filters in,
    /// against its strongest band, in decibels: 0 for the strongest. Nothing for silence.
    pub fn tones(&self) -> Option<[f32; BANDS]> {
        let total = totals(&self.spectrum);
        let most = total.iter().copied().fold(0.0, f64::max);
        if most <= 0.0 {
            return None;
        }
        let mut tones = [0.0f32; BANDS];
        for (tone, power) in tones.iter_mut().zip(total) {
            *tone = (10.0 * (power / most).max(1e-12).log10()) as f32;
        }
        Some(tones)
    }

    /// The range of frequencies the track holds sound in, in hertz: from the lower edge of the
    /// lowest band within [`RANGE_UNDER`] of the strongest to the upper edge of the highest.
    pub fn range(&self) -> Option<(f64, f64)> {
        let tones = self.tones()?;
        let held = |band: &usize| tones[*band] >= -RANGE_UNDER;
        let (lowest, highest) = ((0..BANDS).find(held)?, (0..BANDS).rev().find(held)?);
        let edge = 2f64.powf(1.0 / 6.0);
        Some((spectrum::centre(lowest) / edge, spectrum::centre(highest) * edge))
    }

    /// The sound of the track as the mix takes it: after its pieces and its plugins.
    fn sound(&self) -> Result<Arc<Audio>, MixError> {
        match &self.treated {
            Some(audio) => Ok(audio.clone()),
            None => load(&self.path).map(Arc::new),
        }
    }

    fn sounds(&self) -> bool {
        self.loudness.is_some()
    }

    /// Loudness with the filters in and the fader at zero, in LUFS.
    fn filtered_loudness(&self) -> f64 {
        loudness::integrated(&self.power, Measure::TRACK).unwrap_or(loudness::ABSOLUTE_GATE)
    }

    /// Tenths of a second in which the track plays: within 20 LU of its own loudness.
    fn playing(&self) -> Vec<bool> {
        let floor = gain(self.filtered_loudness() + 0.691 - 20.0);
        loudness::windows(&self.power, Measure::TRACK.tenths)
            .into_iter()
            .map(|power| power > floor)
            .collect()
    }
}

/// Sets every fader for the balance of [`Rules`]. The level of the whole is left for later.
fn balance(tracks: &mut [Track]) {
    let count = |role: Role| {
        tracks
            .iter()
            .filter(|track| track.sounds() && track.role == role)
            .count()
    };
    let counts: Vec<usize> = tracks.iter().map(|track| count(track.role)).collect();
    for (track, count) in tracks.iter_mut().zip(counts) {
        if track.sounds() {
            track.volume_db = Rules::offset(track.role) + Rules::shared(count) - track.filtered_loudness();
        }
    }
    // The lead vocal against the sum of the rest.
    let power_of = |tracks: &[Track], lead: bool| -> f64 {
        tracks
            .iter()
            .filter(|track| track.sounds() && (track.role == Role::Lead) == lead)
            .map(|track| gain(track.filtered_loudness() + track.volume_db))
            .sum()
    };
    let (lead, backing) = (power_of(tracks, true), power_of(tracks, false));
    if lead > 0.0 && backing > 0.0 {
        let correction = Rules::LEAD_OVER_BACKING - 10.0 * (lead / backing).log10();
        for track in tracks.iter_mut().filter(|track| track.role == Role::Lead) {
            track.volume_db += correction;
        }
    }
}

/// Level of `masker` against `protected` in each band, in decibels, over the time `protected`
/// plays, with the faders where they are. `None` where the protected track has too little to be
/// covered.
fn covering(protected: &Track, masker: &Track, range: (f64, f64)) -> [Option<f64>; BANDS] {
    let playing = protected.playing();
    let (mut ours, mut theirs) = ([0.0f64; BANDS], [0.0f64; BANDS]);
    for (frame, _) in playing.iter().enumerate().filter(|(_, playing)| **playing) {
        for band in 0..BANDS {
            ours[band] += protected.spectrum.get(frame).map_or(0.0, |bands| bands[band] as f64);
            theirs[band] += masker.spectrum.get(frame).map_or(0.0, |bands| bands[band] as f64);
        }
    }
    let in_range = |band: usize| (range.0..=range.1).contains(&spectrum::centre(band));
    let strongest = (0..BANDS)
        .filter(|&band| in_range(band))
        .map(|band| ours[band])
        .fold(0.0, f64::max);
    let mut out = [None; BANDS];
    for band in (0..BANDS).filter(|&band| in_range(band)) {
        // Only where the protected track has something to say: within 12 dB of its strongest band.
        if strongest > 0.0 && ours[band] > strongest * gain(-12.0) {
            out[band] = Some(db(theirs[band] / ours[band]) + masker.volume_db - protected.volume_db);
        }
    }
    out
}

/// The worst band of a masker against a protected track: its centre and by how much it covers.
fn worst(protected: &Track, masker: &Track, range: (f64, f64)) -> Option<(f64, f64)> {
    covering(protected, masker, range)
        .iter()
        .enumerate()
        .filter_map(|(band, level)| level.map(|level| (spectrum::centre(band), level)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Cuts on the tracks that cover the lead vocal where it lives, and on the bass where it covers
/// the kick drum. Returns whether anything was cut.
fn make_room(tracks: &mut [Track]) -> bool {
    let mut cuts: Vec<(usize, Band)> = Vec::new();
    type Masks<'a> = &'a dyn Fn(Role) -> bool;
    let pairs: [(Role, (f64, f64), Masks); 2] = [
        (Role::Lead, Rules::VOICE_BAND, &|role| {
            !matches!(role, Role::Lead | Role::Kick | Role::Bass)
        }),
        (Role::Kick, Rules::KICK_BAND, &|role| role == Role::Bass),
    ];
    for (role, range, masks) in pairs {
        for protected in tracks.iter().filter(|track| track.sounds() && track.role == role) {
            for (index, masker) in tracks.iter().enumerate() {
                if !masker.sounds() || !masks(masker.role) {
                    continue;
                }
                let Some((frequency, level)) = worst(protected, masker, range) else {
                    continue;
                };
                // What plays elsewhere between the speakers covers less.
                let level = level - Rules::APART * (masker.pan - protected.pan).abs();
                // Half of what goes over the margin is taken off: the rest is the arrangement.
                let cut = half(((level - Rules::MASKING_MARGIN) * 0.5).min(Rules::DEEPEST_CUT));
                if cut >= 1.0 {
                    let band = Band::Bell {
                        frequency: frequency.round(),
                        q: Rules::CUT_Q,
                        gain_db: -cut,
                    };
                    // One cut for a protected role: the deepest, if there are two lead vocals.
                    match cuts.iter_mut().find(|(at, old)| {
                        *at == index
                            && matches!(old, Band::Bell { frequency, .. } if (range.0..=range.1).contains(frequency))
                    }) {
                        Some((_, Band::Bell { gain_db, .. })) if *gain_db <= -cut => {}
                        Some(old) => old.1 = band,
                        None => cuts.push((index, band)),
                    }
                }
            }
        }
    }
    for (index, band) in &cuts {
        tracks[*index].bands.push(*band);
    }
    !cuts.is_empty()
}

/// How much a role matters in the middle of the spectrum: the higher, the later it is cut.
fn standing(role: Role) -> u8 {
    match role {
        Role::Lead => 5,
        Role::Snare | Role::Kick => 4,
        Role::Bass | Role::Drums => 3,
        Role::Guitar | Role::Backing => 2,
        Role::Keys | Role::Other => 1,
    }
}

/// Thins the bands where several tracks pile up: the one that matters least there gets a cut.
/// Returns whether anything was cut.
fn thin_out(tracks: &mut [Track]) -> bool {
    let sounding: Vec<usize> = (0..tracks.len()).filter(|&index| tracks[index].sounds()).collect();
    let shares: Vec<[f64; BANDS]> = sounding
        .iter()
        .map(|&index| {
            let mut total = totals(&tracks[index].spectrum);
            for band in &mut total {
                *band *= gain(tracks[index].volume_db);
            }
            total
        })
        .collect();
    let level: Vec<f64> = (0..BANDS)
        .map(|band| db(shares.iter().map(|share| share[band]).sum::<f64>()))
        .collect();
    let mut cuts: Vec<(usize, Band)> = Vec::new();
    for band in 3..BANDS - 3 {
        if !(Rules::PILE_BAND.0..=Rules::PILE_BAND.1).contains(&spectrum::centre(band)) {
            continue;
        }
        // The bands around, an octave either side, the nearest two left out.
        let around = [band - 3, band - 2, band + 2, band + 3];
        let over =
            level[band] - around.iter().map(|&other| level[other]).sum::<f64>() / around.len() as f64 - Rules::PILE;
        let whole: f64 = shares.iter().map(|share| share[band]).sum();
        let mut bringing: Vec<usize> = (0..sounding.len())
            .filter(|&n| shares[n][band] >= Rules::PILE_SHARE * whole)
            .collect();
        if over <= 0.0 || bringing.len() < 2 {
            continue;
        }
        // Two microphones on one instrument do not pile up: they are that instrument.
        if let [one, other] = bringing.as_slice() {
            let (one, other) = (&tracks[sounding[*one]], &tracks[sounding[*other]]);
            if one.twin.as_ref().is_some_and(|twin| twin.with == other.path) {
                continue;
            }
        }
        bringing.sort_by_key(|&n| standing(tracks[sounding[n]].role));
        let index = sounding[bringing[0]];
        let cut = half((over * 0.5).min(Rules::THINNEST));
        // One such cut for a track, and none where it has been cut already.
        let near = |frequency: f64| (frequency / spectrum::centre(band)).log2().abs() < 0.5;
        let taken = tracks[index]
            .bands
            .iter()
            .any(|old| matches!(old, Band::Bell { frequency, .. } if near(*frequency)))
            || cuts.iter().any(|(at, _)| *at == index);
        if cut >= 1.0 && tracks[index].role != Role::Lead && !taken {
            cuts.push((
                index,
                Band::Bell {
                    frequency: spectrum::centre(band).round(),
                    q: Rules::CUT_Q,
                    gain_db: -cut,
                },
            ));
        }
    }
    for (index, band) in &cuts {
        tracks[*index].bands.push(*band);
    }
    !cuts.is_empty()
}

/// Reads again the tracks whose filters changed.
fn measure_again(tracks: &mut [Track], changed: &[bool]) -> Result<(), MixError> {
    let again: Vec<usize> = (0..tracks.len()).filter(|&index| changed[index]).collect();
    let results = in_parallel(&again, |&index| {
        let audio = tracks[index].sound()?;
        let heard = as_heard(&audio, &tracks[index].bands);
        Ok((
            loudness::weighted_power(&heard, audio.rate, Measure::TRACK),
            spectrum::bands(&heard, audio.rate),
        ))
    });
    for (index, result) in again.into_iter().zip(results) {
        let (power, spectrum) = result?;
        tracks[index].power = power;
        tracks[index].spectrum = spectrum;
    }
    Ok(())
}

/// Mean of `values` over a window of `tenths` centred on each tenth of a second.
fn centred(values: &[f64], tenths: usize) -> Vec<f64> {
    let half = tenths / 2;
    let mut sums = vec![0.0; values.len() + 1];
    for (n, value) in values.iter().enumerate() {
        sums[n + 1] = sums[n] + value;
    }
    (0..values.len())
        .map(|n| {
            let (from, to) = (n.saturating_sub(half), (n + half + 1).min(values.len()));
            (sums[to] - sums[from]) / (to - from) as f64
        })
        .collect()
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    (!values.is_empty()).then(|| values[values.len() / 2])
}

/// A curve given every tenth of a second, as few points joined by straight lines, on half
/// decibels: a fader a person could have moved, and can move again.
fn as_points(curve: &[f64]) -> Vec<(f64, f64)> {
    fn keep(curve: &[f64], from: usize, to: usize, kept: &mut Vec<usize>) {
        let (mut worst, mut at) = (0.0, from);
        for n in from + 1..to {
            let line = curve[from] + (curve[to] - curve[from]) * (n - from) as f64 / (to - from) as f64;
            if (curve[n] - line).abs() > worst {
                worst = (curve[n] - line).abs();
                at = n;
            }
        }
        if worst > 0.3 {
            keep(curve, from, at, kept);
            kept.push(at);
            keep(curve, at, to, kept);
        }
    }
    if curve.is_empty() {
        return Vec::new();
    }
    let mut kept = vec![0];
    keep(curve, 0, curve.len() - 1, &mut kept);
    kept.push(curve.len() - 1);
    kept.dedup();
    let mut points: Vec<(f64, f64)> = kept
        .into_iter()
        .map(|n| (n as f64 * loudness::HOP, half(curve[n]) + 0.0))
        .collect();
    // Three points in a row at the same height: the middle one says nothing.
    let mut n = 1;
    while n + 1 < points.len() {
        if points[n - 1].1 == points[n].1 && points[n].1 == points[n + 1].1 {
            points.remove(n);
        } else {
            n += 1;
        }
    }
    if points.iter().all(|point| point.1 == 0.0) {
        points.clear();
    }
    points
}

/// The fader moves of a track from the level it should make up in each tenth of a second, where
/// it plays. Where it does not, the fader travels to where the next phrase needs it.
fn ride(wanted: &[Option<f64>], reach: f64) -> Vec<f64> {
    let known: Vec<(usize, f64)> = wanted
        .iter()
        .enumerate()
        .filter_map(|(n, value)| value.map(|value| (n, value.clamp(-reach, reach))))
        .collect();
    if known.is_empty() {
        return vec![0.0; wanted.len()];
    }
    let mut curve = vec![0.0; wanted.len()];
    let mut next = 0;
    for (n, value) in curve.iter_mut().enumerate() {
        while next < known.len() && known[next].0 < n {
            next += 1;
        }
        *value = match (next.checked_sub(1).map(|before| known[before]), known.get(next)) {
            (_, Some(&(at, value))) if at == n => value,
            (Some((from, a)), Some(&(to, b))) => a + (b - a) * (n - from) as f64 / (to - from) as f64,
            (Some((_, a)), None) => a,
            (None, Some(&(_, b))) => b,
            (None, None) => 0.0,
        };
    }
    // A second of smoothing: a hand on a fader, not a compressor.
    centred(&curve, 11)
}

/// Level of the lead vocals against the rest in each tenth of a second where they sing, in LU,
/// read over [`Rules::RIDE_WINDOW`], with the faders and the rides where they are.
fn lead_against_backing(tracks: &[Track], rides: &[Vec<f64>], length: usize) -> Vec<Option<f64>> {
    let window = (Rules::RIDE_WINDOW / loudness::HOP) as usize;
    let sum = |lead: bool| {
        let mut power = vec![0.0; length];
        for (track, ride) in tracks
            .iter()
            .zip(rides)
            .filter(|(track, _)| track.sounds() && (track.role == Role::Lead) == lead)
        {
            for (n, slot) in power.iter_mut().enumerate() {
                let moved = track.volume_db + ride.get(n).copied().unwrap_or(0.0);
                *slot += track.power.get(n).copied().unwrap_or(0.0) * gain(moved);
            }
        }
        power
    };
    let (lead, backing) = (sum(true), sum(false));
    let singing = singing(tracks, length);
    let (lead, backing) = (centred(&lead, window), centred(&backing, window));
    let floor = gain(loudness::ABSOLUTE_GATE + 0.691);
    (0..length)
        .map(|n| (singing[n] && lead[n] > floor && backing[n] > floor).then(|| 10.0 * (lead[n] / backing[n]).log10()))
        .collect()
}

/// Where the level of the vocal against its backing sits, and how much it wanders: the median,
/// and half the width of what holds two thirds of the time.
fn wander(ratio: &[Option<f64>]) -> Option<(f64, f64)> {
    let mut values: Vec<f64> = ratio.iter().flatten().copied().collect();
    values.sort_by(f64::total_cmp);
    let at = |share: f64| values[((values.len() - 1) as f64 * share).round() as usize];
    (!values.is_empty()).then(|| (at(0.5), (at(5.0 / 6.0) - at(1.0 / 6.0)) / 2.0))
}

fn rides(tracks: &[Track], options: &Options, length: usize) -> Vec<Vec<f64>> {
    let mut rides = vec![vec![0.0; length]; tracks.len()];
    if options.ride == Ride::None {
        return rides;
    }
    let window = (Rules::RIDE_WINDOW / loudness::HOP) as usize;
    let depth = options.ride_depth.clamp(Rules::RIDE_DEPTHS.0, Rules::RIDE_DEPTHS.1);
    let (other_share, lead_share) = (
        (Rules::OTHER_RIDE_SHARE * depth).min(1.0),
        (Rules::LEAD_RIDE_SHARE * depth).min(1.0),
    );
    if options.ride == Ride::All {
        for (track, ride_of) in tracks
            .iter()
            .zip(rides.iter_mut())
            .filter(|(track, _)| track.sounds() && track.role != Role::Lead)
        {
            let playing = track.playing();
            let level: Vec<f64> = centred(&track.power, window).into_iter().map(lufs).collect();
            let Some(usual) = median(
                level
                    .iter()
                    .zip(&playing)
                    .filter(|(_, p)| **p)
                    .map(|(l, _)| *l)
                    .collect(),
            ) else {
                continue;
            };
            let wanted: Vec<Option<f64>> = (0..length)
                .map(|n| {
                    playing
                        .get(n)
                        .copied()
                        .unwrap_or(false)
                        .then(|| other_share * (usual - level[n]))
                })
                .collect();
            *ride_of = ride(&wanted, Rules::OTHER_RIDE * depth);
        }
    }
    // The vocal last, against the backing as the other rides leave it.
    let ratio = lead_against_backing(tracks, &rides, length);
    if let Some((usual, _)) = wander(&ratio) {
        let wanted: Vec<Option<f64>> = ratio
            .iter()
            .map(|ratio| ratio.map(|ratio| lead_share * (usual - ratio)))
            .collect();
        let curve = ride(&wanted, Rules::LEAD_RIDE * depth);
        for (track, ride_of) in tracks.iter().zip(rides.iter_mut()) {
            if track.sounds() && track.role == Role::Lead {
                *ride_of = curve.clone();
            }
        }
    }
    rides
}

/// Whether the two channels of a file carry nearly the same sound.
fn narrow(audio: &Audio) -> bool {
    let [left, right] = audio.channels.as_slice() else {
        return true;
    };
    let (mut shared, mut apart) = (0.0, 0.0);
    for (&l, &r) in left.iter().zip(right) {
        let (l, r) = (l as f64, r as f64);
        shared += (l + r) * (l + r);
        apart += (l - r) * (l - r);
    }
    apart <= shared * Rules::NARROW
}

/// Where the sound of a file of two channels leans, by the power of each: −1 if it is all on the
/// left, 1 if it is all on the right.
fn lean(audio: &Audio) -> f64 {
    let [left, right] = audio.channels.as_slice() else {
        return 0.0;
    };
    let power = |channel: &[f32]| channel.iter().map(|&x| x as f64 * x as f64).sum::<f64>();
    let (left, right) = (power(left), power(right));
    if left + right > 0.0 {
        (right - left) / (left + right)
    } else {
        0.0
    }
}

/// The share of the power of a track under the range the ear places.
fn low_share(track: &Track) -> f64 {
    let bands = totals(&track.spectrum);
    let low: f64 = bands
        .iter()
        .enumerate()
        .filter(|(band, _)| spectrum::centre(*band) < Rules::CENTRE_BELOW)
        .map(|(_, power)| power)
        .sum();
    let all: f64 = bands.iter().sum();
    if all > 0.0 {
        low / all
    } else {
        1.0
    }
}

/// Places the tracks between left and right by what their spectra contend for.
///
/// The roles that hold the middle stay there, with what is mostly low and what is already wide.
/// The others are placed one by one, the loudest first, each on the side where it covers less of
/// what already plays, band by band: two tracks that share a range end up apart, whatever their
/// roles. Where neither side is clearer, the track goes to the one that carries less. A wide
/// file that already leans to a side counts there, so that the others answer it. A pan that was
/// asked for is kept as it is, and the others are placed around it. With `free` unset, only the
/// pans asked for are applied.
fn spread(tracks: &mut [Track], free: bool) {
    // What a track brings to a side, band by band, above the range the ear does not place.
    let heard = |track: &Track| {
        let mut bands = totals(&track.spectrum);
        let fader = gain(track.volume_db);
        for (band, power) in bands.iter_mut().enumerate() {
            *power *= if spectrum::centre(band) < Rules::CENTRE_BELOW {
                0.0
            } else {
                fader
            };
        }
        bands
    };
    let mut sides = [[0.0f64; BANDS]; 2];
    let lean = |sides: &mut [[f64; BANDS]; 2], bands: &[f64; BANDS], pan: f64| {
        for (sum, power) in sides[usize::from(pan > 0.0)].iter_mut().zip(bands) {
            *sum += power * pan.abs();
        }
    };
    let placeable = |track: &Track| {
        track.sounds()
            && track.given_pan.is_none()
            && track.narrow
            && Rules::width(track.role) > 0.0
            && low_share(track) < Rules::MOSTLY_LOW
            && track.twin.is_none()
    };
    // The two microphones of one instrument go either side of the middle, unless one of them
    // was put somewhere: their lows, set against each other, stay in the middle by themselves.
    let asked: Vec<PathBuf> = tracks
        .iter()
        .filter(|track| track.given_pan.is_some())
        .map(|track| track.path.clone())
        .collect();
    let seat = |track: &Track| {
        track
            .twin
            .as_ref()
            .filter(|twin| free && track.sounds() && track.given_pan.is_none() && !asked.contains(&twin.with))
            .map(|twin| if twin.first { -Rules::TWINS } else { Rules::TWINS })
    };
    for track in tracks.iter_mut() {
        track.pan = track.given_pan.or(seat(track)).unwrap_or(0.0);
        // What stays where it is weighs where it is heard: at the pan asked for, or where a wide
        // file leans by itself.
        let stands = if track.given_pan.is_some() || seat(track).is_some() {
            track.pan
        } else {
            track.lean
        };
        if track.sounds() && stands != 0.0 && !(free && placeable(track)) {
            lean(&mut sides, &heard(track), stands);
        }
    }
    if !free {
        return;
    }
    let weight = |track: &Track| gain(track.filtered_loudness() + track.volume_db);
    let mut order: Vec<usize> = (0..tracks.len()).filter(|&index| placeable(&tracks[index])).collect();
    order.sort_by(|&a, &b| weight(&tracks[b]).total_cmp(&weight(&tracks[a])));
    // A track with nothing to stand against does not go as far out.
    let alone = order.len() == 1 && sides.iter().flatten().all(|&power| power == 0.0);
    for (place, &index) in order.iter().enumerate() {
        let role = tracks[index].role;
        let rank = order[..place]
            .iter()
            .filter(|&&other| tracks[other].role == role)
            .count();
        let reach = Rules::width(role) * if alone { 0.6 } else { 1.0 };
        // Each pair of a role a little further in than the one before.
        let position = reach * (1.0 - 0.25 * (rank / 2) as f64).max(0.4);
        let position = (position * 20.0).round() / 20.0;
        let bands = heard(&tracks[index]);
        let covered = |side: usize| -> f64 {
            bands
                .iter()
                .zip(&sides[side])
                .map(|(own, there)| (own * position).min(*there))
                .sum()
        };
        let carried = |side: usize| -> f64 { sides[side].iter().sum() };
        let (left, right) = (covered(0), covered(1));
        let to_right = if (left - right).abs() > Rules::CLEARER * left.max(right) {
            right < left
        } else {
            carried(1) < carried(0)
        };
        tracks[index].pan = if to_right { position } else { -position };
        lean(&mut sides, &bands, tracks[index].pan);
    }
}

/// Gains of a pan position on the left and on the right: the same power wherever the track is,
/// and neither side touched in the middle.
pub fn pan_gains(pan: f64) -> (f64, f64) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f64::consts::FRAC_PI_4;
    (
        std::f64::consts::SQRT_2 * angle.cos(),
        std::f64::consts::SQRT_2 * angle.sin(),
    )
}

/// The fader of a track at every sample: its points joined by straight lines, in decibels.
fn fader(track: &Track, frames: usize) -> Vec<f32> {
    let per_second = track.rate as f64;
    let mut out = Vec::with_capacity(frames);
    let mut next = 0;
    for n in 0..frames {
        let time = n as f64 / per_second;
        while next < track.ride.len() && track.ride[next].0 < time {
            next += 1;
        }
        let moved = match (
            next.checked_sub(1).map(|before| track.ride[before]),
            track.ride.get(next),
        ) {
            (Some((from, a)), Some(&(to, b))) if to > from => a + (b - a) * (time - from) / (to - from),
            (_, Some(&(_, b))) => b,
            (Some((_, a)), None) => a,
            (None, None) => 0.0,
        };
        out.push(10f64.powf((track.volume_db + moved) / 20.0) as f32);
    }
    out
}

fn add(mix: &mut [Vec<f32>], channels: &[Vec<f32>]) {
    for (sum, channel) in mix.iter_mut().zip(channels) {
        for (sum, x) in sum.iter_mut().zip(channel) {
            *sum += x;
        }
    }
}

/// A track as it leaves the mixer: filters, fader and its moves, pan.
fn rendered(track: &Track, audio: &Audio) -> Vec<Vec<f32>> {
    let mut channels = as_heard(audio, &track.bands);
    let fader = fader(track, audio.frames());
    let (left, right) = pan_gains(track.pan);
    for (channel, side) in channels.iter_mut().zip([left, right]) {
        for (x, level) in channel.iter_mut().zip(&fader) {
            *x *= level * side as f32;
        }
    }
    channels
}

fn peak_of(channels: &[Vec<f32>]) -> f64 {
    channels.iter().flatten().fold(0.0f32, |peak, x| peak.max(x.abs())) as f64
}

/// Level of the vocal against the rest, both as sound, and how much it wanders: see [`wander`].
/// This is the measure the decisions answer to. [`lead_against_backing`] works it out ahead from
/// the power of each track, as if tracks simply added up, which two microphones on one
/// instrument do not.
fn heard(lead: &[Vec<f32>], rest: &[Vec<f32>], singing: &[bool], rate: u32) -> Option<(f64, f64)> {
    let window = (Rules::RIDE_WINDOW / loudness::HOP) as usize;
    let level = |sound: &[Vec<f32>]| centred(&loudness::weighted_power(sound, rate, Measure::TRACK), window);
    let (lead, rest) = (level(lead), level(rest));
    let floor = gain(loudness::ABSOLUTE_GATE + 0.691);
    let ratio: Vec<Option<f64>> = (0..lead.len())
        .map(|n| {
            (singing.get(n).copied().unwrap_or(false) && lead[n] > floor && rest[n] > floor)
                .then(|| 10.0 * (lead[n] / rest[n]).log10())
        })
        .collect();
    wander(&ratio)
}

/// Tenths of a second in which a lead vocal sings.
fn singing(tracks: &[Track], length: usize) -> Vec<bool> {
    let mut any = vec![false; length];
    for track in tracks.iter().filter(|track| track.sounds() && track.role == Role::Lead) {
        for (slot, playing) in any.iter_mut().zip(track.playing()) {
            *slot |= playing;
        }
    }
    any
}

fn summed(lead: &[Vec<f32>], rest: &[Vec<f32>]) -> Vec<Vec<f32>> {
    lead.iter()
        .zip(rest)
        .map(|(lead, rest)| lead.iter().zip(rest).map(|(a, b)| a + b).collect())
        .collect()
}

fn figures(tracks: &[Track], mix: &[Vec<f32>], rate: u32, lead: Option<(f64, f64)>) -> Figures {
    let side = |channel: &Vec<f32>| {
        loudness::integrated(
            &loudness::weighted_power(std::slice::from_ref(channel), rate, Measure::PROGRAMME),
            Measure::PROGRAMME,
        )
    };
    let covered = tracks
        .iter()
        .filter(|track| track.sounds() && track.role == Role::Lead)
        .flat_map(|lead| {
            tracks
                .iter()
                .filter(|track| track.sounds() && !matches!(track.role, Role::Lead | Role::Kick | Role::Bass))
                .filter_map(|masker| worst(lead, masker, Rules::VOICE_BAND).map(|(_, level)| level))
        })
        .max_by(f64::total_cmp);
    Figures {
        loudness: loudness::integrated(
            &loudness::weighted_power(mix, rate, Measure::PROGRAMME),
            Measure::PROGRAMME,
        )
        .unwrap_or(loudness::ABSOLUTE_GATE),
        peak_db: amplitude_db(peak_of(mix)),
        lead,
        left_over_right: match (side(&mix[0]), side(&mix[1])) {
            (Some(left), Some(right)) => left - right,
            _ => 0.0,
        },
        covered,
    }
}

/// The most a take is moved to meet the others, in decibels, and the least singing a take must
/// hold to be judged, in seconds. Choices: past that, the takes differ by more than their level.
const TAKE_REACH: f64 = 4.0;
const TAKE_LEAST: f64 = 1.0;

/// What brings the takes of a comp to one level: for each take, the decibels its fader is
/// given (to the half), and the same at every tenth of a second. The level the takes are
/// brought to is that of the middle one, by time sung; a take too short to judge is left alone.
/// Nothing for a track that is one take, or whose takes are within half a decibel.
fn levelled(track: &Track, length: usize) -> (Vec<f64>, Vec<f64>) {
    let none = (Vec::new(), Vec::new());
    if track.joins.is_empty() {
        return none;
    }
    let playing = track.playing();
    let mut edges = vec![0usize];
    edges.extend(
        track
            .joins
            .iter()
            .map(|join| ((join / loudness::HOP).round() as usize).min(length)),
    );
    edges.push(length);
    // Loudness of each take while it sings, with the time it sings for.
    let takes: Vec<Option<(f64, f64)>> = edges
        .windows(2)
        .map(|edge| {
            let (mut sum, mut count) = (0.0, 0usize);
            for n in edge[0]..edge[1].max(edge[0]) {
                if playing.get(n).copied().unwrap_or(false) {
                    sum += track.power.get(n).copied().unwrap_or(0.0);
                    count += 1;
                }
            }
            let sung = count as f64 * loudness::HOP;
            (sung >= TAKE_LEAST && sum > 0.0).then(|| (loudness::lufs(sum / count as f64), sung))
        })
        .collect();
    let mut judged: Vec<(f64, f64)> = takes.iter().flatten().copied().collect();
    if judged.len() < 2 {
        return none;
    }
    judged.sort_by(|a, b| a.0.total_cmp(&b.0));
    let whole: f64 = judged.iter().map(|take| take.1).sum();
    let mut sung = 0.0;
    let middle = judged
        .iter()
        .find(|take| {
            sung += take.1;
            sung >= whole / 2.0
        })
        .map_or(judged[0].0, |take| take.0);
    let moves: Vec<f64> = takes
        .iter()
        .map(|take| {
            take.map_or(0.0, |(level, _)| {
                half((middle - level).clamp(-TAKE_REACH, TAKE_REACH)) + 0.0
            })
        })
        .collect();
    if moves.iter().all(|moved| *moved == 0.0) {
        return none;
    }
    let mut given = vec![0.0; length];
    for (edge, moved) in edges.windows(2).zip(&moves) {
        for value in &mut given[edge[0]..edge[1].max(edge[0])] {
            *value = *moved;
        }
    }
    (moves, given)
}

/// A ride at a time: its points joined by straight lines, in decibels.
fn ride_at(points: &[(f64, f64)], time: f64) -> f64 {
    let next = points.partition_point(|point| point.0 < time);
    match (next.checked_sub(1).map(|before| points[before]), points.get(next)) {
        (Some((from, a)), Some(&(to, b))) if to > from => a + (b - a) * (time - from) / (to - from),
        (_, Some(&(_, b))) => b,
        (Some((_, a)), None) => a,
        (None, None) => 0.0,
    }
}

/// The fader takes this long to come down on a breath and to come back, inside the breath:
/// what is sung before and after it is not touched.
const BREATH_RAMP: f64 = 0.03;

/// A ride that also comes down by `depth` decibels on each of the breaths, and follows the
/// ride it was elsewhere: the breath is still heard, lower, and the move can be seen and
/// changed in the project.
fn dipped(points: &[(f64, f64)], breaths: &[(f64, f64)], depth: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(points.len() + 4 * breaths.len());
    let mut rest = points.iter().copied().peekable();
    for &(from, to) in breaths {
        let ramp = BREATH_RAMP.min((to - from) / 3.0);
        while let Some(point) = rest.next_if(|point| point.0 < from - ramp) {
            out.push(point);
        }
        while rest.next_if(|point| point.0 < from).is_some() {}
        // Down before the breath, whose start is its loudest part; back up inside it, so that
        // the note that follows is whole.
        let down = (from - ramp).max(out.last().map_or(0.0, |last: &(f64, f64)| last.0));
        out.push((down, ride_at(points, down)));
        out.push((from, ride_at(points, from) - depth));
        // The moves of the ride inside a breath go down with it.
        while let Some(point) = rest.next_if(|point| point.0 <= to) {
            if point.0 > from && point.0 < to - ramp {
                out.push((point.0, point.1 - depth));
            }
        }
        out.push((to - ramp, ride_at(points, to - ramp) - depth));
        out.push((to, ride_at(points, to)));
    }
    out.extend(rest);
    out
}

/// The points of a ride read every tenth of a second.
#[cfg(test)]
fn sampled(points: &[(f64, f64)], length: usize) -> Vec<f64> {
    let mut next = 0;
    (0..length)
        .map(|n| {
            let time = n as f64 * loudness::HOP;
            while next < points.len() && points[next].0 < time {
                next += 1;
            }
            match (next.checked_sub(1).map(|before| points[before]), points.get(next)) {
                (Some((from, a)), Some(&(to, b))) if to > from => a + (b - a) * (time - from) / (to - from),
                (_, Some(&(_, b))) => b,
                (Some((_, a)), None) => a,
                (None, None) => 0.0,
            }
        })
        .collect()
}

/// Puts a voice in time, runs a track through the plugins it needs, and measures it again as
/// it then sounds.
/// The backing counts as there from this far under its own loudness, and as gone this much
/// lower still, in LU. Choices.
const BACKING_THERE: f64 = 10.0;
const BACKING_GONE: f64 = 10.0;

/// Where the share of the plate on the voices moves along the song: less where nothing plays
/// behind them, since nothing then covers the plate. Seconds and share; nothing if it stays put.
fn plate_moves(tracks: &[Track], options: &Options) -> Vec<(f64, f64)> {
    if !options.plugins || options.plate <= 0.0 || options.plate_alone >= 1.0 {
        return Vec::new();
    }
    let backing: Vec<&Track> = tracks
        .iter()
        .filter(|track| track.sounds() && !matches!(track.role, Role::Lead | Role::Backing))
        .collect();
    let length = backing.iter().map(|track| track.power.len()).max().unwrap_or(0);
    let mut power = vec![0.0; length];
    for track in &backing {
        for (sum, power) in power.iter_mut().zip(&track.power) {
            *sum += power;
        }
    }
    let Some(usual) = loudness::integrated(&power, Measure::TRACK) else {
        return Vec::new();
    };
    // Read over a second, then eased over two: the plate does not jump with every chord.
    let there: Vec<f64> = centred(&power, 10)
        .into_iter()
        .map(|power| ((loudness::lufs(power) - (usual - BACKING_THERE - BACKING_GONE)) / BACKING_GONE).clamp(0.0, 1.0))
        .collect();
    let percent: Vec<f64> = centred(&there, 20)
        .into_iter()
        .map(|there| 100.0 * options.plate * (options.plate_alone + (1.0 - options.plate_alone) * there))
        .collect();
    let points = as_points(&percent);
    if points.iter().all(|point| point.1 == points[0].1) {
        return Vec::new();
    }
    points
        .into_iter()
        .map(|(seconds, percent)| (seconds, percent / 100.0))
        .collect()
}

fn treated(
    track: &Track,
    options: &Options,
    grid: Option<&Grid>,
    plate: &[(f64, f64)],
    alone: bool,
) -> Result<Track, MixError> {
    let voice = matches!(track.role, Role::Lead | Role::Backing);
    let mut audio = load(&track.path)?;
    let mut track = track.clone();
    let twin = track.twin.clone();
    if let Some(twin) = &twin {
        set_against(&mut audio, twin.advance, twin.inverted);
    }
    // The timing is worked out once for a file, a grid and a setting; `id` then names the sound
    // as it stands, for the steps that follow.
    let id = cache::key(&(
        cache::file(&track.path),
        voice,
        format!("{grid:?}"),
        options.align.to_bits(),
        options.tight.to_bits(),
        format!("{twin:?}"),
    ));
    let timing = cache::kept(
        id,
        |(channels, _, _): &(Option<Vec<Vec<f32>>>, Option<Aligned>, Option<Map>)| {
            channels.as_deref().map_or(0, cache::weight)
        },
        || {
            // Where the instruments drift from the grid, they are brought back to it; a drift
            // under what is heard as early or late is left alone.
            let map = grid
                .filter(|grid| options.tight > 0.0 && grid.trusted())
                .and_then(|grid| Map::onto(grid, audio.seconds(), options.tight))
                .filter(|map| {
                    let (least, most) = map.slides();
                    least.abs().max(most.abs()) > align::IN_TIME
                });
            if let Some(grid) = grid.filter(|grid| voice && grid.trusted() && (options.align > 0.0 || map.is_some())) {
                // The voice is not stretched: its pieces go with the instruments it was sung
                // against.
                let follow = |seconds: f64| map.as_ref().map_or(0.0, |map| map.slide_at(seconds));
                let aligned = align::align(&align::mono(&audio.channels), audio.rate, grid, options.align, &follow);
                let moved = aligned.moved().then(|| align::render(&audio.channels, &aligned));
                (moved, Some(aligned), None)
            } else if let Some(map) = map.filter(|_| !voice) {
                (Some(stretched(&audio, twin.as_ref(), &map)), None, Some(map))
            } else if twin.as_ref().is_some_and(Twin::moved) {
                (Some(audio.channels.clone()), None, None)
            } else {
                (None, None, None)
            }
        },
    );
    let mut changed = timing.0.is_some();
    if let Some(channels) = &timing.0 {
        audio.channels.clone_from(channels);
    }
    track.aligned.clone_from(&timing.1);
    track.timed.clone_from(&timing.2);
    let mut tone = Vec::new();
    if options.plugins {
        let treatment = if voice {
            chain::voice(
                &mut audio,
                id,
                options.voice,
                options.amount,
                options.tune,
                options.key,
                options.breaths > 0.0,
                options.plate,
                plate,
                options.bpm,
                options.steady,
                options.warmth,
            )
        } else {
            // An instrument that plays alone gets the plate a voice would have had, at the share
            // a voice keeps with nothing behind it.
            let plate = if alone {
                options.plate * options.plate_alone
            } else {
                0.0
            };
            chain::instrument(&mut audio, id, track.role, plate, options.bpm)
        };
        changed |= !treatment.devices.is_empty() || !treatment.tone.is_empty();
        track.devices = treatment.devices;
        track.breaths = treatment.breaths;
        track.shake = treatment.shake;
        tone = treatment.tone;
    }
    if !changed {
        return Ok(track);
    }
    let raw = as_heard(&audio, &[]);
    let mut bands = Vec::new();
    if options.filters {
        if let Some(frequency) = corner(&totals(&spectrum::bands(&raw, audio.rate)), track.role) {
            bands.push(Band::HighPass { frequency });
        }
    }
    if options.masking {
        bands.extend(hump(&totals(&spectrum::bands(&raw, audio.rate)), track.role));
    }
    if options.depth && Rules::behind(track.role) > 0.0 {
        bands.push(Band::Shelf {
            frequency: Rules::DULL_ABOVE,
            gain_db: -Rules::behind(track.role),
            high: true,
        });
    }
    bands.extend(tone);
    bands.extend(options.toward_bands());
    let heard = as_heard(&audio, &bands);
    track.power = loudness::weighted_power(&heard, audio.rate, Measure::TRACK);
    track.spectrum = spectrum::bands(&heard, audio.rate);
    track.centroid = centroid(&totals(&track.spectrum));
    track.bands = bands;
    track.treated = Some(Arc::new(audio));
    Ok(track)
}

/// One track of the mix alone, as long as the mix: as its file is, and as it enters the mix
/// (plugins, filters, fader and its moves, pan). The first is brought to the loudness of the
/// second, so that what is compared is the sound and not the level.
pub fn solo(mix: &Mix, path: &Path) -> Result<(Audio, Audio), MixError> {
    let track = mix
        .tracks
        .iter()
        .find(|track| track.path == path)
        .ok_or(MixError::NoTracks)?;
    let frames = mix.after.frames();
    let mut treated = rendered(track, &*track.sound()?);
    let mut raw = as_heard(&load(&track.path)?, &[]);
    for channel in treated.iter_mut().chain(raw.iter_mut()) {
        channel.resize(frames, 0.0);
    }
    let loud = |channels: &[Vec<f32>]| {
        loudness::integrated(
            &loudness::weighted_power(channels, mix.rate, Measure::TRACK),
            Measure::TRACK,
        )
    };
    if let (Some(wanted), Some(held)) = (loud(&treated), loud(&raw)) {
        let factor = 10f64.powf((wanted - held) / 20.0).min(0.99 / peak_of(&raw).max(1e-9)) as f32;
        for sample in raw.iter_mut().flatten() {
            *sample *= factor;
        }
    }
    let rate = mix.rate;
    Ok((
        Audio { channels: raw, rate },
        Audio {
            channels: treated,
            rate,
        },
    ))
}

/// The proposed mix of `other` at the loudness of the proposed mix of `mix`: one to hold against
/// the other by ear.
pub fn matched(other: &Mix, mix: &Mix) -> Audio {
    let mut audio = other.after.clone();
    let factor = 10f64
        .powf((mix.is.loudness - other.is.loudness) / 20.0)
        .min(0.99 / peak_of(&audio.channels).max(1e-9)) as f32;
    for sample in audio.channels.iter_mut().flatten() {
        *sample *= factor;
    }
    let frames = mix.after.frames();
    for channel in &mut audio.channels {
        channel.resize(frames, 0.0);
    }
    audio
}

/// Reads the stems and proposes a mix of them.
pub fn mix(sources: &[Source], options: &Options) -> Result<Mix, MixError> {
    if sources.is_empty() {
        return Err(MixError::NoTracks);
    }
    let clock = std::time::Instant::now();
    let lap = |what: &str| {
        if std::env::var_os("REGIE_TIMING").is_some() {
            eprintln!("{:7.2} s  {what}", clock.elapsed().as_secs_f64());
        }
    };
    // First pass: every file is read and measured, and the stems are added as they are, the
    // lead vocals apart from the rest.
    let mut tracks = Vec::new();
    let (mut raw_lead, mut raw_rest) = (vec![Vec::new(); 2], vec![Vec::new(); 2]);
    let mut rate = 0;
    for chunk in sources.chunks(std::thread::available_parallelism().map_or(2, |count| count.get())) {
        for result in in_parallel(chunk, |source| measured(source, options)) {
            let (track, audio) = result?;
            if rate == 0 {
                rate = track.rate;
            } else if track.rate != rate {
                return Err(MixError::Rates(track.path, track.rate, rate));
            }
            let heard = as_heard(&audio, &[]);
            for channel in raw_lead.iter_mut().chain(raw_rest.iter_mut()) {
                if channel.len() < heard[0].len() {
                    channel.resize(heard[0].len(), 0.0);
                }
            }
            add(
                if track.role == Role::Lead {
                    &mut raw_lead
                } else {
                    &mut raw_rest
                },
                &heard,
            );
            tracks.push(track);
        }
    }
    pair_up(&mut tracks)?;
    lap("read and measured");
    // Second pass, if asked: the voices are put on the grid that the other tracks play on, and
    // each track goes through the plugins it needs. From here on the tracks are what comes out.
    let grid = ((options.align > 0.0 || options.tight > 0.0) && options.bpm > 0.0).then(|| {
        let played: Vec<(f64, f64)> = tracks.iter().flat_map(|track| track.starts.iter().copied()).collect();
        Grid::read(options.bpm, options.per_beat, &played)
    });
    if grid.is_some() || options.plugins {
        let sounding: Vec<usize> = (0..tracks.len()).filter(|&index| tracks[index].sounds()).collect();
        let plate = plate_moves(&tracks, options);
        // One instrument and nothing else: a single track, or the two microphones on it.
        let alone = match sounding.as_slice() {
            [only] => !matches!(tracks[*only].role, Role::Lead | Role::Backing),
            [one, other] => tracks[*one]
                .twin
                .as_ref()
                .is_some_and(|twin| twin.with == tracks[*other].path),
            _ => false,
        };
        for chunk in sounding.chunks(std::thread::available_parallelism().map_or(2, |count| count.get())) {
            let results = in_parallel(chunk, |&index| {
                treated(&tracks[index], options, grid.as_ref(), &plate, alone)
            });
            for (&index, result) in chunk.iter().zip(results) {
                tracks[index] = result?;
            }
        }
    }
    lap("timed and treated");
    let frames = raw_rest[0].len();
    let seconds = frames as f64 / rate as f64;
    let length = frames / (rate as f64 * loudness::HOP).round() as usize;
    for track in tracks.iter_mut() {
        if seconds - track.seconds > 0.5 {
            track.remarks.push(Remark::Shorter(seconds - track.seconds));
        }
    }
    if !tracks.iter().any(Track::sounds) {
        return Err(MixError::Silence);
    }
    let sung = singing(&tracks, length);
    let mut raw = summed(&raw_lead, &raw_rest);
    let was = figures(&tracks, &raw, rate, heard(&raw_lead, &raw_rest, &sung, rate));
    drop((raw_lead, raw_rest));
    let raw_peak_db = was.peak_db;

    // The balance, room for the voice and for the kick drum, and the balance again with the
    // cuts in.
    balance(&mut tracks);
    // The pans first, as the balance leaves them: what is to a side covers the middle less.
    spread(&mut tracks, options.pan);
    if options.masking || options.build_up {
        let before: Vec<usize> = tracks.iter().map(|track| track.bands.len()).collect();
        let room = options.masking && make_room(&mut tracks);
        let thinned = options.build_up && thin_out(&mut tracks);
        if room || thinned {
            let changed: Vec<bool> = tracks
                .iter()
                .zip(before)
                .map(|(track, before)| track.bands.len() != before)
                .collect();
            measure_again(&mut tracks, &changed)?;
            balance(&mut tracks);
        }
    }

    lap("balanced");
    // The rides. Those of the other tracks must leave each as loud as it was on the whole, or
    // they would undo the balance.
    // A voice made of several takes first has them brought to one level: the fader then follows
    // the singing, not the day each take was sung on. The rides are worked out as if that were
    // done, and what was given to each take is added to them.
    let mut given = vec![Vec::new(); tracks.len()];
    if options.takes {
        for (track, given) in tracks.iter_mut().zip(given.iter_mut()) {
            if matches!(track.role, Role::Lead | Role::Backing) && track.sounds() {
                (track.takes, *given) = levelled(track, length);
            }
        }
    }
    let plain: Vec<Vec<f64>> = tracks.iter().map(|track| track.power.clone()).collect();
    for (track, given) in tracks.iter_mut().zip(&given) {
        for (power, moved) in track.power.iter_mut().zip(given) {
            *power *= gain(*moved);
        }
    }
    let mut curves = rides(&tracks, options, length);
    for ((track, power), (curve, given)) in tracks.iter_mut().zip(plain).zip(curves.iter_mut().zip(&given)) {
        track.power = power;
        for (value, moved) in curve.iter_mut().zip(given) {
            *value += moved;
        }
    }
    for (track, curve) in tracks
        .iter()
        .zip(curves.iter_mut())
        .filter(|(track, _)| track.sounds() && track.role != Role::Lead)
    {
        let playing = track.playing();
        let (mut with, mut without) = (0.0, 0.0);
        for (n, power) in track
            .power
            .iter()
            .enumerate()
            .filter(|(n, _)| playing.get(*n).copied().unwrap_or(false))
        {
            with += power * gain(curve.get(n).copied().unwrap_or(0.0));
            without += power;
        }
        let drift = if without > 0.0 {
            10.0 * (with / without).log10()
        } else {
            0.0
        };
        for value in curve.iter_mut() {
            *value -= drift;
        }
    }
    // The vocal is then put where it belongs against what plays behind it while it sings: the
    // loudness of the whole track would let a loud chorus decide for the verses.
    if let Some((usual, _)) = wander(&lead_against_backing(&tracks, &curves, length)) {
        for track in tracks
            .iter_mut()
            .filter(|track| track.sounds() && track.role == Role::Lead)
        {
            track.volume_db += Rules::LEAD_OVER_BACKING - usual;
        }
    }
    // The two microphones of one instrument move as one fader: each on its own, the instrument
    // would wander between them.
    for first in 0..tracks.len() {
        let Some(second) = tracks[first]
            .twin
            .as_ref()
            .filter(|twin| twin.first)
            .and_then(|twin| tracks.iter().position(|track| track.path == twin.with))
        else {
            continue;
        };
        let shared: Vec<f64> = curves[first]
            .iter()
            .zip(&curves[second])
            .map(|(a, b)| (a + b) / 2.0)
            .collect();
        curves[first].clone_from(&shared);
        curves[second] = shared;
    }
    for (track, curve) in tracks.iter_mut().zip(&curves) {
        if track.sounds() {
            track.ride = as_points(curve);
            if options.breaths > 0.0 && !track.breaths.is_empty() {
                track.ride = dipped(&track.ride, &track.breaths, half(options.breaths));
            }
        }
    }

    spread(&mut tracks, options.pan);
    // Why a track that could have left the middle did not.
    if options.pan {
        for track in &mut tracks {
            if !track.sounds() || track.given_pan.is_some() || Rules::width(track.role) == 0.0 {
                continue;
            }
            if !track.narrow && track.lean.abs() >= Rules::LEANS {
                let db = 10.0 * ((1.0 + track.lean) / (1.0 - track.lean).max(1e-6)).log10();
                track.remarks.push(Remark::Leans(half(db)));
            } else if track.narrow && track.twin.is_none() && low_share(track) >= Rules::MOSTLY_LOW {
                track.remarks.push(Remark::KeptLow(low_share(track)));
            }
        }
    }

    lap("rides and pans");
    // The mix is rendered once, the lead vocals apart from the rest. What is heard then has the
    // last word on where the vocal sits; and every fader moves by the same amount, on half
    // decibels, to put the peak of the whole where it was asked.
    for track in tracks.iter_mut() {
        track.volume_db = half(track.volume_db);
    }
    let (mut lead, mut rest) = (vec![vec![0.0f32; frames]; 2], vec![vec![0.0f32; frames]; 2]);
    {
        let sounding: Vec<&Track> = tracks.iter().filter(|track| track.sounds()).collect();
        for chunk in sounding.chunks(std::thread::available_parallelism().map_or(2, |count| count.get())) {
            let results = in_parallel(chunk, |track| track.sound().map(|audio| rendered(track, &audio)));
            for (track, result) in chunk.iter().zip(results) {
                add(if track.role == Role::Lead { &mut lead } else { &mut rest }, &result?);
            }
        }
    }
    if let Some((usual, _)) = heard(&lead, &rest, &sung, rate) {
        let correction = half(Rules::LEAD_OVER_BACKING - usual);
        for track in tracks
            .iter_mut()
            .filter(|track| track.sounds() && track.role == Role::Lead)
        {
            track.volume_db += correction;
        }
        let factor = 10f64.powf(correction / 20.0) as f32;
        for x in lead.iter_mut().flatten() {
            *x *= factor;
        }
    }
    let mut trim = half(options.peak_db - amplitude_db(peak_of(&summed(&lead, &rest))));
    let highest = tracks
        .iter()
        .filter(|track| track.sounds())
        .map(|track| track.volume_db + track.ride.iter().map(|point| point.1).fold(0.0, f64::max))
        .fold(f64::NEG_INFINITY, f64::max);
    if highest + trim > 6.0 {
        trim = half(6.0 - highest - 0.25);
        if let Some(track) = tracks
            .iter_mut()
            .filter(|track| track.sounds())
            .max_by(|a, b| a.volume_db.total_cmp(&b.volume_db))
        {
            track.remarks.push(Remark::FaderAtTop);
        }
    }
    for track in tracks.iter_mut().filter(|track| track.sounds()) {
        track.volume_db += trim;
    }
    let factor = 10f64.powf(trim / 20.0) as f32;
    for x in lead.iter_mut().chain(rest.iter_mut()).flatten() {
        *x *= factor;
    }
    // The master last: the tape takes the whole mix, and hands it back at the peak asked for.
    let mut after = Audio {
        channels: summed(&lead, &rest),
        rate,
    };
    let master = options
        .plugins
        .then(|| chain::master(&mut after, options.master, options.peak_db))
        .flatten();
    let after = after.channels;
    let is = figures(&tracks, &after, rate, heard(&lead, &rest, &sung, rate));
    drop((lead, rest));

    lap("rendered and measured");
    // The stems as they were, at the loudness of the proposal: a fair comparison.
    let matching = 10f64.powf((is.loudness - was.loudness) / 20.0);
    let ceiling = 10f64.powf(-0.1 / 20.0) / peak_of(&raw).max(1e-9);
    let factor = matching.min(ceiling) as f32;
    for x in raw.iter_mut().flatten() {
        *x *= factor;
    }
    Ok(Mix {
        tracks,
        rate,
        seconds,
        before: Audio { channels: raw, rate },
        after: Audio { channels: after, rate },
        was: Figures {
            loudness: was.loudness + amplitude_db(factor as f64),
            peak_db: was.peak_db + amplitude_db(factor as f64),
            ..was
        },
        is,
        raw_peak_db,
        grid,
        master,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;
    use crate::roles;

    /// A folder of stems that is removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("regie-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn add(&self, name: &str, audio: &Audio) -> Source {
            let path = self.0.join(format!("{name}.wav"));
            wav::write(&path, audio).unwrap();
            Source {
                name: name.to_string(),
                path,
                role: roles::from_name(name),
                near: false,
                pan: None,
                joins: Vec::new(),
            }
        }

        fn song(&self, seconds: f64) -> Vec<Source> {
            demo::stems(seconds)
                .iter()
                .map(|(name, audio)| self.add(name, audio))
                .collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tone(frequency: f64, level: f64, seconds: f64) -> Audio {
        Audio {
            channels: vec![(0..(seconds * 48_000.0) as usize)
                .map(|n| (level * (std::f64::consts::TAU * frequency * n as f64 / 48_000.0).sin()) as f32)
                .collect()],
            rate: 48_000,
        }
    }

    fn by_name<'a>(mix: &'a Mix, name: &str) -> &'a Track {
        mix.tracks.iter().find(|track| track.name.contains(name)).unwrap()
    }

    #[test]
    fn the_vocal_is_put_level_with_its_backing_and_wanders_less() {
        let folder = Folder::new("vocal");
        let mix = mix(&folder.song(24.0), &Options::default()).unwrap();
        let (was, is) = (mix.was.lead.unwrap(), mix.is.lead.unwrap());
        assert!(was.0 < -8.0, "the demo starts with a buried vocal: {was:?}");
        // The fader is on half decibels, so the target is met to a quarter of one.
        assert!((is.0 - Rules::LEAD_OVER_BACKING).abs() < 0.4, "{is:?}");
        assert!(is.1 < was.1 * 0.6, "{was:?} {is:?}");
    }

    #[test]
    fn the_figures_given_are_those_of_the_sound_that_is_written() {
        // The decisions are taken on the power of each track, ten times a second, as if tracks
        // simply added up. Here the vocal and the rest are rendered for real and measured.
        let folder = Folder::new("sound");
        let mix = mix(&folder.song(24.0), &Options::default()).unwrap();
        let frames = mix.after.frames();
        let (mut lead, mut rest, mut all) = (
            vec![vec![0.0f32; frames]; 2],
            vec![vec![0.0f32; frames]; 2],
            vec![vec![0.0f32; frames]; 2],
        );
        for track in mix.tracks.iter().filter(|track| track.sounds()) {
            let sound = rendered(track, &wav::read(&track.path).unwrap());
            add(if track.role == Role::Lead { &mut lead } else { &mut rest }, &sound);
            add(&mut all, &sound);
        }
        // The file written is the sum of the tracks as rendered.
        for (written, summed) in mix.after.channels.iter().zip(&all) {
            for (a, b) in written.iter().zip(summed) {
                assert!((a - b).abs() < 1e-4);
            }
        }
        let window = (Rules::RIDE_WINDOW / loudness::HOP) as usize;
        let level = |sound: &[Vec<f32>]| centred(&loudness::weighted_power(sound, mix.rate, Measure::TRACK), window);
        let (lead, rest) = (level(&lead), level(&rest));
        let singing = by_name(&mix, "Voix").playing();
        let ratio: Vec<Option<f64>> = (0..lead.len())
            .map(|n| singing[n].then(|| 10.0 * (lead[n] / rest[n]).log10()))
            .collect();
        let (heard, spread) = wander(&ratio).unwrap();
        let (said, said_spread) = mix.is.lead.unwrap();
        assert!((heard - said).abs() < 0.5, "{heard} {said}");
        assert!((spread - said_spread).abs() < 0.5, "{spread} {said_spread}");
    }

    #[test]
    fn the_mix_peaks_where_asked_with_every_fader_within_reach_and_on_half_decibels() {
        let folder = Folder::new("peak");
        let options = Options {
            peak_db: -9.0,
            ..Options::default()
        };
        let mix = mix(&folder.song(18.0), &options).unwrap();
        assert!((mix.is.peak_db + 9.0).abs() < 0.3, "{}", mix.is.peak_db);
        assert!((amplitude_db(peak_of(&mix.after.channels)) - mix.is.peak_db).abs() < 1e-6);
        let on_half = |db: f64| ((db * 2.0).round() - db * 2.0).abs() < 1e-9;
        for track in &mix.tracks {
            assert!(on_half(track.volume_db), "{}: {}", track.name, track.volume_db);
            for &(time, moved) in &track.ride {
                assert!(
                    on_half(moved) && moved.abs() <= Rules::LEAD_RIDE && time >= 0.0,
                    "{}: {moved}",
                    track.name
                );
                assert!(track.volume_db + moved <= 6.0);
            }
            for band in &track.bands {
                if let Band::Bell { gain_db, .. } = band {
                    assert!(on_half(*gain_db) && (-Rules::DEEPEST_CUT..=-1.0).contains(gain_db));
                }
            }
        }
        // The comparison file is as loud as the proposal.
        assert!((mix.was.loudness - mix.is.loudness).abs() < 0.1 || mix.was.peak_db > -0.2);
    }

    #[test]
    fn the_backbone_stays_in_the_middle_and_the_two_sides_weigh_the_same() {
        let folder = Folder::new("pan");
        let mix = mix(&folder.song(18.0), &Options::default()).unwrap();
        for name in ["Kick", "Snare", "Basse", "Voix", "Piano"] {
            assert_eq!(by_name(&mix, name).pan, 0.0, "{name}");
        }
        let (one, other) = (by_name(&mix, "rythmique").pan, by_name(&mix, "solo").pan);
        assert!(
            one.abs() == Rules::width(Role::Guitar) && one == -other,
            "{one} {other}"
        );
        assert!(by_name(&mix, "HiHat").pan != 0.0 && by_name(&mix, "Choeurs").pan != 0.0);
        // Hit records keep their two sides within 0.8 dB of each other (Pestana and Reiss).
        assert!(mix.is.left_over_right.abs() < 0.8, "{}", mix.is.left_over_right);
    }

    #[test]
    fn tracks_that_share_a_range_go_to_opposite_sides_and_a_pan_asked_for_is_kept() {
        let folder = Folder::new("sides");
        let rate = 48_000;
        let note = |frequency: f64, level: f64| -> Vec<f32> {
            (0..rate * 6)
                .map(|n| {
                    let t = n as f64 / rate as f64;
                    let swell = 0.6 + 0.4 * (std::f64::consts::TAU * 1.5 * t).sin();
                    (level * swell * (std::f64::consts::TAU * frequency * t).sin()) as f32
                })
                .collect()
        };
        let mono = |frequency: f64, level: f64| Audio {
            channels: vec![note(frequency, level)],
            rate,
        };
        // A wide file that leans to the right: its right side is the louder, and differs.
        let wide = Audio {
            channels: vec![note(660.0, 0.1), note(700.0, 0.3)],
            rate,
        };
        let sources = |pan: Option<f64>| {
            let mut sources = vec![
                folder.add("Guitare haute", &mono(680.0, 0.2)),
                folder.add("Guitare grave", &mono(300.0, 0.2)),
                folder.add("Synth large", &wide),
            ];
            sources[1].pan = pan;
            sources
        };
        let mix_of = |pan| mix(&sources(pan), &Options::default()).unwrap();
        let free = mix_of(None);
        // The wide file stays as it is; the guitar in its range goes away from where it leans,
        // and the other guitar, which shares nothing with either, to the lighter side.
        assert_eq!(by_name(&free, "Synth").pan, 0.0);
        assert!(by_name(&free, "haute").pan < 0.0, "{}", by_name(&free, "haute").pan);
        assert!(by_name(&free, "grave").pan != 0.0);
        // Asked for on the left, the low guitar is there exactly, and the rest is unchanged.
        let asked = mix_of(Some(-0.35));
        assert_eq!(by_name(&asked, "grave").pan, -0.35);
        assert_eq!(by_name(&asked, "grave").given_pan, Some(-0.35));
        assert!(by_name(&asked, "haute").pan < 0.0);
        // With the pans off, only the one asked for is applied.
        let only = mix(
            &sources(Some(0.5)),
            &Options {
                pan: false,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(by_name(&only, "grave").pan, 0.5);
        assert_eq!(by_name(&only, "haute").pan, 0.0);
    }

    #[test]
    fn room_is_made_for_the_vocal_where_a_track_covers_it() {
        let folder = Folder::new("room");
        let sources = folder.song(18.0);
        let with = mix(&sources, &Options::default()).unwrap();
        let without = mix(
            &sources,
            &Options {
                masking: false,
                ..Options::default()
            },
        )
        .unwrap();
        let cuts = |mix: &Mix| {
            mix.tracks
                .iter()
                .flat_map(|track| &track.bands)
                .filter(|band| matches!(band, Band::Bell { .. }))
                .count()
        };
        assert!(cuts(&with) >= 1 && cuts(&without) == 0);
        assert!(with.is.covered.unwrap() < without.is.covered.unwrap() - 0.5);
        // Never on the vocal itself, and only in the band it is protected in, or under the kick.
        for track in &with.tracks {
            for band in &track.bands {
                if let Band::Bell { frequency, .. } = *band {
                    assert!(track.role != Role::Lead && track.role != Role::Kick);
                    let range = if track.role == Role::Bass {
                        Rules::KICK_BAND
                    } else {
                        Rules::VOICE_BAND
                    };
                    assert!((range.0..=range.1).contains(&frequency), "{}: {frequency}", track.name);
                }
            }
        }
    }

    #[test]
    fn everything_can_be_switched_off_and_then_only_the_faders_move() {
        let folder = Folder::new("off");
        let options = Options {
            ride: Ride::None,
            filters: false,
            masking: false,
            pan: false,
            ..Options::default()
        };
        let mix = mix(&folder.song(18.0), &options).unwrap();
        for track in &mix.tracks {
            assert!(
                track.bands.is_empty() && track.ride.is_empty() && track.pan == 0.0,
                "{}",
                track.name
            );
        }
        assert!((mix.is.lead.unwrap().0 - Rules::LEAD_OVER_BACKING).abs() < 0.4);
    }

    #[test]
    fn riding_every_track_leaves_each_as_loud_as_it_was() {
        let folder = Folder::new("all");
        let sources = folder.song(24.0);
        let lead_only = mix(&sources, &Options::default()).unwrap();
        let all = mix(
            &sources,
            &Options {
                ride: Ride::All,
                ..Options::default()
            },
        )
        .unwrap();
        assert!(
            all.tracks.iter().filter(|track| !track.ride.is_empty()).count()
                >= lead_only.tracks.iter().filter(|track| !track.ride.is_empty()).count()
        );
        for (one, other) in lead_only
            .tracks
            .iter()
            .zip(&all.tracks)
            .filter(|(track, _)| track.role != Role::Lead)
        {
            assert!(other.ride.iter().all(|point| point.1.abs() <= Rules::OTHER_RIDE + 0.5));
            // The trim of the whole may differ by a step; the balance between tracks may not.
            let reference = lead_only.tracks[0].volume_db - all.tracks[0].volume_db;
            assert!(
                (one.volume_db - other.volume_db - reference).abs() <= 0.5,
                "{}",
                one.name
            );
        }
    }

    #[test]
    fn a_filter_goes_under_what_a_track_holds_and_never_above_100_hz() {
        let holding = |from: f64| {
            let mut total = [0.0; BANDS];
            for (band, power) in total.iter_mut().enumerate() {
                if spectrum::centre(band) >= from {
                    *power = 1.0;
                }
            }
            total
        };
        assert_eq!(corner(&holding(400.0), Role::Guitar), Some(100.0));
        // Content from 80 Hz up: the corner is under it.
        let low = corner(&holding(78.0), Role::Keys).unwrap();
        assert!((50.0..=65.0).contains(&low), "{low}");
        // Content down to the bottom: nothing to take off.
        assert_eq!(corner(&holding(20.0), Role::Other), None);
        // Never on the bass or the kick drum, and a voice is cleaned under its lowest note.
        assert_eq!(corner(&holding(400.0), Role::Bass), None);
        assert_eq!(corner(&holding(400.0), Role::Kick), None);
        assert_eq!(corner(&holding(20.0), Role::Lead), Some(80.0));
    }

    #[test]
    fn the_takes_of_a_comp_are_brought_to_one_level() {
        // A voice of three takes: the second sung 6 dB lower, the third 3 dB louder.
        let folder = Folder::new("takes");
        let rate = 48_000u32;
        let voice: Vec<f32> = (0..rate as usize * 30)
            .map(|n| {
                let time = n as f64 / rate as f64;
                let level = if time < 10.0 {
                    0.2
                } else if time < 20.0 {
                    0.1
                } else {
                    0.283
                };
                // Phrases of two seconds with half a second of silence.
                let sings = time % 2.5 < 2.0;
                (if sings { level } else { 0.0 } * (std::f64::consts::TAU * 220.0 * time).sin()) as f32
            })
            .collect();
        let bed: Vec<f32> = (0..rate as usize * 30)
            .map(|n| (0.1 * (std::f64::consts::TAU * 110.0 * n as f64 / rate as f64).sin()) as f32)
            .collect();
        let mut sources = vec![
            folder.add(
                "voix",
                &Audio {
                    channels: vec![voice],
                    rate,
                },
            ),
            folder.add(
                "basse",
                &Audio {
                    channels: vec![bed],
                    rate,
                },
            ),
        ];
        sources[0].joins = vec![10.0, 20.0];
        let options = Options {
            ride: Ride::None,
            plugins: false,
            ..Options::default()
        };
        let mix = mix(&sources, &options).unwrap();
        let voice = by_name(&mix, "voix");
        assert_eq!(
            voice.takes,
            [0.0, 4.0, -3.0],
            "the middle take stays, the others meet it within reach"
        );
        assert!((ride_at(&voice.ride, 5.0)).abs() < 0.01);
        assert!((ride_at(&voice.ride, 15.0) - 4.0).abs() < 0.01);
        assert!((ride_at(&voice.ride, 25.0) + 3.0).abs() < 0.01);
        // The fader has moved within a few tenths of a second of the join.
        assert!((ride_at(&voice.ride, 9.7)).abs() < 0.01 && (ride_at(&voice.ride, 10.3) - 4.0).abs() < 0.01);
        // Without the joins, or when it is not asked, nothing of the kind.
        sources[0].joins.clear();
        assert!(by_name(&super::mix(&sources, &options).unwrap(), "voix")
            .ride
            .iter()
            .all(|point| point.1 == 0.0));
    }

    #[test]
    fn the_fader_comes_down_on_a_breath_and_only_there() {
        let points = vec![(0.0, 1.0), (10.0, 1.0)];
        let out = dipped(&points, &[(4.0, 4.5)], 6.0);
        assert!(out.windows(2).all(|pair| pair[0].0 <= pair[1].0), "{out:?}");
        for (time, wanted) in [
            (0.0, 1.0),
            (3.96, 1.0),
            (3.97, 1.0),
            (4.0, -5.0),
            (4.25, -5.0),
            (4.47, -5.0),
            (4.5, 1.0),
            (9.0, 1.0),
        ] {
            assert!(
                (ride_at(&out, time) - wanted).abs() < 1e-6,
                "{time}: {}",
                ride_at(&out, time)
            );
        }
        // With no ride at all, the breath is still taken.
        let alone = dipped(&[], &[(1.0, 1.4)], 4.0);
        assert!(
            (ride_at(&alone, 1.2) + 4.0).abs() < 1e-9 && ride_at(&alone, 2.0) == 0.0 && ride_at(&alone, 0.5) == 0.0
        );
    }

    #[test]
    fn a_ride_is_a_few_points_on_half_decibels_that_follow_the_curve() {
        assert!(as_points(&[0.1; 200]).is_empty());
        let curve: Vec<f64> = (0..300).map(|n| 2.4 * (n as f64 / 50.0).sin()).collect();
        let points = as_points(&curve);
        assert!(points.len() > 4 && points.len() < 40, "{}", points.len());
        let back = sampled(&points, curve.len());
        for (wanted, got) in curve.iter().zip(&back) {
            assert!((wanted - got).abs() < 0.6, "{wanted} {got}");
        }
        assert_eq!(points.first().unwrap().0, 0.0);
        assert!((points.last().unwrap().0 - 29.9).abs() < 1e-9);
    }

    #[test]
    fn between_two_phrases_the_fader_travels_to_where_the_next_one_needs_it() {
        let mut wanted = vec![None; 100];
        for slot in &mut wanted[10..30] {
            *slot = Some(2.0);
        }
        for slot in &mut wanted[70..90] {
            *slot = Some(-8.0);
        }
        let curve = ride(&wanted, 3.0);
        assert!((curve[0] - 2.0).abs() < 1e-9 && (curve[20] - 2.0).abs() < 1e-9);
        assert!((curve[50] + 0.5).abs() < 0.3, "{}", curve[50]);
        assert!((curve[80] + 3.0).abs() < 1e-9 && (curve[99] + 3.0).abs() < 1e-9);
        assert!(curve.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.3));
    }

    #[test]
    fn the_pan_keeps_the_power_and_leaves_the_middle_alone() {
        assert!((pan_gains(0.0).0 - 1.0).abs() < 1e-12 && (pan_gains(0.0).1 - 1.0).abs() < 1e-12);
        for pan in [-1.0, -0.6, 0.3, 1.0] {
            let (left, right) = pan_gains(pan);
            assert!((left * left + right * right - 2.0).abs() < 1e-12);
            assert_eq!(left > right, pan < 0.0);
        }
        assert!(pan_gains(1.0).0.abs() < 1e-12);
    }

    /// One guitar under two microphones, the second one further away and the other way up.
    #[test]
    fn two_microphones_on_one_guitar_are_set_against_each_other_and_kept_together() {
        let folder = Folder::new("twins");
        let rate = 48_000u32;
        let mut state = 5u32;
        let notes = [110.0, 164.8, 220.0, 146.8, 196.0, 246.9];
        let near: Vec<f32> = (0..rate as usize * 24)
            .map(|n| {
                let time = n as f64 / rate as f64;
                let since = time % 0.3;
                let note = notes[(time / 0.3) as usize % notes.len()];
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let blow = if since < 0.004 {
                    ((state >> 8) as f64 / (1 << 23) as f64 - 1.0) * 0.3
                } else {
                    0.0
                };
                let level = 0.3 + 0.2 * (time / 24.0);
                (level * (std::f64::consts::TAU * note * since).sin() * (-since * 5.0).exp() + blow) as f32
            })
            .collect();
        let far: Vec<f32> = (0..near.len())
            .map(|n| if n >= 40 { -0.6 * near[n - 40] } else { 0.0 })
            .collect();
        let mono = |channel: &[f32]| Audio {
            channels: vec![channel.to_vec()],
            rate,
        };
        let sources = vec![
            folder.add("Guitare proche", &mono(&near)),
            folder.add("Guitare loin", &mono(&far)),
        ];
        let mix = mix(&sources, &Options::default()).unwrap();
        let (first, second) = (by_name(&mix, "proche"), by_name(&mix, "loin"));
        let twin = second.twin.as_ref().expect("the second microphone is known as such");
        assert_eq!((twin.advance, twin.inverted, twin.other), (40, true, (0, false)));
        assert!(first.twin.as_ref().is_some_and(|twin| twin.first && !twin.moved()));
        // One on each side, moving as one fader, and neither kept in the middle for its lows.
        assert_eq!((first.pan, second.pan), (-Rules::TWINS, Rules::TWINS));
        assert_eq!(first.ride, second.ride);
        assert!(mix
            .tracks
            .iter()
            .all(|track| !track.remarks.iter().any(|remark| matches!(remark, Remark::KeptLow(_)))));
        // What the project plays of the second one is the first one again, the right way up.
        let played = placed(second).unwrap().expect("a file of its own");
        let same: f64 = near[..rate as usize]
            .iter()
            .zip(&played.channels[0])
            .map(|(a, b)| (a * b) as f64)
            .sum();
        assert!(same > 0.0);
        assert!((played.channels[0][1000] + far[1040]).abs() < 1e-4);
        assert!(placed(first).unwrap().is_none());
        // Asked for somewhere, a microphone goes there, and the other is no longer placed by it.
        let mut asked = sources.clone();
        asked[1].pan = Some(0.2);
        let mix = super::mix(&asked, &Options::default()).unwrap();
        assert_eq!(by_name(&mix, "loin").pan, 0.2);
        assert_eq!(by_name(&mix, "proche").pan, 0.0);
    }

    /// A band that stands out of the slope of the spectrum, where instruments drone, is cut by
    /// half of what it stands out by; a spectrum that keeps to its slope is left alone.
    #[test]
    fn a_drone_in_the_low_mids_is_cut_by_half_of_what_stands_out() {
        let slope = |band: usize| -4.0 * (spectrum::centre(band) / 1_000.0).log2() - 40.0;
        let mut total = [0.0f64; BANDS];
        for (band, power) in total.iter_mut().enumerate() {
            *power = 10f64.powf(slope(band) / 10.0);
        }
        assert_eq!(hump(&total, Role::Guitar), None);
        for band in 0..BANDS {
            if (190.0..=260.0).contains(&spectrum::centre(band)) {
                total[band] *= 10f64.powf(0.7);
            }
        }
        let Some(Band::Bell { frequency, gain_db, .. }) = hump(&total, Role::Guitar) else {
            panic!("no cut");
        };
        assert!((200.0..=250.0).contains(&frequency), "{frequency}");
        assert!((-3.5..=-2.5).contains(&gain_db), "{gain_db}");
        assert_eq!(hump(&total, Role::Bass), None);
    }

    #[test]
    fn a_track_alone_is_heard_as_its_file_and_as_it_enters_the_mix_at_one_loudness() {
        let folder = Folder::new("alone");
        let sources = folder.song(12.0);
        let options = Options {
            bpm: demo::BPM,
            ..Options::assisted()
        };
        let whole = mix(&sources, &options).unwrap();
        let voice = by_name(&whole, "08 Voix").path.clone();
        let (raw, treated) = solo(&whole, &voice).unwrap();
        assert_eq!(raw.frames(), whole.after.frames());
        assert_eq!(treated.frames(), whole.after.frames());
        let loud = |audio: &Audio| {
            loudness::integrated(
                &loudness::weighted_power(&audio.channels, audio.rate, Measure::TRACK),
                Measure::TRACK,
            )
            .unwrap()
        };
        assert!(
            (loud(&raw) - loud(&treated)).abs() < 0.2,
            "{} {}",
            loud(&raw),
            loud(&treated)
        );
        assert!(peak_of(&raw.channels) < 1.0);
        // And the mix without a decision comes at the loudness of the mix with it.
        let dry = mix(
            &sources,
            &Options {
                ride: Ride::None,
                ..options
            },
        )
        .unwrap();
        let held = matched(&dry, &whole);
        assert_eq!(held.frames(), whole.after.frames());
        assert!(
            (loud(&held) - loud(&whole.after)).abs() < 0.3,
            "{} {}",
            loud(&held),
            loud(&whole.after)
        );
        assert!(solo(&whole, Path::new("/nowhere.wav")).is_err());
    }

    #[test]
    fn a_mix_made_again_from_what_was_kept_is_the_same_mix() {
        let folder = Folder::new("kept");
        let sources = folder.song(16.0);
        let options = Options {
            bpm: demo::BPM,
            ..Options::assisted()
        };
        let first = mix(&sources, &options).unwrap();
        // Another plate in between: only the last step of the voices is made again.
        let wetter = mix(&sources, &Options { plate: 0.3, ..options }).unwrap();
        let again = mix(&sources, &options).unwrap();
        assert_eq!(first.after, again.after);
        assert_eq!(first.tracks.len(), again.tracks.len());
        for (one, other) in first.tracks.iter().zip(&again.tracks) {
            assert_eq!(one.devices, other.devices);
            assert_eq!(one.ride, other.ride);
            assert_eq!(one.volume_db, other.volume_db);
        }
        if chain::AVAILABLE {
            assert_ne!(first.after, wetter.after);
        }
    }

    #[test]
    fn with_everything_on_the_voices_are_timed_and_treated_and_the_mix_still_holds() {
        let folder = Folder::new("assisted");
        let options = Options {
            bpm: demo::BPM,
            ..Options::assisted()
        };
        let mix = mix(&folder.song(24.0), &options).unwrap();
        let grid = mix.grid.clone().unwrap();
        assert!(grid.trusted() && grid.fit.unwrap() > 0.8, "{grid:?}");
        let voice = by_name(&mix, "08 Voix");
        assert!(voice.aligned.is_some());
        if chain::AVAILABLE {
            let names: Vec<&str> = voice.devices.iter().map(|device| device.name).collect();
            assert_eq!(names, ["Tessiture", "Epure", "Relief", "Tole"]);
            assert!(by_name(&mix, "01 Kick").devices.is_empty(), "the drums are left alone");
        }
        let (level, _) = mix.is.lead.unwrap();
        assert!(level.abs() <= 0.5, "{level}");
        assert!((mix.is.peak_db - options.peak_db).abs() <= 0.5);

        // Against a tempo that is not the song's, nothing is moved.
        let wrong = Options { bpm: 120.0, ..options };
        let mix = super::mix(&folder.song(24.0), &wrong).unwrap();
        assert!(!mix.grid.unwrap().trusted());
        assert!(mix.tracks.iter().all(|track| track.aligned.is_none()));
    }

    /// Hiss with a note of 500 Hz standing out of it.
    fn hiss_and_note(seed: u32) -> Audio {
        let mut seed = seed;
        let channel = (0..12 * 48_000)
            .map(|n| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = ((seed >> 8) as f64 / (1u32 << 23) as f64 - 1.0) * 0.05;
                (hiss + 0.2 * (std::f64::consts::TAU * 500.0 * n as f64 / 48_000.0).sin()) as f32
            })
            .collect();
        Audio {
            channels: vec![channel],
            rate: 48_000,
        }
    }

    #[test]
    fn where_two_tracks_pile_up_the_one_that_matters_less_is_thinned() {
        let folder = Folder::new("pile");
        let sources = vec![
            folder.add("Guitare", &hiss_and_note(1)),
            folder.add("Piano", &hiss_and_note(2)),
        ];
        let options = Options {
            build_up: true,
            depth: true,
            ..Options::default()
        };
        let mix = mix(&sources, &options).unwrap();
        let cuts = |name: &str| -> Vec<(f64, f64)> {
            by_name(&mix, name)
                .bands
                .iter()
                .filter_map(|band| match *band {
                    Band::Bell { frequency, gain_db, .. } => Some((frequency, gain_db)),
                    _ => None,
                })
                .collect()
        };
        assert!(cuts("Guitare").is_empty(), "{:?}", cuts("Guitare"));
        let piano = cuts("Piano");
        assert_eq!(piano.len(), 1, "{piano:?}");
        assert!(
            (piano[0].0 - 500.0).abs() < 30.0 && (-Rules::THINNEST..=-1.0).contains(&piano[0].1),
            "{piano:?}"
        );
        // The keys belong behind: their top is turned down; the guitar's is not.
        let dulled = |name: &str| {
            by_name(&mix, name)
                .bands
                .iter()
                .any(|band| matches!(band, Band::Shelf { high: true, .. }))
        };
        assert!(dulled("Piano") && !dulled("Guitare"));
        // Without being asked, neither is done.
        let plain = super::mix(&sources, &Options::default()).unwrap();
        assert!(plain
            .tracks
            .iter()
            .all(|track| track.bands.iter().all(|band| matches!(band, Band::HighPass { .. }))));
    }

    #[test]
    fn a_track_to_one_side_covers_the_voice_less_than_in_the_middle() {
        let folder = Folder::new("apart");
        let song = folder.song(18.0);
        let cut_on = |options: &Options, name: &str| -> f64 {
            let mix = mix(&song, options).unwrap();
            by_name(&mix, name)
                .bands
                .iter()
                .filter_map(|band| match *band {
                    Band::Bell { gain_db, .. } => Some(gain_db),
                    _ => None,
                })
                .sum()
        };
        let centred = Options {
            pan: false,
            ..Options::default()
        };
        // The guitars go to the sides: with the pans on, they are cut less deeply.
        let guitar = "05 Guitare rythmique";
        assert!(
            cut_on(&Options::default(), guitar) > cut_on(&centred, guitar),
            "{} {}",
            cut_on(&Options::default(), guitar),
            cut_on(&centred, guitar)
        );
    }

    #[test]
    fn what_cannot_be_mixed_is_said_and_what_is_odd_is_remarked() {
        let folder = Folder::new("odd");
        let mut sources = vec![
            folder.add("Voix", &tone(440.0, 0.1, 6.0)),
            folder.add("Guitare", &tone(660.0, 0.1, 4.0)),
            folder.add("Audio 3", &tone(60.0, 0.2, 6.0)),
            folder.add("Audio 4", &tone(440.0, 0.0, 6.0)),
            folder.add("Piano", &tone(880.0, 1.0, 6.0)),
        ];
        let mixed = mix(&sources, &Options::default()).unwrap();
        assert_eq!(by_name(&mixed, "Guitare").remarks, [Remark::Shorter(2.0)]);
        assert_eq!(
            (by_name(&mixed, "Audio 3").role, &by_name(&mixed, "Audio 3").remarks[..]),
            (Role::Bass, &[Remark::Guessed][..])
        );
        assert_eq!(by_name(&mixed, "Audio 4").remarks, [Remark::Silent]);
        assert!(by_name(&mixed, "Audio 4").loudness.is_none());
        assert_eq!(by_name(&mixed, "Piano").remarks, [Remark::FullScale]);
        assert!((mixed.seconds - 6.0).abs() < 1e-9);

        let mut other_rate = tone(440.0, 0.1, 6.0);
        other_rate.rate = 44_100;
        sources.push(folder.add("Synth", &other_rate));
        assert!(matches!(
            mix(&sources, &Options::default()),
            Err(MixError::Rates(_, 44_100, 48_000))
        ));
        assert!(matches!(mix(&[], &Options::default()), Err(MixError::NoTracks)));
        let silent = [folder.add("Rien", &tone(440.0, 0.0, 2.0))];
        assert!(matches!(mix(&silent, &Options::default()), Err(MixError::Silence)));
        let missing = [Source {
            name: "x".to_string(),
            path: folder.0.join("absent.wav"),
            role: Role::Other,
            near: false,
            pan: None,
            joins: Vec::new(),
        }];
        assert!(matches!(
            mix(&missing, &Options::default()),
            Err(MixError::File(_, WavError::Unreadable(_)))
        ));
    }
}
