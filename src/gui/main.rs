//! `regie-gui`: the window. Drop the stems of a song on it, check what each track is, listen to
//! the mix before and after, and write the project.

mod player;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2,
};
use player::Player;
use regie::dawproject::Band;
use regie::listen::Listener;
use regie::mastering::{self, Reading as Measured, Weight};
use regie::mix::{self, Mix, MixError, Options, Ride, Source, Track};
use regie::reference::{self, Gap, Lever, Profile};
use regie::report::{self, Lang};
use regie::roles::{self, Reading, Role};
use regie::session::{self, Held, Session, Standing};
use regie::wav::Audio;
use regie::{demo, output, wav};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The side of the window where the settings are.
const PANEL: Color32 = Color32::from_rgb(21, 23, 30);
const FACE: Color32 = Color32::from_rgb(17, 19, 24);
const WELL: Color32 = Color32::from_rgb(10, 11, 15);
const CARD: Color32 = Color32::from_rgb(27, 30, 38);
const ROW_HOVER: Color32 = Color32::from_rgb(34, 38, 48);
const LINE: Color32 = Color32::from_rgb(41, 45, 56);
const TEXT: Color32 = Color32::from_rgb(233, 236, 243);
const TEXT_DIM: Color32 = Color32::from_rgb(141, 149, 166);
const BUTTON: Color32 = Color32::from_rgb(44, 49, 61);
const BUTTON_HOVER: Color32 = Color32::from_rgb(58, 64, 79);
const ACCENT: Color32 = Color32::from_rgb(84, 198, 226);
const ACCENT_INK: Color32 = Color32::from_rgb(8, 30, 38);
const GOOD: Color32 = Color32::from_rgb(126, 214, 140);
const WARN: Color32 = Color32::from_rgb(244, 208, 104);
const BAD: Color32 = Color32::from_rgb(240, 84, 72);

/// Widths of the columns of the track table, after the name, which takes what is left.
const ROLE_WIDTH: f32 = 152.0;
const PAN_WIDTH: f32 = 88.0;
const REMOVE_WIDTH: f32 = 26.0;
const SOLO_WIDTH: f32 = 28.0;
const TONES_WIDTH: f32 = 150.0;
const ROW_HEIGHT: f32 = 54.0;
/// Width of the settings beside the tracks.
const SETTINGS_WIDTH: f32 = 318.0;
/// How long the window says that what is heard has just changed.
const SAID: Duration = Duration::from_secs(5);
/// How far the arrow keys and the buttons beside the play button move in the song, in seconds.
const JUMP: f64 = 10.0;
/// Bars of the overview of the song under the tracks.
const OVERVIEW: usize = 480;

/// Widths of the columns that give way when the window is narrow. Under a certain width a track
/// takes two lines: what it is and where it sits, then what was done to it.
struct Columns {
    name: f32,
    fader: f32,
    filters: f32,
    ride: f32,
    stacked: bool,
}

impl Columns {
    fn for_width(width: f32) -> Self {
        let free = width - 14.0 - ROLE_WIDTH - PAN_WIDTH - TONES_WIDTH - SOLO_WIDTH - REMOVE_WIDTH;
        if free < 540.0 {
            let first = (width - 14.0 - ROLE_WIDTH - PAN_WIDTH - SOLO_WIDTH - REMOVE_WIDTH).max(260.0);
            let second = (width - 14.0 - TONES_WIDTH - 8.0).max(240.0);
            let name = (first * 0.55).max(130.0);
            let ride = (second * 0.34).clamp(110.0, 200.0);
            return Self {
                name,
                fader: first - name,
                filters: second - ride,
                ride,
                stacked: true,
            };
        }
        let name = (free * 0.24).clamp(140.0, 340.0);
        let fader = (free * 0.2).clamp(140.0, 230.0);
        let filters = (free * 0.36).clamp(130.0, 460.0);
        Self {
            name,
            fader,
            filters,
            ride: (free - name - fader - filters).max(110.0),
            stacked: false,
        }
    }

    fn height(&self) -> f32 {
        if self.stacked {
            2.0 * ROW_HEIGHT
        } else {
            ROW_HEIGHT
        }
    }
}

fn colour(hex: &str) -> Color32 {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x9a9a9a);
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn mixed(a: Color32, b: Color32, share: f32) -> Color32 {
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * share).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

fn clock(seconds: f64) -> String {
    format!("{}:{:02}", (seconds / 60.0) as u32, (seconds % 60.0) as u32)
}

/// The highest sample of each slice of a mix, for the overview.
fn overview(mix: &Mix, after: bool) -> Vec<f32> {
    let audio = if after { &mix.after } else { &mix.before };
    let frames = audio.frames().max(1);
    (0..OVERVIEW)
        .map(|bar| {
            let (from, to) = (
                bar * frames / OVERVIEW,
                ((bar + 1) * frames / OVERVIEW).max(bar * frames / OVERVIEW + 1),
            );
            audio
                .channels
                .iter()
                .flat_map(|channel| channel[from.min(channel.len())..to.min(channel.len())].iter())
                .fold(0.0f32, |peak, x| peak.max(x.abs()))
        })
        .collect()
}

/// A project of the host, opened to be mixed again from scratch.
struct Opened {
    path: PathBuf,
    session: Arc<Session>,
    /// Where its tracks were laid flat, for the time it is open.
    stems: PathBuf,
    /// The name of the mix and the folder it goes to unless another is chosen.
    title: String,
    out: PathBuf,
    /// The project of the host beside it, if saved after the export.
    stale: Option<PathBuf>,
}

/// What a finished job of the worker hands back.
type Finished<T> = Receiver<T>;

struct App {
    lang: Lang,
    sources: Vec<Source>,
    options: Options,
    bpm: f64,
    /// The tempo the mix shown was worked out at.
    mixed_bpm: f64,
    linked: bool,
    /// Where to write, if the listener chose another place than beside the stems.
    folder: Option<PathBuf>,
    mix: Option<Arc<Mix>>,
    /// The overview of the song, before and after.
    peaks: [Vec<f32>; 2],
    /// Number of the last change to the tracks or the settings, and of the mix being worked out.
    wanted: u64,
    working: Option<(u64, Finished<Result<Mix, MixError>>)>,
    error: Option<String>,
    player: Player,
    picking: Option<Finished<Vec<PathBuf>>>,
    picking_folder: Option<Finished<Option<PathBuf>>>,
    writing: Option<Finished<Result<Vec<PathBuf>, String>>>,
    written: Option<Result<PathBuf, String>>,
    /// The project the tracks come from, when they are not stems.
    project: Option<Opened>,
    opening: Option<(PathBuf, Finished<Result<Opened, String>>)>,
    /// Projects opened since the window came up, to give each a folder of its own for its stems.
    opened: u32,
    /// When the mix heard was last replaced by one made with new settings.
    applied: Option<Instant>,
    /// What the middle of the window shows, and whether the settings stand beside it.
    view: View,
    settings_shown: bool,
    /// The spectrum of each track of the mix shown, and the range it holds sound in.
    tones: Vec<Tones>,
    /// The songs measured so far, and the one the mix is held against.
    references: Vec<Profile>,
    reference: Option<String>,
    /// The mix shown, measured the same way; worked out when a reference needs it.
    mine: Option<Profile>,
    /// The measures for mastering of the mix that is there, and the work that makes them.
    mastered: Option<Mastered>,
    mastered_work: Option<Finished<Option<Mastered>>>,
    /// What is being listened to, and the name it will be kept under.
    listener: Option<Listener>,
    listen_name: String,
    /// A file being chosen, then read and measured, away from the window.
    reference_file: Option<Finished<Option<Result<Profile, String>>>>,
    /// What went wrong with the last reference, if anything.
    reference_note: Option<String>,
    /// The proposals that were turned down, by the reference they came from.
    refused: Vec<(String, Lever)>,
    /// The proposals taken or undone whose mix is still being worked out: true for taken.
    moving: Vec<(Lever, bool)>,
    /// How far each part of the spectrum stood from the reference before its proposal was taken.
    toward_before: [Option<f64>; 4],
    /// The fader moves as they were before a proposal changed them, and the gap it answered.
    ride_taken: Option<(Ride, f64, f64)>,
    /// What is listened to in place of the mix before and after, the work that prepares it, and
    /// whether it is what the player holds.
    hearing: Option<Hearing>,
    hearing_work: Option<Finished<(Hearing, Result<Heard, String>)>>,
    hearing_ready: bool,
}

/// A decision of the mix that can be heard by taking it out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Decision {
    #[default]
    Filters,
    Masking,
    Pan,
    BuildUp,
    Depth,
    Ride,
    Takes,
    Breaths,
    Tight,
    Align,
    Plugins,
    Plate,
    Steady,
    Warmth,
    Tune,
    Master,
}

impl Decision {
    /// The settings with this one decision left out.
    fn without(self, options: &Options) -> Options {
        let mut options = *options;
        match self {
            Decision::Filters => options.filters = false,
            Decision::Masking => options.masking = false,
            Decision::Pan => options.pan = false,
            Decision::BuildUp => options.build_up = false,
            Decision::Depth => options.depth = false,
            Decision::Ride => options.ride = Ride::None,
            Decision::Takes => options.takes = false,
            Decision::Breaths => options.breaths = 0.0,
            Decision::Tight => options.tight = 0.0,
            Decision::Align => options.align = 0.0,
            Decision::Plugins => options.plugins = false,
            Decision::Plate => options.plate = 0.0,
            Decision::Steady => options.steady = 0.0,
            Decision::Warmth => options.warmth = 0.0,
            Decision::Tune => options.tune = 0.0,
            Decision::Master => options.master = regie::chain::Master::Off,
        }
        options
    }

    /// What is left out, after "without".
    fn name(self, lang: Lang) -> &'static str {
        match self {
            Decision::Filters => lang.pick("les coupe-bas", "the high-pass filters"),
            Decision::Masking => lang.pick("la place faite à la voix", "the room made for the vocal"),
            Decision::Pan => lang.pick("les panoramiques", "the pans"),
            Decision::BuildUp => lang.pick("les coupes d'accumulation", "the pile-up cuts"),
            Decision::Depth => lang.pick("la profondeur", "the depth"),
            Decision::Ride => lang.pick("le suivi du fader", "the fader moves"),
            Decision::Takes => lang.pick("le nivelage des prises", "the levelling of the takes"),
            Decision::Breaths => lang.pick("la baisse des respirations", "the dips on the breaths"),
            Decision::Tight => lang.pick("le calage des instruments", "the timing of the instruments"),
            Decision::Align => lang.pick("le calage des voix", "the timing of the vocals"),
            Decision::Plugins => lang.pick("les plugins", "the plugins"),
            Decision::Plate => lang.pick("la réverbe à plaque", "the plate reverb"),
            Decision::Steady => lang.pick("la stabilisation du tremblement", "the steadying of the shaking"),
            Decision::Warmth => lang.pick("la chaleur donnée à la voix", "the warmth given to the voice"),
            Decision::Tune => lang.pick("la justesse", "the tuning"),
            Decision::Master => lang.pick("la bande sur le master", "the tape on the master"),
        }
    }
}

/// What is heard in place of the mix before and after: the mix without one decision against
/// the mix with it, or one track alone as its file is against the same as it enters the mix.
#[derive(Clone, Debug, PartialEq)]
enum Hearing {
    Without(Decision),
    Solo(PathBuf, String),
}

/// The two sounds of a [`Hearing`], the second left out when it is the proposed mix itself.
type Heard = (Arc<Audio>, Option<Arc<Audio>>);

/// What the listener does with a proposal.
#[derive(Clone, Copy)]
enum Act {
    Take(Lever, f64),
    Undo(Lever),
    UndoAll,
    Refuse(Lever),
    Again(Lever),
}

/// What the middle of the window shows under the figures of the mix.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Tracks,
    Remarks,
    Reference,
    Mastering,
}

/// The mix measured for mastering, and the spectrum of the stems as they were beside it.
struct Mastered {
    reading: Measured,
    before: Option<[f32; regie::spectrum::BANDS]>,
}

impl App {
    fn new(context: &eframe::CreationContext<'_>, lang: Lang, inputs: Vec<PathBuf>) -> Self {
        style(&context.egui_ctx);
        // `REGIE_ZOOM` scales the whole window, for a screen it reads too small or too large on.
        if let Some(zoom) = std::env::var("REGIE_ZOOM")
            .ok()
            .and_then(|zoom| zoom.parse::<f32>().ok())
        {
            context.egui_ctx.set_zoom_factor(zoom.clamp(0.5, 2.5));
        }
        let mut app = Self {
            lang,
            sources: Vec::new(),
            options: Options::assisted(),
            bpm: 120.0,
            mixed_bpm: 120.0,
            linked: false,
            folder: None,
            mix: None,
            peaks: [Vec::new(), Vec::new()],
            wanted: 0,
            working: None,
            error: None,
            player: Player::new(),
            picking: None,
            picking_folder: None,
            writing: None,
            written: None,
            project: None,
            opening: None,
            opened: 0,
            applied: None,
            // `REGIE_VIEW` and `REGIE_SETTINGS` say what to start on, to work on the window.
            view: match std::env::var("REGIE_VIEW").as_deref() {
                Ok("remarks") => View::Remarks,
                Ok("reference") => View::Reference,
                Ok("mastering") => View::Mastering,
                _ => View::Tracks,
            },
            settings_shown: std::env::var("REGIE_SETTINGS").map_or(true, |value| value != "0"),
            tones: Vec::new(),
            references: reference::folder().as_deref().map(reference::list).unwrap_or_default(),
            // `REGIE_REFERENCE` names the one to start with, to work on the window.
            reference: std::env::var("REGIE_REFERENCE").ok(),
            mine: None,
            mastered: None,
            mastered_work: None,
            listener: None,
            listen_name: String::new(),
            reference_file: None,
            reference_note: None,
            refused: Vec::new(),
            moving: Vec::new(),
            toward_before: [None; 4],
            ride_taken: None,
            hearing: None,
            hearing_work: None,
            hearing_ready: false,
        };
        // `REGIE_TOWARD` starts with proposals already taken ("0,0,1.5,3"), to work on the window.
        if let Ok(toward) = std::env::var("REGIE_TOWARD") {
            for (gain, said) in app.options.toward.iter_mut().zip(toward.split(',')) {
                *gain = said.trim().parse().unwrap_or(0.0);
            }
        }
        if std::env::var("REGIE_DEMO").is_ok_and(|value| value == "1") {
            app.load_demo(&context.egui_ctx);
        } else if !inputs.is_empty() {
            app.add(&context.egui_ctx, &inputs);
        }
        app
    }

