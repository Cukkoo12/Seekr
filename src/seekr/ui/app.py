"""PySide6 desktop interface."""
from __future__ import annotations

import html
import os
import sys
import threading
from pathlib import Path

from PySide6.QtCore import QObject, QStandardPaths, Qt, QThread, QTimer, QUrl, Signal
from PySide6.QtGui import QActionGroup, QDesktopServices, QIcon
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QDialog,
    QDialogButtonBox,
    QFileDialog,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QListWidget,
    QListWidgetItem,
    QMainWindow,
    QPushButton,
    QStatusBar,
    QVBoxLayout,
    QWidget,
)

from .. import __version__
from ..config import db_path, load_folders, load_setting, save_folders, save_settings
from ..embed.e5 import E5Embedder, download_model, model_ready
from ..i18n import LANG_NAMES, LANGS, format_location, format_via, get_lang, set_lang, t
from ..index.db import Store
from ..index.indexer import index_paths
from ..search.hybrid import Hit, highlight_spans, search

ICON_PATH = Path(__file__).parent / "assets" / "icon.png"

# (i18n key, Qt location, checked by default)
SUGGESTED = (
    ("ui.folder.documents", QStandardPaths.DocumentsLocation, True),
    ("ui.folder.desktop", QStandardPaths.DesktopLocation, True),
    ("ui.folder.downloads", QStandardPaths.DownloadLocation, True),
    ("ui.folder.pictures", QStandardPaths.PicturesLocation, False),
)


def suggested_folders() -> list[tuple[str, str, bool]]:
    """(label, path, checked) for the usual folders that exist on this machine."""
    out, seen = [], set()
    for key, loc, checked in SUGGESTED:
        path = QStandardPaths.writableLocation(loc)
        if path and os.path.isdir(path) and os.path.normpath(path) not in seen:
            seen.add(os.path.normpath(path))
            out.append((t(key), os.path.normpath(path), checked))
    return out


