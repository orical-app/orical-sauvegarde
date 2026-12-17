//! Mode Avancé : explorateur, tableau, vues, propriétés, journal.

use egui::{
    Align, Align2, CornerRadius, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    vec2,
};

use crate::history::{self, HistoryEntry};
use crate::job::JobKind;
use crate::model::{CategoryReport, CompareReport, FolderId};
use crate::state::{self, AdvancedView, AppState, JournalLevel, Period, Selection, TaskFilter, outcome_line};
use crate::theme::{self, BORDER, DANGER, HAIRLINE, HOVER, HOVER_SOFT, SURFACE, TEXT, TEXT_DIM, TEXT_FAINT};
use crate::util::{display_path, ellipsize, format_bytes, format_count, format_eta, format_speed};
use crate::volume::{self, ResolvedDest};

use super::widgets::{self, ButtonStyle};

pub fn menus(ui: &mut Ui, state: &mut AppState) {
    egui::MenuBar::new().ui(ui, |ui| {
        ui.style_mut().spacing.button_padding = vec2(8.0, 4.0);
        menu(ui, "Fichier", |ui, state| {
            if ui.button("Ajouter un disque…").clicked() {
                state.add_disk();
            }
            if ui.add_enabled(state.selected_resolved().and_then(|item| item.backup_root).is_some(), egui::Button::new("Ouvrir le dossier de sauvegarde")).clicked() {
                state.open_backup_folder();
            }
            if ui.button("Ouvrir le journal").clicked() {
                state.open_journal_file();
            }
            if ui.button("Quitter").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }, state);
        menu(ui, "Exécution", |ui, state| {
            let ready = state.ready();
            if ui.add_enabled(ready, egui::Button::new("Comparer")).clicked() {
                state.start(JobKind::Compare);
            }
            if ui.add_enabled(ready, egui::Button::new("Sauvegarder")).clicked() {
                state.start(JobKind::Backup);
            }
            if ui.add_enabled(state.job.is_some(), egui::Button::new("Annuler")).clicked() {
                state.cancel();
            }
        }, state);
        menu(ui, "Affichage", |ui, state| {
            if ui.button("Basique").clicked() {
                state.set_mode(crate::config::UiMode::Basique);
            }
            if ui.button("Avancé").clicked() {
                state.set_mode(crate::config::UiMode::Avance);
            }
            if ui.button("Explorateur").clicked() {
                state.toggle_panel("explorer", ui.ctx().content_rect().width(), ui.ctx().content_rect().height());
            }
            if ui.button("Propriétés").clicked() {
                state.toggle_panel("properties", ui.ctx().content_rect().width(), ui.ctx().content_rect().height());
            }
            if ui.button("Journal").clicked() {
                state.toggle_panel("journal", ui.ctx().content_rect().width(), ui.ctx().content_rect().height());
            }
        }, state);
        menu(ui, "Aide", |ui, state| {
            if ui.button("À propos").clicked() {
                state.show_about = true;
            }
        }, state);
    });
}

fn menu(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui, &mut AppState), state: &mut AppState) {
    ui.menu_button(RichText::new(title).font(theme::regular(12.0)).color(TEXT_DIM), |ui| content(ui, state));
}

pub fn toolbar(ui: &mut Ui, state: &mut AppState) {
    let ready = state.ready();
    let running = state.job.is_some();
    let can_remove = state.config.selected.is_some() && !running;
    let can_open = state.selected_resolved().and_then(|item| item.backup_root).is_some();
    let remove_label = if state.confirm_remove.is_some() { "Confirmer" } else { "Retirer" };
    let primary = [
        ("Sauvegarder", true, ready),
        ("Comparer", false, ready),
        ("Annuler", false, running),
        ("Ajouter un disque", false, !running),
        (remove_label, false, can_remove),
    ];
    let secondary = [("Ouvrir le dossier de sauvegarde", can_open), ("Ouvrir le journal", true)];
    let tabs = ["Tâches", "Comparaison", "Progression", "Historique"];
    let primary_w = row_width(ui, primary.iter().map(|(label, _, _)| *label)) + 12.0;
    let secondary_w = row_width(ui, secondary.iter().map(|(label, _)| *label));
    let tabs_w = row_width(ui, tabs.into_iter());
    let width = ui.available_width();
    let split = primary_w + secondary_w + tabs_w + 48.0 > width;
    let height = if split { 72.0 } else { 40.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, SURFACE);
    ui.painter().rect_filled(
        Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 1.0), rect.right_bottom()),
        0.0,
        HAIRLINE,
    );
    let row = Rect::from_min_size(rect.left_top() + vec2(8.0, 6.0), vec2((rect.width() - 16.0).max(0.0), 28.0));
    let tools_right = if split { row.right() } else { (row.right() - tabs_w - 8.0).max(row.left()) };
    let tools_rect = Rect::from_min_max(row.left_top(), egui::pos2(tools_right, row.bottom()));
    widgets::region(ui, tools_rect, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            run_tool(ui, state, "Sauvegarder", true, ready, Tool::Save);
            run_tool(ui, state, "Comparer", false, ready, Tool::Compare);
            run_tool(ui, state, "Annuler", false, running, Tool::Cancel);
            gap(ui);
            run_tool(ui, state, "Ajouter un disque", false, !running, Tool::Add);
            run_tool(ui, state, remove_label, false, can_remove, Tool::Remove);
            if !split {
                gap(ui);
                run_tool(ui, state, "Ouvrir le dossier de sauvegarde", false, can_open, Tool::OpenFolder);
                run_tool(ui, state, "Ouvrir le journal", false, true, Tool::Journal);
            }
        });
    });
    if split {
        let second = Rect::from_min_size(rect.left_top() + vec2(8.0, 38.0), vec2((rect.width() - 16.0).max(0.0), 28.0));
        let tabs_room = tabs_w.min((second.width() - 16.0).max(0.0));
        let tools = Rect::from_min_max(second.left_top(), egui::pos2(second.right() - tabs_room - 8.0, second.bottom()));
        let folder_label = if secondary_w + 16.0 > tools.width() {
            "Dossier"
        } else {
            "Ouvrir le dossier de sauvegarde"
        };
        let journal_label = if secondary_w + 16.0 > tools.width() { "Journal" } else { "Ouvrir le journal" };
        widgets::region(ui, tools, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                run_tool(ui, state, folder_label, false, can_open, Tool::OpenFolder);
                run_tool(ui, state, journal_label, false, true, Tool::Journal);
            });
        });
        place_tabs(ui, state, Rect::from_min_max(egui::pos2(second.right() - tabs_room, second.top()), second.right_bottom()));
    } else {
        place_tabs(ui, state, Rect::from_min_max(egui::pos2(rect.right() - 8.0 - tabs_w, row.top()), egui::pos2(rect.right() - 8.0, row.bottom())));
    }
}

enum Tool {
    Save,
    Compare,
    Cancel,
    Add,
    Remove,
    OpenFolder,
    Journal,
}

fn row_width<'a>(ui: &Ui, labels: impl Iterator<Item = &'a str>) -> f32 {
    let labels: Vec<&str> = labels.collect();
    let count = labels.len();
    labels.into_iter().map(|label| widgets::text_width(ui, label, theme::medium(12.0)) + 28.0).sum::<f32>()
        + 8.0 * count.saturating_sub(1) as f32
}

