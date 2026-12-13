import os

import pytest

pytest.importorskip("PySide6")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")


def test_window_search(tmp_path, monkeypatch):
    monkeypatch.setenv("BULUCU_HOME", str(tmp_path))
    monkeypatch.setenv("BULUCU_MODEL_DIR", str(tmp_path / "yok"))
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError as e:  # Qt'nin sistem kütüphaneleri yoksa (başsız CI)
        pytest.skip(str(e))

    from bulucu.index.db import Store
    from bulucu.index.indexer import index_paths
    (tmp_path / "n.txt").write_text("Çalışma planı ve bütçe raporu", encoding="utf-8")
    s = Store(tmp_path / "index.db")
    index_paths(s, None, [tmp_path])
    s.close()
    app = QApplication.instance() or QApplication([])
    from bulucu.ui.app import MainWindow
    w = MainWindow()
    w.box.setText("calisma")
    w.run_search()
    assert w.results.count() == 1
    app.processEvents()
