//! What the tool says: the table of what was decided for each track, and the figures of the mix
//! before and after, in French or in English.

use crate::dawproject::Band;
use crate::mix::{Figures, Mix, Remark, Track};
use crate::roles::Role;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    /// The language of the session: French if the system says so, English otherwise.
    pub fn of_system() -> Lang {
        let named = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()));
        if named.is_some_and(|value| value.to_lowercase().starts_with("fr")) {
            Lang::Fr
        } else {
            Lang::En
        }
    }

    pub fn pick(self, fr: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Fr => fr,
            Lang::En => en,
        }
    }

    pub fn role(self, role: Role) -> &'static str {
        match role {
            Role::Lead => self.pick("voix", "lead vocal"),
            Role::Backing => self.pick("chœurs", "backing"),
            Role::Kick => self.pick("grosse caisse", "kick"),
            Role::Snare => self.pick("caisse claire", "snare"),
            Role::Drums => self.pick("batterie", "drums"),
            Role::Bass => self.pick("basse", "bass"),
            Role::Guitar => self.pick("guitare", "guitar"),
            Role::Keys => self.pick("claviers", "keys"),
            Role::Other => self.pick("autre", "other"),
        }
    }

    /// Names of the files written beside the project.
    pub fn before(self) -> &'static str {
        self.pick("avant.wav", "before.wav")
    }

    pub fn after(self) -> &'static str {
        self.pick("apres.wav", "after.wav")
    }

    pub fn report(self) -> &'static str {
        self.pick("rapport.txt", "report.txt")
    }

    /// A number the way the language writes it.
    fn number(self, text: String) -> String {
        match self {
            Lang::Fr => text.replace('.', ",").replace('-', "−"),
            Lang::En => text.replace('-', "−"),
        }
    }

    fn signed(self, value: f64) -> String {
        self.number(format!("{:+.1}", (value * 10.0).round() / 10.0 + 0.0))
    }

    fn plain(self, value: f64) -> String {
        self.number(format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0))
    }
}

fn pan(lang: Lang, pan: f64) -> String {
    let percent = (pan.abs() * 100.0).round() as i32;
    match percent {
        0 => lang.pick("centre", "centre").to_string(),
        _ if pan < 0.0 => format!("{} {percent}", lang.pick("G", "L")),
        _ => format!("{} {percent}", lang.pick("D", "R")),
    }
}

fn hertz(frequency: f64) -> String {
    if frequency >= 1_000.0 {
        format!("{:.1} kHz", frequency / 1_000.0)
    } else {
        format!("{frequency:.0} Hz")
    }
}

fn row(lang: Lang, track: &Track) -> [String; 8] {
    let high_pass = track.bands.iter().find_map(|band| match band {
        Band::HighPass { frequency } => Some(hertz(*frequency)),
        Band::Bell { .. } => None,
    });
    let cuts: Vec<String> = track
        .bands
        .iter()
        .filter_map(|band| match band {
            Band::Bell { frequency, gain_db, .. } => {
                Some(format!("{} dB @ {}", lang.signed(*gain_db), hertz(*frequency)))
            }
            Band::HighPass { .. } => None,
        })
        .collect();
    let ride = if track.ride.is_empty() {
        "–".to_string()
    } else {
        let lowest = track.ride.iter().map(|point| point.1).fold(f64::INFINITY, f64::min);
        let highest = track.ride.iter().map(|point| point.1).fold(f64::NEG_INFINITY, f64::max);
        format!(
            "{} … {} dB ({} pts)",
            lang.signed(lowest),
            lang.signed(highest),
            track.ride.len()
        )
    };
    let dash = || "–".to_string();
    match track.loudness {
        None => [
            track.name.clone(),
            lang.role(track.role).to_string(),
            lang.pick("silence", "silent").to_string(),
            dash(),
            dash(),
            dash(),
            dash(),
            dash(),
        ],
        Some(loudness) => [
            track.name.clone(),
            lang.role(track.role).to_string(),
            lang.plain(loudness),
            format!("{} dB", lang.signed(track.volume_db)),
            pan(lang, track.pan),
            high_pass.unwrap_or_else(dash),
            if cuts.is_empty() { dash() } else { cuts.join(", ") },
            ride,
        ],
    }
}

fn table(lang: Lang, tracks: &[Track]) -> String {
    let head = [
        lang.pick("Piste", "Track"),
        lang.pick("Rôle", "Role"),
        "LUFS",
        "Fader",
        "Pan",
        lang.pick("Coupe-bas", "High-pass"),
        lang.pick("Coupes", "Cuts"),
        lang.pick("Suivi du fader", "Fader moves"),
    ]
    .map(str::to_string);
    let rows: Vec<[String; 8]> = std::iter::once(head)
        .chain(tracks.iter().map(|track| row(lang, track)))
        .collect();
    let widths: Vec<usize> = (0..8)
        .map(|column| rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0))
        .collect();
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        let line: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell}{}", " ".repeat(width - cell.chars().count())))
            .collect();
        let _ = writeln!(out, "{}", line.join("  ").trim_end());
        if index == 0 {
            let _ = writeln!(
                out,
                "{}",
                widths
                    .iter()
                    .map(|width| "─".repeat(*width))
                    .collect::<Vec<_>>()
                    .join("  ")
            );
        }
    }
    out
}

