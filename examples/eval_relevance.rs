//! Measures search quality on tests/data/relevance.json with the real model.
//!
//!   SEEKR_MODEL_DIR=<dir with model.onnx + tokenizer.json> cargo run --release --example eval_relevance
//!
//! Prints Recall@1/3 and MRR for keyword, semantic and hybrid search, and how a minimum cosine
//! similarity separates relevant results from noise (used to choose DEFAULT_MIN_COSINE).

use seekr::config::model_dir;
use seekr::db::Store;
use seekr::embed::{E5Embedder, Embedder};
use seekr::search::{SearchOptions, search_opts};
use serde_json::Value;
use std::collections::HashMap;

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn pct(v: &mut Vec<f32>, q: f32) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * q) as usize]
}

fn main() {
    let data: Value = serde_json::from_str(&std::fs::read_to_string("tests/data/relevance.json").unwrap()).unwrap();
    let mut emb = E5Embedder::new(&model_dir(), None).expect("model not found: set SEEKR_MODEL_DIR");
    let mut store = Store::memory().unwrap();
    let passages: Vec<(String, String)> = data["passages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap().to_string(), p["text"].as_str().unwrap().to_string()))
        .collect();
    let texts: Vec<String> = passages.iter().map(|(_, t)| t.clone()).collect();
    let vecs = emb.embed_passages(&texts).unwrap();
    for (i, (id, t)) in passages.iter().enumerate() {
        store.add_file(id, 1.0, 1, "txt", &[(String::new(), t.clone())], Some(&vecs[i..i + 1])).unwrap();
    }
    let by_chunk: HashMap<i64, String> = {
        let ids: Vec<i64> = (1..=passages.len() as i64).collect();
        store.chunks(&ids).unwrap().into_iter().map(|(k, v)| (k, v.path)).collect()
    };
    let queries: Vec<(String, String)> = data["queries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| (q["q"].as_str().unwrap().to_string(), q["relevant"][0].as_str().unwrap().to_string()))
        .collect();
    let no_answer: Vec<String> = data["no_answer"].as_array().unwrap().iter().map(|q| q.as_str().unwrap().to_string()).collect();

    // --- ranking quality per method
    let rank_of = |ranked: &[String], rel: &str| ranked.iter().position(|p| p == rel).map(|r| r + 1);
    let (mut kw_r, mut sem_r, mut hyb_r) = (vec![], vec![], vec![]);
    let (mut rel_cos, mut best_irrel_cos) = (vec![], vec![]);
    for (q, rel) in &queries {
        let kw: Vec<String> = store.keyword(q, 50).unwrap().iter().map(|c| by_chunk[c].clone()).collect();
        let qv = emb.embed_query(q).unwrap();
        let sem_all = store.semantic(&qv, 1000).unwrap();
        let sem: Vec<String> = sem_all.iter().map(|(c, _)| by_chunk[c].clone()).collect();
        rel_cos.push(sem_all.iter().find(|(c, _)| by_chunk[c] == *rel).map(|x| x.1).unwrap_or(0.0));
        best_irrel_cos.push(sem_all.iter().find(|(c, _)| by_chunk[c] != *rel).map(|x| x.1).unwrap_or(0.0));
        let hyb: Vec<String> = search_opts(&mut store, Some(&mut emb), q, 50, SearchOptions::default())
            .unwrap()
            .into_iter()
            .map(|h| h.path)
            .collect();
        kw_r.push(rank_of(&kw, rel));
        sem_r.push(rank_of(&sem, rel));
        hyb_r.push(rank_of(&hyb, rel));
    }
    let report = |name: &str, ranks: &[Option<usize>]| {
        let n = ranks.len() as f32;
        let at = |k: usize| ranks.iter().filter(|r| r.is_some_and(|r| r <= k)).count() as f32 / n;
        let mrr = ranks.iter().map(|r| r.map(|r| 1.0 / r as f32).unwrap_or(0.0)).sum::<f32>() / n;
        println!("{name:9} recall@1 {:.2}  recall@3 {:.2}  MRR {:.3}", at(1), at(3), mrr);
    };
    println!("== ranking ({} answerable queries)", queries.len());
    report("keyword", &kw_r);
    report("semantic", &sem_r);
    report("hybrid", &hyb_r);

    // --- noise: cosine of the best result for queries that have no answer in the corpus
    let mut noise: Vec<f32> = no_answer
        .iter()
        .map(|q| {
            let qv = emb.embed_query(q).unwrap();
            store.semantic(&qv, 1).unwrap()[0].1
        })
        .collect();
    println!("\n== cosine of the best match");
    println!("relevant passage      : min {:.3}  p10 {:.3}  median {:.3}  mean {:.3}", pct(&mut rel_cos.clone(), 0.0), pct(&mut rel_cos.clone(), 0.1), pct(&mut rel_cos.clone(), 0.5), mean(&rel_cos));
    println!("best irrelevant (ans.) : median {:.3}  p90 {:.3}  max {:.3}", pct(&mut best_irrel_cos.clone(), 0.5), pct(&mut best_irrel_cos.clone(), 0.9), pct(&mut best_irrel_cos.clone(), 1.0));
    println!("no-answer queries     : median {:.3}  p90 {:.3}  max {:.3}", pct(&mut noise.clone(), 0.5), pct(&mut noise.clone(), 0.9), pct(&mut noise.clone(), 1.0));
    noise.sort_by(|a, b| a.total_cmp(b));

    // --- floor + gap grid: how much noise is cut, how many right answers survive
    println!("\n== semantic cut-off grid (hybrid)");
    println!("  floor  gap   recall@3   MRR    results/query   no-answer: none shown   avg shown");
    for floor in [0.0f32, 0.80, 0.81, 0.82, 0.83] {
        for gap in [1.0f32, 0.04] {
            let opts = SearchOptions { min_cosine: floor, max_gap: gap };
            let (mut r3, mut mrr, mut shown) = (0.0, 0.0, 0.0);
            for (q, rel) in &queries {
                let hits = search_opts(&mut store, Some(&mut emb), q, 50, opts).unwrap();
                let pos = hits.iter().position(|h| h.path == *rel);
                r3 += pos.is_some_and(|p| p < 3) as u32 as f32;
                mrr += pos.map(|p| 1.0 / (p + 1) as f32).unwrap_or(0.0);
                shown += hits.len() as f32;
            }
            let n = queries.len() as f32;
            let (mut none, mut avg) = (0.0, 0.0);
            for q in &no_answer {
                let c = search_opts(&mut store, Some(&mut emb), q, 50, opts).unwrap().len();
                none += (c == 0) as u32 as f32;
                avg += c as f32;
            }
            let m = no_answer.len() as f32;
            println!("  {floor:.2}  {gap:.2}   {:.2}      {:.3}   {:.1}              {:.2}                    {:.1}", r3 / n, mrr / n, shown / n, none / m, avg / m);
        }
    }
}
