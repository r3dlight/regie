//! `regie`: reads the stems of a song and writes a proposed mix beside them.

use regie::mix::{self, Options, Ride, Source};
use regie::output;
use regie::report::{self, Lang};
use regie::roles::{self, Role};
use regie::session::{self, Session, Standing, Why};
use regie::wav;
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
      --bpm <tempo>       tempo du morceau (120 par défaut) ; ne le changez pas ensuite dans l'hôte.
                          Donné, les voix sont calées sur la grille de ce tempo
      --align <%>         part du chemin que les voix font vers la grille (50 par défaut, 0 : aucun)
      --grid 8|16         grille du calage : croches ou doubles croches (16 par défaut)
      --voice <style>     traitement des voix : naturel (par défaut), moderne, vintage, intime, parle
      --amount <%>        dose de ce traitement (100 par défaut, de 0 à 150)
      --tune <%>          part du chemin que les notes font vers leur gamme (50 par défaut, 0 : aucun)
      --no-plugins        ni Tessiture, ni Épure, ni Relief sur les pistes
      --role <mot>=<rôle> rôle des pistes dont le nom contient ce mot. Rôles : voix, choeurs,
                          kick, snare, batterie, basse, guitare, claviers, autre
      --pan <mot>=<place> panoramique des pistes dont le nom contient ce mot : G ou D suivi de
                          0 à 100 (G40, D60), ou C. Les autres pistes se placent autour
      --ride <qui>        suivi du fader : all (toutes les pistes, par défaut), lead (la voix), none
      --ride-depth <%>    ampleur du suivi (100 par défaut, de 50 à 200)
      --no-filters        pas de coupe-bas
      --no-eq             pas de coupes pour dégager la voix et la grosse caisse
      --no-pan            tout au centre
      --no-thin           pas de coupes là où plusieurs pistes s'empilent dans la même bande
      --no-depth          chœurs et claviers aussi brillants que le reste
      --peak <dB>         crête du mix, en dBFS (−6 par défaut)
      --link              laisse le son où il est au lieu de le copier dans le projet
      --project <fichier> remixe de zéro un projet exporté par l'hôte en DAWproject : les pistes
                          actives qui contiennent du son sont mixées, les autres restent telles
                          quelles, et le tempo est celui du projet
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
      --bpm <tempo>       tempo of the song (120 by default); do not change it in the host later.
                          When given, the vocals are put on the grid of that tempo
      --align <%>         share of the way the vocals go to the grid (50 by default, 0 for none)
      --grid 8|16         grid they are put on: eighth or sixteenth notes (16 by default)
      --voice <style>     treatment of the vocals: natural (the default), modern, vintage, intimate,
                          spoken
      --amount <%>        how much of that treatment (100 by default, from 0 to 150)
      --tune <%>          share of the way the notes go to their scale (50 by default, 0 for none)
      --no-plugins        no Tessiture, Épure or Relief on the tracks
      --role <word>=<role> role of the tracks whose name holds this word. Roles: lead, backing,
                          kick, snare, drums, bass, guitar, keys, other
      --pan <word>=<place> pan of the tracks whose name holds this word: L or R followed by
                          0 to 100 (L40, R60), or C. The other tracks are placed around it
      --ride <who>        fader moves: all (every track, the default), lead (the vocal), none
      --ride-depth <%>    how far the moves go (100 by default, from 50 to 200)
      --no-filters        no high-pass filters
      --no-eq             no cuts to make room for the vocal and the kick drum
      --no-pan            everything in the middle
      --no-thin           no cuts where several tracks pile up in the same band
      --no-depth          backing vocals and keys as bright as the rest
      --peak <dB>         peak of the mix, in dBFS (−6 by default)
      --link              leaves the sound where it is instead of copying it into the project
      --project <file>    mixes again from scratch a project the host exported as DAWproject:
                          the active tracks that hold sound are mixed, the others stay as they
                          are, and the tempo is that of the project
      --lang fr|en        language
      --demo <folder>     writes a small synthetic song, badly balanced, to try the tool on
  -h, --help              this help
";

