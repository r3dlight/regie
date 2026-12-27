//! Writing what a mix gives: the project, the two files to compare, and the report.

use crate::dawproject;
use crate::mix::Mix;
use crate::report::{self, Lang};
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
    let io = |path: &Path, error: std::io::Error| format!("{} : {error}", path.display());
    std::fs::create_dir_all(folder).map_err(|error| io(folder, error))?;
    let tracks: Vec<dawproject::Track> = mix
        .tracks
        .iter()
        .filter(|track| track.loudness.is_some())
        .map(|track| dawproject::Track {
            name: track.name.clone(),
            colour: track.role.colour(),
            source: track.path.clone(),
            channels: track.channels,
            rate: track.rate,
            seconds: track.seconds,
            volume_db: track.volume_db,
            pan: track.pan,
            bands: track.bands.clone(),
            ride: track.ride.clone(),
        })
        .collect();
    let project = folder.join(format!("{title}.dawproject"));
    let comment = lang.pick(
        "Mix proposé par Régie. Le rapport est à côté du projet.",
        "Mix proposed by Régie. The report is beside the project.",
    );
    dawproject::write(&project, &tracks, bpm, linked, title, comment).map_err(|error| io(&project, error))?;
    let (after, before) = (folder.join(lang.after()), folder.join(lang.before()));
    wav::write(&after, &mix.after).map_err(|error| io(&after, error))?;
    wav::write(&before, &mix.before).map_err(|error| io(&before, error))?;
    let report = folder.join(lang.report());
    std::fs::write(&report, report::text(lang, mix, bpm)).map_err(|error| io(&report, error))?;
    Ok(vec![project, after, before, report])
}
