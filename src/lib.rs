//! Seekr: local hybrid (keyword + semantic) search over the contents of your files.

pub mod cli;
pub mod config;
pub mod db;
pub mod embed;
pub mod extract;
pub mod i18n;
pub mod indexer;
pub mod search;
pub mod selftest;
pub mod textutil;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Chunk every (location, text) pair into (location, chunk text) rows.
pub fn chunk_pairs(pairs: &[(String, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .flat_map(|(loc, text)| {
            textutil::chunk_text(text, loc, textutil::CHUNK_WORDS, textutil::CHUNK_OVERLAP)
                .into_iter()
                .map(|c| (c.location, c.text))
        })
        .collect()
}
