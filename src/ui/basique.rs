//! Mode Basique : une colonne, les dossiers et les destinations.

use egui::{Align2, CornerRadius, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::job::JobKind;
use crate::model::FolderId;
use crate::state::{self, AppState, outcome_line};
use crate::theme::{self, ACCENT, HAIRLINE, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::util::{display_path, format_bytes, format_count, format_eta, format_speed};
use crate::volume;

use super::widgets::{self, ButtonStyle};

pub fn view(ui: &mut Ui, state: &mut AppState) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let viewport = ui.clip_rect().width();
        let content_w = (viewport - 32.0).clamp(280.0, 880.0);
        let side = ((viewport - content_w) * 0.5).max(0.0);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(content_w);
                column(ui, state, content_w);
            });
        });
        ui.add_space(32.0);
    });
}

fn column(ui: &mut Ui, state: &mut AppState, width: f32) {
    state_card(ui, state, width);
    ui.add_space(16.0);
    ui.label(theme::section("Dossiers sauvegardés"));
    ui.add_space(8.0);
    folders(ui, state, width);
    ui.add_space(16.0);
    ui.label(theme::section("Destinations"));
    ui.add_space(8.0);
    destinations(ui, state, width);
}

fn state_card(ui: &mut Ui, state: &mut AppState, width: f32) {
    let stacked = width < 760.0;
    let inner_w = (width - 48.0).max(160.0);
    let button_label = if state.job.is_some() { "Annuler" } else { "Sauvegarder maintenant" };
    let button_w = if stacked {
        inner_w
    } else {
        (widgets::text_width(ui, button_label, theme::medium(13.0)) + 28.0).clamp(160.0, inner_w)
    };
    let text_w = if stacked {
        (inner_w - 48.0 - 16.0).max(80.0)
    } else {
        (inner_w - 48.0 - 16.0 - button_w - 16.0).max(80.0)
    };
    let title_size = if stacked || text_w < 420.0 { 22.0 } else { 28.0 };
    let title = ui.painter().layout(state.status_title(), theme::bold(title_size), TEXT, text_w);
    let last = state
        .last_successful_backup()
        .map(|entry| crate::history::format_recent(&entry.finished_at))
        .unwrap_or_else(|| "aucune".into());
    let attempt = state.last_backup().filter(|entry| !crate::history::backup_succeeded(&entry.result)).map(|entry| {
        format!("{} {}", attempt_word(&entry.result), crate::history::format_recent(&entry.finished_at))
    });
    let meta_label = "Dernière sauvegarde : ";
    let meta_w = widgets::text_width(ui, meta_label, theme::regular(13.0));
    let last_w = widgets::text_width(ui, &last, theme::medium(13.0));
    let meta_wrap = meta_w + last_w > text_w;
    let reason = if state.job.is_none() { state.block_reason() } else { None };
    let mut text_h = 16.0 + 6.0 + title.size().y + 8.0 + if meta_wrap { 36.0 } else { 18.0 } + if attempt.is_some() { 18.0 } else { 0.0 };
    if state.job.is_some() {
        text_h += 52.0;
    } else if state.failure.is_some() || state.outcome.is_some() {
        text_h += 26.0;
    }
    let button_h = 32.0 + if reason.is_some() { 22.0 } else { 0.0 };
    let height = if stacked {
        16.0 + text_h + 12.0 + button_h + 16.0
    } else {
        (16.0 + text_h + 16.0).max(16.0 + 8.0 + button_h + 16.0)
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    super::card_stroke(ui, rect, false);
    widgets::accent_rule(ui, Rect::from_min_size(rect.left_top(), vec2(rect.width(), 2.0)));
    let inner = rect.shrink2(vec2(24.0, 16.0));
    let painter = ui.painter().with_clip_rect(rect);
    let icon = Rect::from_min_size(inner.left_top(), vec2(48.0, 48.0));
    if state.config.destinations.is_empty() {
        painter.image(
            state.logo.id(),
            icon,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        painter.rect_filled(icon, CornerRadius::same(theme::RADIUS_CARD), theme::SURFACE);
        painter.rect_stroke(icon, CornerRadius::same(theme::RADIUS_CARD), Stroke::new(1.0, theme::BORDER), StrokeKind::Inside);
        widgets::icon_shield(ui, Rect::from_center_size(icon.center(), vec2(24.0, 24.0)), TEXT);
    }

    let text_left = icon.right() + 16.0;
    let mut y = inner.top();
    painter.text(egui::pos2(text_left, y), Align2::LEFT_TOP, "ÉTAT DES SAUVEGARDES", theme::semibold(11.0), ACCENT);
    y += 18.0;
    let title_h = title.size().y;
    painter.galley(egui::pos2(text_left, y), title, TEXT);
    y += title_h + 8.0;
    painter.text(egui::pos2(text_left, y), Align2::LEFT_TOP, meta_label, theme::regular(13.0), TEXT_DIM);
    if meta_wrap {
        y += 18.0;
        painter.text(
            egui::pos2(text_left, y),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, &last, theme::medium(13.0), text_w),
            theme::medium(13.0),
            TEXT,
        );
    } else {
        painter.text(egui::pos2(text_left + meta_w, y), Align2::LEFT_TOP, &last, theme::medium(13.0), TEXT);
    }
    y += 18.0;
    if let Some(attempt) = &attempt {
        painter.text(
            egui::pos2(text_left, y),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, attempt, theme::regular(12.0), text_w),
            theme::regular(12.0),
            TEXT_DIM,
        );
        y += 18.0;
    }

    if let Some(live) = state.snapshot() {
        let fraction = if live.total == 0 { 0.0 } else { live.copied as f32 / live.total as f32 };
        let bar = Rect::from_min_size(egui::pos2(text_left, y), vec2(text_w, 6.0));
        widgets::track_bar(ui, bar, fraction);
        y += 10.0;
        let eta = state
            .speed_ema()
            .filter(|speed| *speed > 1.0)
            .map(|speed| format_eta(live.total.saturating_sub(live.copied) as f64 / speed))
            .unwrap_or_else(|| "calcul…".into());
        let line = if live.total == 0 {
            format!("{} · {} fichiers lus", live.phase, format_count(live.seen))
        } else {
            format!(
                "{} · {} % · {} / {} · {} · reste {}",
                live.phase,
                (fraction * 100.0).round() as u32,
                format_count(live.files_done),
                format_count(live.files_total),
                format_speed(state.speed_ema().unwrap_or(0.0)),
                eta
            )
        };
        painter.text(
            egui::pos2(text_left, y),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, &line, theme::regular(12.0), text_w),
            theme::regular(12.0),
            TEXT_DIM,
        );
        if !live.current.is_empty() {
            painter.text(
                egui::pos2(text_left, y + 16.0),
                Align2::LEFT_TOP,
                widgets::ellipsize_to(ui, &live.current, theme::mono(12.0), text_w),
                theme::mono(12.0),
                TEXT_FAINT,
            );
        }
    } else if let Some(message) = &state.failure {
        painter.text(
            egui::pos2(text_left, y),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, message, theme::regular(13.0), text_w),
            theme::regular(13.0),
            TEXT,
        );
    } else if let Some(outcome) = &state.outcome {
        painter.text(
            egui::pos2(text_left, y),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, &outcome_line(outcome), theme::regular(13.0), text_w),
            theme::regular(13.0),
            TEXT_DIM,
        );
    }

    let button_y = if stacked { inner.bottom() - button_h } else { inner.top() };
    let button_x = if stacked { inner.left() } else { inner.right() - button_w };
    let button_rect = Rect::from_min_size(egui::pos2(button_x, button_y), vec2(button_w, 32.0));
    widgets::region(ui, button_rect, |ui| {
        if state.job.is_some() {
            if widgets::button(ui, "Annuler", ButtonStyle::Secondary, true, button_w, 32.0).clicked() {
                state.cancel();
            }
        } else if widgets::button(ui, "Sauvegarder maintenant", ButtonStyle::Primary, state.ready(), button_w, 32.0).clicked() {
            state.start(JobKind::Backup);
        }
    });
    if let Some(reason) = reason {
        let reason_w = widgets::text_width(ui, &reason, theme::regular(12.0)).min(inner.width());
        let reason_x = (button_rect.right() - reason_w).max(inner.left());
        painter.text(
            egui::pos2(reason_x, button_rect.bottom() + 6.0),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, &reason, theme::regular(12.0), reason_w.max(8.0)),
            theme::regular(12.0),
            TEXT_DIM,
        );
    }
}

