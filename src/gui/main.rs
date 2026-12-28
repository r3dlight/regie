//! `regie-gui`: the window. Drop the stems of a song on it, check what each track is, listen to
//! the mix before and after, and write the project.

mod player;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2,
};
use player::Player;
use regie::dawproject::Band;
use regie::mix::{self, Mix, MixError, Options, Ride, Source, Track};
use regie::report::{self, Lang};
use regie::roles::{self, Reading, Role};
use regie::session::{self, Held, Session, Standing};
use regie::{demo, output, wav};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FACE: Color32 = Color32::from_rgb(23, 25, 31);
const WELL: Color32 = Color32::from_rgb(14, 16, 21);
const CARD: Color32 = Color32::from_rgb(31, 34, 42);
const ROW_HOVER: Color32 = Color32::from_rgb(36, 40, 49);
const LINE: Color32 = Color32::from_rgb(44, 48, 58);
const TEXT: Color32 = Color32::from_rgb(226, 230, 238);
const TEXT_DIM: Color32 = Color32::from_rgb(134, 143, 158);
const BUTTON: Color32 = Color32::from_rgb(48, 53, 64);
const BUTTON_HOVER: Color32 = Color32::from_rgb(63, 69, 83);
const ACCENT: Color32 = Color32::from_rgb(84, 198, 226);
const ACCENT_INK: Color32 = Color32::from_rgb(8, 30, 38);
const GOOD: Color32 = Color32::from_rgb(126, 214, 140);
const WARN: Color32 = Color32::from_rgb(244, 208, 104);
const BAD: Color32 = Color32::from_rgb(240, 84, 72);

/// Widths of the columns of the track table, after the name, which takes what is left.
const ROLE_WIDTH: f32 = 152.0;
const PAN_WIDTH: f32 = 88.0;
const REMOVE_WIDTH: f32 = 26.0;
const ROW_HEIGHT: f32 = 46.0;
/// How long the window says that what is heard has just changed.
const SAID: Duration = Duration::from_secs(5);
/// How far the arrow keys and the buttons beside the play button move in the song, in seconds.
const JUMP: f64 = 10.0;
/// Bars of the overview of the song under the tracks.
const OVERVIEW: usize = 480;

/// Widths of the columns that give way when the window is narrow.
struct Columns {
    name: f32,
    fader: f32,
    filters: f32,
    ride: f32,
}

impl Columns {
    fn for_width(width: f32) -> Self {
        let free = (width - 14.0 - ROLE_WIDTH - PAN_WIDTH - REMOVE_WIDTH).max(540.0);
        let name = (free * 0.24).clamp(140.0, 340.0);
        let fader = (free * 0.2).clamp(140.0, 230.0);
        let filters = (free * 0.36).clamp(130.0, 460.0);
        Self {
            name,
            fader,
            filters,
            ride: (free - name - fader - filters).max(110.0),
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
}

impl App {
    fn new(context: &eframe::CreationContext<'_>, lang: Lang, inputs: Vec<PathBuf>) -> Self {
        style(&context.egui_ctx);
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
        };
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
    fn close(&mut self) {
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
                            // Said only when a mix was already there to be heard.
                            self.applied = self.mix.as_ref().map(|_| Instant::now());
                            self.player.load(Some(mix.clone()));
                            self.mix = Some(mix);
                        }
                        Err(error) => {
                            self.error = Some(report::mix_error(self.lang, &error));
                            self.mix = None;
                            self.player.load(None);
                        }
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

fn style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = FACE;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = WELL;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = mixed(CARD, ACCENT, 0.45);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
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
        widgets.corner_radius = 6.0.into();
        widgets.expansion = 0.0;
    }
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.combo_width = ROLE_WIDTH - 12.0;
    style.spacing.slider_width = 150.0;
    for (text_style, size) in [
        (egui::TextStyle::Body, 14.0),
        (egui::TextStyle::Button, 14.0),
        (egui::TextStyle::Small, 11.5),
        (egui::TextStyle::Heading, 21.0),
    ] {
        style.text_styles.insert(text_style, FontId::proportional(size));
    }
    ctx.set_style(style);
}

/// A text with the signs of sharp and flat written as the fonts of the window have them.
fn plain(text: String) -> String {
    text.replace('♯', "#").replace('♭', "b")
}

fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).color(TEXT_DIM).size(12.0)
}

fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(ACCENT_INK).strong()).fill(ACCENT)
}

/// A choice between a few words, side by side. Returns the one clicked.
fn segmented<T: Copy + PartialEq>(ui: &mut Ui, current: T, choices: &[(T, &str)]) -> Option<T> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (value, label) in choices {
            let chosen = *value == current;
            let text = RichText::new(*label).color(if chosen { ACCENT_INK } else { TEXT });
            let button = egui::Button::new(text).fill(if chosen { ACCENT } else { BUTTON });
            if ui.add(button).clicked() && !chosen {
                clicked = Some(*value);
            }
        }
    });
    clicked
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
    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Régie").size(22.0).strong());
            ui.add_space(6.0);
            ui.label(
                dim(self.t(
                    "propose un mix à partir des pistes d'un morceau",
                    "proposes a mix from the stems of a song",
                ))
                .size(13.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(lang) = segmented(ui, self.lang, &[(Lang::En, "EN"), (Lang::Fr, "FR")]) {
                    self.lang = lang;
                    self.written = None;
                }
                ui.add_space(8.0);
                let busy = self.picking.is_some();
                if ui
                    .add_enabled(!busy, primary(self.t("Ouvrir un dossier…", "Open a folder…")))
                    .clicked()
                {
                    self.pick(ui.ctx(), true);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(self.t("Ajouter des fichiers…", "Add files…")))
                    .clicked()
                {
                    self.pick(ui.ctx(), false);
                }
                if !self.sources.is_empty() && ui.button(self.t("Tout retirer", "Remove all")).clicked() {
                    self.close();
                    self.sources.clear();
                    self.folder = None;
                    self.changed(ui.ctx());
                }
            });
        });
    }

    fn empty(&mut self, ui: &mut Ui, hovering: bool) {
        let area = ui.available_rect_before_wrap();
        let zone = Rect::from_center_size(area.center(), vec2(area.width().min(640.0), area.height().min(330.0)));
        let edge = if hovering { ACCENT } else { LINE };
        ui.painter()
            .rect_filled(zone, 14.0, if hovering { mixed(CARD, ACCENT, 0.08) } else { CARD });
        let inner = zone.shrink(10.0);
        let corners = [
            inner.left_top(),
            inner.right_top(),
            inner.right_bottom(),
            inner.left_bottom(),
            inner.left_top(),
        ];
        ui.painter()
            .extend(Shape::dashed_line(&corners, Stroke::new(1.5_f32, edge), 8.0, 6.0));
        // Three faders, as a sign of what goes here.
        let sign = pos2(zone.center().x, zone.top() + 78.0);
        for (index, height) in [(-1.0f32, 0.35f32), (0.0, 0.7), (1.0, 0.5)] {
            let x = sign.x + index * 26.0;
            ui.painter().line_segment(
                [pos2(x, sign.y - 26.0), pos2(x, sign.y + 26.0)],
                Stroke::new(3.0_f32, LINE),
            );
            let knob = Rect::from_center_size(pos2(x, sign.y + 26.0 - 52.0 * height), vec2(18.0, 9.0));
            ui.painter()
                .rect_filled(knob, 3.0, if hovering { ACCENT } else { TEXT_DIM });
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(zone.left(), zone.top() + 126.0), zone.max)),
        );
        child.vertical_centered(|ui| {
            ui.label(RichText::new(self.t("Déposez ici le dossier des pistes", "Drop the folder of stems here")).size(20.0).strong());
            ui.add_space(2.0);
            ui.label(dim(self.t(
                "Un fichier WAV par piste, tous exportés depuis le même point. Le nom du fichier dit ce qu'il contient : voix, basse, kick, guitare…",
                "One WAV file per track, all exported from the same point. The name of the file says what it holds: vocal, bass, kick, guitar…",
            ))
            .size(13.0));
            ui.label(dim(self.t(
                "Ou un projet Bitwig Studio exporté en DAWproject (File › Export Project…) : le fichier, ou le dossier où il se trouve.",
                "Or a Bitwig Studio project exported as DAWproject (File › Export Project…): the file, or the folder it is in.",
            ))
            .size(13.0));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let width = 190.0 * 2.0 + 8.0;
                ui.add_space((ui.available_width() - width) * 0.5);
                let busy = self.picking.is_some();
                if ui.add_enabled(!busy, primary(self.t("Ouvrir un dossier…", "Open a folder…")).min_size(vec2(190.0, 34.0))).clicked() {
                    self.pick(ui.ctx(), true);
                }
                let trial = egui::Button::new(self.t("Morceau d'essai", "Trial song")).min_size(vec2(190.0, 34.0));
                if ui.add(trial).on_hover_text(self.t("Neuf pistes synthétiques, mal équilibrées exprès.", "Nine synthetic tracks, badly balanced on purpose.")).clicked() {
                    self.load_demo(ui.ctx());
                }
            });
        });
    }

    /// Which project the tracks come from, and what becomes of its other tracks.
    fn project_line(&self, ui: &mut Ui) {
        let Some(project) = &self.project else { return };
        let lang = self.lang;
        let name = project.path.file_name().unwrap_or_default().to_string_lossy();
        let left: Vec<String> = project
            .session
            .entries
            .iter()
            .filter(|entry| entry.standing != Standing::Mixed)
            .map(|entry| format!("{} ({})", entry.name, entry.standing.text(lang)))
            .collect();
        egui::Frame::new()
            .fill(CARD)
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(self.t("Projet", "Project")).color(TEXT_DIM).size(12.0));
                    ui.label(RichText::new(name).strong())
                        .on_hover_text(project.path.display().to_string());
                    ui.label(dim(self.t(
                        "remixé de zéro ; l'original n'est pas touché, le mix s'écrit dans un dossier à part.",
                        "mixed again from scratch; the original is not touched, the mix goes to a folder of its own.",
                    )));
                });
                if !left.is_empty() {
                    ui.add(
                        egui::Label::new(dim(format!(
                            "{} {}",
                            self.t("Pistes gardées telles quelles :", "Tracks kept as they are:"),
                            left.join(" · ")
                        )))
                        .wrap(),
                    );
                }
                if let Some(host) = &project.stale {
                    let host = host.file_name().unwrap_or_default().to_string_lossy();
                    ui.add(
                        egui::Label::new(
                            RichText::new(match lang {
                                Lang::Fr => format!(
                                    "{host} a été enregistré après cet export : s'il a changé depuis, exportez-le de nouveau (File › Export Project…) et rouvrez le dossier."
                                ),
                                Lang::En => format!(
                                    "{host} was saved after this export: if it has changed since, export it again (File › Export Project…) and open the folder again."
                                ),
                            })
                            .color(WARN)
                            .size(12.0),
                        )
                        .wrap(),
                    );
                }
            });
        ui.add_space(4.0);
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
                    FontId::proportional(10.5),
                    TEXT_DIM,
                );
            };
            column(self.t("Piste", "Track"), columns.name);
            column(self.t("Rôle", "Role"), ROLE_WIDTH);
            column("Fader", columns.fader);
            column(self.t("Panoramique", "Pan"), PAN_WIDTH);
            column(self.t("Plugins et filtres", "Plugins and filters"), columns.filters);
            column(self.t("Suivi du fader", "Fader moves"), columns.ride);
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
        let lang = self.lang;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (index, source) in self.sources.iter().enumerate() {
                let measured: Option<&Track> = mix
                    .as_ref()
                    .and_then(|mix| mix.tracks.iter().find(|track| track.path == source.path));
                // What the mix took the track for, if it guessed from the sound.
                let role = measured
                    .filter(|_| source.role == Role::Other)
                    .map_or(source.role, |track| track.role);
                let tint = colour(role.colour());
                let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW_HEIGHT));
                let hovered = ui.rect_contains_pointer(row);
                ui.painter()
                    .rect_filled(row, 8.0, if hovered { ROW_HOVER } else { CARD });
                let stripe = Rect::from_min_size(row.min + vec2(5.0, 9.0), vec2(4.0, ROW_HEIGHT - 18.0));
                ui.painter().rect_filled(stripe, 2.0, tint);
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
                        cell.left_center() - vec2(0.0, 8.0),
                        Align2::LEFT_CENTER,
                        &source.name,
                        FontId::proportional(14.5),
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
                        FontId::proportional(11.5),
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

                    match measured.filter(|track| track.loudness.is_some()) {
                        Some(track) => {
                            fader(ui, lang, track.volume_db, tint, columns.fader);
                            if let Some(asked) = pan(ui, lang, track.pan, source.pan.is_some(), tint) {
                                new_pan = Some((index, asked));
                            }
                            let layout = Layout::left_to_right(Align::Center);
                            // The chips stay in their column: what does not fit is cut off, and each
                            // still says what it is under the pointer.
                            let (rect, _) = ui.allocate_exact_size(vec2(columns.filters, ROW_HEIGHT), Sense::hover());
                            let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
                            cell.set_clip_rect(rect.shrink2(vec2(2.0, 0.0)).intersect(ui.clip_rect()));
                            {
                                let ui = &mut cell;
                                ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                                if track.bands.is_empty() && track.devices.is_empty() && track.timed.is_none() {
                                    ui.label(dim("–"));
                                }
                                if let Some(said) = report::timing(lang, track).filter(|_| track.timed.is_some()) {
                                    chip(ui, lang.pick("Recalée", "In time"), ACCENT, false).on_hover_text(said);
                                }
                                for device in &track.devices {
                                    chip(ui, device.name, GOOD, false)
                                        .on_hover_text(plain(report::device(lang, device)));
                                }
                                for band in &track.bands {
                                    match *band {
                                        Band::HighPass { frequency } => {
                                            chip(ui, &report::hertz(frequency), TEXT_DIM, true).on_hover_text(
                                                lang.pick(
                                                    "Coupe-bas, 12 dB par octave",
                                                    "High-pass filter, 12 dB per octave",
                                                ),
                                            )
                                        }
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
                                            lang.pick(
                                                "Coupe en cloche pour faire de la place",
                                                "Bell cut to make room"
                                            ),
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
                                vec2(columns.fader + PAN_WIDTH + columns.filters + columns.ride, ROW_HEIGHT),
                                Sense::hover(),
                            );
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
        if let Some(index) = removed {
            self.sources.remove(index);
            self.changed(ui.ctx());
        }
    }

    /// What Régie is asked to decide: one line of switches above the tracks.
    fn decisions(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            let mut toggle = |ui: &mut Ui, value: &mut bool, text: &str, hint: &str| {
                changed |= ui.checkbox(value, text).on_hover_text(hint).changed();
            };
            toggle(
                ui,
                &mut self.options.filters,
                lang.pick("Coupe-bas", "High-pass filters"),
                lang.pick(
                    "Sous ce que chaque piste contient, jamais au-dessus de 100 Hz, aucun sur la basse et la grosse caisse.",
                    "Under what each track holds, never above 100 Hz, none on bass and kick drum.",
                ),
            );
            toggle(
                ui,
                &mut self.options.masking,
                lang.pick("Place pour la voix", "Room for the vocal"),
                lang.pick(
                    "Une coupe de 3 dB au plus sur les pistes qui couvrent la voix entre 300 Hz et 5 kHz, moins si elles sont sur un côté ; de même sur la basse face à la grosse caisse.",
                    "A cut of 3 dB at most on the tracks that cover the vocal between 300 Hz and 5 kHz, less if they sit to one side; the same on the bass against the kick drum.",
                ),
            );
            toggle(
                ui,
                &mut self.options.pan,
                lang.pick("Panoramiques", "Pans"),
                lang.pick(
                    "Grosse caisse, caisse claire, basse et voix au centre ; le reste réparti pour que les deux côtés pèsent autant.",
                    "Kick, snare, bass and vocal in the middle; the rest spread so that both sides weigh the same.",
                ),
            );
            toggle(
                ui,
                &mut self.options.build_up,
                lang.pick("Accumulations", "Pile-ups"),
                lang.pick(
                    "Là où plusieurs pistes s'empilent dans la même bande et la font dépasser de ses voisines, celle qui compte le moins y est coupée de 2 dB au plus.",
                    "Where several tracks pile up in the same band and make it stand above its neighbours, the one that matters least there is cut by 2 dB at most.",
                ),
            );
            toggle(
                ui,
                &mut self.options.depth,
                lang.pick("Profondeur", "Depth"),
                lang.pick(
                    "Les chœurs et les claviers passent derrière : leur aigu est baissé de 1 à 1,5 dB au-dessus de 8 kHz. Sans réverbération, que Régie ne pose pas, c'est avec le niveau toute la profondeur qu'il y a.",
                    "The backing vocals and the keys go behind: their top is turned down by 1 to 1.5 dB above 8 kHz. Without a reverb, which Régie does not place, this and the level are all the depth there is.",
                ),
            );
            if ui.available_size_before_wrap().x < 330.0 { ui.end_row(); }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(dim(lang.pick("Suivi du fader", "Fader moves")).size(13.0)).on_hover_text(lang.pick(
                    "Voix : le fader de la voix suit l'accompagnement, à ±3 dB. Toutes : les autres pistes sont aussi égalisées autour de leur niveau, à ±1,5 dB.",
                    "Vocal: the fader of the vocal follows its backing, within ±3 dB. All: the other tracks are evened out around their level too, within ±1.5 dB.",
                ));
                let choices = [
                    (Ride::None, lang.pick("Aucun", "None")),
                    (Ride::Lead, lang.pick("Voix", "Vocal")),
                    (Ride::All, lang.pick("Toutes", "All")),
                ];
                if let Some(ride) = segmented(ui, self.options.ride, &choices) {
                    self.options.ride = ride;
                    changed = true;
                }
            });
            if ui.available_size_before_wrap().x < 340.0 { ui.end_row(); }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(dim(lang.pick("Crête du mix", "Peak of the mix")).size(13.0)).on_hover_text(lang.pick(
                    "Tous les faders bougent ensemble pour que la plus haute crête du mix soit là.",
                    "Every fader moves together so that the highest peak of the mix sits there.",
                ));
                let slider = egui::Slider::new(&mut self.options.peak_db, -18.0..=0.0)
                    .step_by(0.5)
                    .suffix(" dBFS")
                    .custom_formatter(move |value, _| lang.plain(value));
                let response = ui.add(slider);
                changed |= response.drag_stopped() || (response.changed() && !response.dragged());
            });
        });
        // What is done to the tracks before the faders: the voices and the plugins.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            ui.spacing_mut().slider_width = 84.0;
            let share = |ui: &mut Ui, value: &mut f64, most: f64, least: f64, text: &str, hint: &str| -> bool {
                let mut moved = false;
                if ui.available_size_before_wrap().x < 270.0 { ui.end_row(); }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(dim(text).size(13.0)).on_hover_text(hint);
                    let slider = egui::Slider::new(value, least..=most)
                        .step_by(0.05)
                        .custom_formatter(|value, _| format!("{:.0} %", value * 100.0))
                        .custom_parser(|text| text.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|n| n / 100.0));
                    let response = ui.add(slider);
                    moved = response.drag_stopped() || (response.changed() && !response.dragged());
                });
                moved
            };
            changed |= share(
                ui,
                &mut self.options.ride_depth,
                2.0,
                0.5,
                lang.pick("Ampleur du suivi", "Depth of the moves"),
                lang.pick(
                    "Jusqu'où les faders suivent le niveau des prises au fil du morceau. À 100 % : ±3 dB sur la voix, ±1,5 dB sur les autres pistes.",
                    "How far the faders follow the level of the takes along the song. At 100 %: ±3 dB on the vocal, ±1.5 dB on the other tracks.",
                ),
            );
            changed |= share(
                ui,
                &mut self.options.tight,
                1.0,
                0.0,
                lang.pick("Calage des instruments", "Instrument timing"),
                lang.pick(
                    "Là où les instruments s'écartent du clic au fil du morceau, ils y sont ramenés de cette part du chemin, par un léger étirement qui garde la hauteur et le jeu de chaque coup. Les voix les suivent. Le projet joue alors une copie recalée de la piste. 0 : rien n'est étiré.",
                    "Where the instruments drift from the click along the song, they are brought back to it this share of the way, by a slight stretch that keeps the pitch and the feel of each stroke. The vocals go with them. The project then plays a copy of the track put back in time. 0: nothing is stretched.",
                ),
            );
            changed |= share(
                ui,
                &mut self.options.align,
                1.0,
                0.0,
                lang.pick("Calage des voix", "Vocal timing"),
                lang.pick(
                    "Les voix sont coupées aux silences et chaque morceau glisse vers la ligne la plus proche de la grille, de cette part du chemin. La grille est lue sur les autres pistes au tempo donné en bas, passage par passage : les voix suivent donc des musiciens qui s'écartent du clic ; si elles ne s'y tiennent pas, rien n'est déplacé.",
                    "The vocals are cut at the silences and each piece slides towards the nearest line of the grid, this share of the way. The grid is read from the other tracks at the tempo given below, passage by passage, so the vocals follow players who drift against the click; if they do not sit on it, nothing is moved.",
                ),
            );
            if ui.available_size_before_wrap().x < 110.0 { ui.end_row(); }
            if let Some(per_beat) = segmented(ui, self.options.per_beat, &[(2, "1/8"), (4, "1/16")]) {
                self.options.per_beat = per_beat;
                changed = true;
            }
            if ui.available_size_before_wrap().x < 100.0 { ui.end_row(); }
            let plugins = ui
                .add_enabled(regie::chain::AVAILABLE, egui::Checkbox::new(&mut self.options.plugins, "Plugins"))
                .on_hover_text(lang.pick(
                    "Tessiture, Épure et Relief sur les voix, Relief sur les instruments dont le niveau varie beaucoup. Le son passe vraiment par eux ici, et ils sont posés, réglés, sur les pistes du projet.",
                    "Tessiture, Épure and Relief on the vocals, Relief on the instruments whose level ranges widely. The sound really goes through them here, and they are put, set, on the tracks of the project.",
                ));
            changed |= plugins.changed();
            if self.options.plugins {
                if ui.available_size_before_wrap().x < 210.0 { ui.end_row(); }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(dim(lang.pick("Voix", "Vocals")).size(13.0)).on_hover_text(lang.pick(
                        "Naturel : nettoyée et tenue légèrement. Moderne : proche, brillante, stable. Vintage : ronde, compression qui respire. Intime : très proche, respirations gardées. Parlé, rap : ferme, chaque mot au même niveau.",
                        "Natural: cleaned and held lightly. Modern: close, bright, steady. Vintage: round, a compressor that breathes. Intimate: very close, breaths kept. Spoken, rap: firm, every word at the same level.",
                    ));
                    let mut chosen = self.options.voice;
                    egui::ComboBox::from_id_salt("voice").selected_text(report::style(lang, chosen)).width(96.0).show_ui(ui, |ui| {
                        for style in regie::chain::Style::ALL {
                            ui.selectable_value(&mut chosen, style, report::style(lang, style));
                        }
                    });
                    if chosen != self.options.voice {
                        self.options.voice = chosen;
                        changed = true;
                    }
                });
                changed |= share(
                    ui,
                    &mut self.options.amount,
                    regie::chain::MOST,
                    0.0,
                    lang.pick("Dose", "Amount"),
                    lang.pick(
                        "Combien du style : nettoyage, compression et couleur.",
                        "How much of the style: cleaning, compression and colour.",
                    ),
                );
                changed |= share(
                    ui,
                    &mut self.options.tune,
                    1.0,
                    0.0,
                    lang.pick("Justesse", "Tuning"),
                    lang.pick(
                        "Part du chemin que chaque note fait vers la note de sa gamme, dans Tessiture. 0 : Tessiture n'est pas posé.",
                        "Share of the way each note goes to the note of its scale, in Tessiture. 0: Tessiture is not put on.",
                    ),
                );
                if self.options.tune > 0.0 {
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
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(lang.pick("Gamme", "Scale")).color(TEXT_DIM))
                            .on_hover_text(lang.pick(
                                "La gamme vers laquelle Tessiture ramène les notes. Auto : lue dans ce qui est chanté. Si elle n'est pas reconnue, chaque note va au demi-ton le plus proche et une fausse note reste fausse : donnez alors la tonalité du morceau.",
                                "The scale Tessiture brings the notes to. Auto: read from what is sung. If it is not recognised, each note goes to the nearest semitone and a wrong note stays wrong: give the key of the song then.",
                            ));
                        let mut chosen = self.options.key;
                        let text = RichText::new(shown).color(if unread { WARN } else { TEXT });
                        egui::ComboBox::from_id_salt("key")
                            .selected_text(text)
                            .width(210.0)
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
                }
            }
        });
        if changed {
            self.changed(ui.ctx());
        }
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
        let width = ((ui.available_width() - gap * (figures.len() - 1) as f32) / figures.len() as f32).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (name, hint, was, is, better) in figures {
                let (rect, response) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());
                let painter = ui.painter().with_clip_rect(rect);
                painter.rect_filled(rect, 8.0, CARD);
                painter.text(
                    rect.left_top() + vec2(10.0, 9.0),
                    Align2::LEFT_TOP,
                    name.to_uppercase(),
                    FontId::proportional(10.0),
                    TEXT_DIM,
                );
                let ink = match better {
                    Some(true) => GOOD,
                    Some(false) => WARN,
                    None => TEXT,
                };
                let base = rect.left_bottom() + vec2(10.0, -9.0);
                let before = painter.text(base, Align2::LEFT_BOTTOM, was, FontId::monospace(12.0), TEXT_DIM);
                // An arrow from the figure before to the figure after.
                let (from, to) = (
                    pos2(before.right() + 6.0, before.center().y),
                    pos2(before.right() + 17.0, before.center().y),
                );
                painter.line_segment([from, to], Stroke::new(1.2_f32, TEXT_DIM));
                painter.line_segment([to, to + vec2(-3.5, -3.5)], Stroke::new(1.2_f32, TEXT_DIM));
                painter.line_segment([to, to + vec2(-3.5, 3.5)], Stroke::new(1.2_f32, TEXT_DIM));
                painter.text(
                    pos2(to.x + 6.0, base.y + 1.0),
                    Align2::LEFT_BOTTOM,
                    is,
                    FontId::monospace(14.5),
                    ink,
                );
                response.on_hover_text(hint);
            }
        });
        for warning in report::warnings(lang, mix) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, WARN);
                ui.label(dim(warning));
            });
        }
    }

    /// The song from start to end, to see where the playback is and to move it.
    fn overview(&mut self, ui: &mut Ui, mix: &Mix) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(rect, 6.0, WELL);
        let peaks = &self.peaks[usize::from(self.player.after())];
        let played = (self.player.position() / mix.after.frames().max(1) as f64) as f32;
        let tint = if self.player.after() { ACCENT } else { TEXT_DIM };
        let inner = rect.shrink2(vec2(6.0, 4.0));
        let width = inner.width() / OVERVIEW as f32;
        for (bar, peak) in peaks.iter().enumerate() {
            let x = inner.left() + (bar as f32 + 0.5) * width;
            let half = (peak.clamp(0.0, 1.0).sqrt() * inner.height() * 0.5).max(0.5);
            let ink = if (bar as f32 + 0.5) / OVERVIEW as f32 <= played {
                tint
            } else {
                mixed(WELL, tint, 0.32)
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
            let playing = self.player.playing();
            let button = round(ui, 36.0, ACCENT, |painter, centre, ink| {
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
            let choices = [(false, self.t("Avant", "Before")), (true, self.t("Après", "After"))];
            if let Some(after) = segmented(ui, self.player.after(), &choices) {
                self.player.set_after(after);
            }
            ui.label(
                RichText::new(format!("{} / {}", clock(self.player.position() / mix.rate as f64), clock(mix.seconds)))
                    .monospace()
                    .size(12.5)
                    .color(TEXT_DIM),
            );
            if let Some(error) = &self.player.error {
                ui.label(dim(format!("{} ({error})", self.t("Pas de sortie audio", "No audio output"))).color(WARN));
            }
            self.heard(ui);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.fresh() && self.writing.is_none();
                let write = primary(self.t("Écrire le projet", "Write the project")).min_size(vec2(160.0, 34.0));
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
                if ui.add_enabled(self.picking_folder.is_none(), egui::Button::new("…")).on_hover_text(self.t("Choisir un autre dossier", "Choose another folder")).clicked() {
                    let (sender, receiver) = channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = sender.send(rfd::FileDialog::new().pick_folder());
                        ctx.request_repaint();
                    });
                    self.picking_folder = Some(receiver);
                }
                let tempo = ui.add(egui::DragValue::new(&mut self.bpm).range(20.0..=666.0).speed(0.25).max_decimals(2).suffix(" BPM")).on_hover_text(self.t(
                    "Tempo du morceau. Le son n'est pas étiré ; le tempo place l'automation et donne la grille du calage des voix, donc ne le changez pas ensuite dans l'hôte.",
                    "Tempo of the song. The sound is not stretched; the tempo places the automation and gives the grid the vocals are put on, so do not change it in the host afterwards.",
                ));
                if (tempo.drag_stopped() || tempo.lost_focus()) && (self.options.align > 0.0 || self.options.tight > 0.0) && self.bpm != self.mixed_bpm {
                    self.changed(ui.ctx());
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
                            ui.label(dim(format!("{} {}", self.t("Dossier :", "Folder:"), folder.display())));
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
            .fill(FACE)
            .inner_margin(egui::Margin::symmetric(18, 12));
        egui::TopBottomPanel::top("top")
            .frame(bar)
            .show_separator_line(false)
            .show(ctx, |ui| self.top(ui));
        if !self.sources.is_empty() {
            egui::TopBottomPanel::bottom("transport")
                .frame(
                    egui::Frame::new()
                        .fill(CARD)
                        .inner_margin(egui::Margin::symmetric(18, 12)),
                )
                .show_separator_line(false)
                .show(ctx, |ui| self.transport(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin {
                left: 18,
                right: 18,
                top: 2,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                if let Some(error) = self.error.clone() {
                    egui::Frame::new()
                        .fill(mixed(CARD, BAD, 0.18))
                        .corner_radius(8.0)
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
                    if self.project.is_some() {
                        self.project_line(ui);
                    }
                    egui::Frame::new()
                        .fill(CARD)
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(14, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            self.decisions(ui);
                        });
                    if let Some(mix) = self.mix.clone() {
                        self.measures(ui, &mix);
                    }
                    ui.add_space(4.0);
                    self.tracks(ui);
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