fn run_tool(ui: &mut Ui, state: &mut AppState, label: &str, primary: bool, enabled: bool, action: Tool) {
    if !tool(ui, label, primary, enabled).clicked() {
        return;
    }
    match action {
        Tool::Save => state.start(JobKind::Backup),
        Tool::Compare => state.start(JobKind::Compare),
        Tool::Cancel => state.cancel(),
        Tool::Add => state.add_disk(),
        Tool::Remove => {
            if let Some(id) = state.config.selected.clone() {
                if state.confirm_remove.as_deref() == Some(id.as_str()) {
                    state.remove_dest(&id);
                } else {
                    state.confirm_remove = Some(id);
                }
            }
        }
        Tool::OpenFolder => state.open_backup_folder(),
        Tool::Journal => state.open_journal_file(),
    }
}

fn place_tabs(ui: &mut Ui, state: &mut AppState, rect: Rect) {
    widgets::region(ui, rect, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (view, label) in [
                (AdvancedView::Tasks, "Tâches"),
                (AdvancedView::Compare, "Comparaison"),
                (AdvancedView::Progress, "Progression"),
                (AdvancedView::History, "Historique"),
            ] {
                tab(ui, state, view, label);
            }
        });
    });
}

fn tool(ui: &mut Ui, label: &str, primary: bool, enabled: bool) -> egui::Response {
    let width = widgets::text_width(ui, label, theme::medium(12.0)) + 28.0;
    widgets::button(
        ui,
        label,
        if primary { ButtonStyle::Primary } else { ButtonStyle::Secondary },
        enabled,
        width.max(28.0),
        28.0,
    )
}

fn gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 20.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, HAIRLINE));
}

fn tab(ui: &mut Ui, state: &mut AppState, view: AdvancedView, label: &str) {
    let width = widgets::text_width(ui, label, theme::medium(12.0)) + 16.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let active = state.view == view;
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, theme::medium(12.0), if active { TEXT } else { TEXT_DIM });
    if active {
        widgets::accent_rule(ui, Rect::from_min_max(egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0), rect.right_bottom()));
    }
    widgets::focus_ring(ui, &response, rect);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, label));
    if response.clicked() {
        state.view = view;
    }
}

pub fn body(ui: &mut Ui, state: &mut AppState, width: f32, full_height: f32, body_h: f32) {
    let mid_h = body_h.max(80.0);
    let explorer_w = if state.explorer_shown(width) { 196.0 } else { 24.0 };
    let props_w = if state.properties_shown(width) { 332.0 } else { 24.0 };
    let (mid, _) = ui.allocate_exact_size(vec2(width, mid_h), Sense::hover());
    let explorer = Rect::from_min_size(mid.left_top(), vec2(explorer_w, mid_h));
    let props = Rect::from_min_size(egui::pos2(mid.right() - props_w, mid.top()), vec2(props_w, mid_h));
    let center = Rect::from_min_max(egui::pos2(explorer.right(), mid.top()), egui::pos2(props.left(), mid.bottom()));
    if state.explorer_shown(width) {
        explorer_panel(ui, state, explorer);
    } else {
        rail(ui, state, explorer, "Explorateur", "explorer", width, full_height);
    }
    center_panel(ui, state, center);
    if state.properties_shown(width) {
        properties(ui, state, props);
    } else {
        rail(ui, state, props, "Propriétés", "properties", width, full_height);
    }
}

fn rail(ui: &mut Ui, state: &mut AppState, rect: Rect, label: &str, which: &str, width: f32, height: f32) {
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, HAIRLINE), StrokeKind::Inside);
    let response = ui.interact(rect, ui.scope_id().with(("rail", which)), Sense::click());
    let mark = Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 18.0), vec2(14.0, 12.0));
    if which == "explorer" {
        widgets::icon_folder(ui, mark, TEXT_DIM);
    } else {
        for index in 0..3 {
            let y = mark.top() + index as f32 * 5.0;
            ui.painter().hline(mark.left()..=mark.right(), y, Stroke::new(1.0, TEXT_DIM));
        }
    }
    response.clone().widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Afficher {label}")));
    if response.on_hover_text(label).clicked() {
        state.toggle_panel(which, width, height);
    }
}

fn explorer_panel(ui: &mut Ui, state: &mut AppState, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    ui.painter().vline(rect.right(), rect.y_range(), Stroke::new(1.0, HAIRLINE));
    header(ui, Rect::from_min_size(rect.left_top(), vec2(rect.width(), 28.0)), "Explorateur");
    let body = Rect::from_min_max(egui::pos2(rect.left() + 8.0, rect.top() + 28.0), egui::pos2(rect.right() - 4.0, rect.bottom()));
    widgets::region(ui, body, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            group_title(ui, "Dossiers");
            ui.label(RichText::new(format!("{} cochés", state.checked_count())).font(theme::regular(12.0)).color(TEXT_FAINT));
            for id in FolderId::ALL {
                let Some(available) = state.folders.iter().find(|folder| folder.id == id).map(|folder| folder.available) else { continue };
                let enabled = available && state.config.folder_enabled(id);
                let busy = state.job.is_some();
                ui.horizontal(|ui| {
                    if widgets::checkbox(ui, enabled, available && !busy, id.label()).clicked() && available && !busy {
                        state.toggle_folder(id);
                    }
                    if ui.add(egui::Label::new(RichText::new(id.label()).font(theme::regular(12.0)).color(if enabled { TEXT } else { TEXT_FAINT })).sense(Sense::click())).clicked() {
                        state.selection = Selection::Folder(id);
                    }
                });
            }
            ui.add_space(8.0);
            group_title(ui, "Destinations");
            let dests = state.config.destinations.clone();
            for dest in &dests {
                let resolved = volume::resolve(dest, &state.volumes);
                let selected = state.config.selected.as_deref() == Some(dest.id().as_str());
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                if selected {
                    ui.painter().rect_filled(row, 0.0, HOVER);
                }
                let color = if resolved.online { TEXT } else { TEXT_FAINT };
                let right = if resolved.online {
                    state::used_percent(&resolved).map(|value| format!("{value} %")).unwrap_or_else(|| "—".into())
                } else {
                    "hors ligne".into()
                };
                let right_w = widgets::text_width(ui, &right, theme::regular(12.0));
                let name_w = (row.width() - right_w - 24.0).max(16.0);
                widgets::pill(ui, row.left_center() + vec2(8.0, -6.0), if resolved.online { theme::OK } else { TEXT_FAINT });
                ui.painter().with_clip_rect(row).text(
                    row.left_top() + vec2(18.0, 4.0),
                    Align2::LEFT_TOP,
                    widgets::ellipsize_to(ui, &state::disk_heading(&resolved), theme::regular(12.0), name_w - 10.0),
                    theme::regular(12.0),
                    color,
                );
                ui.painter().text(row.right_top() + vec2(-8.0, 4.0), Align2::RIGHT_TOP, right, theme::regular(12.0), TEXT_FAINT);
                let bar = Rect::from_min_size(row.left_bottom() + vec2(8.0, -8.0), vec2(row.width() - 16.0, 4.0));
                let fraction = match (resolved.free_bytes, resolved.total_bytes) {
                    (Some(free), Some(total)) if total > 0 => total.saturating_sub(free) as f32 / total as f32,
                    _ => 0.0,
                };
                widgets::track_bar(ui, bar, fraction);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, resolved.title.clone()));
                if response.clicked() {
                    state.select_dest(dest.id());
                }
            }
            ui.add_space(8.0);
            group_title(ui, "Historique");
            let recent: Vec<_> = state.history.iter().rev().take(3).cloned().collect();
            if recent.is_empty() {
                if widgets::button(ui, "Ouvrir l'historique", ButtonStyle::Secondary, true, (ui.available_width() - 4.0).max(80.0), 24.0).clicked() {
                    state.view = AdvancedView::History;
                }
            } else {
                for entry in &recent {
                    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                    widgets::pill(ui, row.left_center() + vec2(8.0, 0.0), result_color(&entry.result));
                    let label = format!("{} · {}", history::kind_label(&entry.kind), entry.destination_label);
                    ui.painter().with_clip_rect(row).text(
                        row.left_center() + vec2(16.0, 0.0),
                        Align2::LEFT_CENTER,
                        widgets::ellipsize_to(ui, &label, theme::regular(12.0), row.width() - 24.0),
                        theme::regular(12.0),
                        TEXT,
                    );
                    if response.on_hover_text(format!("{label} · {}", history::result_label(&entry.result))).clicked() {
                        state.view = AdvancedView::History;
                    }
                }
            }
        });
    });
}

