//! Watches the indexed folders and reports batches of changed paths once things settle down.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

enum Msg {
    Fs(notify::Result<Event>),
    Folders(Vec<PathBuf>),
    Pause(bool),
}

/// Handle to the background watcher thread.
pub struct FolderWatcher {
    tx: Sender<Msg>,
}

impl FolderWatcher {
    /// `on_batch` runs on the watcher thread with the changed paths, `quiet` after the last event.
    pub fn spawn(quiet: Duration, mut on_batch: impl FnMut(Vec<PathBuf>) + Send + 'static) -> FolderWatcher {
        let (tx, rx) = channel::<Msg>();
        let fs_tx = tx.clone();
        std::thread::Builder::new()
            .name("seekr-watch".into())
            .spawn(move || {
                let mut watcher: Option<RecommendedWatcher> = notify::recommended_watcher(move |res| {
                    let _ = fs_tx.send(Msg::Fs(res));
                })
                .ok();
                let mut watched: Vec<PathBuf> = vec![];
                let mut pending: HashSet<PathBuf> = HashSet::new();
                let mut last_event = Instant::now();
                let mut paused = false;
                loop {
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(Msg::Fs(Ok(ev))) => {
                            if !matches!(ev.kind, EventKind::Access(_)) {
                                pending.extend(ev.paths);
                                last_event = Instant::now();
                            }
                        }
                        Ok(Msg::Fs(Err(_))) => {}
                        Ok(Msg::Folders(folders)) => {
                            if let Some(w) = watcher.as_mut() {
                                for old in watched.drain(..) {
                                    let _ = w.unwatch(&old);
                                }
                                for f in folders {
                                    if w.watch(&f, RecursiveMode::Recursive).is_ok() {
                                        watched.push(f);
                                    }
                                }
                            }
                        }
                        Ok(Msg::Pause(p)) => paused = p,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                    if !paused && !pending.is_empty() && last_event.elapsed() >= quiet {
                        let batch: Vec<PathBuf> = pending.drain().collect();
                        on_batch(batch);
                    }
                }
            })
            .expect("could not start the folder watcher");
        FolderWatcher { tx }
    }

    /// Watch exactly these folders (recursively).
    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        let _ = self.tx.send(Msg::Folders(folders));
    }

    /// While paused (a full scan is running) changes are collected but not reported.
    pub fn pause(&self, paused: bool) {
        let _ = self.tx.send(Msg::Pause(paused));
    }
}
