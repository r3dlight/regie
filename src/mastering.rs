//! What the mix measures as a whole, and what that says to the person who will master it: how
//! far it is from the loudness the streaming services play at, what a limiter would have to
//! take off to get there, its tone, its stereo image. Advice only: nothing here changes the mix.

use crate::reference::{Gap, Profile, ZONES};
use crate::report::Lang;
use crate::spectrum::{self, BANDS};
use crate::wav::Audio;
use crate::{loudness, loudness::Measure};

/// The loudness most streaming services bring songs to, in LUFS (Spotify, YouTube, Tidal and
/// Amazon say −14; Apple Music −16), and the highest true peak they ask for, in dBTP.
pub const STREAMING_LUFS: f64 = -14.0;
pub const CEILING_DBTP: f64 = -1.0;
/// What a limiter takes off without being heard, and from where it is, in decibels. Choices,
/// within what mastering engineers commonly give.
const LIMITER_UNHEARD: f64 = 3.0;
const LIMITER_HEARD: f64 = 6.0;
/// The fall of the spectrum of commercial records, in decibels per octave, read by thirds of an
/// octave: Pestana, Ma, Reiss, Barbosa and Black (2013) found about 5 dB per octave between
/// 100 Hz and 4 kHz in power per hertz, which is 2 in bands whose width doubles with each octave.
pub const USUAL_SLOPE: f64 = -2.0;
/// This far from it, the tone is worth a word. A choice.
const SLOPE_WORTH: f64 = 2.5;
/// Bands the slope is read over: 100 Hz to 8 kHz.
const SLOPE_BANDS: (usize, usize) = (6, 25);
/// Under this the lows are told from the rest: 125 Hz and below.
const LOW_BANDS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// Tone, width, range of the loudness and crest, as for a reference song.
    pub profile: Profile,
    /// Integrated loudness, in LUFS.
    pub loudness: f64,
    /// Highest sample, and highest point of the wave between the samples, in dBFS and dBTP.
    pub peak_db: f64,
    pub true_peak_db: f64,
    /// How alike left and right are: 1 for the same sound, 0 for nothing in common, under 0
    /// when one undoes the other in mono.
    pub correlation: f64,
    /// What differs between left and right in the lows (125 Hz and under) against what they
    /// share there, in decibels.
    pub low_side_db: f64,
    /// The fall of the spectrum from 100 Hz to 8 kHz, in decibels per octave, by thirds of an
    /// octave.
    pub slope: f64,
    /// What sits under 40 Hz against the whole, in decibels.
    pub sub_db: f64,
}

/// The highest point of the wave, read four times between each pair of samples around the
/// places where the samples themselves are high. In dBTP.
fn true_peak(channels: &[Vec<f32>]) -> f64 {
    const REACH: isize = 12;
    let peak = channels.iter().flatten().fold(0f32, |peak, x| peak.max(x.abs()));
    let mut top = peak as f64;
    // The wave between two samples does not rise 6 dB above both.
    let worth = peak * 0.5;
    let kernels: Vec<Vec<f64>> = (1..4)
        .map(|phase| {
            let shift = phase as f64 / 4.0;
            (-REACH..=REACH)
                .map(|tap| {
                    let x = std::f64::consts::PI * (tap as f64 - shift);
                    let window = 0.5 + 0.5 * (x / (REACH as f64 + 1.0)).cos();
                    if x.abs() < 1e-9 {
                        1.0
                    } else {
                        x.sin() / x * window
                    }
                })
                .collect()
        })
        .collect();
    for channel in channels {
        for n in REACH as usize..channel.len().saturating_sub(REACH as usize + 1) {
            if channel[n].abs() < worth && channel[n + 1].abs() < worth {
                continue;
            }
            for kernel in &kernels {
                let between: f64 = kernel
                    .iter()
                    .enumerate()
                    .map(|(tap, weight)| weight * channel[n + tap - REACH as usize] as f64)
                    .sum();
                top = top.max(between.abs());
            }
        }
    }
    20.0 * top.max(1e-9).log10()
}