fn group_title(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(theme::semibold(12.0)).color(TEXT));
    ui.add_space(4.0);
}

fn header(ui: &Ui, rect: Rect, text: &str) {
    ui.painter().rect_filled(rect, 0.0, SURFACE);
    ui.painter().text(rect.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, text, theme::semibold(12.0), TEXT);
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, HAIRLINE));
}

fn center_panel(ui: &mut Ui, state: &mut AppState, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    if let Some(job) = state.job.as_ref() {
        if job.kind == JobKind::Backup && state.view != AdvancedView::Progress {
            let strip = Rect::from_min_size(rect.left_top(), vec2(rect.width(), 28.0));
            progress_strip(ui, state, strip);
        }
    }
    let top = if state.job.as_ref().is_some_and(|job| job.kind == JobKind::Backup && state.view != AdvancedView::Progress) {
        rect.top() + 28.0
    } else {
        rect.top()
    };
    let area = Rect::from_min_max(egui::pos2(rect.left(), top), rect.right_bottom()).shrink2(vec2(12.0, 8.0));
    widgets::region(ui, area, |ui| match state.view {
        AdvancedView::Tasks => tasks(ui, state),
        AdvancedView::Compare => compare_full(ui, state),
        AdvancedView::Progress => progress_view(ui, state),
        AdvancedView::History => history_view(ui, state),
    });
}

fn progress_strip(ui: &Ui, state: &AppState, rect: Rect) {
    let Some(live) = state.snapshot() else { return };
    let fraction = if live.total == 0 { 0.0 } else { live.copied as f32 / live.total as f32 };
    widgets::track_bar(ui, Rect::from_min_size(rect.left_top() + vec2(8.0, 18.0), vec2(rect.width() - 16.0, 6.0)), fraction);
    let line = format!("{} · {}", live.phase, live.current);
    ui.painter().with_clip_rect(rect).text(
        rect.left_top() + vec2(8.0, 2.0),
        Align2::LEFT_TOP,
        widgets::ellipsize_to(ui, &line, theme::regular(12.0), (rect.width() - 16.0).max(8.0)),
        theme::regular(12.0),
        TEXT_DIM,
    );
}

fn tasks(ui: &mut Ui, state: &mut AppState) {
    let offline = state.selected_resolved().is_some_and(|resolved| state.volumes_ready && !resolved.online);
    if state.report.is_none() {
        let hint = if offline {
            "Branchez le disque pour comparer."
        } else {
            "Aucune comparaison pour cette destination. Lancez Comparer pour afficher le détail."
        };
        ui.label(theme::body(hint, TEXT_FAINT));
    }
    let dest = state.selected_dest().map(|dest| dest.title()).unwrap_or_else(|| "—".into());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.label(theme::section("Dossiers"));
        ui.label(RichText::new(format!("6 dossiers · destination : {dest}")).font(theme::regular(12.0)).color(TEXT_FAINT));
        let selected = if state.task_filter == TaskFilter::All { 0 } else { 1 };
        if let Some(index) = widgets::segment(ui, &["Tous", "Cochés"], selected, "Filtre des dossiers") {
            state.task_filter = if index == 0 { TaskFilter::All } else { TaskFilter::Checked };
        }
    });
    let report = state.report.clone();
    let dest_id = state.config.selected.clone().unwrap_or_default();
    let table_h = (ui.available_height() - 168.0).clamp(120.0, 280.0);
    let avail = ui.available_width().max(1.0);
    let fixed = 36.0 + 96.0 + 76.0 + 76.0 + 84.0 + 108.0 + 76.0 + 96.0 + 84.0;
    let flex = (avail - fixed).max(160.0);
    let source_w = flex * 0.46;
    let dest_w = flex - source_w;
    let columns = [
        ("✓", 36.0),
        ("Dossier", 96.0),
        ("Source", source_w),
        ("Destination", dest_w),
        ("Nouveaux", 76.0),
        ("Modifiés", 76.0),
        ("Identiques", 84.0),
        ("Absents source", 108.0),
        ("À copier", 76.0),
        ("Dernière", 96.0),
        ("État", 84.0),
    ];
    let table_w: f32 = columns.iter().map(|(_, width)| *width).sum();
    ScrollArea::both().auto_shrink([false, true]).max_height(table_h).show(ui, |ui| {
        let header = ui.allocate_exact_size(vec2(table_w, 26.0), Sense::hover()).0;
        ui.painter().rect_filled(header, 0.0, SURFACE);
        let mut x = header.left();
        for (label, width) in &columns {
            let width = *width;
            let cell = Rect::from_min_size(egui::pos2(x, header.top()), vec2(width, 26.0));
            ui.painter().with_clip_rect(cell).text(
                cell.left_center() + vec2(6.0, 0.0),
                Align2::LEFT_CENTER,
                widgets::ellipsize_to(ui, label, theme::semibold(12.0), width - 8.0),
                theme::semibold(12.0),
                TEXT_FAINT,
            );
            let tip = match *label {
                "✓" => Some("Inclus"),
                "Absents source" => Some("Comptés seulement, jamais supprimés."),
                _ => None,
            };
            if let Some(tip) = tip {
                ui.interact(cell, ui.scope_id().with(("col-tip", *label)), Sense::hover()).on_hover_text(tip);
            }
            x += width;
        }
        ui.painter().hline(header.x_range(), header.bottom(), Stroke::new(1.0, HAIRLINE));
        for id in FolderId::ALL {
            let Some(folder) = state.folders.iter().find(|folder| folder.id == id).cloned() else { continue };
            let enabled = folder.available && state.config.folder_enabled(id);
            if state.task_filter == TaskFilter::Checked && !enabled {
                continue;
            }
            let (row, response) = ui.allocate_exact_size(vec2(table_w, 28.0), Sense::click());
            let selected = matches!(state.selection, Selection::Folder(current) if current == id);
            if selected {
                ui.painter().rect_filled(row, 0.0, HOVER_SOFT);
                ui.painter().rect_filled(Rect::from_min_size(row.left_top(), vec2(2.0, row.height())), 0.0, theme::ACCENT);
            }
            ui.painter().hline(row.x_range(), row.bottom(), Stroke::new(1.0, HAIRLINE));
            let category = report.as_ref().and_then(|report| report.categories.iter().find(|category| category.folder == id));
            let last = if dest_id.is_empty() { None } else { state.last_backup_for(id, &dest_id) };
            let values = row_values(&folder, enabled, category, last, state);
            let mut x = row.left();
            for (index, (_, width)) in columns.iter().enumerate() {
                let cell = Rect::from_min_size(egui::pos2(x, row.top()), vec2(*width, 28.0));
                if index == 0 {
                    widgets::region(ui, Rect::from_center_size(cell.center(), vec2(16.0, 16.0)), |ui| {
                        if widgets::checkbox(ui, enabled, folder.available && state.job.is_none(), id.label()).clicked() && folder.available && state.job.is_none() {
                            state.toggle_folder(id);
                        }
                    });
                } else {
                    let color = if enabled { TEXT } else { TEXT_FAINT };
                    let font = if index == 2 || index == 3 { theme::mono(12.0) } else { theme::regular(12.0) };
                    let full = &values[index - 1];
                    let shown = if index == 2 || index == 3 {
                        widgets::ellipsize_middle(ui, full, font.clone(), *width - 10.0)
                    } else {
                        widgets::ellipsize_to(ui, full, font.clone(), *width - 10.0)
                    };
                    ui.painter().with_clip_rect(cell).text(cell.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, shown, font, color);
                    if index == 2 || index == 3 {
                        ui.interact(cell, ui.scope_id().with(("path", id, index)), Sense::hover()).on_hover_text(full);
                    }
                }
                x += *width;
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, id.label()));
            if response.clicked() {
                state.selection = Selection::Folder(id);
            }
        }
    });
    ui.add_space(8.0);
    let avail = ui.available_width();
    let side = !state.config.detail_collapsed && avail >= 520.0;
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new("Chronologie").font(theme::semibold(12.0)).color(TEXT));
        ui.label(RichText::new("historique").font(theme::regular(12.0)).color(TEXT_FAINT));
        let selected = period_index(state.period);
        if let Some(index) = widgets::segment(ui, &["7 jours", "30 jours", "Tout"], selected, "Période de la chronologie") {
            state.period = period_from(index);
        }
        let toggle = if state.config.detail_collapsed { "Détail" } else { "Masquer le détail" };
        let toggle_w = widgets::text_width(ui, toggle, theme::medium(13.0)) + 20.0;
        if widgets::button(ui, toggle, ButtonStyle::Secondary, true, toggle_w, 24.0).clicked() {
            state.toggle_panel("detail", ui.ctx().content_rect().width(), ui.ctx().content_rect().height());
        }
    });
    if side {
        let detail_w = 372.0_f32.min((avail * 0.4).max(280.0));
        let timeline_w = (avail - detail_w - 12.0).max(180.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(vec2(timeline_w, 200.0), Layout::top_down(Align::Min), |ui| {
                ui.set_min_width(timeline_w);
                timeline(ui, state);
            });
            ui.allocate_ui_with_layout(vec2(detail_w, 200.0), Layout::top_down(Align::Min), |ui| {
                ui.set_min_width(detail_w);
                ui.painter().vline(ui.max_rect().left(), ui.max_rect().y_range(), Stroke::new(1.0, HAIRLINE));
                ui.add_space(8.0);
                compare_folder(ui, state);
            });
        });
    } else {
        timeline(ui, state);
        if !state.config.detail_collapsed {
            ui.add_space(8.0);
            compare_folder(ui, state);
        }
    }
}