struct Args {
    inputs: Vec<PathBuf>,
    out: Option<PathBuf>,
    bpm: f64,
    /// Whether the tempo was given: the vocals are only put in time against a tempo that was.
    bpm_given: bool,
    align: f64,
    roles: Vec<(String, Role)>,
    /// Pans asked for, by a word of the name of the track.
    pans: Vec<(String, f64)>,
    options: Options,
    link: bool,
    /// A project saved by a host, to mix again from scratch.
    project: Option<PathBuf>,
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
        bpm_given: false,
        align: 0.5,
        roles: Vec::new(),
        pans: Vec::new(),
        options: Options::assisted(),
        link: false,
        project: None,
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
                parsed.bpm_given = true;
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
            "--pan" => {
                let text = value(arg)?;
                let wrong = || {
                    format!(
                        "--pan {text} : {}",
                        lang.pick(
                            "attendu mot=place, la place étant G ou D suivi de 0 à 100 (G40, D60), ou C pour le centre",
                            "expected word=place, the place being L or R followed by 0 to 100 (L40, R60), or C for the centre"
                        )
                    )
                };
                let (word, place) = text.rsplit_once('=').ok_or_else(wrong)?;
                let place = place.trim().to_lowercase();
                let side = match place.chars().next() {
                    Some('l' | 'g') => -1.0,
                    Some('r' | 'd') => 1.0,
                    Some('c') if matches!(place.as_str(), "c" | "centre" | "center") => 0.0,
                    _ => return Err(wrong()),
                };
                let amount = if side == 0.0 {
                    0.0
                } else {
                    place[1..]
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|amount| (0.0..=100.0).contains(amount))
                        .ok_or_else(wrong)?
                };
                parsed.pans.push((word.to_lowercase(), side * amount / 100.0));
            }
            "--ride" => {
                parsed.options.ride = match value(arg)?.as_str() {
                    "none" => Ride::None,
                    "lead" => Ride::Lead,
                    "all" => Ride::All,
                    other => return Err(format!("--ride {other} : lead / all / none")),
                }
            }
            "--align" | "--amount" | "--tune" | "--ride-depth" => {
                let share = number(arg, value(arg)?)? / 100.0;
                let (slot, most, least) = match arg.as_str() {
                    "--align" => (&mut parsed.align, 1.0, 0.0),
                    "--amount" => (&mut parsed.options.amount, regie::chain::MOST, 0.0),
                    "--tune" => (&mut parsed.options.tune, 1.0, 0.0),
                    _ => (&mut parsed.options.ride_depth, 2.0, 0.5),
                };
                if !(least..=most).contains(&share) {
                    return Err(format!(
                        "{arg} : {} {:.0} {} {:.0}",
                        lang.pick("entre", "between"),
                        least * 100.0,
                        lang.pick("et", "and"),
                        most * 100.0
                    ));
                }
                *slot = share;
            }
            "--grid" => {
                parsed.options.per_beat = match value(arg)?.as_str() {
                    "8" => 2,
                    "16" => 4,
                    other => return Err(format!("--grid {other} : 8 / 16")),
                }
            }
            "--voice" => {
                let text = value(arg)?;
                parsed.options.voice = regie::chain::Style::from_key(&text.to_lowercase()).ok_or(format!(
                    "--voice {text} : {}",
                    lang.pick(
                        "naturel, moderne, vintage, intime ou parle",
                        "natural, modern, vintage, intimate or spoken"
                    )
                ))?;
            }
            "--no-plugins" => parsed.options.plugins = false,
            "--no-filters" => parsed.options.filters = false,
            "--no-eq" => parsed.options.masking = false,
            "--no-pan" => parsed.options.pan = false,
            "--no-depth" => parsed.options.depth = false,
            "--no-thin" => parsed.options.build_up = false,
            "--link" => parsed.link = true,
            "--project" => parsed.project = Some(PathBuf::from(value(arg)?)),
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

/// A track to mix, with its role: the one given for a word of its name, or the one its name says.
fn source(args: &Args, name: String, path: PathBuf) -> Source {
    let lower = name.to_lowercase();
    let (read, reading) = roles::read(&name);
    let given = args
        .roles
        .iter()
        .rev()
        .find(|(word, _)| lower.contains(word))
        .map(|(_, role)| *role);
    Source {
        name,
        path,
        role: given.unwrap_or(read),
        near: given.is_none() && reading == roles::Reading::Near,
        pan: args
            .pans
            .iter()
            .rev()
            .find(|(word, _)| lower.contains(word))
            .map(|(_, pan)| *pan),
    }
}

