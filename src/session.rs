//! A project saved by a host as a DAWproject file, read to be mixed again from scratch.
//!
//! The tracks that play and hold sound are laid flat, each as one file that starts with the
//! song, and go through the mix like any stems. The project is then written back as it was,
//! except for those tracks: their devices, fader, pan and automation are replaced by what was
//! decided. Muted tracks, tracks of notes and whatever else the project holds are left as they
//! are, and the devices of the master are switched off but kept.
//!
//! Sound that the host stretches is not read: the track is left alone, and said to be.

use crate::dawproject::{self, Ids};
use crate::mix::Mix;
use crate::output;
use crate::report::Lang;
use crate::wav::{self, Audio};
use crate::xml::{self, Element};
use crate::zip::{Archive, Zip};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Why the project cannot be read at all.
#[derive(Debug)]
pub enum Error {
    File(io::Error),
    /// Not a DAWproject file, with what is wrong with it.
    Project(String),
    /// Its arrangement is counted in seconds, which this reader does not take.
    InSeconds,
}

impl Error {
    /// The error in words, for the project at `path`.
    pub fn text(&self, path: &Path, lang: Lang) -> String {
        let shown = path.display();
        match self {
            Error::File(error) => format!("{shown} : {error}"),
            Error::Project(what) => format!(
                "{shown} : {} ({what})",
                lang.pick("ce n'est pas un fichier DAWproject", "not a DAWproject file")
            ),
            Error::InSeconds => format!(
                "{shown} : {}",
                lang.pick(
                    "son arrangement est compté en secondes, ce qui n'est pas lu",
                    "its arrangement is counted in seconds, which is not read"
                )
            ),
        }
    }
}

/// What a folder given in place of stems holds for this reader.
#[derive(Debug, PartialEq)]
pub enum Held {
    /// A DAWproject file: the one saved last, if there are several.
    Project(PathBuf),
    /// Only the host's own project file, which is not read: it has to be exported first.
    Host(PathBuf),
    Nothing,
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

/// Whether `path` is named as a DAWproject file.
pub fn is_project(path: &Path) -> bool {
    path.is_file() && has_extension(path, "dawproject")
}

/// Looks directly inside `folder` for a project to mix again.
pub fn held(folder: &Path) -> Held {
    let files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|inside| {
            inside
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .collect()
        })
        .unwrap_or_default();
    let saved = |path: &PathBuf| path.metadata().and_then(|data| data.modified()).ok();
    let last = |extension: &str| {
        files
            .iter()
            .filter(|path| path.is_file() && has_extension(path, extension))
            .max_by_key(|path| (saved(path), (*path).clone()))
            .cloned()
    };
    match (last("dawproject"), last("bwproject")) {
        (Some(project), _) => Held::Project(project),
        (None, Some(host)) => Held::Host(host),
        (None, None) => Held::Nothing,
    }
}

/// The project of the host that sits beside `project` and was saved after it, if any: the
/// export is then older than what the host shows.
pub fn newer_beside(project: &Path) -> Option<PathBuf> {
    let saved = |path: &Path| path.metadata().and_then(|data| data.modified()).ok();
    let exported = saved(project)?;
    std::fs::read_dir(project.parent()?)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .find(|path| has_extension(path, "bwproject") && saved(path).is_some_and(|host| host > exported))
}

/// The name and the folder a mix of `project` is written under: beside the project, and never
/// where a mix already is.
pub fn mix_place(project: &Path, lang: Lang) -> (String, PathBuf) {
    let name = project
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = format!("{name} {}", lang.pick("mix Régie", "Régie mix"));
    let mut folder = project.with_file_name(&title);
    let mut number = 2;
    while folder.exists() {
        folder = project.with_file_name(format!("{title} {number}"));
        number += 1;
    }
    (title, folder)
}

/// Why the sound of a track could not be laid flat.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// The host stretches it to the tempo.
    Stretched,
    /// A clip repeats a part of its sound.
    Looped,
    /// A file that cannot be read, by its name.
    File(String),
    /// Files at different sample rates on one track.
    Rates,
}

/// What became of a track of the project.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    /// It plays and holds sound: it goes through the mix.
    Mixed,
    /// Muted in the project, and left so.
    Muted,
    /// It plays notes that an active track named after it (`^name`) holds as sound: muted, so
    /// that the two do not play together.
    Bounced,
    /// It plays notes, which cannot be heard here: left as it is.
    Notes,
    /// Nothing on it: left as it is.
    Empty,
    /// Left as it is, for this reason.
    Unread(Why),
}

impl Standing {
    /// What became of the track, in words.
    pub fn text(&self, lang: Lang) -> String {
        match self {
            Standing::Mixed => lang.pick("mixée de zéro", "mixed from scratch").to_string(),
            Standing::Muted => lang
                .pick("muette, laissée telle quelle", "muted, left as it is")
                .to_string(),
            Standing::Bounced => lang
                .pick(
                    "notes dont le son est sur la piste « ^ » du même nom : rendue muette",
                    "notes whose sound is on the \"^\" track of the same name: muted",
                )
                .to_string(),
            Standing::Notes => lang
                .pick(
                    "notes, que Régie n'entend pas : laissée telle quelle",
                    "notes, which Régie cannot hear: left as it is",
                )
                .to_string(),
            Standing::Empty => lang
                .pick("vide, laissée telle quelle", "empty, left as it is")
                .to_string(),
            Standing::Unread(why) => format!(
                "{} : {}",
                lang.pick("laissée telle quelle", "left as it is"),
                match why {
                    Why::Stretched => lang
                        .pick("son étiré par l'hôte", "sound stretched by the host")
                        .to_string(),
                    Why::Looped => lang.pick("clip en boucle", "looped clip").to_string(),
                    Why::Rates => lang
                        .pick(
                            "fichiers de fréquences d'échantillonnage différentes",
                            "files at different sample rates"
                        )
                        .to_string(),
                    Why::File(file) => format!("{file} {}", lang.pick("illisible", "cannot be read")),
                }
            ),
        }
    }
}

