//! Walk folders and index changed files incrementally.

use crate::chunk_pairs;
use crate::db::Store;
use crate::embed::Embedder;
use crate::extract::{extract, supported};
use std::collections::HashSet;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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
    for p in iter_files(roots) {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return rep; // stopped by the user: do not prune a partial scan
        }
        let key = p.to_string_lossy().to_string();
        seen.insert(key.clone());
        let result = process(store, embedder.as_deref_mut(), &p, &key, known.get(&key), &mut rep, progress);
        if let Err(e) = result {
            rep.errors.push((key, e.to_string()));
        }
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