fn row_values(folder: &crate::model::UserFolder, enabled: bool, category: Option<&CategoryReport>, last: Option<&HistoryEntry>, _state: &AppState) -> [String; 10] {
    let dash = "—".to_string();
    let source = if folder.available { display_path(&folder.path) } else { "Introuvable".into() };
    let destination = if enabled { state::destination_chain(_state, folder.id) } else { "Non sauvegardé".into() };
    let (new_c, mod_c, same, deleted, bytes) = if let Some(category) = category {
        (
            format_count(category.new_count),
            format_count(category.modified_count),
            format_count(category.unchanged),
            format_count(category.deleted_count),
            format_bytes(category.new_bytes + category.modified_bytes),
        )
    } else {
        (dash.clone(), dash.clone(), dash.clone(), dash.clone(), dash.clone())
    };
    let when = last.map(|entry| history::format_recent(&entry.finished_at)).unwrap_or_else(|| dash.clone());
    let status = last.map(|entry| history::result_label(&entry.result).to_string()).unwrap_or_else(|| dash.clone());
    [folder.id.label().into(), source, destination, new_c, mod_c, same, deleted, bytes, when, status]
}

fn period_index(period: Period) -> usize {
    match period {
        Period::Days7 => 0,
        Period::Days30 => 1,
        Period::All => 2,
    }
}

fn period_from(index: usize) -> Period {
    match index {
        0 => Period::Days7,
        1 => Period::Days30,
        _ => Period::All,
    }
}

fn accepts_period(entry: &HistoryEntry, period: Period) -> bool {
    match period {
        Period::All => true,
        Period::Days7 => history::within_days(&entry.started_at, 7),
        Period::Days30 => history::within_days(&entry.started_at, 30),
    }
}

fn timeline(ui: &mut Ui, state: &AppState) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    let entries: Vec<&HistoryEntry> = state.history.iter().rev().filter(|entry| accepts_period(entry, state.period)).collect();
    if entries.is_empty() {
        ui.label(theme::body("Aucune exécution enregistrée.", TEXT_DIM));
        return;
    }
    let width = ui.available_width().max(180.0);
    ScrollArea::vertical().max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_min_width(width);
        let mut current = String::new();
        for entry in entries {
            let heading = history::format_day_heading(&entry.started_at);
            if heading != current {
                current = heading.clone();
                let (row, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
                ui.painter().with_clip_rect(row).text(row.left_center(), Align2::LEFT_CENTER, &heading, theme::semibold(12.0), TEXT);
            }
            timeline_row(ui, entry, width);
        }
    });
}

fn timeline_row(ui: &mut Ui, entry: &HistoryEntry, width: f32) {
    let (row, response) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(row);
    let clock = history::format_clock(&entry.started_at);
    painter.text(row.left_center(), Align2::LEFT_CENTER, clock, theme::regular(12.0), TEXT_DIM);
    widgets::pill(ui, row.left_center() + vec2(48.0, 0.0), result_color(&entry.result));
    let outcome = if entry.error_count > 1 {
        format!("{} erreurs", format_count(entry.error_count))
    } else if entry.error_count == 1 {
        "1 erreur".into()
    } else {
        history::result_label(&entry.result).to_string()
    };
    let right = format!("{outcome} · {} · {}", format_eta(entry.duration_secs), format_bytes(entry.copied_bytes));
    let right_w = widgets::text_width(ui, &right, theme::regular(12.0)).min(width * 0.46);
    let label = format!("{} · {}", history::kind_label(&entry.kind), entry.destination_label);
    let label_w = (width - 64.0 - right_w - 12.0).max(24.0);
    let shown = widgets::ellipsize_to(ui, &label, theme::regular(12.0), label_w);
    painter.text(row.left_center() + vec2(58.0, 0.0), Align2::LEFT_CENTER, shown, theme::regular(12.0), TEXT);
    painter.text(row.right_center() + vec2(-4.0, 0.0), Align2::RIGHT_CENTER, widgets::ellipsize_to(ui, &right, theme::regular(12.0), right_w), theme::regular(12.0), TEXT_DIM);
    response.on_hover_text(format!("{label}\n{right}"));
}