/// A track of the project.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub standing: Standing,
    /// Where its sound was laid flat, once [`Session::write_stems`] has run.
    pub stem: Option<PathBuf>,
    /// Where the track goes from one take to another, in seconds: a comp. Empty for a track
    /// that plays one recording from end to end.
    pub joins: Vec<f64>,
}

pub struct Session {
    archive: Archive,
    root: Element,
    pub bpm: f64,
    pub entries: Vec<Entry>,
    /// The sound of the mixed tracks, by the index of their entry, until it is written.
    sounds: Vec<(usize, Audio)>,
}

/// A stretch of a file on the timeline. Positions in beats, except `seconds`, where the stretch
/// starts in the file.
struct Play {
    from: f64,
    to: f64,
    seconds: f64,
    file: String,
    external: bool,
    fades: Vec<Fade>,
}

#[derive(Clone, Copy)]
struct Fade {
    /// Where the fade starts if it rises, where it ends if it falls.
    at: f64,
    length: f64,
    rising: bool,
}

/// Where the plays of a track go from one take to another, in seconds: the next one is another
/// file, or the same file somewhere else than where the last one would have got to. A clip only
/// cut in two, each half playing on, is no join.
fn joins(plays: &[Play], bpm: f64) -> Vec<f64> {
    let seconds_per_beat = 60.0 / bpm;
    let mut order: Vec<&Play> = plays.iter().collect();
    order.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut joins = Vec::new();
    for pair in order.windows(2) {
        let (last, next) = (pair[0], pair[1]);
        let reached = last.seconds + (next.from - last.from) * seconds_per_beat;
        if next.file != last.file || (next.seconds - reached).abs() > 0.02 {
            joins.push(next.from * seconds_per_beat);
        }
    }
    joins
}

/// The host is taken to play a sound unstretched when its length in beats and in seconds agree
/// with the tempo this closely.
const UNSTRETCHED: f64 = 1e-3;

/// What the clips under `clips` play, seen through `window`, when the zero of their timeline
/// falls on `origin`. True is returned if notes were met.
fn gather(
    clips: &Element,
    origin: f64,
    window: (f64, f64),
    fades: &[Fade],
    bpm: f64,
    plays: &mut Vec<Play>,
) -> Result<bool, Why> {
    let mut notes = false;
    for clip in clips.named("Clip") {
        if clip.attr("enable") == Some("false") {
            continue;
        }
        let start = origin + clip.number("time").unwrap_or(0.0);
        let duration = clip.number("duration").unwrap_or(f64::INFINITY);
        let seen = (window.0.max(start), window.1.min(start + duration));
        if seen.1 <= seen.0 {
            continue;
        }
        notes |= clip.child("Notes").is_some();
        let play_start = clip.number("playStart").unwrap_or(0.0);
        let mut fades = fades.to_vec();
        let in_beats = if clip.attr("fadeTimeUnit") == Some("seconds") {
            bpm / 60.0
        } else {
            1.0
        };
        // Bitwig Studio writes some fade-ins with a minus sign; only the length is taken.
        let fade = |name: &str| {
            clip.number(name)
                .map(|length| length.abs() * in_beats)
                .filter(|&l| l > 0.0)
        };
        if let Some(length) = fade("fadeInTime") {
            fades.push(Fade {
                at: start,
                length,
                rising: true,
            });
        }
        if let (Some(length), true) = (fade("fadeOutTime"), duration.is_finite()) {
            fades.push(Fade {
                at: start + duration,
                length,
                rising: false,
            });
        }
        if let Some(inner) = clip.child("Clips") {
            notes |= gather(inner, start - play_start, seen, &fades, bpm, plays)?;
            continue;
        }
        let Some(sound) = clip.child("Warps").or_else(|| clip.child("Audio")) else {
            continue;
        };
        if clip
            .number("loopEnd")
            .is_some_and(|end| end - play_start < duration - 1e-6)
        {
            return Err(Why::Looped);
        }
        let seconds_per_beat = 60.0 / bpm;
        let in_seconds = clip.attr("contentTimeUnit") == Some("seconds");
        let along = seen.0 - start;
        let (audio, seconds) = if sound.name == "Warps" {
            let audio = sound.child("Audio").ok_or(Why::Stretched)?;
            let points: Vec<(f64, f64)> = sound
                .named("Warp")
                .filter_map(|warp| Some((warp.number("time")?, warp.number("contentTime")?)))
                .collect();
            let usual = sound.attr("timeUnit") != Some("seconds") && sound.attr("contentTimeUnit") != Some("beats");
            if !usual || in_seconds || points.len() < 2 {
                return Err(Why::Stretched);
            }
            for pair in points.windows(2) {
                let rate = (pair[1].1 - pair[0].1) / (pair[1].0 - pair[0].0);
                if !(rate / seconds_per_beat - 1.0).abs().le(&UNSTRETCHED) {
                    return Err(Why::Stretched);
                }
            }
            (
                audio,
                points[0].1 + (play_start + along - points[0].0) * seconds_per_beat,
            )
        } else if in_seconds {
            (sound, play_start + along * seconds_per_beat)
        } else {
            (sound, (play_start + along) * seconds_per_beat)
        };
        let file = audio.child("File").and_then(|file| Some((file.attr("path")?, file)));
        let Some((path, file)) = file else {
            return Err(Why::File(String::new()));
        };
        plays.push(Play {
            from: seen.0,
            to: seen.1,
            seconds,
            file: path.to_string(),
            external: file.attr("external") == Some("true"),
            fades,
        });
    }
    Ok(notes)
}

