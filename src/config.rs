//! Configuration portable : à côté de l'exécutable si le dossier est inscriptible,
//! sinon dans `%APPDATA%\OricalSauvegarde`.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{CompareMode, Destination, FolderId};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: Vec<String>,
    pub destinations: Vec<Destination>,
    pub selected: Option<String>,
    pub compare_mode: CompareMode,
    pub copy_threads: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: FolderId::ALL.iter().map(|id| id.key().to_string()).collect(),
            destinations: Vec::new(),
            selected: None,
            compare_mode: CompareMode::SizeDate,
            copy_threads: 4,
        }
    }
}

impl Config {
    pub fn folder_enabled(&self, id: FolderId) -> bool {
        self.enabled.iter().any(|key| key == id.key())
    }

    pub fn set_folder(&mut self, id: FolderId, enabled: bool) {
        self.enabled.retain(|key| key != id.key());
        if enabled {
            self.enabled.push(id.key().to_string());
        }
    }

    pub fn threads(&self) -> usize {
        (self.copy_threads.clamp(1, 8)) as usize
    }
}

pub fn load() -> (Config, Option<String>) {
    let path = config_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return (Config::default(), None);
    };
    match serde_json::from_str::<Config>(&text) {
        Ok(mut config) => {
            config.enabled.retain(|key| FolderId::from_key(key).is_some());
            (config, None)
        }
        Err(_) => {
            let _ = fs::rename(&path, path.with_extension("json.bak"));
            (
                Config::default(),
                Some(
                    "La configuration était illisible. Une nouvelle configuration a été créée."
                        .into(),
                ),
            )
        }
    }
}

pub fn save(config: &Config) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let json = serde_json::to_string_pretty(config).map_err(|err| err.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|err| err.to_string())?;
    fs::rename(&tmp, &path).map_err(|err| err.to_string())
}

pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir_is_writable(dir) {
                return dir.join("orical-sauvegarde.json");
            }
        }
    }
    appdata_dir().join("config.json")
}

pub fn panic_log_path() -> PathBuf {
    config_path()
        .parent()
        .map(|dir| dir.join("panic.log"))
        .unwrap_or_else(|| PathBuf::from("panic.log"))
}

fn appdata_dir() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("OricalSauvegarde")
}

fn dir_is_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".orical-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}
