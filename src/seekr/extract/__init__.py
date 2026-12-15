"""Text extractors by file type. Each returns a list of (location, text) pairs."""
from __future__ import annotations

from pathlib import Path

from .readers import read_docx, read_image, read_pdf, read_text

READERS = {
    ".txt": read_text, ".md": read_text, ".csv": read_text, ".log": read_text,
    ".json": read_text, ".html": read_text, ".htm": read_text, ".rtf": read_text,
    ".docx": read_docx, ".pdf": read_pdf,
    ".png": read_image, ".jpg": read_image, ".jpeg": read_image, ".bmp": read_image,
    ".tif": read_image, ".tiff": read_image, ".webp": read_image,
}


def supported(path: Path) -> bool:
    return path.suffix.lower() in READERS


def extract(path: Path) -> list[tuple[str, str]]:
    return READERS[path.suffix.lower()](path)
