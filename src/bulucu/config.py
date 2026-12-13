from __future__ import annotations

import json
import os
from pathlib import Path


def data_dir() -> Path:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(Path.home(), ".local", "share")
    d = Path(os.environ.get("BULUCU_HOME", Path(base) / "Bulucu"))
    d.mkdir(parents=True, exist_ok=True)
    return d


def db_path() -> Path:
    return data_dir() / "index.db"


def _settings_file() -> Path:
    return data_dir() / "settings.json"


def load_folders() -> list[str]:
    try:
        return json.loads(_settings_file().read_text(encoding="utf-8")).get("folders", [])
    except (OSError, ValueError):
        return []


def save_folders(folders: list[str]) -> None:
    _settings_file().write_text(json.dumps({"folders": folders}, ensure_ascii=False, indent=2),
                                encoding="utf-8")
