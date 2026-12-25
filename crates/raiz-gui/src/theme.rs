//! Colores, letra y estilos.
//!
//! La paleta sale de lo que dibuja la aplicación: tierra, raíces y brotes. La tierra del
//! jardín es tierra en los dos temas; lo que cambia es el «aire» que hay encima.

use egui::{Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Stroke, TextStyle, Theme, ThemePreference, Ui, Visuals};
use raiz_core::model::Confidence;

use crate::settings::ThemePref;

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    // Superficies
    /// Fondo de las páginas (y «aire» del jardín).
    pub bg: Color32,
    /// Barra lateral y barras fijas.
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub border: Color32,
    // Texto
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    // Señales
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub on_danger: Color32,
    pub warn: Color32,
    pub info: Color32,
    /// Lo que delimita un control sin texto (el interruptor apagado): al menos 3:1.
    pub control: Color32,
}

impl Palette {
    pub const fn dark() -> Self {
        Self {
            dark: true,
            bg: hex(0x1F1813),
            panel: hex(0x18120E),
            card: hex(0x2B211A),
            card_hover: hex(0x372B22),
            border: hex(0x42342A),
            text: hex(0xF3EADB),
            dim: hex(0xBCAC98),
            faint: hex(0x9F9284),
            accent: hex(0xA3CB5C),
            accent_hover: hex(0xB6DB74),
            on_accent: hex(0x1A2409),
            danger: hex(0xF19A85),
            on_danger: hex(0x2C0D05),
            warn: hex(0xEDB544),
            info: hex(0x86BAC9),
            control: hex(0x756B64),
        }
    }

    pub const fn light() -> Self {
        Self {
            dark: false,
            bg: hex(0xECF0E6),
            panel: hex(0xE0E7D8),
            card: hex(0xFBFCF9),
            card_hover: hex(0xF0F4EA),
            border: hex(0xCBD5C0),
            text: hex(0x1E281A),
            dim: hex(0x53604B),
            faint: hex(0x5F6959),
            accent: hex(0x31661C),
            accent_hover: hex(0x27551A),
            on_accent: hex(0xFFFFFF),
            danger: hex(0xA4371F),
            on_danger: hex(0xFFFFFF),
            warn: hex(0x7C5100),
            info: hex(0x276477),
            control: hex(0x848A7D),
        }
    }

    pub const fn get(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn of(ui: &Ui) -> Self {
        Self::get(ui.visuals().dark_mode)
    }

    pub fn of_ctx(ctx: &Context) -> Self {
        Self::get(ctx.global_style().visuals.dark_mode)
    }

    pub fn confidence(&self, c: Confidence) -> Color32 {
        match c {
            Confidence::High => self.accent,
            Confidence::Medium => self.warn,
            Confidence::Low => self.danger,
        }
    }

    /// Fondo suave de un color (avisos, insignias).
    pub fn soft(&self, c: Color32) -> Color32 {
        c.gamma_multiply(if self.dark { 0.15 } else { 0.11 })
    }

    /// Color del aire junto al horizonte.
    pub fn horizon(&self) -> Color32 {
        self.bg.lerp_to_gamma(self.accent, if self.dark { 0.055 } else { 0.10 })
    }

    pub fn press(&self) -> Color32 {
        if self.dark { hex(0x46382D) } else { hex(0xDFE7D4) }
    }

    /// Interruptor apagado: (pista, contorno, pomo). En claro la pista entera lleva el color de control;
    /// en oscuro basta el contorno y el pomo sigue destacando.
    pub fn switch_off(&self) -> (Color32, Color32, Color32) {
        if self.dark { (self.press(), self.control, self.dim) } else { (self.control, self.control, Color32::WHITE) }
    }
}

/// Colores de la tierra, las raíces y las plantas. Iguales en los dos temas salvo el tono.
#[derive(Clone, Copy, Debug)]
pub struct Soil {
    /// De arriba abajo.
    pub layers: [Color32; 4],
    pub line: Color32,
    pub stone: Color32,
    pub speck: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub root: Color32,
    pub tip: Color32,
    /// Raíces de programas que ya no están.
    pub ghost: Color32,
    pub stem: Color32,
    pub leaf: Color32,
    pub leaf_light: Color32,
    pub old: Color32,
    pub dead: Color32,
    pub wood: Color32,
    pub grass: Color32,
}

impl Soil {
    pub const fn get(dark: bool) -> Self {
        if dark {
            Self {
                layers: [hex(0x57402E), hex(0x483324), hex(0x39281C), hex(0x2A1D14)],
                line: hex(0x6B5140),
                stone: hex(0x7A6350),
                speck: hex(0x8A705A),
                text: hex(0xF3EADB),
                dim: hex(0xC9B49C),
                root: hex(0xC9AE88),
                tip: hex(0xF4E7CC),
                ghost: hex(0xE08A6A),
                stem: hex(0x7FA548),
                leaf: hex(0x8DB94E),
                leaf_light: hex(0xB4D777),
                old: hex(0xD9B24A),
                dead: hex(0xA98863),
                wood: hex(0x94704E),
                grass: hex(0x6E8F3E),
            }
        } else {
            Self {
                layers: [hex(0x7A5B42), hex(0x684B35), hex(0x553C2A), hex(0x422E20)],
                line: hex(0x8D6E54),
                stone: hex(0x9A7F69),
                speck: hex(0xA68A72),
                text: hex(0xFBF5EA),
                dim: hex(0xEDDFCD),
                root: hex(0xDCC29D),
                tip: hex(0xFBF0D9),
                ghost: hex(0xF0A184),
                stem: hex(0x5B8A2E),
                leaf: hex(0x5F9731),
                leaf_light: hex(0x8DBB55),
                old: hex(0xC79A2B),
                dead: hex(0x9C7B57),
                wood: hex(0x8A6646),
                grass: hex(0x6A9A3A),
            }
        }
    }