fn result_color(result: &str) -> egui::Color32 {
    match result {
        "reussie" | "deja_a_jour" => theme::OK,
        "avec_erreurs" | "echec" | "disque_plein" => DANGER,
        _ => TEXT_FAINT,
    }
}

fn compare_folder(ui: &mut Ui, state: &mut AppState) {
    let folder = match state.selection {
        Selection::Folder(id) => Some(id),
        Selection::Destination(_) => None,
    };
    ui.label(RichText::new("Détail de la comparaison").font(theme::semibold(12.0)).color(TEXT));
    let Some(report) = state.report.clone() else {
        ui.label(theme::body("Aucune comparaison pour cette destination.", TEXT_DIM));
        if widgets::button(ui, "Comparer", ButtonStyle::Primary, state.ready(), 140.0, 32.0).clicked() {
            state.start(JobKind::Compare);
        }
        return;
    };
    if let Some(id) = folder {
        if let Some(category) = report.categories.iter().find(|category| category.folder == id) {
            category_block(ui, category);
        }
    } else {
        ui.label(theme::body("Sélectionnez un dossier.", TEXT_DIM));
    }
    if widgets::button(ui, "Lancer la sauvegarde", ButtonStyle::Primary, state.ready(), 180.0, 32.0).clicked() {
        state.start(JobKind::Backup);
    }
}

fn compare_full(ui: &mut Ui, state: &mut AppState) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let Some(report) = state.report.clone() else {
            ui.add_space(24.0);
            ui.label(theme::section("Aucune comparaison"));
            ui.label(theme::body("Choisissez les dossiers et un disque, puis lancez la comparaison.", TEXT_DIM));
            if widgets::button(ui, "Comparer", ButtonStyle::Primary, state.ready(), 140.0, 32.0).clicked() {
                state.start(JobKind::Compare);
            }
            return;
        };
        ui.label(theme::body(&format!("{} · {}", report.mode.label(), display_path(&report.backup_root)), TEXT_DIM));
        ui.label(theme::section(&format!("{} fichiers · {} à copier", format_count(report.total_files), format_bytes(report.total_bytes))));
        ui.label(theme::body("Les fichiers présents seulement sur le disque ne sont pas supprimés.", TEXT_DIM));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            stat(ui, "Nouveaux", &sum(&report, |category| category.new_count), &format_bytes(sum_u(&report, |category| category.new_bytes)));
            stat(ui, "Modifiés", &sum(&report, |category| category.modified_count), &format_bytes(sum_u(&report, |category| category.modified_bytes)));
            stat(ui, "Inchangés", &format_count(report.unchanged), "déjà à jour");
            stat(ui, "Sur le disque seul", &format_count(report.deleted), "conservés");
        });
        for category in &report.categories {
            category_block(ui, category);
            ui.add_space(8.0);
        }
        error_note(ui, report.error_count, report.errors.iter().map(|issue| (issue.path.as_str(), issue.message.as_str())).collect());
        let label = if report.total_files == 0 { "Déjà à jour" } else { "Lancer la sauvegarde" };
        if widgets::button(ui, label, ButtonStyle::Primary, state.ready(), 200.0, 32.0).clicked() && state.ready() {
            state.start(JobKind::Backup);
        }
    });
}

fn sum(report: &CompareReport, pick: impl Fn(&CategoryReport) -> u64) -> String {
    format_count(report.categories.iter().map(pick).sum())
}

fn sum_u(report: &CompareReport, pick: impl Fn(&CategoryReport) -> u64) -> u64 {
    report.categories.iter().map(pick).sum()
}

fn stat(ui: &mut Ui, title: &str, value: &str, detail: &str) {
    let width = 140.0_f32.min(ui.available_width().max(96.0));
    let (rect, _) = ui.allocate_exact_size(vec2(width, 72.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.shrink2(vec2(8.0, 4.0)));
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_CARD), SURFACE);
    ui.painter().rect_stroke(rect, CornerRadius::same(theme::RADIUS_CARD), Stroke::new(1.0, BORDER), StrokeKind::Inside);
    painter.text(rect.left_top() + vec2(12.0, 8.0), Align2::LEFT_TOP, title, theme::regular(12.0), TEXT_DIM);
    painter.text(rect.left_top() + vec2(12.0, 26.0), Align2::LEFT_TOP, value, theme::semibold(15.0), TEXT);
    painter.text(rect.left_top() + vec2(12.0, 48.0), Align2::LEFT_TOP, widgets::ellipsize_to(ui, detail, theme::regular(12.0), width - 20.0), theme::regular(12.0), TEXT_FAINT);
}

fn category_block(ui: &mut Ui, category: &CategoryReport) {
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
    ui.label(RichText::new(category.folder.label()).font(theme::semibold(15.0)).color(TEXT));
    ui.label(theme::body(&summary, TEXT_DIM));
    for line in category.samples_new.iter().take(2).chain(category.samples_modified.iter().take(2)).chain(category.samples_deleted.iter().take(2)) {
        ui.label(RichText::new(ellipsize(line, 90)).font(theme::mono(12.0)).color(TEXT_FAINT));
    }
}

fn error_note(ui: &mut Ui, total: u64, lines: Vec<(&str, &str)>) {
    if total == 0 {
        return;
    }
    let shown = lines.len() as u64;
    ui.label(theme::body(
        &if total > shown {
            format!("{shown} erreurs affichées sur {total}")
        } else {
            format!("{total} dossiers ou fichiers n'ont pas pu être lus.")
        },
        TEXT,
    ));
    for (path, message) in lines.iter().take(80) {
        ui.label(RichText::new(format!("{message} — {}", ellipsize(path, 80))).font(theme::regular(12.0)).color(TEXT_DIM));
    }
}

fn progress_view(ui: &mut Ui, state: &mut AppState) {
    if let Some(live) = state.snapshot() {
        if live.phase == "Copie" {
            state.sample_speed_public(live.copied);
        }
        ui.add_space(16.0);
        ui.label(theme::title_state(&live.phase));
        let fraction = if live.total == 0 { 0.0 } else { live.copied as f32 / live.total as f32 };
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width().max(40.0), 6.0), Sense::hover());
        widgets::track_bar(ui, bar, fraction);
        if live.total > 0 {
            let eta = state.speed_ema().filter(|speed| *speed > 1.0).map(|speed| format_eta(live.total.saturating_sub(live.copied) as f64 / speed)).unwrap_or_else(|| "Calcul…".into());
            ui.label(theme::body(
                &format!(
                    "{} % · {} · reste {} · {} / {} fichiers · {} / {}",
                    (fraction * 100.0).round() as u32,
                    format_speed(state.speed_ema().unwrap_or(0.0)),
                    eta,
                    format_count(live.files_done),
                    format_count(live.files_total),
                    format_bytes(live.copied),
                    format_bytes(live.total)
                ),
                TEXT_DIM,
            ));
        } else {
            ui.label(theme::body(&format!("{} fichiers lus · écoulé {}", format_count(live.seen), format_eta(live.elapsed.as_secs_f64())), TEXT_DIM));
        }
        if !live.current.is_empty() {
            ui.label(RichText::new(ellipsize(&live.current, 96)).font(theme::mono(12.0)).color(TEXT_FAINT));
        }
        if live.errors > 0 {
            ui.label(theme::body(
                &if live.omitted > 0 {
                    format!("{} erreurs affichées sur {}", live.error_lines.len(), live.errors)
                } else {
                    format!("{} erreurs, la copie continue.", format_count(live.errors))
                },
                TEXT,
            ));
            for (path, message) in &live.error_lines {
                ui.label(RichText::new(format!("{message} — {}", ellipsize(path, 80))).font(theme::regular(12.0)).color(TEXT_DIM));
            }
        }
        if widgets::button(ui, "Annuler", ButtonStyle::Danger, true, 120.0, 32.0).clicked() {
            state.cancel();
        }
        return;
    }
    if let Some(failure) = state.failure.clone() {
        ui.label(theme::section("Sauvegarde interrompue"));
        ui.label(theme::body(&failure, TEXT_DIM));
        return;
    }
    if let Some(outcome) = state.outcome.clone() {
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
        ui.label(theme::section(title));
        ui.label(theme::body(&outcome_line(&outcome), TEXT_DIM));
        let shown = outcome.errors.len() as u64;
        if outcome.error_count > shown {
            ui.label(theme::body(&format!("{shown} erreurs affichées sur {}", outcome.error_count), TEXT));
        }
        for error in &outcome.errors {
            ui.label(RichText::new(format!("{} — {}", error.message, ellipsize(&error.path, 80))).font(theme::regular(12.0)).color(TEXT_DIM));
        }
        return;
    }
    ui.label(theme::section("Aucune sauvegarde en cours"));
    ui.label(theme::body("Lancez une comparaison ou une sauvegarde.", TEXT_DIM));
}

