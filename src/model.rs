//! Types partagés entre l'interface, la comparaison et la copie.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderId {
    Desktop,
    Documents,
    Pictures,
    Videos,
    Downloads,
    Music,
}

impl FolderId {
    pub const ALL: [FolderId; 6] = [
        Self::Desktop,
        Self::Documents,
        Self::Pictures,
        Self::Videos,
        Self::Downloads,
        Self::Music,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Bureau",
            Self::Documents => "Documents",
            Self::Pictures => "Images",
            Self::Videos => "Vidéos",
            Self::Downloads => "Téléchargements",
            Self::Music => "Musique",
        }
    }

    /// Nom du dossier créé sur le disque de sauvegarde. Stable : ne pas le renommer.
    pub fn backup_dirname(self) -> &'static str {
        self.label()
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Documents => "documents",
            Self::Pictures => "pictures",
            Self::Videos => "videos",
            Self::Downloads => "downloads",
            Self::Music => "music",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareMode {
    SizeDate,
    Blake3,
}

impl Default for CompareMode {
    fn default() -> Self {
        Self::SizeDate
    }
}

impl CompareMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::SizeDate => "Taille et date",
            Self::Blake3 => "Empreinte BLAKE3",
        }
    }
}

/// Disque mémorisé. Le GUID de volume reste valable si Windows change la lettre.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Destination {
    pub volume_guid: Option<String>,
    pub volume_serial: Option<u32>,
    pub label: String,
    pub media: String,
    pub filesystem: String,
    /// Chemin du dossier OricalSauvegarde_* relatif à la racine du volume.
    pub relative_path: String,
    pub fallback_path: String,
    pub last_letter: String,
}

impl Default for Destination {
    fn default() -> Self {
        Self {
            volume_guid: None,
            volume_serial: None,
            label: String::new(),
            media: "Disque".into(),
            filesystem: String::new(),
            relative_path: String::new(),
            fallback_path: String::new(),
            last_letter: String::new(),
        }
    }
}

impl Destination {
    pub fn id(&self) -> String {
        if let Some(guid) = &self.volume_guid {
            format!("guid:{}", normalize_guid(guid))
        } else if let Some(serial) = self.volume_serial {
            format!("serial:{serial:08X}")
        } else {
            format!("path:{}", self.fallback_path.to_ascii_lowercase())
        }
    }

    pub fn title(&self) -> String {
        if self.label.trim().is_empty() {
            "Volume sans nom".into()
        } else {
            self.label.clone()
        }
    }

    pub fn same_volume(&self, other: &Destination) -> bool {
        if let (Some(a), Some(b)) = (&self.volume_guid, &other.volume_guid) {
            return normalize_guid(a) == normalize_guid(b);
        }
        if self.volume_guid.is_none() && other.volume_guid.is_none() {
            if let (Some(a), Some(b)) = (self.volume_serial, other.volume_serial) {
                return a == b && !self.fallback_path.is_empty();
            }
            return !self.fallback_path.is_empty()
                && self.fallback_path.eq_ignore_ascii_case(&other.fallback_path);
        }
        false
    }
}

