//! Seekr: local hybrid (keyword + semantic) search over the contents of your files.

pub mod cli;
pub mod config;
pub mod db;
pub mod embed;
pub mod extract;
pub mod i18n;
pub mod indexer;
pub mod log;
pub mod search;
pub mod selftest;
pub mod textutil;
pub mod update;
pub mod watch;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Chunk every (location, text) pair into (location, chunk text) rows.
/// Chunks with almost no letters or digits (extraction debris such as a lone "›") are dropped.
pub fn chunk_pairs(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .flat_map(|(loc, text)| {
            textutil::chunk_text(text, loc, textutil::CHUNK_WORDS, textutil::CHUNK_OVERLAP)
                .into_iter()
                .map(|c| (c.location, c.text))
        })
        .filter(|(_, text)| text.chars().filter(|c| c.is_alphanumeric()).count() >= 8)
        .collect()
}

/// Bumped whenever text extraction changes, so files are re-read with the new extractor.
pub const EXTRACTOR_VERSION: &str = "2";

/// Canonical string form for comparing file/folder paths (case-insensitive with backslashes on Windows).
pub fn path_key(path: &str) -> String {
    #[cfg(windows)]
    {
        path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.trim_end_matches('/').to_string()
    }
}

/// True when two path strings refer to the same location (case-insensitive on Windows).
pub fn path_eq(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

/// True when `path` equals `root` or sits inside `root` (component boundary, case-insensitive on Windows).
pub fn path_under(path: &str, root: &str) -> bool {
    let p = path_key(path);
    let r = path_key(root);
    if r.is_empty() {
        return false;
    }
    if p == r {
        return true;
    }
    let sep = if cfg!(windows) { '\\' } else { std::path::MAIN_SEPARATOR };
    p.strip_prefix(&r).is_some_and(|rest| rest.starts_with(sep))
}

/// Leave the process right away, without running DLL shutdown code. ONNX Runtime plus a live
/// Windows Runtime worker thread can make the normal exit spin at 100% CPU, so the command line
/// and the window end the process explicitly once everything is flushed.
pub fn exit_now(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}
