"""Publish the compact Seekr embedding model to the Hugging Face Hub.

You must be logged in first (run `hf auth login` once and paste a token with *write* access).

    python tools/upload_model_hf.py <your-username>/seekr-e5-small-lite <folder with model.onnx + tokenizer.json>
"""
from __future__ import annotations

import hashlib
import shutil
import sys
import tempfile
from pathlib import Path

from huggingface_hub import HfApi

EXPECTED = {
    "model.onnx": "b4250c8ef123a2ac0dd95c643eca5b98181ea2bf992d8c3e7bb7c787be4a67ab",
    "tokenizer.json": "d828d239de2365de03a558bef98a936d64b4d3bec85b7e11fb50a9b511256f16",
}


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def main(repo_id: str, folder: Path) -> None:
    for name, digest in EXPECTED.items():
        if sha256(folder / name) != digest:
            sys.exit(f"{name} does not match the published checksum; refusing to upload.")
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp)
        for name in EXPECTED:
            shutil.copy(folder / name, stage / name)
        shutil.copy(Path(__file__).with_name("model-card.md"), stage / "README.md")
        api = HfApi()
        print("logged in as:", api.whoami()["name"])
        api.create_repo(repo_id, repo_type="model", exist_ok=True)
        api.upload_folder(repo_id=repo_id, repo_type="model", folder_path=str(stage),
                          commit_message="Add seekr-e5-small-lite (Turkish/English pruned multilingual-e5-small)")
    print(f"done: https://huggingface.co/{repo_id}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], Path(sys.argv[2]))
