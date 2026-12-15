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

pub fn search(
    store: &mut Store,
    embedder: Option<&mut dyn Embedder>,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>, crate::embed::BoxError> {
    const POOL: usize = 50;
    let kw = store.keyword(query, POOL)?;
    let mut sem: Vec<i64> = vec![];
    if let Some(e) = embedder {
        let q = e.embed_query(query)?;
        sem = store.semantic(&q, POOL)?.into_iter().map(|(id, _)| id).collect();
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