    pub fn of(ui: &Ui) -> Self {
        Self::get(ui.visuals().dark_mode)
    }

    /// Color de la tierra a una profundidad de 0 (superficie) a 1 (fondo).
    pub fn at(&self, t: f32) -> Color32 {
        let x = t.clamp(0.0, 1.0) * (self.layers.len() - 1) as f32;
        let i = (x as usize).min(self.layers.len() - 2);
        self.layers[i].lerp_to_gamma(self.layers[i + 1], x - i as f32)
    }
}

pub const RADIUS: u8 = 10;

// ------------------------------------------------------------------ Letra

const DISPLAY: &str = "raiz-display";
const STRONG: &str = "raiz-strong";
const ICONS: &str = "raiz-icons";
const ICONS_FILL: &str = "raiz-icons-fill";

fn family(name: &'static str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// Títulos y cifras grandes (Bricolage Grotesque).
pub fn display(size: f32) -> FontId {
    FontId::new(size, family(DISPLAY))
}

/// Texto destacado (Figtree seminegrita).
pub fn strong(size: f32) -> FontId {
    FontId::new(size, family(STRONG))
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Rutas y claves del registro.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, family(ICONS))
}

pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, family(ICONS_FILL))
}

/// Fuentes propias por delante de las de egui, que quedan de respaldo.
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8], tweak: FontTweak| {
        f.font_data.insert(name.to_string(), std::sync::Arc::new(FontData::from_static(bytes).tweak(tweak)));
    };
    add("figtree", include_bytes!("../assets/fonts/Figtree_400Regular.ttf"), FontTweak::default());
    add("figtree-600", include_bytes!("../assets/fonts/Figtree_600SemiBold.ttf"), FontTweak::default());
    add("bricolage", include_bytes!("../assets/fonts/BricolageGrotesque_600SemiBold.ttf"), FontTweak::default());
    add("jetbrains", include_bytes!("../assets/fonts/JetBrainsMono_400Regular.ttf"), FontTweak { scale: 0.94, ..Default::default() });
    let glyph = FontTweak { hinting: Some(false), ..Default::default() };
    add("phosphor", include_bytes!("../assets/fonts/Phosphor-Regular.ttf"), glyph.clone());
    add("phosphor-fill", include_bytes!("../assets/fonts/Phosphor-Fill.ttf"), glyph);

    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let chain = |first: &[&str]| first.iter().map(|s| s.to_string()).chain(fallback.iter().cloned()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Proportional, chain(&["figtree"]));
    f.families.insert(family(STRONG), chain(&["figtree-600", "figtree"]));
    f.families.insert(family(DISPLAY), chain(&["bricolage", "figtree-600"]));
    f.families.insert(family(ICONS), chain(&["phosphor"]));
    f.families.insert(family(ICONS_FILL), chain(&["phosphor-fill"]));
    let mono = f.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    f.families.insert(FontFamily::Monospace, std::iter::once("jetbrains".to_string()).chain(mono).collect());
    f
}

