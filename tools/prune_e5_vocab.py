"""Build the compact Seekr embedding model from Xenova/multilingual-e5-small (int8 ONNX).

The 250k-token multilingual vocabulary accounts for ~80% of the model size. Seekr targets
Turkish and English, so this script keeps only pieces made of ASCII, Turkish letters and
symbols (plus every single Latin character so any Latin text can still be tokenized) and
slices the embedding table accordingly. For Turkish/English text the tokenization, and
therefore the embeddings, are identical to the original model (cosine 1.0000).

Usage (needs `pip install onnx numpy`):
    python tools/prune_e5_vocab.py <dir with model.onnx + tokenizer.json> <output dir>
"""
from __future__ import annotations

import json
import sys
import unicodedata
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper

EMBEDDING = "embeddings.word_embeddings.weight_quantized"
TURKISH_EXTRA = set("çğışöüÇĞİŞÖÜâîûÂÎÛ")


def is_latin(piece: str) -> bool:
    for c in piece.replace("▁", ""):
        cat = unicodedata.category(c)
        if cat[0] in "PSNM" or c == " ":
            continue
        if cat[0] == "L" and unicodedata.name(c, "").startswith("LATIN"):
            continue
        return False
    return True


def is_ascii_or_turkish(piece: str) -> bool:
    return all(c.isascii() or c in TURKISH_EXTRA or unicodedata.category(c)[0] in "PSN"
               for c in piece.replace("▁", ""))


def prune(src: Path, out: Path) -> int:
    out.mkdir(parents=True, exist_ok=True)
    tk = json.loads((src / "tokenizer.json").read_text(encoding="utf-8"))
    vocab = tk["model"]["vocab"]
    special = {a["id"] for a in tk["added_tokens"]}
    latin = [i for i, (p, _) in enumerate(vocab) if i not in special and is_latin(p)]
    keep = set(special)
    for i in latin:
        piece = vocab[i][0]
        if is_ascii_or_turkish(piece) or len(piece.replace("▁", "")) <= 1:
            keep.add(i)
    kept = sorted(keep)
    remap = {old: new for new, old in enumerate(kept)}

    tk["model"]["vocab"] = [vocab[i] for i in kept]
    tk["model"]["unk_id"] = remap[tk["model"]["unk_id"]]
    for a in tk["added_tokens"]:
        a["id"] = remap[a["id"]]
    for st in tk["post_processor"].get("special_tokens", {}).values():
        st["ids"] = [remap[i] for i in st["ids"]]
    (out / "tokenizer.json").write_text(json.dumps(tk, ensure_ascii=False), encoding="utf-8")

    graph = onnx.load(str(src / "model.onnx"))
    for init in graph.graph.initializer:
        if init.name == EMBEDDING:  # per-tensor int8: slicing rows is exact
            init.CopyFrom(numpy_helper.from_array(
                np.ascontiguousarray(numpy_helper.to_array(init)[kept]), init.name))
    onnx.save(graph, str(out / "model.onnx"))
    return len(kept)


if __name__ == "__main__":
    n = prune(Path(sys.argv[1]), Path(sys.argv[2]))
    print(f"kept {n} tokens")
