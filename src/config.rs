//! Configuration portable : à côté de l'exécutable si le dossier est inscriptible,
//! sinon dans `%APPDATA%\OricalSauvegarde`.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{CompareMode, Destination, FolderId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiMode {
    Basique,
    Avance,
}

impl Default for UiMode {
    fn default() -> Self {
        Self::Basique
    }
}

impl UiMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Basique => "Basique",
            Self::Avance => "Avancé",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Basique => "basique",
            Self::Avance => "avance",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: Vec<String>,
    pub destinations: Vec<Destination>,
    pub selected: Option<String>,
    pub compare_mode: CompareMode,
    pub copy_threads: u8,
    #[serde(default)]
    pub ui_mode: UiMode,
    /// Panneaux du mode Avancé, mémorisés pour les largeurs où ils tiennent ouverts.
    #[serde(default)]
    pub explorer_collapsed: bool,
    #[serde(default)]
    pub properties_collapsed: bool,
    #[serde(default)]
    pub journal_collapsed: bool,
    #[serde(default)]
    pub detail_collapsed: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: FolderId::ALL.iter().map(|id| id.key().to_string()).collect(),
            destinations: Vec::new(),
            selected: None,
            compare_mode: CompareMode::SizeDate,
            copy_threads: 4,
            ui_mode: UiMode::Basique,
            explorer_collapsed: false,
            properties_collapsed: false,
            journal_collapsed: false,
            detail_collapsed: false,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_ui_mode_defaults_to_basique_and_keeps_other_fields() {
        let json = r#"{
            "enabled": ["documents"],
            "destinations": [],
            "selected": "guid:abc",
            "compare_mode": "blake3",
            "copy_threads": 2
        }"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.ui_mode, UiMode::Basique);
        assert_eq!(config.enabled, vec!["documents".to_string()]);
        assert_eq!(config.selected.as_deref(), Some("guid:abc"));
        assert_eq!(config.compare_mode, CompareMode::Blake3);
        assert_eq!(config.copy_threads, 2);
        assert!(config.destinations.is_empty());
    }

    #[test]
    fn ui_mode_avance_roundtrip() {
        let mut config = Config::default();
        config.ui_mode = UiMode::Avance;
        config.copy_threads = 6;
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"ui_mode\":\"avance\"") || json.contains("\"ui_mode\": \"avance\""));
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.ui_mode, UiMode::Avance);
        assert_eq!(back.copy_threads, 6);
        assert_eq!(back.compare_mode, CompareMode::SizeDate);
    }
}
