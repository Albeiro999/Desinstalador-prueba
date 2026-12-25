//! Inicio: el jardín. Cada programa es una planta: la raíz es más honda cuanto más ocupa y la
//! mata está más seca cuanto más hace que no se abre.
//!
//! En reposo no se repinta nada, y cada planta guarda su malla hasta que cambia de aspecto.

use std::collections::VecDeque;
use std::sync::Arc;

use egui::epaint::Mesh;
use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, CursorIcon, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::model::Program;

use crate::app::{IDLE_DAYS, Inventory, Page, RaizApp, plant_seed};
use crate::garden::{Ground, Plant, Plot, Roots, Vigor, disc, sky};
use crate::i18n::{Lang, fmt_ago, fmt_size};
use crate::theme::{self, Palette, Soil};
use crate::views::programs::Filter;
use crate::{icons, kit, worker};

/// Sitio que ocupa cada planta con su nombre debajo.
const COLUMN: f32 = 98.0;
/// Fronteras entre las capas de tierra.
const MARKS: [(u64, &str); 3] = [(100 << 20, "100 MB"), (1 << 30, "1 GB"), (10 << 30, "10 GB")];
/// Del pie de la planta al nacimiento de la raíz: en medio va el icono.
pub(super) const SEED: f32 = 34.0;
const FINDINGS: f32 = 104.0;

/// Hondura de una raíz a escala 1. Logarítmica: un juego de 100 GB cabe junto a una utilidad de 5 MB.
pub(super) fn depth(bytes: u64) -> f32 {
    let mb = bytes as f32 / (1024.0 * 1024.0);
    if mb <= 100.0 { 44.0 + 66.0 * (1.0 + mb).log10() / 101f32.log10() } else { 110.0 + 95.0 * (mb / 100.0).log10() }
}

/// Con qué se dibujó una planta: mientras no cambie, sirve la misma malla.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub foot: egui::Pos2,
    pub depth: f32,
    pub spread: f32,
    pub height: f32,
    pub grow: f32,
    pub sway: f32,
    pub lit: f32,
    pub vigor: Vigor,
    pub dark: bool,
    pub feather: f32,
}

struct Slot {
    id: String,
    seed: u64,
    /// Cuándo empieza a crecer (segundos de la interfaz).
    born: f64,
    drawn: Option<(Pose, Arc<Mesh>)>,
}

#[derive(Default)]
pub struct HomeState {
    slots: Vec<Slot>,
    /// Hay que volver a elegir qué plantas salen.
    choose: bool,
    plot: Plot,
}

impl HomeState {
    /// Llegó una lista nueva de programas.
    pub fn restart(&mut self) {
        self.choose = true;
    }

    /// Ya está todo medido: cada planta va a su sitio definitivo.
    pub fn settle(&mut self) {
        self.choose = true;
    }

    /// Los que más ocupan, con el más hondo en el centro, como los tubos de un órgano.
    fn pick(&mut self, inv: &Inventory, n: usize, now: f64) {
        let mut all: Vec<(&Program, u64)> = inv.real().map(|p| (p, inv.size(p).unwrap_or(0))).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        all.truncate(n);
        let mut order = VecDeque::new();
        for (i, (p, _)) in all.into_iter().enumerate() {
            if i % 2 == 0 { order.push_back(p) } else { order.push_front(p) }
        }
        let mut old = std::mem::take(&mut self.slots);
        let middle = order.len() as f64 / 2.0;
        self.slots = order
            .into_iter()
            .enumerate()
            .map(|(i, p)| match old.iter().position(|s| s.id == p.id) {
                Some(k) => old.swap_remove(k),
                None => Slot { id: p.id.clone(), seed: plant_seed(p), born: now + (i as f64 - middle).abs() * 0.07, drawn: None },
            })
            .collect();
        self.choose = false;
    }
}

enum Go {
    Program(String),
    Idle,
    Page(Page),
}