impl Reading {
    /// Measures a mix. `None` for silence or for too short a sound to judge.
    pub fn of(audio: &Audio) -> Option<Reading> {
        let profile = Profile::of("mix", audio)?;
        let power = loudness::weighted_power(&audio.channels, audio.rate, Measure::PROGRAMME);
        let loudness = loudness::integrated(&power, Measure::PROGRAMME)?;
        let peak = audio.channels.iter().flatten().fold(0f32, |peak, x| peak.max(x.abs()));
        let (mut correlation, mut low_side_db) = (1.0, -60.0);
        if let [left, right, ..] = audio.channels.as_slice() {
            let (mut both, mut l, mut r) = (0.0f64, 0.0f64, 0.0f64);
            for (a, b) in left.iter().zip(right) {
                both += (*a as f64) * (*b as f64);
                l += (*a as f64).powi(2);
                r += (*b as f64).powi(2);
            }
            correlation = both / (l * r).sqrt().max(1e-30);
            let middle: Vec<f32> = left.iter().zip(right).map(|(a, b)| (a + b) / 2.0).collect();
            let side: Vec<f32> = left.iter().zip(right).map(|(a, b)| (a - b) / 2.0).collect();
            let lows = |sound: Vec<f32>| -> f64 {
                spectrum::bands(&[sound], audio.rate)
                    .iter()
                    .flat_map(|frame| &frame[..LOW_BANDS])
                    .map(|power| *power as f64)
                    .sum()
            };
            low_side_db = (10.0 * (lows(side) / lows(middle).max(1e-30)).max(1e-6).log10()).min(20.0);
        }
        // The straight line that fits the bands best.
        let bands: Vec<(f64, f64)> = (SLOPE_BANDS.0..=SLOPE_BANDS.1)
            .map(|band| (band as f64 / 3.0, profile.tones[band] as f64))
            .collect();
        let count = bands.len() as f64;
        let (mean_x, mean_y) = (
            bands.iter().map(|point| point.0).sum::<f64>() / count,
            bands.iter().map(|point| point.1).sum::<f64>() / count,
        );
        let slope = bands.iter().map(|(x, y)| (x - mean_x) * (y - mean_y)).sum::<f64>()
            / bands.iter().map(|(x, _)| (x - mean_x).powi(2)).sum::<f64>();
        let share = |bands: &[f32]| bands.iter().map(|tone| 10f64.powf(*tone as f64 / 10.0)).sum::<f64>();
        // 25, 31.5 and 40 Hz.
        let sub_db = 10.0
            * (share(&profile.tones[..3]) / share(&profile.tones).max(1e-30))
                .max(1e-9)
                .log10();
        Some(Reading {
            loudness,
            peak_db: 20.0 * (peak.max(1e-9) as f64).log10(),
            true_peak_db: true_peak(&audio.channels),
            correlation,
            low_side_db,
            slope,
            sub_db,
            profile,
        })
    }

    /// What must be added to reach the loudness of the streaming services, and what a limiter
    /// would then have to take off the highest peak for it to stay under their ceiling. In
    /// decibels; the second is zero or less when no limiter is needed.
    pub fn to_streaming(&self) -> (f64, f64) {
        let gain = STREAMING_LUFS - self.loudness;
        (gain, self.true_peak_db + gain - CEILING_DBTP)
    }
}

/// How much an advice weighs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// As it should be: said so that it is known.
    Fine,
    /// To know before mastering.
    Note,
    /// To look at before mastering.
    Care,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Advice {
    pub weight: Weight,
    pub title: String,
    pub text: String,
}

