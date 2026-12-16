//! Interface : dossiers à gauche, disques à droite, réglages dans la barre.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, FontFamily, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, vec2};

use crate::config::{self, Config};
use crate::folders;
use crate::job::{self, JobEvent, JobKind, JobRequest, RunningJob};
use crate::model::{CompareReport, CopyOutcome, FolderId, UserFolder};
use crate::theme::{self, ButtonKind, ACCENT, BG, BORDER, DANGER, SURFACE, SURFACE_2, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::util::{display_path, ellipsize, format_bytes, format_count, format_eta, format_serial, format_speed};
use crate::volume::{self, ResolvedDest, VolumeInfo};

enum Screen {
    Home,
    Compare,
    Progress,
    Settings,
}

struct Flash {
    text: String,
    error: bool,
    until: Instant,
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

struct LiveProgress {
    phase: String,
    current: String,
    seen: u64,
    copied: u64,
    total: u64,
    files_done: u64,
    files_total: u64,
    errors: u64,
    error_lines: Vec<String>,
    elapsed: Duration,
}

pub struct OricalApp {
    config: Config,
    folders: Vec<UserFolder>,
    volumes: Vec<VolumeInfo>,
    volume_rx: Option<Receiver<Vec<VolumeInfo>>>,
    last_volume_scan: Instant,
    volumes_ready: bool,
    screen: Screen,
    report: Option<Arc<CompareReport>>,
    job: Option<RunningJob>,
    outcome: Option<CopyOutcome>,
    failure: Option<String>,
    flash: Option<Flash>,
    speed: Speed,
    confirm_remove: Option<String>,
    logo: egui::TextureHandle,
    logo_small: egui::TextureHandle,
}

impl OricalApp {
    pub fn new(ctx: &egui::Context) -> Self {
        let (config, warning) = config::load();
        let mut app = Self {
            config,
            folders: folders::user_folders(),
            volumes: Vec::new(),
            volume_rx: None,
            last_volume_scan: Instant::now() - Duration::from_secs(30),
            volumes_ready: false,
            screen: Screen::Home,
            report: None,
            job: None,
            outcome: None,
            failure: None,
            flash: None,
            speed: Speed::default(),
            confirm_remove: None,
            logo: load_logo(ctx, "orical-logo", include_bytes!("../assets/logo.png")),
            logo_small: load_logo(ctx, "orical-logo-small", include_bytes!("../assets/logo-small.png")),
        };
        app.ensure_selection();
        if let Some(text) = warning {
            app.set_flash(text, true);
        }
        app.kick_volumes();
        app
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

    fn active_folders(&self) -> Vec<(FolderId, std::path::PathBuf)> {
        self.folders
            .iter()
            .filter(|folder| folder.available && self.config.folder_enabled(folder.id))
            .map(|folder| (folder.id, folder.path.clone()))
            .collect()
    }

    fn block_reason(&self) -> Option<String> {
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

    fn ready(&self) -> bool {
        self.block_reason().is_none()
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
                    self.failure = Some("Le fil de sauvegarde s'est arrêté.".into());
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
                        self.screen = Screen::Compare;
                        finished = true;
                        break;
                    }
                }
                JobEvent::Done(outcome) => {
                    self.outcome = Some(outcome);
                    self.failure = None;
                    finished = true;
                    break;
                }
                JobEvent::Failed(message) => {
                    self.failure = Some(message);
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            self.job = None;
        } else if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn start(&mut self, kind: JobKind) {
        if let Some(reason) = self.block_reason() {
            self.set_flash(reason, true);
            return;
        }
        let Some(id) = self.config.selected.clone() else {
            return;
        };
        let Some(dest) = self.config.destinations.iter().find(|dest| dest.id() == id) else {
            return;
        };
        let resolved = volume::resolve(dest, &self.volumes);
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
        self.screen = if kind == JobKind::Backup {
            Screen::Home
        } else {
            Screen::Progress
        };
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

    fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.progress.cancel.store(true, Ordering::Relaxed);
            job.progress.set_phase("Annulation");
        }
    }

    fn add_disk(&mut self) {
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
                self.config.selected = Some(id);
                self.report = None;
                self.screen = Screen::Home;
                self.confirm_remove = None;
                self.persist();
                self.set_flash(message, false);
                self.kick_volumes();
            }
            Err(message) => self.set_flash(message, true),
        }
    }

    fn toggle_folder(&mut self, id: FolderId) {
        if self.job.is_some() {
            return;
        }
        let enabled = !self.config.folder_enabled(id);
        self.config.set_folder(id, enabled);
        self.report = None;
        self.persist();
    }

    fn select_dest(&mut self, id: String) {
        if self.job.is_some() || self.config.selected.as_deref() == Some(id.as_str()) {
            self.confirm_remove = None;
            return;
        }
        self.config.selected = Some(id);
        self.report = None;
        self.confirm_remove = None;
        self.persist();
    }

    fn remove_dest(&mut self, id: &str) {
        if self.job.is_some() {
            return;
        }
        self.config.destinations.retain(|dest| dest.id() != id);
        self.ensure_selection();
        self.report = None;
        self.confirm_remove = None;
        self.persist();
        self.set_flash(
            "Disque retiré de la liste. Les fichiers déjà copiés sont conservés.",
            false,
        );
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
}

impl eframe::App for OricalApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("nav")
            .exact_size(44.0)
            .frame(theme::bar_frame())
            .show_separator_line(true)
            .show(ui, |ui| self.nav_bar(ui));
        egui::Panel::bottom("status")
            .exact_size(36.0)
            .frame(theme::bar_frame())
            .show_separator_line(true)
            .show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default()
            .frame(theme::content_frame())
            .show(ui, |ui| self.body(ui));
    }
}

