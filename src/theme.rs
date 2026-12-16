//! Thème sombre : fond #0D0D0D, accent vert forêt, texte blanc.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};

pub const BG: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x0D);
pub const SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
pub const SURFACE_2: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x1C);
pub const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2A);
pub const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF5);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xAA);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6E, 0x6E, 0x76);
pub const ACCENT: Color32 = Color32::from_rgb(0x1A, 0x5D, 0x3A);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x21, 0x73, 0x48);
pub const ACCENT_ACTIVE: Color32 = Color32::from_rgb(0x14, 0x4A, 0x2E);
pub const ACCENT_LINE: Color32 = Color32::from_rgb(0x3F, 0xA3, 0x6A);
pub const DANGER: Color32 = Color32::from_rgb(0xB9, 0x4A, 0x3E);

static BOLD_READY: AtomicBool = AtomicBool::new(false);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    install_fonts(ctx);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(0x10, 0x10, 0x10);
    visuals.weak_text_color = Some(TEXT_DIM);
    visuals.hyperlink_color = ACCENT_LINE;
    visuals.warn_fg_color = Color32::from_rgb(0xD1, 0xA1, 0x3D);
    visuals.error_fg_color = DANGER;
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.selection.bg_fill = Color32::from_rgb(0x3A, 0x3A, 0x3A);
    visuals.selection.stroke = Stroke::new(1.0, TEXT_DIM);
    visuals.slider_trailing_fill = true;
    visuals.button_frame = false;
    visuals.interact_cursor = Some(CursorIcon::PointingHand);
    style_widget(&mut visuals.widgets.noninteractive, TEXT_DIM, SURFACE, BORDER);
    style_widget(&mut visuals.widgets.inactive, TEXT, SURFACE_2, BORDER);
    style_widget(
        &mut visuals.widgets.hovered,
        TEXT,
        Color32::from_rgb(0x24, 0x24, 0x24),
        Color32::from_rgb(0x3A, 0x3A, 0x3A),
    );
    style_widget(
        &mut visuals.widgets.active,
        TEXT,
        SURFACE_2,
        Color32::from_rgb(0x8A, 0x8A, 0x8E),
    );
    style_widget(&mut visuals.widgets.open, TEXT, SURFACE_2, BORDER);
    ctx.set_visuals(visuals.clone());
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 8.0);
        style.spacing.interact_size.y = 34.0;
        for (text_style, size) in [
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Heading, 22.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            if let Some(font) = style.text_styles.get_mut(&text_style) {
                font.size = size;
            }
        }
    });
}

fn style_widget(widget: &mut egui::style::WidgetVisuals, fg: Color32, fill: Color32, stroke: Color32) {
    widget.fg_stroke = Stroke::new(1.0, fg);
    widget.bg_stroke = Stroke::new(1.0, stroke);
    widget.bg_fill = fill;
    widget.weak_bg_fill = fill;
    widget.corner_radius = CornerRadius::same(8);
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "SegoeUI".into(),
            Arc::new(FontData::from_owned(bytes)),
        );
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "SegoeUI".into());
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeuib.ttf") {
        fonts
            .font_data
            .insert("SegoeUIBold".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.insert(
            FontFamily::Name("Bold".into()),
            vec!["SegoeUIBold".into()],
        );
        BOLD_READY.store(true, Ordering::Relaxed);
    }
    ctx.set_fonts(fonts);
}

pub fn title_font(size: f32) -> FontId {
    if BOLD_READY.load(Ordering::Relaxed) {
        FontId::new(size, FontFamily::Name("Bold".into()))
    } else {
        FontId::new(size, FontFamily::Proportional)
    }
}

pub fn content_frame() -> Frame {
    Frame::new()
        .fill(BG)
        .inner_margin(Margin::symmetric(28, 22))
}

pub fn bar_frame() -> Frame {
    Frame::new().fill(BG).inner_margin(Margin::symmetric(20, 0))
}

pub fn nav_tab(ui: &mut Ui, label: &str, active: bool) -> Response {
    let width = label.chars().count() as f32 * 7.2 + 16.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    if response.hovered() && !active {
        ui.painter().rect_filled(rect, 6.0, SURFACE);
    }
    ui.painter().text(
        rect.center() + vec2(0.0, -1.0),
        Align2::CENTER_CENTER,
        label,
        FontId::new(13.0, FontFamily::Proportional),
        if active { TEXT } else { TEXT_DIM },
    );
    if active {
        let line = Rect::from_min_max(
            Pos2::new(rect.left() + 6.0, rect.bottom() - 1.0),
            Pos2::new(rect.right() - 6.0, rect.bottom()),
        );
        ui.painter().rect_filled(line, 1.0, TEXT);
    }
    response
}

pub enum ButtonKind {
    Primary,
    Ghost,
    Danger,
}

pub fn button(ui: &mut Ui, text: &str, kind: ButtonKind, enabled: bool) -> Response {
    let width = (text.chars().count() as f32 * 7.6 + 36.0).clamp(124.0, 360.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), sense);
    let (fill, stroke, fg) = match kind {
        ButtonKind::Primary if !enabled => (SURFACE_2, BORDER, TEXT_FAINT),
        ButtonKind::Primary if response.is_pointer_button_down_on() => (ACCENT_ACTIVE, ACCENT, TEXT),
        ButtonKind::Primary if response.hovered() => (ACCENT_HOVER, ACCENT_HOVER, TEXT),
        ButtonKind::Primary => (ACCENT, ACCENT, TEXT),
        ButtonKind::Danger if enabled && response.hovered() => (Color32::from_rgb(0x3A, 0x18, 0x16), DANGER, TEXT),
        ButtonKind::Danger => (BG, DANGER, if enabled { TEXT } else { TEXT_FAINT }),
        ButtonKind::Ghost if enabled && response.hovered() => (SURFACE_2, BORDER, TEXT),
        ButtonKind::Ghost => (BG, BORDER, if enabled { TEXT } else { TEXT_FAINT }),
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    if !matches!(kind, ButtonKind::Primary) || !enabled {
        ui.painter()
            .rect_stroke(rect, 8.0, Stroke::new(1.0, stroke), StrokeKind::Inside);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(14.0, FontFamily::Proportional),
        fg,
    );
    response
}

pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).size(size).color(color));
}

pub fn strong(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).size(size).color(color).font(title_font(size)));
}
