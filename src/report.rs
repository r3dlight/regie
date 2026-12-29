//! What the tool says: the table of what was decided for each track, and the figures of the mix
//! before and after, in French or in English.

use crate::chain::{Device, Reading, Style, Summary};
use crate::dawproject::Band;
use crate::mix::{Figures, Mix, MixError, Remark, Track};
use crate::roles::Role;
use crate::wav::WavError;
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

    /// The folder of the instruments written again, brought back to the grid.
    pub fn timed(self) -> &'static str {
        self.pick("recalées", "timed")
    }

    pub fn report(self) -> &'static str {
        self.pick("rapport.txt", "report.txt")
    }

    /// A number the way the language writes it.
    pub fn number(self, text: String) -> String {
        match self {
            Lang::Fr => text.replace('.', ",").replace('-', "−"),
            Lang::En => text.replace('-', "−"),
        }
    }

    pub fn signed(self, value: f64) -> String {
        self.number(format!("{:+.1}", (value * 10.0).round() / 10.0 + 0.0))
    }

    pub fn plain(self, value: f64) -> String {
        self.number(format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0))
    }
}

pub fn pan(lang: Lang, pan: f64) -> String {
    let percent = (pan.abs() * 100.0).round() as i32;
    match percent {
        0 => lang.pick("centre", "centre").to_string(),
        _ if pan < 0.0 => format!("{} {percent}", lang.pick("G", "L")),
        _ => format!("{} {percent}", lang.pick("D", "R")),
    }
}

pub fn hertz(frequency: f64) -> String {
    if frequency >= 1_000.0 {
        format!("{:.1} kHz", frequency / 1_000.0)
    } else {
        format!("{frequency:.0} Hz")
    }
}

/// A range of frequencies, rounded as it is said: "80 Hz – 5 kHz".
pub fn range(range: (f64, f64)) -> String {
    let said = |frequency: f64| {
        if frequency >= 1_000.0 {
            let kilo = frequency / 1_000.0;
            if kilo >= 10.0 || (kilo - kilo.round()).abs() < 0.05 {
                format!("{kilo:.0} kHz")
            } else {
                format!("{kilo:.1} kHz")
            }
        } else if frequency >= 100.0 {
            format!("{:.0} Hz", (frequency / 10.0).round() * 10.0)
        } else {
            format!("{:.0} Hz", (frequency / 5.0).round() * 5.0)
        }
    };
    format!("{} – {}", said(range.0), said(range.1))
}

