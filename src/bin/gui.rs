#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Seekr desktop interface (egui).

#[path = "../gui/theme.rs"]
mod theme;

use eframe::egui::{self, Align, CornerRadius, FontId, Key, Layout, Margin, Modifiers, RichText, Sense, Shape, Stroke, UiBuilder};
use seekr::config::{db_path, load_folders, load_setting, model_dir, save_folders, save_setting};
use seekr::db::{Matrix, Stats, Store};
use seekr::embed::{Embedder, SharedEmbedder, download_model, model_ready};
use seekr::i18n::{LANGS, format_location, lang, set_lang, t};
use seekr::indexer::{apply_changes, index_paths, normalize};
use seekr::update::Release;
use seekr::watch::FolderWatcher;
use seekr::search::{Hit, search};
use seekr::textutil::highlight_spans;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{Palette, pal, reading_family, strong_family};

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");
const COLUMN_WIDTH: f32 = 760.0;

enum Msg {
    Status(String),
    WorkerDone,
    Warmed { semantic: bool, matrix: Option<Matrix> },
    /// the folder watcher updated the index (number of changes)
    Refreshed(usize),
    Update(Release),
}

/// What the background worker should do.
#[derive(Default, Clone)]
struct Job {
    /// folders to (re)index
    index: Vec<String>,
    /// folders to drop from the index
    remove: Vec<String>,
    /// fetch the semantic model first if it is missing
    download: bool,
}

struct Welcome {
    /// (label, path, checked)
    items: Vec<(String, String, bool)>,
}

