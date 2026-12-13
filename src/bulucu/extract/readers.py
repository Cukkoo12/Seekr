from __future__ import annotations

from pathlib import Path

_ENCODINGS = ("utf-8-sig", "cp1254", "iso-8859-9", "utf-16")  # Windows'ta sık: cp1254 (Türkçe)


def read_text(path: Path) -> list[tuple[str, str]]:
    raw = path.read_bytes()
    if raw.startswith((b"\xff\xfe", b"\xfe\xff")):
        return [("", raw.decode("utf-16", errors="replace"))]
    for enc in _ENCODINGS:
        try:
            return [("", raw.decode(enc))]
        except UnicodeDecodeError:
            continue
    return [("", raw.decode("utf-8", errors="replace"))]


def read_docx(path: Path) -> list[tuple[str, str]]:
    import docx

    d = docx.Document(str(path))
    parts = [p.text for p in d.paragraphs if p.text.strip()]
    for t in d.tables:
        for row in t.rows:
            cells = [c.text.strip() for c in row.cells if c.text.strip()]
            if cells:
                parts.append(" | ".join(cells))
    return [("", "\n".join(parts))]


_ocr = None


def _ocr_engine():
    global _ocr
    if _ocr is None:
        from rapidocr_onnxruntime import RapidOCR

        _ocr = RapidOCR()
    return _ocr


def ocr_image_bytes(data) -> str:
    result, _ = _ocr_engine()(data)
    return "\n".join(line[1] for line in (result or []))


def read_image(path: Path) -> list[tuple[str, str]]:
    return [("OCR", ocr_image_bytes(str(path)))]


def read_pdf(path: Path, min_chars: int = 25) -> list[tuple[str, str]]:
    """Metin katmanını oku; boş (taranmış) sayfalar için içindeki görüntülere OCR uygula."""
    from pypdf import PdfReader

    out: list[tuple[str, str]] = []
    for n, page in enumerate(PdfReader(str(path)).pages, start=1):
        text = (page.extract_text() or "").strip()
        loc = f"s. {n}"
        if len(text) < min_chars:
            ocr_parts = []
            try:
                for img in page.images:
                    ocr_parts.append(ocr_image_bytes(img.data))
            except Exception:  # noqa: BLE001, S110 - bozuk görüntü sayfayı düşürmesin
                pass
            ocr = "\n".join(p for p in ocr_parts if p.strip())
            if ocr:
                text, loc = (text + "\n" + ocr).strip(), f"s. {n} (OCR)"
        if text:
            out.append((loc, text))
    return out