class WelcomeDialog(QDialog):
    """First run: pick the folders to search so the app works right away."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle(t("ui.welcome.title"))
        self.setMinimumWidth(520)
        lay = QVBoxLayout(self)
        intro = QLabel(t("ui.welcome.text"))
        intro.setWordWrap(True)
        lay.addWidget(intro)
        self.boxes: list[tuple[QCheckBox, str]] = []
        for label, path, checked in suggested_folders():
            self.add_option(f"{label}  —  {path}", path, checked)
        other = QPushButton(t("ui.welcome.other"))
        other.clicked.connect(self.pick_other)
        lay.addWidget(other, 0, Qt.AlignLeft)
        buttons = QDialogButtonBox()
        start = buttons.addButton(t("ui.welcome.start"), QDialogButtonBox.AcceptRole)
        start.setDefault(True)
        buttons.addButton(t("ui.welcome.skip"), QDialogButtonBox.RejectRole)
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        lay.addWidget(buttons)

    def add_option(self, text: str, path: str, checked: bool):
        box = QCheckBox(text)
        box.setChecked(checked)
        self.layout().insertWidget(1 + len(self.boxes), box)
        self.boxes.append((box, path))

    def pick_other(self):
        d = QFileDialog.getExistingDirectory(self, t("ui.pick_folder"))
        if d:
            d = os.path.normpath(d)
            if d not in [p for _, p in self.boxes]:
                self.add_option(d, d, True)

    def selected(self) -> list[str]:
        return [p for box, p in self.boxes if box.isChecked()]


class Bridge(QObject):
    """Lets a plain background thread hand its result to the UI thread."""
    warmed = Signal(object)


class Worker(QObject):
    """Runs heavy work (indexing, model download) without freezing the UI."""
    message = Signal(str)
    finished = Signal()

    def __init__(self, folders: list[str], need_model: bool):
        super().__init__()
        self.folders, self.need_model = folders, need_model

    def run(self):
        try:
            download_failed = False
            if self.need_model and not model_ready():
                self.message.emit(t("ui.model_download"))
                try:
                    download_model(progress=lambda name, done, total: self.message.emit(
                        t("ui.model_progress", name=name, done=done >> 20, total=total >> 20)))
                except Exception as e:  # noqa: BLE001 - keep going with keyword-only search
                    download_failed = True
                    self.message.emit(t("ui.model_failed", err=e))
            if self.folders:
                emb = E5Embedder() if model_ready() else None
                store = Store(db_path())
                rep = index_paths(store, emb, [Path(f) for f in self.folders],
                                  progress=lambda f: self.message.emit(
                                      t("ui.indexing", name=Path(f).name)))
                store.close()
                if not download_failed:  # do not hide the download error behind the summary
                    self.message.emit(t("ui.done", added=rep.added, updated=rep.updated,
                                        removed=rep.removed, errors=len(rep.errors)))
            elif model_ready():
                self.message.emit(t("ui.model_ready"))
        except Exception as e:  # noqa: BLE001 - surface any error to the user
            self.message.emit(t("ui.error", err=e))
        self.finished.emit()


def render_hit(h: Hit, query: str) -> str:
    text = h.snippet
    out, last = [], 0
    for s, e in highlight_spans(text, query):
        out += [html.escape(text[last:s]), "<b style='background:#ffe38a'>",
                html.escape(text[s:e]), "</b>"]
        last = e
    out.append(html.escape(text[last:]))
    loc = f" · {html.escape(format_location(h.location))}" if h.location else ""
    return (f"<div><b>{html.escape(Path(h.path).name)}</b>{loc} "
            f"<span style='color:#888'>({html.escape(format_via(h.via))})</span><br>"
            f"<span style='color:#666;font-size:11px'>{html.escape(h.path)}</span><br>"
            f"{''.join(out)}</div>")


class MainWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle(f"Seekr {__version__}")
        if ICON_PATH.exists():
            self.setWindowIcon(QIcon(str(ICON_PATH)))
        self.resize(900, 640)
        self.store = Store(db_path())
        self.embedder: E5Embedder | None = None  # loaded in the background, see start_warmup()
        self.bridge = Bridge()
        self.bridge.warmed.connect(self.on_warmed)
        self.folders = load_folders()
        self.thread_: QThread | None = None

        self.box = QLineEdit()
        self.box.setStyleSheet("font-size:18px;padding:8px")
        self.results = QListWidget()
        self.results.setWordWrap(True)
        self.results.itemActivated.connect(self.open_item)
        self.folder_label = QLabel()
        self.add_btn = QPushButton()
        self.add_btn.clicked.connect(self.add_folder)
        self.reindex_btn = QPushButton()
        self.reindex_btn.clicked.connect(self.reindex)
        self.model_btn = QPushButton()
        self.model_btn.clicked.connect(self.fetch_model)
        bar = QHBoxLayout()
        bar.addWidget(self.folder_label, 1)
        bar.addWidget(self.model_btn)
        bar.addWidget(self.add_btn)
        bar.addWidget(self.reindex_btn)
        lay = QVBoxLayout()
        lay.addWidget(self.box)
        lay.addWidget(self.results, 1)
        lay.addLayout(bar)
        w = QWidget()
        w.setLayout(lay)
        self.setCentralWidget(w)
        self.setStatusBar(QStatusBar())
        self.lang_menu = self.menuBar().addMenu("")
        group = QActionGroup(self)
        self.lang_actions = {}
        for code in LANGS:
            act = self.lang_menu.addAction(LANG_NAMES[code])
            act.setCheckable(True)
            act.setChecked(code == get_lang())
            act.triggered.connect(lambda _=False, c=code: self.change_language(c))
            group.addAction(act)
            self.lang_actions[code] = act

        self.timer = QTimer(singleShot=True, interval=100)  # debounce while typing
        self.timer.timeout.connect(self.run_search)
        self.box.textChanged.connect(lambda _: self.timer.start())
        self.retranslate()
        self.start_warmup()

    def start_warmup(self):
        """Load the ONNX model and the vector matrix off the UI thread, so the window opens
        instantly and the first search is as fast as the following ones."""
        store, had_embedder = self.store, self.embedder is not None

        def run():
            emb = None
            try:
                if not had_embedder and model_ready():
                    emb = E5Embedder()
                    emb.embed_query("warm up")  # first ONNX run is slower: pay it here
                store.warm()
            except Exception:  # noqa: BLE001 - warm-up is best effort; search works without it
                emb = None
            try:
                self.bridge.warmed.emit(emb)
            except RuntimeError:  # window already closed
                pass

        threading.Thread(target=run, daemon=True).start()

    def on_warmed(self, emb):
        if emb is not None:
            self.embedder = emb
            self.refresh_labels()
            if self.box.text().strip():
                self.run_search()  # re-run now that semantic search is available

    def change_language(self, code: str):
        set_lang(code)
        save_settings(lang=code)
        self.retranslate()
        if self.box.text().strip():
            self.run_search()  # re-render results in the new language

    def retranslate(self):
        if self.index_is_empty():
            self.results.clear()
            self.show_empty_hint()
        self.box.setPlaceholderText(t("ui.placeholder"))
        self.add_btn.setText(t("ui.add_folder"))
        self.reindex_btn.setText(t("ui.reindex"))
        self.model_btn.setText(t("ui.download_model"))
        self.model_btn.setToolTip(t("ui.model_missing_tip"))
        self.lang_menu.setTitle(t("ui.language"))
        self.refresh_labels()

    def refresh_labels(self):
        s = self.store.stats()
        mode = t("ui.mode.hybrid") if self.embedder else t("ui.mode.keyword")
        self.model_btn.setVisible(self.embedder is None and not model_ready())
        self.folder_label.setText(t("ui.summary", folders=len(self.folders), files=s["files"],
                                    chunks=s["chunks"], mode=mode))

    def index_is_empty(self) -> bool:
        return not self.folders and self.store.stats()["files"] == 0

    def show_empty_hint(self):
        """With no folders the app cannot find anything: say what to do instead of staying blank."""
        it = QListWidgetItem(t("ui.no_folders_hint"))
        it.setFlags(Qt.ItemIsEnabled)  # readable (not greyed out), but not selectable
        font = it.font()
        font.setPointSize(font.pointSize() + 2)
        it.setFont(font)
        self.results.addItem(it)

    def maybe_welcome(self):
        """On the very first run offer the usual folders so searching works immediately."""
        if self.folders or load_setting("welcome_done"):
            return
        dlg = WelcomeDialog(self)
        accepted = dlg.exec() == QDialog.Accepted
        save_settings(welcome_done=True)
        chosen = dlg.selected() if accepted else []
        if chosen:
            self.folders = [*self.folders, *[f for f in chosen if f not in self.folders]]
            save_folders(self.folders)
            self.reindex()
        else:
            self.run_search()

    def run_search(self):
        q = self.box.text().strip()
        self.results.clear()
        if self.index_is_empty():
            self.show_empty_hint()
            if q:
                self.statusBar().showMessage(t("ui.no_folders_status"))
            return
        if not q:
            return
        hits = search(self.store, self.embedder, q, 30)
        for h in hits:
            it = QListWidgetItem()
            it.setData(Qt.UserRole, h.path)
            label = QLabel(render_hit(h, q))
            label.setWordWrap(True)
            label.setTextFormat(Qt.RichText)
            it.setSizeHint(label.sizeHint().expandedTo(self.results.viewport().size().boundedTo(
                label.sizeHint())))
            self.results.addItem(it)
            self.results.setItemWidget(it, label)
        self.statusBar().showMessage(t("ui.results", n=len(hits)))

    def open_item(self, item: QListWidgetItem):
        path = item.data(Qt.UserRole)
        if path:  # the empty-state hint carries no path
            QDesktopServices.openUrl(QUrl.fromLocalFile(path))

    def add_folder(self):
        d = QFileDialog.getExistingDirectory(self, t("ui.pick_folder"))
        if d and d not in self.folders:
            self.folders.append(os.path.normpath(d))
            save_folders(self.folders)
            self.reindex()

    def reindex(self):
        if self.folders:
            self.run_worker(self.folders)

    def fetch_model(self):
        """Download the semantic model without indexing anything."""
        self.run_worker([])

    def run_worker(self, folders: list[str]):
        if self.thread_:
            return
        self.reindex_btn.setEnabled(False)
        self.model_btn.setEnabled(False)
        self.thread_ = QThread()
        self.worker = Worker(folders, need_model=True)
        self.worker.moveToThread(self.thread_)
        self.thread_.started.connect(self.worker.run)
        self.worker.message.connect(self.statusBar().showMessage)
        self.worker.finished.connect(self.thread_.quit)
        self.thread_.finished.connect(self.done_indexing)
        self.thread_.start()

    def done_indexing(self):
        self.thread_ = None
        self.reindex_btn.setEnabled(True)
        self.model_btn.setEnabled(True)
        self.store.close()
        self.store = Store(db_path())
        self.refresh_labels()
        self.start_warmup()  # reload the matrix (and the model, if it was just downloaded)


def main() -> int:
    app = QApplication(sys.argv)
    app.setApplicationName("Seekr")
    if sys.platform == "win32":  # own taskbar identity so the Seekr icon is shown, not Python's
        import contextlib
        import ctypes

        with contextlib.suppress(Exception):
            ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Cukkoo12.Seekr")
    if ICON_PATH.exists():
        app.setWindowIcon(QIcon(str(ICON_PATH)))
    win = MainWindow()
    win.show()
    QTimer.singleShot(0, win.maybe_welcome)
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
