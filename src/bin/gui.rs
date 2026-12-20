#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Seekr desktop interface (egui).

#[path = "../gui/theme.rs"]
mod theme;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Key, Layout, Margin, Modifiers, RichText, Sense, Shape, Stroke,
    StrokeKind, UiBuilder, pos2, vec2,
};
use seekr::config::{db_path, load_folders, load_setting, model_dir, save_folders, save_setting};
use seekr::db::{Matrix, Stats, Store};
use seekr::embed::{BoxError, Embedder, SharedEmbedder, download_model, model_ready};
use seekr::i18n::{LANGS, format_location, format_via, lang, set_lang, t};
use seekr::indexer::{apply_changes, index_paths, normalize};
use seekr::search::{Hit, search};
use seekr::textutil::highlight_spans;
use seekr::update::Release;
use seekr::watch::FolderWatcher;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{Palette, card_shadow, draw_clear_icon, draw_doc_icon, draw_enter_icon, draw_folder_icon, draw_gear_icon, draw_search_icon, draw_sparkle_icon, ext_badge_colors, inset_card, keycap, keycap_icon, pal, reading_family, strong_family};

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");
const COLUMN_WIDTH: f32 = 800.0;
const DAY_SECS: u64 = 24 * 3600;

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

/// Non-blocking embedder wrapper for the UI thread: uses `try_lock` atomically so `seekr-idle`
/// cannot unload the model between check and call, and background indexing never stalls typing.
struct NonBlockingEmbedder<'a> {
    shared: &'a SharedEmbedder,
    contended: bool,
}

impl Embedder for NonBlockingEmbedder<'_> {
    fn model_id(&self) -> &str {
        self.shared.model_id()
    }
    fn embed_passages(&mut self, _: &[String]) -> Result<Vec<Vec<f32>>, BoxError> {
        Err("non-blocking UI embedder supports queries only".into())
    }
    fn embed_query(&mut self, text: &str) -> Result<Vec<f32>, BoxError> {
        match self.shared.try_embed_query_if_loaded(text) {
            Some(res) => res,
            None => {
                self.contended = true;
                Err("semantic model busy or unloaded".into())
            }
        }
    }
}

struct App {
    store: Option<Store>,
    /// the model is available and semantic search can run
    semantic: bool,
    shared: SharedEmbedder,
    /// a model / matrix (re)load is running in the background
    warming: bool,
    /// another warmup was requested while one was already running
    warmup_pending: bool,
    warmup_load_model: bool,
    /// retry timestamp if a live search skipped semantic embedding because indexing held the lock
    retry_search_at: Option<Instant>,
    ctx: egui::Context,
    folders: Vec<String>,
    query: String,
    changed_at: Option<Instant>,
    hits: Vec<Hit>,
    /// precomputed layout jobs so hover/animation frames don't re-fold every passage
    cached_jobs: Vec<egui::text::LayoutJob>,
    cached_query: String,
    cached_dark: bool,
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
            let path = normalize(&d).to_string_lossy().to_string();
            if !out.iter().any(|(_, p, _)| seekr::path_eq(p, &path)) {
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

fn folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string())
}

/// `C:\Users\me\Documents\Reports\2026\a.pdf` -> `…\Reports\2026` when the folder path is long.
fn short_dir(path: &str) -> String {
    let parent = Path::new(path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    if parent.chars().count() <= 48 {
        return parent;
    }
    let parts: Vec<&str> = parent.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let tail = parts[parts.len().saturating_sub(3)..].join("\\");
    format!("…\\{tail}")
}

fn show_in_folder(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pass raw quoted argument so paths containing commas or spaces open cleanly in Explorer.
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = Path::new(path).parent() {
            let _ = open::that(dir);
        }
    }
}

fn count_label(n: i64, one_key: &str, many_key: &str) -> String {
    if n == 1 {
        t(one_key, &[])
    } else {
        t(many_key, &[("n", &n.to_string())])
    }
}

/// A passage with the query words softly highlighted.
fn passage_job(text: &str, query: &str, p: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = FontId::new(15.5, reading_family());
    let normal = egui::TextFormat { font_id: font, color: p.ink, line_height: Some(24.5), ..Default::default() };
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

/// Run `f` inside a centered, readable column using `f32` geometry (never saturates `i8` margins).
fn column<R>(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let avail = ui.max_rect();
    let side_min = 28.0;
    let width = (avail.width() - side_min * 2.0).clamp(120.0, COLUMN_WIDTH);
    let left = avail.left() + (avail.width() - width) * 0.5;
    let rect = egui::Rect::from_min_max(pos2(left, avail.top()), pos2(left + width, avail.bottom()));
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_width(width);
        f(ui)
    })
    .inner
}

/// Keeps the index fresh: re-reads files that change in the indexed folders.
fn spawn_watcher(tx: Sender<Msg>, ctx: egui::Context) -> FolderWatcher {
    FolderWatcher::spawn(Duration::from_millis(1500), move |batch| {
        let mut shared = SharedEmbedder::global();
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

/// Primary accent button.
fn primary_button(text: &str, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE).font(FontId::new(13.5, strong_family())))
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
}

/// Secondary subtle outline button.
fn secondary_button(text: &str, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(p.ink).font(FontId::new(13.5, strong_family())))
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.rule_strong))
        .corner_radius(CornerRadius::same(8))
}