    fn t(&self, fr: &'static str, en: &'static str) -> &'static str {
        self.lang.pick(fr, en)
    }

    /// Forgets the project that was open, and the stems laid flat for it.
    /// Asks to hear `what` in place of the mix before and after; asked again, goes back to them.
    fn hear(&mut self, ctx: &egui::Context, what: Hearing) {
        if self.hearing.as_ref() == Some(&what) {
            return self.unhear();
        }
        self.unhear();
        self.hearing = Some(what);
        self.prepare_hearing(ctx);
    }

    /// Back to the mix before and after.
    fn unhear(&mut self) {
        self.hearing = None;
        self.hearing_work = None;
        self.hearing_ready = false;
        self.player.compare(None);
    }

    /// Works out, away from the window, the two sounds of what is asked to be heard. With a mix
    /// still on its way, this waits for it.
    fn prepare_hearing(&mut self, ctx: &egui::Context) {
        let (Some(what), Some(mix)) = (self.hearing.clone(), self.mix.clone()) else {
            return;
        };
        if !self.fresh() {
            return;
        }
        let (sender, receiver) = channel();
        let options = Options {
            bpm: self.mixed_bpm,
            ..self.options
        };
        let (sources, lang, ctx) = (self.sources.clone(), self.lang, ctx.clone());
        std::thread::spawn(move || {
            let heard: Result<Heard, mix::MixError> = match &what {
                Hearing::Without(decision) => mix::mix(&sources, &decision.without(&options))
                    .map(|other| (Arc::new(mix::matched(&other, &mix)), None)),
                Hearing::Solo(path, _) => {
                    mix::solo(&mix, path).map(|(raw, treated)| (Arc::new(raw), Some(Arc::new(treated))))
                }
            };
            let _ = sender.send((what, heard.map_err(|error| report::mix_error(lang, &error))));
            ctx.request_repaint();
        });
        self.hearing_work = Some(receiver);
    }

    fn close(&mut self) {
        self.unhear();
        self.opening = None;
        if let Some(project) = self.project.take() {
            let _ = std::fs::remove_dir_all(&project.stems);
            self.sources.clear();
            self.folder = None;
        }
    }

    /// Reads a project of the host, away from the window: its tracks are laid flat first.
    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.close();
        self.sources.clear();
        self.folder = None;
        self.changed(ctx);
        self.opened += 1;
        let stems = std::env::temp_dir().join(format!("regie-{}-{}", std::process::id(), self.opened));
        let (sender, receiver) = channel();
        let (lang, ctx, project) = (self.lang, ctx.clone(), path.clone());
        std::thread::spawn(move || {
            let read = || {
                let mut session = Session::open(&project).map_err(|error| error.text(&project, lang))?;
                session.write_stems(&stems)?;
                let (title, out) = session::mix_place(&project, lang);
                Ok(Opened {
                    stale: session::newer_beside(&project),
                    path: project.clone(),
                    session: Arc::new(session),
                    stems: stems.clone(),
                    title,
                    out,
                })
            };
            let result: Result<Opened, String> = read();
            if result.is_err() {
                let _ = std::fs::remove_dir_all(&stems);
            }
            let _ = sender.send(result);
            ctx.request_repaint();
        });
        self.opening = Some((path, receiver));
    }

    /// The tracks of the project just read take the place of what was there.
    fn opened(&mut self, ctx: &egui::Context, project: Opened) {
        let session = &project.session;
        self.sources = session
            .entries
            .iter()
            .filter_map(|entry| {
                let (role, reading) = roles::read(&entry.name);
                Some(Source {
                    name: entry.name.clone(),
                    path: entry.stem.clone()?,
                    role,
                    near: reading == Reading::Near,
                    pan: None,
                    joins: entry.joins.clone(),
                })
            })
            .collect();
        self.bpm = session.bpm;
        if self.sources.is_empty() {
            self.error = Some(format!(
                "{} : {}{}",
                project.path.display(),
                self.t(
                    "aucune piste active de ce projet ne contient de son.",
                    "no active track of this project holds sound."
                ),
                session.notes(self.lang).trim_end()
            ));
            let _ = std::fs::remove_dir_all(&project.stems);
            return;
        }
        self.project = Some(project);
        self.changed(ctx);
    }

    /// The project among what was given, if there is one, or why what is there cannot be read.
    fn project_among(&self, inputs: &[PathBuf]) -> Option<Result<PathBuf, String>> {
        if let Some(project) = inputs.iter().find(|input| session::is_project(input)) {
            return Some(Ok(project.clone()));
        }
        let stems = wav::find(inputs).is_ok_and(|files| !files.is_empty());
        if stems {
            return None;
        }
        let mut host = None;
        for folder in inputs.iter().filter(|input| input.is_dir()) {
            match session::held(folder) {
                Held::Project(project) => return Some(Ok(project)),
                Held::Host(path) => host = Some(path),
                Held::Nothing => {}
            }
        }
        let host = host.or_else(|| {
            inputs
                .iter()
                .find(|input| input.extension().is_some_and(|extension| extension == "bwproject"))
                .cloned()
        })?;
        let name = host.file_name().unwrap_or_default().to_string_lossy();
        Some(Err(match self.lang {
            Lang::Fr => format!(
                "Régie ne lit pas « {name} », le format propre à Bitwig Studio. Dans Bitwig, ouvrez le projet puis File › Export Project…, format DAWproject, et enregistrez le fichier dans le dossier du projet. Rouvrez ensuite ce dossier ici."
            ),
            Lang::En => format!(
                "Régie does not read \"{name}\", the format of Bitwig Studio itself. In Bitwig, open the project, then File › Export Project…, format DAWproject, and save the file in the folder of the project. Then open that folder here again."
            ),
        }))
    }

    /// Adds stems: files, and the WAV files directly inside folders. Those already there are
    /// left alone. A project of the host, or the folder it is in, is opened instead.
    fn add(&mut self, ctx: &egui::Context, inputs: &[PathBuf]) {
        match self.project_among(inputs) {
            Some(Ok(project)) => return self.open(ctx, project),
            Some(Err(why)) => {
                self.error = Some(why);
                return;
            }
            None => {}
        }
        let inputs: Vec<PathBuf> = inputs
            .iter()
            .filter(|input| input.extension().is_none_or(|extension| extension != "bwproject"))
            .cloned()
            .collect();
        let inputs = &inputs[..];
        if self.project.is_some() || self.opening.is_some() {
            // Stems do not go into a project: they take its place.
            if !wav::find(inputs).is_ok_and(|files| !files.is_empty()) {
                return;
            }
            self.close();
        }
        let files = match wav::find(inputs) {
            Ok(files) => files,
            Err(error) => {
                self.error = Some(error.to_string());
                return;
            }
        };
        let before = self.sources.len();
        for path in files {
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            if self.sources.iter().any(|source| source.path == path) {
                continue;
            }
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (role, reading) = roles::read(&name);
            self.sources.push(Source {
                name,
                path,
                role,
                near: reading == Reading::Near,
                pan: None,
                joins: Vec::new(),
            });
        }
        if self.sources.len() == before {
            if before == 0 {
                self.error = Some(
                    self.t("Aucun fichier WAV trouvé à cet endroit.", "No WAV file found there.")
                        .to_string(),
                );
            }
            return;
        }
        self.changed(ctx);
    }

    fn load_demo(&mut self, ctx: &egui::Context) {
        let folder = std::env::temp_dir().join("regie-essai");
        match demo::write(&folder, 48.0) {
            Ok(()) => {
                self.close();
                self.sources.clear();
                self.bpm = demo::BPM;
                self.add(ctx, &[folder]);
            }
            Err(error) => self.error = Some(format!("{} : {error}", folder.display())),
        }
    }

    /// The tracks or the settings changed: the mix is worked out again.
    fn changed(&mut self, ctx: &egui::Context) {
        self.wanted += 1;
        self.written = None;
        self.error = None;
        if self.sources.is_empty() {
            self.mix = None;
            self.player.load(None);
        } else if self.working.is_none() {
            self.start(ctx);
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = channel();
        self.mixed_bpm = self.bpm;
        let options = Options {
            bpm: self.bpm,
            ..self.options
        };
        let (sources, ctx) = (self.sources.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(mix::mix(&sources, &options));
            ctx.request_repaint();
        });
        self.working = Some((self.wanted, receiver));
    }

    /// Takes what the workers have finished.
    fn collect(&mut self, ctx: &egui::Context) {
        if let Some((number, receiver)) = &self.working {
            if let Ok(result) = receiver.try_recv() {
                let current = *number == self.wanted;
                self.working = None;
                if !current {
                    if !self.sources.is_empty() {
                        self.start(ctx);
                    }
                } else {
                    match result {
                        Ok(mix) => {
                            let mix = Arc::new(mix);
                            self.peaks = [overview(&mix, false), overview(&mix, true)];
                            self.mine = None;
                            self.mastered = None;
                            {
                                let (sender, receiver) = channel();
                                let (mix, ctx) = (mix.clone(), ctx.clone());
                                std::thread::spawn(move || {
                                    let _ = sender.send(Measured::of(&mix.after).map(|reading| Mastered {
                                        reading,
                                        before: mastering::tones(&mix.before),
                                    }));
                                    ctx.request_repaint();
                                });
                                self.mastered_work = Some(receiver);
                            }
                            self.tones = mix
                                .tracks
                                .iter()
                                .filter_map(|track| Some((track.path.clone(), track.tones()?, track.range())))
                                .collect();
                            // Said only when a mix was already there to be heard.
                            self.applied = self.mix.as_ref().map(|_| Instant::now());
                            self.player.load(Some(mix.clone()));
                            self.mix = Some(mix);
                            // `REGIE_HEAR` starts on a hearing, to work on the window: a decision
                            // ("plate", "master", "tune") or "solo:" and the name of a track.
                            if let Some(asked) = std::env::var("REGIE_HEAR").ok().filter(|_| self.applied.is_none()) {
                                self.hearing = match asked.as_str() {
                                    "plate" => Some(Hearing::Without(Decision::Plate)),
                                    "master" => Some(Hearing::Without(Decision::Master)),
                                    "tune" => Some(Hearing::Without(Decision::Tune)),
                                    other => other.strip_prefix("solo:").and_then(|name| {
                                        self.sources
                                            .iter()
                                            .find(|source| source.name == name)
                                            .map(|source| Hearing::Solo(source.path.clone(), source.name.clone()))
                                    }),
                                };
                            }
                            // What was listened to is made again from the new mix.
                            self.prepare_hearing(ctx);
                        }
                        Err(error) => {
                            self.unhear();
                            self.error = Some(report::mix_error(self.lang, &error));
                            self.mix = None;
                            self.player.load(None);
                        }
                    }
                }
            }
        }
        if let Some(mastered) = self
            .mastered_work
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            self.mastered_work = None;
            self.mastered = mastered;
        }
        if let Some((what, heard)) = self.hearing_work.as_ref().and_then(|receiver| receiver.try_recv().ok()) {
            self.hearing_work = None;
            if self.hearing.as_ref() == Some(&what) {
                match heard {
                    Ok(heard) => {
                        // The first time, straight to what was asked for: the mix without the
                        // decision, or the track as it enters the mix.
                        if !self.hearing_ready {
                            self.player.set_after(matches!(what, Hearing::Solo(..)));
                        }
                        self.player.compare(Some(heard));
                        self.hearing_ready = true;
                    }
                    Err(error) => {
                        self.unhear();
                        self.error = Some(error);
                    }
                }
            }
        }
        if let Some(result) = self.opening.as_ref().and_then(|(_, receiver)| receiver.try_recv().ok()) {
            self.opening = None;
            match result {
                Ok(project) => self.opened(ctx, project),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(paths) = self.picking.as_ref().and_then(|receiver| receiver.try_recv().ok()) {
            self.picking = None;
            if !paths.is_empty() {
                self.add(ctx, &paths);
            }
        }
        if let Some(folder) = self
            .picking_folder
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            self.picking_folder = None;
            if folder.is_some() {
                self.folder = folder;
                self.written = None;
            }
        }
        if let Some(result) = self.writing.as_ref().and_then(|receiver| receiver.try_recv().ok()) {
            self.writing = None;
            if let (Ok(_), Some(project)) = (&result, &mut self.project) {
                // The next mix of this project goes beside this one, not over it.
                project.out = session::mix_place(&project.path, self.lang).1;
            }
            self.written = Some(result.map(|paths| paths[0].parent().map(Path::to_path_buf).unwrap_or_default()));
        }
    }

    /// Opens the file chooser of the desktop, away from the window so that it keeps drawing.
    fn pick(&mut self, ctx: &egui::Context, folders: bool) {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        let filter = self.t("Pistes WAV ou projet DAWproject", "WAV stems or DAWproject file");
        std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let picked = if folders {
                dialog.pick_folder().map(|folder| vec![folder])
            } else {
                dialog
                    .add_filter(filter, &["wav", "WAV", "wave", "dawproject"])
                    .pick_files()
            };
            let _ = sender.send(picked.unwrap_or_default());
            ctx.request_repaint();
        });
        self.picking = Some(receiver);
    }

    /// Has a song chosen with the file chooser of the desktop, then reads and measures it, all
    /// away from the window.
    fn pick_reference(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = channel();
        let (ctx, lang) = (ctx.clone(), self.lang);
        let filter = self.t("Morceau de référence", "Reference song");
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .add_filter(filter, &["wav", "flac", "mp3", "m4a", "ogg", "opus", "aiff", "aif"])
                .pick_file();
            let measured = picked.map(|path| {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let audio = reference::read(&path, lang)?;
                Profile::of(&name, &audio).ok_or_else(|| too_short(lang, audio.seconds()))
            });
            let _ = sender.send(measured);
            ctx.request_repaint();
        });
        self.reference_file = Some(receiver);
    }

    /// Keeps a reference that was just measured, and holds the mix against it.
    fn keep(&mut self, profile: Profile) {
        if let Some(folder) = reference::folder() {
            if let Err(error) = reference::save(&folder, &profile) {
                self.reference_note = Some(format!("{} : {error}", folder.display()));
            }
        }
        self.references.retain(|known| known.name != profile.name);
        self.reference = Some(profile.name.clone());
        self.references.push(profile);
        self.references.sort_by_key(|profile| profile.name.to_lowercase());
    }

    /// The mix against a song whose mix is liked: choosing or measuring one, then where the two
    /// differ.
    fn against(&mut self, ui: &mut Ui, mix: &Mix) {
        let lang = self.lang;
        if let Some(measured) = self
            .reference_file
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            self.reference_file = None;
            match measured {
                Some(Ok(profile)) => {
                    self.reference_note = None;
                    self.keep(profile);
                }
                Some(Err(message)) => self.reference_note = Some(message),
                None => {}
            }
        }
        if self.listener.as_mut().is_some_and(Listener::failed) {
            self.listener = None;
            self.reference_note = Some(
                self.t(
                    "L'écoute n'a pas pu démarrer : il faut `parec` (PipeWire ou PulseAudio).",
                    "Listening could not start: `parec` is needed (PipeWire or PulseAudio).",
                )
                .to_string(),
            );
        }
        let chosen = self
            .reference
            .as_ref()
            .and_then(|name| self.references.iter().find(|profile| &profile.name == name))
            .cloned();
        if chosen.is_some() && self.mine.is_none() {
            self.mine = Profile::of("mix", &mix.after);
        }
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(caps(self.t("Référence", "Reference")));
                if let Some(listener) = &self.listener {
                    let seconds = listener.seconds();
                    let heard = listener.level(0.3) > 1e-3;
                    let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    let pulse = 0.55 + 0.45 * (ui.input(|input| input.time) * 4.0).sin() as f32;
                    ui.painter()
                        .circle_filled(dot.center(), 5.0, if heard { BAD.gamma_multiply(pulse) } else { TEXT_DIM });
                    ui.label(RichText::new(clock(seconds)).monospace().size(14.0));
                    ui.label(dim(if heard {
                        self.t("Régie écoute ce qui joue…", "Régie is listening to what plays…")
                    } else {
                        self.t(
                            "Rien ne joue pour l'instant : lancez le titre.",
                            "Nothing is playing yet: start the song.",
                        )
                    }));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.listen_name)
                            .hint_text(lang.pick("Nom du titre", "Name of the song"))
                            .desired_width(200.0),
                    );
                    let ready = seconds >= reference::LEAST_SECONDS && !self.listen_name.trim().is_empty();
                    let end = ui.add_enabled(ready, primary(self.t("Terminer et mesurer", "End and measure")));
                    if end.on_disabled_hover_text(self.t(
                        "Il faut un nom et au moins vingt secondes de son.",
                        "A name and at least twenty seconds of sound are needed.",
                    ))
                    .clicked()
                    {
                        if let Some(listener) = self.listener.take() {
                            let audio = listener.stop();
                            match Profile::of(self.listen_name.trim(), &audio) {
                                Some(profile) => {
                                    self.reference_note = None;
                                    self.keep(profile);
                                }
                                None => self.reference_note = Some(too_short(lang, audio.seconds())),
                            }
                        }
                    }
                    if ui.add(ghost(self.t("Annuler", "Cancel"))).clicked() {
                        self.listener = None;
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return;
                }
                if !self.references.is_empty() {
                    let none = self.t("aucune", "none");
                    let mut picked = self.reference.clone();
                    egui::ComboBox::from_id_salt("reference")
                        .selected_text(picked.clone().unwrap_or_else(|| none.to_string()))
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut picked, None, none);
                            for profile in &self.references {
                                ui.selectable_value(&mut picked, Some(profile.name.clone()), &profile.name);
                            }
                        });
                    if picked != self.reference {
                        self.reference = picked;
                    }
                }
                let busy = self.reference_file.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new(self.t("Fichier…", "File…")))
                    .on_hover_text(self.t(
                        "Mesure un morceau dont vous aimez le mix, depuis un fichier (WAV, FLAC, MP3…). Seules ses mesures sont gardées ; elles serviront pour tous vos projets.",
                        "Measures a song whose mix you like, from a file (WAV, FLAC, MP3…). Only its figures are kept; they will serve for all your projects.",
                    ))
                    .clicked()
                {
                    self.pick_reference(ui.ctx());
                }
                if ui
                    .button(self.t("Écouter ce qui joue", "Listen to what plays"))
                    .on_hover_text(self.t(
                        "Mesure le titre que joue l'ordinateur, par exemple en streaming : lancez l'écoute, jouez le titre, puis terminez. Coupez la normalisation du volume dans le lecteur. Le son n'est pas enregistré : seules les mesures sont gardées.",
                        "Measures the song the computer plays, from a streaming service for instance: start listening, play the song, then end. Turn off loudness normalisation in the player. The sound is not recorded: only the figures are kept.",
                    ))
                    .clicked()
                {
                    self.player.set_playing(false);
                    match Listener::start(None) {
                        Ok(listener) => {
                            self.listener = Some(listener);
                            self.listen_name.clear();
                            self.reference_note = None;
                        }
                        Err(_) => {
                            self.reference_note = Some(
                                self.t(
                                    "L'écoute n'a pas pu démarrer : il faut `parec` (PipeWire ou PulseAudio).",
                                    "Listening could not start: `parec` is needed (PipeWire or PulseAudio).",
                                )
                                .to_string(),
                            );
                        }
                    }
                }
                if busy {
                    ui.add(egui::Spinner::new().size(14.0));
                }
                if let Some(note) = &self.reference_note {
                    ui.label(RichText::new(note).color(WARN).size(12.5));
                } else if chosen.is_none() {
                    ui.label(dim(self.t(
                        "Un morceau dont vous aimez le mix, pour y comparer le vôtre : équilibre, largeur, nuances.",
                        "A song whose mix you like, to hold yours against: balance, width, dynamics.",
                    )));
                }
                if let Some(profile) = &chosen {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(ghost(self.t("Oublier", "Forget")))
                            .on_hover_text(self.t(
                                "Retire cette référence de celles qui sont gardées.",
                                "Takes this reference off those that are kept.",
                            ))
                            .clicked()
                        {
                            if let Some(folder) = reference::folder() {
                                let _ = reference::remove(&folder, &profile.name);
                            }
                            self.references.retain(|known| known.name != profile.name);
                            self.reference = None;
                        }
                    });
                }
            });
            let (Some(reference), Some(mine)) = (&chosen, &self.mine.clone()) else {
                if chosen.is_some() {
                    ui.label(dim(self.t(
                        "Le mix est trop court pour y être comparé (vingt secondes au moins).",
                        "The mix is too short to be held against it (twenty seconds at least).",
                    )));
                }
                return;
            };
            let gap = Gap::between(mine, reference);
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 22.0;
                gap_chart(ui, lang, &gap);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    for (name, tip, mix_value, reference_value, unit) in [
                        (
                            self.t("Largeur", "Width"),
                            self.t(
                                "Ce qui diffère entre gauche et droite, face à ce qu'elles ont en commun. Plus le chiffre est haut, plus le mix est large.",
                                "What differs between left and right, against what they share. The higher the figure, the wider the mix.",
                            ),
                            mine.width_db,
                            reference.width_db,
                            "dB",
                        ),
                        (
                            self.t("Nuances", "Dynamics"),
                            self.t(
                                "De combien le volume varie au fil du morceau, des passages calmes aux passages forts.",
                                "How far the loudness ranges along the song, from the quiet parts to the loud ones.",
                            ),
                            mine.range_lu,
                            reference.range_lu,
                            "LU",
                        ),
                        (
                            self.t("Crêtes", "Peaks"),
                            self.t(
                                "De combien les crêtes dépassent le volume moyen. Un master dense en a peu ; un mix avant mastering en a davantage, c'est attendu.",
                                "How far the peaks stand above the loudness. A dense master has little; a mix before mastering has more, as expected.",
                            ),
                            mine.crest_db,
                            reference.crest_db,
                            "dB",
                        ),
                    ] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let label = ui.add_sized(
                                vec2(70.0, 18.0),
                                egui::Label::new(RichText::new(name).color(TEXT_DIM).size(13.0)).sense(Sense::hover()),
                            );
                            label.on_hover_text(tip);
                            // Left and right the same: there is no width to give a figure for.
                            let said = |value: f64| {
                                if unit == "dB" && value <= -50.0 {
                                    "mono".to_string()
                                } else {
                                    format!("{} {unit}", lang.plain(value))
                                }
                            };
                            ui.label(RichText::new(said(mix_value)).font(medium(14.0)));
                            ui.label(dim(format!("· {} {}", lang.pick("réf.", "ref."), said(reference_value))));
                        });
                    }
                });
            });
            {
                {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.add_space(10.0);
                    let advice = gap.advice(lang, mine, reference);
                    if advice.is_empty() {
                        ui.label(
                            RichText::new(self.t(
                                "Le mix est proche de la référence partout.",
                                "The mix is close to the reference everywhere.",
                            ))
                            .color(GOOD)
                            .size(13.0),
                        );
                    }
                    for line in advice {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.0, WARN);
                            ui.label(RichText::new(line).size(13.0));
                        });
                    }
                    // What could be done about it. Each proposal says where it stands: to decide,
                    // being worked into the mix, in the mix (and how to take it back), or turned down.
                    let proposals = gap.proposals(lang, mine, reference);
                    let fresh = self.fresh();
                    if fresh {
                        self.moving.clear();
                    }
                    let mut act: Option<Act> = None;
                    let rows: Vec<_> = [Lever::Tone(0), Lever::Tone(1), Lever::Tone(2), Lever::Tone(3), Lever::Ride]
                        .into_iter()
                        .filter_map(|lever| {
                            let proposal = proposals.iter().find(|proposal| proposal.lever == lever).cloned();
                            let taken = match lever {
                                Lever::Tone(zone) => Some(self.options.toward[zone]).filter(|gain| *gain != 0.0),
                                Lever::Ride => self.ride_taken.map(|(_, was, _)| self.options.ride_depth - was),
                            };
                            let moving = self.moving.iter().find(|(moved, _)| *moved == lever).map(|(_, taking)| *taking);
                            let refused = self.refused.iter().any(|(name, turned)| name == &reference.name && *turned == lever);
                            (proposal.is_some() || taken.is_some() || moving.is_some())
                                .then_some((lever, proposal, taken, moving, refused))
                        })
                        .collect();
                    if !rows.is_empty() {
                        let count = |wanted: &dyn Fn(&(Lever, Option<reference::Proposal>, Option<f64>, Option<bool>, bool)) -> bool| {
                            rows.iter().filter(|row| wanted(row)).count()
                        };
                        let busy = count(&|row| row.3.is_some());
                        let done = count(&|row| row.3.is_none() && row.2.is_some());
                        let open = count(&|row| row.3.is_none() && row.2.is_none() && !row.4);
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(caps(self.t("Pour s'en rapprocher", "To come closer to it")));
                            if open > 0 {
                                chip(ui, &format!("{open} {}", self.t("à décider", "to decide")), ACCENT, false);
                            }
                            if busy > 0 {
                                chip(ui, &format!("{busy} {}", self.t("en cours", "in progress")), WARN, false);
                            }
                            if done > 0 {
                                chip(ui, &format!("{done} {}", self.t("dans le mix", "in the mix")), GOOD, false);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().button_padding = vec2(8.0, 2.0);
                                if done + busy > 0
                                    && ui
                                        .add_enabled(fresh, ghost(self.t("Tout annuler", "Undo all")))
                                        .on_hover_text(self.t(
                                            "Retire du mix tout ce qui a été appliqué ici.",
                                            "Takes out of the mix all that was applied here.",
                                        ))
                                        .clicked()
                                {
                                    act = Some(Act::UndoAll);
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if fresh {
                                ui.label(dim(self.t(
                                    "Chaque proposition se prend ou se laisse. Ce qui est appliqué s'entend aussitôt, se remesure, et s'annule quand vous voulez.",
                                    "Each proposal is yours to take or leave. What is applied is heard at once, measured again, and undone whenever you like.",
                                )));
                            } else {
                                ui.add(egui::Spinner::new().size(12.0).color(WARN));
                                ui.label(RichText::new(self.t(
                                    "Le mix se recalcule avec vos choix : l'écart à la référence sera remesuré dans un instant.",
                                    "The mix is being worked out with your choices: the gap to the reference will be measured again in a moment.",
                                )).size(13.0).color(WARN));
                            }
                        });
                        ui.add_space(2.0);
                    }
                    let apart = |value: f64, unit: &str| {
                        if value.abs() < 0.5 {
                            self.t("au niveau de la référence", "level with the reference").to_string()
                        } else {
                            format!(
                                "{} {unit} {}",
                                lang.plain(value.abs()),
                                if value > 0.0 {
                                    self.t("de plus que la référence", "more than the reference")
                                } else {
                                    self.t("de moins que la référence", "less than the reference")
                                }
                            )
                        }
                    };
                    for (lever, proposal, taken, moving, refused) in &rows {
                        let (lever, refused) = (*lever, *refused);
                        let (tint, word) = match (moving, taken, refused) {
                            (Some(true), _, _) => (WARN, self.t("Application…", "Applying…")),
                            (Some(false), _, _) => (WARN, self.t("Annulation…", "Undoing…")),
                            (None, Some(_), _) => (GOOD, self.t("Dans le mix", "In the mix")),
                            (None, None, true) => (TEXT_DIM, self.t("Refusée", "Turned down")),
                            (None, None, false) => (ACCENT, self.t("Proposée", "Proposed")),
                        };
                        let title = match (taken, lever) {
                            (Some(gain), Lever::Tone(_)) => format!(
                                "{}, {} dB {}",
                                lever.name(lang),
                                lang.signed(*gain),
                                self.t("sur toutes les pistes", "on every track")
                            ),
                            (Some(depth), Lever::Ride) => format!("{}, {:+.0} %", lever.name(lang), depth * 100.0),
                            (None, _) => proposal.as_ref().map_or_else(|| lever.name(lang).to_string(), |proposal| proposal.text.clone()),
                        };
                        let (now, before, unit) = match lever {
                            Lever::Tone(zone) => (gap.zone(mine, reference, zone), self.toward_before[zone], "dB"),
                            Lever::Ride => (gap.range_lu, self.ride_taken.map(|(_, _, gap)| gap), "LU"),
                        };
                        let detail = match (moving, taken, before) {
                            (Some(_), _, _) => self.t("L'écart sera remesuré dès que le mix est prêt.", "The gap will be measured again once the mix is ready.").to_string(),
                            (None, Some(_), Some(before)) => format!(
                                "{} {} · {} {}",
                                self.t("Avant :", "Before:"),
                                apart(before, unit),
                                self.t("maintenant :", "now:"),
                                apart(now, unit)
                            ),
                            _ => format!("{} {}", self.t("Écart mesuré :", "Gap measured:"), apart(now, unit)),
                        };
                        let settled = moving.is_none() && taken.is_some();
                        egui::Frame::new()
                            .fill(if settled { mixed(WELL, GOOD, 0.07) } else { WELL })
                            .stroke(Stroke::new(1.0_f32, mixed(WELL, tint, if refused { 0.0 } else { 0.4 })))
                            .corner_radius(9.0)
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.allocate_ui_with_layout(
                                    vec2(ui.available_width(), 38.0),
                                    Layout::right_to_left(Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.spacing_mut().button_padding = vec2(12.0, 4.0);
                                        if moving.is_some() {
                                            // Nothing to press while the mix is being worked out.
                                        } else if taken.is_some() {
                                            let undo = ui.button(self.t("Annuler", "Undo")).on_hover_text(self.t(
                                                "Retire ce changement du mix : il revient comme avant.",
                                                "Takes this change out of the mix: it comes back as it was.",
                                            ));
                                            if undo.clicked() {
                                                act = Some(Act::Undo(lever));
                                            }
                                            if let Some(proposal) = proposal {
                                                let more = match lever {
                                                    Lever::Tone(_) => format!("{} {} dB", self.t("Encore", "Another"), lang.signed(proposal.change)),
                                                    Lever::Ride => format!("{} {:+.0} %", self.t("Encore", "Another"), proposal.change * 100.0),
                                                };
                                                let again = ui.button(more).on_hover_text(self.t(
                                                    "Il reste un écart : un pas de plus dans le même sens, remesuré ensuite.",
                                                    "A gap is left: one more step the same way, measured again afterwards.",
                                                ));
                                                if again.clicked() {
                                                    act = Some(Act::Take(lever, proposal.change));
                                                }
                                            }
                                        } else if refused {
                                            if ui.add(ghost(self.t("Reproposer", "Propose again"))).clicked() {
                                                act = Some(Act::Again(lever));
                                            }
                                        } else if let Some(proposal) = proposal {
                                            let refuse = ui.button(self.t("Refuser", "Turn down")).on_hover_text(self.t(
                                                "Laisse le mix tel quel sur ce point ; la proposition reste là, grisée, si vous changez d'avis.",
                                                "Leaves the mix as it is on this point; the proposal stays here, greyed, should you change your mind.",
                                            ));
                                            if refuse.clicked() {
                                                act = Some(Act::Refuse(lever));
                                            }
                                            let apply = ui.add(primary(self.t("Appliquer", "Apply"))).on_hover_text(self.t(
                                                "Refait le mix avec ce changement. Vous l'entendez aussitôt, et un bouton « Annuler » le retire.",
                                                "Works the mix out again with this change. You hear it at once, and an \"Undo\" button takes it back.",
                                            ));
                                            if apply.clicked() {
                                                act = Some(Act::Take(lever, proposal.change));
                                            }
                                        }
                                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 12.0;
                                            // Where the proposal stands, always in the same place.
                                            let (badge, _) = ui.allocate_exact_size(vec2(112.0, 24.0), Sense::hover());
                                            ui.painter().rect_filled(badge, 12.0, mixed(WELL, tint, 0.2));
                                            let mark = pos2(badge.left() + 14.0, badge.center().y);
                                            if moving.is_some() {
                                                egui::Spinner::new().color(tint).paint_at(ui, Rect::from_center_size(mark, vec2(11.0, 11.0)));
                                            } else if settled {
                                                let tick = vec![mark + vec2(-4.0, 0.0), mark + vec2(-1.0, 3.5), mark + vec2(4.5, -3.5)];
                                                ui.painter().add(Shape::line(tick, Stroke::new(1.8_f32, tint)));
                                            } else {
                                                ui.painter().circle_filled(mark, 3.5, tint);
                                            }
                                            ui.painter().text(
                                                pos2(badge.left() + 27.0, badge.center().y),
                                                Align2::LEFT_CENTER,
                                                word,
                                                medium(12.0),
                                                mixed(TEXT, tint, 0.5),
                                            );
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 1.0;
                                                let ink = if refused && !settled { TEXT_DIM } else { TEXT };
                                                ui.add(egui::Label::new(RichText::new(&title).size(13.5).color(ink)).truncate());
                                                ui.add(egui::Label::new(RichText::new(&detail).size(12.0).color(TEXT_DIM)).truncate());
                                            });
                                        });
                                    },
                                );
                            });
                    }
                    let undo = |app: &mut Self, lever: Lever| {
                        match lever {
                            Lever::Tone(zone) => {
                                app.options.toward[zone] = 0.0;
                                app.toward_before[zone] = None;
                            }
                            Lever::Ride => {
                                if let Some((ride, depth, _)) = app.ride_taken.take() {
                                    app.options.ride = ride;
                                    app.options.ride_depth = depth;
                                }
                            }
                        }
                        app.moving.retain(|(moved, _)| *moved != lever);
                        app.moving.push((lever, false));
                    };
                    match act {
                        Some(Act::Take(lever, change)) => {
                            match lever {
                                Lever::Tone(zone) => {
                                    if self.options.toward[zone] == 0.0 {
                                        self.toward_before[zone] = Some(gap.zone(mine, reference, zone));
                                    }
                                    let most = mix::TOWARD_MOST;
                                    self.options.toward[zone] = (self.options.toward[zone] + change).clamp(-most, most);
                                }
                                Lever::Ride => {
                                    if self.ride_taken.is_none() {
                                        self.ride_taken = Some((self.options.ride, self.options.ride_depth, gap.range_lu));
                                    }
                                    if self.options.ride == Ride::None {
                                        self.options.ride = Ride::Lead;
                                    }
                                    self.options.ride_depth = (self.options.ride_depth + change).clamp(0.5, 2.0);
                                }
                            }
                            self.moving.retain(|(moved, _)| *moved != lever);
                            self.moving.push((lever, true));
                            self.changed(ui.ctx());
                        }
                        Some(Act::Undo(lever)) => {
                            undo(self, lever);
                            self.changed(ui.ctx());
                        }
                        Some(Act::UndoAll) => {
                            for (lever, _, taken, _, _) in &rows {
                                if taken.is_some() {
                                    undo(self, *lever);
                                }
                            }
                            self.changed(ui.ctx());
                        }
                        Some(Act::Refuse(lever)) => self.refused.push((reference.name.clone(), lever)),
                        Some(Act::Again(lever)) => self
                            .refused
                            .retain(|(name, refused)| !(name == &reference.name && *refused == lever)),
                        None => {}
                    }
                }
            }
        });
        ui.add_space(8.0);
    }

    fn out_folder(&self) -> Option<PathBuf> {
        self.folder
            .clone()
            .or_else(|| self.project.as_ref().map(|project| project.out.clone()))
            .or_else(|| self.sources.first().map(|source| output::default_folder(&source.path)))
    }

    fn write(&mut self, ctx: &egui::Context) {
        let (Some(mix), Some(folder), Some(first)) = (self.mix.clone(), self.out_folder(), self.sources.first()) else {
            return;
        };
        let (sender, receiver) = channel();
        if let Some(project) = &self.project {
            let (session, title, bpm, lang, ctx) = (
                project.session.clone(),
                project.title.clone(),
                self.bpm,
                self.lang,
                ctx.clone(),
            );
            std::thread::spawn(move || {
                let _ = sender.send(session.write_all(&mix, bpm, &folder, &title, lang));
                ctx.request_repaint();
            });
            self.writing = Some(receiver);
            self.written = None;
            return;
        }
        let (title, bpm, linked, lang, ctx) = (
            output::title(&first.path),
            self.bpm,
            self.linked,
            self.lang,
            ctx.clone(),
        );
        std::thread::spawn(move || {
            let _ = sender.send(output::write(&mix, &folder, &title, bpm, linked, lang));
            ctx.request_repaint();
        });
        self.writing = Some(receiver);
        self.written = None;
    }

    /// Whether the mix shown is the one of the tracks and settings as they are now.
    fn fresh(&self) -> bool {
        self.working.is_none() && self.mix.is_some()
    }
}

