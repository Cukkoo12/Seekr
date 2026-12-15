"""Fuse keyword (BM25) and semantic (cosine) rankings with Reciprocal Rank Fusion."""
from __future__ import annotations

import re
from dataclasses import dataclass

from ..embed.base import Embedder
from ..index.db import Store
from ..textutil import fold, tokens, words_with_tokens

RRF_K = 60


@dataclass
class Hit:
    path: str
    location: str
    snippet: str
    score: float
    via: str  # "keyword", "semantic" or "keyword+semantic" (localize with i18n.format_via)


def snippet(text: str, query: str, width: int = 220) -> str:
    """Return a short excerpt around the first query-word match."""
    qt = set(tokens(query))
    words, word_tokens = words_with_tokens(text)
    pos = next((i for i, wt in enumerate(word_tokens) if qt.intersection(wt)), 0)
    start = max(0, pos - 12)
    out = " ".join(words[start:start + 40])
    return (out[:width] + "…") if len(out) > width else out


def highlight_spans(text: str, query: str) -> list[tuple[int, int]]:
    """(start, end) spans in the original text that match the query words."""
    qt = tokens(query)
    spans = []
    for m in re.finditer(r"\w+", text, re.UNICODE):
        f = fold(m.group())
        if any(f.startswith(q) for q in qt if len(q) >= 2) or f in qt:
            spans.append((m.start(), m.end()))
    return spans


def search(store: Store, embedder: Embedder | None, query: str, limit: int = 10,
           pool: int = 50) -> list[Hit]:
    kw = store.keyword(query, pool)
    sem: list[int] = []
    if embedder is not None:
        sem = [cid for cid, _ in store.semantic(embedder.embed_query(query), pool)]
    scores: dict[int, float] = {}
    src: dict[int, set[str]] = {}
    for name, ranking in (("keyword", kw), ("semantic", sem)):
        for rank, cid in enumerate(ranking):
            scores[cid] = scores.get(cid, 0.0) + 1.0 / (RRF_K + rank + 1)
            src.setdefault(cid, set()).add(name)
    top = sorted(scores, key=scores.get, reverse=True)
    rows = store.chunks(top)
    hits: list[Hit] = []
    seen_files: dict[str, int] = {}
    for cid in top:
        r = rows[cid]
        # show at most 2 chunks per file
        if seen_files.get(r.path, 0) >= 2:
            continue
        seen_files[r.path] = seen_files.get(r.path, 0) + 1
        hits.append(Hit(r.path, r.location, snippet(r.text, query), scores[cid],
                        "+".join(n for n in ("keyword", "semantic") if n in src[cid])))
        if len(hits) >= limit:
            break
    return hits
