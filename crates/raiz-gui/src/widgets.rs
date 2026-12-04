//! Componentes visuales reutilizables.

use egui::{Align2, Color32, CursorIcon, FontId, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, vec2};

use crate::theme::{self, Palette};

#[derive(Clone, Copy)]
pub struct BtnStyle {
    pub fill: Color32,
    pub fill_hover: Color32,
    pub text: Color32,
    pub stroke: Color32,
}

impl BtnStyle {
    pub fn primary(p: &Palette) -> Self {
        Self { fill: p.accent, fill_hover: p.accent_hover, text: p.on_accent, stroke: Color32::TRANSPARENT }
    }
    pub fn secondary(p: &Palette) -> Self {
        Self { fill: p.card_hover, fill_hover: if p.dark { Color32::from_rgb(0x2A, 0x37, 0x31) } else { Color32::from_rgb(0xE4, 0xEE, 0xE9) }, text: p.text, stroke: p.border }
    }
    pub fn danger(p: &Palette) -> Self {
        Self { fill: p.danger, fill_hover: p.danger.gamma_multiply(0.88), text: Color32::from_rgb(0x2A, 0x06, 0x06), stroke: Color32::TRANSPARENT }
    }
    pub fn danger_outline(p: &Palette) -> Self {
        Self { fill: p.danger.gamma_multiply(0.12), fill_hover: p.danger.gamma_multiply(0.25), text: p.danger, stroke: p.danger.gamma_multiply(0.6) }
    }
    pub fn ghost(p: &Palette) -> Self {
        Self { fill: Color32::TRANSPARENT, fill_hover: p.card_hover, text: p.dim, stroke: Color32::TRANSPARENT }
    }
}

pub fn button(ui: &mut Ui, label: &str, style: BtnStyle, enabled: bool) -> Response {
    button_sized(ui, label, style, enabled, 0.0)
}

pub fn button_sized(ui: &mut Ui, label: &str, style: BtnStyle, enabled: bool, min_w: f32) -> Response {
    button_full(ui, label, style, enabled, min_w, false)
}

/// Dibuja una mirilla (icono del cazador).
pub fn paint_target(painter: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let s = Stroke::new(1.6, color);
    painter.circle_stroke(c, r, s);
    painter.circle_stroke(c, r * 0.5, s);
    painter.circle_filled(c, r * 0.16, color);
    for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
        painter.line_segment([c + d * (r * 0.75), c + d * (r * 1.3)], s);
    }
}

/// Botón con icono de mirilla opcional a la izquierda del texto.
pub fn button_full(ui: &mut Ui, label: &str, style: BtnStyle, enabled: bool, min_w: f32, target_icon: bool) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let text_color = if enabled { style.text } else { style.text.gamma_multiply(0.55) };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_color);
    let icon_w = if target_icon { 24.0 } else { 0.0 };
    let size = vec2((galley.size().x + 32.0 + icon_w).max(min_w), 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            style.fill.gamma_multiply(0.45)
        } else if resp.is_pointer_button_down_on() || resp.hovered() {
            style.fill_hover
        } else {
            style.fill
        };
        let painter = ui.painter();
        painter.rect(rect, 8, fill, Stroke::new(1.0, style.stroke), StrokeKind::Inside);
        let start_x = rect.center().x - (icon_w + galley.size().x) / 2.0;
        if target_icon {
            paint_target(painter, Pos2::new(start_x + 8.0, rect.center().y), 7.0, text_color);
        }
        painter.galley(Pos2::new(start_x + icon_w, rect.center().y - galley.size().y / 2.0), galley, text_color);
        if resp.has_focus() {
            painter.rect_stroke(rect.expand(2.0), 9, Stroke::new(1.5, style.fill_hover), StrokeKind::Outside);
        }
    }
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