impl OricalApp {
    fn nav_bar(&mut self, ui: &mut egui::Ui) {
        let spare = ((ui.available_height() - 26.0).max(0.0)) / 2.0;
        ui.add_space(spare);
        ui.horizontal(|ui| {
            show_logo(ui, &self.logo_small, 26.0);
            ui.add_space(8.0);
            ui.label(RichText::new("ORICAL").size(15.0).color(TEXT).font(theme::title_font(15.0)));
            ui.add_space(6.0);
            ui.label(RichText::new("SAUVEGARDE").size(15.0).color(TEXT_DIM));
            ui.add_space(28.0);
            if theme::nav_tab(ui, "Accueil", matches!(self.screen, Screen::Home)).clicked() {
                self.screen = Screen::Home;
            }
            if theme::nav_tab(ui, "Réglages", matches!(self.screen, Screen::Settings)).clicked() {
                self.screen = Screen::Settings;
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let selected = self.active_folders().len();
            let total = self.folders.iter().filter(|folder| folder.available).count();
            theme::label(ui, &format!("{selected} / {total} dossiers"), 12.5, TEXT_DIM);
            ui.add_space(18.0);
            let middle = if let Some(reason) = self.block_reason() {
                reason
            } else if let Some(report) = &self.report {
                format!(
                    "{} fichiers à copier · {}",
                    format_count(report.total_files),
                    format_bytes(report.total_bytes)
                )
            } else {
                "Prêt".into()
            };
            theme::label(ui, &middle, 12.5, TEXT_DIM);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                theme::label(ui, self.config.compare_mode.label(), 12.5, TEXT_FAINT);
            });
        });
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        self.flash_banner(ui);
        match self.screen {
            Screen::Home => self.home(ui),
            Screen::Compare => self.compare(ui),
            Screen::Progress => self.progress(ui),
            Screen::Settings => self.settings(ui),
        }
    }

    fn flash_banner(&self, ui: &mut egui::Ui) {
        let Some(flash) = &self.flash else {
            return;
        };
        if Instant::now() >= flash.until {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let stroke = if flash.error { DANGER } else { ACCENT };
        ui.painter().rect_filled(rect, 8.0, SURFACE);
        ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, stroke), StrokeKind::Inside);
        ui.painter().text(
            rect.left_center() + vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            &flash.text,
            FontId::new(13.0, FontFamily::Proportional),
            TEXT,
        );
        ui.add_space(12.0);
    }

    fn home(&mut self, ui: &mut egui::Ui) {
        if self.config.destinations.is_empty() {
            self.empty_home(ui);
            return;
        }
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::label(ui, "Dossiers et disques", 13.0, TEXT_DIM);
            ui.add_space(12.0);
            if ui.available_width() > 860.0 {
                ui.columns(2, |columns| {
                    self.folder_column(&mut columns[0]);
                    self.disk_column(&mut columns[1]);
                });
            } else {
                self.folder_column(ui);
                ui.add_space(16.0);
                self.disk_column(ui);
            }
        });
    }

    fn empty_home(&mut self, ui: &mut egui::Ui) {
        let top = (ui.available_height() * 0.12).clamp(8.0, 80.0);
        ui.add_space(top);
        ui.vertical_centered(|ui| {
            show_logo(ui, &self.logo, 96.0);
            ui.add_space(16.0);
            ui.label(RichText::new("Orical Sauvegarde").size(34.0).color(TEXT).font(theme::title_font(34.0)));
            ui.add_space(4.0);
            ui.label(RichText::new("Sauvegarde offline de vos dossiers personnels").size(15.0).color(TEXT_DIM));
            ui.add_space(22.0);
            if theme::button(ui, "Ajouter un disque de sauvegarde", ButtonKind::Primary, self.job.is_none()).clicked() {
                self.add_disk();
            }
            ui.add_space(28.0);
        });
        self.folder_column(ui);
    }

    fn folder_column(&mut self, ui: &mut egui::Ui) {
        theme::label(ui, "DOSSIERS", 11.0, TEXT_FAINT);
        ui.add_space(8.0);
        let rows: Vec<_> = self
            .folders
            .iter()
            .map(|folder| {
                (
                    folder.id,
                    folder.id.label().to_string(),
                    display_path(&folder.path),
                    folder.available,
                    folder.available && self.config.folder_enabled(folder.id),
                )
            })
            .collect();
        let busy = self.job.is_some();
        for (id, label, path, available, enabled) in rows {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), if available && !busy { Sense::click() } else { Sense::hover() });
            ui.painter().rect_filled(rect, 8.0, if response.hovered() { SURFACE_2 } else { SURFACE });
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            paint_check(ui.painter(), rect.left_center() + vec2(16.0, 0.0), enabled && available);
            ui.painter().text(
                rect.left_top() + vec2(32.0, 5.0),
                Align2::LEFT_TOP,
                &label,
                FontId::new(13.5, FontFamily::Proportional),
                if available { TEXT } else { TEXT_FAINT },
            );
            let detail = if available { ellipsize(&path, 72) } else { "Introuvable".into() };
            ui.painter().text(
                rect.left_top() + vec2(32.0, 21.0),
                Align2::LEFT_TOP,
                detail,
                FontId::new(11.0, FontFamily::Proportional),
                TEXT_FAINT,
            );
            if available && !busy && response.clicked() {
                self.toggle_folder(id);
            }
            ui.add_space(4.0);
        }
    }

    fn disk_column(&mut self, ui: &mut egui::Ui) {
        theme::label(ui, "DISQUES DE SAUVEGARDE", 11.0, TEXT_FAINT);
        ui.add_space(8.0);
        let cards: Vec<_> = self
            .config
            .destinations
            .iter()
            .map(|dest| {
                let resolved = volume::resolve(dest, &self.volumes);
                let selected = self.config.selected.as_deref() == Some(dest.id().as_str());
                (dest.clone(), resolved, selected)
            })
            .collect();
        let confirm = self.confirm_remove.clone();
        let busy = self.job.is_some();
        let detecting = !self.volumes_ready;
        for (dest, resolved, selected) in cards {
            self.disk_card(ui, &dest, &resolved, selected, detecting, busy, confirm.as_deref());
            ui.add_space(8.0);
        }
        ui.add_space(6.0);
        if theme::button(ui, "Ajouter un disque", ButtonKind::Ghost, !busy).clicked() {
            self.add_disk();
        }
    }

    fn disk_card(
        &mut self,
        ui: &mut egui::Ui,
        dest: &crate::model::Destination,
        resolved: &ResolvedDest,
        selected: bool,
        detecting: bool,
        busy: bool,
        confirm: Option<&str>,
    ) {
        let running = selected && busy;
        let height = if selected { 178.0 } else { 132.0 };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let stroke = if selected {
            Color32::from_rgb(0xC4, 0xC4, 0xC8)
        } else {
            BORDER
        };
        ui.painter().rect_filled(rect, 10.0, SURFACE);
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0, stroke), StrokeKind::Inside);
        let online = resolved.online;
        let status = if detecting && dest.volume_guid.is_some() && !online {
            "Détection…"
        } else if online {
            resolved.letter.as_deref().unwrap_or("Connecté")
        } else {
            "Déconnecté"
        };
        ui.painter().text(
            rect.left_top() + vec2(16.0, 14.0),
            Align2::LEFT_TOP,
            &resolved.title,
            theme::title_font(16.0),
            TEXT,
        );
        ui.painter().text(
            rect.right_top() + vec2(-16.0, 16.0),
            Align2::RIGHT_TOP,
            status,
            FontId::new(13.0, FontFamily::Proportional),
            if online { TEXT } else { TEXT_FAINT },
        );
        let media = if resolved.filesystem.is_empty() {
            resolved.media.clone()
        } else {
            format!("{} · {}", resolved.media, resolved.filesystem)
        };
        ui.painter().text(
            rect.left_top() + vec2(16.0, 40.0),
            Align2::LEFT_TOP,
            media,
            FontId::new(12.5, FontFamily::Proportional),
            TEXT_DIM,
        );
        let path = resolved
            .backup_root
            .as_ref()
            .map(|path| display_path(path))
            .unwrap_or_else(|| {
                if dest.last_letter.is_empty() {
                    dest.fallback_path.clone()
                } else {
                    format!("{}\\{}", dest.last_letter, resolved.relative_path)
                }
            });
        ui.painter().text(
            rect.left_top() + vec2(16.0, 60.0),
            Align2::LEFT_TOP,
            ellipsize(&path, 64),
            FontId::new(12.0, FontFamily::Proportional),
            TEXT_FAINT,
        );
        let live = if running { self.snapshot() } else { None };
        if let Some(live) = live.as_ref() {
            self.paint_copy_bar(ui, rect, live);
        } else if let (Some(free), Some(total)) = (resolved.free_bytes, resolved.total_bytes) {
            let bar = Rect::from_min_size(rect.left_top() + vec2(16.0, 82.0), vec2((rect.width() - 32.0).max(40.0), 6.0));
            ui.painter().rect_filled(bar, 3.0, SURFACE_2);
            let used = if total == 0 { 0.0 } else { 1.0 - (free as f32 / total as f32) };
            let mut fill = bar;
            fill.set_right(bar.left() + bar.width() * used.clamp(0.0, 1.0));
            if fill.width() > 1.0 {
                ui.painter().rect_filled(fill, 3.0, color32_used());
            }
            ui.painter().text(
                rect.left_top() + vec2(16.0, 94.0),
                Align2::LEFT_TOP,
                format!("{} libres", format_bytes(free)),
                FontId::new(12.0, FontFamily::Proportional),
                TEXT_DIM,
            );
        }
        if selected && live.is_none() {
            let (note, color) = if let Some(message) = &self.failure {
                (message.clone(), DANGER)
            } else if let Some(outcome) = &self.outcome {
                (outcome_line(outcome), TEXT_DIM)
            } else {
                (
                    "Seuls les fichiers nouveaux ou modifiés sont copiés.".into(),
                    TEXT_DIM,
                )
            };
            ui.painter().text(
                rect.left_top() + vec2(16.0, 116.0),
                Align2::LEFT_TOP,
                ellipsize(&note, 72),
                FontId::new(12.0, FontFamily::Proportional),
                color,
            );
        } else if let Some(serial) = resolved.serial.filter(|_| !selected) {
            ui.painter().text(
                rect.left_bottom() + vec2(16.0, -18.0),
                Align2::LEFT_BOTTOM,
                format!("Identifiant {}", format_serial(serial)),
                FontId::new(11.5, FontFamily::Proportional),
                TEXT_FAINT,
            );
        }
        let id = resolved.id.clone();
        let remove_rect = Rect::from_min_size(rect.right_bottom() + vec2(-118.0, -40.0), vec2(102.0, 28.0));
        let remove = ui.interact(remove_rect, ui.scope_id().with((&id, "remove")), Sense::click());
        let confirming = confirm == Some(id.as_str());
        let remove_label = if running {
            "Annuler"
        } else if confirming {
            "Confirmer"
        } else {
            "Retirer"
        };
        ui.painter().rect_filled(remove_rect, 6.0, if remove.hovered() { SURFACE_2 } else { BG });
        ui.painter().rect_stroke(
            remove_rect,
            6.0,
            Stroke::new(1.0, if running || confirming { DANGER } else { BORDER }),
            StrokeKind::Inside,
        );
        ui.painter().text(
            remove_rect.center(),
            Align2::CENTER_CENTER,
            remove_label,
            FontId::new(12.0, FontFamily::Proportional),
            if running || confirming { DANGER } else { TEXT_DIM },
        );
        let update_rect = Rect::from_min_size(rect.left_bottom() + vec2(16.0, -40.0), vec2(132.0, 28.0));
        let can_update = selected && !busy && online;
        let update = if can_update {
            Some(ui.interact(update_rect, ui.scope_id().with((&id, "update")), Sense::click()))
        } else {
            None
        };
        if let Some(update) = update.as_ref() {
            ui.painter().rect_filled(update_rect, 6.0, if update.hovered() { theme::ACCENT_HOVER } else { ACCENT });
            ui.painter().text(
                update_rect.center(),
                Align2::CENTER_CENTER,
                "Mettre à jour",
                FontId::new(12.0, FontFamily::Proportional),
                TEXT,
            );
        }
        if running && remove.clicked() {
            self.cancel();
        } else if remove.clicked() && !busy {
            if confirming {
                self.remove_dest(&id);
            } else {
                self.confirm_remove = Some(id);
            }
        } else if can_update && update.as_ref().is_some_and(|update| update.clicked()) {
            self.start(JobKind::Backup);
        } else if response.clicked() && !remove.hovered() && update.as_ref().is_none_or(|update| !update.hovered()) && !busy {
            self.select_dest(id);
        }
    }

    fn snapshot(&self) -> Option<LiveProgress> {
        let job = self.job.as_ref()?;
        let progress = &job.progress;
        Some(LiveProgress {
            phase: progress.phase_text(),
            current: progress.current_text(),
            seen: progress.files_seen.load(Ordering::Relaxed),
            copied: progress.copied_bytes.load(Ordering::Relaxed),
            total: progress.total_bytes.load(Ordering::Relaxed),
            files_done: progress.files_done.load(Ordering::Relaxed),
            files_total: progress.files_total.load(Ordering::Relaxed),
            errors: progress.error_count.load(Ordering::Relaxed),
            error_lines: Vec::new(),
            elapsed: job.started.elapsed(),
        })
    }

    fn paint_copy_bar(&self, ui: &egui::Ui, rect: Rect, live: &LiveProgress) {
        let bar = Rect::from_min_size(
            rect.left_top() + vec2(16.0, 84.0),
            vec2((rect.width() - 32.0).max(40.0), 8.0),
        );
        ui.painter().rect_filled(bar, 4.0, SURFACE_2);
        let fraction = if live.total == 0 {
            0.0
        } else {
            (live.copied as f32 / live.total as f32).clamp(0.0, 1.0)
        };
        let mut fill = bar;
        fill.set_right(bar.left() + bar.width() * fraction);
        if fill.width() > 1.0 {
            ui.painter().rect_filled(fill, 4.0, ACCENT);
        }
        let status = if live.total == 0 {
            format!("{} · {} fichiers lus", live.phase, format_count(live.seen))
        } else {
            let percent = (fraction * 100.0).round() as u32;
            let eta = if self.speed.ready && self.speed.ema > 1.0 {
                format_eta(live.total.saturating_sub(live.copied) as f64 / self.speed.ema)
            } else {
                "calcul…".into()
            };
            format!(
                "{percent} % · {} / {} · {} · reste {eta}",
                format_count(live.files_done),
                format_count(live.files_total),
                format_speed(self.speed.ema),
                eta = eta
            )
        };
        ui.painter().text(
            rect.left_top() + vec2(16.0, 98.0),
            Align2::LEFT_TOP,
            ellipsize(&status, 64),
            FontId::new(12.0, FontFamily::Proportional),
            TEXT_DIM,
        );
        if !live.current.is_empty() {
            ui.painter().text(
                rect.left_top() + vec2(16.0, 116.0),
                Align2::LEFT_TOP,
                ellipsize(&live.current, 64),
                FontId::new(11.5, FontFamily::Proportional),
                TEXT_FAINT,
            );
        }
    }

    fn compare(&mut self, ui: &mut egui::Ui) {
        let Some(report) = self.report.clone() else {
            self.center_message(
                ui,
                "Aucune comparaison",
                "Choisissez les dossiers et un disque, puis lancez la comparaison.",
            );
            ui.vertical_centered(|ui| {
                if theme::button(ui, "Comparer", ButtonKind::Primary, self.ready()).clicked() {
                    self.start(JobKind::Compare);
                }
            });
            return;
        };
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::label(
                ui,
                &format!(
                    "{} · {}",
                    report.mode.label(),
                    display_path(&report.backup_root)
                ),
                13.0,
                TEXT_DIM,
            );
            ui.add_space(8.0);
            theme::strong(
                ui,
                &format!(
                    "{} fichiers · {} à copier",
                    format_count(report.total_files),
                    format_bytes(report.total_bytes)
                ),
                26.0,
                TEXT,
            );
            ui.add_space(6.0);
            theme::label(
                ui,
                "Les fichiers présents seulement sur le disque ne sont pas supprimés.",
                13.0,
                TEXT_DIM,
            );
            ui.add_space(16.0);
            ui.columns(4, |columns| {
                stat(&mut columns[0], "Nouveaux", &sum_new(&report), &format_bytes(sum_new_bytes(&report)));
                stat(&mut columns[1], "Modifiés", &sum_modified(&report), &format_bytes(sum_modified_bytes(&report)));
                stat(&mut columns[2], "Inchangés", &format_count(report.unchanged), "déjà à jour");
                stat(&mut columns[3], "Sur le disque seul", &format_count(report.deleted), "conservés");
            });
            ui.add_space(18.0);
            for category in &report.categories {
                category_block(ui, category);
                ui.add_space(8.0);
            }
            if report.error_count > 0 {
                ui.add_space(8.0);
                theme::label(
                    ui,
                    &format!("{} dossiers ou fichiers n'ont pas pu être lus.", format_count(report.error_count)),
                    13.0,
                    DANGER,
                );
                for issue in report.errors.iter().take(4) {
                    theme::label(
                        ui,
                        &format!("{} — {}", ellipsize(&issue.path, 72), issue.message),
                        12.0,
                        TEXT_DIM,
                    );
                }
            }
            ui.add_space(16.0);
            let can_copy = self.ready() && report.total_files > 0;
            if theme::button(
                ui,
                if report.total_files == 0 { "Déjà à jour" } else { "Lancer la sauvegarde" },
                ButtonKind::Primary,
                can_copy || (self.ready() && report.total_files == 0),
            )
            .clicked()
            {
                self.start(JobKind::Backup);
            }
        });
    }

    fn progress(&mut self, ui: &mut egui::Ui) {
        let live = self.job.as_ref().map(|job| {
            let progress = &job.progress;
            let errors = progress.errors.lock().unwrap_or_else(|err| err.into_inner());
            LiveProgress {
                phase: progress.phase_text(),
                current: progress.current_text(),
                seen: progress.files_seen.load(Ordering::Relaxed),
                copied: progress.copied_bytes.load(Ordering::Relaxed),
                total: progress.total_bytes.load(Ordering::Relaxed),
                files_done: progress.files_done.load(Ordering::Relaxed),
                files_total: progress.files_total.load(Ordering::Relaxed),
                errors: progress.error_count.load(Ordering::Relaxed),
                error_lines: errors.iter().take(6).map(|err| format!("{} — {}", err.message, ellipsize(&err.path, 70))).collect(),
                elapsed: job.started.elapsed(),
            }
        });
        if let Some(live) = live {
            if live.phase == "Copie" {
                self.sample_speed(live.copied);
            }
            self.draw_live(ui, &live);
            return;
        }
        if let Some(failure) = self.failure.clone() {
            self.center_message(ui, "Sauvegarde interrompue", &failure);
            ui.vertical_centered(|ui| {
                if theme::button(ui, "Retour à l'accueil", ButtonKind::Ghost, true).clicked() {
                    self.failure = None;
                    self.screen = Screen::Home;
                }
            });
            return;
        }
        if let Some(outcome) = self.outcome.clone() {
            let title = if outcome.disk_full {
                "Disque plein"
            } else if outcome.cancelled {
                "Sauvegarde annulée"
            } else if outcome.error_count > 0 {
                "Sauvegarde terminée avec des erreurs"
            } else if outcome.copied_files == 0 {
                "Déjà à jour"
            } else {
                "Sauvegarde terminée"
            };
            let detail = format!(
                "{} fichiers copiés · {} · {} erreurs. Attendez quelques secondes avant de retirer le disque.",
                format_count(outcome.copied_files),
                format_bytes(outcome.copied_bytes),
                format_count(outcome.error_count)
            );
            self.center_message(ui, title, &detail);
            if outcome.error_count > 0 {
                ui.add_space(8.0);
                for error in outcome.errors.iter().take(6) {
                    theme::label(ui, &format!("{} — {}", error.message, ellipsize(&error.path, 80)), 12.5, TEXT_DIM);
                }
            }
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                if theme::button(ui, "Retour à l'accueil", ButtonKind::Primary, true).clicked() {
                    self.screen = Screen::Home;
                }
            });
            return;
        }
        self.center_message(ui, "Aucune sauvegarde en cours", "Lancez une comparaison ou une sauvegarde depuis l'accueil.");
    }

    fn draw_live(&mut self, ui: &mut egui::Ui, live: &LiveProgress) {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(&live.phase).size(28.0).color(TEXT).font(theme::title_font(28.0)));
        });
        ui.add_space(18.0);
        let fraction = if live.total == 0 { 0.0 } else { live.copied as f32 / live.total as f32 };
        ui.add(
            egui::ProgressBar::new(fraction)
                .fill(ACCENT)
                .desired_height(10.0)
                .corner_radius(5)
                .animate(live.total == 0),
        );
        ui.add_space(14.0);
        if live.total > 0 {
            let percent = (fraction * 100.0).round() as u32;
            let eta = if self.speed.ready && self.speed.ema > 1.0 {
                format_eta(live.total.saturating_sub(live.copied) as f64 / self.speed.ema)
            } else {
                "Calcul…".into()
            };
            ui.horizontal(|ui| {
                theme::label(ui, &format!("{percent} %"), 20.0, TEXT);
                ui.add_space(16.0);
                theme::label(ui, &format_speed(self.speed.ema), 14.0, TEXT_DIM);
                ui.add_space(16.0);
                theme::label(ui, &format!("reste {eta}"), 14.0, TEXT_DIM);
                ui.add_space(16.0);
                theme::label(ui, &format!("écoulé {}", format_eta(live.elapsed.as_secs_f64())), 14.0, TEXT_DIM);
            });
            ui.add_space(6.0);
            theme::label(
                ui,
                &format!(
                    "{} / {} fichiers · {} / {}",
                    format_count(live.files_done),
                    format_count(live.files_total),
                    format_bytes(live.copied),
                    format_bytes(live.total)
                ),
                13.0,
                TEXT_DIM,
            );
        } else {
            theme::label(
                ui,
                &format!(
                    "{} fichiers lus · écoulé {}",
                    format_count(live.seen),
                    format_eta(live.elapsed.as_secs_f64())
                ),
                14.0,
                TEXT_DIM,
            );
        }
        ui.add_space(10.0);
        if !live.current.is_empty() {
            theme::label(ui, &ellipsize(&live.current, 96), 13.0, TEXT_FAINT);
        }
        if live.errors > 0 {
            ui.add_space(12.0);
            theme::label(ui, &format!("{} erreurs, la copie continue.", format_count(live.errors)), 13.0, DANGER);
            for line in &live.error_lines {
                theme::label(ui, line, 12.0, TEXT_DIM);
            }
        }
        ui.add_space(22.0);
        if theme::button(ui, "Annuler", ButtonKind::Danger, true).clicked() {
            self.cancel();
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let busy = self.job.is_some();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::label(ui, "MÉTHODE DE COMPARAISON", 11.0, TEXT_FAINT);
            ui.add_space(8.0);
            let mode = self.config.compare_mode;
            if mode_card(ui, "Taille et date", "Rapide. Adapté aux clés USB et aux gros dossiers de photos.", mode == crate::model::CompareMode::SizeDate).clicked() && !busy {
                self.config.compare_mode = crate::model::CompareMode::SizeDate;
                self.report = None;
                self.persist();
            }
            ui.add_space(8.0);
            if mode_card(ui, "Empreinte BLAKE3", "Plus stricte : le contenu est vérifié quand la taille est identique. Plus lent.", mode == crate::model::CompareMode::Blake3).clicked() && !busy {
                self.config.compare_mode = crate::model::CompareMode::Blake3;
                self.report = None;
                self.persist();
            }
            ui.add_space(22.0);
            theme::label(ui, "COPIE", 11.0, TEXT_FAINT);
            ui.add_space(8.0);
            let mut threads = i32::from(self.config.copy_threads);
            let response = ui.add(egui::Slider::new(&mut threads, 1..=8).text("fils de copie"));
            if response.changed() && !busy {
                self.config.copy_threads = threads.clamp(1, 8) as u8;
                self.persist();
            }
            ui.add_space(6.0);
            theme::label(
                ui,
                "4 fils conviennent à un disque externe. Les gros fichiers restent limités à deux copies simultanées.",
                13.0,
                TEXT_DIM,
            );
            ui.add_space(18.0);
            theme::label(
                ui,
                "La sauvegarde ne supprime jamais un fichier déjà présent sur le disque.",
                13.0,
                TEXT_DIM,
            );
            ui.add_space(8.0);
            theme::label(
                ui,
                &format!("Configuration : {}", display_path(&config::config_path())),
                12.0,
                TEXT_FAINT,
            );
        });
    }

    fn center_message(&self, ui: &mut egui::Ui, title: &str, detail: &str) {
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            show_logo(ui, &self.logo, 72.0);
            ui.add_space(12.0);
            ui.label(RichText::new(title).size(26.0).color(TEXT).font(theme::title_font(26.0)));
            ui.add_space(6.0);
            ui.label(RichText::new(detail).size(14.0).color(TEXT_DIM));
        });
        ui.add_space(16.0);
    }
}

