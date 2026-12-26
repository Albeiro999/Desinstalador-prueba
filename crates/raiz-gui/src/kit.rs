//! Componentes de la interfaz.
//!
//! Se pintan a mano para que todo tenga el mismo aspecto, y cada uno dice qué es a los
//! lectores de pantalla (`widget_info`) y enseña el foco del teclado.

use egui::epaint::{Mesh, RectShape};
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Frame, Galley, Key, Layout, Margin, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
    Role, WidgetInfo, lerp, pos2, vec2,
};
use std::sync::Arc;

use crate::garden::{Plant, Vigor};
use crate::icons;
use crate::theme::{self, Palette, Soil};

/// Un píxel físico en puntos: el ancho del suavizado de las mallas propias.
pub fn feather(ui: &Ui) -> f32 {
    1.0 / ui.ctx().pixels_per_point().max(0.5)
}

pub fn galley(painter: &Painter, text: impl Into<String>, font: FontId, color: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(text.into(), font, color)
}

/// Una línea que se corta con «…» al llegar a `width`.
pub fn galley_fit(painter: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(truncate_chars(text, 300), font, color);
    job.wrap.max_width = width.max(8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

/// Pinta un texto en una línea y devuelve lo que ocupa.
pub fn text_fit(painter: &Painter, pos: Pos2, anchor: Align2, text: &str, font: FontId, color: Color32, width: f32) -> Rect {
    let g = galley_fit(painter, text, font, color, width);
    let r = anchor.anchor_size(pos, g.size());
    painter.galley(r.min, g, color);
    r
}

fn focus_ring(ui: &Ui, p: &Palette, rect: Rect, radius: u8, resp: &Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.5), radius.saturating_add(2), Stroke::new(2.0, p.info), StrokeKind::Outside);
    }
}

/// Foco sobre algo que pisa la tierra: el color de foco solo no se ve sobre marrón, así que lleva una línea clara dentro.
pub fn soil_focus_ring(painter: &Painter, rect: Rect, radius: u8, p: &Palette, s: &Soil) {
    painter.rect_stroke(rect, radius, Stroke::new(2.0, p.info), StrokeKind::Inside);
    painter.rect_stroke(rect.shrink(2.0), radius.saturating_sub(2), Stroke::new(1.5, s.text), StrokeKind::Inside);
}

// ================================================================== Lector de pantalla y teclado

/// Cambia el nombre que oye el lector de pantalla, sin tocar lo que se ve: para que «Devolver»
/// diga qué devuelve.
pub fn named(resp: &Response, name: impl Into<String>) {
    let name = name.into();
    resp.ctx.accesskit_node_builder(resp.id, |n| n.set_label(name));
}

/// Explicación que se oye después del nombre.
pub fn described(resp: &Response, text: impl Into<String>) {
    let text = text.into();
    resp.ctx.accesskit_node_builder(resp.id, |n| n.set_description(text));
}

/// Un texto pintado a mano: que el lector de pantalla también lo encuentre.
pub fn read(ui: &Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug, text: impl Into<String>) {
    let text = text.into();
    ui.interact(rect, ui.scope_id().with(("leer", salt)), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, text.clone()));
}

/// Un icono suelto. Es un dibujo de la fuente: el lector no tiene que intentar leerlo.
pub fn glyph(ui: &mut Ui, icon: &str, font: FontId, color: Color32) -> Response {
    let r = ui.label(RichText::new(icon).font(font).color(color));
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_hidden());
    r
}

/// Si el tabulador ha llevado el foco a algo que no se ve, se desplaza hasta ello. Se llama al
/// final del contenido de cada zona que se desplaza (egui no lo hace solo).
pub fn follow_focus(ui: &Ui) {
    let Some(r) = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)) else { return };
    if r.gained_focus() && r.layer_id == ui.layer_id() && ui.min_rect().contains(r.rect.center()) && !ui.clip_rect().contains_rect(r.rect) {
        ui.scroll_to_rect(r.rect.expand(12.0), None);
    }
}