fn history_view(ui: &mut Ui, state: &mut AppState) {
    let rows: Vec<String> = state
        .backups_newest_first()
        .iter()
        .map(|entry| {
            format!(
                "{}  {}  {}  {}  {} dossiers  {} fichiers  {}  {} erreurs  {}",
                history::format_recent(&entry.started_at),
                format_eta(entry.duration_secs),
                history::kind_label(&entry.kind),
                entry.destination_label,
                entry.folders.len(),
                format_count(entry.copied_files),
                format_bytes(entry.copied_bytes),
                format_count(entry.error_count),
                history::result_label(&entry.result)
            )
        })
        .collect();
    if rows.is_empty() {
        ui.label(theme::body("Aucune exécution enregistrée.", TEXT_DIM));
        return;
    }
    let width = ui.available_width();
    ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        for (index, text) in rows.iter().enumerate() {
            let (row, response) = ui.allocate_exact_size(vec2(width.max(280.0), 28.0), Sense::click());
            let selected = state.history_cursor == Some(index);
            if selected {
                ui.painter().rect_filled(row, 0.0, HOVER_SOFT);
                ui.painter().rect_filled(Rect::from_min_size(row.left_top(), vec2(2.0, 28.0)), 0.0, theme::ACCENT);
            }
            ui.painter().with_clip_rect(row).text(
                row.left_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                widgets::ellipsize_to(ui, text, theme::regular(12.0), row.width() - 16.0),
                theme::regular(12.0),
                TEXT,
            );
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, "Exécution"));
            if response.clicked() {
                state.history_cursor = Some(index);
            }
        }
    });
}

fn properties(ui: &mut Ui, state: &mut AppState, rect: Rect) {
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0, HAIRLINE));
    header(ui, Rect::from_min_size(rect.left_top(), vec2(rect.width(), 28.0)), "Propriétés");
    let body = Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.top() + 28.0), egui::pos2(rect.right() - 12.0, rect.bottom() - 8.0));
    widgets::region(ui, body, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if state.view == AdvancedView::History {
                history_detail(ui, state);
                return;
            }
            ui.label(theme::kicker("Sélection"));
            match state.selection {
                Selection::Folder(id) => {
                    let path = state.folders.iter().find(|folder| folder.id == id).map(|folder| display_path(&folder.path)).unwrap_or_else(|| "—".into());
                    pair(ui, "Dossier", id.label());
                    pair(ui, "Source", &path);
                    pair(ui, "Destination", id.backup_dirname());
                }
                Selection::Destination(ref id) => {
                    if let Some(dest) = state.config.destinations.iter().find(|dest| dest.id() == *id) {
                        let resolved = volume::resolve(dest, &state.volumes);
                        pair(ui, "Destination", &resolved.title);
                        pair(ui, "Type", &state::media_phrase(&resolved.media));
                        pair(ui, "État", if resolved.online { "En ligne" } else { "Hors ligne" });
                    }
                }
            }
            if let Some(last) = state.last_backup() {
                pair(ui, "Dernière sauvegarde", &history::format_recent(&last.finished_at));
            } else {
                pair(ui, "Dernière sauvegarde", "aucune");
            }
            ui.add_space(8.0);
            ui.label(theme::kicker("Destination"));
            if let Some(dest) = state.selected_dest().cloned() {
                let resolved = volume::resolve(&dest, &state.volumes);
                destination_pairs(ui, &resolved, dest.volume_guid.as_deref(), &dest.fallback_path);
            } else {
                pair(ui, "Racine", "—");
            }
            ui.add_space(8.0);
            ui.label(theme::kicker("Comparaison"));
            let mode = state.config.compare_mode;
            let selected = if mode == crate::model::CompareMode::Blake3 { 1 } else { 0 };
            if state.job.is_none() {
                if let Some(index) = widgets::segment(ui, &["Taille et date", "BLAKE3"], selected, "Mode de comparaison") {
                    state.set_compare_mode(if index == 1 { crate::model::CompareMode::Blake3 } else { crate::model::CompareMode::SizeDate });
                }
            } else {
                ui.label(theme::body(mode.label(), TEXT));
            }
            ui.label(theme::body("BLAKE3 : compare le contenu, plus lent.", TEXT_FAINT));
            ui.add_space(8.0);
            ui.label(theme::kicker("Copie"));
            ui.label(RichText::new("Fils de copie").font(theme::regular(12.0)).color(TEXT));
            let mut threads = i32::from(state.config.copy_threads);
            ui.spacing_mut().slider_width = (ui.available_width() - 36.0).max(48.0);
            let response = ui.add(egui::Slider::new(&mut threads, 1..=8));
            if response.changed() {
                state.set_threads(threads as u8);
            }
            ui.add_space(8.0);
            ui.label(theme::kicker("Configuration"));
            ui.add(egui::Label::new(RichText::new(display_path(&crate::config::config_path())).font(theme::mono(12.0)).color(TEXT_DIM)).wrap_mode(egui::TextWrapMode::Wrap));
            ui.add_space(8.0);
            ui.label(theme::body("Les fichiers présents seulement sur la destination ne sont jamais supprimés.", TEXT_DIM));
        });
    });
}

fn destination_pairs(ui: &mut Ui, resolved: &ResolvedDest, guid: Option<&str>, fallback: &str) {
    if !resolved.online {
        pair(ui, "État", "Hors ligne");
        let known = resolved.backup_root.as_ref().map(|path| display_path(path)).filter(|path| !path.is_empty()).unwrap_or_else(|| fallback.to_string());
        if !known.is_empty() {
            pair(ui, "Racine", &known);
        }
    } else {
        let root = resolved.backup_root.as_ref().map(|path| display_path(path)).unwrap_or_else(|| "—".into());
        pair(ui, "Racine", &root);
        match (resolved.free_bytes, resolved.total_bytes) {
            (Some(free), Some(total)) => {
                pair(ui, "Utilisé", &format_bytes(total.saturating_sub(free)));
                pair(ui, "Libre", &format_bytes(free));
            }
            _ => pair(ui, "Espace", "Espace inconnu"),
        }
    }
    if let Some(serial) = resolved.serial {
        pair(ui, "Série", &crate::util::format_serial(serial));
    }
    if let Some(guid) = guid {
        guid_row(ui, guid);
    }
}

