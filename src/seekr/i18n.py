"""Tiny English/Turkish localization for the CLI and the GUI.

Language selection order: explicit ``set_lang()`` / ``--lang`` > ``SEEKR_LANG`` env var >
saved setting > system locale > English.
"""
from __future__ import annotations

import contextlib
import locale
import os
import re

LANGS = ("en", "tr")
LANG_NAMES = {"en": "English", "tr": "Türkçe"}

STRINGS: dict[str, dict[str, str]] = {
    "en": {
        # --- CLI
        "cli.description": "Local hybrid search over file contents",
        "cli.help.lang": "interface language (default: auto-detect)",
        "cli.help.index": "index folders/files",
        "cli.help.search": "search",
        "cli.help.model": "download the semantic search model",
        "cli.help.stats": "index statistics",
        "cli.help.limit": "maximum number of results",
        "cli.model_ready": "Model ready.",
        "cli.no_model": "Note: no semantic model, keyword search only. Download it with `seekr model`.",
        "cli.index_report": "Added {added}, updated {updated}, removed {removed}, "
                            "skipped {skipped}, errors {errors}",
        "cli.no_results": "No results.",
        "cli.stats": "Files: {files} · chunks: {chunks} · vectors: {vectors}",
        # --- search sources
        "via.keyword": "keyword",
        "via.semantic": "semantic",
        # --- locations
        "loc.page": "p. {n}",
        "loc.ocr": "OCR",
        # --- GUI
        "ui.placeholder": "Search inside your files… (Turkish characters optional)",
        "ui.add_folder": "Add folder…",
        "ui.reindex": "Re-index",
        "ui.pick_folder": "Folder to index",
        "ui.language": "Language",
        "ui.mode.hybrid": "keyword + semantic",
        "ui.mode.keyword": "keyword only (model not downloaded)",
        "ui.summary": "{folders} folders · {files} files · {chunks} chunks · mode: {mode}",
        "ui.results": "{n} results",
        "ui.download_model": "Download model",
        "ui.model_missing_tip": "Semantic search needs a one-time ~60 MB model download.",
        "ui.model_ready": "Semantic model ready.",
        "ui.model_failed": "Model download failed ({err}). Keyword search still works; "
                           "check your internet connection and try again.",
        "ui.model_download": "Downloading the semantic model (~60 MB, one time only)…",
        "ui.model_progress": "Downloading model: {name} {done}/{total} MB",
        "ui.indexing": "Indexing: {name}",
        "ui.done": "Done — added {added}, updated {updated}, removed {removed}, errors {errors}",
        "ui.error": "Error: {err}",
        "ui.welcome.title": "Welcome to Seekr",
        "ui.welcome.text": "Choose the folders Seekr should search inside. "
                           "Indexing runs in the background and you can add more folders later.",
        "ui.welcome.other": "Other folder…",
        "ui.welcome.start": "Start",
        "ui.welcome.skip": "Skip",
        "ui.folder.documents": "Documents",
        "ui.folder.desktop": "Desktop",
        "ui.folder.downloads": "Downloads",
        "ui.folder.pictures": "Pictures (scanned with OCR, slower)",
        "ui.no_folders_hint": "No folders yet. Click \"Add folder…\" below to choose what Seekr should search.",
        "ui.no_folders_status": "Add a folder first: nothing is indexed yet.",
    },
    "tr": {
        # --- CLI
        "cli.description": "Yerel hibrit dosya içeriği arama",
        "cli.help.lang": "arayüz dili (varsayılan: otomatik)",
        "cli.help.index": "klasör/dosyaları indeksle",
        "cli.help.search": "ara",
        "cli.help.model": "anlamsal arama modelini indir",
        "cli.help.stats": "indeks istatistikleri",
        "cli.help.limit": "en fazla sonuç sayısı",
        "cli.model_ready": "Model hazır.",
        "cli.no_model": "Not: anlamsal model yok, yalnızca kelime araması. `seekr model` ile indirin.",
        "cli.index_report": "Eklenen {added}, güncellenen {updated}, silinen {removed}, "
                            "atlanan {skipped}, hata {errors}",
        "cli.no_results": "Sonuç yok.",
        "cli.stats": "Dosya: {files} · parça: {chunks} · vektör: {vectors}",
        # --- search sources
        "via.keyword": "kelime",
        "via.semantic": "anlam",
        # --- locations
        "loc.page": "s. {n}",
        "loc.ocr": "OCR",
        # --- GUI
        "ui.placeholder": "Dosyaların içinde ara… (Türkçe karakter şart değil)",
        "ui.add_folder": "Klasör ekle…",
        "ui.reindex": "Yeniden indeksle",
        "ui.pick_folder": "İndekslenecek klasör",
        "ui.language": "Dil",
        "ui.mode.hybrid": "kelime + anlam",
        "ui.mode.keyword": "yalnızca kelime (model indirilmedi)",
        "ui.summary": "{folders} klasör · {files} dosya · {chunks} parça · mod: {mode}",
        "ui.results": "{n} sonuç",
        "ui.download_model": "Modeli indir",
        "ui.model_missing_tip": "Anlamsal arama için bir kereye mahsus ~60 MB model indirilmesi gerekir.",
        "ui.model_ready": "Anlamsal model hazır.",
        "ui.model_failed": "Model indirilemedi ({err}). Kelime araması çalışmaya devam eder; "
                           "internet bağlantınızı kontrol edip tekrar deneyin.",
        "ui.model_download": "Anlamsal model indiriliyor (~60 MB, yalnızca bir kez)…",
        "ui.model_progress": "Model indiriliyor: {name} {done}/{total} MB",
        "ui.indexing": "İndeksleniyor: {name}",
        "ui.done": "Bitti — eklenen {added}, güncellenen {updated}, silinen {removed}, hata {errors}",
        "ui.error": "Hata: {err}",
        "ui.welcome.title": "Seekr'a hoş geldiniz",
        "ui.welcome.text": "Seekr'ın içinde arama yapacağı klasörleri seçin. "
                           "İndeksleme arka planda çalışır, sonra istediğiniz kadar klasör ekleyebilirsiniz.",
        "ui.welcome.other": "Başka klasör…",
        "ui.welcome.start": "Başla",
        "ui.welcome.skip": "Atla",
        "ui.folder.documents": "Belgeler",
        "ui.folder.desktop": "Masaüstü",
        "ui.folder.downloads": "İndirilenler",
        "ui.folder.pictures": "Resimler (OCR ile taranır, daha yavaş)",
        "ui.no_folders_hint": "Henüz klasör yok. Seekr'ın arayacağı klasörü seçmek için aşağıdaki "
                              "\"Klasör ekle…\" düğmesine basın.",
        "ui.no_folders_status": "Önce bir klasör ekleyin: henüz hiçbir şey indekslenmedi.",
    },
}

