"""PySide6 desktop interface."""
from __future__ import annotations

import html
import os
import sys
from pathlib import Path

from PySide6.QtCore import QObject, Qt, QThread, QTimer, QUrl, Signal
from PySide6.QtGui import QDesktopServices
from PySide6.QtWidgets import (
    QApplication,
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
from ..config import db_path, load_folders, save_folders
from ..embed.e5 import E5Embedder, download_model, model_ready
from ..index.db import Store
from ..index.indexer import index_paths
from ..search.hybrid import Hit, highlight_spans, search


class Worker(QObject):
    """Runs heavy work (indexing, model download) without freezing the UI."""
    message = Signal(str)
    finished = Signal()

    def __init__(self, folders: list[str], need_model: bool):
        super().__init__()
        self.folders, self.need_model = folders, need_model

    def run(self):
        try:
            if self.need_model and not model_ready():
                self.message.emit("Anlamsal model indiriliyor (~120 MB, yalnızca bir kez)…")
                download_model(progress=lambda n, d, t: self.message.emit(
                    f"Model indiriliyor: {n} {d >> 20}/{t >> 20} MB"))
            emb = E5Embedder() if model_ready() else None
            store = Store(db_path())
            rep = index_paths(store, emb, [Path(f) for f in self.folders],
                              progress=lambda f: self.message.emit(f"İndeksleniyor: {Path(f).name}"))
            store.close()
            self.message.emit(f"Bitti — eklenen {rep.added}, güncellenen {rep.updated}, "
                              f"silinen {rep.removed}, hata {len(rep.errors)}")
        except Exception as e:  # noqa: BLE001 - surface any error to the user
            self.message.emit(f"Hata: {e}")
        self.finished.emit()


def render_hit(h: Hit, query: str) -> str:
    text = h.snippet
    out, last = [], 0
    for s, e in highlight_spans(text, query):
        out += [html.escape(text[last:s]), "<b style='background:#ffe38a'>",
                html.escape(text[s:e]), "</b>"]
        last = e
    out.append(html.escape(text[last:]))
    loc = f" · {html.escape(h.location)}" if h.location else ""
    return (f"<div><b>{html.escape(Path(h.path).name)}</b>{loc} "
            f"<span style='color:#888'>({h.via})</span><br>"
            f"<span style='color:#666;font-size:11px'>{html.escape(h.path)}</span><br>"
            f"{''.join(out)}</div>")


class MainWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle(f"Seekr {__version__}")
        self.resize(900, 640)
        self.store = Store(db_path())
        self.embedder = E5Embedder() if model_ready() else None
        self.folders = load_folders()
        self.thread_: QThread | None = None

        self.box = QLineEdit(placeholderText="Dosyaların içinde ara… (Türkçe karakter şart değil)")
        self.box.setStyleSheet("font-size:18px;padding:8px")
        self.results = QListWidget()
        self.results.setWordWrap(True)
        self.results.itemActivated.connect(self.open_item)
        self.folder_label = QLabel()
        add = QPushButton("Klasör ekle…")
        add.clicked.connect(self.add_folder)
        self.reindex_btn = QPushButton("Yeniden indeksle")
        self.reindex_btn.clicked.connect(self.reindex)
        bar = QHBoxLayout()
        bar.addWidget(self.folder_label, 1)
        bar.addWidget(add)
        bar.addWidget(self.reindex_btn)
        lay = QVBoxLayout()
        lay.addWidget(self.box)
        lay.addWidget(self.results, 1)
        lay.addLayout(bar)
        w = QWidget()
        w.setLayout(lay)
        self.setCentralWidget(w)
        self.setStatusBar(QStatusBar())

        self.timer = QTimer(singleShot=True, interval=250)  # yazarken bekle (debounce)
        self.timer.timeout.connect(self.run_search)
        self.box.textChanged.connect(lambda _: self.timer.start())
        self.refresh_labels()

    def refresh_labels(self):
        s = self.store.stats()
        mode = "kelime + anlam" if self.embedder else "yalnızca kelime (model indirilmedi)"
        self.folder_label.setText(f"{len(self.folders)} klasör · {s['files']} dosya · "
                                  f"{s['chunks']} parça · mod: {mode}")

    def run_search(self):
        q = self.box.text().strip()
        self.results.clear()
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
        self.statusBar().showMessage(f"{len(hits)} sonuç")

    def open_item(self, item: QListWidgetItem):
        QDesktopServices.openUrl(QUrl.fromLocalFile(item.data(Qt.UserRole)))

    def add_folder(self):
        d = QFileDialog.getExistingDirectory(self, "İndekslenecek klasör")
        if d and d not in self.folders:
            self.folders.append(os.path.normpath(d))
            save_folders(self.folders)
            self.reindex()

    def reindex(self):
        if self.thread_ or not self.folders:
            return
        self.reindex_btn.setEnabled(False)
        self.thread_ = QThread()
        self.worker = Worker(self.folders, need_model=True)
        self.worker.moveToThread(self.thread_)
        self.thread_.started.connect(self.worker.run)
        self.worker.message.connect(self.statusBar().showMessage)
        self.worker.finished.connect(self.thread_.quit)
        self.thread_.finished.connect(self.done_indexing)
        self.thread_.start()

    def done_indexing(self):
        self.thread_ = None
        self.reindex_btn.setEnabled(True)
        self.store.close()
        self.store = Store(db_path())
        self.embedder = E5Embedder() if model_ready() else None
        self.refresh_labels()


def main() -> int:
    app = QApplication(sys.argv)
    app.setApplicationName("Seekr")
    win = MainWindow()
    win.show()
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