/// Mixes again, from scratch, a project saved by a host as a DAWproject file.
fn run_project(args: &Args, project: &Path) -> Result<(), String> {
    let lang = args.lang;
    let shown = project.display();
    let mut session = Session::open(project).map_err(|error| match error {
        session::Error::File(error) => format!("{shown} : {error}"),
        session::Error::Project(what) => format!(
            "{shown} : {} ({what})",
            lang.pick("ce n'est pas un fichier DAWproject", "not a DAWproject file")
        ),
        session::Error::InSeconds => format!(
            "{shown} : {}",
            lang.pick(
                "son arrangement est compté en secondes, ce qui n'est pas lu",
                "its arrangement is counted in seconds, which is not read"
            )
        ),
    })?;
    let name = project
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = format!("{name} {}", lang.pick("mix Régie", "Régie mix"));
    let out = args.out.clone().unwrap_or_else(|| project.with_file_name(&title));
    // Nothing that is there is written over: the mix goes to a folder of its own.
    let written = out.join(format!("{title}.dawproject"));
    if written.exists() {
        return Err(format!(
            "{} : {}",
            written.display(),
            lang.pick(
                "ce projet existe déjà ; donnez un autre dossier avec -o",
                "this project is already there; give another folder with -o"
            )
        ));
    }
    session.write_stems(&out.join(lang.pick("pistes", "stems")))?;
    let sources: Vec<Source> = session
        .entries
        .iter()
        .filter_map(|entry| Some(source(args, entry.name.clone(), entry.stem.clone()?)))
        .collect();
    // The tempo is that of the project, so the vocals can be put in time against it.
    let bpm = if args.bpm_given { args.bpm } else { session.bpm };
    let mut notes = format!("\n{}\n", lang.pick("Pistes du projet", "Tracks of the project"));
    for entry in &session.entries {
        let what = match &entry.standing {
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
        };
        notes.push_str(&format!("  {} : {what}\n", entry.name));
    }
    notes.push_str(lang.pick(
        "  Master : ses appareils sont gardés, éteints.\n",
        "  Master: its devices are kept, switched off.\n",
    ));
    if sources.is_empty() {
        return Err(format!(
            "{}{notes}",
            lang.pick(
                "Aucune piste active du projet ne contient de son.",
                "No active track of the project holds sound."
            )
        ));
    }
    eprintln!(
        "{} {} {} ({bpm:.1} BPM)…",
        lang.pick("Mixage de", "Mixing"),
        sources.len(),
        lang.pick("pistes", "tracks")
    );
    let options = Options {
        bpm,
        align: args.align,
        ..args.options
    };
    let mix = mix::mix(&sources, &options).map_err(|error| report::mix_error(lang, &error))?;
    session
        .write(&mix, bpm, &written)
        .map_err(|error| format!("{} : {error}", written.display()))?;
    let beside = output::write_beside(&mix, &out, bpm, lang, &notes)?;
    print!("{}{notes}", report::text(lang, &mix, bpm));
    println!("\n{}", lang.pick("Écrit dans", "Written to"));
    for path in std::iter::once(written).chain(beside) {
        println!("  {}", path.display());
    }
    Ok(())
}

fn run(args: &Args) -> Result<(), String> {
    if let Some(project) = &args.project {
        return run_project(args, project);
    }
    let lang = args.lang;
    let files = wav::find(&args.inputs).map_err(|error| error.to_string())?;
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
            source(args, name, std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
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
    let out = args.out.clone().unwrap_or_else(|| output::default_folder(first));
    let title = output::title(first);
    eprintln!(
        "{} {} {}…",
        lang.pick("Lecture de", "Reading"),
        sources.len(),
        lang.pick("pistes", "tracks")
    );
    let options = Options {
        bpm: args.bpm,
        align: if args.bpm_given { args.align } else { 0.0 },
        ..args.options
    };
    let mix = mix::mix(&sources, &options).map_err(|error| report::mix_error(lang, &error))?;
    let written = output::write(&mix, &out, &title, args.bpm, args.link, lang)?;
    print!("{}", report::text(lang, &mix, args.bpm));
    println!("\n{}", lang.pick("Écrit dans", "Written to"));
    for path in written {
        println!("  {}", path.display());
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
    if parsed.help || (parsed.inputs.is_empty() && parsed.project.is_none()) {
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
