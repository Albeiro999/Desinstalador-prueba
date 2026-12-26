//! Arranque: lo que se abre solo con Windows, con un interruptor que se puede deshacer.

use std::collections::HashSet;

use egui::{Align2, Context, Frame, Margin, Rect, RichText, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use raiz_core::startup::{StartupEntry, StartupSource};

use crate::app::{Confirm, Page, RaizApp, ToastKind};
use crate::i18n::{self, Lang, startup_source_label};
use crate::theme::{self, Palette};
use crate::{icons, kit, worker};

#[derive(Default)]
pub struct StartupState {
    entries: Option<Vec<StartupEntry>>,
    /// Los que se están cambiando ahora mismo.
    working: HashSet<String>,
    /// Cuántas veces se ha cambiado algo: una lista que se empezó a leer antes ya no vale.
    changes: u64,
    /// Llegó una lista mientras se cambiaba algo: hay que volver a leerla.
    again: bool,
    show_services: bool,
}

impl StartupState {
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Guarda la lista. Falso si hay que leerla otra vez, porque algo cambió mientras se leía.
    pub fn take(&mut self, changes: u64, list: Vec<StartupEntry>) -> bool {
        if !self.working.is_empty() {
            self.again = true;
            return true;
        }
        if changes != self.changes {
            return false;
        }
        self.entries = Some(list);
        true
    }

    /// Cuántos programas se abren solos y se podrían apagar: ni servicios, que no se ven, ni lo que es mejor dejar.
    pub fn enabled(&self) -> Option<usize> {
        self.entries.as_ref().map(|v| v.iter().filter(|e| e.enabled && !e.missing && !e.keep && !is_service(e)).count())
    }
}

fn is_service(e: &StartupEntry) -> bool {
    matches!(e.source, StartupSource::Service { .. })
}

enum Act {
    Refresh,
    Toggle(String),
    Program(String),
    Cleanup,
    Services,
}

impl RaizApp {
    pub fn set_startup(&mut self, id: &str, on: bool) {
        let Some(e) = self.startup.entries.iter().flatten().find(|e| e.id == id).cloned() else { return };
        if self.startup.working.insert(id.to_string()) {
            worker::set_startup(self.engine.clone(), self.tx.clone(), e, on);
        }
    }

    pub fn load_startup(&self) {
        worker::load_startup(self.engine.clone(), self.tx.clone(), self.startup.changes, self.inv.programs.clone());
    }

    pub fn on_startup_changed(&mut self, ctx: &Context, id: &str, on: bool, result: Result<(), String>) {
        self.startup.working.remove(id);
        self.startup.changes += 1;
        if self.startup.working.is_empty() && std::mem::take(&mut self.startup.again) {
            self.load_startup();
        }
        let entry = self.startup.entries.iter_mut().flatten().find(|e| e.id == id);
        crate::diary::startup(entry.as_ref().map_or(id, |e| &e.name), on, &result);
        match result {
            Ok(()) => {
                if let Some(e) = entry {
                    e.enabled = on;
                }
            }
            Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(self.lang, &e)),
        }
    }

    pub fn ui_startup(&mut self, ui: &mut Ui) {
        let mut act = None;
        kit::page(ui, 900.0, |ui| self.startup_page(ui, &mut act));
        match act {
            Some(Act::Refresh) => self.refresh(),
            Some(Act::Toggle(id)) => {
                let Some(e) = self.startup.entries.iter().flatten().find(|e| e.id == id) else { return };
                if e.enabled && e.keep {
                    self.confirm = Some(Confirm::StartupKeep { id, name: e.name.clone() });
                } else {
                    let on = !e.enabled;
                    self.set_startup(&id, on);
                }
            }
            Some(Act::Program(id)) => self.focus_program(&id),
            Some(Act::Cleanup) => self.page = Page::Cleanup,
            Some(Act::Services) => self.startup.show_services = !self.startup.show_services,
            None => {}
        }
    }

    fn startup_page(&self, ui: &mut Ui, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let sub = lang.pick("Lo que se abre solo al encender. Apagarlo no lo desinstala: se nota la próxima vez que enciendas y puedes volver atrás.", "What opens by itself at startup. Turning it off does not uninstall it: you will notice next time you start, and you can undo it.");
        kit::page_head(ui, lang.pick("Arranque", "Startup"), sub, |ui| {
            if kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a mirar (F5)", "Look again (F5)"), self.startup.entries.is_some()).clicked() {
                *act = Some(Act::Refresh);
            }
        });
        ui.add_space(18.0);
        let Some(all) = &self.startup.entries else {
            return kit::waiting(ui, lang.pick("Mirando lo que se abre solo…", "Looking at what opens by itself…"));
        };
        let pick = |f: &dyn Fn(&StartupEntry) -> bool| -> Vec<&StartupEntry> { all.iter().filter(|e| f(e)).collect() };
        let own = pick(&|e| !e.missing && !is_service(e) && !e.keep);
        let keep = pick(&|e| !e.missing && !is_service(e) && e.keep);
        let services = pick(&|e| !e.missing && is_service(e));
        let missing = pick(&|e| e.missing);
        if own.is_empty() && keep.is_empty() && services.is_empty() && missing.is_empty() {
            return kit::empty(ui, "arranque", lang.pick("Nada se abre solo", "Nothing opens by itself"), lang.pick("Al encender el equipo no se abre ningún programa por su cuenta.", "No program opens on its own when you start the computer."));
        }

        if !own.is_empty() {
            let on = own.iter().filter(|e| e.enabled).count();
            let head = match on {
                0 => lang.pick("Todos apagados", "All turned off").to_string(),
                n => lang.count(n, ("se abre solo", "se abren solos"), ("opens by itself", "open by themselves")),
            };
            section(ui, &head, "");
            self.startup_group(ui, &own, act);
            ui.add_space(26.0);
        }
        if !keep.is_empty() {
            section(ui, lang.pick("Mejor dejarlos encendidos", "Better left on"), lang.pick("Son de seguridad o de tu hardware: sonido, gráfica, antivirus.", "They belong to security or your hardware: sound, graphics, antivirus."));
            self.startup_group(ui, &keep, act);
            ui.add_space(26.0);
        }
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|e| e.name.as_str()).collect();
            let list = kit::truncate_chars(&names.join(", "), 160);
            Frame::new().fill(p.soft(p.warn)).corner_radius(12).inner_margin(Margin::symmetric(14, 9)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    kit::glyph(ui, icons::GHOST, theme::icon_fill(19.0), p.warn);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kit::btn(lang.pick("Ver en Limpieza", "See in Clean-up")).small().show(ui).clicked() {
                            *act = Some(Act::Cleanup);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                            let text = lang.fill("Ya no abren nada, porque su programa no está: {}.", "They no longer open anything, because their program is gone: {}.", &[&list]);
                            ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.0)).color(p.text)).wrap());
                        });
                    });
                });
            });
            ui.add_space(26.0);
        }
        if !services.is_empty() {
            let open = self.startup.show_services;
            let text = lang.count(services.len(), ("servicio trabaja por detrás", "servicios trabajan por detrás"), ("service works in the background", "services work in the background"));
            if fold_head(ui, &text, open).clicked() {
                *act = Some(Act::Services);
            }
            if open {
                kit::dim(ui, lang.pick("No abren ninguna ventana y sus programas los necesitan. Aquí solo se enseñan: se van al desinstalar su programa.", "They open no window and their programs need them. They are only shown here: they go away when you uninstall their program."));
                ui.add_space(8.0);
                self.startup_group(ui, &services, act);
            }
        }
    }

    fn startup_group(&self, ui: &mut Ui, list: &[&StartupEntry], act: &mut Option<Act>) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, e) in list.iter().enumerate() {
                self.startup_row(ui, e, i == 0, i + 1 == list.len(), act);
            }
        });
    }

    /// «Discord, arranca con Windows». Si se llaman igual dos cosas distintas, se añade desde
    /// dónde se abre cada una.
    fn switch_name(&self, e: &StartupEntry) -> String {
        let lang = self.lang;
        let name = lang.fill("{}, arranca con Windows", "{}, starts with Windows", &[&e.name]);
        let twin = self.startup.entries.iter().flatten().any(|x| x.id != e.id && !is_service(x) && x.name == e.name);
        if twin { format!("{name}, {}", startup_source_label(lang, &e.source)) } else { name }
    }

    fn startup_row(&self, ui: &mut Ui, e: &StartupEntry, first: bool, last: bool, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let prog = e.program.as_deref().and_then(|id| self.inv.get(id));
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        let state = if e.enabled { lang.pick("encendido", "on") } else { lang.pick("apagado", "off") };
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}, {state}", e.name)));
        let r = |b: bool| if b { 13 } else { 0 };
        let painter = ui.painter().clone();
        painter.rect_filled(rect, egui::CornerRadius { nw: r(first), ne: r(first), sw: r(last), se: r(last) }, p.card);
        if !first {
            painter.hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
        }
        let y = rect.center().y;
        kit::seed(&painter, Rect::from_center_size(pos2(rect.left() + 32.0, y), Vec2::splat(32.0)), prog.map_or(e.name.as_str(), |q| q.name.as_str()), prog.and_then(|q| self.inv.icons.get(&q.id)), p.dark);

        // ---- Atajo a su programa e interruptor, añadidos de izquierda a derecha
        let mut right = rect.right() - 16.0;
        let switch_slot = (!is_service(e)).then(|| Rect::from_center_size(pos2(right - 21.0, y), vec2(42.0, 24.0)));
        if let Some(slot) = switch_slot {
            right = slot.left() - 8.0;
        }
        if let Some(q) = prog {
            let slot = Rect::from_center_size(pos2(right - 17.0, y), Vec2::splat(34.0));
            let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(slot).id_salt((&e.id, 1)));
            if kit::icon_btn(&mut sub, icons::ARROW_SQUARE_OUT, &lang.fill("Ver {} en Programas", "See {} in Programs", &[&q.name]), true).clicked() {
                *act = Some(Act::Program(q.id.clone()));
            }
            right = slot.left();
        }
        if let Some(slot) = switch_slot {
            let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(slot).id_salt(&e.id));
            if self.startup.working.contains(&e.id) {
                sub.put(Rect::from_center_size(slot.center(), Vec2::splat(18.0)), egui::Spinner::new().size(18.0).color(p.accent));
            } else {
                let sw = kit::switch(&mut sub, e.enabled, true, &self.switch_name(e));
                kit::described(&sw, lang.fill("Arranque: {}", "Startup: {}", &[&startup_source_label(lang, &e.source)]));
                if sw.clicked() {
                    *act = Some(Act::Toggle(e.id.clone()));
                }
            }
        }

        // ---- Nombre, de quién es y desde dónde se abre
        let x = rect.left() + 60.0;
        let w = right - x - 14.0;
        kit::text_fit(&painter, pos2(x, y - 9.5), Align2::LEFT_CENTER, &e.name, theme::strong(14.5), if e.enabled { p.text } else { p.dim }, w);
        let facts = facts(lang, e, prog.map(|q| q.name.as_str()));
        kit::read(ui, Rect::from_min_size(pos2(x, y + 2.0), vec2(w.max(0.0), 16.0)), ("datos", &e.id), facts.replace(" · ", ", "));
        kit::text_fit(&painter, pos2(x, y + 10.0), Align2::LEFT_CENTER, &facts, theme::body(13.0), p.dim, w);
        let text = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
        if ui.rect_contains_pointer(text) && !e.command.is_empty() {
            // Qué se ejecuta exactamente, para quien quiera saberlo.
            ui.interact(text, ui.scope_id().with(("orden", &e.id)), Sense::hover()).on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(520.0);
                ui.label(RichText::new(kit::truncate_chars(&e.command, 400)).font(theme::mono(12.0)).color(p.dim));
            });
        }
    }
}

