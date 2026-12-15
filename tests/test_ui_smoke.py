import os

import pytest

pytest.importorskip("PySide6")
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")


def test_window_search(tmp_path, monkeypatch):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.setenv("SEEKR_MODEL_DIR", str(tmp_path / "yok"))
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError as e:  # Qt system libraries missing (headless CI)
        pytest.skip(str(e))

    from seekr.index.db import Store
    from seekr.index.indexer import index_paths
    (tmp_path / "n.txt").write_text("Çalışma planı ve bütçe raporu", encoding="utf-8")
    s = Store(tmp_path / "index.db")
    index_paths(s, None, [tmp_path])
    s.close()
    app = QApplication.instance() or QApplication([])
    from seekr.ui.app import MainWindow
    w = MainWindow()
    w.box.setText("calisma")
    w.run_search()
    assert w.results.count() == 1
    app.processEvents()


def test_language_switch(tmp_path, monkeypatch):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.setenv("SEEKR_MODEL_DIR", str(tmp_path / "yok"))
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError as e:
        pytest.skip(str(e))
    from seekr import i18n
    from seekr.config import load_setting
    app = QApplication.instance() or QApplication([])
    from seekr.ui.app import MainWindow
    w = MainWindow()
    try:
        w.change_language("tr")
        assert w.add_btn.text() == "Klasör ekle…" and "Türkçe karakter" in w.box.placeholderText()
        w.change_language("en")
        assert w.add_btn.text() == "Add folder…" and w.reindex_btn.text() == "Re-index"
        assert load_setting("lang") == "en"
    finally:
        i18n.set_lang("en")
        app.processEvents()


def test_model_button_visibility_and_failed_download(tmp_path, monkeypatch):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.setenv("SEEKR_MODEL_DIR", str(tmp_path / "none"))
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError as e:
        pytest.skip(str(e))
    app = QApplication.instance() or QApplication([])
    from seekr import i18n
    from seekr.ui import app as ui
    i18n.set_lang("en")
    w = ui.MainWindow()
    assert not w.model_btn.isHidden()          # model missing -> button is offered

    def boom(*a, **k):
        raise OSError("no network")
    monkeypatch.setattr(ui, "download_model", boom)
    msgs = []
    worker = ui.Worker([], need_model=True)
    worker.message.connect(msgs.append)
    worker.run()                               # must not raise; reports the failure
    assert any("download failed" in m and "no network" in m for m in msgs)
    app.processEvents()
