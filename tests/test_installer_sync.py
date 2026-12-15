"""The installer script downloads the same model files as the app: keep URLs and hashes in sync."""
from pathlib import Path

from seekr.embed.e5 import BASE_URL, FILES

ISS = (Path(__file__).resolve().parent.parent / "packaging" / "installer.iss").read_text(encoding="utf-8")


def test_installer_model_urls_and_hashes_match_the_app():
    assert BASE_URL in ISS
    assert FILES["model.onnx"][1] in ISS
    assert FILES["tokenizer.json"][1] in ISS


def test_installer_has_matching_icon_and_task():
    assert "SetupIconFile=seekr.ico" in ISS and 'Name: "downloadmodel"' in ISS
    assert (Path(__file__).resolve().parent.parent / "packaging" / "seekr.ico").exists()