fn attempt_word(result: &str) -> &'static str {
    match result {
        "annulee" => "Annulée",
        "disque_plein" => "Disque plein",
        "avec_erreurs" => "Avec erreurs",
        _ => "Échec",
    }
}

fn folders(ui: &mut Ui, state: &mut AppState, width: f32) {
    let rows: Vec<_> = FolderId::ALL
        .into_iter()
        .filter_map(|id| state.folders.iter().find(|folder| folder.id == id).cloned())
        .collect();
    let height = rows.len() as f32 * 44.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    super::card_stroke(ui, rect, false);
    let busy = state.job.is_some();
    let dest_id = state.config.selected.clone().unwrap_or_default();
    let resolved = state.selected_resolved();
    let online = resolved.as_ref().is_some_and(|item| item.online);
    for (index, folder) in rows.iter().enumerate() {
        let row = Rect::from_min_size(rect.left_top() + vec2(0.0, index as f32 * 44.0), vec2(width, 44.0));
        if index > 0 {
            ui.painter().hline(row.x_range(), row.top(), Stroke::new(1.0, HAIRLINE));
        }
        let enabled = folder.available && state.config.folder_enabled(folder.id);
        let check = Rect::from_center_size(egui::pos2(row.left() + 32.0, row.center().y), vec2(16.0, 16.0));
        widgets::region(ui, check.expand(4.0), |ui| {
            if widgets::checkbox(ui, enabled, folder.available && !busy, folder.id.label()).clicked() && folder.available && !busy {
                state.toggle_folder(folder.id);
            }
        });
        let icon = Rect::from_min_size(egui::pos2(row.left() + 48.0, row.center().y - 11.0), vec2(22.0, 22.0));
        widgets::icon_box(ui, icon);
        widgets::icon_folder(ui, icon, if enabled { TEXT } else { TEXT_FAINT });
        let name_color = if enabled { TEXT } else { TEXT_FAINT };
        let meta_w = 268.0_f32.min(width * 0.42);
        let text_x = icon.right() + 8.0;
        let text_w = (row.right() - 16.0 - meta_w - text_x).max(40.0);
        let painter = ui.painter().with_clip_rect(row);
        painter.text(egui::pos2(text_x, row.top() + 4.0), Align2::LEFT_TOP, folder.id.label(), theme::semibold(13.0), name_color);
        let source = if folder.available { display_path(&folder.path) } else { "Introuvable".into() };
        let dest = if enabled {
            resolved.as_ref().map(|item| format!("→ {} › {}", item.title, folder.id.backup_dirname())).unwrap_or_else(|| "→ —".into())
        } else {
            String::new()
        };
        let path_line = if dest.is_empty() { source.clone() } else { format!("{source}  {dest}") };
        let path_color = if enabled && online { TEXT_DIM } else { TEXT_FAINT };
        painter.text(
            egui::pos2(text_x, row.top() + 22.0),
            Align2::LEFT_TOP,
            widgets::ellipsize_middle(ui, &path_line, theme::mono(12.0), text_w),
            theme::mono(12.0),
            path_color,
        );
        ui.interact(Rect::from_min_size(egui::pos2(text_x, row.top() + 20.0), vec2(text_w, 18.0)), ui.scope_id().with(("src", folder.id)), Sense::hover())
            .on_hover_text(path_line);
        let meta_x = row.right() - 12.0 - meta_w;
        if !enabled {
            painter.text(egui::pos2(meta_x, row.center().y), Align2::LEFT_CENTER, "Non sauvegardé", theme::regular(12.0), TEXT_FAINT);
            continue;
        }
        let attempt = if dest_id.is_empty() { None } else { state.last_backup_for(folder.id, &dest_id) };
        let success = if dest_id.is_empty() { None } else { state.last_successful_backup_for(folder.id, &dest_id) };
        if let Some(entry) = attempt.filter(|entry| !crate::history::backup_succeeded(&entry.result)) {
            let color = if entry.result == "annulee" { TEXT_DIM } else { theme::DANGER };
            widgets::pill(ui, egui::pos2(meta_x + 3.0, row.top() + 12.0), color);
            let line = format!("{} {}", attempt_word(&entry.result), crate::history::format_recent(&entry.finished_at));
            painter.text(egui::pos2(meta_x + 12.0, row.top() + 4.0), Align2::LEFT_TOP, widgets::ellipsize_to(ui, &line, theme::regular(12.0), meta_w - 12.0), theme::regular(12.0), TEXT);
            let earlier = success.map(|entry| format!("Dernière réussie : {}", crate::history::format_recent(&entry.finished_at))).unwrap_or_else(|| "Jamais sauvegardé".into());
            painter.text(egui::pos2(meta_x + 12.0, row.top() + 22.0), Align2::LEFT_TOP, widgets::ellipsize_to(ui, &earlier, theme::regular(12.0), meta_w - 12.0), theme::regular(12.0), TEXT_FAINT);
        } else {
            let when = success.as_ref().map(|entry| crate::history::format_recent(&entry.finished_at)).unwrap_or_else(|| "Jamais sauvegardé".into());
            let dot = if success.is_some() { theme::OK } else { TEXT_FAINT };
            let line = if success.is_some() { format!("Dernière sauvegarde · {when}") } else { when };
            widgets::pill(ui, egui::pos2(meta_x + 3.0, row.center().y), dot);
            painter.text(egui::pos2(meta_x + 12.0, row.center().y), Align2::LEFT_CENTER, widgets::ellipsize_to(ui, &line, theme::regular(12.0), meta_w - 16.0), theme::regular(12.0), if success.is_some() { TEXT_DIM } else { TEXT_FAINT });
        }
    }
}

