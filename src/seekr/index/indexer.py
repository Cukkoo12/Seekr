"""Walk folders and index changed files incrementally."""
from __future__ import annotations

import os
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

from ..embed.base import Embedder
from ..extract import extract, supported
from ..textutil import chunk_text
from .db import Store

SKIP_DIRS = {".git", "node_modules", "__pycache__", "$RECYCLE.BIN", "System Volume Information",
             "AppData", ".venv", "venv"}
MAX_BYTES = 200 * 1024 * 1024


@dataclass
class Report:
    added: int = 0
    updated: int = 0
    removed: int = 0
    skipped: int = 0
    errors: list[tuple[str, str]] = field(default_factory=list)
    rebuilt: bool = False  # the index was reset because the embedding model changed


def iter_files(roots: list[Path]):
    for root in roots:
        if root.is_file():
            if supported(root):
                yield root
            continue
        for dp, dn, fn in os.walk(root):
            dn[:] = [d for d in dn if d not in SKIP_DIRS and not d.startswith(".")]
            for f in fn:
                p = Path(dp) / f
                if supported(p) and not f.startswith(("~$", ".")):
                    yield p


def index_file(store: Store, embedder: Embedder | None, path: Path) -> bool:
    """Index a single file. Returns False if no text could be extracted."""
    st = path.stat()
    chunks: list[tuple[str, str]] = []
    for loc, text in extract(path):
        chunks += [(loc, c.text) for c in chunk_text(text, loc)]
    if not chunks:
        store.remove_file(str(path))
        return False
    vecs = embedder.embed_passages([t for _, t in chunks]) if embedder else None
    store.add_file(str(path), st.st_mtime, st.st_size, path.suffix.lower().lstrip("."), chunks, vecs)
    return True


def index_paths(store: Store, embedder: Embedder | None, roots: list[Path],
                progress: Callable[[str], None] | None = None, prune: bool = True) -> Report:
    rep = Report()
    if embedder is not None:
        rep.rebuilt = store.ensure_model(embedder.model_id)
    seen: set[str] = set()
    known = store.all_file_states()  # one query instead of one per file
    for p in iter_files(roots):
        key = str(p)
        seen.add(key)
        try:
            st = p.stat()
            if st.st_size > MAX_BYTES:
                rep.skipped += 1
                continue
            old = known.get(key)
            if old and abs(old[0] - st.st_mtime) < 1e-6 and old[1] == st.st_size:
                rep.skipped += 1
                continue
            if progress:
                progress(key)
            if index_file(store, embedder, p):
                rep.updated += bool(old)
                rep.added += not old
        except Exception as e:  # noqa: BLE001 - a corrupt/encrypted file must not abort the whole scan
            rep.errors.append((key, f"{type(e).__name__}: {e}"))
    if prune:
        roots_s = [str(r) for r in roots]
        prefixes = tuple(r.rstrip("\\/") + os.sep for r in roots_s)  # "C:\\a" must not match "C:\\ab"
        for key in known:
            if key not in seen and (key in roots_s or key.startswith(prefixes)):
                store.remove_file(key)
                rep.removed += 1
    return rep
