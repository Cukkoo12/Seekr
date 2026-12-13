"""Komut satırı arayüzü: bulucu index | search | model | stats"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import __version__
from .config import db_path
from .embed.e5 import E5Embedder, download_model, model_ready
from .index.db import Store
from .index.indexer import index_paths
from .search.hybrid import search


def get_embedder():
    if model_ready():
        return E5Embedder()
    return None


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(prog="bulucu", description="Yerel hibrit dosya içeriği arama")
    ap.add_argument("--version", action="version", version=__version__)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("index", help="klasör/dosyaları indeksle")
    p.add_argument("paths", nargs="+", type=Path)
    p = sub.add_parser("search", help="ara")
    p.add_argument("query")
    p.add_argument("-n", type=int, default=10)
    sub.add_parser("model", help="anlamsal arama modelini indir")
    sub.add_parser("stats", help="indeks istatistikleri")
    a = ap.parse_args(argv)

    if a.cmd == "model":
        def prog(name, done, total):
            print(f"\r{name}: {done >> 20} / {total >> 20} MB", end="", flush=True)
        download_model(progress=prog)
        print("\nModel hazır.")
        return 0

    store = Store(db_path())
    emb = get_embedder()
    if emb is None and a.cmd in ("index", "search"):
        print("Not: anlamsal model yok, yalnızca kelime araması. `bulucu model` ile indirin.",
              file=sys.stderr)
    if a.cmd == "index":
        r = index_paths(store, emb, [p.resolve() for p in a.paths],
                        progress=lambda f: print("→", f))
        print(f"Eklenen {r.added}, güncellenen {r.updated}, silinen {r.removed}, "
              f"atlanan {r.skipped}, hata {len(r.errors)}")
        for path, err in r.errors:
            print(f"  ! {path}: {err}", file=sys.stderr)
    elif a.cmd == "search":
        hits = search(store, emb, a.query, a.n)
        if not hits:
            print("Sonuç yok.")
        for i, h in enumerate(hits, 1):
            loc = f" [{h.location}]" if h.location else ""
            print(f"{i}. {h.path}{loc}  ({h.via})\n   {h.snippet}")
    elif a.cmd == "stats":
        print(store.stats())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
