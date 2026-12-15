//! Walk folders and index changed files incrementally.

use crate::chunk_pairs;
use crate::db::Store;
use crate::embed::Embedder;
use crate::extract::{extract, supported};
use std::collections::HashSet;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const SKIP_DIRS: [&str; 8] =
    [".git", "node_modules", "__pycache__", "$RECYCLE.BIN", "System Volume Information", "AppData", ".venv", "venv"];
const MAX_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Report {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
    pub errors: Vec<(String, String)>,
    /// the index was reset because the embedding model changed
    pub rebuilt: bool,
}

/// Absolute path without the `\\?\` prefix, so keys match the ones the Python version stored.
pub fn normalize(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn iter_files(roots: &[PathBuf]) -> impl Iterator<Item = PathBuf> + '_ {
    roots.iter().flat_map(|root| {
        let single = root.is_file().then(|| root.clone()).filter(|p| supported(p));
        let walk = WalkDir::new(root)
            .into_iter()
            .filter_entry(|e| {
                if e.file_type().is_dir() && e.depth() > 0 {
                    let name = e.file_name().to_string_lossy();
                    !(SKIP_DIRS.contains(&name.as_ref()) || name.starts_with('.'))
                } else {
                    true
                }
            })
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .filter(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                supported(p) && !name.starts_with("~$") && !name.starts_with('.')
            });
        let walked: Vec<PathBuf> = if root.is_file() { vec![] } else { walk.collect() };
        single.into_iter().chain(walked)
    })
}