fn load_logo(ctx: &egui::Context, name: &str, png: &[u8]) -> egui::TextureHandle {
    let icon = eframe::icon_data::from_png_bytes(png).expect(name);
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

fn show_logo(ui: &mut egui::Ui, texture: &egui::TextureHandle, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn stat(ui: &mut egui::Ui, title: &str, value: &str, detail: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, SURFACE);
    ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let origin = rect.left_top() + vec2(14.0, 12.0);
    ui.painter().text(origin, Align2::LEFT_TOP, title, FontId::new(12.0, FontFamily::Proportional), TEXT_DIM);
    ui.painter().text(origin + vec2(0.0, 24.0), Align2::LEFT_TOP, value, theme::title_font(24.0), TEXT);
    ui.painter().text(origin + vec2(0.0, 58.0), Align2::LEFT_TOP, detail, FontId::new(12.0, FontFamily::Proportional), TEXT_FAINT);
}

fn category_block(ui: &mut egui::Ui, category: &crate::model::CategoryReport) {
    let samples = category.samples_new.len() + category.samples_modified.len() + category.samples_deleted.len();
    let height = if samples == 0 { 64.0 } else { 64.0 + (samples.min(6) as f32 * 16.0) + 8.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, SURFACE);
    ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let title = if category.available {
        category.folder.label()
    } else {
        category.folder.label()
    };
    ui.painter().text(
        rect.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        title,
        FontId::new(15.0, FontFamily::Proportional),
        TEXT,
    );
    let summary = if !category.note.is_empty() {
        category.note.clone()
    } else if !category.available {
        "Dossier indisponible".into()
    } else {
        format!(
            "{} nouveaux · {} modifiés · {} inchangés · {} seulement sur le disque",
            format_count(category.new_count),
            format_count(category.modified_count),
            format_count(category.unchanged),
            format_count(category.deleted_count)
        )
    };
    ui.painter().text(
        rect.left_top() + vec2(14.0, 34.0),
        Align2::LEFT_TOP,
        summary,
        FontId::new(12.5, FontFamily::Proportional),
        TEXT_DIM,
    );
    let mut y = 58.0;
    for line in category.samples_new.iter().take(2).chain(category.samples_modified.iter().take(2)).chain(category.samples_deleted.iter().take(2)) {
        ui.painter().text(
            rect.left_top() + vec2(14.0, y),
            Align2::LEFT_TOP,
            ellipsize(line, 90),
            FontId::new(12.0, FontFamily::Proportional),
            TEXT_FAINT,
        );
        y += 16.0;
    }
}

fn mode_card(ui: &mut egui::Ui, title: &str, detail: &str, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().min(560.0), 52.0), Sense::click());
    let stroke = if active {
        Color32::from_rgb(0xC4, 0xC4, 0xC8)
    } else {
        BORDER
    };
    ui.painter().rect_filled(rect, 8.0, if response.hovered() { SURFACE_2 } else { SURFACE });
    ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, stroke), StrokeKind::Inside);
    ui.painter().text(rect.left_top() + vec2(14.0, 8.0), Align2::LEFT_TOP, title, FontId::new(13.5, FontFamily::Proportional), TEXT);
    ui.painter().text(rect.left_top() + vec2(14.0, 28.0), Align2::LEFT_TOP, detail, FontId::new(12.0, FontFamily::Proportional), TEXT_DIM);
    response
}

