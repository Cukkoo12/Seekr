"""Turkish-aware text normalization and chunking."""
from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass

_TR_LOWER = str.maketrans({"I": "ı", "İ": "i"})
_FOLD = str.maketrans("ıçğöşü", "icgosu")
_WORD = re.compile(r"\w+", re.UNICODE)


def tr_lower(text: str) -> str:
    """Lowercase using Turkish rules (I→ı, İ→i)."""
    return text.translate(_TR_LOWER).lower().replace("i̇", "i")


def fold(text: str) -> str:
    """Fold for searching: lowercase and map Turkish/accented letters to ASCII.

    "ÇALIŞMA", "çalışma" and "calisma" all fold to the same form, so users without a
    Turkish keyboard still find their documents.
    """
    text = tr_lower(text).translate(_FOLD)
    if text.isascii():  # typical for Turkish: nothing left to decompose or strip
        return text
    text = unicodedata.normalize("NFKD", text)
    return "".join(c for c in text if not unicodedata.combining(c))


def tokens(text: str) -> list[str]:
    return _WORD.findall(fold(text))


def words_with_tokens(text: str) -> tuple[list[str], list[list[str]]]:
    """Whitespace-split `text` and return each word's folded tokens.

    Folds the whole text once instead of once per word, which is much faster for snippets.
    """
    words = text.split()
    folded = fold(text).split()
    if len(folded) != len(words):  # a rare normalization changed the word count: go word by word
        return words, [_WORD.findall(fold(w)) for w in words]
    return words, [_WORD.findall(f) for f in folded]


def fts_query(query: str, prefix: bool = True) -> str:
    """Turn a user query into a safe FTS5 MATCH expression.

    Every word is quoted (so FTS operators are neutralized) and the last word gets a
    prefix match (`*`). Because Turkish is agglutinative, prefix search lets
    "kitap" match forms such as "kitaplarımız".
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
    location: str = ""  # e.g. "p. 3"


def chunk_text(text: str, location: str = "", size: int = 180, overlap: int = 30,
               start_index: int = 0) -> list[Chunk]:
    """Split text into chunks of ~`size` words with `overlap` words of overlap."""
    if size <= overlap:
        raise ValueError("size must be greater than overlap")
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
