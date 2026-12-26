//! Lista de restos para revisar: grupos con casilla, el porqué de cada cosa a un clic y lo
//! dudoso aparte. La usan el asistente y la página de limpieza.

use std::collections::{BTreeMap, HashSet};

use egui::{Align2, CursorIcon, Id, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::model::*;
use raiz_core::winpath;

use crate::i18n::{self, Category, Lang, evidence_text, exclude_reason, fmt_size, kind_label, personal_label};
use crate::kit::{self, Tick};
use crate::theme::{self, Palette};
use crate::{icons, worker};

const HEAD: f32 = 52.0;
const ROW: f32 = 46.0;
/// Por debajo de este ancho las explicaciones de los grupos pueden ocupar varias líneas.
const NARROW_LIST: f32 = 600.0;

/// Qué está desplegado.
#[derive(Default)]
pub struct ReviewState {
    open: HashSet<String>,
    why: HashSet<u32>,
}

impl ReviewState {
    pub fn open(&mut self, group: &str) {
        self.open.insert(group.to_string());
    }
}

/// Cómo se reparten los grupos.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// Por tipo de cosa: los restos de un programa.
    Category,
    /// Por el programa que lo dejó: las sobras de muchos.
    Owner,
}

struct Group {
    key: String,
    title: String,
    hint: String,
    /// `None`: la «semilla» de un programa que ya no está.
    icon: Option<&'static str>,
    items: Vec<usize>,
}

/// Lo que se está señalando y si cambió alguna casilla.
#[derive(Default)]
pub struct Outcome {
    /// Ubicaciones señaladas: una cosa, o todas las de un grupo.
    pub hovered: Vec<String>,
    pub changed: bool,
}

fn groups(lang: Lang, report: &ScanReport, by: By) -> Vec<Group> {
    let sure = || report.items.iter().enumerate().filter(|(_, i)| i.confidence != Confidence::Low || i.personal.is_some());
    let mut out: Vec<Group> = Vec::new();
    match by {
        By::Category => {
            for c in Category::ALL {
                let items: Vec<usize> = sure().filter(|(_, i)| Category::of(i) == c).map(|(k, _)| k).collect();
                if !items.is_empty() {
                    out.push(Group { key: format!("{c:?}"), title: c.label(lang).into(), hint: c.hint(lang).into(), icon: Some(c.icon()), items });
                }
            }
        }
        By::Owner => {
            let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (k, i) in sure() {
                map.entry(i.owner.clone().unwrap_or_default()).or_default().push(k);
            }
            for (owner, items) in map {
                let title = if owner.is_empty() { lang.pick("No se sabe de quién son", "Unknown owner").to_string() } else { owner.clone() };
                let mut hint = lang.count(items.len(), ("cosa que dejó", "cosas que dejó"), ("thing left behind", "things left behind"));
                // Lo que es del usuario se dice aquí, sin tener que abrir el grupo.
                let mut mine: Vec<&str> = items.iter().filter_map(|k| report.items[*k].personal).map(|k| personal_label(lang, k)).collect();
                let only = mine.len() == items.len();
                mine.sort_unstable();
                mine.dedup();
                if only {
                    hint = lang.fill("Es tuyo: {}", "Yours: {}", &[&mine.join(", ").to_lowercase()]);
                } else if !mine.is_empty() {
                    hint += &lang.fill(". Tuyo: {}", ". Yours: {}", &[&mine.join(", ").to_lowercase()]);
                }
                out.push(Group { key: format!("de:{owner}"), title, hint, icon: None, items });
            }
            // Primero lo que más ocupa.
            out.sort_by_key(|g| std::cmp::Reverse(worker::sum_bytes(g.items.iter().map(|k| report.items[*k].size))));
        }
    }
    let low: Vec<usize> = report.items.iter().enumerate().filter(|(_, i)| i.confidence == Confidence::Low && i.personal.is_none()).map(|(k, _)| k).collect();
    if !low.is_empty() {
        let hint = lang.pick("Se parecen por el nombre, pero no hay más pruebas. Mejor déjalas.", "The names look similar, but there is no other proof. Better leave them.");
        out.push(Group { key: "dudas".into(), title: lang.pick("Dudosas", "Doubtful").into(), hint: hint.into(), icon: Some(icons::QUESTION), items: low });
    }
    out
}