/// A name for the font of titles, buttons and figures that matter: a heavier cut of the text font.
fn medium(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("medium".into()))
}

/// The fonts of the window: Fira Sans if the system has it, otherwise what it has that is close,
/// otherwise those of egui.
fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut load = |name: &str, paths: &[&str]| -> bool {
        let Some(bytes) = paths.iter().find_map(|path| std::fs::read(path).ok()) else {
            return false;
        };
        fonts
            .font_data
            .insert(name.to_string(), Arc::new(egui::FontData::from_owned(bytes)));
        true
    };
    let text = load(
        "text",
        &[
            "/usr/share/fonts/opentype/fira/FiraSans-Regular.otf",
            "/usr/share/fonts/truetype/lato/Lato-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ],
    );
    let heavy = load(
        "heavy",
        &[
            "/usr/share/fonts/opentype/fira/FiraSans-Medium.otf",
            "/usr/share/fonts/truetype/lato/Lato-Semibold.ttf",
        ],
    );
    let figures = load(
        "figures",
        &[
            "/usr/share/fonts/opentype/fira/FiraMono-Regular.otf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        ],
    );
    let mut proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if text {
        proportional.insert(0, "text".to_string());
    }
    let mut titles = proportional.clone();
    if heavy {
        titles.insert(0, "heavy".to_string());
    }
    fonts.families.insert(egui::FontFamily::Proportional, proportional);
    fonts.families.insert(egui::FontFamily::Name("medium".into()), titles);
    if figures {
        if let Some(monospace) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            monospace.insert(0, "figures".to_string());
        }
    }
    ctx.set_fonts(fonts);
}

fn style(ctx: &egui::Context) {
    fonts(ctx);
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = FACE;
    style.visuals.window_fill = CARD;
    style.visuals.window_stroke = Stroke::new(1.0_f32, LINE);
    style.visuals.window_corner_radius = 10.0.into();
    style.visuals.menu_corner_radius = 10.0.into();
    style.visuals.extreme_bg_color = WELL;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = mixed(CARD, ACCENT, 0.4);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    style.visuals.popup_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    for (widgets, fill) in [
        (&mut style.visuals.widgets.inactive, BUTTON),
        (&mut style.visuals.widgets.hovered, BUTTON_HOVER),
        (&mut style.visuals.widgets.active, BUTTON_HOVER),
        (&mut style.visuals.widgets.open, BUTTON_HOVER),
    ] {
        widgets.bg_fill = fill;
        widgets.weak_bg_fill = fill;
        widgets.bg_stroke = Stroke::NONE;
        widgets.fg_stroke = Stroke::new(1.0_f32, TEXT);
        widgets.corner_radius = 8.0.into();
        widgets.expansion = 0.0;
    }
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(13.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.combo_width = ROLE_WIDTH - 12.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.dormant_background_opacity = 0.0;
    style.spacing.scroll.active_background_opacity = 0.0;
    style.spacing.scroll.dormant_handle_opacity = 0.35;
    style.interaction.tooltip_delay = 0.35;
    for (text_style, size) in [
        (egui::TextStyle::Body, 14.5),
        (egui::TextStyle::Button, 14.5),
        (egui::TextStyle::Small, 12.0),
        (egui::TextStyle::Heading, 21.0),
        (egui::TextStyle::Monospace, 13.0),
    ] {
        let family = if text_style == egui::TextStyle::Monospace {
            egui::FontFamily::Monospace
        } else {
            egui::FontFamily::Proportional
        };
        style.text_styles.insert(text_style, FontId::new(size, family));
    }
    ctx.set_style(style);
}

/// A text with the signs of sharp and flat written as the fonts of the window have them.
fn plain(text: String) -> String {
    text.replace('♯', "#").replace('♭', "b")
}

fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(TEXT_DIM).size(12.5)
}

/// A title in small capitals, over a group of settings or a column.
fn caps(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .font(medium(11.0))
        .extra_letter_spacing(0.9)
        .color(TEXT_DIM)
}

/// The box a group of things sits in.
fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(10.0)
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(egui::Margin::symmetric(14, 12))
}

fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).font(medium(14.5)).color(ACCENT_INK)).fill(ACCENT)
}

/// A button that only shows its box under the pointer.
fn ghost(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(TEXT_DIM)).fill(Color32::TRANSPARENT)
}

/// The mark of Régie: three faders, and the line of an automation through their caps.
/// Drawn in a square; the same drawing as `packaging/regie.svg`, on its grid of 64.
fn logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    let unit = size / 64.0;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * unit;
    painter.rect_filled(rect, 15.0 * unit, Color32::from_rgb(21, 26, 36));
    painter.rect_stroke(
        rect,
        15.0 * unit,
        Stroke::new(1.0_f32, Color32::from_rgb(49, 58, 76)),
        StrokeKind::Inside,
    );
    for x in LOGO_SLOTS {
        painter.line_segment(
            [at(x, 15.0), at(x, 49.0)],
            Stroke::new(3.5 * unit, Color32::from_rgb(47, 54, 68)),
        );
    }
    let curve: Vec<Pos2> = logo_curve().into_iter().map(|(x, y)| at(x, y)).collect();
    painter.add(Shape::line(
        curve,
        Stroke::new(2.0 * unit, mixed(Color32::from_rgb(21, 26, 36), ACCENT, 0.6)),
    ));
    for (index, (x, y)) in LOGO_SLOTS.into_iter().zip(LOGO_CAPS).enumerate() {
        let cap = Rect::from_center_size(at(x, y), vec2(15.0, 8.0) * unit);
        painter.rect_filled(cap, 3.0 * unit, if index == 1 { ACCENT } else { TEXT });
    }
}

/// Where the three faders of the mark stand, and how high their caps are, on a grid of 64.
const LOGO_SLOTS: [f32; 3] = [18.0, 32.0, 46.0];
const LOGO_CAPS: [f32; 3] = [38.0, 22.0, 31.0];

/// The line through the caps of the mark, from edge to edge, as points on a grid of 64.
fn logo_curve() -> Vec<(f32, f32)> {
    let through = [
        (4.0f32, 43.0f32),
        (18.0, 38.0),
        (32.0, 22.0),
        (46.0, 31.0),
        (60.0, 25.0),
    ];
    let mut points = Vec::new();
    for index in 0..through.len() - 1 {
        let (p0, p1, p2, p3) = (
            through[index.saturating_sub(1)],
            through[index],
            through[index + 1],
            through[(index + 2).min(through.len() - 1)],
        );
        for step in 0..12 {
            let t = step as f32 / 12.0;
            // A spline that goes through its points (Catmull and Rom).
            let blend = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            points.push((blend(p0.0, p1.0, p2.0, p3.0), blend(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    points.push(through[through.len() - 1]);
    points
}

/// The mark as the picture of the window, for the desktops that show one.
fn icon() -> egui::IconData {
    const SIZE: usize = 128;
    const FINE: usize = 3;
    let unit = SIZE as f32 / 64.0;
    // How far a point is inside a box with round corners: positive inside.
    let inside = |x: f32, y: f32, centre: (f32, f32), half: (f32, f32), round: f32| -> f32 {
        let (dx, dy) = (
            (x - centre.0).abs() - half.0 + round,
            (y - centre.1).abs() - half.1 + round,
        );
        round - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0))
    };
    let curve = logo_curve();
    let to_curve = |x: f32, y: f32| -> f32 {
        curve
            .windows(2)
            .map(|pair| {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let (ux, uy) = (bx - ax, by - ay);
                let along = (((x - ax) * ux + (y - ay) * uy) / (ux * ux + uy * uy).max(1e-6)).clamp(0.0, 1.0);
                (x - ax - ux * along).hypot(y - ay - uy * along)
            })
            .fold(f32::INFINITY, f32::min)
    };
    let colour = |x: f32, y: f32| -> [f32; 4] {
        if inside(x, y, (32.0, 32.0), (32.0, 32.0), 15.0) < 0.0 {
            return [0.0; 4];
        }
        for (index, (slot, cap)) in LOGO_SLOTS.into_iter().zip(LOGO_CAPS).enumerate() {
            if inside(x, y, (slot, cap), (7.5, 4.0), 3.0) >= 0.0 {
                return if index == 1 {
                    [84.0, 198.0, 226.0, 255.0]
                } else {
                    [232.0, 235.0, 242.0, 255.0]
                };
            }
        }
        if to_curve(x, y) <= 1.0 {
            return [59.0, 129.0, 150.0, 255.0];
        }
        if LOGO_SLOTS
            .into_iter()
            .any(|slot| inside(x, y, (slot, 32.0), (1.75, 18.75), 1.75) >= 0.0)
        {
            return [47.0, 54.0, 68.0, 255.0];
        }
        if inside(x, y, (32.0, 32.0), (31.3, 31.3), 14.3) < 0.0 {
            return [49.0, 58.0, 76.0, 255.0];
        }
        [21.0, 26.0, 36.0, 255.0]
    };
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for row in 0..SIZE {
        for column in 0..SIZE {
            let mut sum = [0.0f32; 4];
            for fine in 0..FINE * FINE {
                let x = (column as f32 + ((fine % FINE) as f32 + 0.5) / FINE as f32) / unit;
                let y = (row as f32 + ((fine / FINE) as f32 + 0.5) / FINE as f32) / unit;
                let sample = colour(x, y);
                // Colours weigh by how much of the point they cover.
                for (total, value) in sum.iter_mut().zip([
                    sample[0] * sample[3] / 255.0,
                    sample[1] * sample[3] / 255.0,
                    sample[2] * sample[3] / 255.0,
                    sample[3],
                ]) {
                    *total += value;
                }
            }
            let count = (FINE * FINE) as f32;
            let alpha = sum[3] / count;
            for value in &sum[..3] {
                rgba.push(if alpha > 0.0 {
                    (value / count * 255.0 / alpha).round() as u8
                } else {
                    0
                });
            }
            rgba.push(alpha.round() as u8);
        }
    }
    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

/// A choice between a few words, side by side in one box. Returns the one clicked.
fn segmented<T: Copy + PartialEq>(ui: &mut Ui, current: T, choices: &[(T, &str)]) -> Option<T> {
    let (pad, height, gap): (f32, f32, f32) = (11.0, 27.0, 2.0);
    let galleys: Vec<_> = choices
        .iter()
        .map(|(value, label)| {
            let (font, ink) = if *value == current {
                (medium(13.5), ACCENT_INK)
            } else {
                (FontId::proportional(13.5), TEXT_DIM)
            };
            ui.painter().layout_no_wrap(label.to_string(), font, ink)
        })
        .collect();
    // The choices are drawn closer together when the place is short of room for them.
    let gaps = gap * (choices.len().saturating_sub(1)) as f32 + 2.0 * gap;
    let words: f32 = galleys.iter().map(|galley| galley.size().x).sum();
    let pad = ((ui.available_width() - words - gaps) / (2.0 * choices.len().max(1) as f32)).clamp(4.0, pad);
    let width: f32 = words + 2.0 * pad * choices.len() as f32 + gaps;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height + 2.0 * gap), Sense::click());
    let pointer = response.hover_pos();
    ui.painter().rect_filled(rect, 9.0, WELL);
    let mut clicked = None;
    let mut left = rect.left() + gap;
    for ((value, _), galley) in choices.iter().zip(galleys) {
        let part = Rect::from_min_size(pos2(left, rect.top() + gap), vec2(galley.size().x + 2.0 * pad, height));
        left = part.right() + gap;
        let chosen = *value == current;
        let under = pointer.is_some_and(|pointer| part.contains(pointer));
        if chosen {
            ui.painter().rect_filled(part, 7.0, ACCENT);
        } else if under {
            ui.painter().rect_filled(part, 7.0, BUTTON);
        }
        let ink = if chosen { ACCENT_INK } else { TEXT_DIM };
        ui.painter().galley(part.center() - galley.size() * 0.5, galley, ink);
        if under && !chosen && response.clicked() {
            clicked = Some(*value);
        }
    }
    clicked
}

/// The views of a panel as tabs on a line: the one shown is underlined, and each may carry a
/// small mark that says what it holds.
fn tabs<T: Copy + PartialEq>(ui: &mut Ui, current: T, choices: &[(T, &str, Option<(String, Color32)>)]) -> Option<T> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (value, label, mark) in choices {
            let chosen = *value == current;
            let font = if chosen {
                medium(14.5)
            } else {
                FontId::proportional(14.5)
            };
            let text = ui.painter().layout_no_wrap(label.to_string(), font.clone(), TEXT);
            let mark = mark.as_ref().map(|(said, tint)| {
                let ink = mixed(TEXT, *tint, 0.45);
                (ui.painter().layout_no_wrap(said.clone(), medium(11.0), ink), *tint, ink)
            });
            let width = 24.0 + text.size().x + mark.as_ref().map_or(0.0, |(said, _, _)| said.size().x + 19.0);
            let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            let ink = if chosen {
                TEXT
            } else if response.hovered() {
                mixed(TEXT, TEXT_DIM, 0.4)
            } else {
                TEXT_DIM
            };
            let painter = ui.painter();
            if response.hovered() && !chosen {
                painter.rect_filled(rect.shrink2(vec2(0.0, 4.0)), 7.0, CARD);
            }
            painter.text(
                pos2(rect.left() + 12.0, rect.center().y - 1.0),
                Align2::LEFT_CENTER,
                label,
                font,
                ink,
            );
            if let Some((said, tint, ink)) = mark {
                let pill = Rect::from_min_size(
                    pos2(rect.left() + 12.0 + text.size().x + 8.0, rect.center().y - 10.0),
                    vec2(said.size().x + 11.0, 18.0),
                );
                painter.rect_filled(pill, 9.0, mixed(CARD, tint, 0.22));
                painter.galley(pill.center() - said.size() * 0.5, said, ink);
            }
            if chosen {
                let under = Rect::from_min_max(
                    pos2(rect.left() + 8.0, rect.bottom() - 3.0),
                    pos2(rect.right() - 8.0, rect.bottom()),
                );
                painter.rect_filled(under, 1.5, ACCENT);
            }
            if response.clicked() && !chosen {
                clicked = Some(*value);
            }
        }
    });
    clicked
}