/// Segmented pill option used inside Settings.
fn segmented_group<T: Copy + Eq>(
    ui: &mut egui::Ui,
    options: &[(T, String)],
    current: T,
    p: &Palette,
) -> Option<T> {
    let mut picked = None;
    egui::Frame::NONE
        .fill(p.surface_alt)
        .stroke(Stroke::new(1.0, p.rule))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &(value, ref label) in options {
                    let active = value == current;
                    let text_color = if active { p.accent } else { p.ink2 };
                    let font = if active { FontId::new(13.0, strong_family()) } else { FontId::new(13.0, egui::FontFamily::Proportional) };
                    let fill = if active { p.surface } else { Color32::TRANSPARENT };
                    let stroke = if active { Stroke::new(1.0, p.rule) } else { Stroke::NONE };
                    let btn = egui::Button::new(RichText::new(label.as_str()).font(font).color(text_color))
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 28.0));
                    if ui.add(btn).clicked() && !active {
                        picked = Some(value);
                    }
                }
            });
        });
    picked
}

/// Header pill button with a crisp drawn vector icon, label, and optional count badge or dot.
fn header_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    badge: Option<&str>,
    dot: bool,
    p: &Palette,
    draw_icon: impl FnOnce(&egui::Painter, egui::Pos2, f32, Color32),
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::new(13.0, if active { strong_family() } else { egui::FontFamily::Proportional }),
        if active { p.accent } else { p.ink2 },
    );
    let badge_galley = badge.map(|b| {
        ui.painter().layout_no_wrap(b.to_string(), FontId::new(11.0, strong_family()), if active { p.accent } else { p.ink2 })
    });
    let icon_w = 15.0;
    let badge_extra = badge_galley.as_ref().map(|g| g.size().x + 16.0).unwrap_or(0.0);
    let dot_extra = if dot { 10.0 } else { 0.0 };
    let w = 11.0 + icon_w + 6.0 + galley.size().x + badge_extra + dot_extra + 11.0;
    let h = 34.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let fill = if active {
        p.accent_soft
    } else if hovered {
        p.surface
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active {
        Stroke::new(1.0, p.accent)
    } else if hovered {
        Stroke::new(1.0, p.rule_strong)
    } else {
        Stroke::new(1.0, Color32::TRANSPARENT)
    };
    if fill != Color32::TRANSPARENT || stroke.color != Color32::TRANSPARENT {
        ui.painter().rect(rect, CornerRadius::same(9), fill, stroke, StrokeKind::Inside);
    }
    let fg = if active { p.accent } else if hovered { p.ink } else { p.ink2 };
    let mut x = rect.left() + 11.0;
    draw_icon(ui.painter(), pos2(x + icon_w * 0.5, rect.center().y), icon_w, fg);
    x += icon_w + 6.0;
    let label_pos = pos2(x, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(label_pos, galley.clone(), fg);
    x += galley.size().x;
    if let Some(bg) = badge_galley {
        let bw = bg.size().x + 10.0;
        let bh = 18.0;
        let brect = egui::Rect::from_min_size(pos2(x + 6.0, rect.center().y - bh * 0.5), vec2(bw, bh));
        ui.painter().rect_filled(brect, CornerRadius::same(9), if active { p.surface } else { p.surface_alt });
        ui.painter().rect_stroke(brect, CornerRadius::same(9), Stroke::new(1.0, p.rule), StrokeKind::Inside);
        ui.painter().galley(
            pos2(brect.center().x - bg.size().x * 0.5, brect.center().y - bg.size().y * 0.5),
            bg,
            fg,
        );
        x += 6.0 + bw;
    }
    if dot {
        ui.painter().circle_filled(pos2(x + 7.0, rect.center().y), 3.5, p.accent);
    }
    resp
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
            warmup_pending: false,
            warmup_load_model: false,
            retry_search_at: None,
            ctx: cc.egui_ctx.clone(),
            folders: load_folders(),
            query: String::new(),
            changed_at: None,
            hits: vec![],
            cached_jobs: vec![],
            cached_query: String::new(),
            cached_dark: false,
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
        app.request_warmup(&cc.egui_ctx, true);
        if std::env::var_os("SEEKR_AUTOINDEX").is_some() && !app.folders.is_empty() {
            let job = Job { index: app.folders.clone(), download: true, ..Default::default() };
            app.start_job(&cc.egui_ctx, job);
        }
        // A newer Seekr reads some files differently (e.g. HTML, PDF): rebuild the index once.
        let outdated = app.store.as_ref().is_some_and(|s| s.meta_get("extractor").as_deref() != Some(seekr::EXTRACTOR_VERSION));
        if outdated && app.stats.files > 0 && !app.folders.is_empty() && !app.busy {
            let job = Job { index: app.folders.clone(), download: true, ..Default::default() };
            app.start_job(&cc.egui_ctx, job);
        } else if app.stats.files > 0
            && !app.folders.is_empty()
            && !app.busy
            && std::env::var_os("SEEKR_SCREENSHOT").is_none()
            && std::env::var_os("SEEKR_SCRIPT").is_none()
        {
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

    /// Once a day, ask GitHub for the newest version (can be switched off in Settings).
    fn start_update_check(&mut self, ctx: &egui::Context) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let last = load_setting("update_checked_at").and_then(|v| v.as_u64()).unwrap_or(0);
        if !self.update_check || now.saturating_sub(last) < DAY_SECS || std::env::var_os("SEEKR_SCREENSHOT").is_some() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4)); // let the window settle first
            match seekr::update::check() {
                Ok(found) => {
                    save_setting("update_checked_at", json!(now));
                    seekr::log::info(&format!(
                        "update check: {}",
                        found.as_ref().map(|r| r.version.as_str()).unwrap_or("up to date")
                    ));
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

    /// Queue at most one background warmup (optionally loading the ONNX model + refreshing matrix).
    fn request_warmup(&mut self, ctx: &egui::Context, load_model: bool) {
        if self.warming {
            self.warmup_pending = true;
            self.warmup_load_model |= load_model;
            return;
        }
        self.warming = true;
        self.warmup_pending = false;
        self.warmup_load_model = false;
        let (tx, ctx, shared) = (self.tx.clone(), ctx.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let semantic = if !shared.model_files_present() {
                false
            } else if load_model || !shared.is_loaded() {
                let mut s = shared.clone();
                s.embed_query("warm up").is_ok()
            } else {
                true
            };
            let matrix = Store::read_matrix(&db_path().to_string_lossy()).ok();
            let _ = tx.send(Msg::Warmed { semantic, matrix });
            ctx.request_repaint();
        });
    }

    fn rebuild_layout_cache(&mut self, p: &Palette) {
        if self.cached_query == self.searched_query
            && self.cached_dark == p.dark
            && self.cached_jobs.len() == self.hits.len()
        {
            return;
        }
        self.cached_jobs = self.hits.iter().map(|h| passage_job(&h.snippet, &self.searched_query, p)).collect();
        self.cached_query = self.searched_query.clone();
        self.cached_dark = p.dark;
    }

    fn run_search(&mut self) {
        self.searched_query = self.query.clone();
        self.retry_search_at = None;
        self.hits.clear();
        self.cached_jobs.clear();
        self.selected = 0;
        let q = self.query.trim().to_string();
        if q.is_empty() {
            self.status.clear();
        }
        if q.is_empty() || self.index_is_empty() {
            return;
        }
        let ctx = self.ctx.clone();
        let loaded = self.shared.is_loaded();
        let has_matrix = self.store.as_ref().is_some_and(|s| s.has_matrix());
        if self.semantic && !loaded && !self.warming {
            self.request_warmup(&ctx, true);
        } else if self.semantic && !has_matrix && !self.warming {
            self.request_warmup(&ctx, false);
        }
        let Some(store) = self.store.as_mut() else { return };
        // Never trigger a synchronous full matrix read from disk on the UI thread; wait for Warmed.
        let mut nb = NonBlockingEmbedder { shared: &self.shared, contended: false };
        let use_emb = loaded && has_matrix;
        let emb: Option<&mut dyn Embedder> = if use_emb { Some(&mut nb) } else { None };
        let result = search(store, emb, &q, 30);
        if nb.contended && self.semantic {
            self.retry_search_at = Some(Instant::now() + Duration::from_millis(140));
            ctx.request_repaint_after(Duration::from_millis(140));
        }
        match result {
            Ok(h) => {
                self.status = count_label(h.len() as i64, "ui.result_one", "ui.results");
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
            if !job.remove.is_empty()
                && let Ok(mut store) = Store::open(db_path())
            {
                for f in &job.remove {
                    let _ = store.remove_under(&normalize(Path::new(f)).to_string_lossy());
                }
                say(t("ui.removed", &[]));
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
                        let mut emb = {
                            let s = SharedEmbedder::global();
                            s.model_files_present().then_some(s)
                        };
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

    fn push_folder_unique(&mut self, raw: &Path) -> Option<String> {
        let norm = normalize(raw).to_string_lossy().to_string();
        if self.folders.iter().any(|existing| seekr::path_eq(existing, &norm)) {
            return None;
        }
        self.folders.push(norm.clone());
        Some(norm)
    }

    fn add_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().set_title(t("ui.pick_folder", &[])).pick_folder()
            && let Some(added) = self.push_folder_unique(&dir)
        {
            save_folders(&self.folders);
            self.sync_watcher();
            self.start_job(ctx, Job { index: vec![added], download: true, ..Default::default() });
        }
    }

    fn refresh_stats(&mut self) {
        if self.store.is_none() {
            self.store = Store::open(db_path()).ok();
        }
        if let Some(s) = self.store.as_ref() {
            self.stats = s.quick_stats().unwrap_or(self.stats);
        }
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s) => self.status = s,
                Msg::Refreshed(n) => {
                    self.refresh_stats();
                    self.request_warmup(ctx, false);
                    self.status = t("ui.watching", &[("n", &n.to_string())]);
                    if !self.query.trim().is_empty() {
                        self.run_search();
                    }
                }
                Msg::Update(r) => self.update = Some(r),
                Msg::WorkerDone => {
                    self.busy = false;
                    self.watcher.pause(false);
                    self.refresh_stats();
                    let need_model = !self.semantic && self.shared.model_files_present();
                    self.request_warmup(ctx, need_model);
                    if !self.query.trim().is_empty() {
                        self.run_search();
                    }
                }
                Msg::Warmed { semantic, matrix } => {
                    let was_semantic = self.semantic;
                    self.warming = false;
                    self.semantic = semantic;
                    if let (Some(m), Some(store)) = (matrix, self.store.as_mut()) {
                        store.set_matrix(m);
                    }
                    if self.warmup_pending {
                        let load = self.warmup_load_model;
                        self.warmup_pending = false;
                        self.warmup_load_model = false;
                        self.request_warmup(ctx, load);
                    }
                    if (semantic && !self.query.trim().is_empty()) || (was_semantic != semantic && !self.query.trim().is_empty()) {
                        self.run_search();
                    }
                }
            }
        }
    }

    // ---- first run -----------------------------------------------------------------------------
    fn welcome_ui(&mut self, ctx: &egui::Context) {
        let p = pal(ctx);
        let mut action: Option<bool> = None;
        let mut pick_other = false;
        let logo_id = self.logo.as_ref().map(|l| l.id());
        if let Some(w) = self.welcome.as_mut() {
            egui::Modal::new(egui::Id::unique("welcome-modal"))
                .frame(theme::sheet_frame(ctx))
                .backdrop_color(Color32::from_black_alpha(if p.dark { 130 } else { 72 }))
                .show(ctx, |ui| {
                    let modal_w = 470.0;
                    ui.set_width(modal_w);
                    ui.horizontal(|ui| {
                        if let Some(id) = logo_id {
                            ui.add(egui::Image::new((id, vec2(32.0, 32.0))));
                            ui.add_space(6.0);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(t("ui.welcome.title", &[])).font(FontId::new(21.0, strong_family())).color(p.ink));
                            ui.label(RichText::new(t("ui.privacy_short", &[])).size(12.0).color(p.ok));
                        });
                    });
                    ui.add_space(10.0);
                    ui.label(RichText::new(t("ui.welcome.text", &[])).color(p.ink2));
                    ui.add_space(12.0);
                    for (label, path, checked) in w.items.iter_mut() {
                        inset_card(&p).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
                            ui.set_width(modal_w - 24.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.checkbox(checked, RichText::new(label.as_str()).font(FontId::new(13.5, strong_family())).color(p.ink))
                                    .on_hover_text(path.as_str());
                                ui.add(egui::Label::new(RichText::new(path.as_str()).size(11.5).color(p.ink3)).truncate());
                            });
                        });
                        ui.add_space(4.0);
                    }
                    ui.add_space(2.0);
                    if ui.add(egui::Button::new(RichText::new(t("ui.welcome.other", &[])).color(p.accent)).frame(false)).clicked() {
                        pick_other = true;
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary_button(&t("ui.welcome.start", &[]), &p)).clicked() {
                            action = Some(true);
                        }
                        if ui.add(egui::Button::new(RichText::new(t("ui.welcome.skip", &[])).color(p.ink2)).frame(false)).clicked() {
                            action = Some(false);
                        }
                    });
                });
        }
        if pick_other
            && let (Some(dir), Some(w)) = (rfd::FileDialog::new().pick_folder(), self.welcome.as_mut())
        {
            let d = normalize(&dir).to_string_lossy().to_string();
            if !w.items.iter().any(|(_, p, _)| seekr::path_eq(p, &d)) {
                w.items.push((folder_name(&d), d, true));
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
                    self.push_folder_unique(Path::new(f));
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
        let has_model = self.semantic || model_ready(&model_dir());
        egui::Modal::new(egui::Id::unique("folders-modal"))
            .frame(theme::sheet_frame(ctx))
            .backdrop_color(Color32::from_black_alpha(if p.dark { 130 } else { 72 }))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("ui.folders", &[])).font(FontId::new(21.0, strong_family())).color(p.ink));
                    if !self.folders.is_empty() {
                        egui::Frame::NONE
                            .fill(p.surface_alt)
                            .stroke(Stroke::new(1.0, p.rule))
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(self.folders.len().to_string()).size(11.5).color(p.ink2));
                            });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(7), p.surface_alt);
                        }
                        draw_clear_icon(ui.painter(), r.center(), 14.0, if resp.hovered() { p.ink } else { p.ink3 });
                        if resp.clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(14.0);
                if self.folders.is_empty() {
                    inset_card(&p).show(ui, |ui| {
                        ui.label(RichText::new(t("ui.no_folders_hint", &[])).color(p.ink2));
                    });
                } else {
                    egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
                        for f in &self.folders {
                            inset_card(&p).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                    draw_folder_icon(ui.painter(), ir.center(), 16.0, p.accent);
                                    ui.add_space(4.0);
                                    let text_w = (ui.available_width() - 88.0).max(120.0);
                                    ui.allocate_ui_with_layout(vec2(text_w, 34.0), Layout::top_down(Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(egui::Label::new(RichText::new(folder_name(f)).font(FontId::new(13.5, strong_family())).color(p.ink)).truncate());
                                        ui.add(egui::Label::new(RichText::new(f).size(11.5).color(p.ink3)).truncate());
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let btn = egui::Button::new(RichText::new(t("ui.remove", &[])).size(12.5).color(p.ink2))
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, p.rule))
                                            .corner_radius(CornerRadius::same(6));
                                        if ui.add_enabled(!self.busy, btn).clicked() {
                                            remove = Some(f.clone());
                                        }
                                    });
                                });
                            });
                            ui.add_space(6.0);
                        }
                    });
                }
                ui.add_space(10.0);
                // Semantic model status card
                inset_card(&p).show(ui, |ui| {
                    ui.set_width(520.0 - 28.0);
                    ui.horizontal(|ui| {
                        let dot_color = if has_model { p.ok } else { p.ink3 };
                        let reserve = if has_model { 0.0 } else { 132.0 };
                        let text_w = (ui.available_width() - reserve).max(160.0);
                        ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                            ui.set_width(text_w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (dr, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.8, dot_color);
                                ui.label(RichText::new(t("ui.model.title", &[])).font(FontId::new(13.0, strong_family())).color(p.ink));
                            });
                            let desc = if has_model { t("ui.model.ready_desc", &[]) } else { t("ui.model.missing_desc", &[]) };
                            ui.add(egui::Label::new(RichText::new(desc).size(12.0).color(p.ink2)).wrap());
                        });
                        if !has_model {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let b = ui.add_enabled(!self.busy, secondary_button(&t("ui.download_model", &[]), &p));
                                if b.on_hover_text(t("ui.model_missing_tip", &[])).clicked() {
                                    get_model = true;
                                }
                            });
                        }
                    });
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.busy, primary_button(&t("ui.add_folder", &[]), &p)).clicked() {
                        add = true;
                    }
                    if ui.add_enabled(!self.busy && !self.folders.is_empty(), secondary_button(&t("ui.reindex", &[]), &p)).clicked() {
                        reindex = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(t("ui.close", &[])).color(p.ink2)).frame(false)).clicked() {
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
            self.folders.retain(|x| !seekr::path_eq(x, &f));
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
        let mut new_theme: Option<String> = None;
        let logo_id = self.logo.as_ref().map(|l| l.id());
        egui::Modal::new(egui::Id::unique("settings-modal"))
            .frame(theme::sheet_frame(ctx))
            .backdrop_color(Color32::from_black_alpha(if p.dark { 130 } else { 72 }))
            .show(ctx, |ui| {
                let modal_w = 450.0;
                ui.set_width(modal_w);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("ui.settings", &[])).font(FontId::new(21.0, strong_family())).color(p.ink));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(7), p.surface_alt);
                        }
                        draw_clear_icon(ui.painter(), r.center(), 14.0, if resp.hovered() { p.ink } else { p.ink3 });
                        if resp.clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(16.0);
                ui.label(RichText::new(t("ui.language", &[])).size(12.0).color(p.ink3));
                ui.add_space(4.0);
                let lang_opts: Vec<(&str, String)> = LANGS.iter().map(|&(c, n)| (c, n.to_string())).collect();
                if let Some(code) = segmented_group(ui, &lang_opts, lang(), &p) {
                    set_lang(code);
                    save_setting("lang", json!(code));
                }
                ui.add_space(14.0);
                ui.label(RichText::new(t("ui.theme", &[])).size(12.0).color(p.ink3));
                ui.add_space(4.0);
                let theme_opts = [
                    (0u8, t("ui.theme.system", &[])),
                    (1u8, t("ui.theme.light", &[])),
                    (2u8, t("ui.theme.dark", &[])),
                ];
                let cur_theme = match self.theme.as_str() {
                    "light" => 1,
                    "dark" => 2,
                    _ => 0,
                };
                if let Some(th) = segmented_group(ui, &theme_opts, cur_theme, &p) {
                    new_theme = Some(match th {
                        1 => "light",
                        2 => "dark",
                        _ => "system",
                    }.to_string());
                }
                ui.add_space(14.0);
                inset_card(&p).show(ui, |ui| {
                    ui.set_width(modal_w - 28.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        if ui
                            .checkbox(&mut self.update_check, RichText::new(t("ui.updates", &[])).font(FontId::new(13.5, strong_family())).color(p.ink))
                            .changed()
                        {
                            save_setting("update_check", json!(self.update_check));
                        }
                        ui.add(egui::Label::new(RichText::new(t("ui.updates.hint", &[])).size(12.0).color(p.ink2)).wrap());
                    });
                });
                ui.add_space(12.0);
                inset_card(&p).show(ui, |ui| {
                    ui.set_width(modal_w - 28.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            if let Some(id) = logo_id {
                                ui.add(egui::Image::new((id, vec2(28.0, 28.0))));
                                ui.add_space(4.0);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(format!("Seekr {}", seekr::VERSION)).font(FontId::new(14.0, strong_family())).color(p.ink));
                                ui.label(RichText::new(t("ui.about.subtitle", &[])).size(12.0).color(p.ink2));
                            });
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            if ui.add(egui::Button::new(RichText::new(t("ui.open_data", &[])).size(12.5).color(p.accent)).frame(false)).clicked() {
                                let _ = open::that(seekr::config::data_dir());
                            }
                            if ui.add(egui::Button::new(RichText::new(t("ui.open_log", &[])).size(12.5).color(p.accent)).frame(false)).clicked() {
                                let _ = open::that(seekr::log::path());
                            }
                        });
                    });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(secondary_button(&t("ui.close", &[]), &p)).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(th) = new_theme {
            apply_theme(ctx, &th);
            self.theme = th;
            save_setting("theme", json!(self.theme));
        }
        if close || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.settings_open = false;
        }
    }

    // ---- main window ---------------------------------------------------------------------------
    fn header(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.add_space(22.0);
        let search_focused_id = egui::Id::unique("seekr-search-input");
        let is_focused = ui.memory(|m| m.focused() == Some(search_focused_id));
        ui.horizontal(|ui| {
            // Left: logo mark
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new((logo.id(), vec2(30.0, 30.0))));
                ui.add_space(4.0);
            }
            // Right-aligned dynamic pill buttons measured before the search box expands to fill the gap.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let settings_label = t("ui.settings", &[]);
                if header_pill(ui, &settings_label, self.settings_open, None, self.update.is_some(), p, draw_gear_icon).clicked() {
                    self.settings_open = true;
                    self.sheet_open = false;
                }
                let folders_label = t("ui.folders", &[]);
                let count = (!self.folders.is_empty()).then(|| self.folders.len().to_string());
                if header_pill(ui, &folders_label, self.sheet_open, count.as_deref(), false, p, draw_folder_icon).clicked() {
                    self.sheet_open = true;
                    self.settings_open = false;
                }
                // Fill remaining space with the elevated search bar card.
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let bar_w = (ui.available_width() - 8.0).max(120.0);
                    let outer = ui.allocate_rect(egui::Rect::from_min_size(ui.cursor().min, vec2(bar_w, 46.0)), Sense::hover());
                    let bar_rect = outer.rect;
                    if is_focused {
                        let ring = bar_rect.expand(3.0);
                        ui.painter().rect_stroke(ring, CornerRadius::same(14), Stroke::new(3.0, p.focus_ring), StrokeKind::Outside);
                    }
                    ui.painter().add(card_shadow(p.dark).as_shape(bar_rect, CornerRadius::same(12)));
                    ui.painter().rect(
                        bar_rect,
                        CornerRadius::same(12),
                        p.surface,
                        Stroke::new(if is_focused { 1.4 } else { 1.0 }, if is_focused { p.accent } else { p.rule_strong }),
                        StrokeKind::Inside,
                    );
                    // Leading search icon
                    let icon_center = pos2(bar_rect.left() + 22.0, bar_rect.center().y);
                    draw_search_icon(ui.painter(), icon_center, 17.0, if is_focused { p.accent } else { p.ink3 });

                    // Trailing clear button when query is non-empty
                    let trailing_w = if !self.query.is_empty() { 38.0 } else { 14.0 };
                    let edit_rect = egui::Rect::from_min_max(
                        pos2(bar_rect.left() + 40.0, bar_rect.top() + 3.0),
                        pos2(bar_rect.right() - trailing_w, bar_rect.bottom() - 3.0),
                    );
                    let edit = egui::TextEdit::singleline(&mut self.query)
                        .id(search_focused_id)
                        .frame(egui::Frame::NONE)
                        .font(FontId::new(17.5, egui::FontFamily::Proportional))
                        .hint_text(RichText::new(t("ui.placeholder", &[])).color(p.ink3).size(15.5))
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(edit_rect.width());
                    let resp = ui.put(edit_rect, edit);
                    if resp.changed() {
                        self.changed_at = Some(Instant::now());
                    }
                    if self.welcome.is_none() && !self.sheet_open && !self.settings_open && ui.memory(|m| m.focused().is_none()) {
                        resp.request_focus();
                    }
                    if !self.query.is_empty() {
                        let clear_rect = egui::Rect::from_center_size(pos2(bar_rect.right() - 22.0, bar_rect.center().y), vec2(26.0, 26.0));
                        let cresp = ui.interact(clear_rect, ui.scope_id().with("clear-query"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if cresp.hovered() {
                            ui.painter().rect_filled(clear_rect, CornerRadius::same(7), p.surface_alt);
                        }
                        draw_clear_icon(ui.painter(), clear_rect.center(), 13.0, if cresp.hovered() { p.ink } else { p.ink3 });
                        if cresp.on_hover_text(t("ui.clear", &[])).clicked() {
                            self.query.clear();
                            self.run_search();
                            resp.request_focus();
                        }
                    }
                });
            });
        });

        // Subtle rounded progress track beneath the search bar while indexing.
        ui.add_space(6.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
        if self.busy {
            let time = ui.input(|i| i.time) as f32;
            let w = rect.width();
            let seg = w * 0.24;
            let phase = (time * 0.62) % 1.0;
            let eased = 0.5 - 0.5 * (phase * std::f32::consts::PI).cos();
            let x0 = rect.left() + eased * (w + seg) - seg;
            let seg_rect = egui::Rect::from_min_max(pos2(x0.max(rect.left()), rect.top()), pos2((x0 + seg).min(rect.right()), rect.bottom()));
            ui.painter().rect_filled(rect, CornerRadius::same(2), p.rule);
            if seg_rect.width() > 0.0 {
                ui.painter().rect_filled(seg_rect, CornerRadius::same(2), p.accent);
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(6.0);
    }

    fn feature_card(ui: &mut egui::Ui, width: f32, title: &str, desc: &str, p: &Palette, icon: impl FnOnce(&egui::Painter, egui::Pos2, f32, Color32)) {
        let inner_w = (width - 28.0).max(80.0);
        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.rule))
            .corner_radius(CornerRadius::same(11))
            .inner_margin(Margin::symmetric(14, 13))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_min_height(92.0);
                ui.vertical(|ui| {
                    ui.set_width(inner_w);
                    let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(ir, CornerRadius::same(8), p.accent_soft);
                    icon(ui.painter(), ir.center(), 15.0, p.accent);
                    ui.add_space(9.0);
                    ui.label(RichText::new(title).font(FontId::new(13.5, strong_family())).color(p.ink));
                    ui.add_space(3.0);
                    ui.add(egui::Label::new(RichText::new(desc).size(12.0).color(p.ink2)).wrap());
                });
            });
    }

    fn shortcut_strip(ui: &mut egui::Ui, p: &Palette) {
        let avail = ui.available_width();
        let est = 310.0;
        ui.horizontal(|ui| {
            ui.add_space(((avail - est) * 0.5).max(0.0));
            ui.spacing_mut().item_spacing.x = 6.0;
            keycap(ui, "↑↓", p);
            ui.label(RichText::new(t("ui.key.move", &[])).size(12.0).color(p.ink3));
            ui.add_space(10.0);
            keycap_icon(ui, p, draw_enter_icon);
            ui.label(RichText::new(t("ui.key.open", &[])).size(12.0).color(p.ink3));
            ui.add_space(10.0);
            keycap(ui, "Esc", p);
            ui.label(RichText::new(t("ui.key.clear", &[])).size(12.0).color(p.ink3));
            ui.add_space(10.0);
            keycap(ui, "Ctrl+,", p);
            ui.label(RichText::new(t("ui.key.settings", &[])).size(12.0).color(p.ink3));
        });
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let logo_id = self.logo.as_ref().map(|l| l.id());
        if self.index_is_empty() {
            ui.add_space(46.0);
            ui.vertical_centered(|ui| {
                if let Some(id) = logo_id {
                    let (r, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(16), p.surface);
                    ui.painter().rect_stroke(r, CornerRadius::same(16), Stroke::new(1.0, p.rule), StrokeKind::Inside);
                    ui.painter().image(id, r.shrink(11.0), egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    ui.add_space(14.0);
                }
                ui.label(RichText::new(t("ui.empty.title", &[])).font(FontId::new(23.0, strong_family())).color(p.ink));
                ui.add_space(6.0);
                ui.label(RichText::new(t("ui.empty.body", &[])).color(p.ink2));
                ui.add_space(18.0);
                if ui.add_enabled(!self.busy, primary_button(&t("ui.add_folder", &[]), p)).clicked() {
                    self.add_folder(ctx);
                }
                ui.add_space(10.0);
                let privacy = t("ui.privacy_short", &[]);
                let pg = ui.painter().layout_no_wrap(privacy.clone(), FontId::new(11.5, strong_family()), p.ok);
                let pw = pg.size().x + 20.0;
                let (pr, _) = ui.allocate_exact_size(vec2(pw, 22.0), Sense::hover());
                ui.painter().rect_filled(pr, CornerRadius::same(11), p.ok_soft);
                ui.painter().galley(pos2(pr.center().x - pg.size().x * 0.5, pr.center().y - pg.size().y * 0.5), pg, p.ok);
            });
            ui.add_space(34.0);
            let gap = 12.0;
            let cw = ((ui.available_width() - gap * 2.0) / 3.0).max(150.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                Self::feature_card(ui, cw, &t("ui.feature.hybrid", &[]), &t("ui.feature.hybrid_desc", &[]), p, draw_sparkle_icon);
                Self::feature_card(ui, cw, &t("ui.feature.turkish", &[]), &t("ui.feature.turkish_desc", &[]), p, draw_search_icon);
                Self::feature_card(ui, cw, &t("ui.feature.formats", &[]), &t("ui.feature.formats_desc", &[]), p, draw_doc_icon);
            });
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(t("ui.empty.tip", &[])).size(12.0).color(p.ink3));
            });
        } else if self.query.trim().is_empty() {
            ui.add_space(56.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(t("ui.idle.hint", &[])).font(FontId::new(22.0, strong_family())).color(p.ink));
                ui.add_space(6.0);
                ui.label(RichText::new(t("ui.idle.hint2", &[])).color(p.ink2));
                ui.add_space(30.0);
            });
            let gap = 12.0;
            let cw = ((ui.available_width() - gap * 2.0) / 3.0).max(150.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                Self::feature_card(ui, cw, &t("ui.feature.hybrid", &[]), &t("ui.feature.hybrid_desc", &[]), p, draw_sparkle_icon);
                Self::feature_card(ui, cw, &t("ui.feature.turkish", &[]), &t("ui.feature.turkish_desc", &[]), p, draw_search_icon);
                Self::feature_card(ui, cw, &t("ui.feature.formats", &[]), &t("ui.feature.formats_desc", &[]), p, draw_doc_icon);
            });
            ui.add_space(24.0);
            Self::shortcut_strip(ui, p);
        } else if self.hits.is_empty() && !self.busy && self.query == self.searched_query {
            ui.add_space(66.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 23.0, p.surface);
                ui.painter().circle_stroke(r.center(), 23.0, Stroke::new(1.0, p.rule));
                draw_search_icon(ui.painter(), r.center(), 19.0, p.ink3);
                ui.add_space(12.0);
                ui.label(RichText::new(t("ui.noresults", &[("q", self.query.trim())])).font(FontId::new(19.0, strong_family())).color(p.ink));
                ui.add_space(4.0);
                ui.label(RichText::new(t("ui.noresults.tip", &[])).color(p.ink2));
                ui.add_space(14.0);
                if ui.add(secondary_button(&t("ui.clear", &[]), p)).clicked() {
                    self.query.clear();
                    self.run_search();
                }
            });
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        if self.hits.is_empty() {
            self.empty_state(ui, ctx, p);
            return;
        }
        self.rebuild_layout_cache(p);

        // Compact results meta header
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(count_label(self.hits.len() as i64, "ui.result_one", "ui.results"))
                    .font(FontId::new(12.5, strong_family()))
                    .color(p.ink2),
            );
            if self.warming {
                ui.add_space(8.0);
                ui.label(RichText::new(t("ui.reloading_model", &[])).size(12.0).color(p.warn));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(t("ui.key.open", &[])).size(11.5).color(p.ink3));
                keycap_icon(ui, p, draw_enter_icon);
                ui.add_space(6.0);
                ui.label(RichText::new(t("ui.key.move", &[])).size(11.5).color(p.ink3));
                keycap(ui, "↑↓", p);
            });
        });
        ui.add_space(8.0);

        let mut open: Option<String> = None;
        let mut reveal: Option<String> = None;
        let mut hovered_row: Option<usize> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for i in 0..self.hits.len() {
                let h = &self.hits[i];
                let job = self.cached_jobs.get(i).cloned().unwrap_or_else(|| passage_job(&h.snippet, &self.searched_query, p));
                let bg = ui.painter().add(Shape::Noop);
                let selected = i == self.selected;
                let row = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
                    egui::Frame::NONE.inner_margin(Margin::symmetric(18, 13)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(job).selectable(false));
                        ui.add_space(9.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            let path = Path::new(&h.path);
                            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                            if !ext.is_empty() {
                                let (efg, ebg) = ext_badge_colors(&ext, p.dark);
                                egui::Frame::NONE
                                    .fill(ebg)
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(6, 1))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(ext.to_uppercase()).font(FontId::new(10.0, strong_family())).color(efg));
                                    });
                            }
                            ui.label(RichText::new(name).font(FontId::new(13.0, strong_family())).color(p.ink));
                            if !h.location.is_empty() {
                                egui::Frame::NONE
                                    .fill(p.surface_alt)
                                    .stroke(Stroke::new(1.0, p.rule))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(6, 1))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(format_location(&h.location)).size(11.0).color(p.ink2));
                                    });
                            }
                            let dir_text = short_dir(&h.path);
                            ui.add(egui::Label::new(RichText::new(dir_text).size(11.5).color(p.ink3)).truncate());

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if selected {
                                    let (er, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                    draw_enter_icon(ui.painter(), er.center(), 13.0, p.accent);
                                }
                                let via_text = format_via(&h.via);
                                let hybrid = h.via.contains('+');
                                egui::Frame::NONE
                                    .fill(if hybrid { p.accent_soft } else { p.surface_alt })
                                    .stroke(Stroke::new(1.0, if hybrid { Color32::TRANSPARENT } else { p.rule }))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::symmetric(7, 1))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(via_text).size(10.5).color(if hybrid { p.accent } else { p.ink3 }));
                                    });
                            });
                        });
                    });
                });
                let resp = row.response.on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    hovered_row = Some(i);
                }
                let card_rect = resp.rect;
                let (fill, stroke) = if selected {
                    (p.selected, Stroke::new(1.0, Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), if p.dark { 110 } else { 85 })))
                } else if resp.hovered() {
                    (p.hover, Stroke::new(1.0, p.rule_strong))
                } else {
                    (p.surface, Stroke::new(1.0, p.rule))
                };
                let mut shapes = vec![Shape::rect_filled(card_rect, CornerRadius::same(11), fill)];
                if !p.dark || selected {
                    shapes.insert(0, Shape::Rect(card_shadow(p.dark).as_shape(card_rect, CornerRadius::same(11))));
                }
                shapes.push(Shape::rect_stroke(card_rect, CornerRadius::same(11), stroke, StrokeKind::Inside));
                if selected {
                    let bar_h = (card_rect.height() - 24.0).max(16.0);
                    let bar = egui::Rect::from_min_size(pos2(card_rect.left() + 5.0, card_rect.center().y - bar_h * 0.5), vec2(3.0, bar_h));
                    shapes.push(Shape::rect_filled(bar, CornerRadius::same(2), p.accent));
                }
                ui.painter().set(bg, Shape::Vec(shapes));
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
                ui.add_space(9.0);
            }
        });
        self.scroll_to_selected = false;
        if let Some(i) = hovered_row
            && ctx.input(|inp| inp.pointer.delta() != egui::Vec2::ZERO)
        {
            self.selected = i;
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
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let small = |s: String| RichText::new(s).size(12.0).color(p.ink3);
            if self.busy {
                let (dr, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.5, p.accent);
                ui.add(egui::Label::new(RichText::new(&self.status).size(12.0).color(p.ink2)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let stopping = self.cancel.load(Ordering::Relaxed);
                    let stop = egui::Button::new(RichText::new(t("ui.stop", &[])).size(12.0).color(p.accent))
                        .fill(p.accent_soft)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 24.0));
                    if ui.add_enabled(!stopping, stop).clicked() {
                        self.cancel.store(true, Ordering::Relaxed);
                        self.status = t("ui.stopping", &[]);
                    }
                });
            } else {
                let (dot_color, mode) = if self.warming && self.shared.model_files_present() {
                    (p.warn, t("ui.reloading_model", &[]))
                } else if self.semantic {
                    (p.ok, t("ui.footer.semantic_on", &[]))
                } else {
                    (p.ink3, t("ui.footer.semantic_off", &[]))
                };
                let (dr, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.5, dot_color);
                ui.label(small(mode));
                ui.label(small("·".into()));
                ui.label(small(count_label(self.stats.files, "ui.footer.file_one", "ui.footer.files")));
                if !self.folders.is_empty() {
                    ui.label(small("·".into()));
                    ui.label(small(count_label(self.folders.len() as i64, "ui.footer.folder_one", "ui.footer.folders")));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = &self.update {
                        let label = format!("{} · {}", t("ui.update_available", &[("v", &r.version)]), t("ui.update_download", &[]));
                        let pill = egui::Button::new(RichText::new(label).size(11.5).color(p.accent))
                            .fill(p.accent_soft)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(9))
                            .min_size(vec2(0.0, 22.0));
                        if ui.add(pill).clicked() {
                            let _ = open::that(&r.url);
                        }
                        ui.add_space(10.0);
                    }
                    // Avoid repeating result count in the footer when the results header already shows it.
                    if self.hits.is_empty() && !self.status.is_empty() {
                        ui.add(egui::Label::new(small(self.status.clone())).truncate());
                    }
                });
            }
        });
        ui.add_space(10.0);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) && self.welcome.is_none() {
            self.settings_open = !self.settings_open;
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
                    let [w, h] = img.resolution();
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
                    let [w, h] = img.resolution();
                    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                        let _ = buf.save(&path);
                    }
                    seekr::exit_now(0);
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
        } else if let Some(retry) = self.retry_search_at {
            if Instant::now() >= retry {
                self.retry_search_at = None;
                if !self.query.trim().is_empty() {
                    self.run_search();
                }
            } else {
                ctx.request_repaint_after(retry.saturating_duration_since(Instant::now()));
            }
        }

        egui::Panel::bottom("footer")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(p.bg))
            .show(ui, |ui| {
                column(ui, |ui| self.footer(ui, &p));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.bg))
            .show(ui, |ui| {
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
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        // `Seekr.exe index|search|model|stats ...` runs the command-line interface (no GUI log spam)
        attach_console();
        seekr::exit_now(seekr::cli::main(args));
    }
    seekr::log::init();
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
        .unwrap_or([960.0, 700.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([560.0, 440.0])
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