// ================================================================== Botones

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[must_use]
pub struct Btn<'a> {
    text: &'a str,
    short: Option<&'a str>,
    icon: Option<&'static str>,
    look: Look,
    enabled: bool,
    min_w: f32,
    height: f32,
    size: f32,
    leave: f32,
}

pub fn btn(text: &str) -> Btn<'_> {
    Btn { text, short: None, icon: None, look: Look::Secondary, enabled: true, min_w: 0.0, height: 38.0, size: 14.5, leave: 0.0 }
}

impl<'a> Btn<'a> {
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }
    pub fn primary(self) -> Self {
        self.look(Look::Primary)
    }
    pub fn ghost(self) -> Self {
        self.look(Look::Ghost)
    }
    pub fn danger(self) -> Self {
        self.look(Look::Danger)
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    /// Lo que dice cuando el texto entero no cabe.
    pub fn short(mut self, text: &'a str) -> Self {
        self.short = Some(text);
        self
    }
    /// Ancho que tiene que quedar libre para lo que va detrás: antes usa el texto corto.
    pub fn leave(mut self, w: f32) -> Self {
        self.leave = w;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.min_w = w;
        self
    }
    pub fn small(mut self) -> Self {
        self.height = 30.0;
        self.size = 13.5;
        self
    }

    fn colors(&self, p: &Palette) -> (Color32, Color32, Color32, Color32) {
        // (fondo, fondo al pasar, texto, borde)
        match self.look {
            Look::Primary => (p.accent, p.accent_hover, p.on_accent, Color32::TRANSPARENT),
            Look::Secondary => (p.card_hover, p.press(), p.text, p.border),
            Look::Ghost => (Color32::TRANSPARENT, p.card_hover, p.dim, Color32::TRANSPARENT),
            Look::Danger => (p.danger, p.danger.lerp_to_gamma(p.text, 0.12), p.on_danger, Color32::TRANSPARENT),
        }
    }

    /// Lo que va a ocupar de ancho (con el texto entero): para colocar varios de izquierda a
    /// derecha pegados al borde derecho.
    pub fn measure(&self, ui: &Ui) -> f32 {
        let ig = self.icon.map_or(0.0, |i| galley(ui.painter(), i, theme::icon(self.size + 3.5), Color32::WHITE).size().x);
        let gap = if self.icon.is_some() && !self.text.is_empty() { 8.0 } else { 0.0 };
        let pad = if self.height < 34.0 { 12.0 } else { 17.0 };
        (galley(ui.painter(), self.text, theme::strong(self.size), Color32::WHITE).size().x + gap + ig + pad * 2.0).max(self.min_w)
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let p = Palette::of(ui);
        let (fill, hover, text, stroke) = self.colors(&p);
        let fade = if self.enabled { 1.0 } else { 0.42 };
        let color = text.gamma_multiply(fade);
        let ig = self.icon.map(|i| galley(ui.painter(), i, theme::icon(self.size + 3.5), color));
        let gap = if ig.is_some() && !self.text.is_empty() { 8.0 } else { 0.0 };
        let pad = if self.height < 34.0 { 12.0 } else { 17.0 };
        let mut g = galley(ui.painter(), self.text, theme::strong(self.size), color);
        let extra = gap + ig.as_ref().map_or(0.0, |i| i.size().x);
        if let Some(short) = self.short.filter(|_| g.size().x + extra + pad * 2.0 > ui.available_width() - self.leave) {
            g = galley(ui.painter(), short, theme::strong(self.size), color);
        }
        let content = g.size().x + extra;
        let size = vec2((content + pad * 2.0).max(self.min_w), self.height);
        let (rect, resp) = ui.allocate_exact_size(size, if self.enabled { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, self.enabled, self.text));
        if ui.is_rect_visible(rect) {
            let on = self.enabled && (resp.hovered() || resp.has_focus());
            let t = ui.ctx().animate_bool_with_time(resp.id, on, ui.style().animation_time);
            let down = if self.enabled && resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
            let r = rect.translate(vec2(0.0, down));
            let radius = if self.height < 34.0 { 9 } else { 11 };
            ui.painter().rect(r, radius, fill.lerp_to_gamma(hover, t).gamma_multiply(fade), Stroke::new(1.0, stroke.gamma_multiply(fade)), StrokeKind::Inside);
            let mut x = r.center().x - content / 2.0;
            let color = if self.look == Look::Ghost { color.lerp_to_gamma(p.text, t) } else { color };
            if let Some(i) = ig {
                let w = i.size().x;
                ui.painter().galley_with_override_text_color(pos2(x, r.center().y - i.size().y / 2.0), i, color);
                x += w + gap;
            }
            ui.painter().galley_with_override_text_color(pos2(x, r.center().y - g.size().y / 2.0), g, color);
            focus_ring(ui, &p, r, radius, &resp);
        }
        if self.enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
    }
}