fn paint_check(painter: &egui::Painter, center: Pos2, on: bool) {
    let rect = Rect::from_center_size(center, vec2(13.0, 13.0));
    if on {
        painter.rect_stroke(rect, 3.0, Stroke::new(1.0, TEXT), StrokeKind::Inside);
        painter.line_segment([center + vec2(-3.2, 0.2), center + vec2(-0.8, 2.6)], Stroke::new(1.4, TEXT));
        painter.line_segment([center + vec2(-0.8, 2.6), center + vec2(3.6, -2.4)], Stroke::new(1.4, TEXT));
    } else {
        painter.rect_stroke(rect, 3.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    }
}

fn sum_new(report: &CompareReport) -> String {
    format_count(report.categories.iter().map(|category| category.new_count).sum())
}
fn sum_new_bytes(report: &CompareReport) -> u64 {
    report.categories.iter().map(|category| category.new_bytes).sum()
}
fn sum_modified(report: &CompareReport) -> String {
    format_count(report.categories.iter().map(|category| category.modified_count).sum())
}
fn sum_modified_bytes(report: &CompareReport) -> u64 {
    report.categories.iter().map(|category| category.modified_bytes).sum()
}

fn outcome_line(outcome: &CopyOutcome) -> String {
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

fn color32_used() -> egui::Color32 {
    egui::Color32::from_rgb(0x3A, 0x3A, 0x3A)
}
