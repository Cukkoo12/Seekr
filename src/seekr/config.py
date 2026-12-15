from __future__ import annotations

import json
import os
from pathlib import Path


def data_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(Path.home(), ".local", "share")
    d = Path(os.environ.get("SEEKR_HOME", Path(base) / "Seekr"))
    d.mkdir(parents=True, exist_ok=True)
    return d


def db_path() -> Path:
    return data_dir() / "index.db"


def _settings_file() -> Path:
    return data_dir() / "settings.json"


def load_settings() -> dict:
    try:
        data = json.loads(_settings_file().read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return data if isinstance(data, dict) else {}


def save_settings(**changes) -> None:
    """Merge `changes` into settings.json (other keys are preserved)."""
    data = load_settings()
    data.update(changes)
    _settings_file().write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")


def load_setting(key: str, default=None):
    return load_settings().get(key, default)


def load_folders() -> list[str]:
    folders = load_setting("folders", [])
    return folders if isinstance(folders, list) else []


def save_folders(folders: list[str]) -> None:
    save_settings(folders=folders)
