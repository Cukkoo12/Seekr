#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Seekr desktop interface (egui).

use eframe::egui;
use seekr::config::{db_path, load_folders, load_setting, model_dir, save_folders, save_setting};
use seekr::db::{Matrix, Stats, Store};
use seekr::embed::{E5Embedder, Embedder, download_model, model_ready};
use seekr::i18n::{LANGS, format_location, format_via, lang, set_lang, t};
use seekr::indexer::{index_paths, normalize};
use seekr::search::{Hit, search};
use seekr::textutil::highlight_spans;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

enum Msg {
    Status(String),
    WorkerDone,
    Warmed { embedder: Option<Box<E5Embedder>>, matrix: Option<Matrix> },
}

struct Welcome {
    /// (label, path, checked)
    items: Vec<(String, String, bool)>,
}

struct App {
    store: Option<Store>,
    embedder: Option<Box<E5Embedder>>,
    folders: Vec<String>,
    query: String,
    changed_at: Option<Instant>,
    hits: Vec<Hit>,
    searched_query: String,
    status: String,
    stats: Stats,
    busy: bool,
    welcome: Option<Welcome>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    frames: u32,
    /// set by the Stop button; the indexing worker checks it between files
    cancel: Arc<AtomicBool>,
    logo: Option<egui::TextureHandle>,
}

fn suggested_folders() -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let candidates = [
        ("ui.folder.documents", dirs::document_dir(), true),
        ("ui.folder.desktop", dirs::desktop_dir(), true),
        ("ui.folder.downloads", dirs::download_dir(), true),
        ("ui.folder.pictures", dirs::picture_dir(), false),
    ];
    for (key, dir, checked) in candidates {
        if let Some(d) = dir.filter(|d| d.is_dir()) {
            let path = d.to_string_lossy().to_string();
            if !out.iter().any(|(_, p, _)| *p == path) {
                out.push((t(key, &[]), path, checked));
            }
        }
    }
    out
}

fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let rgba = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let img = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Some(ctx.load_texture("logo", img, egui::TextureOptions::LINEAR))
}

