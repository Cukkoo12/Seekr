"""multilingual-e5-small (ONNX, CPU). The model is downloaded on first use."""
from __future__ import annotations

import os
import urllib.request
from pathlib import Path

import numpy as np

REPO = "Xenova/multilingual-e5-small"
FILES = {
    "model.onnx": f"https://huggingface.co/{REPO}/resolve/main/onnx/model_quantized.onnx",
    "tokenizer.json": f"https://huggingface.co/{REPO}/resolve/main/tokenizer.json",
}
MAX_LEN = 512


def default_model_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(Path.home(), ".local", "share")
    return Path(os.environ.get("SEEKR_MODEL_DIR", Path(base) / "Seekr" / "models" / "e5-small"))


def model_ready(model_dir: Path | None = None) -> bool:
    d = model_dir or default_model_dir()
    return all((d / f).exists() for f in FILES)


def download_model(model_dir: Path | None = None, progress=None) -> Path:
    d = model_dir or default_model_dir()
    d.mkdir(parents=True, exist_ok=True)
    for name, url in FILES.items():
        dest = d / name
        if dest.exists():
            continue
        tmp = dest.with_suffix(dest.suffix + ".part")
        with urllib.request.urlopen(url, timeout=60) as r, open(tmp, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            done = 0
            while chunk := r.read(1 << 20):
                f.write(chunk)
                done += len(chunk)
                if progress:
                    progress(name, done, total)
        tmp.replace(dest)
    return d


class E5Embedder:
    dim = 384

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
