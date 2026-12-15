//! Fuse keyword (BM25) and semantic (cosine) rankings with Reciprocal Rank Fusion.

use crate::db::Store;
use crate::embed::Embedder;
use crate::textutil::snippet;
use std::collections::HashMap;

const RRF_K: f64 = 60.0;

#[derive(Debug, Clone)]
pub struct Hit {
    pub path: String,
    pub location: String,
    pub snippet: String,
    pub score: f64,
    /// "keyword", "semantic" or "keyword+semantic" (localize with i18n::format_via)
    pub via: String,
}

/// Semantic matches below this cosine similarity are not shown.
///
/// Calibrated on tests/data/relevance.json with the real e5 model (`eval_relevance` example):
/// answerable queries keep recall@3 0.99 and MRR 0.938, but a query now returns ~2.4 results
/// instead of the whole 50-neighbour pool, and half of the queries with no answer show nothing.
/// E5 similarities live in a narrow band (~0.7 to 0.9), so raw cosines look high.
pub const DEFAULT_MIN_COSINE: f32 = 0.81;

/// Semantic matches more than this far below the best match are not shown either.
pub const DEFAULT_MAX_GAP: f32 = 0.04;

#[derive(Debug, Clone, Copy)]
pub struct SearchOptions {
    pub min_cosine: f32,
    pub max_gap: f32,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions { min_cosine: DEFAULT_MIN_COSINE, max_gap: DEFAULT_MAX_GAP }
    }
}

pub fn search(
    store: &mut Store,
    embedder: Option<&mut dyn Embedder>,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>, crate::embed::BoxError> {
    search_opts(store, embedder, query, limit, SearchOptions::default())
}

pub fn search_opts(
    store: &mut Store,
    embedder: Option<&mut dyn Embedder>,
    query: &str,
    limit: usize,
    opts: SearchOptions,
) -> Result<Vec<Hit>, crate::embed::BoxError> {
    const POOL: usize = 50;
    let kw = store.keyword(query, POOL)?;
    let mut sem: Vec<i64> = vec![];
    if let Some(e) = embedder {
        let q = e.embed_query(query)?;
        let found = store.semantic(&q, POOL)?;
        let top = found.first().map(|(_, s)| *s).unwrap_or(0.0);
        sem = found
            .into_iter()
            .filter(|(_, score)| *score >= opts.min_cosine && *score >= top - opts.max_gap)
            .map(|(id, _)| id)
            .collect();
    }
    let mut scores: HashMap<i64, f64> = HashMap::new();
    let mut src: HashMap<i64, (bool, bool)> = HashMap::new();
    for (rank, &cid) in kw.iter().enumerate() {
        *scores.entry(cid).or_default() += 1.0 / (RRF_K + rank as f64 + 1.0);
        src.entry(cid).or_default().0 = true;
    }
    for (rank, &cid) in sem.iter().enumerate() {
        *scores.entry(cid).or_default() += 1.0 / (RRF_K + rank as f64 + 1.0);
        src.entry(cid).or_default().1 = true;
    }
    let mut top: Vec<i64> = scores.keys().copied().collect();
    top.sort_by(|a, b| scores[b].total_cmp(&scores[a]).then(a.cmp(b)));
    let rows = store.chunks(&top)?;
    let mut hits = Vec::new();
    let mut per_file: HashMap<String, u32> = HashMap::new();
    for cid in top {
        let Some(r) = rows.get(&cid) else { continue };
        let n = per_file.entry(r.path.clone()).or_default();
        if *n >= 2 {
            continue; // at most 2 chunks per file
        }
        *n += 1;
        let (k, s) = src[&cid];
        let via = match (k, s) {
            (true, true) => "keyword+semantic",
            (true, false) => "keyword",
            _ => "semantic",
        };
        hits.push(Hit {
            path: r.path.clone(),
            location: r.location.clone(),
            snippet: snippet(&r.text, query, 220),
            score: scores[&cid],
            via: via.to_string(),
        });
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}
