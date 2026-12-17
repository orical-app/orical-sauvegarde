//! Barre haute, sélecteur de mode, bannière et barre d'état.

mod avance;
mod basique;
mod widgets;

use egui::{Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::config::UiMode;
use crate::state::{self, AppState};
use crate::theme::{self, BORDER, DANGER, HAIRLINE, TEXT, TEXT_DIM, TEXT_FAINT};

use widgets::segment;

pub fn show(state: &mut AppState, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect().intersect(ui.clip_rect());
    let advanced = state.config.ui_mode == UiMode::Avance;
    let status_h = 28.0;
    let journal_h = if advanced {
        if state.journal_shown(full.height()) {
            state.journal_height.clamp(120.0, 320.0)
        } else {
            28.0
        }
    } else {
        0.0
    };
    let status_rect = Rect::from_min_max(egui::pos2(full.left(), full.bottom() - status_h), full.right_bottom());
    let above_status = status_rect.top();
    let journal_rect = Rect::from_min_max(egui::pos2(full.left(), above_status - journal_h), egui::pos2(full.right(), above_status));
    let body_bottom = if advanced { journal_rect.top() } else { above_status };
    let body_rect = Rect::from_min_max(full.left_top(), egui::pos2(full.right(), body_bottom));
    if advanced {
        widgets::region(ui, journal_rect, |ui| {
            let rect = ui.max_rect().intersect(journal_rect);
            avance::journal(ui, state, rect, full.height(), full.width());
        });
    }
    widgets::region(ui, body_rect, |ui| {
        let width = body_rect.width();
        let body_h = ui.available_height();
        top_bar(ui, state);
        if let Some((text, error)) = state.flash_text() {
            banner(ui, text, error);
        }
        if advanced {
            avance::toolbar(ui, state);
        }
        let body_h = ui.available_height().min(body_h);
        if advanced {
            avance::body(ui, state, width, full.height(), body_h);
        } else {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), ui.available_height()), Layout::top_down(Align::Min), |ui| {
                basique::view(ui, state);
            });
        }
    });
    widgets::region(ui, status_rect, |ui| status_bar(ui, state));
    if state.show_about {
        about(&ctx, state);
    }
}

fn top_bar(ui: &mut Ui, state: &mut AppState) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    let rule = Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 1.0),
        rect.right_bottom(),
    );
    ui.painter().rect_filled(rule, 0.0, HAIRLINE);

    let mut cursor = rect.left() + 12.0;
    let logo = Rect::from_center_size(
        egui::pos2(cursor + 8.0, rect.center().y),
        vec2(16.0, 16.0),
    );
    ui.painter().image(
        state.logo_small.id(),
        logo,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    cursor += 16.0 + 8.0;
    ui.painter().text(
        egui::pos2(cursor, rect.center().y),
        Align2::LEFT_CENTER,
        "Orical Sauvegarde",
        theme::semibold(13.0),
        TEXT,
    );
    cursor += widgets::text_width(ui, "Orical Sauvegarde", theme::semibold(13.0)) + 16.0;

    let mode = state.config.ui_mode;
    let selected = if mode == UiMode::Basique { 0 } else { 1 };
    let basique = UiMode::Basique.label();
    let avance = UiMode::Avance.label();
    let segment_width = widgets::text_width(ui, basique, theme::medium(12.0))
        + widgets::text_width(ui, avance, theme::medium(12.0))
        + 44.0;
    let mode_label_w = widgets::text_width(ui, "Mode", theme::regular(12.0));
    let block_w = mode_label_w + 8.0 + segment_width;
    let mode_rect = Rect::from_min_size(
        egui::pos2(rect.right() - 12.0 - block_w, rect.top()),
        vec2(block_w, 32.0),
    );
    if state.config.ui_mode == UiMode::Avance && cursor + 8.0 < mode_rect.left() {
        let menu_rect = Rect::from_min_max(
            egui::pos2(cursor, rect.top()),
            egui::pos2(mode_rect.left() - 8.0, rect.bottom()),
        );
        widgets::region(ui, menu_rect, |ui| avance::menus(ui, state));
    }
    widgets::region(ui, mode_rect, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(index) = segment(ui, &[basique, avance], selected, "Mode") {
                let next = if index == 0 { UiMode::Basique } else { UiMode::Avance };
                state.set_mode(next);
            }
            ui.label(RichText::new("Mode").font(theme::regular(12.0)).color(TEXT_FAINT));
        });
    });
}

fn banner(ui: &mut Ui, text: &str, error: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::SURFACE);
    let shown = widgets::ellipsize_to(ui, text, theme::regular(12.0), (rect.width() - 24.0).max(8.0));
    ui.painter().with_clip_rect(rect).text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        shown,
        theme::regular(12.0),
        if error { TEXT } else { TEXT_DIM },
    );
    if error {
        widgets::pill(ui, egui::pos2(rect.left() + 6.0, rect.center().y), DANGER);
    }
}

fn status_bar(ui: &mut Ui, state: &AppState) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, theme::BG);
    ui.painter().rect_filled(
        Rect::from_min_max(rect.left_top(), egui::pos2(rect.right(), rect.top() + 1.0)),
        0.0,
        HAIRLINE,
    );
    let y = rect.center().y;
    if state.config.ui_mode == UiMode::Basique {
        let left = format!("{} dossiers cochés", state.checked_count());
        let middle = state
            .status_note
            .clone()
            .or_else(|| state.block_reason())
            .unwrap_or_else(|| "Prêt".into());
        let pieces = [left, middle];
        fit_status(ui, rect, y, &pieces, &state::version_label(), 16.0);
    } else {
        avance::status(ui, state, rect, y);
    }
}

pub(crate) fn fit_status(ui: &Ui, rect: Rect, y: f32, pieces: &[String], right: &str, margin: f32) {
    let font = theme::regular(12.0);
    let right_w = widgets::text_width(ui, right, font.clone());
    let limit = rect.right() - margin - right_w - 12.0;
    let painter = ui.painter().with_clip_rect(rect);
    let mut x = rect.left() + margin;
    for (index, piece) in pieces.iter().enumerate() {
        if x >= limit - 8.0 {
            break;
        }
        if index > 0 {
            painter.vline(x, rect.top() + 6.0..=rect.bottom() - 6.0, Stroke::new(1.0, HAIRLINE));
            x += 8.0;
        }
        let shown = widgets::ellipsize_to(ui, piece, font.clone(), (limit - x).max(8.0));
        painter.text(egui::pos2(x, y), Align2::LEFT_CENTER, &shown, font.clone(), TEXT_DIM);
        x += widgets::text_width(ui, &shown, font.clone()) + 8.0;
        if shown != *piece {
            break;
        }
    }
    painter.text(
        egui::pos2(rect.right() - margin - right_w, y),
        Align2::LEFT_CENTER,
        right,
        font,
        TEXT_DIM,
    );
}

fn about(ctx: &egui::Context, state: &mut AppState) {
    let mut open = state.show_about;
    egui::Window::new("À propos")
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(theme::section("Orical Sauvegarde"));
            ui.add_space(8.0);
            ui.label(theme::body(&format!("Version {}", env!("CARGO_PKG_VERSION")), TEXT_DIM));
        });
    state.show_about = open;
}

pub(crate) fn card_stroke(ui: &Ui, rect: Rect, selected: bool) {
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_CARD), theme::SURFACE);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_CARD),
        Stroke::new(1.0, if selected { theme::ACCENT } else { BORDER }),
        StrokeKind::Inside,
    );
}
