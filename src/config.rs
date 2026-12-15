//! Paths and settings (same locations and file format as the Python version).

use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = std::env::var_os("SEEKR_HOME").map(PathBuf::from).unwrap_or_else(|| base.join("Seekr"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn db_path() -> PathBuf {
    data_dir().join("index.db")
}

pub fn model_dir() -> PathBuf {
    std::env::var_os("SEEKR_MODEL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join("models").join("e5-small-lite"))
}

fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn load_settings() -> Map<String, Value> {
    std::fs::read_to_string(settings_file())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

pub fn save_setting(key: &str, value: Value) {
    let mut s = load_settings();
    s.insert(key.to_string(), value);
    let _ = std::fs::write(settings_file(), serde_json::to_string_pretty(&Value::Object(s)).unwrap_or_default());
}

pub fn load_setting(key: &str) -> Option<Value> {
    load_settings().remove(key)
}

pub fn load_folders() -> Vec<String> {
    load_setting("folders")
        .and_then(|v| v.as_array().cloned())
        .map(|a| a.into_iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

pub fn save_folders(folders: &[String]) {
    save_setting("folders", json!(folders));
}
