//! Contrôles plats : boutons, pastilles, barres, filet, cases.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Key, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, vec2,
};

use crate::theme::{self, ACCENT, BORDER, CONTROL_BORDER, DANGER, HOVER, HOVER_SOFT, INK, SURFACE, TEXT, TEXT_DIM, TEXT_FAINT};

pub fn accent_rule(ui: &Ui, rect: Rect) {
    const STOPS: [(f32, [u8; 3]); 4] = [
        (0.0, [0xA2, 0xFF, 0xA2]),
        (0.40, [0x4A, 0x88, 0x4A]),
        (0.72, [0x28, 0x61, 0x28]),
        (1.0, [0x0E, 0x36, 0x0E]),
    ];
    let segments = 64;
    let width = rect.width() / segments as f32;
    for index in 0..segments {
        let t = (index as f32 + 0.5) / segments as f32;
        let color = gradient_at(&STOPS, t);
        let mut piece = rect;
        piece.set_left(rect.left() + index as f32 * width);
        piece.set_right(if index + 1 == segments {
            rect.right()
        } else {
            rect.left() + (index + 1) as f32 * width
        });
        ui.painter().rect_filled(piece, 0.0, color);
    }
}

fn gradient_at(stops: &[(f32, [u8; 3])], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mut lower = stops[0];
    let mut upper = *stops.last().unwrap_or(&stops[0]);
    for window in stops.windows(2) {
        if t >= window[0].0 && t <= window[1].0 {
            lower = window[0];
            upper = window[1];
            break;
        }
    }
    let span = (upper.0 - lower.0).max(0.0001);
    let local = (t - lower.0) / span;
    Color32::from_rgb(
        lerp(lower.1[0], upper.1[0], local),
        lerp(lower.1[1], upper.1[1], local),
        lerp(lower.1[2], upper.1[2], local),
    )
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8
}

pub enum ButtonStyle {
    Primary,
    Secondary,
    Danger,
}

/// Dessine dans `rect` sans agrandir le parent. Le contenu qui dépasse est coupé.
pub fn region<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect);
    child.set_min_width(rect.width());
    child.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    add(&mut child)
}

pub fn button(ui: &mut Ui, text: &str, style: ButtonStyle, enabled: bool, width: f32, height: f32) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let id = response.id;
    let hover = ui.ctx().animate_bool_with_time(id.with("hover"), response.hovered() && enabled, 0.15);
    let focus = ui.ctx().animate_bool_with_time(id.with("focus"), response.has_focus(), 0.15);
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    let font = theme::medium(13.0);
    let shown = ellipsize_to(ui, text, font.clone(), (rect.width() - 12.0).max(8.0));
    let text_painter = painter.with_clip_rect(rect);
    match style {
        ButtonStyle::Primary => {
            if enabled {
                painter.rect_filled(rect, radius, ACCENT);
                if hover > 0.01 {
                    painter.rect_stroke(rect, radius, Stroke::new(hover, INK), StrokeKind::Inside);
                }
                text_painter.text(rect.center(), Align2::CENTER_CENTER, shown, font, INK);
            } else {
                painter.rect_filled(rect, radius, SURFACE);
                painter.rect_stroke(rect, radius, Stroke::new(1.0, CONTROL_BORDER), StrokeKind::Inside);
                text_painter.text(rect.center(), Align2::CENTER_CENTER, shown, font, TEXT_FAINT);
            }
        }
        ButtonStyle::Secondary => {
            let fill = theme::mix(Color32::TRANSPARENT, HOVER_SOFT, hover);
            let fg = theme::fade(TEXT, if enabled { 1.0 } else { 0.4 });
            painter.rect_filled(rect, radius, fill);
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::fade(CONTROL_BORDER, if enabled { 1.0 } else { 0.4 })), StrokeKind::Inside);
            text_painter.text(rect.center(), Align2::CENTER_CENTER, shown, font, fg);
        }
        ButtonStyle::Danger => {
            let fill = theme::fade(DANGER, if enabled { 1.0 } else { 0.4 });
            painter.rect_filled(rect, radius, fill);
            text_painter.text(rect.center(), Align2::CENTER_CENTER, shown, font, theme::fade(TEXT, if enabled { 1.0 } else { 0.4 }));
        }
    }
    if focus > 0.01 {
        let ring = rect.expand(2.0);
        painter.rect_stroke(ring, CornerRadius::same(theme::RADIUS_CONTROL + 2), Stroke::new(2.0 * focus, ACCENT), StrokeKind::Inside);
    }
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, text));
    response
}

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    let focus = ui.ctx().animate_bool_with_time(response.id.with("focus"), response.has_focus(), 0.15);
    if focus > 0.01 {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(theme::RADIUS_CONTROL + 2),
            Stroke::new(2.0 * focus, ACCENT),
            StrokeKind::Inside,
        );
    }
}