/// Says which decision the next setting stands for, for it to offer to be heard without.
fn hears(ui: &Ui, decision: Decision) {
    ui.data_mut(|data| data.insert_temp(egui::Id::new("hear-next"), decision));
}

/// A pair of headphones.
fn headphones(painter: &egui::Painter, centre: Pos2, ink: Color32) {
    let band: Vec<Pos2> = (0..=12)
        .map(|step| {
            let angle = std::f32::consts::PI * (1.0 + step as f32 / 12.0);
            centre + vec2(6.0 * angle.cos(), 1.0 + 6.5 * angle.sin())
        })
        .collect();
    painter.add(Shape::line(band, Stroke::new(1.5_f32, ink)));
    for side in [-1.0, 1.0] {
        let cup = Rect::from_center_size(centre + vec2(side * 6.0, 3.5), vec2(3.6, 6.5));
        painter.rect_filled(cup, 1.5, ink);
    }
}

/// The button, after the name of a setting, that plays the mix without it; nothing if the
/// setting did not say which decision it stands for, or if it does nothing as it is set.
fn ear(ui: &mut Ui, lang: Lang, does: bool) {
    let Some(decision) = ui.data_mut(|data| data.remove_temp::<Decision>(egui::Id::new("hear-next"))) else {
        return;
    };
    if !does || !ui.is_enabled() {
        return;
    }
    let heard = ui
        .data(|data| data.get_temp::<Option<Decision>>(egui::Id::new("hear-now")))
        .flatten();
    let on = heard == Some(decision);
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 20.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if on {
        ui.painter().rect_filled(rect, 6.0, ACCENT);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, BUTTON);
    }
    let ink = if on {
        ACCENT_INK
    } else if response.hovered() {
        TEXT
    } else {
        mixed(CARD, TEXT_DIM, 0.75)
    };
    headphones(ui.painter(), rect.center(), ink);
    let said = if on {
        lang.pick("Revenir au mix avant / après.", "Back to the mix before / after.")
            .to_string()
    } else {
        format!(
            "{} {}{}",
            lang.pick("Écouter le mix sans", "Hear the mix without"),
            decision.name(lang),
            lang.pick(
                ", au même volume : « Sans » et « Avec » remplacent « Avant » et « Après ».",
                ", at the same loudness: \"Without\" and \"With\" take the place of \"Before\" and \"After\"."
            )
        )
    };
    if response.on_hover_text(said).clicked() {
        ui.data_mut(|data| data.insert_temp(egui::Id::new("hear-asked"), decision));
    }
}

/// The spectrum of the mix by thirds of an octave, from 25 Hz to 16 kHz: the proposed mix as an
/// area, the stems as they were and the reference, if there are any, as lines over it.
fn spectrum_chart(
    ui: &mut Ui,
    lang: Lang,
    after: &[f32; regie::spectrum::BANDS],
    before: Option<&[f32; regie::spectrum::BANDS]>,
    reference: Option<&[f32; regie::spectrum::BANDS]>,
) {
    const BANDS: usize = regie::spectrum::BANDS;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 250.0), Sense::hover());
    let graph = Rect::from_min_max(rect.left_top() + vec2(38.0, 8.0), rect.right_bottom() - vec2(8.0, 22.0));
    let painter = ui.painter();
    painter.rect_filled(graph, 6.0, WELL);
    let highest = [Some(after), before, reference]
        .into_iter()
        .flatten()
        .flat_map(|tones| tones.iter())
        .fold(f32::MIN, |top, tone| top.max(*tone));
    let top = (highest / 5.0).ceil() * 5.0 + 5.0;
    let depth = 55.0;
    let x_of = |band: f32| graph.left() + 10.0 + (graph.width() - 20.0) * band / (BANDS - 1) as f32;
    let y_of = |tone: f32| graph.top() + graph.height() * ((top - tone) / depth).clamp(0.0, 1.0);
    let mut level = top - 5.0;
    while level > top - depth {
        let y = y_of(level);
        painter.line_segment(
            [pos2(graph.left(), y), pos2(graph.right(), y)],
            Stroke::new(1.0_f32, mixed(WELL, LINE, 0.7)),
        );
        painter.text(
            pos2(graph.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{level:.0}"),
            FontId::monospace(10.5),
            TEXT_DIM,
        );
        level -= 10.0;
    }
    for (hertz, said) in [
        (31.5, "31"),
        (63.0, "63"),
        (125.0, "125"),
        (250.0, "250"),
        (500.0, "500"),
        (1_000.0, "1k"),
        (2_000.0, "2k"),
        (4_000.0, "4k"),
        (8_000.0, "8k"),
        (16_000.0, "16k"),
    ] {
        let band = (3.0 * (hertz / 1_000.0f32).log2() + 16.0).round();
        let x = x_of(band);
        painter.line_segment(
            [pos2(x, graph.top()), pos2(x, graph.bottom())],
            Stroke::new(1.0_f32, mixed(WELL, LINE, 0.7)),
        );
        painter.text(
            pos2(x, graph.bottom() + 5.0),
            Align2::CENTER_TOP,
            said,
            FontId::monospace(10.5),
            TEXT_DIM,
        );
    }
    painter.text(
        pos2(graph.right(), graph.bottom() + 5.0),
        Align2::RIGHT_TOP,
        "Hz",
        FontId::monospace(10.5),
        mixed(WELL, TEXT_DIM, 0.6),
    );
    let painter = painter.with_clip_rect(graph);
    // The proposed mix: a bar for each band, and its outline.
    let bar = (graph.width() - 20.0) / (BANDS - 1) as f32;
    for (band, tone) in after.iter().enumerate() {
        let x = x_of(band as f32);
        painter.rect_filled(
            Rect::from_min_max(pos2(x - bar * 0.38, y_of(*tone)), pos2(x + bar * 0.38, graph.bottom())),
            2.0,
            mixed(WELL, ACCENT, 0.42),
        );
    }
    let line = |tones: &[f32; BANDS], tint: Color32, width: f32| {
        let points: Vec<Pos2> = tones
            .iter()
            .enumerate()
            .map(|(band, tone)| pos2(x_of(band as f32), y_of(*tone)))
            .collect();
        painter.add(Shape::line(points, Stroke::new(width, tint)));
    };
    if let Some(before) = before {
        line(before, mixed(WELL, TEXT_DIM, 0.85), 1.5);
    }
    line(after, ACCENT, 2.0);
    if let Some(reference) = reference {
        line(reference, WARN, 1.8);
    }
    // Under the pointer: the band and what each curve holds there.
    if let Some(pointer) = response.hover_pos().filter(|pointer| graph.contains(*pointer)) {
        let band = (((pointer.x - graph.left() - 10.0) / bar).round() as isize).clamp(0, BANDS as isize - 1) as usize;
        let x = x_of(band as f32);
        painter.line_segment(
            [pos2(x, graph.top()), pos2(x, graph.bottom())],
            Stroke::new(1.0_f32, TEXT_DIM),
        );
        let hertz = regie::spectrum::centre(band);
        let mut said = if hertz >= 1_000.0 {
            format!("{} kHz", lang.number(format!("{:.1}", hertz / 1_000.0)))
        } else {
            format!("{hertz:.0} Hz")
        };
        said.push_str(&format!(
            "\n{} {} dB",
            lang.pick("Après", "After"),
            lang.signed(after[band] as f64)
        ));
        if let Some(before) = before {
            said.push_str(&format!(
                "\n{} {} dB",
                lang.pick("Avant", "Before"),
                lang.signed(before[band] as f64)
            ));
        }
        if let Some(reference) = reference {
            said.push_str(&format!(
                "\n{} {} dB",
                lang.pick("Référence", "Reference"),
                lang.signed(reference[band] as f64)
            ));
        }
        response.on_hover_text_at_pointer(said);
    }
}

/// A switch, on or off.
fn switch(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(34.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let how = ui.ctx().animate_bool_responsive(response.id, *on);
    let lit = if ui.is_enabled() { ACCENT } else { BUTTON_HOVER };
    let fill = mixed(if response.hovered() { BUTTON_HOVER } else { BUTTON }, lit, how);
    ui.painter().rect_filled(rect, 10.0, fill);
    let x = rect.left() + 10.0 + (rect.width() - 20.0) * how;
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), 7.0, mixed(TEXT_DIM, Color32::WHITE, how));
    response
}

/// A setting that is on or off: its name, and its switch at the end of the line.
fn toggle(ui: &mut Ui, lang: Lang, on: &mut bool, text: &str, help: &Help) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(26.0);
        let ink = if *on { TEXT } else { TEXT_DIM };
        let label = ui.add(egui::Label::new(RichText::new(text).size(14.0).color(ink)).sense(Sense::click()));
        let label = explain(label, lang, text, help);
        ear(ui, lang, *on);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed |= explain(switch(ui, on), lang, text, help).changed();
        });
        if label.clicked() {
            *on = !*on;
            changed = true;
        }
    });
    changed
}

/// A setting with its control at the end of the line.
fn row(ui: &mut Ui, lang: Lang, text: &str, help: &Help, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        let label = ui.add(egui::Label::new(RichText::new(text).size(14.0)).sense(Sense::hover()));
        explain(label, lang, text, help);
        ear(ui, lang, true);
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

/// A setting on a scale: its name and its value on a line, the scale under them. The value
/// follows the pointer; the answer is true once it is let go, so that the mix is worked out once.
fn slide(
    ui: &mut Ui,
    lang: Lang,
    text: &str,
    help: &Help,
    value: &mut f64,
    (least, most): (f64, f64),
    step: f64,
    shown: impl Fn(f64) -> String,
) -> bool {
    let mut settled = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.horizontal(|ui| {
            let label = ui.add(egui::Label::new(RichText::new(text).size(14.0)).sense(Sense::hover()));
            explain(label, lang, text, help);
            ear(ui, lang, *value > least);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(shown(*value)).font(FontId::monospace(12.5)).color(ACCENT));
            });
        });
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click_and_drag());
        let line = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.center().y - 2.0),
            pos2(rect.right() - 8.0, rect.center().y + 2.0),
        );
        if response.is_pointer_button_down_on() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let share = ((pointer.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64;
                let wanted = least + share * (most - least);
                *value = ((wanted / step).round() * step).clamp(least, most);
            }
        }
        settled = response.drag_stopped() || response.clicked();
        let share = ((*value - least) / (most - least)).clamp(0.0, 1.0) as f32;
        let knob = pos2(line.left() + line.width() * share, line.center().y);
        let held = response.hovered() || response.is_pointer_button_down_on();
        let painter = ui.painter();
        painter.rect_filled(line, 2.0, WELL);
        painter.rect_filled(
            Rect::from_min_max(line.min, pos2(knob.x, line.bottom())),
            2.0,
            mixed(CARD, ACCENT, if held { 0.95 } else { 0.7 }),
        );
        if held {
            painter.circle_filled(knob, 11.0, mixed(CARD, ACCENT, 0.22));
        }
        painter.circle_filled(knob, 6.5, TEXT);
        explain(response, lang, text, help);
    });
    settled
}

/// What a setting does, and what it is good for: said under the pointer.
struct Help {
    what: &'static str,
    why: &'static str,
}

impl Help {
    fn new(lang: Lang, what: (&'static str, &'static str), why: (&'static str, &'static str)) -> Help {
        Help {
            what: lang.pick(what.0, what.1),
            why: lang.pick(why.0, why.1),
        }
    }
}

/// Shows the help of a setting when the pointer rests on it.
fn explain(response: egui::Response, lang: Lang, title: &str, help: &Help) -> egui::Response {
    response.on_hover_ui(|ui| {
        ui.set_max_width(360.0);
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.label(RichText::new(title).font(medium(14.5)).color(TEXT));
        ui.label(RichText::new(help.what).size(13.5).color(mixed(TEXT, TEXT_DIM, 0.25)));
        if !help.why.is_empty() {
            ui.add_space(3.0);
            ui.label(caps(lang.pick("À quoi ça sert", "What it is for")).color(ACCENT));
            ui.label(RichText::new(help.why).size(13.5).color(TEXT));
        }
    })
}

/// A small label in a rounded box, for a filter or a cut. A high-pass filter gets a drawing of
/// its curve before the figure.
fn chip(ui: &mut Ui, text: &str, tint: Color32, high_pass: bool) -> egui::Response {
    let ink = mixed(TEXT, tint, 0.35);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.5), ink);
    let sign = if high_pass { 16.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(12.0 + sign, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, mixed(CARD, tint, 0.16));
    if high_pass {
        let (left, middle) = (rect.left() + 6.0, rect.center().y);
        let curve = vec![
            pos2(left, middle + 4.0),
            pos2(left + 4.0, middle - 3.0),
            pos2(left + 11.0, middle - 3.0),
        ];
        ui.painter().add(Shape::line(curve, Stroke::new(1.4_f32, ink)));
    }
    ui.painter().galley(rect.min + vec2(6.0 + sign, 3.0), galley, TEXT);
    response
}

/// The fader of a track as a bar from −48 to +6 dB, with a notch at 0 dB.
fn fader(ui: &mut Ui, lang: Lang, db: f64, tint: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
    let bar = Rect::from_min_size(pos2(rect.left(), rect.center().y - 3.0), vec2(width - 82.0, 6.0));
    let at = |db: f64| bar.left() + bar.width() * (((db + 48.0) / 54.0).clamp(0.0, 1.0) as f32);
    let painter = ui.painter();
    painter.rect_filled(bar, 3.0, WELL);
    painter.rect_filled(
        Rect::from_min_max(bar.min, pos2(at(db), bar.bottom())),
        3.0,
        mixed(CARD, tint, 0.75),
    );
    painter.line_segment(
        [pos2(at(0.0), bar.top() - 3.0), pos2(at(0.0), bar.bottom() + 3.0)],
        Stroke::new(1.0_f32, TEXT_DIM),
    );
    painter.circle_filled(pos2(at(db), bar.center().y), 5.0, TEXT);
    painter.text(
        pos2(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{} dB", lang.signed(db)),
        FontId::monospace(12.5),
        TEXT,
    );
}

/// Where a track sits between left and right. Dragging places it by hand, and a double click
/// gives the choice back: the answer is then the pan asked for, or none.
fn pan(ui: &mut Ui, lang: Lang, pan: f64, given: bool, tint: Color32) -> Option<Option<f64>> {
    let (rect, response) = ui.allocate_exact_size(vec2(PAN_WIDTH, ROW_HEIGHT), Sense::click_and_drag());
    let line = Rect::from_min_size(pos2(rect.left(), rect.center().y - 6.0), vec2(PAN_WIDTH - 14.0, 2.0));
    // While it is dragged, the place under the pointer is shown; it is only asked for on release,
    // so that the mix is worked out once.
    let mut shown = pan;
    let mut asked = None;
    if response.dragged() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let place = ((pointer.x - line.center().x) / (line.width() * 0.5)).clamp(-1.0, 1.0) as f64;
            shown = (place * 20.0).round() / 20.0;
            ui.data_mut(|data| data.insert_temp(response.id, shown));
        }
    }
    if response.drag_stopped() {
        asked = ui.data_mut(|data| data.remove_temp::<f64>(response.id)).map(Some);
    }
    if response.double_clicked() {
        asked = Some(None);
    }
    let painter = ui.painter();
    painter.rect_filled(line, 1.0, if response.hovered() { TEXT_DIM } else { LINE });
    painter.line_segment(
        [
            pos2(line.center().x, line.top() - 3.0),
            pos2(line.center().x, line.bottom() + 3.0),
        ],
        Stroke::new(1.0_f32, TEXT_DIM),
    );
    let x = line.center().x + line.width() * 0.5 * shown as f32;
    let knob = pos2(x, line.center().y);
    painter.circle_filled(knob, 4.5, if shown == 0.0 && !given { TEXT_DIM } else { tint });
    // A ring around a place chosen by hand.
    if given || response.dragged() {
        painter.circle_stroke(knob, 6.5, Stroke::new(1.0_f32, TEXT));
    }
    painter.text(
        pos2(line.center().x, rect.center().y + 9.0),
        Align2::CENTER_CENTER,
        report::pan(lang, shown),
        FontId::proportional(11.5),
        if given { TEXT } else { TEXT_DIM },
    );
    response.on_hover_text(if given {
        lang.pick(
            "Placée à la main. Glissez pour déplacer ; double-clic pour laisser Régie choisir.",
            "Placed by hand. Drag to move; double-click to let Régie choose.",
        )
    } else {
        lang.pick(
            "Placée par Régie d'après les spectres. Glissez pour choisir vous-même.",
            "Placed by Régie from the spectra. Drag to choose yourself.",
        )
    });
    asked
}

/// Why what was read or heard is no reference.
fn too_short(lang: Lang, seconds: f64) -> String {
    format!(
        "{} {}",
        lang.pick(
            "Pas assez de son pour une référence (vingt secondes au moins) : il y en a",
            "Not enough sound for a reference (twenty seconds at least): there is"
        ),
        clock(seconds)
    )
}

/// Where the mix has more or less sound than the reference, by third of an octave: bars up for
/// more, down for less, on a scale of twelve decibels either way.
fn gap_chart(ui: &mut Ui, lang: Lang, gap: &Gap) {
    const SPAN: f32 = 12.0;
    let width = (ui.available_width() * 0.48).clamp(320.0, 620.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 132.0), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(34.0, 6.0), rect.max - vec2(4.0, 20.0));
    let painter = ui.painter();
    painter.rect_filled(plot, 6.0, WELL);
    let y_of = |db: f32| plot.center().y - (db / SPAN).clamp(-1.0, 1.0) * (plot.height() * 0.5 - 4.0);
    for (db, label) in [(SPAN, "+12"), (0.0, "0"), (-SPAN, "−12")] {
        painter.text(
            pos2(plot.left() - 6.0, y_of(db)),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(10.5),
            TEXT_DIM,
        );
    }
    for db in [-6.0, 6.0] {
        painter.line_segment(
            [pos2(plot.left(), y_of(db)), pos2(plot.right(), y_of(db))],
            Stroke::new(1.0_f32, LINE.gamma_multiply(0.6)),
        );
    }
    let (first, last) = reference::COMPARED;
    let count = last - first + 1;
    let step = (plot.width() - 12.0) / count as f32;
    for band in first..=last {
        let x = plot.left() + 6.0 + (band - first) as f32 * step;
        let value = gap.tones[band];
        let ink = if value.abs() < 1.5 {
            TEXT_DIM.gamma_multiply(0.7)
        } else if value > 0.0 {
            ACCENT
        } else {
            WARN
        };
        let bar = Rect::from_x_y_ranges(
            (x + 1.5)..=(x + step - 1.5),
            if value >= 0.0 {
                y_of(value)..=y_of(0.0)
            } else {
                y_of(0.0)..=y_of(value)
            },
        );
        painter.rect_filled(bar.expand2(vec2(0.0, 0.5)), 2.0, ink);
    }
    painter.line_segment(
        [pos2(plot.left(), y_of(0.0)), pos2(plot.right(), y_of(0.0))],
        Stroke::new(1.0_f32, TEXT_DIM),
    );
    for (hertz, label) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1_000.0, "1k"),
        (2_000.0, "2k"),
        (5_000.0, "5k"),
        (10_000.0, "10k"),
    ] {
        if let Some(band) = regie::spectrum::band_of(hertz) {
            let x = plot.left() + 6.0 + (band as f32 - first as f32 + 0.5) * step;
            painter.text(
                pos2(x, plot.bottom() + 10.0),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(10.5),
                TEXT_DIM,
            );
        }
    }
    response.on_hover_text(lang.pick(
        "Le son du mix face à celui de la référence, par tiers d'octave, de 50 Hz à 12,5 kHz, en dB. Barres bleues vers le haut : le mix en a plus. Barres jaunes vers le bas : il en a moins. Les niveaux d'ensemble ne comptent pas : seule la répartition est comparée. Un écart de moins de 1,5 dB ne dit rien.",
        "The sound of the mix against that of the reference, by third of an octave, from 50 Hz to 12.5 kHz, in dB. Blue bars up: the mix has more. Yellow bars down: it has less. Overall levels do not count: only the way the sound is shared out is compared. A gap under 1.5 dB says nothing.",
    ));
}