fn install_fonts(ctx: &egui::Context) {
    // Segoe UI ships with Windows and covers Turkish letters; egui's default fonts remain as fallback.
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("segoe".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "segoe".into());
        ctx.set_fonts(fonts);
    }
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        install_fonts(&cc.egui_ctx);
        let (tx, rx) = channel();
        let store = Store::open(db_path()).ok();
        let stats = store.as_ref().and_then(|s| s.stats().ok()).unwrap_or_default();
        let folders = load_folders();
        let mut app = App {
            store,
            embedder: None,
            folders,
            query: String::new(),
            changed_at: None,
            hits: vec![],
            searched_query: String::new(),
            status: String::new(),
            stats,
            busy: false,
            welcome: None,
            tx,
            rx,
            frames: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            logo: load_logo(&cc.egui_ctx),
        };
        if let Ok(q) = std::env::var("SEEKR_DEMO_QUERY") {
            app.query = q;
            app.changed_at = Some(Instant::now());
        }
        app.start_warmup(&cc.egui_ctx);
        if std::env::var_os("SEEKR_AUTOINDEX").is_some() && !app.folders.is_empty() {
            app.start_worker(&cc.egui_ctx, app.folders.clone()); // used for documentation screenshots/tests
        }
        if app.folders.is_empty() && !load_setting("welcome_done").and_then(|v| v.as_bool()).unwrap_or(false) {
            app.welcome = Some(Welcome { items: suggested_folders() });
        }
        app
    }

    fn index_is_empty(&self) -> bool {
        self.folders.is_empty() && self.stats.files == 0
    }

    /// Load the ONNX model and the vector matrix off the UI thread so the window opens instantly.
    fn start_warmup(&mut self, ctx: &egui::Context) {
        let (tx, ctx, have) = (self.tx.clone(), ctx.clone(), self.embedder.is_some());
        std::thread::spawn(move || {
            let dir = model_dir();
            let embedder = if !have && model_ready(&dir) {
                E5Embedder::new(&dir, None).ok().map(|mut e| {
                    let _ = e.embed_query("warm up");
                    Box::new(e)
                })
            } else {
                None
            };
            let matrix = Store::read_matrix(&db_path().to_string_lossy()).ok();
            let _ = tx.send(Msg::Warmed { embedder, matrix });
            ctx.request_repaint();
        });
    }

    fn run_search(&mut self) {
        self.searched_query = self.query.clone();
        self.hits.clear();
        let q = self.query.trim().to_string();
        if self.index_is_empty() {
            if !q.is_empty() {
                self.status = t("ui.no_folders_status", &[]);
            }
            return;
        }
        if q.is_empty() {
            return;
        }
        let Some(store) = self.store.as_mut() else { return };
        match search(store, self.embedder.as_deref_mut().map(|e| e as &mut dyn Embedder), &q, 30) {
            Ok(h) => {
                self.status = t("ui.results", &[("n", &h.len().to_string())]);
                self.hits = h;
            }
            Err(e) => self.status = t("ui.error", &[("err", &e.to_string())]),
        }
    }

    fn start_worker(&mut self, ctx: &egui::Context, folders: Vec<String>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = t("ui.scanning", &[]);
        self.cancel.store(false, Ordering::Relaxed);
        let (tx, ctx, cancel) = (self.tx.clone(), ctx.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let say = |m: String| {
                let _ = tx.send(Msg::Status(m));
                ctx.request_repaint();
            };
            let dir = model_dir();
            let mut download_failed = false;
            if !model_ready(&dir) {
                say(t("ui.model_download", &[]));
                let r = download_model(&dir, &mut |name, done, total| {
                    say(t(
                        "ui.model_progress",
                        &[("name", name), ("done", &(done >> 20).to_string()), ("total", &(total >> 20).to_string())],
                    ));
                });
                if let Err(e) = r {
                    download_failed = true;
                    say(t("ui.model_failed", &[("err", &e.to_string())]));
                }
            }
            if !folders.is_empty() {
                let roots: Vec<PathBuf> = folders.iter().map(|f| normalize(std::path::Path::new(f))).collect();
                match Store::open(db_path()) {
                    Ok(mut store) => {
                        let mut emb = if model_ready(&dir) { E5Embedder::new(&dir, None).ok() } else { None };
                        say(t("ui.scanning", &[]));
                        let (mut checked, mut indexed) = (0usize, 0usize);
                        let mut last_update = Instant::now() - Duration::from_secs(1);
                        let rep = index_paths(
                            &mut store,
                            emb.as_mut().map(|e| e as &mut dyn Embedder),
                            &roots,
                            &mut |f, indexing| {
                                checked += 1;
                                indexed += indexing as usize;
                                // update the status ~10 times a second, not for every file
                                if indexing || last_update.elapsed() >= Duration::from_millis(100) {
                                    last_update = Instant::now();
                                    let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                    say(t(
                                        "ui.progress",
                                        &[("checked", &checked.to_string()), ("indexed", &indexed.to_string()), ("name", &name)],
                                    ));
                                }
                            },
                            true,
                            Some(&cancel),
                        );
                        if cancel.load(Ordering::Relaxed) {
                            say(t("ui.stopped", &[]));
                        } else if !download_failed {
                            say(t(
                                "ui.done",
                                &[
                                    ("added", &rep.added.to_string()),
                                    ("updated", &rep.updated.to_string()),
                                    ("removed", &rep.removed.to_string()),
                                    ("errors", &rep.errors.len().to_string()),
                                ],
                            ));
                        }
                    }
                    Err(e) => say(t("ui.error", &[("err", &e.to_string())])),
                }
            } else if model_ready(&dir) {
                say(t("ui.model_ready", &[]));
            }
            let _ = tx.send(Msg::WorkerDone);
            ctx.request_repaint();
        });
    }

    fn add_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().set_title(t("ui.pick_folder", &[])).pick_folder() {
            let d = dir.to_string_lossy().to_string();
            if !self.folders.contains(&d) {
                self.folders.push(d);
                save_folders(&self.folders);
                self.start_worker(ctx, self.folders.clone());
            }
        }
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s) => self.status = s,
                Msg::WorkerDone => {
                    self.busy = false;
                    self.store = Store::open(db_path()).ok();
                    self.stats = self.store.as_ref().and_then(|s| s.stats().ok()).unwrap_or_default();
                    self.start_warmup(ctx); // reload the matrix (and the model if it was just downloaded)
                }
                Msg::Warmed { embedder, matrix } => {
                    if let (Some(m), Some(store)) = (matrix, self.store.as_mut()) {
                        store.set_matrix(m);
                    }
                    if let Some(e) = embedder {
                        self.embedder = Some(e);
                        if !self.query.trim().is_empty() {
                            self.run_search(); // semantic search is available now
                        }
                    }
                }
            }
        }
    }

    fn welcome_ui(&mut self, ctx: &egui::Context) {
        let mut action: Option<bool> = None; // Some(true)=start, Some(false)=skip
        let mut pick_other = false;
        if let Some(w) = self.welcome.as_mut() {
            egui::Window::new(t("ui.welcome.title", &[]))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(480.0);
                    ui.label(t("ui.welcome.text", &[]));
                    ui.add_space(8.0);
                    for (label, path, checked) in w.items.iter_mut() {
                        ui.checkbox(checked, format!("{label}  —  {path}"));
                    }
                    ui.add_space(4.0);
                    if ui.button(t("ui.welcome.other", &[])).clicked() {
                        pick_other = true;
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(t("ui.welcome.start", &[])).clicked() {
                            action = Some(true);
                        }
                        if ui.button(t("ui.welcome.skip", &[])).clicked() {
                            action = Some(false);
                        }
                    });
                });
        }
        if pick_other {
            if let (Some(dir), Some(w)) = (rfd::FileDialog::new().pick_folder(), self.welcome.as_mut()) {
                let d = dir.to_string_lossy().to_string();
                if !w.items.iter().any(|(_, p, _)| *p == d) {
                    w.items.push((d.clone(), d, true));
                }
            }
        }
        if let Some(start) = action {
            let chosen: Vec<String> = self
                .welcome
                .take()
                .map(|w| w.items.into_iter().filter(|(_, _, c)| *c).map(|(_, p, _)| p).collect())
                .unwrap_or_default();
            save_setting("welcome_done", json!(true));
            if start && !chosen.is_empty() {
                for f in chosen {
                    if !self.folders.contains(&f) {
                        self.folders.push(f);
                    }
                }
                save_folders(&self.folders);
                self.start_worker(ctx, self.folders.clone());
            }
        }
    }
}