/// La línea de datos de una fila. «Apagado» va delante: es lo que no se puede perder si no cabe.
fn facts(lang: Lang, e: &StartupEntry, program: Option<&str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    if !e.enabled {
        out.push(lang.pick("Apagado", "Off"));
    }
    out.extend(program.filter(|n| !n.eq_ignore_ascii_case(&e.name)));
    out.extend(e.publisher.as_deref());
    if !is_service(e) {
        out.push(startup_source_label(lang, &e.source));
    }
    out.join(" · ")
}

fn section(ui: &mut Ui, title: &str, hint: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        kit::title(ui, title, 18.0);
        if !hint.is_empty() {
            kit::dim(ui, hint);
        }
    });
    ui.add_space(4.0);
}

/// Título que se pliega.
fn fold_head(ui: &mut Ui, text: &str, open: bool) -> egui::Response {
    let p = Palette::of(ui);
    let g = kit::galley(ui.painter(), text, theme::display(18.0), p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 30.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    ui.ctx().accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    let w = g.size().x;
    ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, p.text);
    let c = if resp.hovered() { p.text } else { p.dim };
    ui.painter().text(pos2(rect.left() + w + 17.0, rect.center().y), Align2::CENTER_CENTER, if open { icons::CARET_DOWN } else { icons::CARET_RIGHT }, theme::icon(16.0), c);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), 8, Stroke::new(2.0, p.info), egui::StrokeKind::Outside);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::Engine;

    #[test]
    fn lo_apagado_se_dice_con_palabras() {
        let e = Engine::demo();
        let mut x = e.startup_entries(&e.programs()).into_iter().find(|e| !is_service(e)).unwrap();
        for (lang, off) in [(Lang::Es, "Apagado · "), (Lang::En, "Off · ")] {
            x.enabled = true;
            let on = facts(lang, &x, None);
            assert!(on.ends_with(startup_source_label(lang, &x.source)) && !on.starts_with(off));
            x.enabled = false;
            assert_eq!(facts(lang, &x, None), format!("{off}{on}"));
        }
    }

    #[test]
    fn cuenta_solo_lo_que_se_abre() {
        let e = Engine::demo();
        let mut st = StartupState::default();
        assert_eq!(st.enabled(), None);
        let mut list = e.startup_entries(&e.programs());
        assert!(list.iter().any(is_service) && list.iter().any(|e| e.missing) && list.iter().any(|e| e.keep));
        assert!(st.take(0, list.clone()));
        let n = st.enabled().unwrap();
        assert!(n > 0 && n < list.len());
        list.iter_mut().for_each(|e| e.enabled = false);
        assert!(st.take(0, list));
        assert_eq!(st.enabled(), Some(0));
    }

    /// Una lista que se leyó antes de un cambio no lo deshace en la pantalla.
    #[test]
    fn una_lista_atrasada_no_pisa_un_cambio() {
        let e = Engine::demo();
        let list = e.startup_entries(&e.programs());
        let mut st = StartupState::default();
        assert!(st.take(0, list.clone()));
        let n = st.enabled();
        let off: Vec<StartupEntry> = list.into_iter().map(|e| StartupEntry { enabled: false, ..e }).collect();
        st.working.insert("x".into());
        assert!(st.take(0, off.clone()) && st.again, "se está cambiando algo: se deja para luego");
        assert_eq!(st.enabled(), n);
        st.working.clear();
        st.changes = 1;
        assert!(!st.take(0, off.clone()), "se leyó antes del cambio: hay que leerla otra vez");
        assert_eq!(st.enabled(), n);
        assert!(st.take(1, off));
        assert_eq!(st.enabled(), Some(0));
    }
}
