"""OCR backends: the Windows built-in engine (preferred) or RapidOCR (optional extra).

Windows OCR needs no extra files, reads Turkish diacritics far better than RapidOCR and keeps
the installer small. RapidOCR (`pip install seekr[rapidocr]`) is only used when it is installed
and Windows OCR is unavailable (e.g. on Linux/macOS).
"""
from __future__ import annotations

import asyncio
import contextlib
import io
import sys
import threading

_lock = threading.Lock()
_backend: str | None = None  # "windows", "rapidocr" or "none"
_win_engine = None
_rapid = None


class OcrUnavailable(RuntimeError):
    """No OCR engine can be used on this machine."""


def _init_windows():
    global _win_engine
    from winrt.windows.media.ocr import OcrEngine

    engine = OcrEngine.try_create_from_user_profile_languages()
    if engine is None:
        raise OcrUnavailable("no Windows OCR language is installed")
    _win_engine = engine


def _init_rapid():
    global _rapid
    from rapidocr_onnxruntime import RapidOCR

    _rapid = RapidOCR()


def backend() -> str:
    """Name of the active backend, selected lazily on first use."""
    global _backend
    with _lock:
        if _backend is None:
            _backend = "none"
            if sys.platform == "win32":
                with contextlib.suppress(Exception):  # fall back to the next engine
                    _init_windows()
                    _backend = "windows"
            if _backend == "none":
                with contextlib.suppress(Exception):
                    _init_rapid()
                    _backend = "rapidocr"
        return _backend


def available() -> bool:
    return backend() != "none"


def _png_bytes(data: bytes, max_side: int | None = None) -> bytes:
    """Re-encode any Pillow-readable image as PNG, shrinking it if it exceeds `max_side`."""
    from PIL import Image

    with Image.open(io.BytesIO(data)) as im:
        im = im.convert("RGB")
        if max_side and max(im.size) > max_side:
            im.thumbnail((max_side, max_side))
        out = io.BytesIO()
        im.save(out, "PNG")
        return out.getvalue()


async def _windows_recognize(data: bytes) -> str:
    from winrt.windows.graphics.imaging import BitmapDecoder
    from winrt.windows.storage.streams import DataWriter, InMemoryRandomAccessStream

    stream = InMemoryRandomAccessStream()
    writer = DataWriter(stream)
    writer.write_bytes(data)
    await writer.store_async()
    await writer.flush_async()
    writer.detach_stream()
    stream.seek(0)
    decoder = await BitmapDecoder.create_async(stream)
    bitmap = await decoder.get_software_bitmap_async()
    result = await _win_engine.recognize_async(bitmap)
    return result.text


def _windows_ocr(data: bytes) -> str:
    from winrt.windows.media.ocr import OcrEngine

    limit = OcrEngine.max_image_dimension
    candidates = [data, _png_bytes(data, limit)]  # second try: formats Windows cannot decode
    last: Exception | None = None
    for blob in candidates:
        try:
            return asyncio.run(_windows_recognize(blob))
        except Exception as e:  # noqa: BLE001
            last = e
    raise last  # type: ignore[misc]


def ocr_image_bytes(data: bytes) -> str:
    """Recognize text in an encoded image (PNG/JPEG/...). Raises OcrUnavailable without an engine."""
    which = backend()
    if which == "windows":
        return _windows_ocr(data)
    if which == "rapidocr":
        result, _ = _rapid(data)
        return "\n".join(line[1] for line in (result or []))
    raise OcrUnavailable("no OCR engine available (on Windows, install a Windows OCR language)")