/// Nombre corto de un resto: la última parte de su ruta.
pub fn short_name(it: &Leftover) -> String {
    let last = |s: &str| s.trim_end_matches('\\').rsplit('\\').next().unwrap_or(s).to_string();
    // Una regla del cortafuegos se guarda con un código: su nombre está en la prueba.
    let rule = it.evidence.iter().find_map(|e| if let Evidence::FirewallRule { rule, .. } = e { Some(rule.clone()) } else { None });
    if let Some(rule) = rule {
        return rule;
    }
    match &it.target {
        Target::RegValue { path, name, .. } => if name.is_empty() { last(path) } else { name.clone() },
        Target::PathEntry { entry, .. } => entry.clone(),
        Target::Path { path, .. } | Target::DirIfEmpty { path } => winpath::file_name(path),
        Target::RegKey { path, .. } | Target::KeyIfEmpty { path, .. } => last(path),
        Target::Service { name } | Target::Task { name } => last(name),
    }
}

/// Todo lo que hace falta para decidir sobre una cosa sin verla: nombre, de quién parece,
/// cuánto ocupa y dónde está. Hay varias que se llaman igual.
/// Qué será de lo marcado. `days`: los que se guarda, 0 si se borra para siempre.
pub(super) fn afterwards(lang: Lang, report: &ScanReport, days: usize) -> String {
    if days == 0 {
        lang.pick("Se borra para siempre", "Deleted permanently").to_string()
    } else if report.items.iter().any(|i| i.selected && i.personal.is_some()) {
        lang.pick("Lo tuyo se guarda hasta que lo borres tú", "What is yours is kept until you delete it").to_string()
    } else {
        lang.fill("Se guarda {} por si acaso", "Kept for {} just in case", &[&lang.count(days, ("día", "días"), ("day", "days"))])
    }
}

fn spoken(lang: Lang, it: &Leftover) -> String {
    let tag = match (it.personal, it.confidence) {
        (Some(k), _) => personal_label(lang, k),
        (None, Confidence::High) => lang.pick("es suyo", "belongs to it"),
        (None, Confidence::Medium) => lang.pick("parece suyo", "looks like it belongs to it"),
        (None, Confidence::Low) => lang.pick("no es seguro", "not sure"),
    };
    let mut first = tag.chars();
    let tag = first.next().map(|c| c.to_lowercase().chain(first).collect::<String>()).unwrap_or_default();
    let mut parts = vec![short_name(it), tag];
    if it.user_data && it.personal.is_none() {
        parts.push(lang.pick("tus ajustes", "your settings").into());
    }
    if it.size > 0 {
        parts.push(fmt_size(lang, it.size));
    }
    parts.push(i18n::location(lang, &it.target));
    parts.join(", ")
}

/// Pinta la lista. Con `edit` se pueden marcar cosas; sin él, solo se miran.
pub fn list(ui: &mut Ui, lang: Lang, report: &mut ScanReport, st: &mut ReviewState, by: By, edit: bool) -> Outcome {
    let mut out = Outcome::default();
    ui.spacing_mut().item_spacing.y = 0.0;
    for g in groups(lang, report, by) {
        group(ui, lang, report, st, &g, edit, &mut out);
        ui.add_space(8.0);
    }
    if edit {
        out.changed |= more(ui, lang, report, by);
    }
    if !report.excluded.is_empty() {
        excluded(ui, lang, &report.excluded, st);
    }
    out
}

