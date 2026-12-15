"""SQLite store: files, chunks, FTS5 and vectors."""
from __future__ import annotations

import sqlite3
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from ..textutil import fold, fts_query

SCHEMA = """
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
"""


@dataclass
class ChunkRow:
    chunk_id: int
    path: str
    location: str
    text: str


class Store:
    def __init__(self, path: str | Path = ":memory:"):
        self.con = sqlite3.connect(str(path))
        self.con.row_factory = sqlite3.Row
        self.con.execute("PRAGMA foreign_keys=ON")
        self.con.executescript(SCHEMA)
        self.con.execute("PRAGMA synchronous=NORMAL")  # safe with WAL, far fewer fsyncs
        self._matrix: tuple[np.ndarray, np.ndarray] | None = None

    def close(self) -> None:
        self.con.close()

    # --- files -------------------------------------------------------
    def file_state(self, path: str) -> tuple[float, int] | None:
        r = self.con.execute("SELECT mtime,size FROM files WHERE path=?", (path,)).fetchone()
        return (r["mtime"], r["size"]) if r else None

    def all_paths(self) -> list[str]:
        return [r["path"] for r in self.con.execute("SELECT path FROM files")]

    def all_file_states(self) -> dict[str, tuple[float, int]]:
        """path -> (mtime, size) for every indexed file, in a single query."""
        return {r["path"]: (r["mtime"], r["size"])
                for r in self.con.execute("SELECT path, mtime, size FROM files")}

    def _delete_file(self, path: str) -> None:
        r = self.con.execute("SELECT id FROM files WHERE path=?", (path,)).fetchone()
        if not r:
            return
        self.con.execute("DELETE FROM chunks_fts WHERE rowid IN "
                         "(SELECT id FROM chunks WHERE file_id=?)", (r["id"],))
        self.con.execute("DELETE FROM files WHERE id=?", (r["id"],))  # chunks+vectors: CASCADE
        self._matrix = None

    def remove_file(self, path: str) -> None:
        self._delete_file(path)
        self.con.commit()

    def add_file(self, path: str, mtime: float, size: int, kind: str,
                 chunks: list[tuple[str, str]], vectors: np.ndarray | None) -> None:
        """Add a file, replacing any previous version. chunks: [(location, text)]."""
        try:  # one transaction per file: delete old version + insert new one
            self._delete_file(path)
            fid = self.con.execute(
                "INSERT INTO files(path,mtime,size,kind) VALUES(?,?,?,?)",
                (path, mtime, size, kind)).lastrowid
            first = self.con.execute("SELECT COALESCE(MAX(id), 0) + 1 FROM chunks").fetchone()[0]
            ids = range(first, first + len(chunks))
            self.con.executemany(
                "INSERT INTO chunks(id,file_id,idx,location,text) VALUES(?,?,?,?,?)",
                [(cid, fid, i, loc, text) for i, (cid, (loc, text)) in enumerate(zip(ids, chunks))])
            self.con.executemany("INSERT INTO chunks_fts(rowid,body) VALUES(?,?)",
                                 [(cid, fold(text)) for cid, (_, text) in zip(ids, chunks)])
            if vectors is not None:
                vecs = np.ascontiguousarray(vectors, dtype=np.float32)
                self.con.executemany("INSERT INTO vectors(chunk_id,vec) VALUES(?,?)",
                                     [(cid, vecs[i].tobytes()) for i, cid in enumerate(ids)])
            self.con.commit()
        except Exception:
            self.con.rollback()
            raise
        self._matrix = None

    def stats(self) -> dict[str, int]:
        q = lambda s: self.con.execute(s).fetchone()[0]
        return {"files": q("SELECT COUNT(*) FROM files"), "chunks": q("SELECT COUNT(*) FROM chunks"),
                "vectors": q("SELECT COUNT(*) FROM vectors")}

    # --- search ----------------------------------------------------------
    def keyword(self, query: str, limit: int = 50) -> list[int]:
        """Chunk ids ranked by BM25."""
        q = fts_query(query)
        if not q:
            return []
        rows = self.con.execute(
            "SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ? ORDER BY bm25(chunks_fts) LIMIT ?",
            (q, limit)).fetchall()
        return [r[0] for r in rows]

    def _load_matrix(self) -> tuple[np.ndarray, np.ndarray]:
        if self._matrix is None:
            rows = self.con.execute("SELECT chunk_id, vec FROM vectors ORDER BY chunk_id").fetchall()
            if not rows:
                self._matrix = (np.zeros(0, dtype=np.int64), np.zeros((0, 0), dtype=np.float32))
            else:
                ids = np.fromiter((r[0] for r in rows), dtype=np.int64, count=len(rows))
                mat = np.frombuffer(b"".join(r[1] for r in rows), dtype=np.float32)
                self._matrix = (ids, mat.reshape(len(rows), -1))
        return self._matrix

    def semantic(self, qvec: np.ndarray, limit: int = 50) -> list[tuple[int, float]]:
        """(chunk id, score) by cosine similarity. Vectors are assumed L2-normalized."""
        ids, mat = self._load_matrix()
        if len(ids) == 0:
            return []
        scores = mat @ qvec.astype(np.float32)
        if limit < len(scores):  # partial selection is O(n) instead of a full O(n log n) sort
            top = np.argpartition(-scores, limit)[:limit]
            top = top[np.argsort(-scores[top])]
        else:
            top = np.argsort(-scores)
        return [(int(ids[i]), float(scores[i])) for i in top]

    def chunks(self, ids: list[int]) -> dict[int, ChunkRow]:
        if not ids:
            return {}
        marks = ",".join("?" * len(ids))
        rows = self.con.execute(
            f"SELECT c.id, f.path, c.location, c.text FROM chunks c JOIN files f ON f.id=c.file_id "
            f"WHERE c.id IN ({marks})", ids).fetchall()
        return {r["id"]: ChunkRow(r["id"], r["path"], r["location"], r["text"]) for r in rows}