fn destinations(ui: &mut Ui, state: &mut AppState, width: f32) {
    let columns = if width < 760.0 { 1 } else { 2 };
    let gap = 16.0;
    let card_w = (width - gap * (columns as f32 - 1.0)) / columns as f32;
    let cards = state.config.destinations.clone();
    let total = cards.len() + 1;
    let rows = total.div_ceil(columns);
    let card_h = 156.0;
    let height = rows as f32 * card_h + (rows.saturating_sub(1) as f32) * gap;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let busy = state.job.is_some();
    for index in 0..total {
        let col = index % columns;
        let row = index / columns;
        let origin = rect.left_top() + vec2(col as f32 * (card_w + gap), row as f32 * (card_h + gap));
        let card = Rect::from_min_size(origin, vec2(card_w, card_h));
        if index < cards.len() {
            disk_card(ui, state, card, &cards[index], busy);
        } else {
            add_card(ui, state, card, busy);
        }
    }
}

fn disk_card(ui: &mut Ui, state: &mut AppState, rect: Rect, dest: &crate::model::Destination, busy: bool) {
    let resolved = volume::resolve(dest, &state.volumes);
    let selected = state.config.selected.as_deref() == Some(dest.id().as_str());
    let response = ui.interact(rect, ui.scope_id().with(("disk", dest.id())), Sense::click());
    super::card_stroke(ui, rect, selected);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, resolved.title.clone()));
    let running = selected && busy;
    let painter = ui.painter().with_clip_rect(rect.shrink(1.0));
    let disk_icon = Rect::from_min_size(rect.left_top() + vec2(16.0, 14.0), vec2(32.0, 32.0));
    widgets::icon_box(ui, disk_icon);
    widgets::icon_disk(ui, disk_icon, TEXT);
    let _identity = resolved.id.as_str();
    let percent = state::used_percent(&resolved).map(|value| format!("{value} %"));
    let percent_w = percent.as_ref().map(|label| widgets::text_width(ui, label, theme::medium(13.0))).unwrap_or(0.0);
    let name_w = (rect.width() - 56.0 - 16.0 - percent_w - 24.0).max(24.0);
    let heading = widgets::ellipsize_to(ui, &state::disk_heading(&resolved), theme::medium(13.0), name_w);
    painter.text(rect.left_top() + vec2(56.0, 16.0), Align2::LEFT_TOP, heading, theme::medium(13.0), TEXT);
    if let Some(label) = percent {
        painter.text(rect.right_top() + vec2(-16.0, 16.0), Align2::RIGHT_TOP, label, theme::medium(13.0), TEXT);
    }
    let phrase = state::media_phrase(&resolved.media);
    let kind = if resolved.filesystem.is_empty() {
        phrase.to_string()
    } else {
        format!("{phrase} · {}", resolved.filesystem)
    };
    let _relative = resolved.relative_path.as_str();
    painter.text(
        rect.left_top() + vec2(16.0, 52.0),
        Align2::LEFT_TOP,
        widgets::ellipsize_to(ui, &kind, theme::regular(12.0), rect.width() - 32.0),
        theme::regular(12.0),
        TEXT_FAINT,
    );
    let bar = Rect::from_min_size(rect.left_top() + vec2(16.0, 74.0), vec2(rect.width() - 32.0, 6.0));
    let line_w = rect.width() - 32.0;
    if running {
        if let Some(live) = state.snapshot() {
            let fraction = if live.total == 0 { 0.0 } else { live.copied as f32 / live.total as f32 };
            widgets::track_bar(ui, bar, fraction);
            painter.text(rect.left_top() + vec2(16.0, 86.0), Align2::LEFT_TOP, widgets::ellipsize_to(ui, &live.phase, theme::regular(12.0), line_w), theme::regular(12.0), TEXT_DIM);
            painter.text(rect.left_top() + vec2(16.0, 102.0), Align2::LEFT_TOP, widgets::ellipsize_to(ui, &live.current, theme::mono(12.0), line_w), theme::mono(12.0), TEXT_FAINT);
        }
    } else if let (Some(free), Some(total)) = (resolved.free_bytes, resolved.total_bytes) {
        let used = total.saturating_sub(free);
        let fraction = if total == 0 { 0.0 } else { used as f32 / total as f32 };
        widgets::track_bar(ui, bar, fraction);
        painter.text(
            rect.left_top() + vec2(16.0, 86.0),
            Align2::LEFT_TOP,
            widgets::ellipsize_to(ui, &format!("{} utilisés sur {}", format_bytes(used), format_bytes(total)), theme::regular(12.0), line_w),
            theme::regular(12.0),
            TEXT_FAINT,
        );
    } else {
        widgets::track_bar(ui, bar, 0.0);
        painter.text(rect.left_top() + vec2(16.0, 86.0), Align2::LEFT_TOP, "Espace inconnu", theme::regular(12.0), TEXT_FAINT);
    }
    let online = resolved.online;
    let dot = if online { theme::OK } else { TEXT_FAINT };
    widgets::pill(ui, rect.left_bottom() + vec2(19.0, -28.0), dot);
    painter.text(
        rect.left_bottom() + vec2(28.0, -22.0),
        Align2::LEFT_CENTER,
        if online { "En ligne" } else { "Hors ligne" },
        theme::regular(12.0),
        if online { TEXT } else { TEXT_FAINT },
    );
    let id = dest.id();
    let confirming = state.confirm_remove.as_deref() == Some(id.as_str());
    let label = if confirming { "Confirmer" } else { "Retirer" };
    let remove = Rect::from_min_size(rect.right_bottom() + vec2(-96.0, -40.0), vec2(80.0, 24.0));
    widgets::region(ui, remove, |ui| {
        if widgets::button(ui, label, ButtonStyle::Secondary, !busy, 80.0, 24.0).clicked() {
            if confirming {
                state.remove_dest(&id);
            } else {
                state.confirm_remove = Some(id.clone());
            }
        }
    });
    let pointer = response.interact_pointer_pos();
    if response.clicked() && !busy && pointer.is_none_or(|pos| !remove.contains(pos)) {
        state.select_dest(id);
    }
}

fn add_card(ui: &mut Ui, state: &mut AppState, rect: Rect, busy: bool) {
    super::card_stroke(ui, rect, false);
    let button_w = (rect.width() - 32.0).clamp(120.0, 200.0);
    let button = Rect::from_center_size(rect.center(), vec2(button_w, 32.0));
    widgets::region(ui, button, |ui| {
        if widgets::button(ui, "Ajouter un disque", ButtonStyle::Secondary, !busy, button_w, 32.0).clicked() {
            state.add_disk();
        }
    });
}