pub fn checkbox(ui: &mut Ui, checked: bool, enabled: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered() && enabled, 0.15);
    let painter = ui.painter();
    let radius = CornerRadius::same(theme::RADIUS_SMALL);
    if checked {
        painter.rect_filled(rect, radius, theme::fade(ACCENT, if enabled { 1.0 } else { 0.4 }));
        let center = rect.center();
        painter.line_segment([center + vec2(-4.0, 0.2), center + vec2(-1.2, 3.0)], Stroke::new(1.6, INK));
        painter.line_segment([center + vec2(-1.2, 3.0), center + vec2(4.2, -3.2)], Stroke::new(1.6, INK));
    } else {
        painter.rect_filled(rect, radius, theme::mix(Color32::TRANSPARENT, HOVER, hover));
        painter.rect_stroke(rect, radius, Stroke::new(1.0, CONTROL_BORDER), StrokeKind::Inside);
    }
    focus_ring(ui, &response, rect);
    response.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, label));
    response
}

pub fn segment(ui: &mut Ui, options: &[&str], selected: usize, label: &str) -> Option<usize> {
    ui.horizontal(|ui| {
        let fonts = options
            .iter()
            .map(|text| ui.painter().layout_no_wrap(text.to_string(), theme::medium(12.0), TEXT))
            .collect::<Vec<_>>();
        let widths: Vec<f32> = fonts.iter().map(|galley| galley.size().x + 20.0).collect();
        let total = widths.iter().sum::<f32>() + 4.0;
        let (rect, _) = ui.allocate_exact_size(vec2(total, 24.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_CONTROL), SURFACE);
        ui.painter().rect_stroke(rect, CornerRadius::same(theme::RADIUS_CONTROL), Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let mut x = rect.left() + 2.0;
        let mut clicked = None;
        for (index, text) in options.iter().enumerate() {
            let piece = Rect::from_min_size(Pos2::new(x, rect.top() + 3.0), vec2(widths[index], 18.0));
            let response = ui.interact(piece, ui.scope_id().with((label, index)), Sense::click());
            let active = index == selected;
            let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.15);
            if active {
                ui.painter().rect_filled(piece, CornerRadius::same(6), HOVER);
            } else if hover > 0.01 {
                ui.painter().rect_filled(piece, CornerRadius::same(6), theme::fade(HOVER_SOFT, hover));
            }
            ui.painter().text(
                piece.center(),
                Align2::CENTER_CENTER,
                *text,
                theme::medium(12.0),
                if active { TEXT } else { TEXT_DIM },
            );
            focus_ring(ui, &response, piece);
            response.widget_info(|| {
                WidgetInfo::selected(egui::Role::RadioButton, true, active, format!("{label} {text}"))
            });
            if response.clicked() {
                clicked = Some(index);
            }
            if response.has_focus() {
                let shift = if ui.input(|input| input.key_pressed(Key::ArrowRight)) {
                    Some(1isize)
                } else if ui.input(|input| input.key_pressed(Key::ArrowLeft)) {
                    Some(-1isize)
                } else {
                    None
                };
                if let Some(delta) = shift {
                    let next = (selected as isize + delta).rem_euclid(options.len() as isize) as usize;
                    clicked = Some(next);
                    response.request_focus();
                }
            }
            x += widths[index];
        }
        clicked
    })
    .inner
}