/// What the measures say to the person who masters. `tape` tells whether the tape machine is on
/// the master; with a `reference`, the tone is held against it instead of the usual fall.
pub fn advice(lang: Lang, reading: &Reading, tape: bool, reference: Option<&Profile>) -> Vec<Advice> {
    let mut all = Vec::new();
    let mut say = |weight: Weight, title: &str, text: String| {
        all.push(Advice {
            weight,
            title: title.to_string(),
            text,
        })
    };
    let db = |value: f64| lang.plain(value.abs());

    // Loudness, and the way to that of the services.
    let (gain, over) = reading.to_streaming();
    let title = lang.pick("Volume pour le streaming", "Loudness for streaming");
    let stands = format!(
        "{} {} LUFS, {} {} dBTP. {}",
        lang.pick("Le mix est à", "The mix is at"),
        lang.signed(reading.loudness),
        lang.pick("crête vraie", "true peak"),
        lang.signed(reading.true_peak_db),
        lang.pick(
            "Les plateformes jouent autour de −14 LUFS et demandent une crête vraie sous −1 dBTP.",
            "The services play at about −14 LUFS and ask for a true peak under −1 dBTP."
        ),
    );
    if gain <= 0.5 {
        say(
            if gain < -2.0 { Weight::Note } else { Weight::Fine },
            title,
            format!(
                "{stands} {}",
                match lang {
                    Lang::Fr => format!(
                        "Il y est déjà{} : rien à gagner à monter davantage, les plateformes le rebaisseraient.",
                        if gain < -2.0 {
                            format!(", {} dB au-dessus", db(gain))
                        } else {
                            String::new()
                        }
                    ),
                    Lang::En => format!(
                        "It is there already{}: nothing to gain by going louder, the services would turn it down.",
                        if gain < -2.0 {
                            format!(", {} dB above", db(gain))
                        } else {
                            String::new()
                        }
                    ),
                }
            ),
        );
    } else if over <= 0.0 {
        say(
            Weight::Fine,
            title,
            match lang {
                Lang::Fr => format!(
                    "{stands} Un simple gain de +{} dB y mène, sans limiteur : la crête resterait sous le plafond.",
                    db(gain)
                ),
                Lang::En => format!(
                    "{stands} A plain gain of +{} dB gets there, with no limiter: the peak would stay under the ceiling.",
                    db(gain)
                ),
            },
        );
    } else {
        let weight = if over <= LIMITER_UNHEARD {
            Weight::Fine
        } else if over <= LIMITER_HEARD {
            Weight::Note
        } else {
            Weight::Care
        };
        let verdict = match (lang, weight) {
            (Lang::Fr, Weight::Fine) => "C'est peu : un limiteur le fait sans s'entendre.".to_string(),
            (Lang::En, Weight::Fine) => "That is little: a limiter does it unheard.".to_string(),
            (Lang::Fr, Weight::Note) => {
                "Cela commence à s'entendre sur les attaques : essayez, et comparez à volume égal.".to_string()
            }
            (Lang::En, Weight::Note) => {
                "That starts to be heard on the attacks: try it, and compare at equal loudness.".to_string()
            }
            (Lang::Fr, _) => format!(
                "C'est trop pour un limiteur seul : il écraserait les attaques. Mieux vaut tenir d'abord les pointes dans le mix (compresseur sur les pistes qui dépassent{}), ou viser un master plus doux, vers −16 LUFS.",
                if tape { "" } else { ", bande sur le master" }
            ),
            (Lang::En, _) => format!(
                "That is too much for a limiter alone: it would flatten the attacks. Better hold the peaks in the mix first (a compressor on the tracks that stick out{}), or aim at a softer master, about −16 LUFS.",
                if tape { "" } else { ", tape on the master" }
            ),
        };
        say(
            weight,
            title,
            match lang {
                Lang::Fr => format!(
                    "{stands} Il manque {} dB ; à ce niveau, un limiteur réglé à −1 dB devrait retirer jusqu'à {} dB sur les crêtes les plus hautes. {verdict}",
                    db(gain),
                    db(over)
                ),
                Lang::En => format!(
                    "{stands} It is {} dB short; at that level, a limiter set to −1 dB would have to take up to {} dB off the highest peaks. {verdict}",
                    db(gain),
                    db(over)
                ),
            },
        );
    }

    // Headroom, and what hides between the samples.
    let between = reading.true_peak_db - reading.peak_db;
    let title = lang.pick("Marge et crêtes", "Headroom and peaks");
    if reading.true_peak_db > CEILING_DBTP {
        say(
            Weight::Care,
            title,
            match lang {
                Lang::Fr => format!(
                    "La crête vraie est à {} dBTP : au-dessus du plafond des plateformes, et sans marge pour le mastering. Baissez la « Crête du mix » (−6 dBFS est l'usage).",
                    lang.signed(reading.true_peak_db)
                ),
                Lang::En => format!(
                    "The true peak is at {} dBTP: above the ceiling of the services, and with no room for mastering. Bring the \"Peak of the mix\" down (−6 dBFS is the custom).",
                    lang.signed(reading.true_peak_db)
                ),
            },
        );
    } else {
        let hidden = match (lang, between > 0.5) {
            (Lang::Fr, true) => format!(
                " Entre les échantillons, l'onde monte {} dB plus haut que le plus haut échantillon ({} dBFS) : réglez le limiteur en crête vraie.",
                db(between),
                lang.signed(reading.peak_db)
            ),
            (Lang::En, true) => format!(
                " Between the samples the wave goes {} dB higher than the highest sample ({} dBFS): set the limiter to read true peaks.",
                db(between),
                lang.signed(reading.peak_db)
            ),
            _ => String::new(),
        };
        say(
            Weight::Fine,
            title,
            match lang {
                Lang::Fr => format!(
                    "{} dB de marge sous le zéro : de quoi travailler au mastering sans rien écrêter.{hidden}",
                    db(reading.true_peak_db)
                ),
                Lang::En => format!(
                    "{} dB of room under zero: enough to work on at mastering with nothing clipped.{hidden}",
                    db(reading.true_peak_db)
                ),
            },
        );
    }

    // Dynamics.
    let (range, crest) = (reading.profile.range_lu, reading.profile.crest_db);
    let title = lang.pick("Dynamique", "Dynamics");
    let figures = match lang {
        Lang::Fr => format!(
            "Le volume varie de {} LU au fil du morceau, et les crêtes dépassent le volume moyen de {} dB.",
            db(range),
            db(crest)
        ),
        Lang::En => format!(
            "The loudness ranges over {} LU along the song, and the peaks stand {} dB above the mean loudness.",
            db(range),
            db(crest)
        ),
    };
    if crest > 16.0 {
        say(Weight::Note, title, format!("{figures} {}", lang.pick(
            "Les crêtes sont hautes : ce sont elles qui limitent le volume final. Cherchez la piste qui les porte (écoute en solo) avant de demander l'effort au limiteur.",
            "The peaks are high: they are what limits the final loudness. Look for the track that carries them (solo it) before asking the limiter for the effort."
        )));
    } else if crest < 8.0 {
        say(
            Weight::Care,
            title,
            format!("{figures} {}", lang.pick(
            "Le mix est déjà dense : un limiteur de plus le ferait pomper. Relâchez plutôt la compression en amont.",
            "The mix is dense already: one more limiter would make it pump. Rather ease the compression upstream."
        )),
        );
    } else if range > 12.0 {
        say(Weight::Note, title, format!("{figures} {}", lang.pick(
            "L'écart entre passages calmes et forts est large : au casque ou en voiture, les passages calmes se perdront. Le suivi du fader ou un compresseur lent sur le master le resserre.",
            "The gap between quiet and loud passages is wide: on earphones or in a car the quiet ones will be lost. The fader moves, or a slow compressor on the master, bring it in."
        )));
    } else {
        say(
            Weight::Fine,
            title,
            format!(
                "{figures} {}",
                lang.pick(
                    "Rien à reprendre : il reste de la vie, et de quoi monter le volume.",
                    "Nothing to take up: there is life left, and room to bring the loudness up."
                )
            ),
        );
    }

    // Tone.
    let title = lang.pick("Équilibre des fréquences", "Tonal balance");
    let names = [
        lang.pick("graves", "lows"),
        lang.pick("bas-médiums", "low mids"),
        lang.pick("médiums", "mids"),
        lang.pick("aigus", "highs"),
    ];
    let edges = [
        "50–100 Hz",
        "125–500 Hz",
        "630 Hz–4 kHz",
        lang.pick("5–12,5 kHz", "5–12.5 kHz"),
    ];
    match reference {
        Some(reference) => {
            let gap = Gap::between(&reading.profile, reference);
            let apart: Vec<String> = (0..ZONES.len())
                .map(|zone| (zone, gap.zone(&reading.profile, reference, zone)))
                .filter(|(_, by)| by.abs() >= 1.5)
                .map(|(zone, by)| format!("{} ({}) {} dB", names[zone], edges[zone], lang.signed(by)))
                .collect();
            if apart.is_empty() {
                say(
                    Weight::Fine,
                    title,
                    match lang {
                        Lang::Fr => format!(
                            "À 1,5 dB près, le mix a le même équilibre que « {} » dans les quatre zones.",
                            reference.name
                        ),
                        Lang::En => format!(
                            "Within 1.5 dB, the mix has the same balance as \"{}\" in the four zones.",
                            reference.name
                        ),
                    },
                );
            } else {
                say(Weight::Note, title, match lang {
                    Lang::Fr => format!(
                        "Contre « {} » : {}. À corriger d'abord dans le mix (onglet Référence) ; au mastering, un égaliseur large de 1 à 2 dB au plus.",
                        reference.name, apart.join(", ")
                    ),
                    Lang::En => format!(
                        "Against \"{}\": {}. To correct in the mix first (Reference tab); at mastering, a broad equaliser of 1 to 2 dB at most.",
                        reference.name, apart.join(", ")
                    ),
                });
            }
        }
        None => {
            let off = reading.slope - USUAL_SLOPE;
            let figures = match lang {
                Lang::Fr => format!(
                    "De 100 Hz à 8 kHz, le spectre descend de {} dB par octave ; les disques du commerce, d'environ 2.",
                    db(reading.slope)
                ),
                Lang::En => format!(
                    "From 100 Hz to 8 kHz the spectrum falls by {} dB an octave; commercial records, by about 2.",
                    db(reading.slope)
                ),
            };
            if off < -SLOPE_WORTH {
                say(Weight::Note, title, format!("{figures} {}", lang.pick(
                    "Le mix est sombre : beaucoup de grave pour peu d'aigu. Un morceau acoustique peut le vouloir ; sinon, un plateau de +1 à +2 dB au-dessus de 5 kHz, ou moins de grave sur la piste qui en porte le plus. Un morceau de référence dira lequel.",
                    "The mix is dark: a lot of lows for few highs. An acoustic song may want that; if not, a shelf of +1 to +2 dB above 5 kHz, or less lows on the track that carries most of them. A reference song will tell which."
                )));
            } else if off > SLOPE_WORTH {
                say(Weight::Note, title, format!("{figures} {}", lang.pick(
                    "Le mix est clair, voire mince : peu de grave pour beaucoup d'aigu. Vérifiez qu'il ne fatigue pas à fort volume ; un morceau de référence aidera à juger.",
                    "The mix is bright, even thin: few lows for a lot of highs. Check that it does not tire at high volume; a reference song will help to judge."
                )));
            } else {
                say(Weight::Fine, title, format!("{figures} {}", lang.pick(
                    "L'équilibre d'ensemble est dans l'usage. Pour aller plus loin, choisissez un morceau de référence.",
                    "The overall balance is within custom. To go further, choose a reference song."
                )));
            }
        }
    }
    if reading.sub_db > -15.0 {
        say(Weight::Note, lang.pick("Extrême grave", "Sub lows"), match lang {
            Lang::Fr => format!(
                "Sous 40 Hz se trouve une part notable du son ({} dB sous l'ensemble). Peu d'enceintes le rendent, mais il prend de la marge : un coupe-bas vers 30 Hz sur le master, sauf si ce grave est voulu.",
                db(reading.sub_db)
            ),
            Lang::En => format!(
                "A notable share of the sound sits under 40 Hz ({} dB under the whole). Few speakers play it, but it takes headroom: a high-pass at about 30 Hz on the master, unless those lows are wanted.",
                db(reading.sub_db)
            ),
        });
    }

    // Stereo.
    let title = lang.pick("Stéréo et mono", "Stereo and mono");
    if reading.correlation < 0.0 {
        say(Weight::Care, title, match lang {
            Lang::Fr => format!(
                "Gauche et droite s'opposent (corrélation {}) : en mono, sur un téléphone ou une enceinte seule, une partie du mix disparaît. Cherchez une piste élargie ou une phase inversée.",
                lang.signed(reading.correlation)
            ),
            Lang::En => format!(
                "Left and right work against each other (correlation {}): in mono, on a phone or a single speaker, part of the mix goes. Look for a widened track or a flipped phase.",
                lang.signed(reading.correlation)
            ),
        });
    } else if reading.low_side_db > -12.0 {
        say(Weight::Note, title, match lang {
            Lang::Fr => format!(
                "Le grave est large : sous 125 Hz, ce qui diffère entre gauche et droite n'est qu'à {} dB de ce qu'elles partagent. Il se perd en mono et gêne la gravure : recentrez la piste grave, ou mettez le master en mono sous 120 Hz.",
                db(reading.low_side_db)
            ),
            Lang::En => format!(
                "The lows are wide: under 125 Hz, what differs between left and right is only {} dB from what they share. It is lost in mono and in the way for vinyl: centre the low track, or make the master mono under 120 Hz.",
                db(reading.low_side_db)
            ),
        });
    } else if reading.profile.width_db < -25.0 {
        say(Weight::Note, title, match lang {
            Lang::Fr => format!(
                "Le mix est presque mono (corrélation {}). C'est sûr, mais étroit : des panoramiques, ou une réverbe plus large, l'ouvrent ; ce n'est pas au mastering de l'élargir.",
                lang.signed(reading.correlation)
            ),
            Lang::En => format!(
                "The mix is nearly mono (correlation {}). That is safe, but narrow: pans, or a wider reverb, open it up; widening is not for mastering to do.",
                lang.signed(reading.correlation)
            ),
        });
    } else {
        say(
            Weight::Fine,
            title,
            match lang {
                Lang::Fr => format!(
                    "Le mix tient en mono (corrélation {}) et son grave est au centre.",
                    lang.signed(reading.correlation)
                ),
                Lang::En => format!(
                    "The mix holds in mono (correlation {}) and its lows sit in the middle.",
                    lang.signed(reading.correlation)
                ),
            },
        );
    }

    // The order of things, whatever the measures.
    say(
        Weight::Note,
        lang.pick("L'ordre des choses", "The order of things"),
        match (lang, tape) {
            (Lang::Fr, true) => "Sur le master : égaliseur léger s'il en faut un, puis Bobine (déjà posée), et le limiteur en dernier, plafond à −1 dB en crête vraie. Exportez en WAV 24 bits à la fréquence du projet ; ne réduisez à 16 bits qu'à la toute fin, avec dither. Comparez au mix à volume égal, puis écoutez en mono et sur de petites enceintes.".to_string(),
            (Lang::Fr, false) => "Sur le master : égaliseur léger s'il en faut un, compresseur ou bande ensuite, et le limiteur en dernier, plafond à −1 dB en crête vraie. Exportez en WAV 24 bits à la fréquence du projet ; ne réduisez à 16 bits qu'à la toute fin, avec dither. Comparez au mix à volume égal, puis écoutez en mono et sur de petites enceintes.".to_string(),
            (Lang::En, true) => "On the master: a light equaliser if one is needed, then Bobine (already there), and the limiter last, its ceiling at −1 dB true peak. Export a 24-bit WAV at the rate of the project; go down to 16 bits only at the very end, with dither. Compare with the mix at equal loudness, then listen in mono and on small speakers.".to_string(),
            (Lang::En, false) => "On the master: a light equaliser if one is needed, a compressor or tape next, and the limiter last, its ceiling at −1 dB true peak. Export a 24-bit WAV at the rate of the project; go down to 16 bits only at the very end, with dither. Compare with the mix at equal loudness, then listen in mono and on small speakers.".to_string(),
        },
    );
    all
}

