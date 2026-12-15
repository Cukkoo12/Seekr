import os

from seekr.embed.base import HashEmbedder
from seekr.index.db import Store
from seekr.index.indexer import index_paths
from seekr.search.hybrid import search


def test_incremental(tmp_path):
    (tmp_path / "a.txt").write_text("Merhaba dünya, bütçe raporu", encoding="utf-8")
    (tmp_path / "b.txt").write_text("Başka bir belge", encoding="utf-8")
    (tmp_path / "bad.pdf").write_bytes(b"not a pdf")
    (tmp_path / "x.exe").write_bytes(b"zz")
    s, e = Store(), HashEmbedder()
    r = index_paths(s, e, [tmp_path])
    assert (r.added, r.updated, r.removed) == (2, 0, 0) and len(r.errors) == 1
    r = index_paths(s, e, [tmp_path])
    assert r.added == 0 and r.skipped >= 2                      # unchanged files are skipped
    p = tmp_path / "a.txt"
    p.write_text("tamamen yeni metin kaplumbağa", encoding="utf-8")
    os.utime(p, (p.stat().st_atime, p.stat().st_mtime + 5))
    assert index_paths(s, e, [tmp_path]).updated == 1
    assert search(s, None, "kaplumbağa")[0].path == str(p)
    (tmp_path / "b.txt").unlink()
    assert index_paths(s, e, [tmp_path]).removed == 1


def test_prune_does_not_touch_sibling_folders(tmp_path):
    a, ab = tmp_path / "a", tmp_path / "ab"
    a.mkdir()
    ab.mkdir()
    (a / "x.txt").write_text("alpha", encoding="utf-8")
    (ab / "y.txt").write_text("beta", encoding="utf-8")
    s = Store()
    index_paths(s, None, [a, ab])
    r = index_paths(s, None, [a])           # re-scanning only "a" must keep "ab" files
    assert r.removed == 0 and s.stats()["files"] == 2