fn figures(lang: Lang, out: &mut String, was: &Figures, is: &Figures) {
    let label = |text: &str| format!("  {text:<44}");
    let _ = writeln!(
        out,
        "{}{:>12}{:>12}",
        label(""),
        lang.pick("avant", "before"),
        lang.pick("après", "after")
    );
    let mut line = |name: &str, was: String, is: String| {
        let _ = writeln!(out, "{}{was:>12}{is:>12}", label(name));
    };
    if let (Some(was), Some(is)) = (was.lead, is.lead) {
        line(
            lang.pick("Voix contre le reste (LU)", "Vocal against the rest (LU)"),
            lang.signed(was.0),
            lang.signed(is.0),
        );
        line(
            lang.pick(
                "… et ce dont elle s'en écarte (± LU)",
                "… and how far it wanders (± LU)",
            ),
            lang.plain(was.1),
            lang.plain(is.1),
        );
    }
    if let (Some(was), Some(is)) = (was.covered, is.covered) {
        line(
            lang.pick(
                "Piste qui couvre le plus la voix (dB)",
                "Track that covers the vocal most (dB)",
            ),
            lang.signed(was),
            lang.signed(is),
        );
    }
    line(
        lang.pick("Gauche contre droite (LU)", "Left against right (LU)"),
        lang.signed(was.left_over_right),
        lang.signed(is.left_over_right),
    );
    line(
        lang.pick("Volume du mix (LUFS)", "Loudness of the mix (LUFS)"),
        lang.plain(was.loudness),
        lang.plain(is.loudness),
    );
    line(
        lang.pick("Crête du mix (dBFS)", "Peak of the mix (dBFS)"),
        lang.plain(was.peak_db),
        lang.plain(is.peak_db),
    );
}

fn remarks(lang: Lang, out: &mut String, mix: &Mix) {
    let mut lines = Vec::new();
    for track in &mix.tracks {
        for remark in &track.remarks {
            let text = match remark {
                Remark::Silent => lang
                    .pick(
                        "ne contient que du silence : laissée hors du mix.",
                        "holds nothing but silence: left out of the mix.",
                    )
                    .to_string(),
                Remark::FullScale => lang
                    .pick(
                        "atteint le maximum numérique : elle a peut-être été écrêtée avant d'arriver ici.",
                        "reaches full scale: it may have been clipped before it got here.",
                    )
                    .to_string(),
                Remark::Guessed => format!(
                    "{} « {} » {}",
                    lang.pick("rôle", "role"),
                    lang.role(track.role),
                    lang.pick(
                        "deviné d'après le son, le nom ne dit rien. --role le corrige.",
                        "guessed from the sound, the name says nothing. --role sets it right."
                    )
                ),
                Remark::Shorter(seconds) => format!(
                    "{} {} s {}",
                    lang.pick("plus courte de", "shorter by"),
                    lang.plain(*seconds),
                    lang.pick(
                        "que la plus longue ; elle est placée au début.",
                        "than the longest; it is placed at the start."
                    )
                ),
                Remark::FaderAtTop => lang
                    .pick(
                        "son fader aurait dépassé +6 dB : tout le mix est baissé pour qu'il y tienne.",
                        "its fader would have gone over +6 dB: the whole mix is lowered so that it fits.",
                    )
                    .to_string(),
            };
            lines.push(format!("  {} : {text}", track.name));
        }
    }
    if !mix
        .tracks
        .iter()
        .any(|track| track.role == Role::Lead && track.loudness.is_some())
    {
        lines.push(
            lang.pick(
                "  Aucune piste de voix reconnue : pas de place faite à la voix ni de suivi. --role nom=voix en désigne une.",
                "  No lead vocal recognised: no room made for it and no fader moves. --role name=lead names one.",
            )
            .to_string(),
        );
    }
    if mix.raw_peak_db > 0.0 {
        lines.push(format!(
            "  {} {} dBFS.",
            lang.pick(
                "Les pistes additionnées telles quelles écrêtent : crête à",
                "The stems added as they are clip: peak at"
            ),
            lang.signed(mix.raw_peak_db)
        ));
    }
    if !lines.is_empty() {
        let _ = writeln!(out, "\n{}", lang.pick("Remarques", "Remarks"));
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
    }
}

/// The whole report.
pub fn text(lang: Lang, mix: &Mix, bpm: f64) -> String {
    let mut out = String::new();
    let minutes = (mix.seconds / 60.0).floor();
    let _ = writeln!(
        out,
        "{} {} · {} Hz · {}:{:02} · {} BPM\n",
        mix.tracks.len(),
        lang.pick("pistes", "tracks"),
        mix.rate,
        minutes,
        (mix.seconds - minutes * 60.0).floor(),
        lang.number(format!("{bpm}"))
    );
    out.push_str(&table(lang, &mix.tracks));
    let _ = writeln!(out, "\n{}", lang.pick("Le mix, mesuré", "The mix, measured"));
    figures(lang, &mut out, &mix.was, &mix.is);
    remarks(lang, &mut out, mix);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_the_way_each_language_does() {
        assert_eq!(Lang::Fr.signed(-2.5), "−2,5");
        assert_eq!(Lang::En.signed(-2.5), "−2.5");
        assert_eq!(Lang::Fr.signed(1.0), "+1,0");
        assert_eq!(Lang::En.plain(-0.04), "0.0");
        assert_eq!(pan(Lang::Fr, -0.6), "G 60");
        assert_eq!(pan(Lang::En, 0.35), "R 35");
        assert_eq!(pan(Lang::En, 0.0), "centre");
        assert_eq!(hertz(80.0), "80 Hz");
        assert_eq!(hertz(2_520.0), "2.5 kHz");
    }
}