/// The file of a track, its spectrum by thirds of an octave (decibels under its strongest band)
/// and the range of frequencies it holds sound in.
type Tones = (PathBuf, [f32; regie::spectrum::BANDS], Option<(f64, f64)>);

/// Where a track holds sound, from the lows on the left to the highs on the right: its spectrum
/// by thirds of an octave, lit where it counts, and the range in figures under it.
fn tones(ui: &mut Ui, lang: Lang, held: Option<(&[f32; regie::spectrum::BANDS], Option<(f64, f64)>)>, tint: Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(TONES_WIDTH, ROW_HEIGHT), Sense::hover());
    let Some((tones, range)) = held else { return };
    let graph = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 8.0),
        pos2(rect.right() - 16.0, rect.top() + 31.0),
    );
    let painter = ui.painter();
    painter.rect_filled(graph, 4.0, WELL);
    let inner = graph.shrink2(vec2(3.0, 2.0));
    let width = inner.width() / tones.len() as f32;
    // What is shown of the way down from the strongest band, in decibels.
    let depth = 40.0;
    for (band, tone) in tones.iter().enumerate() {
        let height = ((depth + tone) / depth).clamp(0.0, 1.0) * inner.height();
        if height < 0.5 {
            continue;
        }
        let x = inner.left() + (band as f32 + 0.5) * width;
        let ink = if *tone >= -mix::RANGE_UNDER {
            mixed(CARD, tint, 0.9)
        } else {
            mixed(WELL, tint, 0.3)
        };
        painter.line_segment(
            [pos2(x, inner.bottom()), pos2(x, inner.bottom() - height)],
            Stroke::new((width - 1.0).max(1.0), ink),
        );
    }
    if let Some(range) = range {
        painter.text(
            pos2(graph.left() + 1.0, rect.bottom() - 6.0),
            Align2::LEFT_BOTTOM,
            report::range(range),
            FontId::proportional(11.5),
            TEXT_DIM,
        );
    }
    response.on_hover_text(lang.pick(
        "Où la piste a du son, des graves (25 Hz, à gauche) aux aigus (16 kHz, à droite), par tiers d'octave, filtres compris. Les barres claires et les chiffres donnent la plage utile : les bandes à moins de 20 dB de la plus forte.",
        "Where the track holds sound, from the lows (25 Hz, on the left) to the highs (16 kHz, on the right), by thirds of an octave, filters in. The bright bars and the figures give the range that counts: the bands within 20 dB of the strongest.",
    ));
}

/// The moves of a fader over the song, with the place the playback is at.
fn ride(
    ui: &mut Ui,
    lang: Lang,
    points: &[(f64, f64)],
    seconds: f64,
    playhead: Option<f64>,
    tint: Color32,
    width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
    let painter = ui.painter();
    if points.is_empty() {
        painter.text(
            pos2(rect.left() + 2.0, rect.center().y),
            Align2::LEFT_CENTER,
            "–",
            FontId::proportional(13.0),
            TEXT_DIM,
        );
        return;
    }
    let graph = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 7.0),
        pos2(rect.right() - 12.0, rect.bottom() - 7.0),
    );
    painter.rect_filled(graph, 4.0, WELL);
    let reach = points.iter().map(|point| point.1.abs()).fold(3.0, f64::max);
    let place = |seconds_in: f64, db: f64| {
        pos2(
            graph.left() + graph.width() * (seconds_in / seconds.max(0.1)).clamp(0.0, 1.0) as f32,
            graph.center().y - (graph.height() * 0.5 - 3.0) * (db / reach) as f32,
        )
    };
    painter.line_segment([place(0.0, 0.0), place(seconds, 0.0)], Stroke::new(1.0_f32, LINE));
    let line: Vec<Pos2> = points.iter().map(|&(time, db)| place(time, db)).collect();
    painter.add(Shape::line(line, Stroke::new(1.5_f32, tint)));
    if let Some(playhead) = playhead {
        let x = place(playhead, 0.0).x;
        painter.line_segment(
            [pos2(x, graph.top()), pos2(x, graph.bottom())],
            Stroke::new(1.0_f32, TEXT),
        );
    }
    let (lowest, highest) = points.iter().fold((0.0f64, 0.0f64), |(low, high), point| {
        (low.min(point.1), high.max(point.1))
    });
    ui.interact(rect, ui.id().with(("ride", rect.top() as i32)), Sense::hover())
        .on_hover_text(format!(
            "{} … {} dB, {} {}",
            lang.signed(lowest),
            lang.signed(highest),
            points.len(),
            lang.pick("points d'automation", "automation points")
        ));
}

/// A round button with a drawing on it.
fn round(ui: &mut Ui, size: f32, fill: Color32, draw: impl FnOnce(&egui::Painter, Pos2, Color32)) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if response.hovered() {
        mixed(fill, TEXT, 0.15)
    } else {
        fill
    };
    ui.painter().circle_filled(rect.center(), size * 0.5, fill);
    draw(ui.painter(), rect.center(), ACCENT_INK);
    response
}