/// Longest song laid flat: ten hours, against a clip whose length is absurd.
const LONGEST: f64 = 36_000.0;

impl Session {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let archive = Archive::open(path).map_err(Error::File)?;
        let text = archive.read("project.xml").map_err(Error::File)?;
        let root = xml::parse(&String::from_utf8_lossy(&text)).map_err(Error::Project)?;
        if root.name != "Project" {
            return Err(Error::Project("no Project element".to_string()));
        }
        let bpm = root
            .child("Transport")
            .and_then(|transport| transport.child("Tempo"))
            .and_then(|tempo| tempo.number("value"))
            .filter(|&bpm| (20.0..=999.0).contains(&bpm))
            .unwrap_or(120.0);
        let lanes = root
            .child("Arrangement")
            .and_then(|arrangement| arrangement.child("Lanes"));
        if lanes.is_some_and(|lanes| lanes.attr("timeUnit") == Some("seconds")) {
            return Err(Error::InSeconds);
        }

        // The tracks, in the order of the project, with whether they or a group above are muted.
        fn tracks<'a>(under: &'a Element, muted: bool, out: &mut Vec<(&'a Element, bool)>) {
            for track in under.named("Track") {
                let channel = track.child("Channel");
                let own = channel
                    .and_then(|channel| channel.child("Mute"))
                    .is_some_and(|mute| mute.attr("value") == Some("true"));
                let regular = channel.is_some_and(|channel| channel.attr("role").unwrap_or("regular") == "regular");
                let group = track.child("Track").is_some();
                if regular && !group {
                    out.push((track, muted || own));
                }
                tracks(track, muted || own, out);
            }
        }
        let mut found = Vec::new();
        if let Some(structure) = root.child("Structure") {
            tracks(structure, false, &mut found);
        }