fn highlighted(text: &str, query: &str, size: f32, visuals: &egui::Visuals) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(size);
    let normal = egui::TextFormat { font_id: font.clone(), color: visuals.text_color(), ..Default::default() };
    let mark = egui::TextFormat {
        font_id: font,
        color: egui::Color32::BLACK,
        background: egui::Color32::from_rgb(255, 227, 138),
        ..Default::default()
    };
    let mut last = 0;
    for (s, e) in highlight_spans(text, query) {
        job.append(&text[last..s], 0.0, normal.clone());
        job.append(&text[s..e], 0.0, mark.clone());
        last = e;
    }
    job.append(&text[last..], 0.0, normal);
    job.wrap.max_width = f32::INFINITY;
    job
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        // SEEKR_SCREENSHOT=<png>: render a few frames, save the window as a PNG and exit (docs/tests)
        if let Some(path) = std::env::var_os("SEEKR_SCREENSHOT") {
            if self.frames == 40 {
                ctx.request_screenshot(move |img| {
                    let [w, h] = img.size();
                    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                        let _ = buf.save(&path);
                    }
                    std::process::exit(0);
                });
            }
            ctx.request_repaint();
        }
        self.drain_messages(&ctx);
        if let Some(at) = self.changed_at {
            if at.elapsed() >= Duration::from_millis(100) {
                self.changed_at = None;
                if self.query != self.searched_query {
                    self.run_search();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }

        egui::Panel::top("menu").show_inside(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new((logo.id(), egui::vec2(18.0, 18.0))));
                }
                ui.menu_button(t("ui.language", &[]), |ui| {
                    for (code, name) in LANGS {
                        if ui.radio(lang() == code, name).clicked() {
                            set_lang(code);
                            save_setting("lang", json!(code));
                            self.run_search();
                            ui.close();
                        }
                    }
                });
            });
        });

        egui::Panel::bottom("bottom").show_inside(ui, |ui| {
            ui.add_space(4.0);
            if self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&self.status);
                    let stopping = self.cancel.load(Ordering::Relaxed);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(!stopping, egui::Button::new(t("ui.stop", &[]))).clicked() {
                            self.cancel.store(true, Ordering::Relaxed);
                            self.status = t("ui.stopping", &[]);
                        }
                    });
                });
                ui.separator();
            }
            ui.horizontal(|ui| {
                let mode = if self.embedder.is_some() { t("ui.mode.hybrid", &[]) } else { t("ui.mode.keyword", &[]) };
                ui.label(t(
                    "ui.summary",
                    &[
                        ("folders", &self.folders.len().to_string()),
                        ("files", &self.stats.files.to_string()),
                        ("chunks", &self.stats.chunks.to_string()),
                        ("mode", &mode),
                    ],
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let idle = !self.busy;
                    if ui.add_enabled(idle && !self.folders.is_empty(), egui::Button::new(t("ui.reindex", &[]))).clicked() {
                        self.start_worker(&ctx, self.folders.clone());
                    }
                    if ui.add_enabled(idle, egui::Button::new(t("ui.add_folder", &[]))).clicked() {
                        self.add_folder(&ctx);
                    }
                    if self.embedder.is_none() && !model_ready(&model_dir()) {
                        let b = ui.add_enabled(idle, egui::Button::new(t("ui.download_model", &[])));
                        if b.on_hover_text(t("ui.model_missing_tip", &[])).clicked() {
                            self.start_worker(&ctx, vec![]);
                        }
                    }
                });
            });
            if !self.busy {
                ui.label(egui::RichText::new(&self.status).weak());
            }
            ui.add_space(2.0);
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            let edit = egui::TextEdit::singleline(&mut self.query)
                .hint_text(t("ui.placeholder", &[]))
                .font(egui::FontId::proportional(18.0))
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 8));
            let resp = ui.add(edit);
            if resp.changed() {
                self.changed_at = Some(Instant::now());
            }
            if self.welcome.is_none() && !resp.has_focus() && self.query.is_empty() {
                resp.request_focus();
            }
            ui.add_space(6.0);
            if self.index_is_empty() && self.hits.is_empty() {
                ui.label(egui::RichText::new(t("ui.no_folders_hint", &[])).size(15.0));
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let q = self.searched_query.clone();
                let visuals = ui.visuals().clone();
                let mut open_path: Option<String> = None;
                for h in &self.hits {
                    let name = std::path::Path::new(&h.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        if ui.link(egui::RichText::new(&name).strong()).clicked() {
                            open_path = Some(h.path.clone());
                        }
                        if !h.location.is_empty() {
                            ui.label(format!("· {}", format_location(&h.location)));
                        }
                        ui.label(egui::RichText::new(format!("({})", format_via(&h.via))).weak());
                    });
                    ui.label(egui::RichText::new(&h.path).small().weak());
                    ui.add(egui::Label::new(highlighted(&h.snippet, &q, 14.0, &visuals)).wrap());
                    ui.add_space(10.0);
                }
                if let Some(p) = open_path {
                    let _ = open::that(p);
                }
            });
        });

        self.welcome_ui(&ctx);
    }
}