impl RaizApp {
    pub fn ui_home(&mut self, ui: &mut Ui) {
        let mut st = std::mem::take(&mut self.home);
        let go = self.garden(ui, &mut st);
        self.home = st;
        match go {
            Some(Go::Program(id)) => self.focus_program(&id),
            Some(Go::Idle) => {
                self.page = Page::Programs;
                self.list.show(Filter::Idle);
            }
            Some(Go::Page(p)) => self.page = p,
            None => {}
        }
    }

    fn garden(&self, ui: &mut Ui, st: &mut HomeState) -> Option<Go> {
        let r = ui.max_rect();
        let (p, s, lang) = (Palette::of(ui), Soil::of(ui), self.lang);
        let f = kit::feather(ui);
        let now = ui.input(|i| i.time);
        let still = ui.style().animation_time == 0.0;
        let mut go = None;

        // ---- Medidas
        let surface = r.top() + (r.height() * 0.31).clamp(196.0, 320.0);
        let (left, right) = (r.left() + 84.0, r.right() - 26.0);
        let n = (((right - left) / COLUMN) as usize).clamp(4, 16);
        if st.choose || (self.inv.loaded && st.slots.len() != n.min(self.inv.real().count())) {
            st.pick(&self.inv, n, now);
        }
        let cols = st.slots.len().max(1);
        let col = ((right - left) / cols as f32).min(COLUMN * 1.5);
        let start = (left + right) / 2.0 - col * cols as f32 / 2.0;
        let floor = r.bottom() - 24.0 - FINDINGS;
        // Lo que puede bajar la raíz más honda dejando sitio a su nombre.
        let room = floor - 62.0 - surface - SEED;
        let deepest = st.slots.iter().filter_map(|s| self.inv.get(&s.id)).filter_map(|q| self.inv.size(q)).max().unwrap_or(0);
        let k = (room / depth(deepest).max(300.0)).clamp(0.5, 1.7);

        // ---- Cielo y tierra
        let mut air = Mesh::default();
        sky(&mut air, r, surface, p.bg, p.horizon());
        ui.painter().add(Shape::mesh(air));
        let glide = |id: egui::Id, v: f32| if still { v } else { ui.ctx().animate_value_with_time(id, v, 0.7) };
        let id = egui::Id::unique("jardin");
        let xs: Vec<f32> = st.slots.iter().enumerate().map(|(i, slot)| glide(id.with(("x", &slot.id)), start + col * (i as f32 + 0.5))).collect();
        let ground = Ground {
            rect: Rect::from_min_max(pos2(r.left(), surface), r.max),
            surface,
            bounds: MARKS.iter().map(|(b, _)| surface + SEED + depth(*b) * k).collect(),
            mounds: xs.clone(),
            seed: 11,
        };
        let (soil, grass) = st.plot.meshes(&ground, p.dark, f);
        ui.painter().add(Shape::Mesh(soil));
        for ((_, name), y) in MARKS.iter().zip(&ground.bounds) {
            if *y < floor - 24.0 {
                ui.painter().text(pos2(r.left() + 26.0, y - 5.0), Align2::LEFT_BOTTOM, name, theme::strong(12.0), s.dim);
            }
        }

        // ---- Plantas
        let mut texts = Vec::new();
        for (slot, x) in st.slots.iter_mut().zip(&xs) {
            let Some(prog) = self.inv.get(&slot.id) else { continue };
            let size = self.inv.size(prog);
            let deep = glide(id.with(("hondo", &slot.id)), depth(size.unwrap_or(0)) * k);
            let foot = pos2(*x, ground.top(*x) + 2.0);
            let hit = Rect::from_min_max(pos2(x - col / 2.0 + 2.0, foot.y - 78.0), pos2(x + col / 2.0 - 2.0, (foot.y + SEED + deep + 56.0).min(floor - 4.0)));
            let resp = ui.interact(hit, id.with(&slot.id), Sense::click());
            let size_text = size.map(|b| fmt_size(lang, b));
            let used = self.used_text(prog);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}, {}, {used}", prog.name, size_text.clone().unwrap_or_default())));
            let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), if still { 0.0 } else { 0.8 });
            let grow = if still { 1.0 } else { ((now - slot.born) / 1.3).clamp(0.0, 1.0) as f32 };
            if grow < 1.0 {
                ui.ctx().request_repaint();
            }
            let pose = Pose {
                foot,
                depth: deep,
                spread: col * 0.42,
                height: 72.0,
                grow,
                sway: (t * std::f32::consts::PI * 3.0).sin() * (1.0 - t) * 0.55,
                lit: t,
                vigor: self.inv.vigor(prog),
                dark: p.dark,
                feather: f,
            };
            if slot.drawn.as_ref().is_none_or(|(d, _)| *d != pose) {
                slot.drawn = Some((pose, Arc::new(draw(slot.seed, &pose, &s, &p))));
            }
            if let Some((_, mesh)) = &slot.drawn {
                ui.painter().add(Shape::Mesh(mesh.clone()));
            }
            texts.push((*x, foot, deep, grow, t, prog, size_text));
            if resp.has_focus() {
                ui.painter().rect_stroke(hit, 12, Stroke::new(2.0, p.info), StrokeKind::Inside);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| self.plant_tip(ui, prog, &used)).clicked() {
                go = Some(Go::Program(prog.id.clone()));
            }
        }
        ui.painter().add(Shape::Mesh(grass));
        for (x, foot, deep, grow, lit, prog, size) in texts {
            let c = pos2(x, foot.y + 18.0);
            let a = (grow * 3.0).min(1.0);
            let side = 32.0 + 3.0 * lit;
            if a > 0.05 {
                kit::seed(ui.painter(), Rect::from_center_size(c, vec2(side, side) * a), &prog.name, self.inv.icons.get(&prog.id), p.dark);
            }
            let show = ((grow - 0.7) / 0.3).clamp(0.0, 1.0);
            if show > 0.0 {
                name_under(ui, pos2(x, foot.y + SEED + deep + 7.0), col - 10.0, &prog.name, size.as_deref(), show, &s);
            }
        }

        // ---- Titulares
        self.headline(ui, r, &p, &mut go);
        if self.inv.loaded && self.inv.programs.is_empty() {
            ui.painter().text(pos2(r.center().x, surface + 90.0), Align2::CENTER_CENTER, lang.pick("Aquí no hay ningún programa que quitar.", "There are no programs to remove here."), theme::strong(16.0), s.text);
        }

        // ---- Hallazgos
        let gap = 14.0;
        let w = (r.width() - 52.0 - gap * 2.0) / 3.0;
        for (i, card) in self.findings(lang).into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(r.left() + 26.0 + (w + gap) * i as f32, floor), vec2(w, FINDINGS));
            if finding(ui, rect, i, &card, &s, &p).clicked() {
                go = Some(card.go);
            }
        }
        go
    }

    /// «usado hace 3 días», «sin datos de uso»…
    fn used_text(&self, prog: &Program) -> String {
        let st = self.inv.stats.get(&prog.id);
        match st.and_then(|s| s.last_used) {
            Some(t) => self.lang.fill("usado {}", "used {}", &[&fmt_ago(self.lang, t)]),
            None if st.is_none() => self.lang.pick("mirando su uso…", "checking its use…").into(),
            None => self.lang.pick("Windows no sabe cuándo se usó", "Windows does not know when it was used").into(),
        }
    }

    fn plant_tip(&self, ui: &mut Ui, prog: &Program, used: &str) {
        let p = Palette::of(ui);
        ui.set_max_width(300.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(&prog.name).font(theme::strong(15.0)).color(p.text));
        if let Some(who) = &prog.publisher {
            ui.label(RichText::new(who).font(theme::body(13.0)).color(p.dim));
        }
        let mut facts = String::new();
        if let Some(b) = self.inv.size(prog) {
            facts = format!("{} · ", fmt_size(self.lang, b));
        }
        ui.label(RichText::new(facts + used).font(theme::body(13.5)).color(p.text));
        if prog.is_broken {
            ui.label(RichText::new(self.lang.pick("Su desinstalador ya no existe.", "Its uninstaller is gone.")).font(theme::body(13.5)).color(p.warn));
        }
    }

    fn headline(&self, ui: &mut Ui, r: Rect, p: &Palette, go: &mut Option<Go>) {
        let lang = self.lang;
        let real = || self.inv.real();
        let (title, sub) = if !self.inv.loaded {
            (lang.pick("Mirando tus programas…", "Looking at your programs…").to_string(), String::new())
        } else {
            let total = worker::sum_bytes(real().filter_map(|q| self.inv.size(q)));
            let count = if total > 0 {
                lang.count(real().count(), ("programa ocupa", "programas ocupan"), ("program takes up", "programs take up"))
            } else {
                lang.count(real().count(), ("programa instalado", "programas instalados"), ("program installed", "programs installed"))
            };
            let idle = real().filter(|q| self.inv.idle(q)).count();
            let (done, all) = self.inv.progress();
            let sub = if self.inv.measuring && done < all {
                lang.fill("Midiendo… {} de {}", "Measuring… {} of {}", &[&lang.number(done as u64), &lang.number(all as u64)])
            } else if idle > 0 {
                let who = lang.count(idle, ("lleva", "llevan"), ("has not", "have not"));
                lang.fill("{} más de {} meses sin abrirse, según Windows.", "{} been opened in more than {} months, according to Windows.", &[&who, &(IDLE_DAYS / 30)])
            } else {
                lang.pick("Cuanto más honda la raíz, más ocupa.", "The deeper the root, the more space it takes.").to_string()
            };
            (format!("{count} {}", fmt_size(lang, total)), sub)
        };
        let wide = r.width() - 60.0 - 250.0;
        let painter = ui.painter().clone();
        let big = kit::text_fit(&painter, pos2(r.left() + 30.0, r.top() + 24.0), Align2::LEFT_TOP, &title, theme::display(33.0), p.text, wide);
        kit::text_fit(&painter, pos2(r.left() + 31.0, big.bottom() + 5.0), Align2::LEFT_TOP, &sub, theme::body(15.0), p.dim, wide);
        ui.interact(big, egui::Id::unique("titular"), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Heading, true, format!("{title}. {sub}")));

        // Sitio en el disco, a la derecha.
        let Some(d) = self.disk.filter(|d| d.total > 0) else { return };
        let (x1, y, w) = (r.right() - 30.0, r.top() + 34.0, 208.0);
        let free = kit::galley(&painter, lang.fill("{} libres", "{} free", &[&fmt_size(lang, d.free)]), theme::strong(15.0), p.text);
        let of = kit::galley(&painter, lang.fill(" de {}", " of {}", &[&fmt_size(lang, d.total)]), theme::body(13.5), p.dim);
        let x0 = x1 - w;
        let fw = free.size().x;
        painter.galley(pos2(x0, y), free, p.text);
        painter.galley(pos2(x0 + fw, y + 1.5), of, p.dim);
        let used = 1.0 - d.free as f32 / d.total as f32;
        kit::bar(&painter, Rect::from_min_size(pos2(x0, y + 26.0), vec2(w, 7.0)), used, p.border, if used > 0.9 { p.danger } else { p.accent });
        let (count, bytes) = self.kept();
        if count > 0 {
            let text = lang.fill("{} guardados por si acaso", "{} kept just in case", &[&fmt_size(lang, bytes)]);
            let g = kit::galley(&painter, text.clone(), theme::body(13.5), p.dim);
            let rect = Rect::from_min_size(pos2(x0, y + 42.0), g.size());
            let resp = ui.interact(rect.expand(4.0), egui::Id::unique("guardado"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, &text));
            let c = if resp.hovered() || resp.has_focus() { p.text } else { p.dim };
            painter.galley_with_override_text_color(rect.min, g, c);
            painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, c.gamma_multiply(0.5)));
            if resp.clicked() {
                *go = Some(Go::Page(Page::History));
            }
        }
    }

    fn findings(&self, lang: Lang) -> [Finding; 3] {
        let looking = lang.pick("Mirando…", "Looking…");
        let idle: Vec<&Program> = self.inv.real().filter(|p| self.inv.idle(p)).collect();
        // Con saber cuándo se abrió cada uno y lo que ocupan los olvidados, basta.
        let ready = self.inv.usage_known() && idle.iter().all(|p| self.inv.sized.contains(&p.id));
        let unused = if !ready {
            (looking.to_string(), lang.pick("Cuándo se abrió cada programa", "When each program was opened").to_string())
        } else if idle.is_empty() {
            (lang.pick("Nada", "Nothing").to_string(), lang.pick("No hay programas olvidados", "There are no forgotten programs").to_string())
        } else {
            let bytes = worker::sum_bytes(idle.iter().filter_map(|p| self.inv.size(p)));
            (fmt_size(lang, bytes), lang.count(idle.len(), ("programa sin abrir desde hace meses", "programas sin abrir desde hace meses"), ("program not opened for months", "programs not opened for months")))
        };
        let clean = match self.cleanup.found() {
            None => (looking.to_string(), lang.pick("Restos y archivos temporales", "Leftovers and temporary files").to_string()),
            Some((0, 0)) => (lang.pick("Limpio", "Clean").to_string(), lang.pick("No hay sobras ni temporales", "No leftovers or temporary files").to_string()),
            Some((bytes, 0)) => (fmt_size(lang, bytes), lang.pick("en archivos temporales", "in temporary files").to_string()),
            Some((0, ghosts)) => (lang.count(ghosts, ("programa", "programas"), ("program", "programs")), lang.pick(if ghosts == 1 { "que ya no está dejó cosas" } else { "que ya no están dejaron cosas" }, "gone, but left things").to_string()),
            Some((bytes, ghosts)) => (
                fmt_size(lang, bytes),
                lang.count(ghosts, ("programa que ya no está dejó cosas", "programas que ya no están dejaron cosas"), ("program that is gone left things", "programs that are gone left things")),
            ),
        };
        let boot = match self.startup.enabled() {
            None => (looking.to_string(), lang.pick("Lo que se abre solo", "What opens by itself").to_string()),
            Some(0) => (lang.pick("Nada", "Nothing").to_string(), lang.pick("Ningún programa se abre solo", "No program opens by itself").to_string()),
            Some(n) => (
                lang.count(n, ("programa", "programas"), ("program", "programs")),
                lang.pick(if n == 1 { "se abre solo al encender" } else { "se abren solos al encender" }, if n == 1 { "opens by itself at startup" } else { "open by themselves at startup" }).to_string(),
            ),
        };
        [
            Finding { icon: icons::LEAF, title: lang.pick("No los usas", "Not in use"), value: unused.0, detail: unused.1, go: Go::Idle },
            Finding { icon: icons::BROOM, title: lang.pick("Sobras y temporales", "Leftovers and temporary files"), value: clean.0, detail: clean.1, go: Go::Page(Page::Cleanup) },
            Finding { icon: icons::POWER, title: lang.pick("Arranca con Windows", "Starts with Windows"), value: boot.0, detail: boot.1, go: Go::Page(Page::Startup) },
        ]
    }
}