// ------------------------------------------------------------------ Estilos de egui

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    let r = CornerRadius::same(RADIUS);
    let field = if p.dark { hex(0x150F0B) } else { hex(0xFFFFFF) };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.extreme_bg_color = field;
    v.text_edit_bg_color = Some(field);
    v.faint_bg_color = p.card;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.accent.gamma_multiply(if p.dark { 0.34 } else { 0.26 });
    v.selection.stroke = Stroke::new(1.0, if p.dark { p.text } else { p.accent_hover });
    v.slider_trailing_fill = true;
    v.window_shadow = egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(if p.dark { 130 } else { 45 }) };
    v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if p.dark { 110 } else { 40 }) };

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

    w.hovered.bg_fill = p.press();
    w.hovered.weak_bg_fill = p.press();
    w.hovered.bg_stroke = Stroke::new(1.0, p.faint);
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    w.active = w.hovered;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);

    w.open = w.hovered;
    v
}

/// Aplica tema (claro, oscuro o el de Windows) y estilos comunes.
pub fn apply(ctx: &Context, pref: ThemePref) {
    ctx.set_visuals_of(Theme::Dark, visuals(&Palette::dark()));
    ctx.set_visuals_of(Theme::Light, visuals(&Palette::light()));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.window_margin = Margin::same(24);
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.indent = 18.0;
        s.spacing.slider_width = 240.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
        s.spacing.scroll.floating_width = 5.0;
        s.spacing.scroll.floating_allocated_width = 10.0;
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.35;
        s.text_styles.insert(TextStyle::Body, body(14.5));
        s.text_styles.insert(TextStyle::Button, strong(14.5));
        s.text_styles.insert(TextStyle::Small, body(12.5));
        s.text_styles.insert(TextStyle::Heading, display(26.0));
        s.text_styles.insert(TextStyle::Monospace, mono(13.0));
    });
    ctx.set_theme(match pref {
        ThemePref::Dark => ThemePreference::Dark,
        ThemePref::Light => ThemePreference::Light,
        ThemePref::System => ThemePreference::System,
    });
}

