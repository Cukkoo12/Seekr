"""Türkçe'ye duyarlı metin normalizasyonu ve parçalama."""
from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass

_TR_LOWER = str.maketrans({"I": "ı", "İ": "i"})
_FOLD = str.maketrans("ıçğöşü", "icgosu")
_WORD = re.compile(r"\w+", re.UNICODE)


def tr_lower(text: str) -> str:
    """Türkçe kurallarıyla küçük harfe çevir (I→ı, İ→i)."""
    return text.translate(_TR_LOWER).lower().replace("i̇", "i")


def fold(text: str) -> str:
    """Arama için katla: küçük harf + Türkçe/aksanlı harfleri ASCII karşılığına indir.

    "ÇALIŞMA", "çalışma" ve "calisma" aynı biçime düşer; böylece klavyesinde Türkçe
    karakter olmayan kullanıcı da sonuç bulur.
    """
    text = tr_lower(text).translate(_FOLD)
    text = unicodedata.normalize("NFKD", text)
    return "".join(c for c in text if not unicodedata.combining(c))


def tokens(text: str) -> list[str]:
    return _WORD.findall(fold(text))


def fts_query(query: str, prefix: bool = True) -> str:
    """Kullanıcı sorgusunu güvenli bir FTS5 MATCH ifadesine çevir.

    Her kelime tırnaklanır (FTS operatörleri etkisizleşir); son kelimeye ön ek
    eşleşmesi (`*`) eklenir. Türkçe'deki ek zenginliği için ön ek araması
    "kitap" → "kitaplarımız" gibi biçimleri yakalar.
    """
    toks = tokens(query)
    if not toks:
        return ""
    parts = [f'"{t}"' for t in toks]
    if prefix and len(toks[-1]) >= 2:
        parts[-1] = f'"{toks[-1]}"*'
    return " ".join(parts)


@dataclass(frozen=True)
class Chunk:
    text: str
    index: int
    location: str = ""  # örn. "s. 3"


def chunk_text(text: str, location: str = "", size: int = 180, overlap: int = 30,
               start_index: int = 0) -> list[Chunk]:
    """Metni ~`size` kelimelik, `overlap` kelime örtüşmeli parçalara böl."""
    if size <= overlap:
        raise ValueError("size, overlap'ten büyük olmalı")
    words = text.split()
    if not words:
        return []
    out: list[Chunk] = []
    step = size - overlap
    i = 0
    while i < len(words):
        out.append(Chunk(" ".join(words[i:i + size]), start_index + len(out), location))
        if i + size >= len(words):
            break
        i += step
    return out