/// Botón cuadrado de solo icono. `label` es su nombre: se ve al pasar el ratón.
pub fn icon_btn(ui: &mut Ui, icon: &'static str, label: &str, enabled: bool) -> Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let on = enabled && (resp.hovered() || resp.has_focus());
        let t = ui.ctx().animate_bool_with_time(resp.id, on, ui.style().animation_time);
        ui.painter().rect_filled(rect, 9, p.card_hover.gamma_multiply(t));
        let c = if enabled { p.dim.lerp_to_gamma(p.text, t) } else { p.faint.gamma_multiply(0.5) };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, theme::icon(19.0), c);
        focus_ring(ui, &p, rect, 9, &resp);
    }
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    resp.on_hover_text(label)
}

/// Enlace de texto con flecha.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let p = Palette::of(ui);
    let g = galley(ui.painter(), text, theme::strong(14.0), p.accent);
    let ig = galley(ui.painter(), icons::ARROW_RIGHT, theme::icon(15.0), p.accent);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 24.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let w = g.size().x;
    ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, p.accent);
    ui.painter().galley(pos2(rect.left() + w + 5.0 + 3.0 * t, rect.center().y - ig.size().y / 2.0), ig, p.accent);
    focus_ring(ui, &p, rect, 6, &resp);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Filtro con forma de píldora y, si se sabe, cuántos hay.
pub fn chip(ui: &mut Ui, text: &str, count: Option<usize>, selected: bool) -> Response {
    let p = Palette::of(ui);
    let color = if selected { p.bg } else { p.text };
    let g = galley(ui.painter(), text, if selected { theme::strong(13.5) } else { theme::body(13.5) }, color);
    let cg = count.map(|c| galley(ui.painter(), c.to_string(), theme::body(12.5), if selected { p.bg.gamma_multiply(0.75) } else { p.faint }));
    let extra = cg.as_ref().map_or(0.0, |c| c.size().x + 7.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + extra + 26.0, 32.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, count.map_or_else(|| text.to_string(), |c| format!("{text}, {c}"))));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let fill = if selected { p.text } else { p.card.lerp_to_gamma(p.press(), t) };
    let stroke = if selected { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    ui.painter().rect(rect, 16, fill, stroke, StrokeKind::Inside);
    let x = rect.left() + 13.0;
    let w = g.size().x;
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, color);
    if let Some(c) = cg {
        // Bajo el ratón el fondo se oscurece y el recuento tenue sube a atenuado.
        let at = pos2(x + w + 7.0, rect.center().y - c.size().y / 2.0);
        if selected {
            ui.painter().galley(at, c, color);
        } else {
            ui.painter().galley_with_override_text_color(at, c, p.faint.lerp_to_gamma(p.dim, t));
        }
    }
    focus_ring(ui, &p, rect, 16, &resp);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Elegir una opción entre pocas (idioma, tema...). Devuelve si cambió.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, label: &str, options: &[(T, &str)], value: &mut T) -> bool {
    let p = Palette::of(ui);
    let gs: Vec<_> = options.iter().map(|(v, s)| galley(ui.painter(), *s, theme::strong(13.5), if v == value { p.text } else { p.dim })).collect();
    let w: Vec<f32> = gs.iter().map(|g| g.size().x + 28.0).collect();
    let total: f32 = w.iter().sum::<f32>() + 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 36.0), Sense::hover());
    ui.painter().rect(rect, 11, p.panel, Stroke::new(1.0, p.border), StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut changed = false;
    for (i, ((v, s), g)) in options.iter().zip(gs).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(w[i], 30.0));
        let resp = ui.interact(r, ui.scope_id().with((label, i)), Sense::click());
        let on = v == value;
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("{label}: {s}")));
        if on {
            ui.painter().rect(r, 8, p.card_hover, Stroke::new(1.0, p.border), StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 8, p.card);
        }
        ui.painter().galley(r.center() - g.size() / 2.0, g, p.text);
        focus_ring(ui, &p, r, 8, &resp);
        if resp.clicked() && !on {
            *value = *v;
            changed = true;
        }
        resp.on_hover_cursor(CursorIcon::PointingHand);
        x += w[i];
    }
    changed
}