_lang: str | None = None


def _normalize(code: str | None) -> str | None:
    if not code:
        return None
    code = code.strip().lower().replace("_", "-")
    return code[:2] if code[:2] in LANGS else None


def _system_language() -> str | None:
    if os.name == "nt":
        with contextlib.suppress(Exception):  # fall through to the portable checks
            import ctypes

            buf = ctypes.create_unicode_buffer(85)
            if ctypes.windll.kernel32.GetUserDefaultLocaleName(buf, len(buf)):  # type: ignore[attr-defined]
                return _normalize(buf.value)
    for var in ("LC_ALL", "LC_MESSAGES", "LANG"):
        if lang := _normalize(os.environ.get(var)):
            return lang
    try:
        return _normalize(locale.getlocale()[0])
    except ValueError:
        return None


def detect() -> str:
    from .config import load_setting  # local import: config has no i18n dependency

    return (_normalize(os.environ.get("SEEKR_LANG")) or _normalize(load_setting("lang"))
            or _system_language() or "en")


def get_lang() -> str:
    global _lang
    if _lang is None:
        _lang = detect()
    return _lang


def set_lang(code: str) -> str:
    """Set the active language ('en' or 'tr'); unknown codes fall back to English."""
    global _lang
    _lang = _normalize(code) or "en"
    return _lang


def t(key: str, **kw) -> str:
    table = STRINGS[get_lang()]
    text = table.get(key) or STRINGS["en"][key]
    return text.format(**kw) if kw else text


_PAGE = re.compile(r"^(?:s|p)\. (\d+)(?: \((OCR)\))?$")


def format_location(loc: str) -> str:
    """Localize stored locations: 'p. 3', 's. 3', 's. 3 (OCR)' and 'OCR'."""
    if loc == "OCR":
        return t("loc.ocr")
    m = _PAGE.match(loc)
    if not m:
        return loc
    out = t("loc.page", n=m.group(1))
    return f"{out} ({t('loc.ocr')})" if m.group(2) else out


def format_via(via: str) -> str:
    """Localize a Hit.via value such as 'keyword+semantic'."""
    return " + ".join(t(f"via.{p}") for p in via.split("+") if p)