fn mtime_secs(md: &std::fs::Metadata) -> f64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// True for paths Seekr never indexes: its own data folder, temp files, and anything inside a
/// hidden or skipped folder *below* the indexed `root` (a root itself may live in AppData).
fn is_ignored(path: &Path, root: &Path) -> bool {
    if path.starts_with(crate::config::data_dir()) {
        return true;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if name.starts_with("~$") || name.starts_with('.') || name.ends_with(".tmp") || name.ends_with(".part") || name == "Thumbs.db" {
        return true;
    }
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components().any(|c| {
        let n = c.as_os_str().to_string_lossy();
        SKIP_DIRS.contains(&n.as_ref()) || n.starts_with('.')
    })
}

/// Apply file-system changes: re-read changed files, drop deleted ones. Cheap compared with a
/// full scan, so Seekr can keep the index fresh while you work. Does nothing if the index was
/// built by another model or extractor (a full re-index handles that).
pub fn apply_changes(
    store: &mut Store,
    mut embedder: Option<&mut (dyn Embedder + '_)>,
    roots: &[PathBuf],
    paths: &[PathBuf],
    progress: &mut dyn FnMut(&str, bool),
) -> Report {
    let mut rep = Report::default();
    if store.meta_get("extractor").as_deref() != Some(crate::EXTRACTOR_VERSION) {
        return rep;
    }
    if let Some(e) = embedder.as_deref() {
        if store.meta_get("embedder").as_deref() != Some(e.model_id()) {
            return rep;
        }
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for p in paths {
        let Some(root) = roots.iter().find(|r| p.starts_with(r)) else { continue };
        if is_ignored(p, root) {
            continue;
        }
        if p.is_dir() {
            files.extend(iter_files(std::slice::from_ref(p)));
        } else if p.is_file() {
            if supported(p) {
                files.push(p.clone());
            }
        } else {
            // gone: a deleted file, or a deleted/renamed folder
            match store.remove_under(&p.to_string_lossy()) {
                Ok(n) => rep.removed += n,
                Err(e) => rep.errors.push((p.to_string_lossy().to_string(), e.to_string())),
            }
        }
    }
    files.sort();
    files.dedup();
    for f in files {
        let key = f.to_string_lossy().to_string();
        let old = store.file_state(&key);
        if let Err(e) = process(store, embedder.as_deref_mut(), &f, &key, old.as_ref(), &mut rep, progress) {
            rep.errors.push((key, e.to_string()));
        }
    }
    rep
}

/// Index a single file. Returns false if no text could be extracted.
pub fn index_file(
    store: &mut Store,
    embedder: Option<&mut (dyn Embedder + '_)>,
    path: &Path,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let md = std::fs::metadata(path)?;
    let key = path.to_string_lossy().to_string();
    let chunks = chunk_pairs(&extract(path)?);
    if chunks.is_empty() {
        store.remove_file(&key)?;
        return Ok(false);
    }
    let vectors = match embedder {
        Some(e) => Some(e.embed_passages(&chunks.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>())?),
        None => None,
    };
    let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    store.add_file(&key, mtime_secs(&md), md.len() as i64, &kind, &chunks, vectors.as_deref())?;
    Ok(true)
}

fn process(
    store: &mut Store,
    embedder: Option<&mut (dyn Embedder + '_)>,
    p: &Path,
    key: &str,
    old: Option<&(f64, i64)>,
    rep: &mut Report,
    progress: &mut dyn FnMut(&str, bool),
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let md = std::fs::metadata(p)?;
    if md.len() > MAX_BYTES {
        rep.skipped += 1;
        progress(key, false);
        return Ok(());
    }
    if let Some(&(m, s)) = old {
        if (m - mtime_secs(&md)).abs() < 1e-3 && s == md.len() as i64 {
            rep.skipped += 1;
            progress(key, false);
            return Ok(());
        }
    }
    progress(key, true);
    if index_file(store, embedder, p)? {
        if old.is_some() { rep.updated += 1 } else { rep.added += 1 }
    }
    Ok(())
}

/// A file that needs (re)reading, with the stat info taken during the scan.
struct Todo {
    path: PathBuf,
    key: String,
    mtime: f64,
    size: i64,
    existed: bool,
}

type Chunks = Vec<(String, String)>;

/// Embed the chunks of several files in one go (the model is far more efficient on larger batches
/// than on one or two chunks per small file) and store every file.
fn flush_batch(
    store: &mut Store,
    mut embedder: Option<&mut (dyn Embedder + '_)>,
    todo: &[Todo],
    batch: &mut Vec<(usize, Chunks)>,
    rep: &mut Report,
) {
    if batch.is_empty() {
        return;
    }
    let texts: Vec<String> = batch.iter().flat_map(|(_, c)| c.iter().map(|(_, t)| t.clone())).collect();
    let vectors = match embedder.as_deref_mut() {
        Some(e) if !texts.is_empty() => match e.embed_passages(&texts) {
            Ok(v) => Some(v),
            Err(err) => {
                for (idx, _) in batch.drain(..) {
                    rep.errors.push((todo[idx].key.clone(), err.to_string()));
                }
                return;
            }
        },
        _ => None,
    };
    let mut offset = 0;
    for (idx, chunks) in batch.drain(..) {
        let t = &todo[idx];
        if chunks.is_empty() {
            let _ = store.remove_file(&t.key); // nothing readable in it (any older version goes away)
            continue;
        }
        let slice = vectors.as_ref().map(|v| &v[offset..offset + chunks.len()]);
        offset += chunks.len();
        let kind = t.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match store.add_file(&t.key, t.mtime, t.size, &kind, &chunks, slice) {
            Ok(()) => {
                if t.existed {
                    rep.updated += 1
                } else {
                    rep.added += 1
                }
            }
            Err(e) => rep.errors.push((t.key.clone(), e.to_string())),
        }
    }
}

/// Read files on a few threads while the main thread embeds and stores what is ready.
fn run_pipeline(
    store: &mut Store,
    mut embedder: Option<&mut (dyn Embedder + '_)>,
    todo: &[Todo],
    progress: &mut dyn FnMut(&str, bool),
    cancel: Option<&AtomicBool>,
    rep: &mut Report,
) -> bool {
    const BATCH_CHUNKS: usize = 24;
    if todo.is_empty() {
        return true;
    }
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4);
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, Result<Chunks, String>)>(16);
    let mut completed = true;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let (next, stop) = (&next, &stop);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = todo.get(i) else { break };
                    let chunks = extract(&t.path).map(|pairs| chunk_pairs(&pairs)).map_err(|e| e.to_string());
                    if tx.send((i, chunks)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut batch: Vec<(usize, Chunks)> = vec![];
        let mut batch_chunks = 0;
        let mut received = 0;
        while received < todo.len() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                completed = false;
                break;
            }
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok((idx, result)) => {
                    received += 1;
                    progress(&todo[idx].key, true);
                    match result {
                        Ok(chunks) => {
                            batch_chunks += chunks.len();
                            batch.push((idx, chunks));
                        }
                        Err(e) => rep.errors.push((todo[idx].key.clone(), e)),
                    }
                    if batch_chunks >= BATCH_CHUNKS {
                        flush_batch(store, embedder.as_deref_mut(), todo, &mut batch, rep);
                        batch_chunks = 0;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if completed {
            flush_batch(store, embedder.as_deref_mut(), todo, &mut batch, rep);
        }
        stop.store(true, Ordering::Relaxed);
        drop(rx); // unblock workers waiting to send
    });
    completed
}

pub fn index_paths(
    store: &mut Store,
    mut embedder: Option<&mut dyn Embedder>,
    roots: &[PathBuf],
    progress: &mut dyn FnMut(&str, bool), // (path, true = being (re)indexed, false = unchanged/skipped)
    prune: bool,
    cancel: Option<&AtomicBool>,
) -> Report {
    let mut rep = Report::default();
    match store.ensure_extractor(crate::EXTRACTOR_VERSION) {
        Ok(r) => rep.rebuilt = r,
        Err(e) => rep.errors.push((String::new(), e.to_string())),
    }
    if let Some(e) = embedder.as_deref() {
        match store.ensure_model(e.model_id()) {
            Ok(r) => rep.rebuilt |= r,
            Err(e) => rep.errors.push((String::new(), e.to_string())),
        }
    }
    let known = store.all_file_states().unwrap_or_default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut todo: Vec<Todo> = Vec::new();
    // pass 1: walk the folders and decide what has to be read again
    for p in iter_files(roots) {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return rep; // stopped by the user: do not prune a partial scan
        }
        let key = p.to_string_lossy().to_string();
        seen.insert(key.clone());
        let md = match std::fs::metadata(&p) {
            Ok(md) => md,
            Err(e) => {
                rep.errors.push((key, e.to_string()));
                continue;
            }
        };
        let old = known.get(&key);
        let unchanged = old.is_some_and(|&(m, s)| (m - mtime_secs(&md)).abs() < 1e-3 && s == md.len() as i64);
        if md.len() > MAX_BYTES || unchanged {
            rep.skipped += 1;
            progress(&key, false);
            continue;
        }
        todo.push(Todo { path: p, key, mtime: mtime_secs(&md), size: md.len() as i64, existed: old.is_some() });
    }
    // pass 2: read, embed in batches, store
    if !run_pipeline(store, embedder.as_deref_mut(), &todo, progress, cancel, &mut rep) {
        return rep;
    }
    if prune {
        let roots_s: Vec<String> = roots.iter().map(|r| r.to_string_lossy().to_string()).collect();
        let prefixes: Vec<String> =
            roots_s.iter().map(|r| format!("{}{}", r.trim_end_matches(['\\', '/']), MAIN_SEPARATOR)).collect();
        for key in known.keys() {
            if !seen.contains(key) && (roots_s.contains(key) || prefixes.iter().any(|p| key.starts_with(p.as_str()))) {
                if store.remove_file(key).is_ok() {
                    rep.removed += 1;
                }
            }
        }
    }
    rep
}