/// Interruptor. `label` es para el lector de pantalla.
pub fn switch(ui: &mut Ui, on: bool, enabled: bool, label: &str) -> Response {
    let p = Palette::of(ui);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, label));
    let t = ui.ctx().animate_bool_with_time(resp.id, on, ui.style().animation_time);
    let fade = if enabled { 1.0 } else { 0.45 };
    let (off, edge, off_knob) = p.switch_off();
    ui.painter().rect_filled(rect, 12, off.lerp_to_gamma(p.accent, t).gamma_multiply(fade));
    ui.painter().rect_stroke(rect, 12, Stroke::new(1.5, edge.gamma_multiply((1.0 - t) * fade)), StrokeKind::Inside);
    let c = pos2(lerp(rect.left() + 12.0..=rect.right() - 12.0, t), rect.center().y);
    let knob = off_knob.lerp_to_gamma(if p.dark { p.on_accent } else { Color32::WHITE }, t);
    ui.painter().circle_filled(c, if resp.hovered() && enabled { 9.0 } else { 8.0 }, knob);
    focus_ring(ui, &p, rect, 12, &resp);
    if resp.clicked() {
        resp.mark_changed();
    }
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tick {
    Off,
    Some,
    On,
}

impl Tick {
    pub fn of(selected: usize, total: usize) -> Self {
        if selected == 0 {
            Tick::Off
        } else if selected == total {
            Tick::On
        } else {
            Tick::Some
        }
    }
}

/// Casilla pintada en una fila (la fila recibe el clic).
pub fn paint_tick(painter: &Painter, c: Pos2, tick: Tick, hovered: bool, p: &Palette) {
    let r = Rect::from_center_size(c, vec2(19.0, 19.0));
    if tick == Tick::Off {
        let s = Stroke::new(1.6, if hovered { p.accent } else { p.faint });
        painter.rect(r, 6, if hovered { p.soft(p.accent) } else { Color32::TRANSPARENT }, s, StrokeKind::Inside);
        return;
    }
    painter.rect_filled(r, 6, if hovered { p.accent_hover } else { p.accent });
    let s = Stroke::new(2.1, p.on_accent);
    if tick == Tick::On {
        painter.line(vec![c + vec2(-4.6, 0.4), c + vec2(-1.4, 3.6), c + vec2(4.9, -3.4)], s);
    } else {
        painter.line_segment([c + vec2(-4.4, 0.0), c + vec2(4.4, 0.0)], s);
    }
}

/// Casilla con título y, debajo, una explicación. Devuelve si cambió.
pub fn check_row(ui: &mut Ui, value: &mut bool, title: &str, hint: &str) -> bool {
    let p = Palette::of(ui);
    let w = ui.available_width();
    let g = ui.painter().layout(title.into(), theme::strong(14.5), p.text, w - 38.0);
    let hg = (!hint.is_empty()).then(|| ui.painter().layout(hint.into(), theme::body(13.5), p.dim, w - 38.0));
    let h = g.size().y + hg.as_ref().map_or(0.0, |x| x.size().y + 2.0) + 10.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *value, title));
    if !hint.is_empty() {
        described(&resp, hint);
    }
    paint_tick(ui.painter(), pos2(rect.left() + 12.0, rect.top() + 5.0 + g.size().y / 2.0), if *value { Tick::On } else { Tick::Off }, resp.hovered(), &p);
    let y = rect.top() + 5.0 + g.size().y + 2.0;
    ui.painter().galley(pos2(rect.left() + 34.0, rect.top() + 5.0), g, p.text);
    if let Some(hg) = hg {
        ui.painter().galley(pos2(rect.left() + 34.0, y), hg, p.dim);
    }
    focus_ring(ui, &p, rect, 8, &resp);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).changed()
}

