//! Historial: lo que se guarda por si acaso y todo lo que se quitó alguna vez.
//!
//! Lo liberado se dibuja como los anillos de un tronco: uno por mes, más ancho cuanto más sitio.

use std::collections::{BTreeMap, HashSet};
use std::f32::consts::TAU;

use chrono::{DateTime, Datelike, Utc};
use egui::epaint::{Mesh, Vertex};
use egui::{Align2, Color32, CursorIcon, Id, Pos2, Rect, RichText, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use raiz_core::history::{EventKind, Fate, HistoryEvent};
use raiz_core::quarantine::{ItemStatus, Record, RecordItem};

use crate::app::{Confirm, RaizApp};
use crate::garden::ribbon;
use crate::i18n::{self, Lang, capital, event_fate, event_label, fmt_ago, fmt_day, fmt_month, fmt_size, item_status, kind_label};
use crate::theme::{self, Palette, Soil};
use crate::{icons, kit, worker};

#[derive(Default)]
pub struct HistoryState {
    events: Option<Vec<HistoryEvent>>,
    /// Entradas guardadas con su contenido a la vista.
    open: HashSet<String>,
    /// Devolviendo o vaciando ahora mismo.
    working: HashSet<String>,
}

impl HistoryState {
    pub fn set_events(&mut self, events: Vec<HistoryEvent>) {
        self.events = Some(events);
    }

    pub fn working(&mut self, id: &str, on: bool) {
        if on {
            self.working.insert(id.to_string());
        } else {
            self.working.remove(id);
        }
    }

    /// De qué fue lo que hay en una entrada guardada.
    pub fn kind_of(&self, record: &str) -> Option<EventKind> {
        self.events.iter().flatten().find(|e| e.record.as_deref() == Some(record)).map(|e| e.kind)
    }

    pub fn all_done(&mut self) {
        self.working.clear();
    }
}

enum Act {
    Refresh,
    Restore(String, String),
    Empty(String, String),
    EmptyAll,
    Toggle(String),
}

/// Lo que se liberó en un mes.
struct Month {
    when: DateTime<Utc>,
    freed: u64,
    count: usize,
}

/// Anillos que se dibujan: los meses más viejos van juntos en el primero.
const MAX_RINGS: usize = 26;

/// Los meses en los que se quitó algo, del más viejo al más nuevo.
fn months(events: &[HistoryEvent]) -> Vec<Month> {
    let mut map: BTreeMap<(i32, u32), Month> = BTreeMap::new();
    for e in events.iter().filter(|e| e.stays()) {
        let m = map.entry((e.when.year(), e.when.month())).or_insert(Month { when: e.when, freed: 0, count: 0 });
        m.freed = m.freed.saturating_add(e.freed());
        m.count += 1;
    }
    map.into_values().collect()
}

/// Cuántos programas y desde cuándo.
fn since(lang: Lang, events: &[HistoryEvent], list: &[Month]) -> String {
    let Some(first) = list.first() else { return lang.pick("Todo lo que quitaste ha vuelto a su sitio.", "Everything you removed has been put back.").to_string() };
    let programs = events.iter().filter(|e| matches!(e.kind, EventKind::Uninstall | EventKind::Forced) && e.stays()).count();
    let month = fmt_month(lang, first.when);
    // De momento solo ha limpiado sobras o archivos temporales.
    if programs == 0 {
        return lang.fill("desde {}", "since {}", &[&month]);
    }
    let what = lang.count(programs, ("programa quitado", "programas quitados"), ("program removed", "programs removed"));
    lang.fill("{} desde {}", "{} since {}", &[&what, &month])
}

/// Radio de cada anillo, de dentro afuera.
fn radii(months: &[Month], max: f32) -> Vec<f32> {
    let skip = months.len().saturating_sub(MAX_RINGS);
    let old: f64 = months[..skip].iter().map(|m| m.freed as f64).sum();
    let mut w: Vec<f64> = months[skip..].iter().map(|m| (m.freed as f64).sqrt()).collect();
    if let Some(first) = w.first_mut().filter(|_| skip > 0) {
        *first = first.hypot(old.sqrt());
    }
    let n = w.len().max(1) as f32;
    let room = (26.0 + 14.0 * n).min(max) - 6.0;
    let thin = (room / n * 0.4).min(5.0);
    let sum = w.iter().sum::<f64>().max(1.0);
    let mut r = 6.0;
    w.iter()
        .map(|w| {
            r += thin + (room - thin * n) * (w / sum) as f32;
            r
        })
        .collect()
}

/// Ningún tronco es redondo del todo.
fn wobble(a: f32) -> f32 {
    1.0 + 0.034 * (3.0 * a + 0.7).sin() + 0.021 * (5.0 * a + 2.1).sin() + 0.010 * (11.0 * a).sin()
}

fn rings(mesh: &mut Mesh, c: Pos2, radii: &[f32], lit: Option<usize>, s: &Soil, p: &Palette, feather: f32) {
    const STEPS: usize = 96;
    let at = |r: f32, i: usize| {
        let a = i as f32 / STEPS as f32 * TAU;
        c + vec2(a.cos(), a.sin()) * r * wobble(a)
    };
    let (light, dark) = (s.root.lerp_to_gamma(Color32::WHITE, 0.10), s.root.lerp_to_gamma(s.wood, 0.62));
    let mut inner = 0.0;
    for (k, &r) in radii.iter().enumerate() {
        let tint = |c: Color32| if lit == Some(k) { c.lerp_to_gamma(p.accent, 0.55) } else { c };
        let base = mesh.vertices.len() as u32;
        for i in 0..=STEPS {
            mesh.vertices.push(Vertex::untextured(at(inner, i), tint(light)));
            mesh.vertices.push(Vertex::untextured(at(r, i), tint(light.lerp_to_gamma(dark, 0.75))));
        }
        for i in 0..STEPS as u32 {
            let a = base + i * 2;
            mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
        let edge: Vec<Pos2> = (0..=STEPS).map(|i| at(r, i)).collect();
        ribbon(mesh, &edge, |_| 0.55, |_| dark, feather);
        inner = r;
    }
    // Grietas y corteza.
    for (a, from, to) in [(0.6_f32, 0.10, 0.78), (2.9, 0.22, 0.92), (4.6, 0.08, 0.55)] {
        let pts: Vec<Pos2> = (0..=6).map(|i| c + vec2((a + i as f32 * 0.012).cos(), (a + i as f32 * 0.012).sin()) * inner * wobble(a) * (from + (to - from) * i as f32 / 6.0)).collect();
        ribbon(mesh, &pts, |i| 0.35 + 0.16 * i as f32, |_| dark.gamma_multiply(0.75), feather);
    }
    let bark: Vec<Pos2> = (0..=STEPS).map(|i| at(inner + 2.6, i)).collect();
    ribbon(mesh, &bark, |_| 2.8, |_| s.wood.lerp_to_gamma(s.layers[3], 0.35), feather);
}

/// Qué va a pasar con algo guardado, y si corre prisa.
fn expiry(lang: Lang, r: &Record, days: u32) -> (String, bool) {
    if r.damaged {
        return (lang.pick("No se puede leer qué era, así que no se puede devolver.", "It cannot be read, so it cannot be put back.").into(), true);
    }
    if r.personal {
        return (lang.pick("Tiene cosas tuyas: se queda hasta que la vacíes tú.", "It has things of yours: it stays until you empty it.").into(), false);
    }
    // Lo que se empezó a devolver y no se acabó no se vacía solo (`quarantine::older_than`).
    if r.half_restored() {
        return (lang.pick("No se pudo devolver del todo: no se vacía sola.", "Not everything could be put back: never emptied on its own.").into(), true);
    }
    if r.other_account {
        return (lang.pick("Es de otra cuenta de este equipo: se borra al abrir Raíz desde ella.", "It belongs to another account on this PC: deleted when Raíz is opened from there.").into(), false);
    }
    match r.warned(days, Utc::now()) {
        Some(t) => (lang.fill("Caducada: se borra al abrir Raíz, desde el {}.", "Expired: deleted when you open Raíz, from {} on.", &[&fmt_day(lang, t, 1)]), true),
        None => (lang.fill("Se borra al abrir Raíz, desde el {}.", "Deleted when you open Raíz, from {} on.", &[&fmt_day(lang, r.created, days)]), false),
    }
}

/// Lo que no es texto en una fila guardada: la semilla, «Devolver», los dos iconos y los márgenes.
const KEPT_BUTTONS: f32 = 270.0;

impl RaizApp {
    pub fn ui_history(&mut self, ui: &mut Ui) {
        let mut act = None;
        kit::page(ui, 900.0, |ui| self.history_page(ui, &mut act));
        match act {
            Some(Act::Refresh) => self.refresh(),
            Some(Act::Restore(id, name)) => {
                self.history.working(&id, true);
                worker::q_restore(self.engine.clone(), self.tx.clone(), id, name);
            }
            Some(Act::Empty(id, name)) => self.confirm = Some(Confirm::EmptyOne { id, name }),
            Some(Act::EmptyAll) => self.confirm = Some(Confirm::EmptyAll),
            Some(Act::Toggle(id)) => {
                let was_open = self.history.open.remove(&id);
                if !was_open {
                    self.history.open.insert(id);
                }
            }
            None => {}
        }
    }

    fn history_page(&self, ui: &mut Ui, act: &mut Option<Act>) {
        let lang = self.lang;
        kit::page_head(ui, lang.pick("Historial", "History"), lang.pick("Todo lo que ha quitado Raíz, y lo que aún puedes devolver.", "Everything Raíz has removed, and what you can still put back."), |ui| {
            if kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a mirar (F5)", "Look again (F5)"), self.history.events.is_some()).clicked() {
                *act = Some(Act::Refresh);
            }
        });
        ui.add_space(18.0);
        let Some(events) = &self.history.events else {
            return kit::waiting(ui, lang.pick("Leyendo el historial…", "Reading the history…"));
        };
        let kept: Vec<&Record> = self.records.iter().filter(|r| !r.restored && !r.permanent).collect();
        if events.is_empty() && kept.is_empty() {
            return kit::empty(
                ui,
                "historial",
                lang.pick("Aún no has quitado nada", "You have not removed anything yet"),
                lang.pick("Aquí verás cada programa que quites y el sitio que ganaste. Lo que Raíz guarda por si acaso se devuelve desde aquí.", "Here you will see every program you remove and the space you gained. What Raíz keeps just in case can be put back from here."),
            );
        }
        if !events.is_empty() {
            self.trunk(ui, events);
            ui.add_space(28.0);
        }
        if !kept.is_empty() {
            self.kept_list(ui, &kept, act);
            ui.add_space(28.0);
        }
        self.event_list(ui, events);
    }

    /// Lo liberado en total y el tronco con un anillo por mes.
    fn trunk(&self, ui: &mut Ui, events: &[HistoryEvent]) {
        let (p, s, lang) = (Palette::of(ui), Soil::of(ui), self.lang);
        let list = months(events);
        let total = worker::sum_bytes(list.iter().map(|m| m.freed));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 212.0), Sense::hover());
        let sub = since(lang, events, &list);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {}. {sub}", lang.pick("Has liberado", "You have freed"), fmt_size(lang, total))));
        let painter = ui.painter().clone();
        painter.rect(rect, 15, p.card, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let x = rect.left() + 26.0;
        let w = rect.width() - 280.0;
        painter.text(pos2(x, rect.top() + 44.0), Align2::LEFT_CENTER, lang.pick("Has liberado", "You have freed"), theme::strong(14.5), p.dim);
        kit::text_fit(&painter, pos2(x, rect.top() + 84.0), Align2::LEFT_CENTER, &fmt_size(lang, total), theme::display(46.0), p.accent, w);
        // Junto al tronco, en dos líneas si no caben en una.
        let g = kit::galley_rows(&painter, &sub, theme::body(14.5), p.text, w, 2);
        let first = g.rows.first().map_or(0.0, |r| r.height());
        painter.galley(pos2(x, rect.top() + 126.0 - first / 2.0), g, p.text);
        let g = kit::galley_rows(&painter, lang.pick("Cada anillo es un mes: más ancho cuanto más sitio ganaste.", "Each ring is a month: wider the more space you gained."), theme::body(13.0), p.dim, w, 2);
        let last = g.rows.last().map_or(0.0, |r| r.height());
        painter.galley(pos2(x, rect.bottom() - 32.0 + last / 2.0 - g.size().y), g, p.dim);

        let c = pos2(rect.right() - 128.0, rect.center().y);
        let radii = radii(&list, 84.0);
        let hit = ui.interact(Rect::from_center_size(c, Vec2::splat(200.0)), Id::unique("anillos"), Sense::hover());
        hit.widget_info(|| WidgetInfo::labeled(Role::Image, true, lang.pick("Tronco con un anillo por mes", "Trunk with a ring for each month")));
        let lit = hit.hover_pos().and_then(|m| {
            let d = m - c;
            let r = d.length() / wobble(d.angle());
            radii.iter().position(|edge| r <= *edge)
        });
        let mut mesh = Mesh::default();
        rings(&mut mesh, c, &radii, lit, &s, &p, kit::feather(ui));
        painter.add(Shape::mesh(mesh));
        if let Some(k) = lit {
            let skip = list.len() - radii.len();
            // El primero reúne lo más viejo cuando no caben todos.
            let (title, group) = if k == 0 && skip > 0 { (lang.fill("Hasta {}", "Up to {}", &[&fmt_month(lang, list[skip].when)]), &list[..=skip]) } else { (fmt_month(lang, list[skip + k].when), &list[skip + k..=skip + k]) };
            hit.on_hover_ui_at_pointer(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(capital(&title)).font(theme::strong(14.0)).color(p.text));
                let times = lang.count(group.iter().map(|m| m.count).sum(), ("vez", "veces"), ("time", "times"));
                ui.label(RichText::new(format!("{} · {times}", fmt_size(lang, worker::sum_bytes(group.iter().map(|m| m.freed))))).font(theme::body(13.5)).color(p.dim));
            });
        }
    }

    fn kept_list(&self, ui: &mut Ui, kept: &[&Record], act: &mut Option<Act>) {
        let lang = self.lang;
        let bytes = worker::sum_bytes(kept.iter().map(|r| r.bytes));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            kit::title(ui, lang.pick("Guardado por si acaso", "Kept just in case"), 18.0);
            kit::dim(ui, lang.fill("Ocupa {}. Si algo dejó de funcionar, devuélvelo a su sitio.", "It takes up {}. If something stopped working, put it back.", &[&fmt_size(lang, bytes)]));
        });
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, r) in kept.iter().enumerate() {
                // Si hay dos del mismo programa, sus botones se distinguen por cuánto y cuándo.
                let twin = kept.iter().filter(|x| x.program_name == r.program_name).count() > 1;
                self.kept_row(ui, r, twin, i == 0, i + 1 == kept.len(), act);
            }
        });
        ui.add_space(8.0);
        // Al final: lo que borra para siempre no va antes que lo que devuelve.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if kit::btn(lang.pick("Vaciar todo", "Empty all")).small().enabled(self.history.working.is_empty()).show(ui).clicked() {
                *act = Some(Act::EmptyAll);
            }
        });
    }

    fn kept_row(&self, ui: &mut Ui, r: &Record, twin: bool, first: bool, last: bool, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let open = self.history.open.contains(&r.id);
        let (when, hurry) = expiry(lang, r, self.settings.quarantine_days);
        let facts_text = format!("{} · {} · ", fmt_size(lang, r.bytes), fmt_ago(lang, r.created));
        // Cuándo se borra no puede cortarse: si no cabe junto a los botones, va debajo a todo lo ancho.
        let line = format!("{facts_text}{when}");
        let apart = kit::galley(ui.painter(), line.as_str(), theme::body(13.0), p.dim).size().x > ui.available_width() - KEPT_BUTTONS;
        let note = apart.then(|| kit::galley_rows(ui.painter(), &when, theme::body(13.0), if hurry { p.warn } else { p.dim }, ui.available_width() - 76.0, 2));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0 + note.as_ref().map_or(0.0, |g| g.size().y + 2.0)), Sense::hover());
        let name = if r.damaged && r.program_name.is_empty() { lang.pick("Entrada dañada", "Damaged entry") } else { &r.program_name };
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{name}. {}, {}. {when}", fmt_size(lang, r.bytes), fmt_ago(lang, r.created))));
        let round = |b: bool| if b { 13 } else { 0 };
        let painter = ui.painter().clone();
        painter.rect_filled(rect, egui::CornerRadius { nw: round(first), ne: round(first), sw: round(last && !open), se: round(last && !open) }, p.card);
        if !first {
            painter.hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
        }
        let y = rect.top() + 32.0;
        kit::seed(&painter, Rect::from_center_size(pos2(rect.left() + 32.0, y), Vec2::splat(32.0)), name, None, p.dark);

        // ---- Botones: pegados a la derecha, pero añadidos de izquierda a derecha (devolver antes
        // que borrar).
        let who = if twin { format!("{name}, {}, {}", fmt_size(lang, r.bytes), fmt_ago(lang, r.created)) } else { name.to_string() };
        let busy = self.history.working.contains(&r.id);
        let back = kit::btn(lang.pick("Devolver", "Put back")).icon(icons::ARROW_COUNTER_CLOCKWISE).small();
        let width = if busy {
            30.0
        } else {
            let back_w = if r.damaged { 0.0 } else { back.measure(ui) + 8.0 };
            back_w + 34.0 + if r.items.is_empty() { 0.0 } else { 38.0 }
        };
        let start = rect.right() - 10.0 - width;
        let slot = Rect::from_min_max(pos2(start, rect.top()), pos2(rect.right() - 10.0, rect.top() + 64.0));
        let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt(&r.id));
        sub.spacing_mut().item_spacing.x = 4.0;
        if busy {
            sub.add(egui::Spinner::new().size(18.0).color(p.accent));
        } else {
            if !r.damaged {
                let b = back.show(&mut sub);
                kit::named(&b, lang.fill("Devolver {}", "Put back {}", &[&who]));
                if b.clicked() {
                    *act = Some(Act::Restore(r.id.clone(), name.to_string()));
                }
                sub.add_space(4.0);
            }
            let b = kit::icon_btn(&mut sub, icons::TRASH, lang.pick("Vaciar ya, para siempre", "Empty now, permanently"), true);
            kit::named(&b, lang.fill("Vaciar ya {}, para siempre", "Empty {} now, permanently", &[&who]));
            if b.clicked() {
                *act = Some(Act::Empty(r.id.clone(), name.to_string()));
            }
            if !r.items.is_empty() {
                let b = kit::icon_btn(&mut sub, if open { icons::CARET_UP } else { icons::CARET_DOWN }, lang.pick("Ver qué hay", "See what is inside"), true);
                kit::named(&b, lang.fill("Ver qué hay de {}", "See what is inside {}", &[&who]));
                ui.ctx().accesskit_node_builder(b.id, |n| n.set_expanded(open));
                if b.clicked() {
                    *act = Some(Act::Toggle(r.id.clone()));
                }
            }
        }
        let x = rect.left() + 60.0;
        let w = start - x - 14.0;
        kit::text_fit(&painter, pos2(x, y - 10.0), Align2::LEFT_CENTER, name, theme::strong(14.5), p.text, w);
        match note {
            Some(g) => {
                kit::text_fit(&painter, pos2(x, y + 11.0), Align2::LEFT_CENTER, facts_text.trim_end_matches([' ', '·']), theme::body(13.0), p.dim, w);
                painter.galley(pos2(x, y + 21.0), g, p.dim);
            }
            None => {
                let facts = kit::text_fit(&painter, pos2(x, y + 11.0), Align2::LEFT_CENTER, &facts_text, theme::body(13.0), p.dim, w);
                kit::text_fit(&painter, pos2(facts.right(), y + 11.0), Align2::LEFT_CENTER, &when, theme::body(13.0), if hurry { p.warn } else { p.dim }, x + w - facts.right());
            }
        }
        if open {
            kept_items(ui, lang, r, last);
        }
    }

    fn event_list(&self, ui: &mut Ui, events: &[HistoryEvent]) {
        let (p, lang) = (Palette::of(ui), self.lang);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut month = None;
        for e in events {
            let key = (e.when.year(), e.when.month());
            if month != Some(key) {
                if month.is_some() {
                    ui.add_space(18.0);
                }
                month = Some(key);
                let freed = worker::sum_bytes(events.iter().filter(|x| (x.when.year(), x.when.month()) == key).map(HistoryEvent::freed));
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let title = capital(&fmt_month(lang, e.when));
                resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, if freed > 0 { format!("{title}, {}", lang.fill("{} liberados", "{} freed", &[&fmt_size(lang, freed)])) } else { title.clone() }));
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, title, theme::display(18.0), p.text);
                if freed > 0 {
                    ui.painter().text(pos2(r.right() - 16.0, r.center().y), Align2::RIGHT_CENTER, lang.fill("{} liberados", "{} freed", &[&fmt_size(lang, freed)]), theme::strong(13.5), p.dim);
                }
            }
            event_row(ui, lang, e);
        }
    }
}