struct Finding {
    icon: &'static str,
    title: &'static str,
    value: String,
    detail: String,
    go: Go,
}

pub(super) fn draw(seed: u64, d: &Pose, s: &Soil, p: &Palette) -> Mesh {
    let mut m = Mesh::default();
    let warm = |c: Color32| c.lerp_to_gamma(p.accent.lerp_to_gamma(s.tip, 0.5), 0.45 * d.lit);
    // La raíz crece después de la mata.
    Roots::new(seed, d.depth, d.spread).paint(&mut m, d.foot + vec2(0.0, SEED), (d.grow - 0.15) / 0.85, warm(s.root), warm(s.tip), 1.0, d.feather);
    Plant { seed, vigor: d.vigor, height: d.height }.paint(&mut m, d.foot, d.sway, (d.grow * 1.6).min(1.0), s, d.feather);
    m
}

/// Nombre (hasta dos líneas) y tamaño, centrados bajo la punta de la raíz.
fn name_under(ui: &Ui, top: egui::Pos2, width: f32, name: &str, size: Option<&str>, alpha: f32, s: &Soil) {
    let mut job = LayoutJob::simple(kit::truncate_chars(name, 60), theme::strong(12.5), s.text, width);
    job.wrap.max_rows = 2;
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    let h = g.size().y;
    // Un poco de tierra detrás: las líneas de las capas no cruzan las letras.
    let mut back = Mesh::default();
    let c = s.layers[1].lerp_to_gamma(s.layers[2], 0.7).gamma_multiply(0.92 * alpha);
    disc(&mut back, top + vec2(0.0, h / 2.0 + 8.0), vec2(g.size().x / 2.0 + 20.0, h / 2.0 + 20.0), 0.0, c, c.gamma_multiply(0.0), 1.0);
    ui.painter().add(Shape::mesh(back));
    ui.painter().add(egui::epaint::TextShape::new(top, g, s.text).with_opacity_factor(alpha));
    if let Some(size) = size {
        ui.painter().text(top + vec2(0.0, h + 1.0), Align2::CENTER_TOP, size, theme::body(12.0), s.dim.gamma_multiply(alpha));
    }
}

