//! SQLite store: files, chunks, FTS5 and vectors. Same schema as the Python version.

use crate::textutil::{fold, fts_query};
use rusqlite::{Connection, OpenFlags, params};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS files(
  id INTEGER PRIMARY KEY,
  path TEXT UNIQUE NOT NULL,
  mtime REAL NOT NULL,
  size INTEGER NOT NULL,
  kind TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS chunks(
  id INTEGER PRIMARY KEY,
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  location TEXT NOT NULL DEFAULT '',
  text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS chunks_file ON chunks(file_id);
CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(body, tokenize='unicode61 remove_diacritics 0');
CREATE TABLE IF NOT EXISTS vectors(
  chunk_id INTEGER PRIMARY KEY REFERENCES chunks(id) ON DELETE CASCADE,
  vec BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
";

#[derive(Debug, Clone)]
pub struct ChunkRow {
    pub path: String,
    pub location: String,
    pub text: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub files: i64,
    pub chunks: i64,
    pub vectors: i64,
}

/// All vectors in memory, row-major: `data.len() == ids.len() * dim`.
#[derive(Debug, Default)]
pub struct Matrix {
    pub ids: Vec<i64>,
    pub data: Vec<f32>,
    pub dim: usize,
}

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

pub struct Store {
    con: Connection,
    path: String,
    matrix: Option<Arc<Matrix>>,
}

fn vec_to_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        let path = path.as_ref().to_string_lossy().to_string();
        let con = Connection::open(&path)?;
        con.execute_batch("PRAGMA foreign_keys=ON;")?;
        con.execute_batch(SCHEMA)?;
        con.execute_batch("PRAGMA synchronous=NORMAL;")?;
        con.busy_timeout(std::time::Duration::from_secs(10))?; // the window, the watcher and a full scan may write at once
        Ok(Store { con, path, matrix: None })
    }

    pub fn memory() -> Result<Store> {
        Store::open(":memory:")
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    // --- model compatibility ---
    /// Make sure every stored vector comes from `model_id`. Returns true if the index was reset
    /// (vectors from another model are not comparable; files indexed without a model have none).
    pub fn ensure_model(&mut self, model_id: &str) -> Result<bool> {
        let current: Option<String> = self
            .con
            .query_row("SELECT value FROM meta WHERE key='embedder'", [], |r| r.get(0))
            .ok();
        if current.as_deref() == Some(model_id) {
            return Ok(false);
        }
        let reset = self.stats()?.files > 0;
        if reset {
            for t in ["chunks_fts", "vectors", "chunks", "files"] {
                self.con.execute(&format!("DELETE FROM {t}"), [])?;
            }
        }
        self.con.execute("INSERT OR REPLACE INTO meta(key,value) VALUES('embedder',?1)", [model_id])?;
        self.matrix = None;
        Ok(reset)
    }

    pub fn meta_get(&self, key: &str) -> Option<String> {
        self.con.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).ok()
    }

    /// Reset the index when the text extractor changed (old rows may hold garbage text).
    pub fn ensure_extractor(&mut self, version: &str) -> Result<bool> {
        let current: Option<String> =
            self.con.query_row("SELECT value FROM meta WHERE key='extractor'", [], |r| r.get(0)).ok();
        if current.as_deref() == Some(version) {
            return Ok(false);
        }
        let reset = self.stats()?.files > 0;
        if reset {
            for t in ["chunks_fts", "vectors", "chunks", "files"] {
                self.con.execute(&format!("DELETE FROM {t}"), [])?;
            }
        }
        self.con.execute("INSERT OR REPLACE INTO meta(key,value) VALUES('extractor',?1)", [version])?;
        self.matrix = None;
        Ok(reset)
    }

    // --- files ---
    pub fn file_state(&self, path: &str) -> Option<(f64, i64)> {
        self.con.query_row("SELECT mtime, size FROM files WHERE path=?1", [path], |r| Ok((r.get(0)?, r.get(1)?))).ok()
    }

    pub fn all_file_states(&self) -> Result<HashMap<String, (f64, i64)>> {
        let mut st = self.con.prepare("SELECT path, mtime, size FROM files")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, f64>(1)?, r.get::<_, i64>(2)?))))?;
        rows.collect()
    }

    fn delete_file(&self, path: &str) -> Result<()> {
        let id: Option<i64> = self.con.query_row("SELECT id FROM files WHERE path=?1", [path], |r| r.get(0)).ok();
        if let Some(id) = id {
            self.con.execute("DELETE FROM chunks_fts WHERE rowid IN (SELECT id FROM chunks WHERE file_id=?1)", [id])?;
            self.con.execute("DELETE FROM files WHERE id=?1", [id])?; // chunks + vectors cascade
        }
        Ok(())
    }

    pub fn remove_file(&mut self, path: &str) -> Result<()> {
        self.delete_file(path)?;
        self.matrix = None;
        Ok(())
    }

    /// Remove every indexed file inside `root` (the folder itself or anything below it).
    pub fn remove_under(&mut self, root: &str) -> Result<usize> {
        let prefix = format!("{}{}", root.trim_end_matches(['\\', '/']), std::path::MAIN_SEPARATOR);
        let doomed: Vec<String> =
            self.all_file_states()?.into_keys().filter(|p| p == root || p.starts_with(&prefix)).collect();
        for p in &doomed {
            self.delete_file(p)?;
        }
        self.matrix = None;
        Ok(doomed.len())
    }

    /// Add a file, replacing any previous version. `chunks`: (location, text).
    pub fn add_file(
        &mut self,
        path: &str,
        mtime: f64,
        size: i64,
        kind: &str,
        chunks: &[(String, String)],
        vectors: Option<&[Vec<f32>]>,
    ) -> Result<()> {
        let tx = self.con.unchecked_transaction()?;
        self.delete_file(path)?;
        self.con.execute("INSERT INTO files(path,mtime,size,kind) VALUES(?1,?2,?3,?4)", params![path, mtime, size, kind])?;
        let fid = self.con.last_insert_rowid();
        {
            let mut ins_chunk = self.con.prepare_cached("INSERT INTO chunks(file_id,idx,location,text) VALUES(?1,?2,?3,?4)")?;
            let mut ins_fts = self.con.prepare_cached("INSERT INTO chunks_fts(rowid,body) VALUES(?1,?2)")?;
            let mut ins_vec = self.con.prepare_cached("INSERT INTO vectors(chunk_id,vec) VALUES(?1,?2)")?;
            for (i, (loc, text)) in chunks.iter().enumerate() {
                ins_chunk.execute(params![fid, i as i64, loc, text])?;
                let cid = self.con.last_insert_rowid();
                ins_fts.execute(params![cid, fold(text)])?;
                if let Some(v) = vectors.and_then(|v| v.get(i)) {
                    ins_vec.execute(params![cid, vec_to_bytes(v)])?;
                }
            }
        }
        tx.commit()?;
        self.matrix = None;
        Ok(())
    }

    /// Only the file count: `COUNT(*)` over millions of chunks and vectors is slow on big indexes,
    /// and the window only shows the number of files.
    pub fn quick_stats(&self) -> Result<Stats> {
        Ok(Stats { files: self.con.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))?, chunks: 0, vectors: 0 })
    }

    pub fn stats(&self) -> Result<Stats> {
        let q = |sql: &str| self.con.query_row(sql, [], |r| r.get::<_, i64>(0));
        Ok(Stats {
            files: q("SELECT COUNT(*) FROM files")?,
            chunks: q("SELECT COUNT(*) FROM chunks")?,
            vectors: q("SELECT COUNT(*) FROM vectors")?,
        })
    }

    // --- search ---
    /// Chunk ids ranked by BM25.
    pub fn keyword(&self, query: &str, limit: usize) -> Result<Vec<i64>> {
        let q = fts_query(query);
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut st = self
            .con
            .prepare_cached("SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?1 ORDER BY bm25(chunks_fts) LIMIT ?2")?;
        let rows = st.query_map(params![q, limit as i64], |r| r.get::<_, i64>(0))?;
        rows.collect()
    }

    /// Read every vector with a separate read-only connection (safe to call from a thread).
    pub fn read_matrix(path: &str) -> Result<Matrix> {
        let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut st = con.prepare("SELECT chunk_id, vec FROM vectors ORDER BY chunk_id")?;
        let mut m = Matrix::default();
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let blob: Vec<u8> = r.get(1)?;
            let dim = blob.len() / 4;
            if m.dim == 0 {
                m.dim = dim;
            }
            if dim != m.dim {
                continue;
            }
            m.ids.push(id);
            m.data.extend(blob.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        }
        Ok(m)
    }

    pub fn set_matrix(&mut self, m: Matrix) {
        self.matrix = Some(Arc::new(m));
    }

    pub fn has_matrix(&self) -> bool {
        self.matrix.is_some()
    }

    fn matrix(&mut self) -> Result<Arc<Matrix>> {
        if self.matrix.is_none() {
            if self.path == ":memory:" {
                // An in-memory database cannot be reopened: read through our own connection.
                let mut st = self.con.prepare("SELECT chunk_id, vec FROM vectors ORDER BY chunk_id")?;
                let mut m = Matrix::default();
                let mut rows = st.query([])?;
                while let Some(r) = rows.next()? {
                    let id: i64 = r.get(0)?;
                    let blob: Vec<u8> = r.get(1)?;
                    m.dim = blob.len() / 4;
                    m.ids.push(id);
                    m.data.extend(blob.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
                }
                drop(rows);
                drop(st);
                self.matrix = Some(Arc::new(m));
            } else {
                self.matrix = Some(Arc::new(Store::read_matrix(&self.path)?));
            }
        }
        Ok(self.matrix.clone().unwrap())
    }

    /// (chunk id, cosine score) for the best matches. Vectors are assumed L2-normalized.
    pub fn semantic(&mut self, qvec: &[f32], limit: usize) -> Result<Vec<(i64, f32)>> {
        let m = self.matrix()?;
        if m.ids.is_empty() || m.dim != qvec.len() {
            return Ok(vec![]);
        }
        let mut scored: Vec<(i64, f32)> = m
            .data
            .chunks_exact(m.dim)
            .zip(&m.ids)
            .map(|(row, &id)| (id, row.iter().zip(qvec).map(|(a, b)| a * b).sum::<f32>()))
            .collect();
        let by_score = |a: &(i64, f32), b: &(i64, f32)| b.1.total_cmp(&a.1);
        if limit < scored.len() {
            scored.select_nth_unstable_by(limit, by_score);
            scored.truncate(limit);
        }
        scored.sort_by(by_score);
        Ok(scored)
    }

    pub fn chunks(&self, ids: &[i64]) -> Result<HashMap<i64, ChunkRow>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let marks = vec!["?"; ids.len()].join(",");
        let sql = format!(
            "SELECT c.id, f.path, c.location, c.text FROM chunks c JOIN files f ON f.id=c.file_id WHERE c.id IN ({marks})"
        );
        let mut st = self.con.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, ChunkRow { path: r.get(1)?, location: r.get(2)?, text: r.get(3)? }))
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: &[f32]) -> Vec<f32> {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    #[test]
    fn add_search_remove_and_model_change() {
        let mut s = Store::memory().unwrap();
        assert!(!s.ensure_model("m1").unwrap()); // empty index: nothing to reset
        let v = vec![unit(&[1.0, 0.0]), unit(&[0.0, 1.0])];
        s.add_file("a.txt", 1.0, 10, "txt", &[("".into(), "Çalışma saatleri hafta içi".into()), ("".into(), "deniz kıyısı".into())], Some(&v)).unwrap();
        assert_eq!(s.stats().unwrap(), Stats { files: 1, chunks: 2, vectors: 2 });
        let kw = s.keyword("CALISMA", 10).unwrap();
        assert_eq!(kw.len(), 1);
        assert_eq!(s.keyword("calis", 10).unwrap(), kw); // prefix
        let sem = s.semantic(&unit(&[0.0, 1.0]), 5).unwrap();
        assert_eq!(sem.len(), 2);
        assert!(sem[0].1 > sem[1].1);
        assert_eq!(s.chunks(&[sem[0].0]).unwrap()[&sem[0].0].text, "deniz kıyısı");
        assert!(!s.ensure_model("m1").unwrap());
        assert!(s.ensure_model("m2").unwrap()); // other model: reset
        assert_eq!(s.stats().unwrap().files, 0);
        s.add_file("b.txt", 1.0, 1, "txt", &[("".into(), "x".into())], None).unwrap();
        s.remove_file("b.txt").unwrap();
        assert_eq!(s.stats().unwrap().chunks, 0);
    }
}
