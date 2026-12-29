//! Writing what a mix gives: the project, the two files to compare, and the report.

use crate::chain::Summary;
use crate::dawproject;
use crate::mix::Mix;
use crate::report::{self, Lang};
use crate::stretch;
use crate::wav;
use std::path::{Path, PathBuf};

/// The name of a song from the folder its stems are in.
pub fn title(first_stem: &Path) -> String {
    first_stem
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "mix".to_string())
}

/// Where the files go when nothing else is asked: a folder `regie` beside the stems.
pub fn default_folder(first_stem: &Path) -> PathBuf {
    first_stem
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join("regie")
}

/// Writes into `folder` the sound of the instruments that were brought back to the grid, as the
/// project plays it, and returns for each the file it was read from and the one written.
/// Nothing is written, and the folder is not made, if none was.
pub fn timed(mix: &Mix, folder: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut written: Vec<(PathBuf, PathBuf)> = Vec::new();
    for track in &mix.tracks {
        let Some(map) = track.timed.as_ref().filter(|_| track.loudness.is_some()) else {
            continue;
        };
        std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
        let stem = track
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut path = folder.join(format!("{stem}.wav"));
        let mut number = 2;
        while written.iter().any(|(_, other)| *other == path) {
            path = folder.join(format!("{stem} ({number}).wav"));
            number += 1;
        }
        let mut audio = wav::read(&track.path).map_err(|error| format!("{} : {error:?}", track.path.display()))?;
        audio.channels = stretch::render(&audio.channels, audio.rate, map);
        wav::write(&path, &audio).map_err(|error| failed(&path, error))?;
        written.push((track.path.clone(), path));
    }
    Ok(written)
}

/// The tracks of a mix as the project file takes them. Silent tracks are left out. `timed` is
/// what [`timed`] wrote: those files are played in place of the ones they were read from.
pub fn project_tracks(mix: &Mix, timed: &[(PathBuf, PathBuf)]) -> Vec<dawproject::Track> {
    mix.tracks
        .iter()
        .filter(|track| track.loudness.is_some())
        .map(|track| dawproject::Track {
            name: track.name.clone(),
            colour: track.role.colour(),
            source: track.path.clone(),
            sound: timed
                .iter()
                .find(|(source, _)| *source == track.path)
                .map(|(_, written)| written.clone()),
            channels: track.channels,
            rate: track.rate,
            seconds: track.seconds,
            volume_db: track.volume_db,
            pan: track.pan,
            bands: track.bands.clone(),
            ride: track.ride.clone(),
            pieces: track
                .aligned
                .iter()
                .filter(|aligned| aligned.moved())
                .flat_map(|aligned| {
                    let seconds = |samples: f64| samples / track.rate as f64;
                    let (first, last) = (0, aligned.pieces.len() - 1);
                    aligned.pieces.iter().enumerate().map(move |(index, piece)| {
                        let fade = seconds(aligned.fade.min((piece.to - piece.from) / 4) as f64);
                        dawproject::Piece {
                            at: seconds((piece.from as i64 + piece.shift) as f64),
                            from: seconds(piece.from as f64),
                            length: seconds((piece.to - piece.from) as f64),
                            fade_in: if index == first { 0.0 } else { fade },
                            fade_out: if index == last { 0.0 } else { fade },
                        }
                    })
                })
                .collect(),
            plugins: track
                .devices
                .iter()
                .map(|device| dawproject::Plugin {
                    id: device.id.to_string(),
                    name: device.name.to_string(),
                    preset: device.preset.clone(),
                    moves: match &device.summary {
                        Summary::Reverbed { mix, moves, .. } if !moves.is_empty() => Some(dawproject::Moves {
                            param: "mix".to_string(),
                            name: "Mix".to_string(),
                            value: *mix,
                            points: moves.clone(),
                        }),
                        _ => None,
                    },
                })
                .collect(),
        })
        .collect()
}

/// What the mix has on its master, as the project carries it.
pub fn master_plugin(mix: &Mix) -> Option<dawproject::Plugin> {
    mix.master.as_ref().map(|device| dawproject::Plugin {
        id: device.id.to_string(),
        name: device.name.to_string(),
        preset: device.preset.clone(),
        moves: None,
    })
}

fn failed(path: &Path, error: std::io::Error) -> String {
    format!("{} : {error}", path.display())
}

/// Writes `after.wav`, `before.wav` and the report, followed by `notes`, into `folder`, and
/// returns their paths in that order.
pub fn write_beside(mix: &Mix, folder: &Path, bpm: f64, lang: Lang, notes: &str) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    let (after, before) = (folder.join(lang.after()), folder.join(lang.before()));
    wav::write(&after, &mix.after).map_err(|error| failed(&after, error))?;
    wav::write(&before, &mix.before).map_err(|error| failed(&before, error))?;
    let report = folder.join(lang.report());
    std::fs::write(&report, report::text(lang, mix, bpm) + notes).map_err(|error| failed(&report, error))?;
    Ok(vec![after, before, report])
}

/// Writes the project, `after.wav`, `before.wav` and the report into `folder`, and returns their
/// paths in that order. An error names the file it happened on.
pub fn write(
    mix: &Mix,
    folder: &Path,
    title: &str,
    bpm: f64,
    linked: bool,
    lang: Lang,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    let tracks = project_tracks(mix, &timed(mix, &folder.join(lang.timed()))?);
    let project = folder.join(format!("{title}.dawproject"));
    let comment = lang.pick(
        "Mix proposé par Régie. Le rapport est à côté du projet.",
        "Mix proposed by Régie. The report is beside the project.",
    );
    let master = master_plugin(mix);
    dawproject::write(&project, &tracks, bpm, linked, title, comment, master.as_ref())
        .map_err(|error| failed(&project, error))?;
    let mut written = vec![project];
    written.extend(write_beside(mix, folder, bpm, lang, "")?);
    Ok(written)
}
