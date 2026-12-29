//! Writing the mix as a DAWproject file (version 1.0 of the format): a ZIP archive holding
//! `project.xml`, `metadata.xml` and the sound.
//!
//! The arrangement is in beats, as a host writes it, and the sound is marked as played as it is,
//! unstretched: the tempo only places the clips and the automation, so the project must stay at
//! the tempo it was written at.
//!
//! The layout follows the example project of the specification (saved by Bitwig Studio 5.0) and
//! what the Reaper converter of J. Moßgraber writes for it: a lane per track, holding its clips
//! and the points of its automation, which aim at the volume of the track by its identifier.

use crate::zip::Zip;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

/// A band of the equaliser of a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    HighPass {
        frequency: f64,
    },
    Bell {
        frequency: f64,
        q: f64,
        gain_db: f64,
    },
    /// A shelf above `frequency` (`high`) or below it.
    Shelf {
        frequency: f64,
        gain_db: f64,
        high: bool,
    },
}

/// Q of the high-pass filters: no bump at the corner.
pub const HIGH_PASS_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// One track of the project, with everything decided for it.
#[derive(Clone, Debug)]
pub struct Track {
    pub name: String,
    pub colour: &'static str,
    /// The file the sound is read from.
    pub source: PathBuf,
    /// The file that is played in its place, if the sound was written again on the way.
    pub sound: Option<PathBuf>,
    pub channels: usize,
    pub rate: u32,
    pub seconds: f64,
    /// Fader, in decibels.
    pub volume_db: f64,
    /// −1 (left) to 1 (right).
    pub pan: f64,
    pub bands: Vec<Band>,
    /// Moves of the fader around `volume_db`: seconds and decibels, joined by straight lines.
    pub ride: Vec<(f64, f64)>,
    /// The pieces the file is played in, if it was cut; none for the whole file, played from the
    /// start.
    pub pieces: Vec<Piece>,
    /// The plugins of the track, before its equaliser, in the order the sound goes through them.
    pub plugins: Vec<Plugin>,
}

impl Track {
    /// The file the project plays for this track.
    pub fn played(&self) -> &Path {
        self.sound.as_deref().unwrap_or(&self.source)
    }
}

/// A stretch of the file of a track, placed on the timeline. All in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Where it plays.
    pub at: f64,
    /// Where it starts in the file.
    pub from: f64,
    pub length: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

/// A CLAP plugin and its state.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    /// Its identifier, as the plugin gives it to the host.
    pub id: String,
    pub name: String,
    /// Its state, as a `.clap-preset` file.
    pub preset: Vec<u8>,
    /// A control of the plugin that moves along the song, if one does.
    pub moves: Option<Moves>,
}

/// A control of a plugin automated: which, by the name the plugin knows it under, what the
/// host shows, and where it goes: seconds and value, from 0 to 1, joined by straight lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves {
    pub param: String,
    pub name: String,
    pub value: f64,
    pub points: Vec<(f64, f64)>,
}

/// The number a plugin built on NIH-plug gives the host for the control it calls `id`.
pub fn clap_param(id: &str) -> u32 {
    id.bytes()
        .fold(0u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(byte as u32))
        & !(1 << 31)
}

/// The identifier, in the project, of the automated control of the plugin `number` of a track.
fn handle(track: &Track, number: usize) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    track.source.hash(&mut hasher);
    format!("regie-{:016x}-{number}", hasher.finish())
}

/// Where the states of the plugins go in the archive, track by track.
pub fn preset_names(tracks: &[Track]) -> Vec<Vec<String>> {
    let mut number = 0;
    tracks
        .iter()
        .map(|track| {
            track
                .plugins
                .iter()
                .map(|plugin| {
                    number += 1;
                    format!("plugins/{number:02}-{}.clap-preset", plugin.name.to_lowercase())
                })
                .collect()
        })
        .collect()
}