fn finding(ui: &Ui, rect: Rect, i: usize, card: &Finding, s: &Soil, p: &Palette) -> Response {
    let resp = ui.interact(rect, egui::Id::unique("hallazgo").with(i), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {}, {}", card.title, card.value, card.detail)));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let painter = ui.painter();
    let base = s.layers[3].lerp_to_gamma(Color32::BLACK, if p.dark { 0.28 } else { 0.18 });
    painter.rect(rect, 15, base.lerp_to_gamma(s.layers[2], t * 0.8), Stroke::new(1.0, s.line.gamma_multiply(0.45 + 0.4 * t)), StrokeKind::Inside);
    let x = rect.left() + 18.0;
    let w = rect.width() - 58.0;
    painter.text(pos2(x + 8.0, rect.top() + 23.0), Align2::CENTER_CENTER, card.icon, theme::icon(17.0), s.dim);
    kit::text_fit(painter, pos2(x + 24.0, rect.top() + 23.0), Align2::LEFT_CENTER, card.title, theme::strong(13.5), s.dim, w - 6.0);
    kit::text_fit(painter, pos2(x, rect.top() + 53.0), Align2::LEFT_CENTER, &card.value, theme::display(23.0), s.text, w);
    kit::text_fit(painter, pos2(x, rect.top() + 81.0), Align2::LEFT_CENTER, &card.detail, theme::body(13.0), s.dim, rect.width() - 34.0);
    painter.text(pos2(rect.right() - 24.0 + 3.0 * t, rect.top() + 23.0), Align2::CENTER_CENTER, icons::ARROW_RIGHT, theme::icon(17.0), s.dim.lerp_to_gamma(s.text, t));
    if resp.has_focus() {
        painter.rect_stroke(rect, 15, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mas_grande_mas_hondo() {
        let mut last = 0.0;
        for mb in [0u64, 1, 30, 99, 100, 101, 800, 5_000, 120_000, 9_000_000] {
            let d = depth(mb << 20);
            assert!(d > last && d < 700.0, "{mb} MB: {d}");
            last = d;
        }
    }
}