/// Huella estable de un texto (FNV-1a): el mismo programa siempre tiene el mismo dibujo.
pub fn hash(name: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.trim().to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Color de la «semilla» de un programa sin icono: tonos de flores y frutos, nunca grises.
pub fn seed_color(name: &str, dark: bool) -> Color32 {
    const DARK: [u32; 10] = [0xC96F4A, 0xD39A3A, 0x7E9E45, 0x4E9A7C, 0x5C97AE, 0x7B86C4, 0xA477B5, 0xC26A88, 0xB4583F, 0x8F8A3C];
    const LIGHT: [u32; 10] = [0xB9572F, 0xB07A12, 0x5E8228, 0x2F7F62, 0x357F99, 0x5865B0, 0x88559C, 0xAB4A6C, 0x9A3F28, 0x747022];
    let i = (hash(name) >> 7) as usize % DARK.len();
    hex(if dark { DARK[i] } else { LIGHT[i] })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contraste WCAG entre dos colores opacos.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let f = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// `c` (con su alfa ya multiplicado, como en egui) pintado encima de `bg`.
    fn over(c: Color32, bg: Color32) -> Color32 {
        let k = u16::from(255 - c.a());
        let mix = |c: u8, b: u8| c.saturating_add(((u16::from(b) * k + 127) / 255) as u8);
        Color32::from_rgb(mix(c.r(), bg.r()), mix(c.g(), bg.g()), mix(c.b(), bg.b()))
    }

    #[track_caller]
    fn at_least(min: f32, fg: Color32, bg: Color32, what: &str, dark: bool) {
        let c = contrast(fg, bg);
        assert!(c >= min, "{what}, oscuro={dark}: {c:.2} < {min} ({fg:?} sobre {bg:?})");
    }

    #[test]
    fn el_texto_se_lee_en_los_dos_temas() {
        for dark in [true, false] {
            let p = Palette::get(dark);
            let pages = [("fondo", p.bg), ("panel", p.panel), ("tarjeta", p.card), ("tarjeta bajo el ratón", p.card_hover)];
            let signals = [("acento", p.accent), ("peligro", p.danger), ("aviso", p.warn), ("info", p.info)];
            // El recuadro de las filas desplegadas.
            let fold = p.card.lerp_to_gamma(p.bg, 0.45);
            for (name, bg) in pages.into_iter().chain([("desplegado", fold)]) {
                at_least(7.0, p.text, bg, &format!("texto sobre {name}"), dark);
                for (fg, c) in [("atenuado", p.dim), ("tenue", p.faint)].into_iter().chain(signals) {
                    at_least(4.5, c, bg, &format!("{fg} sobre {name}"), dark);
                }
                // Etiquetas, avisos y notas de la barra lateral: cada color sobre su propio fondo suave.
                for (fg, c) in signals.into_iter().chain([("atenuado", p.dim)]) {
                    let soft = over(p.soft(c), bg);
                    at_least(4.5, c, soft, &format!("{fg} sobre su fondo suave en {name}"), dark);
                    at_least(4.5, p.text, soft, &format!("texto sobre fondo suave de {fg} en {name}"), dark);
                }
            }
            // El cielo de las pantallas con jardín, los botones bajo el ratón y el campo de buscar.
            for (name, bg) in [("horizonte", p.horizon()), ("pulsable", p.press())] {
                at_least(4.5, p.text, bg, &format!("texto sobre {name}"), dark);
                at_least(4.5, p.dim, bg, &format!("atenuado sobre {name}"), dark);
            }
            let field = visuals(&p).extreme_bg_color;
            at_least(4.5, p.text, field, "texto en el campo", dark);
            at_least(4.5, p.faint, field, "pista del campo", dark);
            let v = visuals(&p);
            at_least(4.5, v.selection.stroke.color, over(v.selection.bg_fill, field), "texto seleccionado", dark);
            // Recuento del filtro elegido.
            at_least(4.5, over(p.bg.gamma_multiply(0.75), p.text), p.text, "recuento elegido", dark);
            // Botones llenos, quietos y bajo el ratón.
            for (name, fg, bg) in [
                ("acento", p.on_accent, p.accent),
                ("acento bajo el ratón", p.on_accent, p.accent_hover),
                ("peligro", p.on_danger, p.danger),
                ("peligro bajo el ratón", p.on_danger, p.danger.lerp_to_gamma(p.text, 0.12)),
            ] {
                at_least(4.5, fg, bg, &format!("botón de {name}"), dark);
            }
            // Rótulos sobre la tierra: capas y tarjetas de hallazgos.
            let s = Soil::get(dark);
            let find = s.layers[3].lerp_to_gamma(Color32::BLACK, if dark { 0.28 } else { 0.18 });
            for l in s.layers.into_iter().chain([find, find.lerp_to_gamma(s.layers[2], 0.8)]) {
                at_least(4.5, s.text, l, "rótulo en la tierra", dark);
                at_least(4.5, s.dim, l, "rótulo atenuado en la tierra", dark);
            }
        }
    }

    #[test]
    fn los_dibujos_con_significado_se_ven() {
        for dark in [true, false] {
            let p = Palette::get(dark);
            let (track, edge, knob) = p.switch_off();
            for (name, bg) in [("fondo", p.bg), ("tarjeta", p.card)] {
                at_least(3.0, edge, bg, &format!("interruptor apagado en {name}"), dark);
                at_least(3.0, p.accent, bg, &format!("interruptor encendido en {name}"), dark);
                at_least(3.0, p.faint, bg, &format!("casilla sin marcar en {name}"), dark);
            }
            at_least(3.0, knob, track, "pomo apagado", dark);
            at_least(3.0, p.on_accent, p.accent, "pomo encendido", dark);
            for (name, bg) in [("fondo", p.bg), ("panel", p.panel), ("tarjeta", p.card), ("tarjeta bajo el ratón", p.card_hover)] {
                at_least(3.0, p.info, bg, &format!("anillo de foco en {name}"), dark);
            }
            // Sobre la tierra el anillo lleva además una línea clara por dentro.
            let s = Soil::get(dark);
            for l in s.layers {
                at_least(3.0, s.text, l, "anillo de foco en la tierra", dark);
            }
        }
    }

    #[test]
    fn huella_estable() {
        assert_eq!(hash("Firefox"), hash(" firefox "));
        assert_ne!(hash("Firefox"), hash("Firefo"));
        for n in ["", "🎮", "测试", "ñandú"] {
            let _ = seed_color(n, true);
        }
    }

    #[test]
    fn fuentes_completas() {
        let f = fonts();
        for (fam, names) in &f.families {
            assert!(!names.is_empty(), "{fam:?} sin fuentes");
            for n in names {
                assert!(f.font_data.contains_key(n), "{fam:?} pide {n}, que no está");
            }
        }
    }
}