// ================================================================== Texto

pub fn title(ui: &mut Ui, text: &str, size: f32) {
    let p = Palette::of(ui);
    let r = ui.add(egui::Label::new(RichText::new(text).font(theme::display(size)).color(p.text)).wrap());
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
}

pub fn dim(ui: &mut Ui, text: impl Into<String>) -> Response {
    let p = Palette::of(ui);
    ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.0)).color(p.dim)).wrap())
}

/// Encabezado de página: título, explicación y, a la derecha, las acciones.
pub fn page_head(ui: &mut Ui, title_text: &str, sub: &str, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_max_width((w * 0.72).max(280.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            title(ui, title_text, 27.0);
            if !sub.is_empty() {
                dim(ui, sub);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), actions);
    });
}

// ================================================================== Etiquetas y avisos

/// Etiqueta pequeña pintada en `pos` (esquina superior izquierda). Devuelve lo que ocupa.
pub fn paint_tag(painter: &Painter, pos: Pos2, text: &str, color: Color32, p: &Palette) -> Rect {
    let g = galley(painter, text, theme::strong(11.5), color);
    let rect = Rect::from_min_size(pos, g.size() + vec2(14.0, 5.0));
    painter.rect_filled(rect, 7, p.soft(color));
    painter.galley(rect.center() - g.size() / 2.0, g, color);
    rect
}

pub fn tag_width(painter: &Painter, text: &str) -> f32 {
    galley(painter, text, theme::strong(11.5), Color32::WHITE).size().x + 14.0
}

/// Aviso con icono, de lado a lado.
pub fn notice(ui: &mut Ui, icon: &str, color: Color32, text: &str) {
    let p = Palette::of(ui);
    Frame::new().fill(p.soft(color)).corner_radius(12).inner_margin(Margin::symmetric(14, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            glyph(ui, icon, theme::icon_fill(18.0), color);
            ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.0)).color(p.text)).wrap());
        });
    });
}

/// Un aviso con lo que se puede hacer. Devuelve si se pulsó.
pub fn offer(ui: &mut Ui, icon: &str, color: Color32, text: &str, button: &str) -> bool {
    let p = Palette::of(ui);
    let mut yes = false;
    Frame::new().fill(p.soft(color)).corner_radius(12).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.set_min_width(ui.available_width());
            glyph(ui, icon, theme::icon(19.0), color);
            let label = egui::Label::new(RichText::new(text).font(theme::body(14.0)).color(p.text));
            let room = ui.available_width() - 130.0;
            if galley(ui.painter(), text, theme::body(14.0), p.text).size().x > room {
                ui.vertical(|ui| {
                    ui.set_width(room);
                    ui.add(label.wrap());
                });
            } else {
                ui.add(label.truncate());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = btn(button).small().show(ui).clicked();
            });
        });
    });
    yes
}

/// Página sin contenido: una planta, qué pasa y qué hacer.
pub fn empty(ui: &mut Ui, seed: &str, title_text: &str, text: &str) {
    let p = Palette::of(ui);
    let s = Soil::of(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.16).clamp(16.0, 90.0));
        let (rect, _) = ui.allocate_exact_size(vec2(220.0, 112.0), Sense::hover());
        let f = feather(ui);
        let foot = pos2(rect.center().x, rect.bottom() - 16.0);
        let mut m = Mesh::default();
        let line: Vec<Pos2> = (0..=20).map(|i| pos2(rect.left() + i as f32 * 11.0, foot.y + 4.0 * ((i as f32 - 10.0) / 10.0).powi(2))).collect();
        crate::garden::ribbon(&mut m, &line, |i| 1.6 * (1.0 - ((i as f32 - 10.0) / 10.0).powi(2)).max(0.05), |_| s.layers[0], f);
        Plant { seed: theme::hash(seed), vigor: Vigor::Days(Some(3)), height: 84.0 }.paint(&mut m, foot, 0.0, 1.0, &s, f);
        ui.painter().add(Shape::mesh(m));
        ui.add_space(8.0);
        ui.label(RichText::new(title_text).font(theme::display(20.0)).color(p.text));
        ui.allocate_ui_with_layout(vec2(460.0, 0.0), Layout::top_down(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.5)).color(p.dim)).wrap());
        });
    });
}

