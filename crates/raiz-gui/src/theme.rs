//! Paleta, estilos y tipografía.

use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, ThemePreference, Ui, Visuals};
use raiz_core::model::Confidence;

use crate::settings::ThemePref;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub warn: Color32,
}

impl Palette {
    pub const fn dark() -> Self {
        Self {
            dark: true,
            bg: hex(0x0F1412),
            panel: hex(0x161D1A),
            card: hex(0x1C2521),
            card_hover: hex(0x232E29),
            border: hex(0x26312C),
            text: hex(0xE6EDE9),
            dim: hex(0x9AA8A1),
            accent: hex(0x3DDC97),
            accent_hover: hex(0x5BE6AA),
            on_accent: hex(0x07150E),
            danger: hex(0xFF6B6B),
            warn: hex(0xF5B94C),
        }
    }

    pub const fn light() -> Self {
        Self {
            dark: false,
            bg: hex(0xEEF2F0),
            panel: hex(0xFFFFFF),
            card: hex(0xFFFFFF),
            card_hover: hex(0xF1F6F3),
            border: hex(0xD5DED9),
            text: hex(0x17201C),
            dim: hex(0x5E6D66),
            accent: hex(0x12A36A),
            accent_hover: hex(0x0E8A59),
            on_accent: hex(0xFFFFFF),
            danger: hex(0xD64545),
            warn: hex(0xB26B00),
        }
    }

    pub fn of(ui: &Ui) -> Self {
        if ui.visuals().dark_mode { Self::dark() } else { Self::light() }
    }

    pub fn confidence(&self, c: Confidence) -> Color32 {
        match c {
            Confidence::High => self.accent,
            Confidence::Medium => self.warn,
            Confidence::Low => self.danger,
        }
    }
}

pub const RADIUS: u8 = 9;

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    let r = CornerRadius::same(8);
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = if p.dark { p.bg } else { hex(0xF6F9F7) };
    v.text_edit_bg_color = Some(if p.dark { p.bg } else { hex(0xF6F9F7) });
    v.faint_bg_color = p.card;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.38 } else { 0.30 });
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.slider_trailing_fill = true;
    v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }) };
    v.popup_shadow = v.window_shadow;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = p.card_hover;
    w.inactive.weak_bg_fill = p.card_hover;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = if p.dark { hex(0x2A3731) } else { hex(0xE4EEE9) };
    w.hovered.weak_bg_fill = w.hovered.bg_fill;
    w.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.7));
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = if p.dark { hex(0x33453D) } else { hex(0xD6E6DE) };
    w.active.weak_bg_fill = w.active.bg_fill;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    w.open = w.hovered;
    v
}

/// Aplica tema (claro, oscuro y preferencia) y estilos comunes.
pub fn apply(ctx: &Context, pref: ThemePref) {
    ctx.set_visuals_of(Theme::Dark, visuals(&Palette::dark()));
    ctx.set_visuals_of(Theme::Light, visuals(&Palette::light()));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.window_margin = Margin::same(20);
        s.spacing.menu_margin = Margin::same(10);
        s.spacing.indent = 18.0;
        s.spacing.slider_width = 220.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
        s.spacing.scroll.floating_width = 5.0;
        s.spacing.scroll.floating_allocated_width = 8.0;
        s.text_styles.insert(TextStyle::Body, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(23.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace));
    });
    ctx.set_theme(match pref {
        ThemePref::Dark => ThemePreference::Dark,
        ThemePref::Light => ThemePreference::Light,
        ThemePref::System => ThemePreference::System,
    });
}

/// Color del avatar derivado del nombre.
pub fn avatar_color(name: &str, dark: bool) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in name.to_lowercase().bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let hsva = egui::ecolor::Hsva::new(hue, if dark { 0.42 } else { 0.50 }, if dark { 0.62 } else { 0.72 }, 1.0);
    Color32::from(hsva)
}