        let mut cache: HashMap<String, Arc<Audio>> = HashMap::new();
        let mut entries = Vec::new();
        let mut sounds = Vec::new();
        for (track, muted) in found {
            let id = track.attr("id").unwrap_or_default().to_string();
            let lane = lanes.and_then(|lanes| {
                lanes
                    .named("Lanes")
                    .find(|lane| lane.attr("track") == Some(id.as_str()))
            });
            let mut plays = Vec::new();
            let mut notes = false;
            let mut failed = None;
            for clips in lane.iter().flat_map(|lane| lane.named("Clips")) {
                match gather(clips, 0.0, (0.0, f64::INFINITY), &[], bpm, &mut plays) {
                    Ok(met) => notes |= met,
                    Err(why) => failed = Some(why),
                }
            }
            let standing = if muted {
                Standing::Muted
            } else if let Some(why) = failed {
                Standing::Unread(why)
            } else if plays.is_empty() {
                if notes {
                    Standing::Notes
                } else {
                    Standing::Empty
                }
            } else {
                match render(&archive, &plays, bpm, &mut cache) {
                    Ok(audio) => {
                        sounds.push((entries.len(), both_sides(audio)));
                        Standing::Mixed
                    }
                    Err(why) => Standing::Unread(why),
                }
            };
            entries.push(Entry {
                id,
                name: track.attr("name").unwrap_or_default().to_string(),
                joins: if standing == Standing::Mixed {
                    joins(&plays, bpm)
                } else {
                    Vec::new()
                },
                standing,
                stem: None,
            });
        }
        // A track of notes whose bounce plays beside it would be heard twice.
        let bounced: Vec<String> = entries
            .iter()
            .filter(|entry| entry.standing == Standing::Mixed)
            .filter_map(|entry| entry.name.strip_prefix('^').map(str::to_string))
            .collect();
        for entry in &mut entries {
            if entry.standing == Standing::Notes && bounced.contains(&entry.name) {
                entry.standing = Standing::Bounced;
            }
        }
        // Every stem runs for the whole song.
        let frames = sounds.iter().map(|(_, audio)| audio.frames()).max().unwrap_or(0);
        for (_, audio) in &mut sounds {
            for channel in &mut audio.channels {
                channel.resize(frames, 0.0);
            }
        }
        Ok(Self {
            archive,
            root,
            bpm,
            entries,
            sounds,
        })
    }

    /// What became of each track of the project, a line a track, for the report.
    pub fn notes(&self, lang: Lang) -> String {
        let mut notes = format!("\n{}\n", lang.pick("Pistes du projet", "Tracks of the project"));
        for entry in &self.entries {
            notes.push_str(&format!("  {} : {}\n", entry.name, entry.standing.text(lang)));
        }
        notes.push_str(lang.pick(
            "  Master : ses appareils sont gardés, éteints ; la bande de Régie, s'il y en a une, vient après eux.\n",
            "  Master: its devices are kept, switched off; the tape of Régie, if any, comes after them.\n",
        ));
        notes
    }

    /// Writes the project with the mix in it as `<title>.dawproject` in `folder`, with the mix
    /// before and after and the report beside it, and returns their paths in that order. Nothing
    /// that is there is written over.
    pub fn write_all(
        &self,
        mix: &Mix,
        bpm: f64,
        folder: &Path,
        title: &str,
        lang: Lang,
    ) -> Result<Vec<PathBuf>, String> {
        let written = folder.join(format!("{title}.dawproject"));
        if written.exists() {
            return Err(format!(
                "{} : {}",
                written.display(),
                lang.pick(
                    "ce projet existe déjà ; choisissez un autre dossier",
                    "this project is already there; choose another folder"
                )
            ));
        }
        std::fs::create_dir_all(folder).map_err(|error| format!("{} : {error}", folder.display()))?;
        let timed = output::timed(mix, &folder.join(lang.timed()))?;
        self.write(mix, bpm, &written, &timed)
            .map_err(|error| format!("{} : {error}", written.display()))?;
        let beside = output::write_beside(mix, folder, bpm, lang, &self.notes(lang))?;
        Ok(std::iter::once(written).chain(beside).collect())
    }

    /// Writes the sound of each mixed track into `folder`, one file a track, and notes where.
    pub fn write_stems(&mut self, folder: &Path) -> Result<(), String> {
        std::fs::create_dir_all(folder).map_err(|error| format!("{} : {error}", folder.display()))?;
        for (number, (index, audio)) in std::mem::take(&mut self.sounds).into_iter().enumerate() {
            let entry = &mut self.entries[index];
            let clean: String = entry
                .name
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = folder.join(format!("{:02} {}.wav", number + 1, clean.trim()));
            wav::write(&path, &audio).map_err(|error| format!("{} : {error}", path.display()))?;
            entry.stem = Some(path);
        }
        Ok(())
    }

    /// The project with the mix in place of what its mixed tracks carried.
    fn remixed(&self, mix: &Mix, bpm: f64, timed: &[(PathBuf, PathBuf)]) -> (Element, Vec<(String, Added)>) {
        let tracks = output::project_tracks(mix, timed);
        let presets = dawproject::preset_names(&tracks);
        let mut root = self.root.clone();
        let mut ids = Ids::new("regie");
        let mut added = Vec::new();
        let has_id = |id: &str| {
            let id = id.to_string();
            move |element: &Element| element.name == "Track" && element.attr("id") == Some(id.as_str())
        };
        for entry in &self.entries {
            if entry.standing == Standing::Bounced {
                let mute = root
                    .find_mut(&has_id(&entry.id))
                    .and_then(|track| track.child_mut("Channel"))
                    .and_then(|channel| channel.child_mut("Mute"));
                if let Some(mute) = mute {
                    mute.set("value", "true");
                }
                continue;
            }
            let found = entry
                .stem
                .as_ref()
                .and_then(|stem| Some((stem, tracks.iter().position(|track| track.source == *stem)?)));
            let Some((stem, index)) = found else { continue };
            let track = &tracks[index];
            let name = stem.file_name().unwrap_or_default().to_string_lossy();
            let file = format!("audio/regie/{name}");
            let Some(channel) = root
                .find_mut(&has_id(&entry.id))
                .and_then(|track| track.child_mut("Channel"))
            else {
                continue;
            };
            let mut devices = String::new();
            dawproject::devices_xml(&mut devices, track, &presets[index], &mut ids);
            channel.children.retain(|child| child.name != "Devices");
            // Written by this program a line above: it parses.
            if let Ok(devices) = xml::parse(&devices) {
                channel.children.insert(0, devices);
            }
            if let Some(pan) = channel.child_mut("Pan") {
                pan.set("value", &format!("{:.6}", (0.5 + 0.5 * track.pan).clamp(0.0, 1.0)));
            }
            let mut volume = String::new();
            if let Some(fader) = channel.child_mut("Volume") {
                fader.set("value", &format!("{:.6}", dawproject::linear(track.volume_db)));
                volume = fader.attr("id").unwrap_or_default().to_string();
            }
            // Without a fader to aim at, its moves are left out.
            let ridden = dawproject::Track {
                ride: if volume.is_empty() {
                    Vec::new()
                } else {
                    track.ride.clone()
                },
                ..track.clone()
            };
            let mut lane = String::from("<Lanes>");
            dawproject::lane_xml(&mut lane, &ridden, &file, false, &volume, bpm, &mut ids);
            lane.push_str("</Lanes>");
            let content = xml::parse(&lane).map(|lane| lane.children).unwrap_or_default();
            let of_track =
                |element: &Element| element.name == "Lanes" && element.attr("track") == Some(entry.id.as_str());
            match root.find_mut(&of_track) {
                Some(lane) => lane.children = content,
                None => {
                    let all = root
                        .child_mut("Arrangement")
                        .and_then(|arrangement| arrangement.child_mut("Lanes"));
                    if let Some(all) = all {
                        all.children.push(Element {
                            name: "Lanes".to_string(),
                            attributes: vec![("track".to_string(), entry.id.clone()), ("id".to_string(), ids.next())],
                            children: content,
                            text: String::new(),
                        });
                    }
                }
            }
            added.push((file, Added::File(track.played().to_path_buf())));
            for (plugin, preset) in track.plugins.iter().zip(&presets[index]) {
                added.push((preset.clone(), Added::Bytes(plugin.preset.clone())));
            }
        }
        // A muted track stays muted: automation of its mute button would switch it back on as
        // soon as the song plays, whatever the button says when the project opens.
        let mut held = Vec::new();
        root.walk(&mut |element| {
            if element.name == "Mute" && element.attr("value") == Some("true") {
                held.extend(element.attr("id").map(str::to_string));
            }
        });
        let unmutes = |element: &Element| {
            element.name == "Points"
                && element
                    .child("Target")
                    .and_then(|target| target.attr("parameter"))
                    .is_some_and(|parameter| held.iter().any(|id| id == parameter))
        };
        fn drop_where(element: &mut Element, test: &dyn Fn(&Element) -> bool) {
            element.children.retain(|child| !test(child));
            for child in &mut element.children {
                drop_where(child, test);
            }
        }
        if let Some(arrangement) = root.child_mut("Arrangement") {
            drop_where(arrangement, &unmutes);
        }
        // What sat on the master was part of the old mix: switched off, and kept to compare.
        let master = |element: &Element| element.name == "Channel" && element.attr("role") == Some("master");
        if let Some(devices) = root.find_mut(&master).and_then(|channel| channel.child_mut("Devices")) {
            for device in &mut devices.children {
                if let Some(enabled) = device.child_mut("Enabled") {
                    enabled.set("value", "false");
                }
            }
        }
        // And the tape of the new mix goes after them, switched on.
        if let Some(plugin) = output::master_plugin(mix) {
            let mut device = String::new();
            dawproject::plugin_xml(&mut device, &plugin, dawproject::MASTER_PRESET, &mut ids, "");
            if let (Ok(device), Some(channel)) = (xml::parse(&device), root.find_mut(&master)) {
                if channel.child("Devices").is_none() {
                    if let Ok(devices) = xml::parse("<Devices></Devices>") {
                        channel.children.insert(0, devices);
                    }
                }
                if let Some(devices) = channel.child_mut("Devices") {
                    devices.children.push(device);
                    added.push((dawproject::MASTER_PRESET.to_string(), Added::Bytes(plugin.preset)));
                }
            }
        }
        (root, added)
    }

    /// Writes the project with the mix in it to `path`, which must not exist yet. `bpm` is the
    /// tempo the mix was made at, `timed` what [`output::timed`] wrote for it.
    pub fn write(&self, mix: &Mix, bpm: f64, path: &Path, timed: &[(PathBuf, PathBuf)]) -> io::Result<()> {
        let (root, added) = self.remixed(mix, bpm, timed);
        // Never over a file that is there, least of all the project that was read.
        let mut zip = Zip::new(BufWriter::new(File::create_new(path)?));
        zip.add("project.xml", root.document().as_bytes())?;
        if self.archive.holds("metadata.xml") {
            zip.add("metadata.xml", self.archive.read("metadata.xml")?.as_slice())?;
        } else {
            zip.add("metadata.xml", dawproject::metadata_xml("", "").as_bytes())?;
        }
        // Only the files the project still points at are carried over.
        let mut wanted = BTreeSet::new();
        root.walk(&mut |element| {
            let inside = match element.name.as_str() {
                "File" => element.attr("external") != Some("true"),
                "State" => true,
                _ => false,
            };
            if let (true, Some(path)) = (inside, element.attr("path")) {
                wanted.insert(path.to_string());
            }
        });
        for name in wanted {
            match added.iter().find(|(added, _)| *added == name) {
                Some((_, Added::File(path))) => zip.add(&name, File::open(path)?)?,
                Some((_, Added::Bytes(bytes))) => zip.add(&name, bytes.as_slice())?,
                None => zip.add(&name, self.archive.read(&name)?.as_slice())?,
            }
        }
        zip.finish().map(|_| ())
    }
}

