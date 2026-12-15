
from seekr.embed.base import HashEmbedder
from seekr.index.db import Store
from seekr.search.hybrid import search


def make():
    s, e = Store(), HashEmbedder()
    docs = {
        "a.txt": "Proje bütçe raporu için sunum ve toplantı notları hazırlayın.",
        "b.txt": "İstanbul'da hava bugün güneşli, deniz kıyısında yürüyüş yapıldı.",
        "c.txt": "Çalışma saatleri hafta içi dokuzdan beşe kadardır.",
    }
    for p, t in docs.items():
        s.add_file(p, 1.0, len(t), "txt", [("", t)], e.embed_passages([t]))
    return s, e


def test_keyword_turkish_folding():
    s, _ = make()
    assert search(s, None, "CALISMA")[0].path == "c.txt"      # ASCII spelling
    assert search(s, None, "çalışma")[0].path == "c.txt"
    assert search(s, None, "ISTANBUL")[0].path == "b.txt"     # İ/I folding


def test_prefix_matches_suffixes():
    s, _ = make()
    assert search(s, None, "rapor")[0].path == "a.txt"


def test_hybrid_and_remove():
    s, e = make()
    hits = search(s, e, "bütçe sunum")
    assert hits[0].path == "a.txt" and "keyword" in hits[0].via
    s.remove_file("a.txt")
    assert all(h.path != "a.txt" for h in search(s, e, "bütçe sunum"))
    assert s.stats()["files"] == 2 and s.stats()["vectors"] == 2


def test_reindex_replaces():
    s, e = make()
    t = "tamamen yeni içerik zebra"
    s.add_file("a.txt", 2.0, 1, "txt", [("", t)], e.embed_passages([t]))
    assert search(s, None, "zebra")[0].path == "a.txt"
    assert not search(s, None, "sunum")


def test_warm_preloads_matrix_and_is_invalidated(tmp_path):
    e = HashEmbedder()
    s = Store(tmp_path / "w.db")
    t = "alpha beta gamma"
    s.add_file("a.txt", 1.0, 1, "txt", [("", t)], e.embed_passages([t]))
    s.warm()                                   # own connection, no UI/thread assumptions
    assert s._matrix is not None and len(s._matrix[0]) == 1
    t2 = "delta epsilon"
    s.add_file("b.txt", 1.0, 1, "txt", [("", t2)], e.embed_passages([t2]))
    assert s._matrix is None                   # new data invalidates the cache
    assert {h.path for h in search(s, e, "alpha delta")} == {"a.txt", "b.txt"}