fn guid_row(ui: &mut Ui, guid: &str) {
    let full = guid_body(guid);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let key_w = 118.0_f32.min(width * 0.42);
    let copy_w = 64.0;
    let value_w = (width - key_w - copy_w - 8.0).max(24.0);
    let shown = widgets::ellipsize_middle(ui, &full, theme::mono(12.0), value_w);
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(rect.left_center(), Align2::LEFT_CENTER, "GUID", theme::regular(12.0), TEXT_FAINT);
    painter.text(rect.left_center() + vec2(key_w, 0.0), Align2::LEFT_CENTER, shown, theme::mono(12.0), TEXT);
    let button = Rect::from_min_size(egui::pos2(rect.right() - copy_w, rect.top()), vec2(copy_w, 24.0));
    widgets::region(ui, button, |ui| {
        if widgets::button(ui, "Copier", ButtonStyle::Secondary, true, copy_w, 22.0).clicked() {
            ui.ctx().copy_text(full.clone());
        }
    });
    ui.interact(rect, ui.scope_id().with("guid-tip"), Sense::hover()).on_hover_text(&full);
}

fn guid_body(guid: &str) -> String {
    let trimmed = guid.trim().trim_start_matches(r"\\?\").trim_matches(['\\', '/']);
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        trimmed[start..=end].to_string()
    } else {
        trimmed.to_string()
    }
}

fn history_detail(ui: &mut Ui, state: &AppState) {
    let Some(index) = state.history_cursor else {
        ui.label(theme::body("Sélectionnez une exécution.", TEXT_DIM));
        return;
    };
    let Some(entry) = state.backups_newest_first().get(index).copied() else {
        ui.label(theme::body("Sélectionnez une exécution.", TEXT_DIM));
        return;
    };
    pair(ui, "Début", &history::format_recent(&entry.started_at));
    pair(ui, "Durée", &format_eta(entry.duration_secs));
    pair(ui, "Type", history::kind_label(&entry.kind));
    pair(ui, "Destination", &entry.destination_label);
    pair(ui, "Résultat", history::result_label(&entry.result));
    pair(ui, "Fichiers copiés", &format_count(entry.copied_files));
    pair(ui, "Volume", &format_bytes(entry.copied_bytes));
    pair(ui, "Erreurs", &format_count(entry.error_count));
    if entry.errors_omitted > 0 {
        ui.label(theme::body(&format!("{} erreurs affichées sur {}", entry.errors.len(), entry.error_count), TEXT));
    }
    for error in &entry.errors {
        ui.label(RichText::new(format!("{} — {}", error.message, ellipsize(&error.path, 40))).font(theme::regular(12.0)).color(TEXT_DIM));
    }
}

fn pair(ui: &mut Ui, key: &str, value: &str) {
    let width = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let key_w = 118.0_f32.min(width * 0.42);
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(rect.left_center(), Align2::LEFT_CENTER, widgets::ellipsize_to(ui, key, theme::regular(12.0), key_w - 8.0), theme::regular(12.0), TEXT_FAINT);
    painter.text(
        rect.left_center() + vec2(key_w, 0.0),
        Align2::LEFT_CENTER,
        widgets::ellipsize_to(ui, value, theme::regular(12.0), (width - key_w).max(8.0)),
        theme::regular(12.0),
        TEXT,
    );
    ui.interact(rect, ui.scope_id().with(("pair", key)), Sense::hover()).on_hover_text(value);
}

struct Line {
    time: String,
    level: &'static str,
    dest: String,
    message: String,
    cursor: usize,
}

fn segment_width(ui: &Ui, options: &[&str]) -> f32 {
    options.iter().map(|text| widgets::text_width(ui, text, theme::medium(12.0)) + 20.0).sum::<f32>() + 4.0
}

fn journal_bar_height(ui: &Ui, width: f32) -> f32 {
    let filters = segment_width(ui, &["7 jours", "30 jours", "Tout"])
        + segment_width(ui, &["Tout", "Infos", "Avertissements", "Erreurs"])
        + 140.0
        + 160.0
        + 32.0;
    if filters + 96.0 <= width { 28.0 } else { 60.0 }
}

pub fn journal(ui: &mut Ui, state: &mut AppState, rect: Rect, full_height: f32, width: f32) {
    if rect.height() > 36.0 {
        let grip = Rect::from_min_size(rect.left_top(), vec2(rect.width(), 5.0));
        let response = ui.interact(grip, ui.scope_id().with("journal-resize"), Sense::drag());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if response.dragged() {
            state.journal_height = (state.journal_height - response.drag_delta().y).clamp(120.0, 320.0);
        }
    }
    let bar_h = if rect.height() > 36.0 {
        journal_bar_height(ui, rect.width()).min(rect.height() * 0.4).max(28.0)
    } else {
        rect.height().max(24.0)
    };
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, HAIRLINE));
    let title = Rect::from_min_size(rect.left_top(), vec2(rect.width(), 28.0));
    ui.painter().text(title.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, "Journal", theme::semibold(12.0), TEXT);
    if !state.journal_shown(full_height) {
        let response = ui.interact(title, ui.scope_id().with("journal-open"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Afficher le journal"));
        if response.clicked() {
            state.toggle_panel("journal", width, full_height);
        }
        return;
    }
    let filters = if bar_h > 28.0 {
        Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.top() + 28.0), egui::pos2(rect.right() - 12.0, rect.top() + bar_h))
    } else {
        Rect::from_min_max(egui::pos2(rect.left() + 88.0, rect.top()), egui::pos2(rect.right() - 8.0, rect.top() + 28.0))
    };
    widgets::region(ui, filters, |ui| journal_filters(ui, state));
    let lines = journal_lines(state);
    let detail_w = if rect.width() >= 1100.0 {
        360.0
    } else {
        (rect.width() * 0.34).clamp(200.0, 300.0)
    };
    let list = Rect::from_min_max(
        egui::pos2(rect.left() + 8.0, rect.top() + bar_h),
        egui::pos2(rect.right() - detail_w, rect.bottom() - 4.0),
    );
    let detail = Rect::from_min_max(egui::pos2(rect.right() - detail_w, rect.top() + bar_h), egui::pos2(rect.right(), rect.bottom()));
    widgets::region(ui, list, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if lines.is_empty() {
                ui.label(theme::body("Aucune exécution enregistrée.", TEXT_DIM));
            }
            for (index, line) in lines.iter().enumerate() {
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
                if state.journal_cursor == Some(index) {
                    ui.painter().rect_filled(row, 0.0, HOVER_SOFT);
                }
                paint_journal_row(ui, row, line);
                if response.clicked() {
                    state.journal_cursor = Some(index);
                    state.history_cursor = Some(line.cursor);
                }
            }
        });
    });
    ui.painter().vline(detail.left(), detail.y_range(), Stroke::new(1.0, HAIRLINE));
    widgets::region(ui, detail.shrink2(vec2(12.0, 8.0)), |ui| {
        ui.label(RichText::new("Détail de l'entrée").font(theme::semibold(12.0)).color(TEXT));
        if let Some(index) = state.journal_cursor {
            if let Some(line) = lines.get(index) {
                pair(ui, "Date", &line.time);
                pair(ui, "Niveau", line.level);
                pair(ui, "Destination", &line.dest);
                ui.label(theme::body(&line.message, TEXT));
            }
        } else {
            ui.label(theme::body("Aucune exécution enregistrée.", TEXT_DIM));
        }
    });
}