/// Lo que parece suyo y no está marcado: marcarlo todo cuesta un clic.
fn more(ui: &mut Ui, lang: Lang, report: &mut ScanReport, by: By) -> bool {
    let p = Palette::of(ui);
    let rest = |i: &&mut Leftover| i.confidence == Confidence::Medium && i.personal.is_none() && !i.selected;
    let (n, bytes) = report.items.iter_mut().filter(rest).fold((0, 0u64), |(n, b), i| (n + 1, b.saturating_add(i.size)));
    if n == 0 {
        return false;
    }
    let mut text = match by {
        By::Owner => lang.count(n, ("cosa sin marcar parece de estos programas", "cosas sin marcar parecen de estos programas"), ("unticked thing seems to belong to these programs", "unticked things seem to belong to these programs")),
        By::Category => lang.count(n, ("cosa sin marcar parece suya", "cosas sin marcar parecen suyas"), ("unticked thing seems to belong to it", "unticked things seem to belong to it")),
    };
    if bytes > 0 {
        text += &format!(" ({})", fmt_size(lang, bytes));
    }
    let yes = kit::offer(ui, icons::QUESTION, p.warn, &(text + "."), lang.pick(if n == 1 { "Marcarla" } else { "Marcarlas" }, if n == 1 { "Tick it" } else { "Tick them" }));
    ui.add_space(8.0);
    if yes {
        report.items.iter_mut().filter(rest).for_each(|i| i.selected = true);
    }
    yes
}

