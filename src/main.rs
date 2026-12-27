//! `regie`: reads the stems of a song and writes a proposed mix beside them.

use regie::dawproject;
use regie::mix::{self, MixError, Options, Ride, Source};
use regie::report::{self, Lang};
use regie::roles::{self, Role};
use regie::wav::{self, WavError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP_FR: &str = "\
Régie lit les pistes d'un morceau (un fichier WAV par piste, tous de même départ) et propose un mix :
faders, panoramiques, coupe-bas, coupes pour dégager la voix et suivi du fader de la voix.

  regie <dossier ou fichiers .wav> [options]

Elle écrit, dans le dossier de sortie :
  <nom>.dawproject   le projet à ouvrir dans Bitwig Studio (ou Cubase, Studio One…)
  apres.wav          le mix proposé, pour l'écouter tout de suite
  avant.wav          les pistes additionnées telles quelles, au même volume, pour comparer
  rapport.txt        ce qui a été décidé pour chaque piste

Options
  -o, --out <dossier>     dossier de sortie (par défaut : « regie » dans le dossier des pistes)
      --bpm <tempo>       tempo du projet (120 par défaut) ; ne le changez pas ensuite dans l'hôte
      --role <mot>=<rôle> rôle des pistes dont le nom contient ce mot. Rôles : voix, choeurs,
                          kick, snare, batterie, basse, guitare, claviers, autre
      --ride <qui>        suivi du fader : lead (la voix, par défaut), all (toutes), none
      --no-filters        pas de coupe-bas
      --no-eq             pas de coupes pour dégager la voix et la grosse caisse
      --no-pan            tout au centre
      --peak <dB>         crête du mix, en dBFS (−6 par défaut)
      --link              laisse le son où il est au lieu de le copier dans le projet
      --lang fr|en        langue
      --demo <dossier>    écrit un petit morceau synthétique mal équilibré, pour essayer l'outil
  -h, --help              cette aide
";

const HELP_EN: &str = "\
Régie reads the stems of a song (one WAV file per track, all starting together) and proposes a mix:
faders, pans, high-pass filters, cuts that make room for the vocal, and fader moves on the vocal.

  regie <folder or .wav files> [options]

It writes, in the output folder:
  <name>.dawproject   the project to open in Bitwig Studio (or Cubase, Studio One…)
  after.wav           the proposed mix, to listen to right away
  before.wav          the stems added as they are, at the same loudness, to compare
  report.txt          what was decided for each track

Options
  -o, --out <folder>      output folder (default: \"regie\" in the folder of the stems)
      --bpm <tempo>       tempo of the project (120 by default); do not change it in the host later
      --role <word>=<role> role of the tracks whose name holds this word. Roles: lead, backing,
                          kick, snare, drums, bass, guitar, keys, other
      --ride <who>        fader moves: lead (the vocal, the default), all, none
      --no-filters        no high-pass filters
      --no-eq             no cuts to make room for the vocal and the kick drum
      --no-pan            everything in the middle
      --peak <dB>         peak of the mix, in dBFS (−6 by default)
      --link              leaves the sound where it is instead of copying it into the project
      --lang fr|en        language
      --demo <folder>     writes a small synthetic song, badly balanced, to try the tool on
  -h, --help              this help
";

struct Args {
    inputs: Vec<PathBuf>,
    out: Option<PathBuf>,
    bpm: f64,
    roles: Vec<(String, Role)>,
    options: Options,
    link: bool,
    demo: Option<PathBuf>,
    lang: Lang,
    help: bool,
}

/// What is wrong with the command line, in the language asked for.
fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        inputs: Vec::new(),
        out: None,
        bpm: 120.0,
        roles: Vec::new(),
        options: Options::default(),
        link: false,
        demo: None,
        lang: Lang::of_system(),
        help: false,
    };
    // The language first, so that a mistake elsewhere is told in it.
    for pair in args.windows(2) {
        if pair[0] == "--lang" {
            parsed.lang = match pair[1].as_str() {
                "fr" => Lang::Fr,
                "en" => Lang::En,
                other => return Err(format!("--lang {other} : fr / en")),
            };
        }
    }
    let lang = parsed.lang;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |name: &str| {
            rest.next().cloned().ok_or(format!(
                "{name} : {}",
                lang.pick("il manque sa valeur", "its value is missing")
            ))
        };
        // A minus sign typed as a dash in a number is still a number.
        let number = |name: &str, text: String| {
            text.replace('−', "-")
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or(format!(
                    "{name} {text} : {}",
                    lang.pick("ce n'est pas un nombre", "not a number")
                ))
        };
        match arg.as_str() {
            "-h" | "--help" => parsed.help = true,
            "-o" | "--out" => parsed.out = Some(PathBuf::from(value(arg)?)),
            "--bpm" => {
                parsed.bpm = number(arg, value(arg)?)?;
                if !(20.0..=666.0).contains(&parsed.bpm) {
                    return Err(lang
                        .pick("--bpm : entre 20 et 666", "--bpm: between 20 and 666")
                        .to_string());
                }
            }
            "--peak" => {
                parsed.options.peak_db = number(arg, value(arg)?)?;
                if !(-40.0..=0.0).contains(&parsed.options.peak_db) {
                    return Err(lang
                        .pick("--peak : entre −40 et 0 dBFS", "--peak: between −40 and 0 dBFS")
                        .to_string());
                }
            }
            "--role" => {
                let text = value(arg)?;
                let wrong = || {
                    format!(
                        "--role {text} : {}",
                        lang.pick(
                            "attendu mot=rôle, avec pour rôle voix, choeurs, kick, snare, batterie, basse, guitare, claviers ou autre",
                            "expected word=role, the role being lead, backing, kick, snare, drums, bass, guitar, keys or other"
                        )
                    )
                };
                let (word, role) = text.rsplit_once('=').ok_or_else(wrong)?;
                parsed
                    .roles
                    .push((word.to_lowercase(), Role::from_key(role).ok_or_else(wrong)?));
            }
            "--ride" => {
                parsed.options.ride = match value(arg)?.as_str() {
                    "none" => Ride::None,
                    "lead" => Ride::Lead,
                    "all" => Ride::All,
                    other => return Err(format!("--ride {other} : lead / all / none")),
                }
            }
            "--no-filters" => parsed.options.filters = false,
            "--no-eq" => parsed.options.masking = false,
            "--no-pan" => parsed.options.pan = false,
            "--link" => parsed.link = true,
            "--demo" => parsed.demo = Some(PathBuf::from(value(arg)?)),
            "--lang" => {
                rest.next();
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!(
                    "{other} : {}",
                    lang.pick(
                        "option inconnue (--help les liste)",
                        "unknown option (--help lists them)"
                    )
                ));
            }
            other => parsed.inputs.push(PathBuf::from(other)),
        }
    }
    Ok(parsed)
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav") || extension.eq_ignore_ascii_case("wave"))
}