fn journal_filters(ui: &mut Ui, state: &mut AppState) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    ui.set_min_width(ui.available_width().max(240.0));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let selected = period_index(state.period);
        if let Some(index) = widgets::segment(ui, &["7 jours", "30 jours", "Tout"], selected, "Période du journal") {
            state.period = period_from(index);
        }
        let level = match state.journal_level {
            JournalLevel::All => 0,
            JournalLevel::Info => 1,
            JournalLevel::Warn => 2,
            JournalLevel::Error => 3,
        };
        if let Some(index) = widgets::segment(ui, &["Tout", "Infos", "Avertissements", "Erreurs"], level, "Niveau") {
            state.journal_level = match index {
                1 => JournalLevel::Info,
                2 => JournalLevel::Warn,
                3 => JournalLevel::Error,
                _ => JournalLevel::All,
            };
        }
        let destinations = state
            .history
            .iter()
            .map(|entry| entry.destination_label.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let current = state.journal_dest.clone().unwrap_or_else(|| "Toutes".into());
        let combo_w = 132.0_f32.min(ui.available_width().max(96.0));
        egui::ComboBox::from_id_salt("journal-destination")
            .selected_text(widgets::ellipsize_to(ui, &current, theme::regular(12.0), combo_w - 24.0))
            .width(combo_w)
            .show_ui(ui, |ui| {
                if ui.selectable_label(state.journal_dest.is_none(), "Toutes").clicked() {
                    state.journal_dest = None;
                }
                for label in destinations {
                    let active = state.journal_dest.as_deref() == Some(label.as_str());
                    if ui.selectable_label(active, &label).clicked() {
                        state.journal_dest = Some(label);
                    }
                }
            });
        let mut query = state.journal_query.clone();
        let text_w = ui.available_width().clamp(72.0, 180.0);
        if ui.add(egui::TextEdit::singleline(&mut query).hint_text("Filtrer le texte").desired_width(text_w)).changed() {
            state.journal_query = query;
        }
    });
}

fn paint_journal_row(ui: &Ui, row: Rect, line: &Line) {
    let painter = ui.painter().with_clip_rect(row);
    let time = if line.time == "en cours" {
        "en cours".into()
    } else {
        history::format_recent(&line.time)
    };
    let time_w = 148.0_f32.min(row.width() * 0.30);
    let level_w = 78.0;
    let dest_w = 110.0_f32.min((row.width() - time_w - level_w - 48.0).max(36.0) * 0.4);
    let x0 = row.left() + 4.0;
    let color = if line.level == "ERREUR" { TEXT } else { TEXT_DIM };
    painter.text(egui::pos2(x0, row.center().y), Align2::LEFT_CENTER, widgets::ellipsize_to(ui, &time, theme::mono(12.0), time_w - 8.0), theme::mono(12.0), TEXT_FAINT);
    let level_x = x0 + time_w;
    widgets::pill(ui, egui::pos2(level_x + 6.0, row.center().y), if line.level == "ERREUR" { DANGER } else { TEXT_DIM });
    painter.text(egui::pos2(level_x + 14.0, row.center().y), Align2::LEFT_CENTER, line.level, theme::semibold(12.0), color);
    let dest_x = level_x + level_w;
    painter.text(
        egui::pos2(dest_x, row.center().y),
        Align2::LEFT_CENTER,
        widgets::ellipsize_to(ui, &line.dest, theme::mono(12.0), dest_w),
        theme::mono(12.0),
        TEXT_DIM,
    );
    let msg_x = dest_x + dest_w + 8.0;
    painter.text(
        egui::pos2(msg_x, row.center().y),
        Align2::LEFT_CENTER,
        widgets::ellipsize_to(ui, &line.message, theme::mono(12.0), (row.right() - msg_x - 4.0).max(8.0)),
        theme::mono(12.0),
        color,
    );
}

fn journal_lines(state: &AppState) -> Vec<Line> {
    let mut lines = Vec::new();
    let newest = state.backups_newest_first();
    for (cursor, entry) in newest.iter().enumerate() {
        if !accepts_period(entry, state.period) {
            continue;
        }
        if let Some(dest) = &state.journal_dest {
            if &entry.destination_id != dest && &entry.destination_label != dest {
                continue;
            }
        }
        let start = Line {
            time: entry.started_at.clone(),
            level: "INFO",
            dest: entry.destination_label.clone(),
            message: format!("Début · {}", history::kind_label(&entry.kind)),
            cursor,
        };
        let end_level = if matches!(entry.result.as_str(), "avec_erreurs" | "echec" | "disque_plein") { "ERREUR" } else if entry.result == "annulee" { "AVERT." } else { "INFO" };
        let end = Line {
            time: entry.finished_at.clone(),
            level: end_level,
            dest: entry.destination_label.clone(),
            message: format!("Fin · {}", history::result_label(&entry.result)),
            cursor,
        };
        push_line(&mut lines, state, start);
        push_line(&mut lines, state, end);
        for error in &entry.errors {
            push_line(&mut lines, state, Line {
                time: entry.finished_at.clone(),
                level: "ERREUR",
                dest: entry.destination_label.clone(),
                message: format!("{} — {}", error.message, error.path),
                cursor,
            });
        }
    }
    if let Some(live) = state.snapshot() {
        push_line(&mut lines, state, Line {
            time: "en cours".into(),
            level: "INFO",
            dest: state.selected_dest().map(|dest| dest.title()).unwrap_or_else(|| "—".into()),
            message: format!("{} — {}", live.phase, live.current),
            cursor: 0,
        });
    }
    lines
}

fn push_line(lines: &mut Vec<Line>, state: &AppState, line: Line) {
    let keep = match state.journal_level {
        JournalLevel::All => true,
        JournalLevel::Info => line.level == "INFO",
        JournalLevel::Warn => line.level == "AVERT.",
        JournalLevel::Error => line.level == "ERREUR",
    };
    if !keep {
        return;
    }
    if !state.journal_query.is_empty() {
        let query = state.journal_query.to_lowercase();
        let hay = format!("{} {} {}", line.message, line.dest, line.level).to_lowercase();
        if !hay.contains(&query) {
            return;
        }
    }
    lines.push(line);
}

pub fn status(ui: &Ui, state: &AppState, rect: Rect, y: f32) {
    let middle = state.status_note.clone().or_else(|| state.block_reason()).unwrap_or_else(|| {
        if let Some(live) = state.snapshot() {
            format!("{} · {}", live.phase, live.current)
        } else {
            "Prêt".into()
        }
    });
    let (online, offline) = state.online_counts();
    let last = state.last_backup().map(|entry| history::format_recent(&entry.finished_at)).unwrap_or_else(|| "aucune".into());
    let pieces = [
        middle,
        format!("{} dossiers cochés", state.checked_count()),
        format!("Dernière sauvegarde : {last}"),
        format!("Destinations : {online} en ligne · {offline} hors ligne"),
    ];
    super::fit_status(ui, rect, y, &pieces, &state::version_label(), 12.0);
}
