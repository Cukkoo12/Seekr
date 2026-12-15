import os

import pytest

pytest.importorskip("PySide6")
from PySide6.QtCore import Qt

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
    assert w.results.item(0).data(Qt.UserRole).endswith("n.txt")   # a real hit, not the empty-state hint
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


def _window(tmp_path, monkeypatch):
    monkeypatch.setenv("SEEKR_HOME", str(tmp_path))
    monkeypatch.setenv("SEEKR_MODEL_DIR", str(tmp_path / "none"))
    monkeypatch.setenv("SEEKR_LANG", "en")
    try:
        from PySide6.QtWidgets import QApplication
    except ImportError as e:
        pytest.skip(str(e))
    app = QApplication.instance() or QApplication([])
    from seekr import i18n
    i18n.set_lang("en")
    from seekr.ui import app as ui
    return app, ui


def test_empty_state_explains_what_to_do(tmp_path, monkeypatch):
    app, ui = _window(tmp_path, monkeypatch)
    w = ui.MainWindow()
    assert w.results.count() == 1 and "Add folder" in w.results.item(0).text()
    w.box.setText("anything")
    w.run_search()
    assert "Add a folder first" in w.statusBar().currentMessage()
    app.processEvents()


def test_first_run_welcome_adds_selected_folders(tmp_path, monkeypatch):
    app, ui = _window(tmp_path, monkeypatch)
    docs = tmp_path / "Docs"
    docs.mkdir()
    (docs / "a.txt").write_text("merhaba dünya", encoding="utf-8")
    monkeypatch.setattr(ui, "suggested_folders", lambda: [("Docs", str(docs), True), ("Pics", str(tmp_path), False)])
    started = []
    monkeypatch.setattr(ui.MainWindow, "reindex", lambda self: started.append(list(self.folders)))
    monkeypatch.setattr(ui.QDialog, "exec", lambda self: ui.QDialog.Accepted)
    from seekr.config import load_folders, load_setting
    w = ui.MainWindow()
    w.maybe_welcome()
    assert load_folders() == [str(docs)] and started == [[str(docs)]]
    assert load_setting("welcome_done") is True
    w.maybe_welcome()                      # only once
    assert len(started) == 1
    app.processEvents()


def test_welcome_skip_is_remembered(tmp_path, monkeypatch):
    app, ui = _window(tmp_path, monkeypatch)
    monkeypatch.setattr(ui.QDialog, "exec", lambda self: ui.QDialog.Rejected)
    from seekr.config import load_folders, load_setting
    w = ui.MainWindow()
    w.maybe_welcome()
    assert load_folders() == [] and load_setting("welcome_done") is True
    assert w.results.count() == 1          # still shows the hint
    app.processEvents()
