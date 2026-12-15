"""multilingual-e5-small, vocabulary pruned for Turkish/English (ONNX int8, CPU).

Derived from intfloat/multilingual-e5-small (MIT); see tools/prune_e5_vocab.py. ~60 MB instead
of ~135 MB with identical embeddings for Turkish/English text. Downloaded once on first use.
"""
from __future__ import annotations

import hashlib
import os
import urllib.request
from pathlib import Path

import numpy as np

MODEL_ID = "e5-small-lite-1"  # stored with the index; a different id means different vectors
BASE_URL = "https://github.com/Cukkoo12/seekr/releases/download/model-e5-small-lite-1"
FILES = {  # name -> (url, sha256)
    "model.onnx": (f"{BASE_URL}/model.onnx",
                   "b4250c8ef123a2ac0dd95c643eca5b98181ea2bf992d8c3e7bb7c787be4a67ab"),
    "tokenizer.json": (f"{BASE_URL}/tokenizer.json",
                       "d828d239de2365de03a558bef98a936d64b4d3bec85b7e11fb50a9b511256f16"),
}
MAX_LEN = 512


def default_model_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(Path.home(), ".local", "share")
    return Path(os.environ.get("SEEKR_MODEL_DIR", Path(base) / "Seekr" / "models" / "e5-small-lite"))


def model_ready(model_dir: Path | None = None) -> bool:
    d = model_dir or default_model_dir()
    return all((d / f).exists() for f in FILES)


def download_model(model_dir: Path | None = None, progress=None) -> Path:
    d = model_dir or default_model_dir()
    d.mkdir(parents=True, exist_ok=True)
    for name, (url, sha256) in FILES.items():
        dest = d / name
        if dest.exists():
            continue
        tmp = dest.with_suffix(dest.suffix + ".part")
        digest = hashlib.sha256()
        with urllib.request.urlopen(url, timeout=60) as r, open(tmp, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            done = 0
            while chunk := r.read(1 << 20):
                f.write(chunk)
                digest.update(chunk)
                done += len(chunk)
                if progress:
                    progress(name, done, total)
        if digest.hexdigest() != sha256:  # never keep a corrupt or tampered download
            tmp.unlink(missing_ok=True)
            raise OSError(f"Checksum mismatch for {name}; the download was discarded.")
        tmp.replace(dest)
    return d


class E5Embedder:
    dim = 384
    model_id = MODEL_ID

    def __init__(self, model_dir: Path | None = None, threads: int | None = None):
        import onnxruntime as ort
        from tokenizers import Tokenizer

        d = model_dir or default_model_dir()
        if not model_ready(d):
            raise FileNotFoundError(f"Model not found in {d}. Download it with `seekr model`.")
        so = ort.SessionOptions()
        # Measured on a 12-core CPU: 8 threads + small batches (26 ms/chunk) beat
        # "all cores" + large batches (40-99 ms/chunk), which thrash and pad more.
        so.intra_op_num_threads = threads or min(8, max(1, os.cpu_count() or 2))
        self.session = ort.InferenceSession(str(d / "model.onnx"), so,
                                            providers=["CPUExecutionProvider"])
        self.input_names = {i.name for i in self.session.get_inputs()}
        self.tok = Tokenizer.from_file(str(d / "tokenizer.json"))
        self.tok.enable_truncation(MAX_LEN)
        self.tok.enable_padding()

    def _embed(self, texts: list[str], batch: int = 8) -> np.ndarray:
        if not texts:
            return np.zeros((0, self.dim), np.float32)
        # Sort by length so each batch pads to a similar size (less wasted computation),
        # then restore the original order.
        order = sorted(range(len(texts)), key=lambda i: len(texts[i]))
        out = []
        for i in range(0, len(order), batch):
            enc = self.tok.encode_batch([texts[j] for j in order[i:i + batch]])
            ids = np.array([e.ids for e in enc], dtype=np.int64)
            mask = np.array([e.attention_mask for e in enc], dtype=np.int64)
            feed = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.input_names:
                feed["token_type_ids"] = np.zeros_like(ids)
            hidden = self.session.run(None, feed)[0]            # (B, T, 384)
            m = mask[..., None].astype(np.float32)
            pooled = (hidden * m).sum(1) / np.clip(m.sum(1), 1e-9, None)  # mean pooling
            pooled /= np.clip(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-9, None)
            out.append(pooled.astype(np.float32))
        sorted_vecs = np.vstack(out)
        result = np.empty_like(sorted_vecs)
        result[order] = sorted_vecs
        return result

    # Prefixes required by the E5 model
    def embed_passages(self, texts: list[str]) -> np.ndarray:
        return self._embed([f"passage: {t}" for t in texts])

    def embed_query(self, text: str) -> np.ndarray:
        return self._embed([f"query: {text}"])[0]