struct App {
    store: Option<Store>,
    /// the model is loaded and queries can use semantic search
    semantic: bool,
    shared: SharedEmbedder,
    /// a model (re)load is running in the background
    warming: bool,
    ctx: egui::Context,
    folders: Vec<String>,
    query: String,
    changed_at: Option<Instant>,
    hits: Vec<Hit>,
    searched_query: String,
    selected: usize,
    scroll_to_selected: bool,
    status: String,
    stats: Stats,
    busy: bool,
    welcome: Option<Welcome>,
    sheet_open: bool,
    settings_open: bool,
    /// "system", "light" or "dark"
    theme: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    frames: u32,
    /// set by the Stop button; the indexing worker checks it between files
    cancel: Arc<AtomicBool>,
    logo: Option<egui::TextureHandle>,
    watcher: FolderWatcher,
    update: Option<Release>,
    update_check: bool,
    /// SEEKR_SCRIPT: scripted input for automated UI checks, e.g. "30:type=planı;60:key=ArrowDown;90:shot=a.png"
    script: Vec<(u32, String, String)>,
    script_frame: u32,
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

/// `C:\Users\me\Documents\Reports\2026\a.pdf` -> `…\Reports\2026` when the folder path is long.
fn short_dir(path: &str) -> String {
    let parent = Path::new(path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    if parent.chars().count() <= 52 {
        return parent;
    }
    let parts: Vec<&str> = parent.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let tail = parts[parts.len().saturating_sub(3)..].join("\\");
    format!("…\\{tail}")
}

fn show_in_folder(path: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = Path::new(path).parent() {
            let _ = open::that(dir);
        }
    }
}

/// A passage with the query words marked.
fn passage(text: &str, query: &str, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = FontId::new(16.0, reading_family());
    let normal = egui::TextFormat { font_id: font, color: p.ink, line_height: Some(25.0), ..Default::default() };
    let mark = egui::TextFormat { background: p.mark, ..normal.clone() };
    let mut last = 0;
    for (s, e) in highlight_spans(text, query) {
        job.append(&text[last..s], 0.0, normal.clone());
        job.append(&text[s..e], 0.0, mark.clone());
        last = e;
    }
    job.append(&text[last..], 0.0, normal);
    job
}

/// Run `f` inside a centered, readable column.
fn column<R>(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let avail = ui.available_width();
    let pad = ((avail - COLUMN_WIDTH) / 2.0).max(28.0);
    egui::Frame::NONE.inner_margin(Margin::symmetric(pad as i8, 0)).show(ui, f).inner
}

/// Keeps the index fresh: re-reads files that change in the indexed folders.
fn spawn_watcher(tx: Sender<Msg>, ctx: egui::Context) -> FolderWatcher {
    FolderWatcher::spawn(Duration::from_millis(1500), move |batch| {
        let mut shared = SharedEmbedder::global(); // one model session for the whole app
        let use_model = shared.model_files_present();
        let Ok(mut store) = Store::open(db_path()) else { return };
        let roots: Vec<PathBuf> = load_folders().iter().map(|f| normalize(Path::new(f))).collect();
        let emb: Option<&mut dyn Embedder> = if use_model { Some(&mut shared) } else { None };
        let rep = apply_changes(&mut store, emb, &roots, &batch, &mut |_, _| {});
        for (path, err) in rep.errors.iter().take(10) {
            seekr::log::error(&format!("watch: {path}: {err}"));
        }
        let n = rep.added + rep.updated + rep.removed;
        if n > 0 {
            seekr::log::info(&format!("watch: {} added, {} updated, {} removed", rep.added, rep.updated, rep.removed));
            let _ = tx.send(Msg::Refreshed(n));
            ctx.request_repaint();
        }
    })
}

fn parse_script(s: &str) -> Vec<(u32, String, String)> {
    s.split(';')
        .filter_map(|step| {
            let (frame, rest) = step.split_once(':')?;
            let (action, arg) = rest.split_once('=').unwrap_or((rest, ""));
            Some((frame.trim().parse().ok()?, action.trim().to_string(), arg.to_string()))
        })
        .collect()
}

fn key_from_name(name: &str) -> Option<(Key, Modifiers)> {
    let (mods, key) = match name.strip_prefix("Ctrl+") {
        Some(k) => (Modifiers::COMMAND, k),
        None => (Modifiers::NONE, name),
    };
    Some((Key::from_name(key)?, mods))
}

fn apply_theme(ctx: &egui::Context, theme: &str) {
    ctx.set_theme(match theme {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    });
}

/// A text-only choice; the active one is bold and accent-coloured.
fn choice(ui: &mut egui::Ui, label: &str, active: bool, p: &Palette) -> bool {
    let text = RichText::new(label).color(if active { p.accent } else { p.ink2 });
    let text = if active { text.font(FontId::new(14.5, strong_family())) } else { text };
    ui.add(egui::Button::new(text).frame(false)).clicked() && !active
}

fn primary_button(text: &str, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(egui::Color32::WHITE).font(FontId::new(14.0, strong_family())))
        .fill(p.accent)
        .stroke(Stroke::NONE)
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        theme::install(&cc.egui_ctx);
        let (tx, rx) = channel();
        let tx_for_watcher = tx.clone();
        let store = Store::open(db_path()).ok();
        let stats = store.as_ref().and_then(|s| s.quick_stats().ok()).unwrap_or_default();
        let mut app = App {
            store,
            semantic: false,
            shared: SharedEmbedder::global(),
            warming: false,
            ctx: cc.egui_ctx.clone(),
            folders: load_folders(),
            query: String::new(),
            changed_at: None,
            hits: vec![],
            searched_query: String::new(),
            selected: 0,
            scroll_to_selected: false,
            status: String::new(),
            stats,
            busy: false,
            welcome: None,
            sheet_open: false,
            settings_open: false,
            theme: load_setting("theme").and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "system".into()),
            tx,
            rx,
            frames: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            logo: load_logo(&cc.egui_ctx),
            watcher: spawn_watcher(tx_for_watcher, cc.egui_ctx.clone()),
            update: None,
            update_check: load_setting("update_check").and_then(|v| v.as_bool()).unwrap_or(true),
            script: parse_script(&std::env::var("SEEKR_SCRIPT").unwrap_or_default()),
            script_frame: 0,
        };
        app.sync_watcher();
        app.start_update_check(&cc.egui_ctx);
        if let Ok(q) = std::env::var("SEEKR_DEMO_QUERY") {
            app.query = q;
            app.changed_at = Some(Instant::now());
        }
        if let Ok(forced) = std::env::var("SEEKR_THEME") {
            app.theme = forced; // documentation screenshots
        }
        apply_theme(&cc.egui_ctx, &app.theme);
        app.start_warmup(&cc.egui_ctx);
        if std::env::var_os("SEEKR_AUTOINDEX").is_some() && !app.folders.is_empty() {
            let job = Job { index: app.folders.clone(), download: true, ..Default::default() };
            app.start_job(&cc.egui_ctx, job); // used for documentation screenshots/tests
        }
        // A newer Seekr reads some files differently (e.g. HTML, PDF): rebuild the index once.
        let outdated = app.store.as_ref().is_some_and(|s| s.meta_get("extractor").as_deref() != Some(seekr::EXTRACTOR_VERSION));
        if outdated && app.stats.files > 0 && !app.folders.is_empty() && !app.busy {
            let job = Job { index: app.folders.clone(), download: true, ..Default::default() };
            app.start_job(&cc.egui_ctx, job);
        } else if app.stats.files > 0 && !app.folders.is_empty() && !app.busy && std::env::var_os("SEEKR_SCREENSHOT").is_none() && std::env::var_os("SEEKR_SCRIPT").is_none() {
            // catch up on changes made while Seekr was closed (unchanged files are skipped quickly)
            app.start_job(&cc.egui_ctx, Job { index: app.folders.clone(), ..Default::default() });
        }
        if app.folders.is_empty() && !load_setting("welcome_done").and_then(|v| v.as_bool()).unwrap_or(false) {
            app.welcome = Some(Welcome { items: suggested_folders() });
        }
        app
    }

    /// Tell the watcher which folders to follow.
    fn sync_watcher(&self) {
        self.watcher.set_folders(self.folders.iter().map(|f| normalize(Path::new(f))).collect());
    }

    /// Once every 12 hours, ask GitHub for the newest version (can be switched off in Settings).
    fn start_update_check(&mut self, ctx: &egui::Context) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let last = load_setting("update_checked_at").and_then(|v| v.as_u64()).unwrap_or(0);
        if !self.update_check || now.saturating_sub(last) < 12 * 3600 || std::env::var_os("SEEKR_SCREENSHOT").is_some() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4)); // let the window settle first
            match seekr::update::check() {
                Ok(found) => {
                    save_setting("update_checked_at", json!(now));
                    seekr::log::info(&format!("update check: {}", found.as_ref().map(|r| r.version.as_str()).unwrap_or("up to date")));
                    if let Some(r) = found {
                        let _ = tx.send(Msg::Update(r));
                        ctx.request_repaint();
                    }
                }
                Err(e) => seekr::log::error(&format!("update check failed: {e}")),
            }
        });
    }

    fn index_is_empty(&self) -> bool {
        self.folders.is_empty() && self.stats.files == 0
    }

    /// Load the ONNX model and the vector matrix off the UI thread so the window opens instantly.
    fn start_warmup(&mut self, ctx: &egui::Context) {
        self.warming = true;
        let (tx, ctx, shared) = (self.tx.clone(), ctx.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let semantic = shared.model_files_present() && {
                let mut s = shared.clone();
                s.embed_query("warm up").is_ok() // the first call loads the model; later calls are instant
            };
            let matrix = Store::read_matrix(&db_path().to_string_lossy()).ok();
            let _ = tx.send(Msg::Warmed { semantic, matrix });
            ctx.request_repaint();
        });
    }

    fn run_search(&mut self) {
        self.searched_query = self.query.clone();
        self.hits.clear();
        self.selected = 0;
        let q = self.query.trim().to_string();
        if q.is_empty() {
            self.status.clear();
        }
        if q.is_empty() || self.index_is_empty() {
            return;
        }
        let Some(store) = self.store.as_mut() else { return };
        // The model is unloaded after a couple of idle minutes to give its RAM back. If it is gone,
        // show keyword results right away and bring it back in the background (the search is
        // repeated as soon as it is ready), so typing never freezes.
        let loaded = self.shared.is_loaded();
        let reload = self.semantic && !loaded && !self.warming;
        let emb: Option<&mut dyn Embedder> = if loaded { Some(&mut self.shared) } else { None };
        let result = search(store, emb, &q, 30);
        if reload {
            let ctx = self.ctx.clone();
            self.start_warmup(&ctx);
        }
        match result {
            Ok(h) => {
                self.status = t("ui.results", &[("n", &h.len().to_string())]);
                self.hits = h;
            }
            Err(e) => self.status = t("ui.error", &[("err", &e.to_string())]),
        }
    }

    fn start_job(&mut self, ctx: &egui::Context, job: Job) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.watcher.pause(true);
        self.status = t("ui.scanning", &[]);
        self.cancel.store(false, Ordering::Relaxed);
        let (tx, ctx, cancel) = (self.tx.clone(), ctx.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let say = |m: String| {
                let _ = tx.send(Msg::Status(m));
                ctx.request_repaint();
            };
            if !job.remove.is_empty() {
                if let Ok(mut store) = Store::open(db_path()) {
                    for f in &job.remove {
                        let _ = store.remove_under(&normalize(Path::new(f)).to_string_lossy());
                    }
                    say(t("ui.removed", &[]));
                }
            }
            let dir = model_dir();
            let mut download_failed = false;
            if job.download && !model_ready(&dir) {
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
            if !job.index.is_empty() {
                let roots: Vec<PathBuf> = job.index.iter().map(|f| normalize(Path::new(f))).collect();
                match Store::open(db_path()) {
                    Ok(mut store) => {
                        let mut emb = { let s = SharedEmbedder::global(); s.model_files_present().then_some(s) };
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
                                    let name = Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                    say(t(
                                        "ui.progress",
                                        &[("checked", &checked.to_string()), ("indexed", &indexed.to_string()), ("name", &name)],
                                    ));
                                }
                            },
                            true,
                            Some(&cancel),
                        );
                        for (path, err) in rep.errors.iter().take(20) {
                            seekr::log::error(&format!("index: {path}: {err}"));
                        }
                        seekr::log::info(&format!(
                            "index: {} added, {} updated, {} removed, {} skipped, {} errors",
                            rep.added, rep.updated, rep.removed, rep.skipped, rep.errors.len()
                        ));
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
            } else if job.remove.is_empty() && model_ready(&dir) {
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
                self.folders.push(d.clone());
                save_folders(&self.folders);
                self.sync_watcher();
                self.start_job(ctx, Job { index: vec![d], download: true, ..Default::default() });
            }
        }
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s) => self.status = s,
                Msg::Refreshed(n) => {
                    self.store = Store::open(db_path()).ok();
                    self.stats = self.store.as_ref().and_then(|s| s.quick_stats().ok()).unwrap_or_default();
                    self.start_warmup(ctx);
                    self.status = t("ui.watching", &[("n", &n.to_string())]);
                    if !self.query.trim().is_empty() {
                        self.run_search();
                    }
                }
                Msg::Update(r) => self.update = Some(r),
                Msg::WorkerDone => {
                    self.busy = false;
                    self.watcher.pause(false);
                    self.store = Store::open(db_path()).ok();
                    self.stats = self.store.as_ref().and_then(|s| s.quick_stats().ok()).unwrap_or_default();
                    self.start_warmup(ctx); // reload the matrix (and the model if it was just downloaded)
                    if !self.query.trim().is_empty() {
                        self.run_search();
                    }
                }
                Msg::Warmed { semantic, matrix } => {
                    self.warming = false;
                    if let (Some(m), Some(store)) = (matrix, self.store.as_mut()) {
                        store.set_matrix(m);
                    }
                    if semantic {
                        self.semantic = true;
                        if !self.query.trim().is_empty() {
                            self.run_search(); // semantic search is available now
                        }
                    }
                }
            }
        }
    }

    // ---- first run -----------------------------------------------------------------------------
    fn welcome_ui(&mut self, ctx: &egui::Context) {
        let p = pal(ctx);
        let mut action: Option<bool> = None; // Some(true)=start, Some(false)=skip
        let mut pick_other = false;
        if let Some(w) = self.welcome.as_mut() {
            egui::Modal::new(egui::Id::new("welcome-modal"))
                .frame(theme::sheet_frame(ctx))
                .backdrop_color(egui::Color32::from_black_alpha(90))
                .show(ctx, |ui| {
                    ui.set_width(460.0);
                    ui.label(RichText::new(t("ui.welcome.title", &[])).font(FontId::new(22.0, strong_family())));
                    ui.add_space(6.0);
                    ui.label(RichText::new(t("ui.welcome.text", &[])).color(p.ink2));
                    ui.add_space(14.0);
                    for (label, path, checked) in w.items.iter_mut() {
                        ui.checkbox(checked, label.as_str()).on_hover_text(path.as_str());
                    }
                    ui.add_space(6.0);
                    if ui.add(egui::Button::new(t("ui.welcome.other", &[])).frame(false)).clicked() {
                        pick_other = true;
                    }
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary_button(&t("ui.welcome.start", &[]), &p)).clicked() {
                            action = Some(true);
                        }
                        if ui.add(egui::Button::new(t("ui.welcome.skip", &[])).frame(false)).clicked() {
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
                for f in &chosen {
                    if !self.folders.contains(f) {
                        self.folders.push(f.clone());
                    }
                }
                save_folders(&self.folders);
                self.sync_watcher();
                self.start_job(ctx, Job { index: self.folders.clone(), download: true, ..Default::default() });
            }
        }
    }

    // ---- folders sheet -------------------------------------------------------------------------
    fn sheet_ui(&mut self, ctx: &egui::Context) {
        if !self.sheet_open || self.welcome.is_some() {
            return;
        }
        let p = pal(ctx);
        let mut close = false;
        let mut remove: Option<String> = None;
        let (mut add, mut reindex, mut get_model) = (false, false, false);
        egui::Modal::new(egui::Id::new("folders-modal"))
            .frame(theme::sheet_frame(ctx))
            .backdrop_color(egui::Color32::from_black_alpha(90))
            .show(ctx, |ui| {
                ui.set_width(500.0);
                ui.label(RichText::new(t("ui.folders", &[])).font(FontId::new(22.0, strong_family())));
                ui.add_space(12.0);
                if self.folders.is_empty() {
                    ui.label(RichText::new(t("ui.no_folders_hint", &[])).color(p.ink2));
                }
                egui::ScrollArea::vertical().max_height(220.0).auto_shrink([true, true]).show(ui, |ui| {
                    for f in &self.folders {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(f).color(p.ink)).truncate());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let btn = egui::Button::new(RichText::new(t("ui.remove", &[])).color(p.ink2)).frame(false);
                                if ui.add_enabled(!self.busy, btn).clicked() {
                                    remove = Some(f.clone());
                                }
                            });
                        });
                    }
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy, primary_button(&t("ui.add_folder", &[]), &p)).clicked() {
                        add = true;
                    }
                    if ui.add_enabled(!self.busy && !self.folders.is_empty(), egui::Button::new(t("ui.reindex", &[]))).clicked() {
                        reindex = true;
                    }
                    if !self.semantic && !model_ready(&model_dir()) {
                        let b = ui.add_enabled(!self.busy, egui::Button::new(t("ui.download_model", &[])));
                        if b.on_hover_text(t("ui.model_missing_tip", &[])).clicked() {
                            get_model = true;
                        }
                    }
                });
                ui.add_space(18.0);
                ui.separator();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(t("ui.close", &[])).frame(false)).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) || close {
            self.sheet_open = false;
        }
        if add {
            self.add_folder(ctx);
        }
        if reindex {
            self.start_job(ctx, Job { index: self.folders.clone(), download: true, ..Default::default() });
        }
        if get_model {
            self.start_job(ctx, Job { download: true, ..Default::default() });
        }
        if let Some(f) = remove {
            self.folders.retain(|x| *x != f);
            save_folders(&self.folders);
            self.sync_watcher();
            self.start_job(ctx, Job { remove: vec![f], ..Default::default() });
        }
    }

    // ---- settings sheet ------------------------------------------------------------------------
    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.settings_open || self.welcome.is_some() {
            return;
        }
        let p = pal(ctx);
        let mut close = false;
        let mut new_theme: Option<&'static str> = None;
        egui::Modal::new(egui::Id::new("settings-modal"))
            .frame(theme::sheet_frame(ctx))
            .backdrop_color(egui::Color32::from_black_alpha(90))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(t("ui.settings", &[])).font(FontId::new(22.0, strong_family())));
                ui.add_space(16.0);
                ui.label(RichText::new(t("ui.language", &[])).color(p.ink3).size(12.5));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    for (code, name) in LANGS {
                        if choice(ui, name, lang() == code, &p) {
                            set_lang(code);
                            save_setting("lang", json!(code));
                        }
                    }
                });
                ui.add_space(14.0);
                ui.label(RichText::new(t("ui.theme", &[])).color(p.ink3).size(12.5));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    for (key, label) in [("system", "ui.theme.system"), ("light", "ui.theme.light"), ("dark", "ui.theme.dark")] {
                        if choice(ui, &t(label, &[]), self.theme == key, &p) {
                            new_theme = Some(key);
                        }
                    }
                });
                ui.add_space(14.0);
                if ui.checkbox(&mut self.update_check, t("ui.updates", &[])).changed() {
                    save_setting("update_check", json!(self.update_check));
                }
                ui.label(RichText::new(t("ui.updates.hint", &[])).color(p.ink3).size(12.0));
                ui.add_space(16.0);
                ui.label(RichText::new(t("ui.about", &[])).color(p.ink3).size(12.5));
                ui.add_space(2.0);
                ui.label(RichText::new(format!("Seekr {}", seekr::VERSION)).color(p.ink2));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    if ui.add(egui::Button::new(RichText::new(t("ui.open_data", &[])).color(p.accent)).frame(false)).clicked() {
                        let _ = open::that(seekr::config::data_dir());
                    }
                    if ui.add(egui::Button::new(RichText::new(t("ui.open_log", &[])).color(p.accent)).frame(false)).clicked() {
                        let _ = open::that(seekr::log::path());
                    }
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(t("ui.close", &[])).frame(false)).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(th) = new_theme {
            self.theme = th.to_string();
            save_setting("theme", json!(th));
            apply_theme(ctx, th);
        }
        if close || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.settings_open = false;
        }
    }

    // ---- main window ---------------------------------------------------------------------------
    fn header(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.add_space(26.0);
        ui.horizontal(|ui| {
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), egui::vec2(26.0, 26.0))));
                ui.add_space(8.0);
            }
            let button_w = 196.0;
            let field_w = (ui.available_width() - button_w - ui.spacing().item_spacing.x).max(120.0);
            let edit = egui::TextEdit::singleline(&mut self.query)
                .frame(egui::Frame::NONE)
                .font(FontId::new(24.0, egui::FontFamily::Proportional))
                .hint_text(RichText::new(t("ui.placeholder", &[])).color(p.ink3))
                .desired_width(field_w)
                .margin(Margin::symmetric(0, 10));
            let resp = ui.add(edit);
            let line_color = if resp.has_focus() { p.accent } else { p.rule };
            let y = resp.rect.bottom();
            ui.painter().hline(resp.rect.x_range(), y, Stroke::new(if resp.has_focus() { 2.0 } else { 1.0 }, line_color));
            if resp.changed() {
                self.changed_at = Some(Instant::now());
            }
            if self.welcome.is_none() && !self.sheet_open && !self.settings_open && ui.memory(|m| m.focused().is_none()) {
                resp.request_focus();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new(t("ui.settings", &[])).color(p.ink2)).frame(false)).clicked() {
                    self.settings_open = true;
                }
                if ui.add(egui::Button::new(RichText::new(t("ui.folders", &[])).color(p.ink2)).frame(false)).clicked() {
                    self.sheet_open = true;
                }
            });
        });
        // the one moving element: a thin line that runs while Seekr is indexing
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), Sense::hover());
        if self.busy {
            let time = ui.input(|i| i.time) as f32;
            let w = rect.width();
            let seg = w * 0.22;
            let x0 = rect.left() + ((time * 0.55) % 1.0) * (w + seg) - seg;
            let seg_rect = egui::Rect::from_min_max(
                egui::pos2(x0.max(rect.left()), rect.top()),
                egui::pos2((x0 + seg).min(rect.right()), rect.bottom()),
            );
            ui.painter().rect_filled(rect, 0.0, p.rule);
            if seg_rect.width() > 0.0 {
                ui.painter().rect_filled(seg_rect, 0.0, p.accent);
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(8.0);
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let hint = |ui: &mut egui::Ui, title: String, body: String| {
            ui.add_space(70.0);
            ui.label(RichText::new(title).font(FontId::new(22.0, strong_family())).color(p.ink));
            ui.add_space(6.0);
            ui.label(RichText::new(body).color(p.ink2));
        };
        if self.index_is_empty() {
            hint(ui, t("ui.empty.title", &[]), t("ui.empty.body", &[]));
            ui.add_space(18.0);
            if ui.add_enabled(!self.busy, primary_button(&t("ui.add_folder", &[]), p)).clicked() {
                self.add_folder(ctx);
            }
        } else if self.query.trim().is_empty() {
            hint(ui, t("ui.idle.hint", &[]), t("ui.idle.hint2", &[]));
        } else if self.hits.is_empty() && !self.busy && self.query == self.searched_query {
            hint(ui, t("ui.noresults", &[("q", self.query.trim())]), t("ui.noresults.tip", &[]));
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        if self.hits.is_empty() {
            self.empty_state(ui, ctx, p);
            return;
        }
        let q = self.searched_query.clone();
        let mut open: Option<String> = None;
        let mut reveal: Option<String> = None;
        let mut hovered_row: Option<usize> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for i in 0..self.hits.len() {
                let h = &self.hits[i];
                let bg = ui.painter().add(Shape::Noop);
                let row = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
                    egui::Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(passage(&h.snippet, &q, p)).selectable(false));
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            let name = Path::new(&h.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            ui.label(RichText::new(name).font(FontId::new(13.5, strong_family())).color(p.ink));
                            if !h.location.is_empty() {
                                ui.add_space(8.0);
                                ui.label(RichText::new(format_location(&h.location)).size(12.5).color(p.ink2));
                            }
                            ui.add_space(8.0);
                            ui.add(egui::Label::new(RichText::new(short_dir(&h.path)).size(12.0).color(p.ink3)).truncate());
                        });
                    });
                });
                let resp = row.response.on_hover_cursor(egui::CursorIcon::PointingHand);
                let selected = i == self.selected;
                if resp.hovered() {
                    hovered_row = Some(i);
                }
                if resp.hovered() || selected {
                    ui.painter().set(bg, Shape::rect_filled(resp.rect, CornerRadius::same(8), p.hover));
                    if selected {
                        let bar = egui::Rect::from_min_size(
                            resp.rect.left_top() + egui::vec2(0.0, 10.0),
                            egui::vec2(2.5, resp.rect.height() - 20.0),
                        );
                        ui.painter().rect_filled(bar, 1.0, p.accent);
                    }
                }
                if selected && self.scroll_to_selected {
                    resp.scroll_to_me(None);
                }
                if resp.clicked() {
                    open = Some(h.path.clone());
                }
                resp.context_menu(|ui| {
                    if ui.button(t("ui.open", &[])).clicked() {
                        open = Some(h.path.clone());
                        ui.close();
                    }
                    if ui.button(t("ui.show_in_folder", &[])).clicked() {
                        reveal = Some(h.path.clone());
                        ui.close();
                    }
                    if ui.button(t("ui.copy_path", &[])).clicked() {
                        ctx.copy_text(h.path.clone());
                        ui.close();
                    }
                });
            }
        });
        self.scroll_to_selected = false;
        if let Some(i) = hovered_row {
            if ctx.input(|inp| inp.pointer.delta() != egui::Vec2::ZERO) {
                self.selected = i; // the mouse moved: it takes over the selection
            }
        }
        if let Some(path) = open {
            let _ = open::that(path);
        }
        if let Some(path) = reveal {
            show_in_folder(&path);
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let r = ui.max_rect();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.rule));
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            let small = |s: String| RichText::new(s).size(12.0).color(p.ink3);
            if self.busy {
                ui.add(egui::Label::new(RichText::new(&self.status).size(12.0).color(p.ink2)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let stopping = self.cancel.load(Ordering::Relaxed);
                    let stop = egui::Button::new(RichText::new(t("ui.stop", &[])).size(12.5).color(p.accent)).frame(false);
                    if ui.add_enabled(!stopping, stop).clicked() {
                        self.cancel.store(true, Ordering::Relaxed);
                        self.status = t("ui.stopping", &[]);
                    }
                });
            } else {
                ui.label(small(t("ui.footer.files", &[("n", &self.stats.files.to_string())])));
                ui.add_space(14.0);
                let mode = if self.semantic { t("ui.footer.semantic_on", &[]) } else { t("ui.footer.semantic_off", &[]) };
                ui.label(small(mode));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = &self.update {
                        let label = format!("{}  {}", t("ui.update_available", &[("v", &r.version)]), t("ui.update_download", &[]));
                        if ui.add(egui::Button::new(RichText::new(label).size(12.0).color(p.accent)).frame(false)).clicked() {
                            let _ = open::that(&r.url);
                        }
                        ui.add_space(12.0);
                    }
                    ui.add(egui::Label::new(small(self.status.clone())).truncate());
                });
            }
        });
        ui.add_space(9.0);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) && self.welcome.is_none() {
            self.settings_open = !self.settings_open; // Ctrl+, opens Settings, like many desktop apps
            self.sheet_open = false;
        }
        if self.welcome.is_some() || self.sheet_open || self.settings_open {
            return;
        }
        if self.hits.is_empty() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) && !self.query.is_empty() {
                self.query.clear();
                self.run_search();
            }
            return;
        }
        let (down, up, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let last = self.hits.len() - 1;
        if down {
            self.selected = (self.selected + 1).min(last);
            self.scroll_to_selected = true;
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
            self.scroll_to_selected = true;
        }
        if enter {
            let _ = open::that(&self.hits[self.selected.min(last)].path);
        }
        if esc {
            self.query.clear();
            self.run_search();
        }
    }
}

