//! Tokens du thème « sombre éclipse ». Aucune couleur hors de cette liste.

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
};

pub const BG: Color32 = Color32::from_rgb(0x07, 0x07, 0x08);
pub const SURFACE: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xB7, 0xB3, 0xAD);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x8A, 0x8A, 0x8E);
pub const BORDER: Color32 = Color32::from_rgba_unmultiplied_const(245, 245, 247, 26);
pub const HAIRLINE: Color32 = Color32::from_rgba_unmultiplied_const(245, 245, 247, 15);
pub const CONTROL_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(245, 245, 247, 56);
pub const HOVER: Color32 = Color32::from_rgba_unmultiplied_const(245, 245, 247, 26);
pub const HOVER_SOFT: Color32 = Color32::from_rgba_unmultiplied_const(245, 245, 247, 15);
pub const ACCENT: Color32 = Color32::from_rgb(0xA2, 0xFF, 0xA2);
pub const INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const OK: Color32 = Color32::from_rgb(0x1F, 0x7A, 0x3D);
pub const DANGER: Color32 = Color32::from_rgb(0xB4, 0x23, 0x18);

pub const RADIUS_CARD: u8 = 12;
pub const RADIUS_CONTROL: u8 = 8;
pub const RADIUS_SMALL: u8 = 3;

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    install_fonts(ctx);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = BG;
    visuals.weak_text_color = Some(TEXT_DIM);
    visuals.hyperlink_color = TEXT;
    visuals.warn_fg_color = TEXT_DIM;
    visuals.error_fg_color = TEXT;
    visuals.window_corner_radius = CornerRadius::same(RADIUS_CARD);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_CONTROL);
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.slider_trailing_fill = true;
    visuals.button_frame = false;
    style_widget(&mut visuals.widgets.noninteractive, TEXT_DIM, SURFACE, BORDER);
    style_widget(&mut visuals.widgets.inactive, TEXT, SURFACE, CONTROL_BORDER);
    style_widget(&mut visuals.widgets.hovered, TEXT, HOVER_SOFT, CONTROL_BORDER);
    style_widget(&mut visuals.widgets.active, TEXT, HOVER, ACCENT);
    style_widget(&mut visuals.widgets.open, TEXT, SURFACE, BORDER);
    ctx.set_visuals(visuals.clone());
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 32.0;
        style.visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_CONTROL);
        for (text_style, size) in [
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Body, 13.0),
            (egui::TextStyle::Button, 13.0),
            (egui::TextStyle::Heading, 15.0),
            (egui::TextStyle::Monospace, 12.0),
        ] {
            if let Some(font) = style.text_styles.get_mut(&text_style) {
                font.size = size;
                if text_style == egui::TextStyle::Monospace {
                    font.family = FontFamily::Monospace;
                }
            }
        }
    });
}

fn style_widget(widget: &mut egui::style::WidgetVisuals, fg: Color32, fill: Color32, stroke: Color32) {
    widget.fg_stroke = Stroke::new(1.0, fg);
    widget.bg_stroke = Stroke::new(1.0, stroke);
    widget.bg_fill = fill;
    widget.weak_bg_fill = fill;
    widget.corner_radius = CornerRadius::same(RADIUS_CONTROL);
    widget.expansion = 0.0;
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("Inter".into(), Arc::new(FontData::from_static(INTER_REGULAR)));
    fonts.font_data.insert(
        "InterMedium".into(),
        Arc::new(FontData::from_static(INTER_MEDIUM)),
    );
    fonts.font_data.insert(
        "InterSemi".into(),
        Arc::new(FontData::from_static(INTER_SEMIBOLD)),
    );
    fonts.font_data.insert(
        "InterBold".into(),
        Arc::new(FontData::from_static(INTER_BOLD)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "Inter".into());
    fonts.families.insert(
        FontFamily::Name("Medium".into()),
        vec!["InterMedium".into()],
    );
    fonts.families.insert(
        FontFamily::Name("Semi".into()),
        vec!["InterSemi".into()],
    );
    fonts.families.insert(FontFamily::Name("Bold".into()), vec!["InterBold".into()]);
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("Consolas".into(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "Consolas".into());
    }
    ctx.set_fonts(fonts);
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Semi".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Bold".into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn kicker(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .font(semibold(11.0))
        .color(ACCENT)
        .extra_letter_spacing(0.88)
}

pub fn title_state(text: &str) -> RichText {
    RichText::new(text)
        .font(bold(28.0))
        .color(TEXT)
        .extra_letter_spacing(-0.56)
}

pub fn section(text: &str) -> RichText {
    RichText::new(text).font(semibold(15.0)).color(TEXT)
}

pub fn body(text: &str, color: Color32) -> RichText {
    RichText::new(text).font(regular(13.0)).color(color)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        lerp_u8(a.r(), b.r(), t),
        lerp_u8(a.g(), b.g(), t),
        lerp_u8(a.b(), b.b(), t),
        lerp_u8(a.a(), b.a(), t),
    )
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8
}

pub fn fade(color: Color32, opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (f32::from(color.a()) * opacity.clamp(0.0, 1.0)).round() as u8,
    )
}

pub fn load_png(ctx: &egui::Context, name: &str, png: &[u8]) -> egui::TextureHandle {
    let icon = eframe::icon_data::from_png_bytes(png).expect(name);
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}