/// The fader of the format goes from silence to twice the level (+6 dB).
pub fn linear(db: f64) -> f64 {
    10f64.powf(db / 20.0).clamp(0.0, 2.0)
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Control characters have no place in XML 1.0, escaped or not.
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Names of the sounds inside the archive: the name of each file, kept to what every system
/// accepts, and numbered where two tracks would otherwise share one.
pub fn archive_names(tracks: &[Track]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for track in tracks {
        let stem = track
            .source
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let clean: String = stem
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let clean = if clean.trim().is_empty() {
            "audio".to_string()
        } else {
            clean.trim().to_string()
        };
        let taken = |name: &str| names.iter().any(|other| other.eq_ignore_ascii_case(name));
        let mut name = format!("audio/{clean}.wav");
        let mut number = 2;
        while taken(&name) {
            name = format!("audio/{clean} ({number}).wav");
            number += 1;
        }
        names.push(name);
    }
    names
}

/// Gives the identifiers of a project, each once.
pub struct Ids {
    prefix: &'static str,
    count: usize,
}

impl Ids {
    /// Identifiers that start with `prefix`, which keeps them apart from those of another hand.
    pub fn new(prefix: &'static str) -> Self {
        Self { prefix, count: 0 }
    }

    // Not an iterator: it never ends.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> String {
        self.count += 1;
        format!("{}{}", self.prefix, self.count)
    }
}

/// Where the state of the plugin of the master goes in the archive.
pub const MASTER_PRESET: &str = "plugins/00-master.clap-preset";