impl App {
    /// What is open: the name of the project, or of the folder of the stems.
    fn title(&self) -> Option<(String, String)> {
        let count = self.sources.len();
        let tracks = match self.lang {
            Lang::Fr => format!("{count} piste{}", if count > 1 { "s" } else { "" }),
            Lang::En => format!("{count} track{}", if count > 1 { "s" } else { "" }),
        };
        if let Some(project) = &self.project {
            let name = project
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            return Some((
                name,
                format!("{} · {tracks}", self.t("projet Bitwig", "Bitwig project")),
            ));
        }
        let first = self.sources.first()?;
        Some((output::title(&first.path), tracks))
    }

    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            logo(ui, 32.0);
            ui.label(RichText::new("Régie").font(medium(21.0)));
            match self.title() {
                Some((name, what)) => {
                    ui.label(RichText::new("/").size(18.0).color(LINE));
                    ui.label(RichText::new(name).size(16.0));
                    chip(ui, &what, TEXT_DIM, false);
                }
                None => {
                    ui.label(dim(self.t("assistant de mixage", "mix assistant")).size(13.5));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let Some(lang) = segmented(ui, self.lang, &[(Lang::Fr, "FR"), (Lang::En, "EN")]) {
                    self.lang = lang;
                    self.written = None;
                }
                ui.add_space(6.0);
                let busy = self.picking.is_some();
                if ui
                    .add_enabled(!busy, primary(self.t("Ouvrir un dossier…", "Open a folder…")))
                    .on_hover_text(self.t(
                        "Un dossier de pistes WAV, ou le dossier d'un projet Bitwig exporté en DAWproject.",
                        "A folder of WAV stems, or the folder of a Bitwig project exported as DAWproject.",
                    ))
                    .clicked()
                {
                    self.pick(ui.ctx(), true);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(self.t("Ajouter des fichiers…", "Add files…")))
                    .on_hover_text(self.t(
                        "Des fichiers WAV à ajouter aux pistes, ou un fichier .dawproject.",
                        "WAV files to add to the tracks, or a .dawproject file.",
                    ))
                    .clicked()
                {
                    self.pick(ui.ctx(), false);
                }
                if !self.sources.is_empty() && ui.add(ghost(self.t("Tout retirer", "Remove all"))).clicked() {
                    self.close();
                    self.sources.clear();
                    self.folder = None;
                    self.changed(ui.ctx());
                }
            });
        });
    }

    /// Nothing is open yet: where to drop the stems or the project, and the two ways in.
    fn empty(&mut self, ui: &mut Ui, hovering: bool) {
        let area = ui.available_rect_before_wrap();
        let zone = Rect::from_center_size(area.center(), vec2(area.width().min(760.0), area.height().min(430.0)));
        let edge = if hovering { ACCENT } else { LINE };
        ui.painter()
            .rect_filled(zone, 18.0, if hovering { mixed(CARD, ACCENT, 0.08) } else { CARD });
        let inner = zone.shrink(12.0);
        let corners = [
            inner.left_top(),
            inner.right_top(),
            inner.right_bottom(),
            inner.left_bottom(),
            inner.left_top(),
        ];
        ui.painter()
            .extend(Shape::dashed_line(&corners, Stroke::new(1.5_f32, edge), 8.0, 6.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
            pos2(zone.left() + 60.0, zone.top() + 48.0),
            zone.max - vec2(60.0, 0.0),
        )));
        child.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            logo(ui, 76.0);
            ui.add_space(10.0);
            ui.label(
                RichText::new(self.t("Déposez ici les pistes de votre morceau", "Drop the tracks of your song here"))
                    .font(medium(25.0)),
            );
            ui.add_space(2.0);
            ui.label(RichText::new(self.t(
                "Un dossier de fichiers WAV, un par piste, tous exportés depuis le même point. Le nom du fichier dit ce qu'il contient : voix, basse, kick, guitare…",
                "A folder of WAV files, one per track, all exported from the same point. The name of the file says what it holds: vocal, bass, kick, guitar…",
            ))
            .size(14.5)
            .color(TEXT_DIM));
            ui.label(RichText::new(self.t(
                "Ou le dossier d'un projet Bitwig Studio exporté en DAWproject (File › Export Project…) : il sera remixé de zéro, sans toucher à l'original.",
                "Or the folder of a Bitwig Studio project exported as DAWproject (File › Export Project…): it is mixed again from scratch, and the original is not touched.",
            ))
            .size(14.5)
            .color(TEXT_DIM));
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let width = 210.0 * 2.0 + 10.0;
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_space((ui.available_width() - width) * 0.5);
                let busy = self.picking.is_some();
                if ui.add_enabled(!busy, primary(self.t("Ouvrir un dossier…", "Open a folder…")).min_size(vec2(210.0, 42.0))).clicked() {
                    self.pick(ui.ctx(), true);
                }
                let trial = egui::Button::new(self.t("Morceau d'essai", "Trial song")).min_size(vec2(210.0, 42.0));
                if ui.add(trial).on_hover_text(self.t("Neuf pistes synthétiques, mal équilibrées exprès, pour voir ce que fait Régie.", "Nine synthetic tracks, badly balanced on purpose, to see what Régie does.")).clicked() {
                    self.load_demo(ui.ctx());
                }
            });
            ui.add_space(10.0);
            ui.label(dim(self.t(
                "Espace : lecture · Tab : avant / après · ← → : se déplacer · Ctrl + / − : taille de l'affichage",
                "Space: play · Tab: before / after · ← →: move · Ctrl + / −: size of the display",
            )));
        });
    }

    /// What the person who mixes should know before listening: what becomes of the project, and
    /// what the mix found. One box, which folds.
    /// What the listener should know about the project and the mix, each with its colour.
    fn remarks(&self, mix: Option<&Mix>) -> Vec<(Color32, String)> {
        let lang = self.lang;
        let mut lines: Vec<(Color32, String)> = Vec::new();
        if let Some(project) = &self.project {
            lines.push((
                ACCENT,
                self.t(
                    "Projet remixé de zéro : l'original n'est pas touché, le mix s'écrit dans un dossier à part.",
                    "Project mixed again from scratch: the original is not touched, the mix goes to a folder of its own.",
                )
                .to_string(),
            ));
            let left: Vec<String> = project
                .session
                .entries
                .iter()
                .filter(|entry| entry.standing != Standing::Mixed)
                .map(|entry| format!("{} ({})", entry.name, entry.standing.text(lang)))
                .collect();
            if !left.is_empty() {
                lines.push((
                    ACCENT,
                    format!(
                        "{} {}",
                        self.t("Pistes gardées telles quelles :", "Tracks kept as they are:"),
                        left.join(" · ")
                    ),
                ));
            }
            if let Some(host) = &project.stale {
                let host = host.file_name().unwrap_or_default().to_string_lossy();
                lines.push((
                    WARN,
                    match lang {
                        Lang::Fr => format!(
                            "{host} a été enregistré après cet export : s'il a changé depuis, exportez-le de nouveau (File › Export Project…) et rouvrez le dossier."
                        ),
                        Lang::En => format!(
                            "{host} was saved after this export: if it has changed since, export it again (File › Export Project…) and open the folder again."
                        ),
                    },
                ));
            }
        }
        if let Some(mix) = mix {
            lines.extend(report::warnings(lang, mix).into_iter().map(|warning| (WARN, warning)));
        }
        lines
    }

    fn notices(&self, ui: &mut Ui, lines: &[(Color32, String)]) {
        if lines.is_empty() {
            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(self.t("Rien à signaler", "Nothing to report")).font(medium(16.0)));
                ui.label(dim(self.t(
                    "Ni les pistes ni le mix n'appellent de remarque.",
                    "Neither the tracks nor the mix call for a remark.",
                )));
            });
            return;
        }
        for (tint, line) in lines {
            egui::Frame::new()
                .fill(CARD)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (mark, _) = ui.allocate_exact_size(vec2(4.0, 20.0), Sense::hover());
                        ui.painter().rect_filled(mark, 2.0, *tint);
                        let kind = if *tint == WARN {
                            self.t("À vérifier", "To check")
                        } else {
                            self.t("À savoir", "To know")
                        };
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(caps(kind).color(mixed(TEXT_DIM, *tint, 0.6)));
                            ui.add(egui::Label::new(RichText::new(line).size(14.0).color(TEXT)).wrap());
                        });
                    });
                });
        }
    }

    /// The tabs of the middle of the window, and beside them the way to fold the settings away.
    fn views(&mut self, ui: &mut Ui, remarks: &[(Color32, String)]) {
        let warnings = remarks.iter().filter(|(tint, _)| *tint == WARN).count();
        let short = |name: &str| {
            if name.chars().count() > 22 {
                format!("{}…", name.chars().take(21).collect::<String>())
            } else {
                name.to_string()
            }
        };
        let choices = [
            (
                View::Tracks,
                self.t("Pistes", "Tracks"),
                Some((self.sources.len().to_string(), TEXT_DIM)),
            ),
            (
                View::Remarks,
                self.t("Remarques", "Remarks"),
                (!remarks.is_empty()).then(|| (remarks.len().to_string(), if warnings > 0 { WARN } else { ACCENT })),
            ),
            (
                View::Reference,
                self.t("Référence", "Reference"),
                match (&self.listener, &self.reference) {
                    (Some(_), _) => Some((self.t("écoute", "listening").to_string(), BAD)),
                    (None, Some(name)) => Some((short(name), ACCENT)),
                    (None, None) => None,
                },
            ),
            (
                View::Mastering,
                "Mastering",
                self.mastered.as_ref().and_then(|mastered| {
                    let all = mastering::advice(self.lang, &mastered.reading, true, None);
                    let care = all.iter().filter(|advice| advice.weight == Weight::Care).count();
                    (care > 0).then(|| (care.to_string(), WARN))
                }),
            ),
        ];
        let line = ui
            .horizontal(|ui| {
                if let Some(view) = tabs(ui, self.view, &choices) {
                    self.view = view;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let word = if self.settings_shown {
                        self.t("Masquer les réglages", "Hide the settings")
                    } else {
                        self.t("Afficher les réglages", "Show the settings")
                    };
                    ui.spacing_mut().button_padding = vec2(8.0, 3.0);
                    if ui
                        .add(ghost(word))
                        .on_hover_text(self.t(
                            "Replie le panneau des réglages pour laisser toute la largeur aux pistes.",
                            "Folds the settings away to leave the whole width to the tracks.",
                        ))
                        .clicked()
                    {
                        self.settings_shown = !self.settings_shown;
                    }
                });
            })
            .response
            .rect;
        let under = Rect::from_min_max(
            pos2(line.left(), line.bottom() - 1.0),
            pos2(ui.max_rect().right(), line.bottom()),
        );
        ui.painter().rect_filled(under, 0.0, LINE);
        ui.add_space(6.0);
    }

    fn header(&self, ui: &mut Ui, columns: &Columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(14.0);
            let mut column = |text: &str, width: f32| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    text.to_uppercase(),
                    medium(10.5),
                    TEXT_DIM,
                );
            };
            column(self.t("Piste", "Track"), columns.name);
            column(self.t("Rôle", "Role"), ROLE_WIDTH);
            column("Fader", columns.fader);
            column(self.t("Panoramique", "Pan"), PAN_WIDTH);
            if !columns.stacked {
                column(self.t("Fréquences", "Frequencies"), TONES_WIDTH);
                column(self.t("Plugins et filtres", "Plugins and filters"), columns.filters);
                column(self.t("Suivi du fader", "Fader moves"), columns.ride);
            }
        });
    }

    fn tracks(&mut self, ui: &mut Ui) {
        let columns = Columns::for_width(ui.available_width());
        self.header(ui, &columns);
        ui.add_space(2.0);
        let mix = self.mix.clone();
        let playhead = mix.as_ref().map(|mix| self.player.position() / mix.rate as f64);
        let (mut new_role, mut removed) = (None, None);
        let mut new_pan = None;
        let mut new_solo = None;
        let lang = self.lang;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (index, source) in self.sources.iter().enumerate() {
                let measured: Option<&Track> = mix
                    .as_ref()
                    .and_then(|mix| mix.tracks.iter().find(|track| track.path == source.path));
                // What the mix took the track for, if it guessed from the sound.
                let role = measured
                    .filter(|_| source.role == Role::Other)
                    .map_or(source.role, |track| track.role);
                let tint = colour(role.colour());
                let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), columns.height()));
                let hovered = ui.rect_contains_pointer(row);
                ui.painter()
                    .rect_filled(row, 10.0, if hovered { ROW_HOVER } else { CARD });
                ui.painter()
                    .rect_stroke(row, 10.0, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
                let stripe = Rect::from_min_size(row.min + vec2(5.0, 11.0), vec2(4.0, columns.height() - 22.0));
                ui.painter().rect_filled(stripe, 2.0, tint);
                let audible = measured.filter(|track| track.loudness.is_some());
                // What was done to the track: beside the rest, or under it in a narrow window.
                let done = |ui: &mut Ui| match audible {
                    Some(track) => {
                        let held = self.tones.iter().find(|(path, _, _)| *path == track.path);
                        tones(ui, lang, held.map(|(_, tones, range)| (tones, *range)), tint);
                        let layout = Layout::left_to_right(Align::Center);
                        // The chips stay in their column: what does not fit is cut off, and each
                        // still says what it is under the pointer.
                        let (rect, _) = ui.allocate_exact_size(vec2(columns.filters, ROW_HEIGHT), Sense::hover());
                        let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
                        cell.set_clip_rect(rect.shrink2(vec2(2.0, 0.0)).intersect(ui.clip_rect()));
                        {
                            let ui = &mut cell;
                            ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                            if track.bands.is_empty() && track.devices.is_empty() && track.timed.is_none() && track.twin.is_none() {
                                ui.label(dim("–"));
                            }
                            if let Some(said) = report::twin(lang, track) {
                                chip(ui, lang.pick("2 micros", "2 mics"), ACCENT, false).on_hover_text(said);
                            }
                            if let Some(said) = report::timing(lang, track).filter(|_| track.timed.is_some()) {
                                chip(ui, lang.pick("Recalée", "In time"), ACCENT, false).on_hover_text(said);
                            }
                            if let Some(said) = report::takes(lang, track) {
                                let text = format!("{} {}", track.takes.len(), lang.pick("prises", "takes"));
                                chip(ui, &text, ACCENT, false).on_hover_text(said);
                            }
                            if let Some(said) = report::shake(lang, track) {
                                let shake = track.shake.unwrap_or_default();
                                let text =
                                    format!("{} {}", shake.shaky, lang.pick("notes tremblantes", "shaking notes"));
                                chip(ui, &text, WARN, false).on_hover_text(said);
                            }
                            if let Some(said) = report::breaths(lang, track) {
                                let text = format!("{} {}", track.breaths.len(), lang.pick("respirations", "breaths"));
                                chip(ui, &text, ACCENT, false).on_hover_text(said);
                            }
                            for device in &track.devices {
                                chip(ui, device.name, GOOD, false).on_hover_text(plain(report::device(lang, device)));
                            }
                            for band in &track.bands {
                                match *band {
                                    Band::HighPass { frequency } => chip(ui, &report::hertz(frequency), TEXT_DIM, true)
                                        .on_hover_text(
                                            lang.pick(
                                                "Coupe-bas, 12 dB par octave",
                                                "High-pass filter, 12 dB per octave",
                                            ),
                                        ),
                                    Band::Shelf {
                                        frequency,
                                        gain_db,
                                        high,
                                    } => chip(
                                        ui,
                                        &format!(
                                            "{} dB {} {}",
                                            lang.signed(gain_db),
                                            if high { ">" } else { "<" },
                                            report::hertz(frequency)
                                        ),
                                        ACCENT,
                                        false,
                                    )
                                    .on_hover_text(if high {
                                        lang.pick("Plateau dans l'aigu", "High shelf")
                                    } else {
                                        lang.pick("Plateau dans le grave", "Low shelf")
                                    }),
                                    Band::Bell { frequency, gain_db, q } => chip(
                                        ui,
                                        &format!("{} dB · {}", lang.signed(gain_db), report::hertz(frequency)),
                                        WARN,
                                        false,
                                    )
                                    .on_hover_text(format!(
                                        "{} (Q {})",
                                        lang.pick("Coupe en cloche pour faire de la place", "Bell cut to make room"),
                                        lang.plain(q)
                                    )),
                                };
                            }
                        }
                        ride(
                            ui,
                            lang,
                            &track.ride,
                            track.seconds,
                            playhead.filter(|_| self.player.playing()),
                            tint,
                            columns.ride,
                        );
                    }
                    None => {
                        ui.allocate_exact_size(
                            vec2(TONES_WIDTH + columns.filters + columns.ride, ROW_HEIGHT),
                            Sense::hover(),
                        );
                    }
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.set_height(ROW_HEIGHT);
                        ui.add_space(14.0);

                        // Name, and under it what the file is.
                        let (cell, response) = ui.allocate_exact_size(vec2(columns.name, ROW_HEIGHT), Sense::hover());
                        let silent = measured.is_some_and(|track| track.loudness.is_none());
                        let painter = ui
                            .painter()
                            .with_clip_rect(Rect::from_min_max(cell.min, cell.max - vec2(8.0, 0.0)));
                        painter.text(
                            cell.left_center() - vec2(0.0, 9.0),
                            Align2::LEFT_CENTER,
                            &source.name,
                            medium(15.0),
                            if silent { TEXT_DIM } else { TEXT },
                        );
                        let detail = match measured {
                            Some(track) => match track.loudness {
                                Some(loudness) => format!(
                                    "{} · {} LUFS",
                                    if track.channels == 1 {
                                        "mono"
                                    } else {
                                        lang.pick("stéréo", "stereo")
                                    },
                                    lang.plain(loudness)
                                ),
                                None => lang.pick("silence : hors du mix", "silent: left out").to_string(),
                            },
                            None => lang.pick("en cours de lecture…", "being read…").to_string(),
                        };
                        let mut notes: Vec<String> = Vec::new();
                        if let Some(track) = measured {
                            notes.push(format!(
                                "{} · {} Hz · {} {} dBFS",
                                clock(track.seconds),
                                track.rate,
                                lang.pick("crête", "peak"),
                                lang.plain(track.peak_db)
                            ));
                            notes.extend(
                                track
                                    .remarks
                                    .iter()
                                    .map(|note| format!("• {}", report::remark(lang, track, note))),
                            );
                        }
                        let after_detail = painter.text(
                            cell.left_center() + vec2(0.0, 10.0),
                            Align2::LEFT_CENTER,
                            detail,
                            FontId::proportional(12.0),
                            TEXT_DIM,
                        );
                        if measured.is_some_and(|track| !track.remarks.is_empty()) {
                            painter.circle_filled(pos2(after_detail.right() + 9.0, after_detail.center().y), 3.5, WARN);
                        }
                        if !notes.is_empty() {
                            response.on_hover_text(notes.join("\n"));
                        }

                        // The role, which the listener can set right.
                        ui.allocate_ui_with_layout(
                            vec2(ROLE_WIDTH, ROW_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_min_size(vec2(ROLE_WIDTH, ROW_HEIGHT));
                                ui.set_max_width(ROLE_WIDTH);
                                let mut chosen = role;
                                egui::ComboBox::from_id_salt(("role", index))
                                    .selected_text(lang.role(role))
                                    .width(ROLE_WIDTH - 22.0)
                                    .show_ui(ui, |ui| {
                                        for candidate in Role::ALL {
                                            ui.selectable_value(&mut chosen, candidate, lang.role(candidate));
                                        }
                                    });
                                if chosen != role {
                                    new_role = Some((index, chosen));
                                }
                            },
                        );

                        match audible {
                            Some(track) => {
                                fader(ui, lang, track.volume_db, tint, columns.fader);
                                if let Some(asked) = pan(ui, lang, track.pan, source.pan.is_some(), tint) {
                                    new_pan = Some((index, asked));
                                }
                            }
                            None => {
                                ui.allocate_exact_size(vec2(columns.fader + PAN_WIDTH, ROW_HEIGHT), Sense::hover());
                            }
                        }
                        if !columns.stacked {
                            done(ui);
                        }

                        // The track alone, as its file is and as it enters the mix.
                        let (cell, alone) = ui.allocate_exact_size(vec2(SOLO_WIDTH, ROW_HEIGHT), Sense::click());
                        if audible.is_some() {
                            let on = matches!(&self.hearing, Some(Hearing::Solo(path, _)) if *path == source.path);
                            let alone = alone.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let spot = Rect::from_center_size(cell.center(), vec2(24.0, 22.0));
                            if on {
                                ui.painter().rect_filled(spot, 6.0, tint);
                            } else if alone.hovered() {
                                ui.painter().rect_filled(spot, 6.0, BUTTON);
                            }
                            let ink = if on {
                                ACCENT_INK
                            } else if alone.hovered() {
                                TEXT
                            } else {
                                mixed(CARD, TEXT_DIM, if hovered { 1.0 } else { 0.6 })
                            };
                            headphones(ui.painter(), cell.center(), ink);
                            let said = if on {
                                lang.pick("Revenir au mix avant / après.", "Back to the mix before / after.")
                            } else {
                                lang.pick(
                                    "Écouter cette piste seule : « Brute », telle qu'est son fichier, et « Traitée », telle qu'elle entre dans le mix, au même volume.",
                                    "Hear this track alone: \"Raw\", as its file is, and \"Treated\", as it enters the mix, at the same loudness.",
                                )
                            };
                            if alone.on_hover_text(said).clicked() {
                                new_solo = Some((source.path.clone(), source.name.clone()));
                            }
                        }
                        let (cell, response) = ui.allocate_exact_size(vec2(REMOVE_WIDTH, ROW_HEIGHT), Sense::click());
                        if hovered {
                            let ink = if response.hovered() { BAD } else { TEXT_DIM };
                            let (c, r) = (cell.center(), 4.5);
                            ui.painter()
                                .line_segment([c - vec2(r, r), c + vec2(r, r)], Stroke::new(1.6_f32, ink));
                            ui.painter()
                                .line_segment([c - vec2(r, -r), c + vec2(r, -r)], Stroke::new(1.6_f32, ink));
                        }
                        if response
                            .on_hover_text(lang.pick("Retirer cette piste du mix", "Take this track out of the mix"))
                            .clicked()
                        {
                            removed = Some(index);
                        }
                    });
                    if columns.stacked {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.set_height(ROW_HEIGHT);
                            ui.add_space(14.0);
                            done(ui);
                        });
                    }
                });
            }
        });
        if let Some((index, pan)) = new_pan {
            if self.sources[index].pan != pan {
                self.sources[index].pan = pan;
                self.changed(ui.ctx());
            }
        }
        if let Some((index, role)) = new_role {
            self.sources[index].role = role;
            self.sources[index].near = false;
            self.changed(ui.ctx());
        }
        if let Some((path, name)) = new_solo {
            self.hear(ui.ctx(), Hearing::Solo(path, name));
        }
        if let Some(index) = removed {
            self.unhear();
            self.sources.remove(index);
            self.changed(ui.ctx());
        }
    }

    /// What Régie is asked to decide, in groups, beside the tracks.
    fn decisions(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let mut changed = false;
        let percent = |value: f64| format!("{:.0} %", value * 100.0);
        let heard = match &self.hearing {
            Some(Hearing::Without(decision)) => Some(*decision),
            _ => None,
        };
        ui.data_mut(|data| data.insert_temp(egui::Id::new("hear-now"), heard));
        // Each group folds under its title, to keep in sight only what is being worked on.
        let number = std::cell::Cell::new(0);
        let group = |ui: &mut Ui, title: &str, content: &mut dyn FnMut(&mut Ui)| {
            number.set(number.get() + 1);
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.0;
                let id = ui.make_persistent_id(("group", number.get()));
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::click());
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    state.toggle(ui);
                }
                let ink = if response.hovered() { TEXT } else { TEXT_DIM };
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    title.to_uppercase(),
                    medium(10.5),
                    ink,
                );
                // An arrowhead that turns: down when open, to the side when folded.
                let turn = (1.0 - state.openness(ui.ctx())) * -std::f32::consts::FRAC_PI_2;
                let centre = rect.right_center() - vec2(8.0, 0.0);
                let around =
                    |x: f32, y: f32| centre + vec2(x * turn.cos() - y * turn.sin(), x * turn.sin() + y * turn.cos());
                ui.painter().add(Shape::line(
                    vec![around(-4.0, -2.0), around(0.0, 2.0), around(4.0, -2.0)],
                    Stroke::new(1.6_f32, ink),
                ));
                state.show_body_unindented(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.0;
                    ui.add_space(1.0);
                    content(ui);
                });
            });
            ui.add_space(2.0);
        };

        group(ui, lang.pick("Équilibre", "Balance"), &mut |ui| {
            hears(ui, Decision::Filters);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.filters,
                lang.pick("Coupe-bas", "High-pass filters"),
                &Help::new(
                    lang,
                    (
                        "Un filtre sous ce que chaque piste contient, jamais au-dessus de 100 Hz, aucun sur la basse et la grosse caisse.",
                        "A filter under what each track holds, never above 100 Hz, none on bass and kick drum.",
                    ),
                    (
                        "Enlève les grondements qu'on n'entend pas mais qui prennent la place de la basse et brouillent le grave. À couper si une piste vous semble amaigrie.",
                        "Takes out the rumble that is not heard but takes the room of the bass and muddies the low end. Switch it off if a track sounds thin.",
                    ),
                ),
            );
            hears(ui, Decision::Masking);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.masking,
                lang.pick("Place pour la voix", "Room for the vocal"),
                &Help::new(
                    lang,
                    (
                        "Une coupe de 3 dB au plus sur les pistes qui couvrent la voix entre 300 Hz et 5 kHz, moins si elles sont sur un côté ; de même sur la basse face à la grosse caisse.",
                        "A cut of 3 dB at most on the tracks that cover the vocal between 300 Hz and 5 kHz, less if they sit to one side; the same on the bass against the kick drum.",
                    ),
                    (
                        "La voix se comprend sans monter son fader : ce sont les autres pistes qui lui laissent ses fréquences. À couper si les instruments vous semblent creusés.",
                        "The vocal is understood without pushing its fader: the other tracks leave it its frequencies. Switch it off if the instruments sound hollow.",
                    ),
                ),
            );
            hears(ui, Decision::Pan);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.pan,
                lang.pick("Panoramiques", "Pans"),
                &Help::new(
                    lang,
                    (
                        "Grosse caisse, caisse claire, basse et voix au centre ; le reste réparti pour que les deux côtés pèsent autant.",
                        "Kick, snare, bass and vocal in the middle; the rest spread so that both sides weigh the same.",
                    ),
                    (
                        "Élargit le mix et sépare les instruments qui se gênent au centre, sans faire pencher l'ensemble. Chaque piste se replace à la main en glissant son point dans la colonne Panoramique.",
                        "Widens the mix and parts the instruments that crowd the middle, without making it lean. Each track can be placed by hand by dragging its dot in the Pan column.",
                    ),
                ),
            );
            hears(ui, Decision::BuildUp);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.build_up,
                lang.pick("Accumulations", "Pile-ups"),
                &Help::new(
                    lang,
                    (
                        "Là où plusieurs pistes s'empilent dans la même bande et la font dépasser de ses voisines, celle qui compte le moins y est coupée de 2 dB au plus.",
                        "Where several tracks pile up in the same band and make it stand above its neighbours, the one that matters least there is cut by 2 dB at most.",
                    ),
                    (
                        "Évite le son « boueux » ou « nasillard » quand plusieurs pistes insistent sur la même zone.",
                        "Avoids a muddy or boxy sound when several tracks insist on the same range.",
                    ),
                ),
            );
            hears(ui, Decision::Depth);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.depth,
                lang.pick("Profondeur", "Depth"),
                &Help::new(
                    lang,
                    (
                        "Les chœurs et les claviers passent derrière : leur aigu est baissé de 1 à 1,5 dB au-dessus de 8 kHz. Sans réverbération, que Régie ne pose pas, c'est avec le niveau toute la profondeur qu'il y a.",
                        "The backing vocals and the keys go behind: their top is turned down by 1 to 1.5 dB above 8 kHz. Without a reverb, which Régie does not place, this and the level are all the depth there is.",
                    ),
                    (
                        "Donne un avant et un arrière : la voix principale reste devant, l'accompagnement recule d'un pas.",
                        "Gives a front and a back: the lead vocal stays in front, the backing steps back.",
                    ),
                ),
            );
            ui.add_space(2.0);
            changed |= slide(
                ui,
                lang,
                lang.pick("Crête du mix", "Peak of the mix"),
                &Help::new(
                    lang,
                    (
                        "Tous les faders bougent ensemble pour que la plus haute crête du mix soit à ce niveau.",
                        "Every fader moves together so that the highest peak of the mix sits at this level.",
                    ),
                    (
                        "Garde de la marge avant la saturation, pour le mastering. −6 dBFS est une valeur courante ; plus haut si le mix ne sera pas masterisé.",
                        "Keeps headroom before clipping, for mastering. −6 dBFS is a common value; higher if the mix will not be mastered.",
                    ),
                ),
                &mut self.options.peak_db,
                (-18.0, 0.0),
                0.5,
                |value| format!("{} dBFS", lang.plain(value)),
            );
        });

        group(ui, lang.pick("Automation du volume", "Volume automation"), &mut |ui| {
            let name = lang.pick("Suivi du fader", "Fader moves");
            let help = Help::new(
                lang,
                (
                    "Voix : le fader de la voix suit l'accompagnement, à ±3 dB. Toutes : les autres pistes sont aussi égalisées autour de leur niveau, à ±1,5 dB. Aucun : les faders restent fixes.",
                    "Vocal: the fader of the vocal follows its backing, within ±3 dB. All: the other tracks are evened out around their level too, within ±1.5 dB. None: the faders stay put.",
                ),
                (
                    "Fait ce qu'on fait à la main sur une console : tenir la voix au-dessus de l'accompagnement, du couplet calme au refrain chargé, sans écraser le son comme un compresseur.",
                    "Does what is done by hand on a desk: keeping the vocal above its backing, from the quiet verse to the busy chorus, without squashing the sound as a compressor does.",
                ),
            );
            let rides = self.options.ride != Ride::None;
            ui.horizontal(|ui| {
                let label = ui.add(egui::Label::new(RichText::new(name).size(14.0)).sense(Sense::hover()));
                explain(label, lang, name, &help);
                hears(ui, Decision::Ride);
                ear(ui, lang, rides);
            });
            let choices = [
                (Ride::None, lang.pick("Aucun", "None")),
                (Ride::Lead, lang.pick("Voix seule", "Vocal only")),
                (Ride::All, lang.pick("Toutes les pistes", "All tracks")),
            ];
            if let Some(ride) = segmented(ui, self.options.ride, &choices) {
                self.options.ride = ride;
                changed = true;
            }
            ui.add_space(2.0);
            hears(ui, Decision::Takes);
            changed |= toggle(
                ui,
                lang,
                &mut self.options.takes,
                lang.pick("Niveler les prises", "Level the takes"),
                &Help::new(
                    lang,
                    (
                        "Quand une voix est faite de morceaux de plusieurs prises (comping), chaque prise est d'abord ramenée au niveau des autres, par un palier du fader à chaque raccord (4 dB au plus). Le suivi du fader se fait ensuite sur une voix homogène.",
                        "When a vocal is made of pieces of several takes (a comp), each take is first brought to the level of the others, by a step of the fader at each join (4 dB at most). The fader then follows an even vocal.",
                    ),
                    (
                        "Deux prises ne sont jamais chantées au même niveau ni à la même distance du micro : sans cela, le volume saute à chaque raccord. Ne sert que pour un projet Bitwig ouvert, où les raccords sont connus.",
                        "Two takes are never sung at the same level or at the same distance from the microphone: without this, the loudness jumps at each join. Only of use for an opened Bitwig project, where the joins are known.",
                    ),
                ),
            );
            if self.options.ride != Ride::None {
                changed |= slide(
                    ui,
                    lang,
                    lang.pick("Ampleur du suivi", "Depth of the moves"),
                    &Help::new(
                        lang,
                        (
                            "Jusqu'où les faders ont le droit d'aller. À 100 % : ±3 dB sur la voix, ±1,5 dB sur les autres pistes.",
                            "How far the faders may go. At 100 %: ±3 dB on the vocal, ±1.5 dB on the other tracks.",
                        ),
                        (
                            "Plus bas, les nuances du jeu sont gardées. Plus haut, chaque mot reste au même niveau, au prix d'un chant moins vivant.",
                            "Lower, the dynamics of the playing are kept. Higher, every word stays at the same level, and the singing is less alive.",
                        ),
                    ),
                    &mut self.options.ride_depth,
                    (0.5, 2.0),
                    0.05,
                    percent,
                );
            }
        });

        group(ui, lang.pick("Respirations", "Breaths"), &mut |ui| {
            hears(ui, Decision::Breaths);
            changed |= slide(
                ui,
                lang,
                lang.pick("Baisse au fader", "Fader down by"),
                &Help::new(
                    lang,
                    (
                        "Ce dont le fader de la voix descend sur chaque respiration, par des points d'automation du volume. La respiration reste dans la prise, moins forte. À 0, elles sont laissées au plugin Épure.",
                        "How far the fader of the voice comes down on each breath, by points of volume automation. The breath stays in the take, lower. At 0, they are left to the Épure plugin.",
                    ),
                    (
                        "Une voix compressée fait remonter ses respirations. Les baisser de 4 à 8 dB les garde humaines sans qu'elles distraient ; les points se voient et se corrigent un par un dans Bitwig. Il faut les plugins activés pour les trouver.",
                        "A compressed voice brings its breaths up. Taking them down by 4 to 8 dB keeps them human without distracting; the points can be seen and changed one by one in Bitwig. The plugins must be on to find them.",
                    ),
                ),
                &mut self.options.breaths,
                (0.0, 12.0),
                0.5,
                |value| format!("−{} dB", lang.plain(value)),
            );
        });

        group(ui, lang.pick("Calage au tempo", "Timing"), &mut |ui| {
            let name = "Tempo";
            let help = Help::new(
                lang,
                (
                    "Tempo du morceau. Le son n'est pas remis à ce tempo : il place l'automation et donne la grille du calage. Ne le changez pas ensuite dans Bitwig.",
                    "Tempo of the song. The sound is not brought to this tempo: it places the automation and gives the grid of the timing. Do not change it in Bitwig afterwards.",
                ),
                (
                    "Le calage n'a de sens que si c'est le tempo auquel le morceau a été joué. Pour un projet Bitwig, il est lu dans le projet.",
                    "The timing only makes sense if this is the tempo the song was played at. For a Bitwig project, it is read from the project.",
                ),
            );
            let mut bpm = self.bpm;
            let mut settled = false;
            row(ui, lang, name, &help, |ui| {
                let field = ui.add(
                    egui::DragValue::new(&mut bpm)
                        .range(20.0..=666.0)
                        .speed(0.25)
                        .max_decimals(2)
                        .suffix(" BPM"),
                );
                settled = field.drag_stopped() || field.lost_focus();
            });
            self.bpm = bpm;
            if settled && (self.options.align > 0.0 || self.options.tight > 0.0) && self.bpm != self.mixed_bpm {
                changed = true;
            }
            hears(ui, Decision::Tight);
            changed |= slide(
                ui,
                lang,
                lang.pick("Instruments", "Instruments"),
                &Help::new(
                    lang,
                    (
                        "Là où les instruments s'écartent du clic au fil du morceau, ils y sont ramenés de cette part du chemin, par un léger étirement qui garde la hauteur et le jeu de chaque coup. Les voix les suivent. Le projet joue alors une copie recalée de la piste.",
                        "Where the instruments drift from the click along the song, they are brought back to it this share of the way, by a slight stretch that keeps the pitch and the feel of each stroke. The vocals go with them. The project then plays a copy of the track put back in time.",
                    ),
                    (
                        "Resserre un morceau joué au clic mais qui flotte par endroits. Mettez 0 si le morceau n'a pas été joué au clic, ou si vous entendez un flottement sur une piste.",
                        "Tightens a song played to a click that wanders in places. Set 0 if the song was not played to a click, or if you hear a wobble on a track.",
                    ),
                ),
                &mut self.options.tight,
                (0.0, 1.0),
                0.05,
                percent,
            );
            hears(ui, Decision::Align);
            changed |= slide(
                ui,
                lang,
                lang.pick("Voix", "Vocals"),
                &Help::new(
                    lang,
                    (
                        "Les voix sont coupées à leurs silences et chaque morceau glisse vers la ligne la plus proche de la grille, de cette part du chemin, avec un court fondu à chaque coupe. La grille est lue sur les autres pistes ; si elles ne s'y tiennent pas, rien n'est déplacé.",
                        "The vocals are cut at their silences and each piece slides towards the nearest line of the grid, this share of the way, with a short fade at each cut. The grid is read from the other tracks; if they do not sit on it, nothing is moved.",
                    ),
                    (
                        "Rattrape les entrées en avance ou en retard. 50 % resserre sans rendre le chant mécanique ; 100 % pose chaque entrée sur la grille.",
                        "Catches the entries that are early or late. 50 % tightens without making the singing mechanical; 100 % puts every entry on the grid.",
                    ),
                ),
                &mut self.options.align,
                (0.0, 1.0),
                0.05,
                percent,
            );
            let help = Help::new(
                lang,
                (
                    "Les lignes sur lesquelles les voix sont calées : croches (1/8) ou doubles croches (1/16).",
                    "The lines the vocals are put on: eighth notes (1/8) or sixteenth notes (1/16).",
                ),
                (
                    "1/16 pour un chant rapide ou syncopé. 1/8 pour un chant posé, où une entrée sur la double croche serait plutôt une erreur.",
                    "1/16 for fast or syncopated singing. 1/8 for laid-back singing, where an entry on a sixteenth would rather be a mistake.",
                ),
            );
            row(ui, lang, lang.pick("Grille des voix", "Vocal grid"), &help, |ui| {
                if let Some(per_beat) = segmented(ui, self.options.per_beat, &[(2, "1/8"), (4, "1/16")]) {
                    self.options.per_beat = per_beat;
                    changed = true;
                }
            });
        });

        group(ui, lang.pick("Voix et plugins", "Vocals and plugins"), &mut |ui| {
            ui.add_enabled_ui(regie::chain::AVAILABLE, |ui| {
                hears(ui, Decision::Plugins);
            changed |= toggle(
                    ui,
                    lang,
                    &mut self.options.plugins,
                    "Plugins",
                    &Help::new(
                        lang,
                        (
                            "Tessiture, Épure et Relief sur les voix, Relief sur les instruments dont le niveau varie beaucoup. Le son passe vraiment par eux ici, et ils sont posés, réglés, sur les pistes du projet.",
                            "Tessiture, Épure and Relief on the vocals, Relief on the instruments whose level ranges widely. The sound really goes through them here, and they are put, set, on the tracks of the project.",
                        ),
                        (
                            "Ce sont les traitements de base d'une voix : justesse, nettoyage, compression. Dans Bitwig ils s'ouvrent sur ces réglages, que vous pouvez retoucher ou éteindre.",
                            "These are the basic treatments of a voice: tuning, cleaning, compression. In Bitwig they open on these settings, which you can adjust or switch off.",
                        ),
                    ),
                );
            });
            if !self.options.plugins {
                return;
            }
            let help = Help::new(
                lang,
                (
                    "Naturel : nettoyée et tenue légèrement. Moderne : proche, brillante, stable. Vintage : ronde, compression qui respire. Intime : très proche, respirations gardées. Parlé, rap : ferme, chaque mot au même niveau.",
                    "Natural: cleaned and held lightly. Modern: close, bright, steady. Vintage: round, a compressor that breathes. Intimate: very close, breaths kept. Spoken, rap: firm, every word at the same level.",
                ),
                (
                    "Donne la couleur d'ensemble de la voix. Le plus simple est de les essayer à l'écoute, en basculant Avant / Après.",
                    "Gives the overall colour of the voice. The simplest is to try them by ear, switching Before / After.",
                ),
            );
            row(ui, lang, lang.pick("Style de voix", "Vocal style"), &help, |ui| {
                let mut chosen = self.options.voice;
                egui::ComboBox::from_id_salt("voice")
                    .selected_text(report::style(lang, chosen))
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for style in regie::chain::Style::ALL {
                            ui.selectable_value(&mut chosen, style, report::style(lang, style));
                        }
                    });
                if chosen != self.options.voice {
                    self.options.voice = chosen;
                    changed = true;
                }
            });
            changed |= slide(
                ui,
                lang,
                lang.pick("Dose", "Amount"),
                &Help::new(
                    lang,
                    (
                        "Combien du style est appliqué : nettoyage, compression et couleur.",
                        "How much of the style is applied: cleaning, compression and colour.",
                    ),
                    (
                        "Baissez si la voix sonne trop traitée, montez si elle manque de tenue ou de présence.",
                        "Lower it if the voice sounds too processed, raise it if it lacks steadiness or presence.",
                    ),
                ),
                &mut self.options.amount,
                (0.0, regie::chain::MOST),
                0.05,
                percent,
            );
            hears(ui, Decision::Plate);
            changed |= slide(
                ui,
                lang,
                lang.pick("Réverbe à plaque", "Plate reverb"),
                &Help::new(
                    lang,
                    (
                        "Part de la réverbe Tôle posée sur les voix, après le compresseur. Sa durée est calée sur le tempo (deux temps) et elle se retire un peu pendant le chant. À 0, Tôle n'est pas posée.",
                        "Share of the Tôle reverb put on the vocals, after the compressor. Its decay is set to the tempo (two beats) and it ducks a little while singing. At 0, Tôle is not put on.",
                    ),
                    (
                        "Une voix sèche paraît collée devant le mix ; 10 à 20 % de plaque lui donnent de l'espace sans l'éloigner. Tous les réglages restent modifiables dans le plugin, dans Bitwig.",
                        "A dry vocal seems stuck in front of the mix; 10 to 20 % of plate gives it space without pushing it back. Every control can still be changed in the plugin, in Bitwig.",
                    ),
                ),
                &mut self.options.plate,
                (0.0, 0.4),
                0.01,
                percent,
            );
            if self.options.plate > 0.0 {
                changed |= slide(
                    ui,
                    lang,
                    lang.pick("Plaque quand la voix est seule", "Plate when the vocal is alone"),
                    &Help::new(
                        lang,
                        (
                            "Ce qu'il reste de la part de plaque là où rien ne joue derrière la voix : à 50 %, une plaque de 15 % descend à 7,5 % dans ces passages, et remonte en deux à trois secondes quand l'accompagnement revient. À 100 %, la part est la même partout.",
                            "What is left of the share of plate where nothing plays behind the vocal: at 50 %, a plate of 15 % goes down to 7.5 % in those passages, and comes back within two or three seconds when the backing returns. At 100 %, the share is the same everywhere.",
                        ),
                        (
                            "Sans rien pour la couvrir, la même réverbe s'entend bien plus : une intro a cappella sonne noyée avec le réglage qui convient au refrain. Dans Bitwig, c'est une automation du bouton « Mix » de Tôle, que vous pouvez redessiner.",
                            "With nothing to cover it, the same reverb is heard much more: an a cappella intro sounds drowned with the setting that suits the chorus. In Bitwig it is an automation of the \"Mix\" control of Tôle, which you can draw again.",
                        ),
                    ),
                    &mut self.options.plate_alone,
                    (0.0, 1.0),
                    0.05,
                    percent,
                );
            }
            hears(ui, Decision::Steady);
            changed |= slide(
                ui,
                lang,
                lang.pick("Stabiliser le tremblement", "Steady the shaking"),
                &Help::new(
                    lang,
                    (
                        "Sur les notes tenues, réduit dans Tessiture ce qui tremble sans être un vibrato : le chevrotement rapide, le vibrato trop large, la hauteur qui flotte. Un vibrato régulier de 4 à 7 Hz n'est pas touché, et une note garde toujours au moins 40 % de son mouvement.",
                        "On held notes, brings down in Tessiture what shakes without being a vibrato: the fast bleat, the vibrato too wide, the pitch that wavers. A regular vibrato of 4 to 7 Hz is left alone, and a note always keeps at least 40 % of its movement.",
                    ),
                    (
                        "Une voix chevrotante ou fragile paraît moins sûre d'elle. 50 % la raffermit sans qu'on entende la correction ; 100 % va au bout de ce que la règle permet. La piste dit combien de notes tremblent ; chaque note se reprend dans Tessiture, réglage « Vibrato ».",
                        "A quavering or fragile voice sounds less sure of itself. 50 % firms it up without the correction being heard; 100 % goes as far as the rule allows. The track says how many notes shake; each note can be set again in Tessiture, \"Vibrato\" control.",
                    ),
                ),
                &mut self.options.steady,
                (0.0, 1.0),
                0.05,
                percent,
            );
            hears(ui, Decision::Warmth);
            changed |= slide(
                ui,
                lang,
                lang.pick("Chaleur si fragile", "Warmth if fragile"),
                &Help::new(
                    lang,
                    (
                        "Le plus qu'une voix dont les notes tremblent reçoit à 220 Hz, par demi-décibels. La dose suit la part de notes tremblantes : rien si la voix est stable, tout à partir de 40 % de notes tremblantes.",
                        "The most a voice whose notes shake is given at 220 Hz, by half decibels. The dose follows the share of shaking notes: nothing if the voice is steady, all of it from 40 % of shaking notes.",
                    ),
                    (
                        "Un peu de corps dans le bas-médium donne de l'assise à une voix mince ou tremblante. C'est une bande d'égaliseur ordinaire, visible sur la piste et modifiable dans Bitwig. À 0, la voix n'est pas réchauffée.",
                        "A little body in the low mids gives footing to a thin or shaky voice. It is an ordinary equaliser band, shown on the track and yours to change in Bitwig. At 0, the voice is not warmed.",
                    ),
                ),
                &mut self.options.warmth,
                (0.0, 3.0),
                0.5,
                |value| format!("+{} dB", lang.plain(value)),
            );
            hears(ui, Decision::Tune);
            changed |= slide(
                ui,
                lang,
                lang.pick("Justesse", "Tuning"),
                &Help::new(
                    lang,
                    (
                        "Part du chemin que chaque note fait vers la note de sa gamme, dans Tessiture. À 0, Tessiture n'est pas posé. Les notes déjà justes ne sont pas touchées.",
                        "Share of the way each note goes to the note of its scale, in Tessiture. At 0, Tessiture is not put on. Notes already in tune are left alone.",
                    ),
                    (
                        "50 % corrige en gardant le naturel du chant ; 100 % pose chaque note juste, ce qui peut s'entendre comme un effet.",
                        "50 % corrects and keeps the singing natural; 100 % puts every note in tune, which may be heard as an effect.",
                    ),
                ),
                &mut self.options.tune,
                (0.0, 1.0),
                0.05,
                percent,
            );
            if self.options.tune <= 0.0 {
                return;
            }
            // The scale read from what is sung, as the mix shown found it.
            let read = self.mix.as_ref().and_then(|mix| {
                mix.tracks
                    .iter()
                    .flat_map(|track| &track.devices)
                    .find_map(|device| match &device.summary {
                        regie::chain::Summary::Tuned { root, .. } => Some(*root),
                        _ => None,
                    })
            });
            let every = lang.pick("tous les demi-tons", "every semitone");
            let shown = match (self.options.key, read) {
                (Some(root), _) => plain(report::scale(lang, root)),
                (None, Some(Some(root))) => format!("auto : {}", plain(report::scale(lang, root))),
                (None, Some(None)) => format!("auto : {every}"),
                (None, None) => "auto".to_string(),
            };
            // Not read: the wrong notes stay, each on its nearest semitone.
            let unread = self.options.key.is_none() && read == Some(None);
            let name = lang.pick("Gamme", "Scale");
            let help = Help::new(
                lang,
                (
                    "La gamme vers laquelle Tessiture ramène les notes. Auto : lue dans ce qui est chanté. Si elle n'est pas reconnue (affichée en jaune), chaque note va au demi-ton le plus proche.",
                    "The scale Tessiture brings the notes to. Auto: read from what is sung. If it is not recognised (shown in yellow), each note goes to the nearest semitone.",
                ),
                (
                    "Avec la bonne tonalité, une fausse note est ramenée dans la gamme au lieu d'être posée sur le demi-ton voisin, qui peut être faux lui aussi. Si « auto » se trompe, donnez la tonalité du morceau.",
                    "With the right key, a wrong note is brought into the scale instead of being put on the next semitone, which may be wrong too. If \"auto\" gets it wrong, give the key of the song.",
                ),
            );
            let label = ui.add(egui::Label::new(RichText::new(name).size(14.0)).sense(Sense::hover()));
            explain(label, lang, name, &help);
            let mut chosen = self.options.key;
            let text = RichText::new(shown).color(if unread { WARN } else { TEXT });
            egui::ComboBox::from_id_salt("key")
                .selected_text(text)
                .width(ui.available_width() - 8.0)
                .height(420.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, "auto");
                    for root in 0..12u8 {
                        ui.selectable_value(&mut chosen, Some(root), plain(report::scale(lang, root)));
                    }
                });
            if chosen != self.options.key {
                self.options.key = chosen;
                changed = true;
            }
        });

        group(ui, "Master", &mut |ui| {
            use regie::chain::Master;
            ui.add_enabled_ui(regie::chain::AVAILABLE && self.options.plugins, |ui| {
                let help = Help::new(
                    lang,
                    (
                        "Le mix entier passe par Bobine, votre machine à bande. Colle légère : 15 pouces par seconde et le compresseur doux. Bande propre : 30 pouces par seconde, la plus neutre. Lampes : le limiteur à lampes avant la bande. L'entrée est réglée sur le niveau du mix, la sortie ramène la crête où vous l'avez demandée.",
                        "The whole mix goes through Bobine, your tape machine. Light glue: 15 inches per second and the soft compressor. Clean tape: 30 inches per second, the most neutral. Valves: the valve limiter before the tape. The input is set to the level of the mix, the output brings the peak back where you asked for it.",
                    ),
                    (
                        "La bande soude les pistes entre elles et arrondit les pointes : le mix sonne plus fort à crête égale. C'est un choix de couleur, à juger à l'oreille : les écouteurs à côté du nom font entendre le mix sans elle, au même volume. Bobine est posée, réglée, sur le master du projet.",
                        "The tape welds the tracks together and rounds the peaks off: the mix sounds louder at the same peak. It is a choice of colour, to be judged by ear: the headphones beside the name play the mix without it, at the same loudness. Bobine is put, set, on the master of the project.",
                    ),
                );
                if self.options.master != Master::Off {
                    hears(ui, Decision::Master);
                }
                row(ui, lang, lang.pick("Bande (Bobine)", "Tape (Bobine)"), &help, |ui| {
                    let mut chosen = self.options.master;
                    egui::ComboBox::from_id_salt("master")
                        .selected_text(plain(report::master(lang, chosen).to_string()))
                        .width(118.0)
                        .show_ui(ui, |ui| {
                            for master in Master::ALL {
                                ui.selectable_value(&mut chosen, master, report::master(lang, master));
                            }
                        });
                    if chosen != self.options.master {
                        self.options.master = chosen;
                        changed = true;
                    }
                });
            });
            if let Some(tape) = self.mix.as_ref().and_then(|mix| mix.master.as_ref()) {
                let said = plain(report::device(lang, tape));
                ui.add(egui::Label::new(dim(said.trim_start_matches("Bobine : ").to_string()).size(12.0)).wrap());
            }
        });
        if changed {
            self.changed(ui.ctx());
        }
        if let Some(decision) = ui.data_mut(|data| data.remove_temp::<Decision>(egui::Id::new("hear-asked"))) {
            self.hear(ui.ctx(), Hearing::Without(decision));
        }
    }

    /// The mix as a whole, for mastering: its spectrum, its measures and what they call for.
    fn mastering(&mut self, ui: &mut Ui, mix: Option<&Mix>) {
        let lang = self.lang;
        let Some(mastered) = &self.mastered else {
            let said = if mix.is_none() || self.mastered_work.is_some() {
                self.t("Le mix est en cours de mesure…", "The mix is being measured…")
            } else {
                self.t(
                    "Il faut au moins vingt secondes de son pour juger un mix.",
                    "At least twenty seconds of sound are needed to judge a mix.",
                )
            };
            ui.label(dim(said));
            return;
        };
        let reading = &mastered.reading;
        let reference = self
            .reference
            .as_ref()
            .and_then(|name| self.references.iter().find(|profile| &profile.name == name));
        ui.spacing_mut().item_spacing.y = 8.0;

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.label(caps(self.t("Spectre du mix", "Spectrum of the mix")));
                let legend = |ui: &mut Ui, tint: Color32, said: &str| {
                    let (dot, _) = ui.allocate_exact_size(vec2(14.0, 12.0), Sense::hover());
                    ui.painter()
                        .line_segment([dot.left_center(), dot.right_center()], Stroke::new(2.5_f32, tint));
                    ui.label(dim(said));
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(reference) = reference {
                        legend(ui, WARN, &reference.name);
                    }
                    if mastered.before.is_some() {
                        legend(ui, TEXT_DIM, self.t("Avant (pistes telles quelles)", "Before (stems as they were)"));
                    }
                    legend(ui, ACCENT, self.t("Après (le mix proposé)", "After (the proposed mix)"));
                });
            });
            spectrum_chart(
                ui,
                lang,
                &reading.profile.tones,
                mastered.before.as_ref(),
                reference.map(|profile| &profile.tones),
            );
            ui.label(dim(self.t(
                "Part du son dans chaque tiers d'octave, sur tout le morceau. Passez sur une bande pour lire sa valeur.",
                "Share of the sound in each third of an octave, over the whole song. Point at a band to read its value.",
            )));
        });

        let (gain, _) = reading.to_streaming();
        let tiles = [
            (
                self.t("Volume", "Loudness"),
                format!("{} LUFS", lang.signed(reading.loudness)),
                format!(
                    "{} {} dB",
                    self.t("streaming −14 :", "streaming −14:"),
                    lang.signed(gain)
                ),
            ),
            (
                self.t("Crête vraie", "True peak"),
                format!("{} dBTP", lang.signed(reading.true_peak_db)),
                format!(
                    "{} {} dBFS",
                    self.t("échantillon", "sample"),
                    lang.signed(reading.peak_db)
                ),
            ),
            (
                self.t("Dynamique", "Dynamics"),
                format!("{} LU", lang.plain(reading.profile.range_lu)),
                format!(
                    "{} +{} dB",
                    self.t("crêtes", "peaks"),
                    lang.plain(reading.profile.crest_db)
                ),
            ),
            (
                self.t("Pente du spectre", "Fall of the spectrum"),
                format!("{} dB/oct", lang.signed(reading.slope)),
                self.t("usage : environ −2", "custom: about −2").to_string(),
            ),
            (
                self.t("Stéréo", "Stereo"),
                lang.signed(reading.correlation),
                format!(
                    "{} {} dB",
                    self.t("grave large", "wide lows"),
                    lang.signed(reading.low_side_db)
                ),
            ),
        ];
        let per_row = ((ui.available_width() + 8.0) / 188.0).floor().clamp(2.0, 5.0) as usize;
        let width = (ui.available_width() - 8.0 * (per_row as f32 - 1.0)) / per_row as f32;
        for row in tiles.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (name, value, under) in row {
                    card().show(ui, |ui| {
                        ui.set_width(width - 30.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(caps(name));
                            ui.label(RichText::new(value).font(medium(19.0)).color(TEXT));
                            ui.label(dim(under.as_str()));
                        });
                    });
                }
            });
        }

        ui.add_space(4.0);
        ui.label(caps(self.t("Conseils pour le mastering", "Advice for mastering")));
        let tape = mix.is_some_and(|mix| mix.master.is_some());
        for advice in mastering::advice(lang, reading, tape, reference) {
            let (tint, mark) = match advice.weight {
                Weight::Fine => (GOOD, self.t("Bon", "Fine")),
                Weight::Note => (ACCENT, self.t("À savoir", "To know")),
                Weight::Care => (WARN, self.t("À reprendre", "To take up")),
            };
            let shown = card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&advice.title).font(medium(14.5)).color(TEXT));
                            ui.label(RichText::new(mark).font(medium(11.5)).color(tint));
                        });
                        ui.add(
                            egui::Label::new(RichText::new(plain(advice.text.clone())).size(13.5).color(TEXT_DIM))
                                .wrap(),
                        );
                    });
                });
            });
            let edge = shown.response.rect;
            ui.painter().rect_filled(
                Rect::from_min_max(edge.left_top() + vec2(1.0, 8.0), edge.left_bottom() + vec2(4.0, -8.0)),
                2.0,
                tint,
            );
        }
        ui.label(dim(self.t(
            "Ce sont des mesures et des usages, pas un jugement : Régie ne masterise pas, et l'oreille décide.",
            "These are measures and customs, not a judgement: Régie does not master, and the ear decides.",
        )));
    }

    /// The mix measured before and after, as a row of figures.
    fn measures(&self, ui: &mut Ui, mix: &Mix) {
        let lang = self.lang;
        let mut figures: Vec<(&str, &str, String, String, Option<bool>)> = Vec::new();
        if let (Some(was), Some(is)) = (mix.was.lead, mix.is.lead) {
            figures.push((
                lang.pick("Voix / reste", "Vocal / rest"),
                lang.pick(
                    "Volume de la voix face à la somme des autres pistes pendant qu'elle chante, en LU. La cible est 0.",
                    "Loudness of the vocal against the sum of the other tracks while it sings, in LU. The target is 0.",
                ),
                lang.signed(was.0),
                lang.signed(is.0),
                Some(is.0.abs() <= was.0.abs()),
            ));
            figures.push((
                lang.pick("Écart de la voix", "Wander of the vocal"),
                lang.pick(
                    "De combien la voix s'écarte de ce niveau les deux tiers du temps, en LU.",
                    "How far the vocal strays from that level two thirds of the time, in LU.",
                ),
                format!("±{}", lang.plain(was.1)),
                format!("±{}", lang.plain(is.1)),
                Some(is.1 <= was.1),
            ));
        }
        if let (Some(was), Some(is)) = (mix.was.covered, mix.is.covered) {
            figures.push((
                lang.pick("Voix couverte", "Vocal covered"),
                lang.pick(
                    "Niveau de la piste qui couvre le plus la voix, dans sa pire bande, par rapport à la voix, en dB.",
                    "Level of the track that covers the vocal most, in its worst band, against the vocal, in dB.",
                ),
                lang.signed(was),
                lang.signed(is),
                Some(is <= was),
            ));
        }
        figures.push((
            lang.pick("Gauche / droite", "Left / right"),
            lang.pick(
                "Volume du canal gauche face au droit, en LU.",
                "Loudness of the left channel against the right one, in LU.",
            ),
            lang.signed(mix.was.left_over_right),
            lang.signed(mix.is.left_over_right),
            Some(mix.is.left_over_right.abs() <= 0.8),
        ));
        figures.push((
            lang.pick("Volume (LUFS)", "Loudness (LUFS)"),
            lang.pick(
                "Volume du mix. « Avant » est ramené au volume d'« après » pour comparer à l'écoute.",
                "Loudness of the mix. \"Before\" is brought to the loudness of \"after\" to compare by ear.",
            ),
            lang.plain(mix.was.loudness),
            lang.plain(mix.is.loudness),
            None,
        ));
        figures.push((
            lang.pick("Crête (dBFS)", "Peak (dBFS)"),
            lang.pick("Plus haut échantillon du mix.", "Highest sample of the mix."),
            lang.plain(mix.was.peak_db),
            lang.plain(mix.is.peak_db),
            None,
        ));
        let gap = 8.0;
        // On two lines when one would squeeze the names out of their cards.
        let fits = (ui.available_width() - gap * (figures.len() - 1) as f32) / figures.len() as f32 >= 138.0;
        let each = if fits { figures.len() } else { figures.len().div_ceil(2) };
        let width = ((ui.available_width() - gap * (each - 1) as f32) / each as f32).floor();
        for line in figures.chunks(each) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (name, hint, was, is, better) in line {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, if fits { 78.0 } else { 58.0 }), Sense::hover());
                    let painter = ui.painter().with_clip_rect(rect);
                    painter.rect_filled(rect, 10.0, CARD);
                    painter.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
                    let ink = match *better {
                        Some(true) => GOOD,
                        Some(false) => WARN,
                        None => TEXT,
                    };
                    // A mark on the side says at a glance whether the figure got better.
                    if better.is_some() {
                        let mark = Rect::from_min_max(
                            rect.left_top() + vec2(0.0, 14.0),
                            rect.left_bottom() + vec2(3.0, -14.0),
                        );
                        painter.rect_filled(mark, 1.5, ink);
                    }
                    let galley = painter.layout_no_wrap(name.to_uppercase(), medium(10.5), TEXT_DIM);
                    painter.galley(rect.left_top() + vec2(14.0, 11.0), galley, TEXT_DIM);
                    let after = painter.text(
                        rect.left_top() + vec2(14.0, if fits { 52.0 } else { 49.0 }),
                        Align2::LEFT_BOTTOM,
                        is,
                        medium(if fits { 22.0 } else { 19.0 }),
                        ink,
                    );
                    // Under the figure, or beside it when the cards are kept low.
                    let (at, anchor) = if fits {
                        (pos2(after.left(), rect.bottom() - 9.0), Align2::LEFT_BOTTOM)
                    } else {
                        (pos2(rect.right() - 12.0, rect.bottom() - 12.0), Align2::RIGHT_BOTTOM)
                    };
                    painter.text(
                        at,
                        anchor,
                        format!("{} {was}", lang.pick("avant", "before")),
                        FontId::proportional(12.0),
                        TEXT_DIM,
                    );
                    response.on_hover_text(*hint);
                }
            });
        }
        ui.add_space(2.0);
    }

    /// The song from start to end, to see where the playback is and to move it.
    fn overview(&mut self, ui: &mut Ui, mix: &Mix) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(rect, 10.0, WELL);
        painter.rect_stroke(rect, 10.0, Stroke::new(1.0_f32, LINE), StrokeKind::Inside);
        let peaks = &self.peaks[usize::from(self.player.after())];
        let played = (self.player.position() / mix.after.frames().max(1) as f64) as f32;
        let tint = if self.player.after() { ACCENT } else { TEXT_DIM };
        let inner = rect.shrink2(vec2(10.0, 7.0));
        let width = inner.width() / OVERVIEW as f32;
        for (bar, peak) in peaks.iter().enumerate() {
            let x = inner.left() + (bar as f32 + 0.5) * width;
            let half = (peak.clamp(0.0, 1.0).sqrt() * inner.height() * 0.5).max(0.5);
            let ink = if (bar as f32 + 0.5) / OVERVIEW as f32 <= played {
                tint
            } else {
                mixed(WELL, tint, 0.36)
            };
            painter.line_segment(
                [pos2(x, inner.center().y - half), pos2(x, inner.center().y + half)],
                Stroke::new(width.max(1.0) * 0.7, ink),
            );
        }
        let x = inner.left() + inner.width() * played.clamp(0.0, 1.0);
        painter.line_segment(
            [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
            Stroke::new(1.5_f32, TEXT),
        );
        let share = |pointer: Pos2| ((pointer.x - inner.left()) / inner.width()).clamp(0.0, 1.0);
        if let Some(pointer) = response.hover_pos() {
            // Where a click would take the playback, and what time that is.
            let x = inner.left() + inner.width() * share(pointer);
            painter.line_segment(
                [pos2(x, rect.top() + 2.0), pos2(x, rect.bottom() - 2.0)],
                Stroke::new(1.0_f32, mixed(WELL, TEXT, 0.55)),
            );
            let label = clock(share(pointer) as f64 * mix.seconds);
            let left = x + 46.0 > rect.right();
            painter.text(
                pos2(if left { x - 5.0 } else { x + 5.0 }, rect.top() + 3.0),
                if left { Align2::RIGHT_TOP } else { Align2::LEFT_TOP },
                label,
                FontId::monospace(11.0),
                TEXT,
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some(pointer) = response.interact_pointer_pos() {
            self.player.seek(share(pointer) as f64 * mix.after.frames() as f64);
        }
    }

    /// Moves the playback by so many seconds, within the song.
    fn jump(&self, mix: &Mix, seconds: f64) {
        let last = (mix.after.frames() as f64 - 2.0).max(0.0);
        self.player
            .seek((self.player.position() + seconds * mix.rate as f64).clamp(0.0, last));
    }

    /// Says whether what is heard is the mix of the settings shown.
    fn heard(&mut self, ui: &mut Ui) {
        let pill = |ui: &mut Ui, tint: Color32, strength: f32, text: &str, busy: bool| {
            egui::Frame::new()
                .fill(mixed(FACE, tint, 0.2 * strength))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(9, 3))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if busy {
                        ui.add(egui::Spinner::new().size(12.0).color(tint));
                    } else {
                        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot.center(), 3.5, mixed(FACE, tint, strength));
                    }
                    ui.label(RichText::new(text).size(12.0).color(mixed(TEXT_DIM, tint, strength)));
                });
        };
        if self.working.is_some() {
            let text = self.t(
                "Réglages modifiés : vous entendez encore le mix précédent…",
                "Settings changed: you still hear the previous mix…",
            );
            pill(ui, WARN, 1.0, text, true);
            return;
        }
        let since = self.applied.map(|at| at.elapsed()).filter(|since| *since < SAID);
        match since {
            Some(since) => {
                // Bright for a while, then it fades into the quiet line.
                let left = 1.0 - (since.as_secs_f32() / SAID.as_secs_f32()).powi(3);
                let text = self.t(
                    "Nouveaux réglages appliqués : c'est ce que vous entendez",
                    "New settings applied: this is what you hear",
                );
                pill(ui, GOOD, 0.35 + 0.65 * left, text, false);
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            None => {
                let text = self.t(
                    "L'écoute suit les réglages affichés",
                    "What you hear follows the settings shown",
                );
                pill(ui, GOOD, 0.35, text, false);
            }
        }
    }

    fn transport(&mut self, ui: &mut Ui) {
        let Some(mix) = self.mix.clone() else { return };
        self.overview(ui, &mix);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let playing = self.player.playing();
            let button = round(ui, 42.0, ACCENT, |painter, centre, ink| {
                if playing {
                    for x in [-4.5, 4.5] {
                        painter.rect_filled(Rect::from_center_size(centre + vec2(x, 0.0), vec2(4.5, 14.0)), 1.0, ink);
                    }
                } else {
                    let points = vec![centre + vec2(-5.0, -8.0), centre + vec2(8.0, 0.0), centre + vec2(-5.0, 8.0)];
                    painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
                }
            });
            if button.on_hover_text(self.t("Lecture / pause (Espace)", "Play / pause (Space)")).clicked() {
                self.player.set_playing(!playing);
            }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let start = round(ui, 28.0, BUTTON, |painter, centre, _| {
                    painter.rect_filled(Rect::from_center_size(centre + vec2(-5.0, 0.0), vec2(2.5, 11.0)), 0.5, TEXT);
                    let points = vec![centre + vec2(5.5, -5.5), centre + vec2(-3.0, 0.0), centre + vec2(5.5, 5.5)];
                    painter.add(Shape::convex_polygon(points, TEXT, Stroke::NONE));
                });
                if start
                    .on_hover_text(self.t("Revenir au début (Début)", "Back to the start (Home)"))
                    .clicked()
                {
                    self.player.seek(0.0);
                }
                let back = egui::Button::new(RichText::new("−10 s").size(12.5)).corner_radius(14.0);
                if ui
                    .add(back)
                    .on_hover_text(self.t("Reculer de 10 secondes (←)", "Go back 10 seconds (←)"))
                    .clicked()
                {
                    self.jump(&mix, -JUMP);
                }
                let forth = egui::Button::new(RichText::new("+10 s").size(12.5)).corner_radius(14.0);
                if ui
                    .add(forth)
                    .on_hover_text(self.t("Avancer de 10 secondes (→)", "Go forward 10 seconds (→)"))
                    .clicked()
                {
                    self.jump(&mix, JUMP);
                }
            });
            ui.add_space(4.0);
            let choices = match &self.hearing {
                Some(Hearing::Without(_)) if self.hearing_ready => {
                    [(false, self.t("Sans", "Without")), (true, self.t("Avec", "With"))]
                }
                Some(Hearing::Solo(..)) if self.hearing_ready => {
                    [(false, self.t("Brute", "Raw")), (true, self.t("Traitée", "Treated"))]
                }
                _ => [(false, self.t("Avant", "Before")), (true, self.t("Après", "After"))],
            };
            if let Some(after) = segmented(ui, self.player.after(), &choices) {
                self.player.set_after(after);
            }
            ui.label(
                RichText::new(clock(self.player.position() / mix.rate as f64))
                    .font(FontId::monospace(15.0))
                    .color(TEXT),
            );
            ui.label(
                RichText::new(format!("/ {}", clock(mix.seconds)))
                    .font(FontId::monospace(12.5))
                    .color(TEXT_DIM),
            );
            if let Some(error) = &self.player.error {
                ui.label(dim(format!("{} ({error})", self.t("Pas de sortie audio", "No audio output"))).color(WARN));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.fresh() && self.writing.is_none();
                let write = primary(self.t("Écrire le projet", "Write the project")).min_size(vec2(190.0, 40.0));
                if ui
                    .add_enabled(ready, write)
                    .on_hover_text(self.t(
                        "Écrit le projet DAWproject à ouvrir dans Bitwig Studio, le mix avant et après, et le rapport.",
                        "Writes the DAWproject file to open in Bitwig Studio, the mix before and after, and the report.",
                    ))
                    .clicked()
                {
                    self.write(ui.ctx());
                }
                if ui.add_enabled(self.picking_folder.is_none(), egui::Button::new(self.t("Dossier…", "Folder…")).min_size(vec2(0.0, 40.0))).on_hover_text(self.t("Choisir où écrire le projet", "Choose where to write the project")).clicked() {
                    let (sender, receiver) = channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = sender.send(rfd::FileDialog::new().pick_folder());
                        ctx.request_repaint();
                    });
                    self.picking_folder = Some(receiver);
                }
                if self.project.is_none() {
                    let label = self.t("Sans copier le son", "Without copying the sound");
                    ui.checkbox(&mut self.linked, label).on_hover_text(self.lang.pick(
                        "Le projet pointe vers vos fichiers au lieu d'en contenir une copie.",
                        "The project points at your files instead of holding a copy.",
                    ));
                }
            });
        });
        ui.horizontal(|ui| {
            match self.hearing.clone() {
                Some(what) => {
                    let said = match &what {
                        Hearing::Without(decision) => format!(
                            "{} {}",
                            self.t("Vous écoutez le mix sans", "You hear the mix without"),
                            decision.name(self.lang)
                        ),
                        Hearing::Solo(_, name) => format!(
                            "{} {name}",
                            self.t("Vous écoutez seule la piste", "You hear alone the track")
                        ),
                    };
                    let waiting = !self.hearing_ready || self.hearing_work.is_some() || !self.fresh();
                    let mut back = false;
                    egui::Frame::new()
                        .fill(mixed(FACE, ACCENT, 0.22))
                        .stroke(Stroke::new(1.0_f32, mixed(FACE, ACCENT, 0.6)))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(9, 3))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            if waiting {
                                ui.add(egui::Spinner::new().size(12.0).color(ACCENT));
                            } else {
                                let (icon, _) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::hover());
                                headphones(ui.painter(), icon.center(), ACCENT);
                            }
                            let said = if self.hearing_ready {
                                said
                            } else {
                                format!("{} : {}", self.t("En préparation", "Getting ready"), said)
                            };
                            ui.label(RichText::new(said).size(12.5).color(TEXT));
                            ui.spacing_mut().button_padding = vec2(8.0, 1.0);
                            back = ui
                                .button(RichText::new(self.t("Revenir au mix", "Back to the mix")).size(12.0))
                                .on_hover_text(self.t("Échap", "Esc"))
                                .clicked();
                        });
                    if back {
                        self.unhear();
                    }
                }
                None => self.heard(ui),
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match &self.written {
                    Some(Ok(folder)) => {
                        if ui
                            .small_button(self.t("Ouvrir le dossier", "Open the folder"))
                            .clicked()
                        {
                            let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
                        }
                        ui.label(
                            RichText::new(format!("{} {}", self.t("Écrit dans", "Written to"), folder.display()))
                                .size(12.0)
                                .color(GOOD),
                        );
                    }
                    Some(Err(error)) => {
                        ui.label(RichText::new(error).size(12.0).color(BAD));
                    }
                    None if self.writing.is_some() => {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(dim(self.t("Écriture…", "Writing…")));
                    }
                    None => {
                        if let Some(folder) = self.out_folder() {
                            ui.add(
                                egui::Label::new(dim(format!(
                                    "{} {}",
                                    self.t("Dossier :", "Folder:"),
                                    folder.display()
                                )))
                                .truncate(),
                            );
                        }
                    }
                }
            });
        });
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.collect(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.add(ctx, &dropped);
        }
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        if ctx.memory(|memory| memory.focused().is_none()) && self.mix.is_some() {
            if ctx.input(|input| input.key_pressed(egui::Key::Space)) {
                self.player.set_playing(!self.player.playing());
            }
            if ctx.input(|input| input.key_pressed(egui::Key::Escape)) && self.hearing.is_some() {
                self.unhear();
            }
            if ctx.input(|input| input.key_pressed(egui::Key::Tab)) {
                self.player.set_after(!self.player.after());
            }
            if let Some(mix) = self.mix.clone() {
                let pressed = |key| ctx.input(|input| input.key_pressed(key));
                if pressed(egui::Key::ArrowLeft) {
                    self.jump(&mix, -JUMP);
                }
                if pressed(egui::Key::ArrowRight) {
                    self.jump(&mix, JUMP);
                }
                if pressed(egui::Key::Home) {
                    self.player.seek(0.0);
                }
            }
        }
        if self.player.playing() {
            ctx.request_repaint();
        }

        let bar = egui::Frame::new()
            .fill(PANEL)
            .inner_margin(egui::Margin::symmetric(18, 11));
        egui::TopBottomPanel::top("top")
            .frame(bar)
            .show_separator_line(false)
            .show(ctx, |ui| self.top(ui));
        if !self.sources.is_empty() {
            egui::TopBottomPanel::bottom("transport")
                .frame(
                    egui::Frame::new()
                        .fill(PANEL)
                        .inner_margin(egui::Margin::symmetric(18, 12)),
                )
                .show_separator_line(false)
                .show(ctx, |ui| self.transport(ui));
            egui::SidePanel::left("settings")
                .exact_width(SETTINGS_WIDTH)
                .resizable(false)
                .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin {
                    left: 18,
                    right: 4,
                    top: 12,
                    bottom: 0,
                }))
                .show_separator_line(false)
                .show_animated(ctx, self.settings_shown, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 10.0);
                        self.decisions(ui);
                        ui.add_space(10.0);
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin {
                left: 18,
                right: 18,
                top: 12,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                if let Some(error) = self.error.clone() {
                    egui::Frame::new()
                        .fill(mixed(CARD, BAD, 0.18))
                        .stroke(Stroke::new(1.0_f32, mixed(CARD, BAD, 0.5)))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(RichText::new(error).color(TEXT)).wrap());
                            });
                        });
                    ui.add_space(4.0);
                }
                if let Some((path, _)) = &self.opening {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    ui.add_space(ui.available_height() * 0.4);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Spinner::new().size(26.0));
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{} {name}…", self.t("Lecture de", "Reading"))).size(16.0));
                        ui.label(dim(self.t(
                            "Les pistes du projet sont mises à plat, une par une.",
                            "The tracks of the project are laid flat, one by one.",
                        )));
                    });
                } else if self.sources.is_empty() {
                    self.empty(ui, hovering);
                } else {
                    let mix = self.mix.clone();
                    if let Some(mix) = &mix {
                        self.measures(ui, mix);
                    }
                    let remarks = self.remarks(mix.as_deref());
                    self.views(ui, &remarks);
                    match self.view {
                        View::Tracks => self.tracks(ui),
                        View::Remarks => {
                            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                self.notices(ui, &remarks);
                            });
                        }
                        View::Mastering => {
                            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                                self.mastering(ui, mix.as_deref());
                            });
                        }
                        View::Reference => {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| match &mix {
                                    Some(mix) => self.against(ui, mix),
                                    None => {
                                        ui.label(dim(
                                            self.t("Le mix est en cours de calcul…", "The mix is being worked out…")
                                        ));
                                    }
                                });
                        }
                    }
                }
                if self.working.is_some() {
                    let corner = ui.max_rect().right_top() + vec2(-150.0, -2.0);
                    let mut child =
                        ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(corner, vec2(150.0, 20.0))));
                    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(dim(self.t("Analyse…", "Working…")));
                        ui.add(egui::Spinner::new().size(13.0));
                    });
                }
                if hovering && !self.sources.is_empty() {
                    let area = ui.max_rect();
                    ui.painter()
                        .rect_stroke(area, 10.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Inside);
                }
            });
    }
}

fn main() -> eframe::Result {
    let mut lang = Lang::of_system();
    let mut inputs = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--lang" => match args.next().as_deref() {
                Some("fr") => lang = Lang::Fr,
                Some("en") => lang = Lang::En,
                _ => {}
            },
            _ => inputs.push(PathBuf::from(arg)),
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Régie")
            .with_app_id("regie")
            .with_icon(icon())
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Régie",
        options,
        Box::new(move |context| Ok(Box::new(App::new(context, lang, inputs)))),
    )
}