/// A side of a file of two channels counts as empty this far under the other, as a ratio of
/// powers (40 dB).
const EMPTY_SIDE: f64 = 1e-4;

/// The sound with the same on both sides where it only had one: a file of a single channel, or
/// a take recorded on one input of a pair, which comes as two channels with one empty and plays
/// on one speaker. Written as two equal channels, it plays in the middle whatever the host makes
/// of a file of one channel.
fn both_sides(mut audio: Audio) -> Audio {
    let power = |channel: &[f32]| channel.iter().map(|&x| x as f64 * x as f64).sum::<f64>();
    match audio.channels.as_slice() {
        [only] => audio.channels = vec![only.clone(), only.clone()],
        [left, right] => {
            let (left, right) = (power(left), power(right));
            if left < right * EMPTY_SIDE {
                audio.channels[0] = audio.channels[1].clone();
            } else if right < left * EMPTY_SIDE {
                audio.channels[1] = audio.channels[0].clone();
            }
        }
        _ => {}
    }
    audio
}

/// What the new project holds that the old one did not.
enum Added {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// The plays of one track as one sound that starts with the song.
fn render(archive: &Archive, plays: &[Play], bpm: f64, cache: &mut HashMap<String, Arc<Audio>>) -> Result<Audio, Why> {
    let mut files = Vec::with_capacity(plays.len());
    for play in plays {
        let audio = match cache.get(&play.file) {
            Some(audio) => audio.clone(),
            None => {
                let read = if play.external {
                    wav::read(Path::new(&play.file)).ok()
                } else {
                    archive.read(&play.file).ok().and_then(|bytes| wav::parse(&bytes).ok())
                };
                let audio = Arc::new(read.ok_or_else(|| Why::File(play.file.clone()))?);
                cache.insert(play.file.clone(), audio.clone());
                audio
            }
        };
        files.push(audio);
    }
    let rate = files[0].rate;
    if files.iter().any(|file| file.rate != rate) {
        return Err(Why::Rates);
    }
    let samples = |beats: f64| (beats * 60.0 / bpm * rate as f64).round();
    let count = files.iter().map(|file| file.channels.len()).max().unwrap_or(1).max(1);
    let mut channels = vec![Vec::new(); count];
    for (play, file) in plays.iter().zip(&files) {
        let frames = file.frames() as i64;
        let from = samples(play.from) as i64;
        let source = (play.seconds * rate as f64).round() as i64 - from;
        // No further than the file goes, whatever the clip says.
        let to = (samples(play.to.min(play.from + LONGEST * bpm / 60.0)) as i64).min(frames - source);
        let (first, to) = (from.max(-source).max(0), to.max(0));
        if to <= first || file.channels.is_empty() {
            continue;
        }
        // Each fade as the samples it starts and ends on, and whether it rises.
        let fades: Vec<(f64, f64, bool)> = play
            .fades
            .iter()
            .map(|fade| {
                let (start, end) = if fade.rising {
                    (samples(fade.at), samples(fade.at + fade.length))
                } else {
                    (samples(fade.at - fade.length), samples(fade.at))
                };
                (start, (end - start).max(1.0), fade.rising)
            })
            .collect();
        let gain = |at: i64| {
            fades.iter().fold(1.0, |gain, &(start, length, rising)| {
                let along = ((at as f64 - start) / length).clamp(0.0, 1.0);
                gain * if rising { along } else { 1.0 - along }
            }) as f32
        };
        for (index, channel) in channels.iter_mut().enumerate() {
            if channel.len() < to as usize {
                channel.resize(to as usize, 0.0);
            }
            // A mono file on a stereo track plays on both sides.
            let from_file = &file.channels[index.min(file.channels.len() - 1)];
            if fades.is_empty() {
                for at in first..to {
                    channel[at as usize] += from_file[(at + source) as usize];
                }
            } else {
                for at in first..to {
                    channel[at as usize] += from_file[(at + source) as usize] * gain(at);
                }
            }
        }
    }
    let frames = channels.iter().map(Vec::len).max().unwrap_or(0);
    for channel in &mut channels {
        channel.resize(frames, 0.0);
    }
    Ok(Audio { channels, rate })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::{self, Options, Source};
    use crate::roles::Role;

    const RATE: u32 = 48_000;

    /// An empty folder of its own for a test, under the temporary folder.
    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("regie-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_folder_of_a_host_project_gives_its_export_or_says_it_is_missing() {
        let folder = scratch("held");
        assert_eq!(held(&folder), Held::Nothing);
        std::fs::create_dir_all(folder.join("recordings")).unwrap();
        std::fs::write(folder.join("recordings/take.wav"), b"").unwrap();
        std::fs::write(folder.join("song.bwproject"), b"").unwrap();
        assert_eq!(held(&folder), Held::Host(folder.join("song.bwproject")));
        std::fs::write(folder.join("song.dawproject"), b"").unwrap();
        assert_eq!(held(&folder), Held::Project(folder.join("song.dawproject")));
        assert!(is_project(&folder.join("song.dawproject")));
        assert!(!is_project(&folder.join("song.bwproject")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_mix_never_goes_where_one_already_is() {
        let folder = scratch("place");
        let project = folder.join("song.dawproject");
        let (title, first) = mix_place(&project, Lang::En);
        assert_eq!(title, "song Régie mix");
        assert_eq!(first, folder.join("song Régie mix"));
        std::fs::create_dir_all(&first).unwrap();
        assert_eq!(mix_place(&project, Lang::En).1, folder.join("song Régie mix 2"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A note that swells and dies away twice a second, so that it has a level to follow.
    fn tone(frequency: f64, seconds: f64, level: f64) -> Audio {
        let frames = (seconds * RATE as f64) as usize;
        let channel = (0..frames)
            .map(|n| {
                let t = n as f64 / RATE as f64;
                let swell = 0.6 + 0.4 * (std::f64::consts::TAU * 2.0 * t).sin();
                (level * swell * (std::f64::consts::TAU * frequency * t).sin()) as f32
            })
            .collect();
        Audio {
            channels: vec![channel],
            rate: RATE,
        }
    }

    fn wav_bytes(audio: &Audio, folder: &Path, name: &str) -> Vec<u8> {
        let path = folder.join(name);
        wav::write(&path, audio).unwrap();
        std::fs::read(path).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("regie-session-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// A project as a host saves it, at 120 BPM: a vocal in a clip that starts a second into
    /// its file and plays from the second beat, a muted take with a plugin, a piano in notes
    /// and its bounce, and a master with a device on.
    fn project(voice_warp: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Project version="1.0">
  <Application name="Host" version="1"/>
  <Transport><Tempo unit="bpm" value="120.000000" id="id0"/></Transport>
  <Structure>
    <Track contentType="audio" loaded="true" id="id1" name="Voix">
      <Channel audioChannels="2" destination="id40" role="regular" id="id2">
        <Devices><ClapPlugin deviceID="x.old" deviceName="Old" deviceRole="audioFX" id="id3"><Enabled value="true" id="id4"/><State path="plugins/voice.clap-preset"/></ClapPlugin></Devices>
        <Mute value="false" id="id5"/><Pan unit="normalized" value="0.200000" id="id6"/><Volume unit="linear" value="0.100000" id="id7"/>
      </Channel>
    </Track>
    <Track contentType="audio" loaded="true" id="id10" name="Old take">
      <Channel audioChannels="2" destination="id40" role="regular" id="id11">
        <Devices><ClapPlugin deviceID="x.old" deviceName="Old" deviceRole="audioFX" id="id12"><Enabled value="true" id="id13"/><State path="plugins/old.clap-preset"/></ClapPlugin></Devices>
        <Mute value="true" id="id14"/><Pan unit="normalized" value="0.300000" id="id15"/><Volume unit="linear" value="0.700000" id="id16"/>
      </Channel>
    </Track>
    <Track contentType="notes" loaded="true" id="id20" name="Piano">
      <Channel audioChannels="2" destination="id40" role="regular" id="id21">
        <Mute value="false" id="id22"/><Pan unit="normalized" value="0.500000" id="id23"/><Volume unit="linear" value="0.500000" id="id24"/>
      </Channel>
    </Track>
    <Track contentType="audio" loaded="true" id="id30" name="^Piano">
      <Channel audioChannels="2" destination="id40" role="regular" id="id31">
        <Mute value="false" id="id32"/><Pan unit="normalized" value="0.500000" id="id33"/><Volume unit="linear" value="0.500000" id="id34"/>
      </Channel>
    </Track>
    <Track contentType="audio notes" loaded="true" id="id39" name="Master">
      <Channel audioChannels="2" role="master" id="id40">
        <Devices><ClapPlugin deviceID="x.bus" deviceName="Bus" deviceRole="audioFX" id="id41"><Enabled value="true" id="id42"/><State path="plugins/bus.clap-preset"/></ClapPlugin></Devices>
        <Mute value="false" id="id43"/><Pan unit="normalized" value="0.500000" id="id44"/><Volume unit="linear" value="1.000000" id="id45"/>
      </Channel>
    </Track>
  </Structure>
  <Arrangement id="id50">
    <Lanes timeUnit="beats" id="id51">
      <Lanes track="id1" id="id52">
        <Clips id="id53">
          <Clip time="2.0" duration="8.0" playStart="2.0" fadeTimeUnit="beats" fadeInTime="-0.5" fadeOutTime="0.0" enable="true">
            <Clips id="id54">
              <Clip time="0.0" duration="12.0" contentTimeUnit="beats" playStart="0.0">
                <Warps contentTimeUnit="seconds" timeUnit="beats" id="id55">
                  <Audio algorithm="stretch" channels="1" duration="6.0" sampleRate="48000" id="id56"><File path="audio/voice.wav"/></Audio>
                  <Warp time="0.0" contentTime="0.0"/>
                  {voice_warp}
                </Warps>
              </Clip>
            </Clips>
          </Clip>
          <Clip time="20.0" duration="4.0" playStart="0.0" enable="false">
            <Audio algorithm="raw" channels="1" duration="6.0" sampleRate="48000" id="id57"><File path="audio/voice.wav"/></Audio>
          </Clip>
        </Clips>
        <Points unit="linear" id="id58"><Target parameter="id7"/><RealPoint time="0.0" value="0.3" interpolation="linear"/></Points>
      </Lanes>
      <Lanes track="id10" id="id60">
        <Points id="id69"><Target parameter="id14"/><BoolPoint time="0.0" value="false"/></Points>
        <Points unit="linear" id="id70"><Target parameter="id16"/><RealPoint time="0.0" value="0.6" interpolation="linear"/></Points>
        <Clips id="id61">
          <Clip time="0.0" duration="12.0" contentTimeUnit="beats" playStart="0.0">
            <Audio algorithm="raw" channels="1" duration="6.0" sampleRate="48000" id="id62"><File path="audio/old.wav"/></Audio>
          </Clip>
        </Clips>
      </Lanes>
      <Lanes track="id20" id="id63">
        <Clips id="id64"><Clip time="0.0" duration="12.0" playStart="0.0"><Notes id="id65"><Note time="0.0" duration="1.0" key="60" vel="0.8"/></Notes></Clip></Clips>
      </Lanes>
      <Lanes track="id30" id="id66">
        <Clips id="id67">
          <Clip time="0.0" duration="12.0" contentTimeUnit="beats" playStart="0.0">
            <Audio algorithm="raw" channels="1" duration="6.0" sampleRate="48000" id="id68"><File path="audio/piano.wav"/></Audio>
          </Clip>
        </Clips>
      </Lanes>
    </Lanes>
  </Arrangement>
  <Scenes/>
</Project>
"#
        )
    }

    fn saved(folder: &Path, voice_warp: &str) -> PathBuf {
        let path = folder.join("song.dawproject");
        let mut zip = Zip::new(BufWriter::new(File::create(&path).unwrap()));
        zip.add("project.xml", project(voice_warp).as_bytes()).unwrap();
        for (name, frequency) in [("voice", 330.0), ("old", 220.0), ("piano", 523.0)] {
            let bytes = wav_bytes(&tone(frequency, 6.0, 0.3), folder, &format!("{name}.wav"));
            zip.add(&format!("audio/{name}.wav"), bytes.as_slice()).unwrap();
            zip.add(&format!("plugins/{name}.clap-preset"), name.as_bytes())
                .unwrap();
        }
        zip.add("plugins/bus.clap-preset", &b"bus"[..]).unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn a_saved_project_is_mixed_again_and_the_rest_of_it_is_left_alone() {
        let folder = folder("remix");
        let path = saved(&folder, r#"<Warp time="12.0" contentTime="6.0"/>"#);
        let mut session = Session::open(&path).unwrap();
        assert_eq!(session.bpm, 120.0);
        let standings: Vec<_> = session.entries.iter().map(|entry| entry.standing.clone()).collect();
        assert_eq!(
            standings,
            [Standing::Mixed, Standing::Muted, Standing::Bounced, Standing::Mixed]
        );

        // The vocal plays from the second beat to the tenth, where its file is at that time,
        // and fades in over half a beat.
        let voice = &session.sounds[0].1;
        let file = tone(330.0, 6.0, 0.3);
        let (start, faded, end) = (RATE as usize, RATE as usize * 5 / 4, RATE as usize * 5);
        assert!(voice.channels[0][..start].iter().all(|&sample| sample == 0.0));
        assert!(voice.channels[0][end..].iter().all(|&sample| sample == 0.0));
        for at in (faded..end).step_by(97) {
            assert!((voice.channels[0][at] - file.channels[0][at]).abs() < 1e-6, "at {at}");
        }
        let half = start + (faded - start) / 2;
        let peak = |sound: &[f32]| sound.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
        let ratio = peak(&voice.channels[0][half - 200..half + 200]) / peak(&file.channels[0][half - 200..half + 200]);
        assert!((ratio - 0.5).abs() < 0.05, "half-way up the fade: {ratio}");
        // Both stems run for the whole song.
        assert_eq!(session.sounds[1].1.frames(), RATE as usize * 6);
        assert_eq!(voice.frames(), RATE as usize * 6);

        session.write_stems(&folder.join("stems")).unwrap();
        let sources: Vec<Source> = session
            .entries
            .iter()
            .filter_map(|entry| {
                Some(Source {
                    name: entry.name.clone(),
                    path: entry.stem.clone()?,
                    role: if entry.name == "Voix" { Role::Lead } else { Role::Keys },
                    near: false,
                    pan: None,
                    joins: entry.joins.clone(),
                })
            })
            .collect();
        assert_eq!(sources.len(), 2);
        let mix = mix::mix(&sources, &Options::default()).unwrap();
        let out = folder.join("out.dawproject");
        session.write(&mix, 120.0, &out, &[]).unwrap();
        // A project that is there is never written over.
        assert!(session.write(&mix, 120.0, &out, &[]).is_err());
        assert!(session.write(&mix, 120.0, &path, &[]).is_err());

        let archive = Archive::open(&out).unwrap();
        let root = xml::parse(&String::from_utf8(archive.read("project.xml").unwrap()).unwrap()).unwrap();
        let track = |name: &str| {
            let mut found = None;
            root.walk(&mut |element| {
                if element.name == "Track" && element.attr("name") == Some(name) {
                    found = Some(element);
                }
            });
            found.unwrap().child("Channel").unwrap()
        };
        let value = |channel: &Element, name: &str| channel.child(name).unwrap().attr("value").unwrap().to_string();
        // The muted take: as it was, with its plugin and its state.
        let old = track("Old take");
        assert_eq!(value(old, "Mute"), "true");
        assert_eq!(value(old, "Volume"), "0.700000");
        assert_eq!(
            old.child("Devices").unwrap().children[0].attr("deviceName"),
            Some("Old")
        );
        assert_eq!(archive.read("plugins/old.clap-preset").unwrap(), b"old");
        assert!(archive.holds("audio/old.wav"));
        // The piano in notes gives way to its bounce.
        assert_eq!(value(track("Piano"), "Mute"), "true");
        assert_eq!(value(track("^Piano"), "Mute"), "false");
        // The vocal: its old plugin and its old automation are gone, its fader and pan are new,
        // and its lane plays the flat file and rides the same fader.
        let voice = track("Voix");
        assert_eq!(value(voice, "Mute"), "false");
        assert_eq!(value(voice, "Pan"), "0.500000");
        assert_ne!(value(voice, "Volume"), "0.100000");
        let text = root.document();
        assert!(!text.contains("plugins/voice.clap-preset") && !archive.holds("plugins/voice.clap-preset"));
        assert!(!text.contains("audio/voice.wav") && !archive.holds("audio/voice.wav"));
        assert!(!text.contains(r#"value="0.3""#));
        assert!(archive.holds("audio/regie/01 Voix.wav") && archive.holds("audio/regie/02 _Piano.wav"));
        let mut targets = Vec::new();
        root.walk(&mut |element| {
            if element.name == "Target" {
                targets.push(element.attr("parameter").unwrap_or_default());
            }
        });
        // The muted take keeps the automation of its fader, but not the one that would have
        // switched its mute off as soon as the song played.
        assert!(targets.contains(&"id7") && targets.contains(&"id16"), "{targets:?}");
        assert!(!targets.contains(&"id14"), "{targets:?}");
        assert!(
            targets.iter().all(|target| matches!(*target, "id7" | "id34" | "id16")),
            "{targets:?}"
        );
        // The master keeps its device, switched off.
        let bus = &track("Master").child("Devices").unwrap().children[0];
        assert_eq!(bus.child("Enabled").unwrap().attr("value"), Some("false"));
        assert_eq!(archive.read("plugins/bus.clap-preset").unwrap(), b"bus");
        // No identifier is given twice.
        let mut ids = Vec::new();
        root.walk(&mut |element| ids.extend(element.attr("id")));
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);

        // What was written reads back, with the same sound on the vocal.
        let again = Session::open(&out).unwrap();
        let standings: Vec<_> = again.entries.iter().map(|entry| entry.standing.clone()).collect();
        assert_eq!(
            standings,
            [Standing::Mixed, Standing::Muted, Standing::Muted, Standing::Mixed]
        );
        let flat = wav::read(session.entries[0].stem.as_ref().unwrap()).unwrap();
        for at in (0..flat.frames()).step_by(101) {
            assert!((again.sounds[0].1.channels[0][at] - flat.channels[0][at]).abs() < 1e-6);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sound_the_host_stretches_is_left_alone_and_said_to_be() {
        let folder = folder("stretched");
        // Twelve beats for five seconds of sound at 120 BPM: stretched by a fifth.
        let path = saved(&folder, r#"<Warp time="12.0" contentTime="5.0"/>"#);
        let session = Session::open(&path).unwrap();
        assert_eq!(session.entries[0].standing, Standing::Unread(Why::Stretched));
        assert_eq!(session.sounds.len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_sound_on_one_side_only_is_put_on_both() {
        let voice = tone(330.0, 1.0, 0.3).channels.remove(0);
        let quiet: Vec<f32> = voice.iter().map(|x| x * 0.001).collect();
        let pair = |left: &[f32], right: &[f32]| Audio {
            channels: vec![left.to_vec(), right.to_vec()],
            rate: RATE,
        };
        let both = [voice.clone(), voice.clone()];
        assert_eq!(both_sides(pair(&quiet, &voice)).channels, both);
        assert_eq!(both_sides(pair(&voice, &quiet)).channels, both);
        assert_eq!(both_sides(tone(330.0, 1.0, 0.3)).channels, both);
        // Two sides that both play are left as they are.
        let half: Vec<f32> = voice.iter().map(|x| x * 0.5).collect();
        assert_eq!(both_sides(pair(&voice, &half)).channels, [voice.clone(), half]);
    }

    #[test]
    fn what_is_not_a_project_is_refused() {
        let folder = folder("refused");
        let path = folder.join("not.dawproject");
        std::fs::write(&path, b"RIFF").unwrap();
        assert!(matches!(Session::open(&path), Err(Error::File(_))));
        let mut zip = Zip::new(BufWriter::new(File::create(&path).unwrap()));
        zip.add("project.xml", &b"<Song/>"[..]).unwrap();
        zip.finish().unwrap();
        assert!(matches!(Session::open(&path), Err(Error::Project(_))));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