/// A plugin, switched on, its state at `preset` in the archive.
pub fn plugin_xml(x: &mut String, plugin: &Plugin, preset: &str, ids: &mut Ids, handle: &str) {
    let _ = writeln!(
        x,
        r#"          <ClapPlugin deviceID="{}" deviceName="{name}" deviceRole="audioFX" loaded="true" id="{}" name="{name}">"#,
        escape(&plugin.id),
        ids.next(),
        name = escape(&plugin.name)
    );
    if let Some(moves) = &plugin.moves {
        let _ = writeln!(x, "            <Parameters>");
        let _ = writeln!(
            x,
            r#"              <RealParameter max="1.000000" min="0.000000" unit="normalized" value="{:.6}" id="{handle}" name="{}" parameterID="{}"/>"#,
            moves.value,
            escape(&moves.name),
            clap_param(&moves.param)
        );
        let _ = writeln!(x, "            </Parameters>");
    }
    let _ = writeln!(
        x,
        r#"            <Enabled value="true" id="{}" name="On/Off"/>"#,
        ids.next()
    );
    let _ = writeln!(x, r#"            <State path="{}"/>"#, escape(preset));
    let _ = writeln!(x, "          </ClapPlugin>");
}

/// The plugins and the equaliser of a track, as the `Devices` of its channel; nothing if it has
/// none. `presets` are the paths of the states of its plugins in the archive.
pub fn devices_xml(x: &mut String, track: &Track, presets: &[String], ids: &mut Ids) {
    if !track.bands.is_empty() || !track.plugins.is_empty() {
        let _ = writeln!(x, "        <Devices>");
    }
    for (number, (plugin, preset)) in track.plugins.iter().zip(presets).enumerate() {
        plugin_xml(x, plugin, preset, ids, &handle(track, number));
    }
    if !track.bands.is_empty() {
        let _ = writeln!(
            x,
            r#"          <Equalizer deviceName="EQ" deviceRole="audioFX" loaded="true" id="{}" name="EQ">"#,
            ids.next()
        );
        let _ = writeln!(
            x,
            r#"            <Enabled value="true" id="{}" name="On/Off"/>"#,
            ids.next()
        );
        for band in &track.bands {
            let (kind, frequency, q, gain) = match *band {
                Band::HighPass { frequency } => ("highPass", frequency, HIGH_PASS_Q, None),
                Band::Bell { frequency, q, gain_db } => ("bell", frequency, q, Some(gain_db)),
                Band::Shelf {
                    frequency,
                    gain_db,
                    high,
                } => (
                    if high { "highShelf" } else { "lowShelf" },
                    frequency,
                    HIGH_PASS_Q,
                    Some(gain_db),
                ),
            };
            let order = if gain.is_none() { r#" order="2""# } else { "" };
            let _ = writeln!(x, r#"            <Band type="{kind}"{order}>"#);
            let _ = writeln!(
                x,
                r#"              <Freq max="20000.000000" min="20.000000" unit="hertz" value="{frequency:.6}" id="{}" name="Freq"/>"#,
                ids.next()
            );
            if let Some(gain) = gain {
                let _ = writeln!(
                    x,
                    r#"              <Gain max="24.000000" min="-24.000000" unit="decibel" value="{gain:.6}" id="{}" name="Gain"/>"#,
                    ids.next()
                );
            }
            let _ = writeln!(
                x,
                r#"              <Q max="20.000000" min="0.100000" unit="linear" value="{q:.6}" id="{}" name="Q"/>"#,
                ids.next()
            );
            let _ = writeln!(
                x,
                r#"              <Enabled value="true" id="{}" name="Enabled"/>"#,
                ids.next()
            );
            let _ = writeln!(x, "            </Band>");
        }
        let _ = writeln!(x, "          </Equalizer>");
    }
    if !track.bands.is_empty() || !track.plugins.is_empty() {
        let _ = writeln!(x, "        </Devices>");
    }
}

/// What the lane of a track holds: its clip, cut in pieces if the track was, and the moves of
/// its fader, which aim at the parameter `volume`. `file` is where the sound is, in the archive
/// or, with `external`, on the disk.
pub fn lane_xml(x: &mut String, track: &Track, file: &str, external: bool, volume: &str, bpm: f64, ids: &mut Ids) {
    let beats = |seconds: f64| seconds * bpm / 60.0;
    let _ = writeln!(x, r#"        <Clips id="{}">"#, ids.next());
    let whole = [Piece {
        at: 0.0,
        from: 0.0,
        length: track.seconds,
        fade_in: 0.0,
        fade_out: 0.0,
    }];
    // Each piece is a clip of its own on the arrangement, so that the cuts are seen and can be
    // moved by hand. As Bitwig Studio writes a clip it has cut: the outer clip is the box on the
    // timeline, with where it starts in what it holds and its fades; the inner one is the whole
    // file, played as it is. All in beats, as the clip counts.
    let mut free = 0.0f64;
    for piece in if track.pieces.is_empty() {
        &whole[..]
    } else {
        &track.pieces[..]
    } {
        // Two clips cannot share a stretch of the timeline: a piece slid onto the one before
        // starts where that one ends.
        let late = (free - piece.at).max(0.0);
        let (at, from, length) = (piece.at + late, piece.from + late, piece.length - late);
        if length <= 0.0 {
            continue;
        }
        free = at + length;
        let _ = writeln!(
            x,
            r#"          <Clip time="{:.9}" duration="{:.9}" contentTimeUnit="beats" playStart="{:.9}" fadeTimeUnit="beats" fadeInTime="{:.9}" fadeOutTime="{:.9}" name="{}">"#,
            beats(at),
            beats(length),
            beats(from),
            beats(piece.fade_in.min(length / 2.0)),
            beats(piece.fade_out.min(length / 2.0)),
            escape(&track.name)
        );
        let _ = writeln!(x, r#"            <Clips id="{}">"#, ids.next());
        let _ = writeln!(
            x,
            r#"              <Clip time="0.000000000" duration="{:.9}" contentTimeUnit="beats" playStart="0.000000000">"#,
            beats(track.seconds)
        );
        // "raw": played as it is, neither stretched nor tuned to the tempo.
        let _ = writeln!(
            x,
            r#"                <Audio algorithm="raw" channels="{}" duration="{:.9}" sampleRate="{}" id="{}">"#,
            track.channels,
            track.seconds,
            track.rate,
            ids.next()
        );
        let external = if external { r#" external="true""# } else { "" };
        let _ = writeln!(x, r#"                  <File path="{}"{external}/>"#, escape(file));
        let _ = writeln!(x, "                </Audio>");
        let _ = writeln!(x, "              </Clip>");
        let _ = writeln!(x, "            </Clips>");
        let _ = writeln!(x, "          </Clip>");
    }
    let _ = writeln!(x, "        </Clips>");
    if !track.ride.is_empty() {
        let _ = writeln!(
            x,
            r#"        <Points timeUnit="beats" unit="linear" id="{}">"#,
            ids.next()
        );
        let _ = writeln!(x, r#"          <Target parameter="{}"/>"#, volume);
        for &(seconds, db) in &track.ride {
            let _ = writeln!(
                x,
                r#"          <RealPoint time="{:.6}" value="{:.6}" interpolation="linear"/>"#,
                beats(seconds),
                linear(track.volume_db + db)
            );
        }
        let _ = writeln!(x, "        </Points>");
    }
    for (number, plugin) in track.plugins.iter().enumerate() {
        let Some(moves) = &plugin.moves else { continue };
        let _ = writeln!(
            x,
            r#"        <Points timeUnit="beats" unit="normalized" id="{}">"#,
            ids.next()
        );
        let _ = writeln!(x, r#"          <Target parameter="{}"/>"#, handle(track, number));
        for &(seconds, value) in &moves.points {
            let _ = writeln!(
                x,
                r#"          <RealPoint time="{:.6}" value="{:.6}" interpolation="linear"/>"#,
                beats(seconds),
                value
            );
        }
        let _ = writeln!(x, "        </Points>");
    }
}

/// The `project.xml` of these tracks. With `linked`, the sound stays where it is and the project
/// points at it; otherwise it is expected in the archive under [`archive_names`].
pub fn project_xml(tracks: &[Track], bpm: f64, linked: bool, master: Option<&Plugin>) -> String {
    let mut ids = Ids::new("id");
    let names = archive_names(tracks);
    let presets = preset_names(tracks);
    let mut x = String::new();
    // Writing to a string cannot fail.
    let _ = writeln!(x, r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    let _ = writeln!(x, r#"<Project version="1.0">"#);
    let _ = writeln!(
        x,
        r#"  <Application name="Régie" version="{}"/>"#,
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(x, "  <Transport>");
    let _ = writeln!(
        x,
        r#"    <Tempo max="666.000000" min="20.000000" unit="bpm" value="{bpm:.6}" id="{}" name="Tempo"/>"#,
        ids.next()
    );
    let _ = writeln!(
        x,
        r#"    <TimeSignature denominator="4" numerator="4" id="{}"/>"#,
        ids.next()
    );
    let _ = writeln!(x, "  </Transport>");
    let _ = writeln!(x, "  <Structure>");

    let master_track = ids.next();
    let master_channel = ids.next();
    let mut volumes = Vec::new();
    let mut track_ids = Vec::new();
    for (track, presets) in tracks.iter().zip(&presets) {
        let track_id = ids.next();
        let _ = writeln!(
            x,
            r#"    <Track contentType="audio" loaded="true" id="{track_id}" name="{}" color="{}">"#,
            escape(&track.name),
            track.colour
        );
        let _ = writeln!(
            x,
            r#"      <Channel audioChannels="2" destination="{master_channel}" role="regular" solo="false" id="{}">"#,
            ids.next()
        );
        devices_xml(&mut x, track, presets, &mut ids);
        let _ = writeln!(x, r#"        <Mute value="false" id="{}" name="Mute"/>"#, ids.next());
        let _ = writeln!(
            x,
            r#"        <Pan max="1.000000" min="0.000000" unit="normalized" value="{:.6}" id="{}" name="Pan"/>"#,
            (0.5 + 0.5 * track.pan).clamp(0.0, 1.0),
            ids.next()
        );
        let volume = ids.next();
        let _ = writeln!(
            x,
            r#"        <Volume max="2.000000" min="0.000000" unit="linear" value="{:.6}" id="{volume}" name="Volume"/>"#,
            linear(track.volume_db)
        );
        let _ = writeln!(x, "      </Channel>");
        let _ = writeln!(x, "    </Track>");
        volumes.push(volume);
        track_ids.push(track_id);
    }
    let _ = writeln!(
        x,
        r#"    <Track contentType="audio notes" loaded="true" id="{master_track}" name="Master">"#
    );
    let _ = writeln!(
        x,
        r#"      <Channel audioChannels="2" role="master" solo="false" id="{master_channel}">"#
    );
    if let Some(plugin) = master {
        let _ = writeln!(x, "        <Devices>");
        plugin_xml(&mut x, plugin, MASTER_PRESET, &mut ids, "");
        let _ = writeln!(x, "        </Devices>");
    }
    let _ = writeln!(x, r#"        <Mute value="false" id="{}" name="Mute"/>"#, ids.next());
    let _ = writeln!(
        x,
        r#"        <Pan max="1.000000" min="0.000000" unit="normalized" value="0.500000" id="{}" name="Pan"/>"#,
        ids.next()
    );
    let _ = writeln!(
        x,
        r#"        <Volume max="2.000000" min="0.000000" unit="linear" value="1.000000" id="{}" name="Volume"/>"#,
        ids.next()
    );
    let _ = writeln!(x, "      </Channel>");
    let _ = writeln!(x, "    </Track>");
    let _ = writeln!(x, "  </Structure>");

    let _ = writeln!(x, r#"  <Arrangement id="{}">"#, ids.next());
    let _ = writeln!(x, r#"    <Lanes timeUnit="beats" id="{}">"#, ids.next());
    for (index, track) in tracks.iter().enumerate() {
        let _ = writeln!(x, r#"      <Lanes track="{}" id="{}">"#, track_ids[index], ids.next());
        let file = if linked {
            track.played().to_string_lossy().into_owned()
        } else {
            names[index].clone()
        };
        lane_xml(&mut x, track, &file, linked, &volumes[index], bpm, &mut ids);
        let _ = writeln!(x, "      </Lanes>");
    }
    let _ = writeln!(x, r#"      <Lanes track="{master_track}" id="{}">"#, ids.next());
    let _ = writeln!(x, r#"        <Clips id="{}"/>"#, ids.next());
    let _ = writeln!(x, "      </Lanes>");
    let _ = writeln!(x, "    </Lanes>");
    let _ = writeln!(x, "  </Arrangement>");
    let _ = writeln!(x, "  <Scenes/>");
    let _ = writeln!(x, "</Project>");
    x
}

pub fn metadata_xml(title: &str, comment: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<MetaData>\n  <Title>{}</Title>\n  <Comment>{}</Comment>\n</MetaData>\n",
        escape(title),
        escape(comment)
    )
}

/// Writes the project file. Unless `linked`, the sound of every track is copied into it as it is.
#[allow(clippy::too_many_arguments)]
pub fn write(
    path: &Path,
    tracks: &[Track],
    bpm: f64,
    linked: bool,
    title: &str,
    comment: &str,
    master: Option<&Plugin>,
) -> io::Result<()> {
    let mut zip = Zip::new(BufWriter::new(File::create(path)?));
    zip.add("project.xml", project_xml(tracks, bpm, linked, master).as_bytes())?;
    if let Some(plugin) = master {
        zip.add(MASTER_PRESET, plugin.preset.as_slice())?;
    }
    zip.add("metadata.xml", metadata_xml(title, comment).as_bytes())?;
    if !linked {
        for (track, name) in tracks.iter().zip(archive_names(tracks)) {
            zip.add(&name, File::open(track.played())?)?;
        }
    }
    for (track, names) in tracks.iter().zip(preset_names(tracks)) {
        for (plugin, name) in track.plugins.iter().zip(names) {
            zip.add(&name, plugin.preset.as_slice())?;
        }
    }
    zip.finish().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str) -> Track {
        Track {
            name: name.to_string(),
            colour: "#9a9a9a",
            source: PathBuf::from(format!("/stems/{name}.wav")),
            sound: None,
            channels: 1,
            rate: 48_000,
            seconds: 30.0,
            volume_db: -6.0,
            pan: -0.5,
            bands: vec![
                Band::HighPass { frequency: 80.0 },
                Band::Bell {
                    frequency: 2_500.0,
                    q: 1.4,
                    gain_db: -2.0,
                },
            ],
            ride: vec![(0.0, 0.0), (10.0, 1.5), (20.0, -1.0)],
            pieces: Vec::new(),
            plugins: Vec::new(),
        }
    }

    #[test]
    fn the_fader_the_pan_and_the_filters_are_written_in_the_units_of_the_format() {
        let xml = project_xml(&[track("Voix")], 120.0, false, None);
        // −6 dB is half the level, and half way to the left is a quarter of the way across.
        assert!(xml.contains(r#"unit="linear" value="0.501187""#), "{xml}");
        assert!(xml.contains(r#"unit="normalized" value="0.250000""#));
        assert!(xml.contains(r#"<Band type="highPass" order="2">"#));
        assert!(xml.contains(r#"unit="hertz" value="80.000000""#));
        assert!(xml.contains(r#"unit="decibel" value="-2.000000""#));
        assert!(xml.contains(r#"<File path="audio/Voix.wav"/>"#));
    }

    #[test]
    fn the_automation_is_in_beats_and_aims_at_the_fader_of_its_track() {
        let xml = project_xml(&[track("a"), track("b")], 90.0, false, None);
        // Ten seconds at 90 beats a minute are fifteen beats; +1.5 dB on −6 dB.
        let point = format!(
            r#"<RealPoint time="15.000000" value="{:.6}" interpolation="linear"/>"#,
            linear(-4.5)
        );
        assert_eq!(xml.matches(&point).count(), 2, "{xml}");
        // Each lane of points names the volume of its own track.
        for target in xml.split("<Target parameter=\"").skip(1) {
            let id = &target[..target.find('"').unwrap()];
            let declared = format!(r#"id="{id}" name="Volume""#);
            assert_eq!(xml.matches(&declared).count(), 1, "{id}");
        }
        // The clip lasts 45 beats, and plays 30 seconds of sound.
        assert_eq!(
            xml.matches(r#"<Clip time="0.0" duration="45.000000000" contentTimeUnit="beats" playStart="0.0""#)
                .count()
                + xml
                    .matches(r#"<Clip time="0.000000000" duration="45.000000000" contentTimeUnit="beats" playStart="0.000000000""#)
                    .count(),
            4
        );
        assert!(xml.contains(r#"<Audio algorithm="raw" channels="1" duration="30.000000000" sampleRate="48000""#));
    }

    #[test]
    fn every_identifier_is_declared_once() {
        let xml = project_xml(&[track("a"), track("b"), track("c")], 120.0, true, None);
        let mut ids: Vec<&str> = xml
            .split(" id=\"")
            .skip(1)
            .map(|rest| &rest[..rest.find('"').unwrap()])
            .collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }

    #[test]
    fn names_cannot_break_the_file() {
        let mut odd = track("a");
        odd.name = "Rock & <Roll> \"live\"".to_string();
        odd.source = PathBuf::from("/stems/R&B <1>.wav");
        let xml = project_xml(&[odd.clone()], 120.0, true, None);
        assert!(xml.contains("Rock &amp; &lt;Roll&gt; &quot;live&quot;"));
        assert!(xml.contains(r#"path="/stems/R&amp;B &lt;1&gt;.wav" external="true""#));
        // Two files of the same name in two folders do not land on each other in the archive.
        let mut twin = odd.clone();
        twin.source = PathBuf::from("/other/r&b <1>.wav");
        assert_eq!(
            archive_names(&[odd, twin]),
            ["audio/R_B _1_.wav", "audio/r_b _1_ (2).wav"]
        );
    }

    #[test]
    fn a_control_that_moves_is_declared_in_its_plugin_and_drawn_in_the_lane_of_the_track() {
        // The number NIH-plug gives the host for the control it calls "mix".
        assert_eq!(clap_param("mix"), 108_124);
        let mut sung = track("Voix");
        sung.plugins = vec![Plugin {
            id: "org.example.plate".to_string(),
            name: "Plate".to_string(),
            preset: b"clap".to_vec(),
            moves: Some(Moves {
                param: "mix".to_string(),
                name: "Mix".to_string(),
                value: 0.15,
                points: vec![(0.0, 0.075), (2.0, 0.15)],
            }),
        }];
        let xml = project_xml(&[track("Basse"), sung], 120.0, false, None);
        let declared = xml.split(r#"parameterID="108124""#).next().unwrap();
        let handle = declared.rsplit(r#" id=""#).next().unwrap().split('"').next().unwrap();
        assert!(handle.starts_with("regie-"), "{handle}");
        let lane = xml
            .split(&format!(r#"<Target parameter="{handle}"/>"#))
            .nth(1)
            .expect("a lane");
        // At 120, two seconds are four beats.
        assert!(
            lane.starts_with("\n          <RealPoint time=\"0.000000\" value=\"0.075000\""),
            "{lane}"
        );
        assert!(lane.contains(r#"<RealPoint time="4.000000" value="0.150000""#));
        assert_eq!(xml.matches("<Parameters>").count(), 1);
    }

    #[test]
    fn a_plugin_on_the_master_is_written_in_its_channel() {
        let tape = Plugin {
            id: "x.tape".into(),
            name: "Tape".into(),
            preset: b"clap".to_vec(),
            moves: None,
        };
        let xml = project_xml(&[track("a")], 120.0, false, Some(&tape));
        let master = xml.split(r#"role="master""#).nth(1).unwrap();
        assert!(master.contains(r#"deviceID="x.tape""#) && master.contains(MASTER_PRESET));
        assert!(!project_xml(&[track("a")], 120.0, false, None).contains("x.tape"));
    }

    #[test]
    fn a_cut_track_is_written_piece_by_piece_and_its_plugins_before_its_equaliser() {
        let mut cut = track("Voix");
        cut.pieces = vec![
            Piece {
                at: 0.0,
                from: 0.0,
                length: 1.0,
                fade_in: 0.0,
                fade_out: 0.005,
            },
            Piece {
                at: 1.03,
                from: 1.0,
                length: 29.0,
                fade_in: 0.005,
                fade_out: 0.0,
            },
        ];
        cut.plugins = vec![Plugin {
            id: "org.example.squeeze".to_string(),
            name: "Squeeze".to_string(),
            preset: b"clap".to_vec(),
            moves: None,
        }];
        let xml = project_xml(&[track("Basse"), cut], 120.0, false, None);
        // At 120, a second is two beats: the second piece plays 60 ms late, from where it was cut.
        assert!(xml.contains(r#"<Clip time="2.060000000" duration="58.000000000" contentTimeUnit="beats" playStart="2.000000000" fadeTimeUnit="beats" fadeInTime="0.010000000" fadeOutTime="0.000000000" name="Voix">"#), "{xml}");
        // Each piece is a clip on the arrangement that holds the whole file.
        assert_eq!(xml.matches(r#"name="Voix">"#).count(), 2);
        assert_eq!(
            xml.matches("<Audio ").count(),
            3,
            "one clip for the bass, two for the voice"
        );
        let (plugin, equaliser) = (xml.find("<ClapPlugin ").unwrap(), xml.rfind("<Equalizer ").unwrap());
        assert!(plugin < equaliser && xml[..plugin].matches("<Equalizer ").count() == 1);
        assert!(xml.contains(
            r#"<ClapPlugin deviceID="org.example.squeeze" deviceName="Squeeze" deviceRole="audioFX" loaded="true""#
        ));
        assert!(xml.contains(r#"<State path="plugins/01-squeeze.clap-preset"/>"#));
    }
}