pub fn normalize_guid(guid: &str) -> String {
    guid.trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

#[derive(Clone, Debug)]
pub struct UserFolder {
    pub id: FolderId,
    pub path: PathBuf,
    pub available: bool,
}

#[derive(Clone, Debug)]
pub struct IndexedFile {
    pub rel: PathBuf,
    pub size: u64,
    pub mtime: Option<SystemTime>,
    pub hash: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    New,
    Modified,
    Unchanged,
    Deleted,
}

#[derive(Clone, Debug)]
pub struct PlannedFile {
    pub source: PathBuf,
    pub dest: PathBuf,
    pub rel_display: String,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

#[derive(Clone, Debug)]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct CategoryReport {
    pub folder: FolderId,
    pub available: bool,
    pub note: String,
    pub new_count: u64,
    pub new_bytes: u64,
    pub modified_count: u64,
    pub modified_bytes: u64,
    pub unchanged: u64,
    pub deleted_count: u64,
    pub samples_new: Vec<String>,
    pub samples_modified: Vec<String>,
    pub samples_deleted: Vec<String>,
    pub scan_errors: u64,
}

#[derive(Debug)]
pub struct CompareReport {
    pub categories: Vec<CategoryReport>,
    pub plan: Vec<PlannedFile>,
    pub directories: Vec<PathBuf>,
    pub total_bytes: u64,
    pub total_files: u64,
    pub unchanged: u64,
    pub deleted: u64,
    pub errors: Vec<ScanIssue>,
    pub error_count: u64,
    pub mode: CompareMode,
    pub backup_root: PathBuf,
    pub folders: Vec<FolderId>,
}

impl CompareReport {
    pub fn matches(&self, backup_root: &PathBuf, folders: &[FolderId], mode: CompareMode) -> bool {
        self.mode == mode
            && self.folders == folders
            && crate::util::paths_equal(&self.backup_root, backup_root)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyErrorKind {
    Locked,
    AccessDenied,
    PathTooLong,
    DiskFull,
    NotFound,
    Other,
}

impl CopyErrorKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Locked => "Fichier utilisé par un autre programme",
            Self::AccessDenied => "Accès refusé",
            Self::PathTooLong => "Chemin trop long",
            Self::DiskFull => "Disque plein",
            Self::NotFound => "Fichier introuvable",
            Self::Other => "Erreur de copie",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CopyError {
    pub path: String,
    pub kind: CopyErrorKind,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct CopyOutcome {
    pub copied_files: u64,
    pub copied_bytes: u64,
    pub error_count: u64,
    pub errors: Vec<CopyError>,
    pub cancelled: bool,
    pub disk_full: bool,
}

/// Compteurs partagés entre le fil de travail et l'interface.
#[derive(Clone)]
pub struct ProgressSink {
    pub cancel: Arc<AtomicBool>,
    pub phase: Arc<Mutex<String>>,
    pub files_seen: Arc<AtomicU64>,
    pub current: Arc<Mutex<String>>,
    pub copied_bytes: Arc<AtomicU64>,
    pub total_bytes: Arc<AtomicU64>,
    pub files_done: Arc<AtomicU64>,
    pub files_total: Arc<AtomicU64>,
    pub error_count: Arc<AtomicU64>,
    pub errors: Arc<Mutex<Vec<CopyError>>>,
    pub disk_full: Arc<AtomicBool>,
}

impl ProgressSink {
    pub fn new() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            phase: Arc::new(Mutex::new(String::new())),
            files_seen: Arc::new(AtomicU64::new(0)),
            current: Arc::new(Mutex::new(String::new())),
            copied_bytes: Arc::new(AtomicU64::new(0)),
            total_bytes: Arc::new(AtomicU64::new(0)),
            files_done: Arc::new(AtomicU64::new(0)),
            files_total: Arc::new(AtomicU64::new(0)),
            error_count: Arc::new(AtomicU64::new(0)),
            errors: Arc::new(Mutex::new(Vec::new())),
            disk_full: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_phase(&self, text: impl Into<String>) {
        *self.phase.lock().unwrap_or_else(|err| err.into_inner()) = text.into();
    }

    pub fn set_current(&self, text: impl Into<String>) {
        *self.current.lock().unwrap_or_else(|err| err.into_inner()) = text.into();
    }

    pub fn phase_text(&self) -> String {
        self.phase
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn current_text(&self) -> String {
        self.current
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn push_error(&self, error: CopyError) {
        self.error_count.fetch_add(1, Ordering::Relaxed);
        if error.kind == CopyErrorKind::DiskFull {
            self.disk_full.store(true, Ordering::Relaxed);
            self.cancel.store(true, Ordering::Relaxed);
        }
        let mut guard = self.errors.lock().unwrap_or_else(|err| err.into_inner());
        if guard.len() < 80 {
            guard.push(error);
        }
    }
}

impl Default for ProgressSink {
    fn default() -> Self {
        Self::new()
    }
}