/// The stems named on the command line: files, and the WAV files directly inside folders.
fn stems(inputs: &[PathBuf]) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(input)?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.is_file() && is_wav(path))
                .collect();
            inside.sort();
            found.extend(inside);
        } else {
            found.push(input.clone());
        }
    }
    Ok(found)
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

fn run(args: &Args) -> Result<(), String> {
    let lang = args.lang;
    let files = stems(&args.inputs).map_err(|error| error.to_string())?;
    if files.is_empty() {
        return Err(lang.pick("Aucun fichier WAV trouvé.", "No WAV file found.").to_string());
    }
    let sources: Vec<Source> = files
        .iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let lower = name.to_lowercase();
            let role = args
                .roles
                .iter()
                .rev()
                .find(|(word, _)| lower.contains(word))
                .map_or_else(|| roles::from_name(&name), |(_, role)| *role);
            Source {
                name,
                path: std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
                role,
            }
        })
        .collect();
    for (word, _) in &args.roles {
        if !sources.iter().any(|source| source.name.to_lowercase().contains(word)) {
            eprintln!(
                "--role {word} : {}",
                lang.pick("aucune piste ne porte ce mot", "no track holds this word")
            );
        }
    }

    let first = &sources[0].path;
    let folder = first.parent().map(Path::to_path_buf).unwrap_or_default();
    let out = args.out.clone().unwrap_or_else(|| folder.join("regie"));
    let title = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "mix".to_string());

    eprintln!(
        "{} {} {}…",
        lang.pick("Lecture de", "Reading"),
        sources.len(),
        lang.pick("pistes", "tracks")
    );
    let mix = mix::mix(&sources, &args.options).map_err(|error| match error {
        MixError::NoTracks => lang.pick("Aucune piste.", "No track.").to_string(),
        MixError::Silence => lang
            .pick("Toutes les pistes sont silencieuses.", "Every track is silent.")
            .to_string(),
        MixError::File(path, error) => format!("{} : {}", path.display(), wav_error(lang, &error)),
        MixError::Rates(path, rate, expected) => format!(
            "{} : {rate} Hz, {} {expected} Hz. {}",
            path.display(),
            lang.pick("les autres pistes sont à", "the other tracks are at"),
            lang.pick(
                "Exportez toutes les pistes à la même fréquence.",
                "Export every track at the same rate."
            )
        ),
    })?;

    let io = |path: &Path, error: std::io::Error| format!("{} : {error}", path.display());
    std::fs::create_dir_all(&out).map_err(|error| io(&out, error))?;
    let report = report::text(lang, &mix, args.bpm);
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
    let project = out.join(format!("{title}.dawproject"));
    let comment = lang.pick(
        "Mix proposé par Régie. Le rapport est à côté du projet.",
        "Mix proposed by Régie. The report is beside the project.",
    );
    dawproject::write(&project, &tracks, args.bpm, args.link, &title, comment).map_err(|error| io(&project, error))?;
    for (name, audio) in [(lang.before(), &mix.before), (lang.after(), &mix.after)] {
        let path = out.join(name);
        wav::write(&path, audio).map_err(|error| io(&path, error))?;
    }
    let path = out.join(lang.report());
    std::fs::write(&path, &report).map_err(|error| io(&path, error))?;

    print!("{report}");
    println!("\n{}", lang.pick("Écrit dans", "Written to"));
    for name in [
        project
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        lang.after().to_string(),
        lang.before().to_string(),
        lang.report().to_string(),
    ] {
        println!("  {}", out.join(name).display());
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parsed = match parse(&args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    if let Some(folder) = &parsed.demo {
        return match regie::demo::write(folder, 48.0) {
            Ok(()) => {
                println!(
                    "{} {}",
                    parsed
                        .lang
                        .pick("Pistes d'essai écrites dans", "Trial stems written to"),
                    folder.display()
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{} : {error}", folder.display());
                ExitCode::FAILURE
            }
        };
    }
    if parsed.help || parsed.inputs.is_empty() {
        print!("{}", parsed.lang.pick(HELP_FR, HELP_EN));
        return if parsed.help {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(2)
        };
    }
    match run(&parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn the_options_are_read_and_the_rest_are_the_stems() {
        let parsed = parse(&args(
            "stems extra.wav -o out --bpm 96,5 --peak −9 --ride all --no-eq --link --lang en --role gtr=guitare",
        ))
        .ok()
        .unwrap();
        assert_eq!(parsed.inputs, [PathBuf::from("stems"), PathBuf::from("extra.wav")]);
        assert_eq!(parsed.out, Some(PathBuf::from("out")));
        assert_eq!((parsed.bpm, parsed.options.peak_db), (96.5, -9.0));
        assert_eq!(parsed.options.ride, Ride::All);
        assert!(!parsed.options.masking && parsed.options.filters && parsed.options.pan && parsed.link);
        assert_eq!(parsed.lang, Lang::En);
        assert_eq!(parsed.roles, [("gtr".to_string(), Role::Guitar)]);
    }

    #[test]
    fn a_mistake_is_told_and_nothing_is_guessed() {
        for line in [
            "x --bpm",
            "x --bpm fast",
            "x --bpm 5",
            "x --peak 3",
            "x --ride some",
            "x --role voix",
            "x --role a=tuba",
            "x --frobnicate",
            "x --lang de",
        ] {
            assert!(parse(&args(line)).is_err(), "{line}");
        }
        // In the language asked for, wherever it is asked.
        let french = parse(&args("x --frobnicate --lang fr")).err().unwrap();
        let english = parse(&args("x --frobnicate --lang en")).err().unwrap();
        assert!(french.contains("inconnue") && english.contains("unknown"));
    }
}
