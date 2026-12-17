//! État de l'interface et frontière avec le moteur.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::config::{self, Config, UiMode};
use crate::folders;
use crate::history::{self, HistoryEntry};
use crate::job::{self, JobEvent, JobKind, JobRequest, RunningJob};
use crate::model::{CompareReport, CopyError, CopyOutcome, FolderId, UserFolder};
use crate::theme;
use crate::util::{self, format_bytes, format_count};
use crate::volume::{self, ResolvedDest, VolumeInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedView {
    Tasks,
    Compare,
    Progress,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Days7,
    Days30,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalLevel {
    All,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskFilter {
    All,
    Checked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Folder(FolderId),
    Destination(String),
}

struct Speed {
    last_bytes: u64,
    last_at: Instant,
    ema: f64,
    ready: bool,
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            last_bytes: 0,
            last_at: Instant::now(),
            ema: 0.0,
            ready: false,
        }
    }
}

struct Flash {
    pub text: String,
    pub error: bool,
    until: Instant,
}

struct PendingRun {
    started: SystemTime,
    started_iso: String,
    kind: JobKind,
    ui_mode: UiMode,
    destination_id: String,
    destination_label: String,
    backup_root: String,
    folders: Vec<FolderId>,
}

pub struct LiveProgress {
    pub phase: String,
    pub current: String,
    pub seen: u64,
    pub copied: u64,
    pub total: u64,
    pub files_done: u64,
    pub files_total: u64,
    pub errors: u64,
    pub error_lines: Vec<(String, String)>,
    pub omitted: u64,
    pub elapsed: Duration,
}

pub struct AppState {
    pub config: Config,
    pub folders: Vec<UserFolder>,
    pub volumes: Vec<VolumeInfo>,
    volume_rx: Option<Receiver<Vec<VolumeInfo>>>,
    last_volume_scan: Instant,
    pub volumes_ready: bool,
    pub report: Option<Arc<CompareReport>>,
    pub job: Option<RunningJob>,
    pub outcome: Option<CopyOutcome>,
    pub failure: Option<String>,
    flash: Option<Flash>,
    speed: Speed,
    pub confirm_remove: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub status_note: Option<String>,
    pending: Option<PendingRun>,
    pub view: AdvancedView,
    pub selection: Selection,
    pub history_cursor: Option<usize>,
    pub journal_cursor: Option<usize>,
    pub period: Period,
    pub journal_level: JournalLevel,
    pub journal_query: String,
    pub journal_dest: Option<String>,
    pub task_filter: TaskFilter,
    pub show_about: bool,
    pub explorer_override: Option<bool>,
    pub properties_override: Option<bool>,
    pub journal_override: Option<bool>,
    pub journal_height: f32,
    pub logo: egui::TextureHandle,
    pub logo_small: egui::TextureHandle,
}

impl AppState {
    pub fn new(ctx: &egui::Context) -> Self {
        let (config, warning) = config::load();
        let folders = folders::user_folders();
        let selection = folders
            .iter()
            .find(|folder| folder.available)
            .map(|folder| Selection::Folder(folder.id))
            .unwrap_or(Selection::Folder(FolderId::Documents));
        let mut state = Self {
            config,
            folders,
            volumes: Vec::new(),
            volume_rx: None,
            last_volume_scan: Instant::now() - Duration::from_secs(30),
            volumes_ready: false,
            report: None,
            job: None,
            outcome: None,
            failure: None,
            flash: None,
            speed: Speed::default(),
            confirm_remove: None,
            history: history::load(),
            status_note: None,
            pending: None,
            view: AdvancedView::Tasks,
            selection,
            history_cursor: None,
            journal_cursor: None,
            period: Period::All,
            journal_level: JournalLevel::All,
            journal_query: String::new(),
            journal_dest: None,
            task_filter: TaskFilter::All,
            show_about: false,
            explorer_override: None,
            properties_override: None,
            journal_override: None,
            journal_height: 160.0,
            logo: theme::load_png(ctx, "orical-logo", include_bytes!("../assets/logo.png")),
            logo_small: theme::load_png(
                ctx,
                "orical-logo-small",
                include_bytes!("../assets/logo-small.png"),
            ),
        };
        state.ensure_selection();
        if let Some(text) = warning {
            state.set_flash(text, true);
        }
        state.kick_volumes();
        state
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        self.poll_volumes(ctx);
        self.poll_job(ctx);
        let copied = self.job.as_ref().and_then(|job| {
            (job.progress.phase_text() == "Copie")
                .then(|| job.progress.copied_bytes.load(Ordering::Relaxed))
        });
        if let Some(bytes) = copied {
            self.sample_speed(bytes);
        }
        if self.flash.as_ref().is_some_and(|flash| Instant::now() < flash.until) {
            ctx.request_repaint_after(Duration::from_millis(200));
        } else if self.flash.is_some() {
            self.flash = None;
        }
    }

    pub fn flash_text(&self) -> Option<(&str, bool)> {
        self.flash.as_ref().and_then(|flash| {
            (Instant::now() < flash.until).then_some((flash.text.as_str(), flash.error))
        })
    }

    pub fn set_mode(&mut self, mode: UiMode) {
        if self.config.ui_mode == mode {
            return;
        }
        self.config.ui_mode = mode;
        self.persist();
    }

    pub fn set_compare_mode(&mut self, mode: crate::model::CompareMode) {
        if self.job.is_some() || self.config.compare_mode == mode {
            return;
        }
        self.config.compare_mode = mode;
        self.report = None;
        self.persist();
    }

    pub fn set_threads(&mut self, threads: u8) {
        if self.job.is_some() {
            return;
        }
        let threads = threads.clamp(1, 8);
        if self.config.copy_threads == threads {
            return;
        }
        self.config.copy_threads = threads;
        self.persist();
    }

    pub fn toggle_panel(&mut self, which: &str, width: f32, height: f32) {
        match which {
            "explorer" => {
                let open = !self.explorer_shown(width);
                self.explorer_override = Some(open);
                self.config.explorer_collapsed = !open;
            }
            "properties" => {
                let open = !self.properties_shown(width);
                self.properties_override = Some(open);
                self.config.properties_collapsed = !open;
            }
            "journal" => {
                let open = !self.journal_shown(height);
                self.journal_override = Some(open);
                self.config.journal_collapsed = !open;
            }
            "detail" => {
                self.config.detail_collapsed = !self.config.detail_collapsed;
            }
            _ => return,
        }
        self.persist();
    }

    pub fn explorer_shown(&self, width: f32) -> bool {
        if let Some(open) = self.explorer_override {
            return open;
        }
        if width < 1060.0 {
            return false;
        }
        !self.config.explorer_collapsed
    }

    pub fn properties_shown(&self, width: f32) -> bool {
        if let Some(open) = self.properties_override {
            return open;
        }
        if width < 1200.0 {
            return false;
        }
        !self.config.properties_collapsed
    }

    pub fn journal_shown(&self, height: f32) -> bool {
        if let Some(open) = self.journal_override {
            return open;
        }
        if height < 700.0 {
            return false;
        }
        !self.config.journal_collapsed
    }

    fn set_flash(&mut self, text: impl Into<String>, error: bool) {
        self.flash = Some(Flash {
            text: text.into(),
            error,
            until: Instant::now() + Duration::from_secs(5),
        });
    }

    fn persist(&mut self) {
        if let Err(err) = config::save(&self.config) {
            self.set_flash(format!("Configuration non enregistrée : {err}"), true);
        }
    }

    fn ensure_selection(&mut self) {
        let valid = self
            .config
            .selected
            .as_ref()
            .is_some_and(|id| self.config.destinations.iter().any(|dest| dest.id() == *id));
        if !valid {
            self.config.selected = self.config.destinations.first().map(|dest| dest.id());
        }
    }

    pub fn active_folders(&self) -> Vec<(FolderId, std::path::PathBuf)> {
        self.folders
            .iter()
            .filter(|folder| folder.available && self.config.folder_enabled(folder.id))
            .map(|folder| (folder.id, folder.path.clone()))
            .collect()
    }

    pub fn checked_count(&self) -> usize {
        self.active_folders().len()
    }

    pub fn block_reason(&self) -> Option<String> {
        if self.job.is_some() {
            return Some("Une opération est déjà en cours.".into());
        }
        if self.active_folders().is_empty() {
            return Some("Sélectionnez au moins un dossier.".into());
        }
        let Some(id) = self.config.selected.as_ref() else {
            return Some("Ajoutez un disque de sauvegarde.".into());
        };
        let Some(dest) = self.config.destinations.iter().find(|dest| dest.id() == *id) else {
            return Some("Ajoutez un disque de sauvegarde.".into());
        };
        if !self.volumes_ready && dest.volume_guid.is_some() {
            return Some("Détection des disques…".into());
        }
        let resolved = volume::resolve(dest, &self.volumes);
        if !resolved.online {
            return Some(format!("Branchez le disque « {} ».", dest.title()));
        }
        if resolved.backup_root.is_none() {
            return Some("Dossier de sauvegarde introuvable.".into());
        }
        None
    }

    pub fn ready(&self) -> bool {
        self.block_reason().is_none()
    }

    pub fn selected_resolved(&self) -> Option<ResolvedDest> {
        let id = self.config.selected.as_ref()?;
        let dest = self.config.destinations.iter().find(|dest| dest.id() == *id)?;
        Some(volume::resolve(dest, &self.volumes))
    }

    pub fn selected_dest(&self) -> Option<&crate::model::Destination> {
        let id = self.config.selected.as_ref()?;
        self.config.destinations.iter().find(|dest| dest.id() == *id)
    }

    pub fn online_counts(&self) -> (usize, usize) {
        let mut online = 0;
        let mut offline = 0;
        for dest in &self.config.destinations {
            if volume::resolve(dest, &self.volumes).online {
                online += 1;
            } else {
                offline += 1;
            }
        }
        (online, offline)
    }

    fn kick_volumes(&mut self) {
        if self.volume_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new()
            .name("orical-volumes".into())
            .spawn(move || {
                let _ = tx.send(volume::list_local_volumes());
            });
        self.volume_rx = Some(rx);
        self.last_volume_scan = Instant::now();
    }

    fn poll_volumes(&mut self, ctx: &egui::Context) {
        let status = self.volume_rx.as_ref().map(|rx| rx.try_recv());
        match status {
            Some(Ok(volumes)) => {
                self.volume_rx = None;
                self.apply_volumes(volumes);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.volume_rx = None;
                self.volumes_ready = true;
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
            None if self.job.is_none() && self.last_volume_scan.elapsed() > Duration::from_secs(3) => {
                self.kick_volumes();
            }
            None => {}
        }
    }

    fn apply_volumes(&mut self, volumes: Vec<VolumeInfo>) {
        self.volumes = volumes;
        self.volumes_ready = true;
        let mut changed = false;
        for dest in &mut self.config.destinations {
            if let Some(volume) = self.volumes.iter().find(|volume| dest.matches_volume(volume)) {
                if dest.last_letter != volume.letter {
                    dest.last_letter = volume.letter.clone();
                    changed = true;
                }
                if dest.label.is_empty() && !volume.label.is_empty() {
                    dest.label = volume.label.clone();
                    changed = true;
                }
                let media = volume.media_label().to_string();
                if dest.media != media {
                    dest.media = media;
                    changed = true;
                }
            }
        }
        if changed {
            let _ = config::save(&self.config);
        }
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        loop {
            let event = match self.job.as_ref().map(|job| job.try_event()) {
                Some(Ok(Some(event))) => event,
                Some(Ok(None)) => break,
                Some(Err(())) => {
                    if self.failure.is_none() && self.outcome.is_none() {
                        let message = "Le fil de sauvegarde s'est arrêté.";
                        self.record_failure("echec", message);
                        self.failure = Some(message.into());
                    }
                    finished = true;
                    break;
                }
                None => break,
            };
            let kind = self.job.as_ref().map(|job| job.kind);
            match event {
                JobEvent::Report(report) => {
                    self.report = Some(report);
                    if kind == Some(JobKind::Compare) {
                        self.view = AdvancedView::Compare;
                        self.record_compare();
                        finished = true;
                        break;
                    }
                }
                JobEvent::Done(outcome) => {
                    self.record_done(&outcome);
                    self.outcome = Some(outcome);
                    self.failure = None;
                    finished = true;
                    break;
                }
                JobEvent::Failed(message) => {
                    let result = if message.contains("annulée") {
                        "annulee"
                    } else {
                        "echec"
                    };
                    self.record_failure(result, &message);
                    self.failure = Some(message);
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            self.job = None;
            self.pending = None;
        } else if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    pub fn start(&mut self, kind: JobKind) {
        if let Some(reason) = self.block_reason() {
            self.set_flash(reason, true);
            return;
        }
        let Some(id) = self.config.selected.clone() else {
            return;
        };
        let Some(dest) = self.config.destinations.iter().find(|dest| dest.id() == id).cloned() else {
            return;
        };
        let resolved = volume::resolve(&dest, &self.volumes);
        let Some(backup_root) = resolved.backup_root.clone() else {
            return;
        };
        let folders = self.active_folders();
        let folder_ids: Vec<FolderId> = folders.iter().map(|(id, _)| *id).collect();
        let mode = self.config.compare_mode;
        let existing = if kind == JobKind::Backup {
            self.report
                .clone()
                .filter(|report| report.matches(&backup_root, &folder_ids, mode))
        } else {
            None
        };
        self.outcome = None;
        self.failure = None;
        self.speed = Speed::default();
        self.confirm_remove = None;
        let started = SystemTime::now();
        self.pending = Some(PendingRun {
            started,
            started_iso: history::format_local_iso(started),
            kind,
            ui_mode: self.config.ui_mode,
            destination_id: dest.id(),
            destination_label: dest.title(),
            backup_root: util::display_path(&backup_root),
            folders: folder_ids,
        });
        if kind == JobKind::Compare {
            self.view = AdvancedView::Progress;
        }
        self.job = Some(job::spawn(JobRequest {
            kind,
            folders,
            backup_root,
            mode,
            threads: self.config.threads(),
            free_bytes: resolved.free_bytes,
            existing,
        }));
    }

    pub fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.progress.cancel.store(true, Ordering::Relaxed);
            job.progress.set_phase("Annulation");
        }
    }

    pub fn add_disk(&mut self) {
        if self.job.is_some() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title("Choisir l'emplacement de sauvegarde")
            .pick_folder()
        else {
            return;
        };
        match volume::create_destination(&path) {
            Ok(dest) => {
                let (id, message) = if let Some(index) = self
                    .config
                    .destinations
                    .iter()
                    .position(|item| item.same_volume(&dest))
                {
                    let existing = &mut self.config.destinations[index];
                    existing.relative_path = dest.relative_path;
                    existing.fallback_path = dest.fallback_path.clone();
                    existing.last_letter = dest.last_letter;
                    existing.label = dest.label;
                    existing.media = dest.media;
                    existing.filesystem = dest.filesystem;
                    existing.volume_serial = dest.volume_serial.or(existing.volume_serial);
                    existing.volume_guid = dest.volume_guid.or(existing.volume_guid.clone());
                    (existing.id(), "Emplacement de sauvegarde mis à jour.")
                } else {
                    let id = dest.id();
                    self.config.destinations.push(dest);
                    (id, "Disque de sauvegarde ajouté.")
                };
                self.config.selected = Some(id.clone());
                self.selection = Selection::Destination(id);
                self.report = None;
                self.confirm_remove = None;
                self.persist();
                self.set_flash(message, false);
                self.kick_volumes();
            }
            Err(message) => self.set_flash(message, true),
        }
    }

    pub fn toggle_folder(&mut self, id: FolderId) {
        if self.job.is_some() {
            return;
        }
        let enabled = !self.config.folder_enabled(id);
        self.config.set_folder(id, enabled);
        self.report = None;
        self.persist();
    }

    pub fn select_dest(&mut self, id: String) {
        if self.job.is_some() || self.config.selected.as_deref() == Some(id.as_str()) {
            self.confirm_remove = None;
            self.selection = Selection::Destination(id);
            return;
        }
        self.config.selected = Some(id.clone());
        self.selection = Selection::Destination(id);
        self.report = None;
        self.confirm_remove = None;
        self.persist();
    }

    pub fn remove_dest(&mut self, id: &str) {
        if self.job.is_some() {
            return;
        }
        self.config.destinations.retain(|dest| dest.id() != id);
        self.ensure_selection();
        self.report = None;
        self.confirm_remove = None;
        if let Selection::Destination(current) = &self.selection {
            if current == id {
                self.selection = self
                    .config
                    .selected
                    .clone()
                    .map(Selection::Destination)
                    .unwrap_or(Selection::Folder(FolderId::Documents));
            }
        }
        self.persist();
        self.set_flash(
            "Disque retiré de la liste. Les fichiers déjà copiés sont conservés.",
            false,
        );
    }

    pub fn open_backup_folder(&self) {
        let Some(root) = self.selected_resolved().and_then(|resolved| resolved.backup_root) else {
            return;
        };
        let _ = std::process::Command::new("explorer").arg(root).spawn();
    }

    pub fn open_journal_file(&self) {
        let path = history::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !path.exists() {
            let _ = std::fs::write(&path, "");
        }
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.display().to_string()])
            .spawn();
    }

    pub fn snapshot(&self) -> Option<LiveProgress> {
        let job = self.job.as_ref()?;
        let progress = &job.progress;
        let errors = progress.errors.lock().unwrap_or_else(|err| err.into_inner());
        let kept = errors.len() as u64;
        let total = progress.error_count.load(Ordering::Relaxed);
        Some(LiveProgress {
            phase: progress.phase_text(),
            current: progress.current_text(),
            seen: progress.files_seen.load(Ordering::Relaxed),
            copied: progress.copied_bytes.load(Ordering::Relaxed),
            total: progress.total_bytes.load(Ordering::Relaxed),
            files_done: progress.files_done.load(Ordering::Relaxed),
            files_total: progress.files_total.load(Ordering::Relaxed),
            errors: total,
            omitted: total.saturating_sub(kept),
            error_lines: errors
                .iter()
                .map(|err| (err.path.clone(), err.message.clone()))
                .collect(),
            elapsed: job.started.elapsed(),
        })
    }

    pub fn speed_ema(&self) -> Option<f64> {
        self.speed.ready.then_some(self.speed.ema)
    }

    pub fn sample_speed_public(&mut self, bytes: u64) {
        self.sample_speed(bytes);
    }

    fn sample_speed(&mut self, bytes: u64) {
        let elapsed = self.speed.last_at.elapsed().as_secs_f64();
        if elapsed < 0.3 {
            return;
        }
        let instant = bytes.saturating_sub(self.speed.last_bytes) as f64 / elapsed;
        self.speed.ema = if self.speed.ready {
            self.speed.ema * 0.65 + instant * 0.35
        } else {
            instant
        };
        self.speed.ready = true;
        self.speed.last_bytes = bytes;
        self.speed.last_at = Instant::now();
    }

    pub fn last_backup(&self) -> Option<&HistoryEntry> {
        self.history.iter().rev().find(|entry| entry.kind == "backup")
    }

    pub fn last_successful_backup(&self) -> Option<&HistoryEntry> {
        self.history.iter().rev().find(|entry| entry.kind == "backup" && history::backup_succeeded(&entry.result))
    }

    pub fn last_backup_for(&self, folder: FolderId, destination: &str) -> Option<&HistoryEntry> {
        history::latest_backup(&self.history, destination, folder.key(), false)
    }

    pub fn last_successful_backup_for(&self, folder: FolderId, destination: &str) -> Option<&HistoryEntry> {
        history::latest_backup(&self.history, destination, folder.key(), true)
    }

    pub fn status_title(&self) -> String {
        if let Some(job) = &self.job {
            return if job.kind == JobKind::Compare {
                "Comparaison en cours".into()
            } else {
                "Sauvegarde en cours".into()
            };
        }
        if self.config.destinations.is_empty() {
            return "Aucune destination".into();
        }
        if let Some(dest) = self.selected_dest() {
            let resolved = volume::resolve(dest, &self.volumes);
            if self.volumes_ready && !resolved.online {
                return "Destination hors ligne".into();
            }
        }
        let Some(last) = self.last_backup() else {
            return "Aucune sauvegarde enregistrée".into();
        };
        match last.result.as_str() {
            "avec_erreurs" | "echec" => "La dernière sauvegarde comporte des erreurs".into(),
            "annulee" => "Sauvegarde annulée".into(),
            "disque_plein" => "Disque plein lors de la dernière sauvegarde".into(),
            "reussie" | "deja_a_jour" => "Vos fichiers sont protégés".into(),
            _ => "Aucune sauvegarde enregistrée".into(),
        }
    }

    pub fn backups_newest_first(&self) -> Vec<&HistoryEntry> {
        self.history.iter().rev().collect()
    }

    fn record_done(&mut self, outcome: &CopyOutcome) {
        let result = if outcome.disk_full {
            "disque_plein"
        } else if outcome.cancelled {
            "annulee"
        } else if outcome.error_count > 0 {
            "avec_erreurs"
        } else if outcome.copied_files == 0 {
            "deja_a_jour"
        } else {
            "reussie"
        };
        let errors = outcome.errors.clone();
        let error_count = outcome.error_count;
        let copied_files = outcome.copied_files;
        let copied_bytes = outcome.copied_bytes;
        self.push_history(result, copied_files, copied_bytes, &errors, error_count);
    }

    fn record_compare(&mut self) {
        let error_count = self.report.as_ref().map(|report| report.error_count).unwrap_or(0);
        let errors: Vec<CopyError> = self
            .report
            .as_ref()
            .map(|report| {
                report
                    .errors
                    .iter()
                    .map(|issue| CopyError {
                        path: issue.path.clone(),
                        kind: crate::model::CopyErrorKind::Other,
                        message: issue.message.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let result = if error_count > 0 { "avec_erreurs" } else { "reussie" };
        self.push_history(result, 0, 0, &errors, error_count);
    }

    fn record_failure(&mut self, result: &str, message: &str) {
        let errors = vec![CopyError {
            path: String::new(),
            kind: crate::model::CopyErrorKind::Other,
            message: message.to_string(),
        }];
        self.push_history(result, 0, 0, &errors, 1);
    }

    fn push_history(&mut self, result: &str, copied_files: u64, copied_bytes: u64, errors: &[CopyError], error_count: u64) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let finished = SystemTime::now();
        let duration = finished
            .duration_since(pending.started)
            .map(|value| value.as_secs_f64())
            .unwrap_or(0.0);
        let (unchanged, new_count, modified, deleted) = self.report.as_ref().map(|report| {
            let new_count = report.categories.iter().map(|category| category.new_count).sum();
            let modified = report.categories.iter().map(|category| category.modified_count).sum();
            let deleted = report.categories.iter().map(|category| category.deleted_count).sum();
            (Some(report.unchanged), Some(new_count), Some(modified), Some(deleted))
        }).unwrap_or((None, None, None, None));
        let kept = errors.len() as u64;
        let entry = HistoryEntry {
            started_at: pending.started_iso.clone(),
            finished_at: history::format_local_iso(finished),
            duration_secs: duration,
            kind: match pending.kind {
                JobKind::Compare => "compare",
                JobKind::Backup => "backup",
            }
            .into(),
            ui_mode: pending.ui_mode.key().into(),
            destination_id: pending.destination_id.clone(),
            destination_label: pending.destination_label.clone(),
            backup_root: pending.backup_root.clone(),
            folders: pending.folders.iter().map(|id| id.key().to_string()).collect(),
            copied_files,
            copied_bytes,
            unchanged_files: unchanged,
            new_count,
            modified_count: modified,
            unchanged_count: unchanged,
            deleted_count: deleted,
            error_count,
            errors_omitted: error_count.saturating_sub(kept),
            errors: errors
                .iter()
                .map(|err| history::HistoryError {
                    path: err.path.clone(),
                    message: err.message.clone(),
                })
                .collect(),
            result: result.into(),
        };
        self.pending = None;
        if let Err(err) = history::append(&entry) {
            self.status_note = Some(format!("Historique non enregistré : {err}"));
        } else {
            self.history = history::load();
            self.status_note = None;
        }
    }
}

pub fn outcome_line(outcome: &CopyOutcome) -> String {
    if outcome.disk_full {
        "Disque plein. Les fichiers déjà écrits sont conservés.".into()
    } else if outcome.cancelled {
        "Annulée. Les fichiers déjà écrits sont conservés.".into()
    } else if outcome.copied_files == 0 && outcome.error_count == 0 {
        "Déjà à jour. Rien n'a changé à cet emplacement.".into()
    } else if outcome.error_count > 0 {
        format!(
            "{} fichiers mis à jour · {} erreurs",
            format_count(outcome.copied_files),
            format_count(outcome.error_count)
        )
    } else {
        format!(
            "{} fichiers mis à jour · {}",
            format_count(outcome.copied_files),
            format_bytes(outcome.copied_bytes)
        )
    }
}

pub fn media_phrase(media: &str) -> String {
    match media {
        "USB" | "Carte SD" => "disque externe".into(),
        "Disque" => "disque local".into(),
        "Dossier" => "dossier".into(),
        other => other.to_string(),
    }
}

pub fn destination_chain(state: &AppState, folder: crate::model::FolderId) -> String {
    let Some(dest) = state.selected_dest() else {
        return "—".into();
    };
    let title = dest.title();
    let middle = dest.relative_path.trim_matches(['\\', '/']);
    let middle = if middle.is_empty() {
        std::path::Path::new(&dest.fallback_path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        middle.to_string()
    };
    if middle.is_empty() {
        format!("{title} › {}", folder.backup_dirname())
    } else {
        format!("{title} › {middle} › {}", folder.backup_dirname())
    }
}

pub fn disk_heading(resolved: &ResolvedDest) -> String {
    if !resolved.online {
        return resolved.title.clone();
    }
    match resolved.letter.as_deref() {
        Some(letter) if !letter.is_empty() => format!("{letter} — {}", resolved.title),
        _ => resolved.title.clone(),
    }
}

pub fn used_percent(resolved: &ResolvedDest) -> Option<u32> {
    let (free, total) = (resolved.free_bytes?, resolved.total_bytes?);
    if total == 0 {
        return None;
    }
    Some(((total.saturating_sub(free)) as f32 / total as f32 * 100.0).round() as u32)
}

pub fn version_label() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}