/// A GUI-subsystem exe started from a console has no standard handles: attach to the parent
/// console so CLI output is visible. Redirected handles (`> file`, pipes) are left alone.
#[cfg(windows)]
fn attach_console() {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::Win32::Foundation::HANDLE;
    let missing = |which: STD_HANDLE| unsafe { GetStdHandle(which).map(|h| h.is_invalid()).unwrap_or(true) };
    let (no_out, no_err) = (missing(STD_OUTPUT_HANDLE), missing(STD_ERROR_HANDLE));
    if !(no_out || no_err) {
        return;
    }
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        if let Ok(out) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            let h = HANDLE(out.into_raw_handle());
            if no_out {
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, h);
            }
            if no_err {
                let _ = SetStdHandle(STD_ERROR_HANDLE, h);
            }
        }
    }
}

#[cfg(not(windows))]
fn attach_console() {}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        // `Seekr.exe index|search|model|stats ...` runs the command-line interface
        attach_console();
        std::process::exit(seekr::cli::main(args));
    }
    if let Some(report) = std::env::var_os("SEEKR_SELFTEST") {
        std::process::exit(if seekr::selftest::run(std::path::Path::new(&report)) { 0 } else { 1 });
    }
    let icon = image::load_from_memory(ICON_PNG).ok().map(|i| {
        let rgba = i.to_rgba8();
        egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
    });
    let size = std::env::var("SEEKR_WINDOW") // e.g. 900x420 (used for documentation screenshots)
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])))
        .unwrap_or([900.0, 640.0]);
    let mut viewport = egui::ViewportBuilder::default().with_inner_size(size).with_title(format!("Seekr {}", seekr::VERSION));
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    eframe::run_native(
        "Seekr",
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