/// The same for the report: a line each.
pub fn lines(lang: Lang, reading: &Reading, tape: bool) -> Vec<String> {
    advice(lang, reading, tape, None)
        .into_iter()
        .map(|advice| {
            let mark = match advice.weight {
                Weight::Fine => "·",
                Weight::Note => "→",
                Weight::Care => "!",
            };
            format!("{mark} {} : {}", advice.title, advice.text)
        })
        .collect()
}

/// The spectrum of a sound as the window draws it: its share in each third of an octave.
pub fn tones(audio: &Audio) -> Option<[f32; BANDS]> {
    Profile::of("", audio).map(|profile| profile.tones)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn song(level: f32, right: f32) -> Audio {
        let rate = 48_000u32;
        let frames = 30 * rate as usize;
        let left: Vec<f32> = (0..frames)
            .map(|n| {
                let time = n as f32 / rate as f32;
                level * ((TAU * 110.0 * time).sin() + 0.3 * (TAU * 1_500.0 * time).sin())
            })
            .collect();
        Audio {
            channels: vec![left.iter().map(|x| x * right).collect(), left],
            rate,
        }
    }

    #[test]
    fn the_wave_is_read_between_the_samples() {
        // A sine at a quarter of the rate, its samples taken 45° off its crests: they all stand
        // 3 dB under them.
        let wave: Vec<f32> = (0..4_800)
            .map(|n| (TAU * (n as f32 / 4.0 + 0.125)).sin() * 0.5)
            .collect();
        let sample = 20.0 * (wave.iter().fold(0f32, |top, x| top.max(x.abs())) as f64).log10();
        let between = true_peak(&[wave]);
        assert!((sample + 9.03).abs() < 0.05, "{sample}");
        assert!((between + 6.02).abs() < 0.2, "{between}");
    }

    #[test]
    fn a_quiet_mix_is_told_what_a_limiter_would_take() {
        let reading = Reading::of(&song(0.1, 1.0)).unwrap();
        let (gain, over) = reading.to_streaming();
        assert!((gain - (STREAMING_LUFS - reading.loudness)).abs() < 1e-9);
        assert!((over - (reading.true_peak_db + gain + 1.0)).abs() < 1e-9);
        assert!(reading.correlation > 0.99 && reading.low_side_db < -40.0);
        for lang in [Lang::Fr, Lang::En] {
            let all = advice(lang, &reading, true, None);
            assert!(all.len() >= 5);
            assert!(all
                .iter()
                .all(|advice| !advice.text.is_empty() && !advice.title.is_empty()));
            assert_eq!(lines(lang, &reading, true).len(), all.len());
        }
    }

    #[test]
    fn sides_that_undo_each_other_are_warned_about() {
        let reading = Reading::of(&song(0.1, -1.0)).unwrap();
        assert!(reading.correlation < -0.99);
        let all = advice(Lang::En, &reading, false, None);
        assert!(all
            .iter()
            .any(|advice| advice.weight == Weight::Care && advice.title == "Stereo and mono"));
    }
}