/// Botón con forma de píldora que se puede marcar (filtros).
pub fn chip(ui: &mut Ui, p: &Palette, label: &str, selected: bool) -> Response {
    let font = FontId::proportional(13.5);
    let color = if selected { p.on_accent } else { p.text };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let size = vec2(galley.size().x + 24.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if selected {
        p.accent
    } else if resp.hovered() {
        p.card_hover
    } else {
        p.card
    };
    let stroke = if selected { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    ui.painter().rect(rect, 14, fill, stroke, StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Pestaña de la cabecera.
pub fn tab(ui: &mut Ui, p: &Palette, label: &str, count: Option<usize>, selected: bool) -> Response {
    let font = FontId::proportional(15.0);
    let color = if selected { p.text } else { p.dim };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let count_galley = count.filter(|c| *c > 0).map(|c| ui.painter().layout_no_wrap(c.to_string(), FontId::proportional(11.5), p.on_accent));
    let extra = count_galley.as_ref().map_or(0.0, |g| g.size().x + 14.0 + 8.0);
    let size = vec2(galley.size().x + extra + 28.0, 40.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if selected {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 4.0)), 9, p.card);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 4.0)), 9, p.card.gamma_multiply(0.6));
    }
    let mut x = rect.left() + 14.0;
    let ty = rect.center().y - galley.size().y / 2.0;
    let gw = galley.size().x;
    ui.painter().galley(Pos2::new(x, ty), galley, color);
    x += gw + 8.0;
    if let Some(cg) = count_galley {
        let w = cg.size().x + 14.0;
        let r = Rect::from_min_size(Pos2::new(x, rect.center().y - 9.0), vec2(w, 18.0));
        ui.painter().rect_filled(r, 9, p.accent);
        ui.painter().galley(r.center() - cg.size() / 2.0, cg, p.on_accent);
    }
    if selected {
        let y = rect.bottom() - 1.5;
        ui.painter().line_segment([Pos2::new(rect.left() + 16.0, y), Pos2::new(rect.right() - 16.0, y)], Stroke::new(2.5, p.accent));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Insignia pequeña. Devuelve el ancho que ocupa (para colocar la siguiente).
pub fn paint_badge(painter: &egui::Painter, pos: Pos2, text: &str, color: Color32, bg_alpha: f32) -> Rect {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(11.5), color);
    let size = galley.size() + vec2(14.0, 6.0);
    let rect = Rect::from_min_size(pos, size);
    painter.rect(rect, 9, color.gamma_multiply(bg_alpha), Stroke::new(1.0, color.gamma_multiply(0.35)), StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    rect
}

pub fn badge_width(painter: &egui::Painter, text: &str) -> f32 {
    painter.layout_no_wrap(text.to_string(), FontId::proportional(11.5), Color32::WHITE).size().x + 14.0
}

/// Insignia como widget.
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), color);
    let size = galley.size() + vec2(16.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(rect, 10, color.gamma_multiply(0.14), Stroke::new(1.0, color.gamma_multiply(0.4)), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    resp
}

/// Punto de color + texto.
pub fn dot_label(ui: &mut Ui, color: Color32, text: &str, text_color: Color32) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.5, color);
        ui.label(RichText::new(text).color(text_color));
    })
    .response
}

pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(theme::RADIUS + 1)
        .inner_margin(Margin::same(16))
        .show(ui, add)
}

/// Avatar redondo con la inicial.
pub fn paint_avatar(painter: &egui::Painter, center: Pos2, radius: f32, name: &str, dark: bool) {
    let color = theme::avatar_color(name, dark);
    painter.circle_filled(center, radius, color);
    let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    painter.text(center, Align2::CENTER_CENTER, initial, FontId::proportional(radius * 1.05), Color32::WHITE);
}

/// Casilla dibujada a mano (para filas pintadas).
pub fn paint_checkbox(painter: &egui::Painter, rect: Rect, on: bool, hovered: bool, p: &Palette) {
    let r = Rect::from_center_size(rect.center(), vec2(18.0, 18.0));
    if on {
        painter.rect_filled(r, 5, p.accent);
        let c = r.center();
        let s = Stroke::new(2.0, p.on_accent);
        painter.line_segment([c + vec2(-4.5, 0.5), c + vec2(-1.5, 3.8)], s);
        painter.line_segment([c + vec2(-1.5, 3.8), c + vec2(5.0, -3.5)], s);
    } else {
        let stroke = if hovered { Stroke::new(1.5, p.accent) } else { Stroke::new(1.5, p.dim.gamma_multiply(0.7)) };
        painter.rect(r, 5, if hovered { p.card_hover } else { Color32::TRANSPARENT }, stroke, StrokeKind::Inside);
    }
}

/// Recorta por el final a `max_chars` caracteres (con «…»). Seguro con cualquier Unicode.
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    match s.char_indices().nth(max_chars) {
        None => s.to_string(),
        Some(_) => {
            let mut out: String = s.chars().take(max_chars - 1).collect();
            out.push('…');
            out
        }
    }
}