pub fn pill(ui: &Ui, center: Pos2, color: Color32) {
    ui.painter().circle_filled(center, 3.0, color);
}

pub fn track_bar(ui: &Ui, rect: Rect, fraction: f32) {
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_SMALL), HOVER);
    let mut fill = rect;
    fill.set_right(rect.left() + rect.width() * fraction.clamp(0.0, 1.0));
    if fill.width() > 0.5 {
        ui.painter().rect_filled(fill, CornerRadius::same(theme::RADIUS_SMALL), ACCENT);
    }
}

pub fn icon_shield(ui: &Ui, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.42;
    let points = [
        c + vec2(0.0, -s),
        c + vec2(s * 0.85, -s * 0.55),
        c + vec2(s * 0.85, s * 0.15),
        c + vec2(0.0, s),
        c + vec2(-s * 0.85, s * 0.15),
        c + vec2(-s * 0.85, -s * 0.55),
    ];
    ui.painter().line(points.iter().copied().chain(std::iter::once(points[0])).collect::<Vec<_>>(), Stroke::new(1.5, color));
}

pub fn icon_folder(ui: &Ui, rect: Rect, color: Color32) {
    let r = Rect::from_center_size(rect.center(), vec2(rect.width() * 0.62, rect.height() * 0.46));
    ui.painter().rect_stroke(r, CornerRadius::same(2), Stroke::new(1.4, color), StrokeKind::Inside);
    let tab = Rect::from_min_size(r.left_top() + vec2(2.0, -4.0), vec2(r.width() * 0.42, 5.0));
    ui.painter().rect_stroke(tab, CornerRadius::same(1), Stroke::new(1.2, color), StrokeKind::Inside);
}

pub fn icon_disk(ui: &Ui, rect: Rect, color: Color32) {
    let r = Rect::from_center_size(rect.center(), Vec2::splat(rect.width().min(rect.height()) * 0.62));
    ui.painter().circle_stroke(r.center(), r.width() * 0.5, Stroke::new(1.4, color));
    ui.painter().circle_stroke(r.center(), r.width() * 0.16, Stroke::new(1.2, color));
}

pub fn icon_box(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, CornerRadius::same(theme::RADIUS_CONTROL), SURFACE);
    ui.painter().rect_stroke(rect, CornerRadius::same(theme::RADIUS_CONTROL), Stroke::new(1.0, BORDER), StrokeKind::Inside);
}

pub fn ellipsize_to(ui: &Ui, text: &str, font: FontId, max_width: f32) -> String {
    if max_width <= 8.0 {
        return "…".into();
    }
    let full = ui.painter().layout_no_wrap(text.to_string(), font.clone(), TEXT);
    if full.size().x <= max_width {
        return text.to_string();
    }
    let mut end = text.chars().count();
    while end > 1 {
        end -= 1;
        let cut: String = text.chars().take(end).collect();
        let candidate = format!("{cut}…");
        let galley = ui.painter().layout_no_wrap(candidate.clone(), font.clone(), TEXT);
        if galley.size().x <= max_width {
            return candidate;
        }
    }
    "…".into()
}

pub fn ellipsize_middle(ui: &Ui, text: &str, font: FontId, max_width: f32) -> String {
    if max_width <= 8.0 {
        return "…".into();
    }
    if text_width(ui, text, font.clone()) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut best = "…".to_string();
    let mut keep = 2usize;
    while keep < chars.len() {
        let left = keep / 2;
        let right = keep - left;
        if left == 0 || right == 0 || left + right >= chars.len() {
            break;
        }
        let candidate = format!(
            "{}…{}",
            chars.iter().take(left).collect::<String>(),
            chars.iter().skip(chars.len() - right).collect::<String>()
        );
        if text_width(ui, &candidate, font.clone()) > max_width {
            break;
        }
        best = candidate;
        keep += 1;
    }
    best
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), font, TEXT).size().x
}