/// Espera con texto, centrada.
pub fn waiting(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.25).clamp(20.0, 140.0));
        ui.add(egui::Spinner::new().size(26.0).color(p.accent));
        ui.add_space(10.0);
        dim(ui, text);
    });
}

// ================================================================== Contenedores

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let p = Palette::of(ui);
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(14).inner_margin(Margin::same(18)).show(ui, add)
}

/// Ancho del texto de cada una de dos cifras puestas una al lado de otra en `total`.
fn figure_width(total: f32) -> f32 {
    // 38: margen y borde de cada tarjeta; 14: el hueco entre las dos.
    ((total - 14.0) / 2.0 - 38.0).clamp(110.0, 192.0)
}

/// Varias líneas, partiendo por las palabras; lo que pase de `rows` se corta con «…».
pub fn galley_rows(painter: &Painter, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple(truncate_chars(text, 300), font, color, width.max(8.0));
    job.wrap.max_rows = rows;
    painter.layout_job(job)
}

/// Cifra grande con su nombre y una aclaración.
pub struct Figure {
    pub name: &'static str,
    pub value: String,
    pub note: String,
    pub color: Color32,
}

/// Una o dos cifras, una al lado de otra y con la misma altura.
pub fn figures(ui: &mut Ui, list: &[Figure]) {
    let p = Palette::of(ui);
    let width = figure_width(ui.available_width());
    let note = |ui: &Ui, f: &Figure| ui.painter().layout(f.note.clone(), theme::body(13.0), p.dim, width);
    let tall = list.iter().map(|f| note(ui, f).size().y).fold(0.0, f32::max);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for f in list {
            Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(14).inner_margin(Margin::symmetric(18, 14)).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(f.name).font(theme::strong(13.5)).color(p.dim));
                    ui.label(RichText::new(&f.value).font(theme::display(29.0)).color(f.color));
                    let short = tall - note(ui, f).size().y;
                    ui.add(egui::Label::new(RichText::new(&f.note).font(theme::body(13.0)).color(p.dim)).wrap());
                    ui.add_space(short);
                });
            });
        }
    });
}

/// Página que se desplaza, con sus márgenes y una columna de ancho cómodo.
pub fn page<R>(ui: &mut Ui, max_w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin { left: 28, right: 28, top: 22, bottom: 32 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width().min(max_w));
                    let out = add(ui);
                    follow_focus(ui);
                    out
                })
                .inner
        })
        .inner
}

pub fn shadow(p: &Palette) -> egui::Shadow {
    egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 50 }) }
}

/// Campo de búsqueda con lupa y botón para borrar. Escape lo vacía.
pub fn search(ui: &mut Ui, id: egui::Id, value: &mut String, hint: &str, clear: &str, width: f32) -> Response {
    let p = Palette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let inner = Rect::from_min_max(pos2(rect.left() + 38.0, rect.top()), pos2(rect.right() - 36.0, rect.bottom()));
    ui.painter().rect(rect, 11, ui.visuals().extreme_bg_color, Stroke::new(1.0, p.border), StrokeKind::Inside);
    ui.painter().text(pos2(rect.left() + 21.0, rect.center().y), Align2::CENTER_CENTER, icons::MAGNIFYING_GLASS, theme::icon(17.0), p.dim);
    // `place` y no `put`: lo siguiente va después de la caja entera, no del texto.
    let mut resp = ui.place(
        inner,
        egui::TextEdit::singleline(value).id(id).hint_text(RichText::new(hint).color(p.faint)).frame(Frame::NONE).align(Align2::LEFT_CENTER).font(theme::body(14.5)).desired_width(inner.width()),
    );
    // Sin esto el campo no tiene nombre: lo que se ve dentro es solo una pista.
    named(&resp, hint);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, 11, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
    let mut wipe = resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape));
    if !value.is_empty() {
        let r = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(28.0, 28.0));
        let x = ui.interact(r, id.with("x"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(clear);
        x.widget_info(|| WidgetInfo::labeled(Role::Button, true, clear));
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icons::X, theme::icon(15.0), if x.hovered() { p.text } else { p.dim });
        focus_ring(ui, &p, r.shrink(2.0), 8, &x);
        wipe |= x.clicked();
    }
    if wipe && !value.is_empty() {
        value.clear();
        resp.mark_changed();
    }
    resp
}