fn row(lang: Lang, track: &Track) -> [String; 8] {
    let high_pass = track.bands.iter().find_map(|band| match band {
        Band::HighPass { frequency } => Some(hertz(*frequency)),
        Band::Bell { .. } | Band::Shelf { .. } => None,
    });
    let cuts: Vec<String> = track
        .bands
        .iter()
        .filter_map(|band| match band {
            Band::Bell { frequency, gain_db, .. } => {
                Some(format!("{} dB @ {}", lang.signed(*gain_db), hertz(*frequency)))
            }
            Band::Shelf {
                frequency,
                gain_db,
                high,
            } => Some(format!(
                "{} dB {} {}",
                lang.signed(*gain_db),
                if *high { ">" } else { "<" },
                hertz(*frequency)
            )),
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

/// What a remark on a track says.
pub fn remark(lang: Lang, track: &Track, remark: &Remark) -> String {
    match remark {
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
        Remark::KeptLow(share) => format!(
            "{} {:.0} % {}",
            lang.pick("gardée au centre :", "kept in the middle:"),
            share * 100.0,
            lang.pick(
                "de son énergie est sous 200 Hz, et sur un côté elle ferait pencher le grave. À placer vous-même si vous y tenez.",
                "of its energy is under 200 Hz, and to one side it would tilt the low end. Place it yourself if you want it there."
            )
        ),
        Remark::Leans(db) => format!(
            "{} {} dB {} {}",
            lang.pick("son fichier penche déjà de", "its file already leans by"),
            lang.plain(db.abs()),
            if *db < 0.0 {
                lang.pick("à gauche", "to the left")
            } else {
                lang.pick("à droite", "to the right")
            },
            lang.pick(
                ": son panoramique est laissé au centre, et les autres pistes en tiennent compte.",
                ": its pan is left in the middle, and the other tracks take it into account."
            )
        ),
        Remark::Near => format!(
            "{} « {} » {}",
            lang.pick("rôle", "role"),
            lang.role(track.role),
            lang.pick(
                "lu dans un mot du nom qui y ressemble à une lettre près.",
                "read from a word of the name that is one letter away."
            )
        ),
        Remark::Guessed => format!(
            "{} « {} » {}",
            lang.pick("rôle", "role"),
            lang.role(track.role),
            lang.pick(
                "deviné d'après le son, le nom ne dit rien.",
                "guessed from the sound, the name says nothing."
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
    }
}

/// What is odd about the mix as a whole.
pub fn warnings(lang: Lang, mix: &Mix) -> Vec<String> {
    let mut lines = Vec::new();
    if !mix
        .tracks
        .iter()
        .any(|track| track.role == Role::Lead && track.loudness.is_some())
    {
        lines.push(
            lang.pick(
                "Aucune piste de voix reconnue : pas de place faite à la voix ni de suivi du fader.",
                "No lead vocal recognised: no room made for it and no fader moves.",
            )
            .to_string(),
        );
    }
    if let Some(grid) = &mix.grid {
        match grid.fit {
            Some(fit) if !grid.trusted() => lines.push(format!(
                "{} ({:.0} %) : {}",
                lang.pick(
                    "Les pistes ne jouent pas sur une grille de ce tempo",
                    "The tracks do not play on a grid of this tempo"
                ),
                fit * 100.0,
                lang.pick(
                    "les voix n'ont pas été calées. Vérifiez le tempo.",
                    "the vocals were not put in time. Check the tempo."
                )
            )),
            Some(fit) => lines.push(
                format!(
                    "{} {:.0} %, {} {} ms.",
                    lang.pick(
                        "Grille du calage : lue sur les autres pistes, qui s'y tiennent à",
                        "Grid for the timing: read from the other tracks, which sit on it at"
                    ),
                    fit * 100.0,
                    lang.pick("décalée de", "offset by"),
                    lang.signed(grid.offset * 1000.0)
                ) + &match grid.drifts() {
                    // Said only where the players move against the click by more than is heard.
                    Some((least, most)) if most - least >= 2.0 * crate::align::IN_TIME => format!(
                        " {} {} {} {} ms.",
                        lang.pick(
                            "Elle suit ces pistes passage par passage : de",
                            "It follows those tracks passage by passage: from"
                        ),
                        lang.signed((grid.offset + least) * 1000.0),
                        lang.pick("à", "to"),
                        lang.signed((grid.offset + most) * 1000.0)
                    ),
                    _ => String::new(),
                },
            ),
            None => lines.push(
                lang.pick(
                    "Grille du calage : celle du tempo, faute d'autres pistes pour la vérifier.",
                    "Grid for the timing: that of the tempo, for want of other tracks to check it against.",
                )
                .to_string(),
            ),
        }
    }
    if mix.raw_peak_db > 0.0 {
        lines.push(format!(
            "{} {} dBFS.",
            lang.pick(
                "Les pistes additionnées telles quelles écrêtent : crête à",
                "The stems added as they are clip: peak at"
            ),
            lang.signed(mix.raw_peak_db)
        ));
    }
    lines
}

/// The name of a vocal style.
pub fn style(lang: Lang, style: Style) -> &'static str {
    match style {
        Style::Natural => lang.pick("naturel", "natural"),
        Style::Modern => lang.pick("moderne", "modern"),
        Style::Vintage => "vintage",
        Style::Intimate => lang.pick("intime", "intimate"),
        Style::Spoken => lang.pick("parlé, rap", "spoken, rap"),
    }
}

/// The major scale on a root (0 for C) and its relative minor, which holds the same notes.
pub fn scale(lang: Lang, root: u8) -> String {
    const FR: [&str; 12] = [
        "do", "do♯", "ré", "mi♭", "mi", "fa", "fa♯", "sol", "la♭", "la", "si♭", "si",
    ];
    const EN: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
    let (major, minor) = (root as usize % 12, (root as usize + 9) % 12);
    match lang {
        Lang::Fr => format!("{} majeur / {} mineur", FR[major], FR[minor]),
        Lang::En => format!("{} major / {} minor", EN[major], EN[minor]),
    }
}

/// The root of a major scale (0 for C) from a name of its tonic, in French or in English, with
/// `#` or `b`: `mi`, `E`, `fa#`, `Bb`. The key of a minor song is given by its relative major.
pub fn root(name: &str) -> Option<u8> {
    let name = name.trim().to_lowercase().replace('♯', "#").replace('♭', "b");
    let (note, turn) = match name.strip_suffix('#') {
        Some(note) => (note, 1),
        None => match name.strip_suffix('b').filter(|note| !note.is_empty()) {
            Some(note) => (note, 11),
            None => (name.as_str(), 0),
        },
    };
    let natural = match note {
        "do" | "ut" | "c" => 0,
        "ré" | "re" | "d" => 2,
        "mi" | "e" => 4,
        "fa" | "f" => 5,
        "sol" | "g" => 7,
        "la" | "a" => 9,
        "si" | "b" => 11,
        _ => return None,
    };
    Some((natural + turn) % 12)
}

/// What one plugin was set to do, in a line.
pub fn device(lang: Lang, device: &Device) -> String {
    let percent = |share: f64| format!("{:.0} %", share * 100.0);
    match &device.summary {
        Summary::Tuned {
            root,
            notes,
            moved,
            strength,
            steadied,
            steady,
        } => format!(
            "Tessiture : {}, {notes} notes, {moved} {} {}{}",
            match root {
                Some(root) => scale(lang, *root),
                None => lang.pick("tous les demi-tons", "every semitone").to_string(),
            },
            lang.pick("ramenées vers leur note à", "brought towards their note by"),
            percent(*strength),
            if *steadied > 0 {
                format!(
                    ", {steadied} {} {}",
                    lang.pick("notes tremblantes stabilisées à", "shaking notes steadied by"),
                    percent(*steady)
                )
            } else {
                String::new()
            }
        ),
        Summary::Cleaned {
            noise_db,
            breath_db,
            sibilance_db,
        } if *breath_db == 0.0 => format!(
            "Épure : {} −{}, {} −{} dB, {}",
            lang.pick("bruit", "noise"),
            lang.plain(*noise_db),
            lang.pick("sifflantes", "sibilants"),
            lang.plain(*sibilance_db),
            lang.pick("respirations laissées telles quelles", "breaths left as they are")
        ),
        Summary::Cleaned {
            noise_db,
            breath_db,
            sibilance_db,
        } => format!(
            "Épure : {} −{}, {} −{}, {} −{} dB",
            lang.pick("bruit", "noise"),
            lang.plain(*noise_db),
            lang.pick("respirations", "breaths"),
            lang.plain(*breath_db),
            lang.pick("sifflantes", "sibilants"),
            lang.plain(*sibilance_db)
        ),
        Summary::Taped {
            master,
            input_db,
            output_db,
        } => format!(
            "Bobine : {}, {} {} dB, {} {} dB",
            self::master(lang, *master),
            lang.pick("entrée", "input"),
            lang.signed(*input_db),
            lang.pick("sortie", "output"),
            lang.signed(*output_db)
        ),
        Summary::Reverbed {
            decay_s,
            predelay_ms,
            mix,
            moves,
        } => format!(
            "Tôle : {} {} s, {} {:.0} ms, {} {}{}",
            lang.pick("plaque de", "plate of"),
            lang.number(format!("{decay_s:.2}")),
            lang.pick("pré-délai", "pre-delay"),
            predelay_ms,
            lang.pick("dosage", "mix"),
            percent(*mix),
            match moves.iter().map(|point| point.1).min_by(f64::total_cmp) {
                Some(least) => format!(
                    ", {} {} {} ({} {})",
                    lang.pick("ramené jusqu'à", "brought down to"),
                    percent(least),
                    lang.pick("là où rien ne joue derrière", "where nothing plays behind"),
                    moves.len(),
                    lang.pick("points d'automation", "automation points")
                ),
                None => String::new(),
            }
        ),
        Summary::Tamed {
            taps,
            threshold_db,
            ratio,
            loud_db,
            tamed_db,
        } => format!(
            "Relief : {}, {} {} dB, {} {}:1 : {taps} {}, {} {} {} {} dBFS",
            lang.pick(
                "Net, rapide, pour le jeu frappé",
                "Clean, fast, for the hand played on the strings"
            ),
            lang.pick("seuil", "threshold"),
            lang.signed(*threshold_db),
            lang.pick("taux", "ratio"),
            lang.plain(*ratio),
            lang.pick("coups de la main", "blows of the hand"),
            lang.pick("les plus forts ramenés de", "the loud ones brought from"),
            lang.signed(*loud_db),
            lang.pick("à", "to"),
            lang.signed(*tamed_db),
        ),
        Summary::Compressed {
            reading,
            threshold_db,
            ratio,
            reduction_db,
            makeup_db,
        } => format!(
            "Relief : {}, {} {} dB, {} {}:1, −{} dB {}, {} {} dB",
            match reading {
                Reading::Clean => lang.pick("Net", "Clean"),
                Reading::Velvet => lang.pick("Velours", "Velvet"),
                Reading::Vintage => "Vintage",
            },
            lang.pick("seuil", "threshold"),
            lang.signed(*threshold_db),
            lang.pick("taux", "ratio"),
            lang.plain(*ratio),
            lang.plain(*reduction_db),
            lang.pick("sur les moments forts", "off the loud moments"),
            lang.pick("gain", "make-up"),
            lang.signed(*makeup_db)
        ),
    }
}

/// The takes of a comp brought to one level, in a line; nothing if the track is one take or its
/// takes were close already.
pub fn takes(lang: Lang, track: &Track) -> Option<String> {
    let least = track.takes.iter().copied().fold(f64::INFINITY, f64::min);
    let most = track.takes.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (!track.takes.is_empty()).then(|| {
        format!(
            "{} {} {} {} {} {} dB",
            lang.pick("Prises :", "Takes:"),
            track.takes.len(),
            lang.pick(
                "prises mises au même niveau au fader, de",
                "takes brought to one level on the fader, by"
            ),
            lang.signed(least),
            lang.pick("à", "to"),
            lang.signed(most)
        )
    })
}

/// The breaths the fader comes down on, in a line; nothing if there is none.
pub fn breaths(lang: Lang, track: &Track) -> Option<String> {
    let first = track.breaths.first()?;
    let lowest = track.ride.iter().map(|point| point.1).fold(0.0, f64::min);
    // Without a dip in the ride, the breaths were found and left alone.
    (lowest < 0.0).then(|| {
        format!(
            "{} {} {} {}",
            lang.pick("Respirations :", "Breaths:"),
            track.breaths.len(),
            lang.pick(
                "baissées au fader, gardées dans la prise ; la première à",
                "brought down on the fader, kept in the take; the first at"
            ),
            clock(first.0)
        )
    })
}

/// What was found of a voice that shakes, and what was done about it.
pub fn shake(lang: Lang, track: &Track) -> Option<String> {
    let shake = track.shake.filter(|shake| shake.shaky > 0)?;
    let mut said = format!(
        "{} {} {} {} {}",
        lang.pick("Voix tremblante :", "Shaky voice:"),
        shake.shaky,
        lang.pick("notes tenues sur", "held notes out of"),
        shake.held,
        lang.pick("tremblent (hauteur ou volume)", "shake (pitch or level)"),
    );
    if shake.steadied > 0 {
        said.push_str(&format!(
            " ; {} {}",
            shake.steadied,
            lang.pick(
                "stabilisées en hauteur, leur vibrato gardé",
                "steadied in pitch, their vibrato kept"
            )
        ));
    }
    if shake.warmth_db > 0.0 {
        said.push_str(&format!(
            " ; {} {} dB {} {}",
            lang.pick("réchauffée de", "warmed by"),
            lang.signed(shake.warmth_db),
            lang.pick("à", "at"),
            hertz(crate::chain::WARM_HZ)
        ));
    }
    Some(said)
}

/// What the master is put through, in words.
pub fn master(lang: Lang, master: crate::chain::Master) -> &'static str {
    use crate::chain::Master;
    match master {
        Master::Off => lang.pick("aucune", "none"),
        Master::Glue => lang.pick("colle légère", "light glue"),
        Master::Clean => lang.pick("bande propre", "clean tape"),
        Master::Valves => lang.pick("lampes", "valves"),
    }
}

/// Minutes, seconds and tenths.
fn clock(seconds: f64) -> String {
    format!("{}:{:04.1}", (seconds / 60.0) as u32, seconds % 60.0)
}

/// How a track was put in time, in a line; nothing if it was not looked at.
pub fn timing(lang: Lang, track: &Track) -> Option<String> {
    if let Some(map) = &track.timed {
        let (least, most) = map.slides();
        return Some(format!(
            "{} {} {} {} ms {}",
            lang.pick(
                "Calage : ramenée sur la grille, glissée de",
                "Timing: brought back to the grid, slid by"
            ),
            lang.signed(least * 1000.0),
            lang.pick("à", "to"),
            lang.signed(most * 1000.0),
            lang.pick(
                "au fil du morceau, par un léger étirement",
                "along the song, by a slight stretch"
            )
        ));
    }
    let aligned = track.aligned.as_ref()?;
    Some(if aligned.moved() {
        format!(
            "{} {} {}, {} {} : {} → {} ms {}",
            lang.pick("Calage :", "Timing:"),
            aligned.pieces.len(),
            lang.pick("morceaux", "pieces"),
            aligned.within_reach,
            lang.pick("départs à portée d'une ligne", "starts within reach of a line"),
            lang.plain(aligned.was_off_ms),
            lang.plain(aligned.is_off_ms),
            lang.pick("d'écart en moyenne", "off on average")
        )
    } else {
        format!(
            "{} {} {}",
            lang.pick("Calage : rien à déplacer,", "Timing: nothing to move,"),
            aligned.starts,
            lang.pick("départs lus", "starts read")
        )
    })
}

/// What was done to a track that is one of two microphones on one instrument, in a line.
pub fn twin(lang: Lang, track: &Track) -> Option<String> {
    let twin = track.twin.as_ref()?;
    let ms = |samples: usize| lang.number(format!("{:.2}", samples as f64 * 1000.0 / track.rate as f64));
    let what = match (twin.advance, twin.inverted, twin.other) {
        (0, false, (0, false)) => lang
            .pick(
                "leurs ondes se ressemblent trop peu pour caler l'une sur l'autre, laissées telles quelles",
                "their waves are too unlike to set one against the other, left as they are",
            )
            .to_owned(),
        (0, false, _) => lang
            .pick(
                "c'est sur elle que l'autre est calée",
                "the other one is set against it",
            )
            .to_owned(),
        (late, inverted, _) => {
            let mut done = Vec::new();
            if late > 0 {
                done.push(format!(
                    "{} {} ms{}",
                    lang.pick("en retard de", "late by"),
                    ms(late),
                    lang.pick(", avancée d'autant", ", moved earlier by as much")
                ));
            }
            if inverted {
                done.push(
                    lang.pick(
                        "polarité inversée, remise à l'endroit",
                        "polarity inverted, turned back over",
                    )
                    .to_owned(),
                );
            }
            format!(
                "{} ({} {})",
                done.join(lang.pick(" ; ", "; ")),
                lang.pick(
                    "les deux ondes se ressemblent alors à",
                    "the two waves are then alike by"
                ),
                lang.number(format!("{:.2}", twin.found.wave.abs()))
            )
        }
    };
    Some(format!(
        "{} « {} » : {}. {}",
        lang.pick(
            "Deux micros sur le même jeu, avec",
            "Two microphones on one performance, with"
        ),
        twin.name,
        what,
        lang.pick(
            "Étirées ensemble, un seul suivi de fader, une de chaque côté",
            "Stretched together, one fader ride, one on each side"
        )
    ))
}

/// Everything done to a track before the faders: its timing, then its plugins in order.
pub fn treatment(lang: Lang, track: &Track) -> Vec<String> {
    let mut lines: Vec<String> = twin(lang, track).into_iter().collect();
    lines.extend(timing(lang, track));
    lines.extend(takes(lang, track));
    lines.extend(breaths(lang, track));
    lines.extend(shake(lang, track));
    lines.extend(track.devices.iter().map(|plugin| device(lang, plugin)));
    lines
}

/// What stopped a mix, in words a musician can act on.
pub fn mix_error(lang: Lang, error: &MixError) -> String {
    match error {
        MixError::NoTracks => lang.pick("Aucune piste.", "No track.").to_string(),
        MixError::Silence => lang
            .pick("Toutes les pistes sont silencieuses.", "Every track is silent.")
            .to_string(),
        MixError::File(path, error) => format!("{} : {}", path.display(), wav_error(lang, error)),
        MixError::Rates(path, rate, expected) => format!(
            "{} : {rate} Hz, {} {expected} Hz. {}",
            path.display(),
            lang.pick("les autres pistes sont à", "the other tracks are at"),
            lang.pick(
                "Exportez toutes les pistes à la même fréquence.",
                "Export every track at the same rate."
            )
        ),
    }
}

fn wav_error(lang: Lang, error: &WavError) -> String {
    match error {
        WavError::Unreadable(why) => format!("{} ({why})", lang.pick("illisible", "cannot be read")),
        WavError::NotWav => lang.pick("ce n'est pas un fichier WAV", "not a WAV file").to_string(),
        WavError::Unsupported(format, bits) => format!(
            "{} (format {format}, {bits} bits) ; {}",
            lang.pick("codage non pris en charge", "encoding not supported"),
            lang.pick(
                "exportez en PCM 16/24/32 bits ou en flottant",
                "export as 16/24/32-bit PCM or float"
            )
        ),
        WavError::Empty => lang
            .pick("le fichier ne contient aucun son", "the file holds no sound")
            .to_string(),
    }
}

fn remarks(lang: Lang, out: &mut String, mix: &Mix) {
    let mut lines = Vec::new();
    for track in &mix.tracks {
        for note in &track.remarks {
            lines.push(format!("  {} : {}", track.name, remark(lang, track, note)));
        }
    }
    lines.extend(warnings(lang, mix).into_iter().map(|line| format!("  {line}")));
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
    let treated: Vec<&Track> = mix
        .tracks
        .iter()
        .filter(|track| !treatment(lang, track).is_empty())
        .collect();
    if !treated.is_empty() {
        let _ = writeln!(out, "\n{}", lang.pick("Calage et plugins", "Timing and plugins"));
        for track in treated {
            let _ = writeln!(out, "  {}", track.name);
            for line in treatment(lang, track) {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
    if let Some(tape) = &mix.master {
        let _ = writeln!(out, "\nMaster\n    {}", device(lang, tape));
    }
    let _ = writeln!(out, "\n{}", lang.pick("Le mix, mesuré", "The mix, measured"));
    figures(lang, &mut out, &mix.was, &mix.is);
    remarks(lang, &mut out, mix);
    if let Some(reading) = crate::mastering::Reading::of(&mix.after) {
        let _ = writeln!(out, "\n{}", lang.pick("Pour le mastering", "For mastering"));
        for line in crate::mastering::lines(lang, &reading, mix.master.is_some()) {
            let _ = writeln!(out, "  {line}");
        }
    }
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