/// Lo que hay dentro de una entrada guardada. Lo que no salió bien, lo primero: puede haber cientos.
fn kept_items(ui: &mut Ui, lang: Lang, r: &Record, last: bool) {
    const SHOWN: usize = 60;
    let p = Palette::of(ui);
    let mut items: Vec<&RecordItem> = r.items.iter().collect();
    items.sort_by_key(|i| !matches!(i.status, ItemStatus::Failed(_) | ItemStatus::RestoreFailed(_)));
    let more = items.len().saturating_sub(SHOWN);
    let h = 24.0 * (items.len().min(SHOWN) + usize::from(more > 0)) as f32 + 16.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let round = if last { 13 } else { 0 };
    let painter = ui.painter().clone();
    painter.rect_filled(rect, egui::CornerRadius { nw: 0, ne: 0, sw: round, se: round }, p.card.lerp_to_gamma(p.bg, 0.45));
    let x = rect.left() + 60.0;
    for (i, it) in items.into_iter().take(SHOWN).enumerate() {
        let y = rect.top() + 20.0 + 24.0 * i as f32;
        let state = if it.status == ItemStatus::Done { if it.size > 0 { fmt_size(lang, it.size) } else { String::new() } } else { item_status(lang, &it.status) };
        let line = [kind_label(lang, it.kind), &it.location, &state].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        kit::read(ui, Rect::from_min_max(pos2(x, y - 12.0), pos2(rect.right(), y + 12.0)), ("guardada", &r.id, i), line);
        let kind = kit::text_fit(&painter, pos2(x, y), Align2::LEFT_CENTER, kind_label(lang, it.kind), theme::body(13.0), p.dim, 150.0);
        let left = x + 160.0_f32.max(kind.width() + 10.0);
        let mut right = rect.right() - 18.0;
        if !state.is_empty() {
            right = kit::text_fit(&painter, pos2(right, y), Align2::RIGHT_CENTER, &state, theme::body(13.0), if it.status == ItemStatus::Done { p.dim } else { p.warn }, 220.0).left() - 12.0;
        }
        kit::paint_path(&painter, pos2(left, y), Align2::LEFT_CENTER, &it.location, 12.0, p.text, right - left);
    }
    if more > 0 {
        painter.text(pos2(x, rect.bottom() - 18.0), Align2::LEFT_CENTER, lang.fill("y {} más", "and {} more", &[&lang.number(more as u64)]), theme::body(13.0), p.dim);
    }
}