// ================================================================== Programas

/// Icono del programa: la «semilla». Sin icono, un cuadrado de color con su inicial.
pub fn seed(painter: &Painter, rect: Rect, name: &str, tex: Option<&TextureHandle>, dark: bool) {
    let radius = (rect.width() * 0.26) as u8;
    if let Some(t) = tex {
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.add(RectShape::filled(rect, radius / 2, Color32::WHITE).with_texture(t.id(), uv));
        return;
    }
    painter.rect_filled(rect, radius, theme::seed_color(name, dark));
    let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    painter.text(rect.center(), Align2::CENTER_CENTER, initial, theme::display(rect.width() * 0.52), Color32::WHITE);
}

/// Barra de proporción fina.
pub fn bar(painter: &Painter, rect: Rect, frac: f32, back: Color32, fill: Color32) {
    let r = (rect.height() / 2.0) as u8;
    painter.rect_filled(rect, r, back);
    if frac > 0.0 {
        let w = (rect.width() * frac.clamp(0.0, 1.0)).max(rect.height());
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), r, fill);
    }
}

// ================================================================== Cadenas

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

/// Ruta en letra de ancho fijo, acortada por el medio para que quepa en `width`.
pub fn paint_path(painter: &Painter, pos: Pos2, anchor: Align2, path: &str, size: f32, color: Color32, width: f32) -> Rect {
    let font = theme::mono(size);
    let cw = galley(painter, "0", font.clone(), color).size().x.max(1.0);
    let s = middle_truncate(path, ((width / cw) as usize).clamp(8, 400));
    painter.text(pos, anchor, s, font, color)
}

/// Un fotograma con las fuentes de verdad, `width` puntos de ancho: para medir que algo cabe.
#[cfg(test)]
pub fn measure(width: f32, f: impl FnMut(&mut Ui)) {
    let ctx = egui::Context::default();
    ctx.set_fonts(theme::fonts());
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, f);
    out.textures_delta.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "Configuración 测试程序 🎮";

    #[test]
    fn dos_cifras_caben_una_al_lado_de_otra() {
        // 376: el asistente con letra muy grande en la ventana mínima. 661: a tamaño normal.
        for total in [376.0, 464.0, 661.0] {
            assert!(2.0 * (figure_width(total) + 38.0) + 14.0 <= total, "{total}");
        }
        assert_eq!(figure_width(661.0), 192.0);
    }

    #[test]
    fn recorte_por_el_final() {
        let total = S.chars().count();
        for max in 0..40 {
            let r = truncate_chars(S, max);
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
    fn recorte_por_el_medio() {
        let path = format!("C:\\Archivos de programa\\{S}\\测试\\app🎮.exe");
        for max in 0..80 {
            for text in [S, path.as_str(), "", " ", "🎮"] {
                let r = middle_truncate(text, max);
                if text.chars().count() <= max {
                    assert_eq!(r, text);
                } else {
                    assert!(r.chars().count() <= max, "{max}: {r}");
                }
            }
        }
        assert!(middle_truncate(&path, 20).contains('…') && middle_truncate(&path, 20).ends_with(".exe"));
    }

    #[test]
    fn casilla_de_grupo() {
        assert_eq!(Tick::of(0, 5), Tick::Off);
        assert_eq!(Tick::of(2, 5), Tick::Some);
        assert_eq!(Tick::of(5, 5), Tick::On);
        assert_eq!(Tick::of(0, 0), Tick::Off);
    }
}
