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