fn event_row(ui: &mut Ui, lang: Lang, e: &HistoryEvent) {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let label = event_label(lang, e.kind);
    let name = if e.kind == EventKind::Junk || e.name.is_empty() { label } else { &e.name };
    resp.widget_info(|| {
        let mut parts = vec![name.to_string(), fmt_ago(lang, e.when)];
        if name != label {
            parts.push(label.to_string());
        }
        if e.freed() > 0 {
            parts.push(lang.fill("{} liberados", "{} freed", &[&fmt_size(lang, e.freed())]));
        }
        if e.fate != Fate::Freed {
            parts.push(event_fate(lang, e).to_string());
        }
        WidgetInfo::labeled(Role::Label, true, parts.join(", "))
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
    let y = rect.center().y;
    let icon = match e.kind {
        EventKind::Uninstall => icons::TRASH,
        EventKind::Forced => icons::SHOVEL,
        EventKind::Orphans => icons::GHOST,
        EventKind::Junk => icons::BROOM,
    };
    painter.text(pos2(rect.left() + 16.0, y), Align2::CENTER_CENTER, icon, theme::icon(19.0), p.dim);
    let right = pos2(rect.right() - 16.0, y);
    let freed = e.freed();
    let size = (freed > 0).then(|| fmt_size(lang, freed));
    let note = (e.fate != Fate::Freed).then(|| if e.fate == Fate::Kept && e.leftover_bytes > 0 { format!("{} {}", fmt_size(lang, e.leftover_bytes), lang.pick("guardados", "kept")) } else { event_fate(lang, e).to_string() });
    let mut left = right.x;
    let dy = if size.is_some() && note.is_some() { 9.5 } else { 0.0 };
    if let Some(t) = size {
        left = left.min(painter.text(right - vec2(0.0, dy), Align2::RIGHT_CENTER, t, theme::strong(14.5), p.text).left());
    }
    if let Some(t) = note {
        left = left.min(painter.text(right + vec2(0.0, dy), Align2::RIGHT_CENTER, t, theme::body(13.0), p.dim).left());
    }
    let x = rect.left() + 42.0;
    let w = left - x - 16.0;
    let nr = kit::text_fit(painter, pos2(x, y - 9.5), Align2::LEFT_CENTER, name, theme::strong(14.5), p.text, w);
    if let Some(v) = e.version.as_deref().filter(|v| !name.contains(*v)) {
        kit::text_fit(painter, pos2(nr.right() + 8.0, y - 9.0), Align2::LEFT_CENTER, v, theme::body(13.0), p.faint, (x + w - nr.right() - 8.0).max(8.0));
    }
    let mut facts = vec![fmt_day(lang, e.when, 0)];
    if name != label {
        facts.push(label.to_string());
    }
    if e.items > 0 {
        facts.push(lang.count(e.items, ("resto", "restos"), ("leftover", "leftovers")));
    }
    kit::text_fit(painter, pos2(x, y + 10.0), Align2::LEFT_CENTER, &facts.join(" · "), theme::body(13.0), p.dim, w);
    if name.len() > 60 {
        resp.on_hover_cursor(CursorIcon::Default).on_hover_text(i18n::reason(lang, name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn event(year: i32, month: u32, freed: u64, fate: Fate) -> HistoryEvent {
        // Un programa quitado sin su desinstalador vuelve entero; uno desinstalado, no.
        let kind = if fate == Fate::Restored && freed == 0 { EventKind::Forced } else { EventKind::Uninstall };
        HistoryEvent { id: String::new(), when: Utc.with_ymd_and_hms(year, month, 9, 12, 0, 0).unwrap(), kind, name: "x".into(), version: None, items: 0, uninstaller_bytes: freed, leftover_bytes: 0, record: None, fate }
    }

    #[test]
    fn un_anillo_por_mes_y_todos_caben() {
        let list = months(&[event(2025, 3, 500, Fate::Freed), event(2025, 1, 10, Fate::Kept), event(2025, 3, 700, Fate::Freed), event(2025, 2, 0, Fate::Restored)]);
        assert_eq!(list.iter().map(|m| (m.when.month(), m.freed, m.count)).collect::<Vec<_>>(), [(1, 10, 1), (3, 1200, 2)]);
        // Devolver los restos no devuelve el programa que quitó su desinstalador.
        let say = |events: &[HistoryEvent]| (worker::sum_bytes(months(events).iter().map(|m| m.freed)), since(Lang::Es, events, &months(events)));
        assert_eq!(say(&[event(2025, 2, 9, Fate::Restored)]), (9, "1 programa quitado desde febrero de 2025".into()));
        assert_eq!(say(&[event(2025, 2, 0, Fate::Restored)]), (0, "Todo lo que quitaste ha vuelto a su sitio.".into()));
        assert_eq!(say(&[event(2025, 2, 0, Fate::Restored), event(2025, 5, 3, Fate::Kept)]), (3, "1 programa quitado desde mayo de 2025".into()));
        assert_eq!(say(&[HistoryEvent { kind: EventKind::Junk, ..event(2025, 5, 3, Fate::Freed) }]), (3, "desde mayo de 2025".into()));
        let r = radii(&list, 84.0);
        assert!(r.len() == 2 && r[1] - r[0] > r[0], "{r:?}");
        // Años de historia, meses sin liberar nada y cifras enormes.
        for n in [1, 3, 26, 27, 300] {
            for freed in [0, 1, u64::MAX] {
                let many: Vec<HistoryEvent> = (0..n).map(|i| event(2000 + i / 12, 1 + (i % 12) as u32, if i % 5 == 0 { freed } else { 1 << 30 }, Fate::Freed)).collect();
                let r = radii(&months(&many), 84.0);
                assert_eq!(r.len(), (n as usize).min(MAX_RINGS));
                assert!(r.iter().all(|x| x.is_finite()) && r.windows(2).all(|w| w[1] > w[0]) && *r.last().unwrap() <= 84.5, "{n} {freed}: {r:?}");
                let mut m = Mesh::default();
                rings(&mut m, Pos2::ZERO, &r, Some(0), &Soil::get(true), &Palette::get(true), 1.0);
                assert!(m.is_valid());
            }
        }
        assert!(radii(&[], 84.0).is_empty());
    }

    #[test]
    fn que_pasa_con_lo_guardado() {
        let r = Record { created: Utc::now() - chrono::Duration::days(8), ..Record::default() };
        for lang in [Lang::Es, Lang::En] {
            let (text, hurry) = expiry(lang, &r, 7);
            assert!(text.contains(&fmt_day(lang, r.created, 7)) && !hurry);
            assert!(expiry(lang, &Record { expiry_notice: Some(Utc::now()), ..r.clone() }, 7).1);
            // Se avisó con 7 días y ahora se guardan 90: ya no ha caducado.
            assert_eq!(expiry(lang, &Record { expiry_notice: Some(Utc::now()), ..r.clone() }, 90), expiry(lang, &r, 90));
            let half = RecordItem { kind: raiz_core::model::LeftoverKind::File, location: String::new(), size: 0, status: ItemStatus::RestoreFailed(String::new()) };
            assert!(!expiry(lang, &Record { items: vec![half], ..r.clone() }, 7).0.contains(&fmt_day(lang, r.created, 7)));
            assert!(!expiry(lang, &Record { personal: true, expiry_notice: Some(Utc::now()), ..r.clone() }, 7).1);
            assert!(expiry(lang, &Record { damaged: true, personal: true, ..r.clone() }, 7).1);
            assert!(!expiry(lang, &Record { other_account: true, expiry_notice: Some(Utc::now()), ..r.clone() }, 7).1);
        }
        assert_eq!(capital("marzo de 2025"), "Marzo de 2025");
        assert_eq!(capital(""), "");
    }
}