/// Acorta una ruta por el medio conservando el final: `C:\Program Files\…\app.exe`.
/// Nunca devuelve más de `max_chars` caracteres (salvo que quepa entera).
pub fn middle_truncate(s: &str, max_chars: usize) -> String {
    if s.chars().nth(max_chars).is_none() {
        return s.to_string();
    }
    if max_chars < 8 {
        return truncate_chars(s, max_chars);
    }
    let chars: Vec<char> = s.chars().collect();
    let keep = max_chars - 1;
    let head = keep * 2 / 5;
    let tail = keep - head;
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{h}…{t}")
}

/// Título de sección.
pub fn section_title(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(p.dim).strong());
}

/// Texto secundario.
pub fn dim(p: &Palette, text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(p.dim)
}

/// Casilla con texto, dibujada a mano para que combine con el tema.
pub fn checkbox(ui: &mut Ui, p: &Palette, value: &mut bool, label: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(14.5), color);
    let size = vec2(30.0 + galley.size().x, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    paint_checkbox(ui.painter(), Rect::from_min_size(rect.min, vec2(26.0, 26.0)), *value, resp.hovered(), p);
    ui.painter().galley(Pos2::new(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, color);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Columna centrada de ancho máximo.
pub fn centered<R>(ui: &mut Ui, max_w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_rect_before_wrap();
    let fin = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let w = fin(avail.width().min(max_w));
    let rect = Rect::from_min_size(Pos2::new(avail.left() + (fin(avail.width()) - w) / 2.0, avail.top()), vec2(w, fin(avail.height())));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)), add).inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Check,
    Warn,
}

/// Dibuja un icono sencillo (las fuentes por defecto no traen ✔ ni ⚠).
pub fn paint_icon_glyph(painter: &egui::Painter, c: Pos2, r: f32, icon: Icon, color: Color32, on: Color32) {
    match icon {
        Icon::Check => {
            painter.circle_filled(c, r, color);
            let s = Stroke::new((r * 0.16).max(1.6), on);
            painter.line_segment([c + vec2(-r * 0.40, r * 0.02), c + vec2(-r * 0.10, r * 0.34)], s);
            painter.line_segment([c + vec2(-r * 0.10, r * 0.34), c + vec2(r * 0.42, -r * 0.30)], s);
        }
        Icon::Warn => {
            let pts = vec![c + vec2(0.0, -r), c + vec2(r * 1.0, r * 0.8), c + vec2(-r * 1.0, r * 0.8)];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::new(2.0, color)));
            let s = Stroke::new((r * 0.18).max(1.5), on);
            painter.line_segment([c + vec2(0.0, -r * 0.30), c + vec2(0.0, r * 0.28)], s);
            painter.circle_filled(c + vec2(0.0, r * 0.55), (r * 0.11).max(1.0), on);
        }
    }
}

/// Icono dibujado + texto en una línea.
pub fn icon_label(ui: &mut Ui, p: &Palette, icon: Icon, text: RichText, color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        paint_icon_glyph(ui.painter(), r.center(), 8.0, icon, color, if p.dark { p.on_accent } else { Color32::WHITE });
        ui.label(text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "Configuración 测试程序 🎮";

    #[test]
    fn truncate_chars_every_length() {
        let total = S.chars().count();
        for max in 0..40 {
            let r = truncate_chars(S, max);
            assert!(r.chars().count() <= max.max(total.min(max)), "{max}: {r}");
            if max >= total {
                assert_eq!(r, S);
            } else if max > 0 {
                assert!(r.ends_with('…') && r.chars().count() == max);
            } else {
                assert!(r.is_empty());
            }
        }
        assert_eq!(truncate_chars("", 0), "");
        assert_eq!(truncate_chars(&"é".repeat(100_000), 5), "éééé…");
    }

    #[test]
    fn middle_truncate_every_length() {
        let total = S.chars().count();
        let path = format!("C:\\Archivos de programa\\{S}\\测试\\app🎮.exe");
        for max in 0..80 {
            for text in [S, path.as_str(), "", " ", "🎮"] {
                let r = middle_truncate(text, max);
                let n = text.chars().count();
                if n <= max {
                    assert_eq!(r, text);
                } else {
                    assert!(r.chars().count() <= max, "{max}: {r}");
                }
            }
        }
        let _ = total;
        assert!(middle_truncate(&path, 20).contains('…'));
        assert!(middle_truncate(&path, 20).ends_with("app🎮.exe") || middle_truncate(&path, 20).ends_with(".exe"));
    }

    #[test]
    fn avatar_initial_never_panics() {
        for n in ["", "   ", "🎮", "测试", "ß", "ǆ", "\u{0}", "...", "ñandú"] {
            let c = crate::theme::avatar_color(n, true);
            let _ = c;
            let initial = n.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
            assert!(!initial.is_empty());
        }
    }
}