/// Cabecera plegable, con su casilla a la izquierda si hay `check`. Devuelve su rectángulo, si
/// está abierta y si se pulsó la casilla.
#[allow(clippy::too_many_arguments)]
fn head(ui: &mut Ui, st: &mut ReviewState, key: &str, title: &str, hint: &str, side: &str, left: f32, check: Option<(Tick, String)>, paint_icon: impl FnOnce(&Ui, Rect, &Palette)) -> (Rect, bool, bool) {
    let p = Palette::of(ui);
    let open = st.open.contains(key);
    // En una lista estrecha la explicación pasa a varias líneas en vez de cortarse.
    let width = ui.available_width();
    let side_w = kit::galley(ui.painter(), side, theme::strong(13.5), p.text).size().x;
    let text_w = width - (left + 28.0 + 11.0) - side_w - 38.0 - 12.0;
    let hint_g = kit::galley_rows(ui.painter(), hint, theme::body(12.5), p.dim, text_w, if width < NARROW_LIST { 3 } else { 1 });
    let extra = hint_g.size().y - hint_g.rows.first().map_or(0.0, |r| r.height());
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEAD + extra), Sense::hover());
    let back = ui.painter().add(Shape::Noop);
    // La casilla va antes que el desplegable: el tabulador pasa como se ven, de izquierda a derecha.
    let mut ticked = false;
    let mut hit = rect;
    if let Some((state, label)) = check {
        let r = Rect::from_center_size(pos2(rect.left() + 23.0, rect.center().y), vec2(34.0, HEAD - 8.0));
        ticked = tick(ui, r, Id::unique("grupo").with(key), state, &label);
        hit.min.x += left;
    }
    let resp = ui.interact(hit, Id::unique("cabecera").with(key), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, open, format!("{title}, {side}")));
    ui.ctx().accesskit_node_builder(resp.id, |n| {
        n.set_expanded(open);
        n.set_description(hint);
    });
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let round = egui::CornerRadius { nw: 13, ne: 13, sw: if open { 0 } else { 13 }, se: if open { 0 } else { 13 } };
    ui.painter().set(back, egui::epaint::RectShape::new(rect, round, p.card.lerp_to_gamma(p.card_hover, t), Stroke::new(1.0, p.border), StrokeKind::Inside));
    let icon = Rect::from_center_size(pos2(rect.left() + left + 15.0, rect.center().y), vec2(26.0, 26.0));
    paint_icon(ui, icon, &p);
    let painter = ui.painter();
    let turn = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    painter.text(pos2(rect.right() - 20.0, rect.center().y), Align2::CENTER_CENTER, turn, theme::icon(15.0), p.dim);
    let sg = kit::galley(painter, side, theme::strong(13.5), p.text);
    let sx = rect.right() - 38.0 - sg.size().x;
    painter.galley(pos2(sx, rect.center().y - sg.size().y / 2.0), sg, p.text);
    let x = icon.right() + 11.0;
    let y = rect.center().y - extra / 2.0;
    kit::text_fit(painter, pos2(x, y - 9.0), Align2::LEFT_CENTER, title, theme::strong(14.5), p.text, sx - x - 12.0);
    if extra > 0.0 {
        let first = hint_g.rows.first().map_or(0.0, |r| r.height());
        painter.galley(pos2(x, y + 10.0 - first / 2.0), hint_g, p.dim);
    } else {
        kit::text_fit(painter, pos2(x, y + 10.0), Align2::LEFT_CENTER, hint, theme::body(12.5), p.dim, sx - x - 12.0);
    }
    if resp.has_focus() {
        painter.rect_stroke(rect, round, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !st.open.remove(key) {
        st.open.insert(key.to_string());
    }
    (rect, open, ticked)
}

fn group(ui: &mut Ui, lang: Lang, report: &mut ScanReport, st: &mut ReviewState, g: &Group, edit: bool, out: &mut Outcome) {
    // Lo que es del usuario no se marca de una vez con lo demás, salvo que no haya otra cosa.
    let mut bulk: Vec<usize> = g.items.iter().copied().filter(|k| report.items[*k].personal.is_none()).collect();
    if bulk.is_empty() {
        bulk = g.items.clone();
    }
    let side = group_side(lang, report, &g.items, edit);
    let left = if edit { 40.0 } else { 8.0 };
    let personal = g.key == "Personal";
    let state = tick_of(report, &g.items, &bulk);
    let label = if bulk.len() == g.items.len() { lang.fill("Marcar todo: {}", "Tick all: {}", &[&g.title]) } else { lang.fill("Marcar todo menos lo tuyo: {}", "Tick all but what is yours: {}", &[&g.title]) };
    let check = edit.then_some((state, label));
    let (rect, open, ticked) = head(ui, st, &g.key, &g.title, &g.hint, &side, left, check, |ui, r, p| match g.icon {
        Some(i) => {
            let c = if personal { p.info } else { p.dim };
            ui.painter().text(r.center(), Align2::CENTER_CENTER, i, theme::icon(21.0), c);
        }
        None => kit::seed(ui.painter(), r, &g.title, None, p.dark),
    });
    if ticked {
        // Al desmarcar no queda nada marcado, tampoco lo del usuario.
        let on = state != Tick::On;
        for k in if on { &bulk } else { &g.items } {
            report.items[*k].selected = on;
        }
        out.changed = true;
    }
    if !open {
        if ui.rect_contains_pointer(rect) {
            out.hovered = g.items.iter().map(|k| report.items[*k].location()).collect();
        }
        return;
    }
    boxed(ui, rect, |ui| {
        for k in &g.items {
            row(ui, lang, &mut report.items[*k], st, edit, out);
        }
    });
}

/// La casilla de la cabecera. `bulk`: lo que marca de una vez, que puede no ser todo.
fn tick_of(report: &ScanReport, items: &[usize], bulk: &[usize]) -> Tick {
    let on = |list: &[usize]| list.iter().filter(|k| report.items[**k].selected).count();
    if on(bulk) == bulk.len() { Tick::On } else { Tick::of(on(items), items.len()) }
}

/// Lo que dice la cabecera a la derecha: cuántas cosas y cuánto ocupan. Con solo una parte marcada,
/// el tamaño es el de lo marcado, y detrás el de todo.
fn group_side(lang: Lang, report: &ScanReport, items: &[usize], edit: bool) -> String {
    let of = || items.iter().map(|k| &report.items[*k]);
    let on = of().filter(|i| i.selected).count();
    let partial = edit && on > 0 && on < items.len();
    let all = worker::sum_bytes(of().map(|i| i.size));
    let mut side = if partial { lang.fill("{} de {}", "{} of {}", &[&on, &items.len()]) } else { lang.number(items.len() as u64) };
    let picked = worker::sum_bytes(of().filter(|i| i.selected).map(|i| i.size));
    // Con solo claves del registro marcadas, «0 B de 86 MB» no dice nada útil.
    if all > 0 && !(partial && picked == 0) {
        let total = fmt_size(lang, all);
        let picked = fmt_size(lang, picked);
        side += "  ·  ";
        side += &if partial && picked != total { lang.fill("{} de {}", "{} of {}", &[&picked, &total]) } else { total };
    }
    side
}

/// Las filas de un grupo desplegado, en un recuadro pegado a su cabecera.
fn boxed(ui: &mut Ui, head: Rect, rows: impl FnOnce(&mut Ui)) {
    let p = Palette::of(ui);
    let back = ui.painter().add(Shape::Noop);
    rows(ui);
    ui.add_space(5.0);
    let r = Rect::from_min_max(pos2(head.left(), head.bottom() - 1.0), pos2(head.right(), ui.cursor().min.y));
    let round = egui::CornerRadius { nw: 0, ne: 0, sw: 13, se: 13 };
    ui.painter().set(back, egui::epaint::RectShape::new(r, round, p.card.lerp_to_gamma(p.bg, 0.45), Stroke::new(1.0, p.border), StrokeKind::Inside));
}

/// Casilla dentro de otra zona que también recibe clics.
fn tick(ui: &Ui, r: Rect, id: Id, state: Tick, label: &str) -> bool {
    let p = Palette::of(ui);
    let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    // A medias se oye como «mixta».
    resp.widget_info(|| if state == Tick::Some { WidgetInfo::labeled(Role::CheckBox, true, label) } else { WidgetInfo::selected(Role::CheckBox, true, state == Tick::On, label) });
    kit::paint_tick(ui.painter(), r.center(), state, resp.hovered(), &p);
    if resp.has_focus() {
        ui.painter().rect_stroke(Rect::from_center_size(r.center(), vec2(27.0, 27.0)), 8, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    resp.clicked()
}

/// Dónde va la etiqueta de una fila según el ancho.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TagAt {
    Column,
    AfterName,
    Below,
}

fn row(ui: &mut Ui, lang: Lang, it: &mut Leftover, st: &mut ReviewState, edit: bool, out: &mut Outcome) {
    let p = Palette::of(ui);
    let why = st.why.contains(&it.id);
    let mark = match (it.personal, it.confidence) {
        (Some(k), _) => Some((personal_label(lang, k), p.info)),
        (None, Confidence::Medium) => Some((i18n::confidence_label(lang, Confidence::Medium), p.warn)),
        _ if it.user_data => Some((lang.pick("Tus ajustes", "Your settings"), p.dim)),
        _ => None,
    };
    // Dónde cabe la etiqueta: en su columna, detrás del nombre o, si no, en una línea más. Nunca
    // desaparece: «Marcadores y contraseñas» hay que verlo también con la ventana estrecha.
    let width = ui.available_width();
    let taken_w = |text: &str, font| kit::galley(ui.painter(), text, font, p.text).size().x;
    let left = 14.0 + if edit { 34.0 } else { 0.0 };
    let size_w = if it.size > 0 { taken_w(&fmt_size(lang, it.size), theme::strong(13.0)) + 10.0 } else { 0.0 };
    let room = width - 14.0 - (taken_w(lang.pick("¿Por qué?", "Why?"), theme::body(12.5)) + 18.0) - size_w - left;
    let place = mark.map(|(text, _)| {
        let tag = kit::tag_width(ui.painter(), text);
        if room - tag > 150.0 {
            TagAt::Column
        } else if taken_w(&short_name(it), theme::strong(13.5)) + 8.0 + tag <= room {
            TagAt::AfterName
        } else {
            TagAt::Below
        }
    });
    let height = if place == Some(TagAt::Below) { ROW + 22.0 } else { ROW };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // Aunque no se vea se registra: si no, el tabulador se saltaría las filas de más abajo.
    {
        let hot = ui.rect_contains_pointer(rect);
        if hot {
            out.hovered = vec![it.location()];
            ui.painter().rect_filled(rect.shrink2(vec2(1.0, 0.0)), 0, p.card_hover);
        }
        let name = short_name(it);
        // El centro de las dos primeras líneas: la de más va debajo.
        let mid = rect.top() + ROW / 2.0;
        let x = rect.left() + left;
        if edit {
            let r = Rect::from_center_size(pos2(rect.left() + 23.0, mid), vec2(34.0, ROW - 6.0));
            if tick(ui, r, Id::unique("resto").with(it.id), if it.selected { Tick::On } else { Tick::Off }, &spoken(lang, it)) {
                it.selected = !it.selected;
                out.changed = true;
            }
        } else {
            kit::read(ui, rect.with_max_x(rect.right() - 110.0), ("fila", it.id), spoken(lang, it));
        }
        // De derecha a izquierda: el porqué, el tamaño y las etiquetas.
        let mut right = rect.right() - 14.0;
        let text = lang.pick("¿Por qué?", "Why?");
        let g = kit::galley(ui.painter(), text, theme::body(12.5), p.dim);
        let r = Rect::from_min_size(pos2(right - g.size().x - 8.0, mid - 13.0), vec2(g.size().x + 12.0, 26.0));
        let resp = ui.interact(r, Id::unique("porque").with(it.id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, why, format!("{text} {name}, {}", i18n::location(lang, &it.target))));
        ui.ctx().accesskit_node_builder(resp.id, |n| n.set_expanded(why));
        let c = if resp.hovered() || resp.has_focus() || why { p.text } else { p.dim };
        ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
        if resp.has_focus() {
            ui.painter().rect_stroke(r, 7, Stroke::new(2.0, p.info), StrokeKind::Inside);
        }
        if resp.clicked() && !st.why.remove(&it.id) {
            st.why.insert(it.id);
        }
        right = r.left() - 10.0;
        if it.size > 0 {
            let s = ui.painter().text(pos2(right, mid), Align2::RIGHT_CENTER, fmt_size(lang, it.size), theme::strong(13.0), p.text);
            right = s.left() - 10.0;
        }
        if let (Some((text, color)), Some(TagAt::Column)) = (mark, place) {
            let w = kit::tag_width(ui.painter(), text);
            right = kit::paint_tag(ui.painter(), pos2(right - w, mid - 9.5), text, color, &p).left() - 10.0;
        }
        let w = right - x;
        let named = kit::text_fit(ui.painter(), pos2(x, mid - 9.0), Align2::LEFT_CENTER, &name, theme::strong(13.5), if it.selected || !edit { p.text } else { p.dim }, w);
        if let Some((text, color)) = mark {
            match place {
                Some(TagAt::AfterName) => _ = kit::paint_tag(ui.painter(), pos2(named.right() + 8.0, mid - 18.5), text, color, &p),
                Some(TagAt::Below) => _ = kit::paint_tag(ui.painter(), pos2(x, mid + 19.0), text, color, &p),
                _ => {}
            }
        }
        kit::paint_path(ui.painter(), pos2(x, mid + 9.5), Align2::LEFT_CENTER, &i18n::location(lang, &it.target), 11.0, p.dim, w);
        ui.painter().hline(rect.shrink2(vec2(14.0, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.5)));
    }
    if why {
        proofs(ui, lang, it);
    }
}

/// Las pruebas de por qué algo es del programa.
fn proofs(ui: &mut Ui, lang: Lang, it: &Leftover) {
    let p = Palette::of(ui);
    let w = ui.available_width();
    let mut lines = vec![(format!("{}. {}.", kind_label(lang, it.kind), i18n::confidence_label(lang, it.confidence)), p.confidence(it.confidence))];
    lines.extend(it.evidence.iter().map(|e| (evidence_text(lang, e), p.text)));
    if it.user_data && it.personal.is_none() {
        lines.push((lang.pick("Son los ajustes del programa para tu usuario: si lo vuelves a instalar, empezará de cero.", "These are the program's settings for your user: if you install it again, it will start from scratch.").into(), p.dim));
    }
    let gs: Vec<_> = lines.into_iter().map(|(t, c)| {
        let t = kit::truncate_chars(&t, 600);
        (ui.painter().layout(t.clone(), theme::body(13.0), c, w - 84.0), c, t)
    }).collect();
    let h: f32 = gs.iter().map(|(g, ..)| g.size().y + 4.0).sum::<f32>() + 14.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut y = rect.top() + 4.0;
    ui.painter().vline(rect.left() + 48.0, (rect.top() + 4.0)..=(rect.bottom() - 10.0), Stroke::new(2.0, p.border));
    for (i, (g, c, t)) in gs.into_iter().enumerate() {
        let dy = g.size().y + 4.0;
        kit::read(ui, Rect::from_min_size(pos2(rect.left() + 60.0, y), g.size()), ("prueba", it.id, i), t);
        ui.painter().galley(pos2(rect.left() + 60.0, y), g, c);
        y += dy;
    }
}

/// Lo que se encontró y no se toca, con su motivo.
fn excluded(ui: &mut Ui, lang: Lang, items: &[Excluded], st: &mut ReviewState) {
    let title = lang.pick("No se toca", "Not touched");
    let hint = lang.pick("Lo usan otros programas o es de Windows.", "Other programs use it, or it belongs to Windows.");
    let (rect, open, _) = head(ui, st, "fuera", title, hint, &lang.number(items.len() as u64), 8.0, None, |ui, r, p| {
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icons::SHIELD_CHECK, theme::icon(21.0), p.accent);
    });
    if !open {
        return;
    }
    let p = Palette::of(ui);
    boxed(ui, rect, |ui| {
        for (i, e) in items.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            kit::read(ui, r, ("fuera", i), format!("{}, {}", exclude_reason(lang, &e.reason), e.location));
            if !ui.is_rect_visible(r) {
                continue;
            }
            let w = r.width() - 28.0;
            kit::text_fit(ui.painter(), pos2(r.left() + 14.0, r.center().y - 9.0), Align2::LEFT_CENTER, &exclude_reason(lang, &e.reason), theme::strong(13.0), p.text, w);
            kit::paint_path(ui.painter(), pos2(r.left() + 14.0, r.center().y + 9.5), Align2::LEFT_CENTER, &e.location, 11.0, p.dim, w);
            ui.painter().hline(r.shrink2(vec2(14.0, 0.0)).x_range(), r.top(), Stroke::new(1.0, p.border.gamma_multiply(0.5)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u32, target: Target, confidence: Confidence, personal: Option<Personal>, owner: Option<&str>) -> Leftover {
        Leftover { id, kind: LeftoverKind::Folder, target, confidence, evidence: vec![], size: u64::from(id) * 10, user_data: false, personal, selected: false, owner: owner.map(Into::into) }
    }

    #[test]
    fn grupos_y_dudas_al_final() {
        let dir = |s: &str| Target::Path { path: s.into(), is_dir: true };
        let r = ScanReport {
            items: vec![
                item(1, dir(r"C:\a\Uno"), Confidence::High, None, Some("A")),
                item(2, dir(r"C:\a\Dos"), Confidence::Low, None, Some("B")),
                item(3, dir(r"C:\a\Tres"), Confidence::Low, Some(Personal::SavedGames), Some("B")),
                item(4, dir(r"C:\a\Cuatro"), Confidence::Medium, None, None),
            ],
            ..Default::default()
        };
        let keys = |by| groups(Lang::Es, &r, by).into_iter().map(|g| (g.key, g.items)).collect::<Vec<_>>();
        // Lo personal va primero aunque sea dudoso, y las dudas al final.
        assert_eq!(keys(By::Category), [("Personal".to_string(), vec![2]), ("Files".into(), vec![0, 3]), ("dudas".into(), vec![1])]);
        assert_eq!(keys(By::Owner), [("de:".to_string(), vec![3]), ("de:B".into(), vec![2]), ("de:A".into(), vec![0]), ("dudas".into(), vec![1])]);
    }

    /// La casilla de un programa no marca de una vez lo del usuario, y nunca dice que no hay nada
    /// marcado si lo hay.
    #[test]
    fn la_casilla_de_un_programa_con_cosas_del_usuario() {
        let dir = |s: &str| Target::Path { path: s.into(), is_dir: true };
        let mut r = ScanReport { items: vec![item(1, dir(r"C:\a"), Confidence::High, None, None), item(2, dir(r"C:\b"), Confidence::High, Some(Personal::SavedGames), None)], ..Default::default() };
        let state = |r: &ScanReport| tick_of(r, &[0, 1], &[0]);
        assert_eq!(state(&r), Tick::Off);
        r.items[1].selected = true;
        assert_eq!(state(&r), Tick::Some, "solo lo del usuario");
        r.items[0].selected = true;
        assert_eq!(state(&r), Tick::On);
        r.items[1].selected = false;
        assert_eq!(state(&r), Tick::On, "todo lo que marca la casilla");
    }

    #[test]
    fn lo_del_usuario_no_caduca_y_se_dice() {
        let dir = |s: &str| Target::Path { path: s.into(), is_dir: true };
        let mut r = ScanReport { items: vec![item(1, dir(r"C:\a"), Confidence::High, None, None), item(2, dir(r"C:\b"), Confidence::High, Some(Personal::SavedGames), None)], ..Default::default() };
        r.items[0].selected = true;
        assert_eq!(afterwards(Lang::Es, &r, 7), "Se guarda 7 días por si acaso");
        assert_eq!(afterwards(Lang::Es, &r, 1), "Se guarda 1 día por si acaso");
        r.items[1].selected = true;
        assert_eq!(afterwards(Lang::Es, &r, 7), "Lo tuyo se guarda hasta que lo borres tú");
        assert_eq!(afterwards(Lang::Es, &r, 0), "Se borra para siempre");
    }

    #[test]
    fn el_tamano_de_la_cabecera_es_el_de_lo_marcado() {
        let sized = |id, size| Leftover { size, ..item(id, Target::Path { path: format!(r"C:\a\{id}"), is_dir: true }, Confidence::High, None, None) };
        let mut report = ScanReport { items: vec![sized(1, 1 << 30), sized(2, 1 << 29), sized(3, 1 << 29), sized(4, 0)], ..Default::default() };
        report.items[3].selected = true;
        assert_eq!(group_side(Lang::Es, &report, &[2, 3], true), "1 de 2", "lo marcado no ocupa nada");
        let all = [0, 1, 2];
        let mark = |r: &mut ScanReport, m: [bool; 3]| r.items.iter_mut().zip(m).for_each(|(i, m)| i.selected = m);
        for lang in [Lang::Es, Lang::En] {
            let (de, total) = (lang.pick("de", "of"), fmt_size(lang, 1 << 31));
            mark(&mut report, [true, false, false]);
            assert_eq!(group_side(lang, &report, &all, true), format!("1 {de} 3  ·  {} {de} {total}", fmt_size(lang, 1 << 30)));
            // Solo para mirar, o sin nada o todo marcado: un número y un tamaño.
            assert_eq!(group_side(lang, &report, &all, false), format!("3  ·  {total}"));
            for m in [[false; 3], [true; 3]] {
                mark(&mut report, m);
                assert_eq!(group_side(lang, &report, &all, true), format!("3  ·  {total}"));
            }
        }
    }

    #[test]
    fn nombres_cortos() {
        let n = |t| short_name(&item(1, t, Confidence::High, None, None));
        assert_eq!(n(Target::Path { path: r"C:\Program Files\VLC".into(), is_dir: true }), "VLC");
        assert_eq!(n(Target::RegKey { hive: Hive::CurrentUser, path: r"Software\VideoLAN\VLC".into() }), "VLC");
        assert_eq!(n(Target::RegValue { hive: Hive::CurrentUser, path: r"Software\X".into(), name: String::new() }), "X");
        assert_eq!(n(Target::Task { name: r"\Carpeta\Tarea".into() }), "Tarea");
        assert_eq!(n(Target::Service { name: "svc".into() }), "svc");
    }
}
