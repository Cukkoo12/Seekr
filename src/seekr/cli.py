"""Command-line interface: seekr index | search | model | stats"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import __version__
from .config import db_path
from .embed.e5 import E5Embedder, download_model, model_ready
from .i18n import LANGS, format_location, format_via, set_lang, t
from .index.db import Store
from .index.indexer import index_paths
from .search.hybrid import search


def get_embedder():
    if model_ready():
        return E5Embedder()
    return None


def _apply_lang(argv: list[str]) -> None:
    """Pick the language before argparse builds its (localized) help texts."""
    for i, arg in enumerate(argv):
        if arg == "--lang" and i + 1 < len(argv):
            set_lang(argv[i + 1])
        elif arg.startswith("--lang="):
            set_lang(arg.split("=", 1)[1])


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    argv = sys.argv[1:] if argv is None else argv
    _apply_lang(argv)
    ap = argparse.ArgumentParser(prog="seekr", description=t("cli.description"))
    ap.add_argument("--version", action="version", version=__version__)
    ap.add_argument("--lang", choices=LANGS, help=t("cli.help.lang"))
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("index", help=t("cli.help.index"))
    p.add_argument("paths", nargs="+", type=Path)
    p = sub.add_parser("search", help=t("cli.help.search"))
    p.add_argument("query")
    p.add_argument("-n", type=int, default=10, help=t("cli.help.limit"))
    sub.add_parser("model", help=t("cli.help.model"))
    sub.add_parser("stats", help=t("cli.help.stats"))
    a = ap.parse_args(argv)

    if a.cmd == "model":
        def prog(name, done, total):
            print(f"\r{name}: {done >> 20} / {total >> 20} MB", end="", flush=True)
        download_model(progress=prog)
        print("\n" + t("cli.model_ready"))
        return 0

    store = Store(db_path())
    emb = get_embedder()
    if emb is None and a.cmd in ("index", "search"):
        print(t("cli.no_model"), file=sys.stderr)
    if a.cmd == "index":
        r = index_paths(store, emb, [p.resolve() for p in a.paths],
                        progress=lambda f: print("→", f))
        print(t("cli.index_report", added=r.added, updated=r.updated, removed=r.removed,
                skipped=r.skipped, errors=len(r.errors)))
        for path, err in r.errors:
            print(f"  ! {path}: {err}", file=sys.stderr)
    elif a.cmd == "search":
        hits = search(store, emb, a.query, a.n)
        if not hits:
            print(t("cli.no_results"))
        for i, h in enumerate(hits, 1):
            loc = f" [{format_location(h.location)}]" if h.location else ""
            print(f"{i}. {h.path}{loc}  ({format_via(h.via)})\n   {h.snippet}")
    elif a.cmd == "stats":
        print(t("cli.stats", **store.stats()))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