impl eframe::App for App {
    /// Scripted input (SEEKR_SCRIPT) for automated checks of the real window.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.script_frame += 1;
        let frame = self.script_frame;
        for (at, action, arg) in self.script.clone() {
            if at != frame {
                continue;
            }
            match action.as_str() {
                "type" => raw_input.events.push(egui::Event::Text(arg)),
                "key" => {
                    if let Some((key, modifiers)) = key_from_name(&arg) {
                        for pressed in [true, false] {
                            raw_input.events.push(egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
                        }
                    }
                }
                "shot" => ctx.request_screenshot(move |img| {
                    let [w, h] = img.size();
                    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                        let _ = buf.save(&arg);
                    }
                }),
                "exit" => seekr::exit_now(0),
                _ => {}
            }
        }
        if !self.script.is_empty() {
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = pal(&ctx);
        self.frames += 1;
        // SEEKR_SCREENSHOT=<png>: render a few frames, save the window as a PNG and exit (docs/tests)
        if let Some(path) = std::env::var_os("SEEKR_SCREENSHOT") {
            if self.frames == 10 && std::env::var_os("SEEKR_OPEN_SHEET").is_some() {
                self.sheet_open = true;
            }
            if self.frames == 10 && std::env::var_os("SEEKR_OPEN_SETTINGS").is_some() {
                self.settings_open = true;
            }
            let shot_frame = std::env::var("SEEKR_SHOT_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
            if self.frames == shot_frame {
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
        self.keys(&ctx);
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

        egui::Panel::bottom("footer").show_separator_line(false).frame(egui::Frame::NONE.fill(p.bg)).show_inside(ui, |ui| {
            column(ui, |ui| self.footer(ui, &p));
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg)).show_inside(ui, |ui| {
            column(ui, |ui| {
                self.header(ui, &p);
                self.results(ui, &ctx, &p);
            });
        });
        self.sheet_ui(&ctx);
        self.settings_ui(&ctx);
        self.welcome_ui(&ctx);
    }
}

/// A GUI-subsystem exe started from a console has no standard handles: attach to the parent
/// console so CLI output is visible. Redirected handles (`> file`, pipes) are left alone.
#[cfg(windows)]
fn attach_console() {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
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
    seekr::log::init();
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        // `Seekr.exe index|search|model|stats ...` runs the command-line interface
        attach_console();
        seekr::exit_now(seekr::cli::main(args));
    }
    if let Some(report) = std::env::var_os("SEEKR_SELFTEST") {
        seekr::exit_now(if seekr::selftest::run(Path::new(&report)) { 0 } else { 1 });
    }
    let icon = image::load_from_memory(ICON_PNG).ok().map(|i| {
        let rgba = i.to_rgba8();
        egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
    });
    let size = std::env::var("SEEKR_WINDOW") // e.g. 900x420 (used for documentation screenshots)
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])))
        .unwrap_or([940.0, 680.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([560.0, 420.0])
        .with_title(format!("Seekr {}", seekr::VERSION));
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let result = eframe::run_native(
        "Seekr",
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    );
    seekr::exit_now(if result.is_ok() { 0 } else { 1 })
}
