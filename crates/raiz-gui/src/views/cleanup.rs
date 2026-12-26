//! Limpieza: las sobras de programas que ya no están y los archivos temporales.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, Context, CursorIcon, Frame, Id, Margin, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::cleanup::{CleanOutcome, JunkGroup, JunkKind};
use raiz_core::model::{Confidence, LeftoverKind, ScanReport, ScanStage};

use crate::app::{Confirm, RaizApp, ToastKind};
use crate::i18n::{self, Lang, fmt_size, junk_label, stage_label};
use crate::kit::{self, Tick};
use crate::theme::{self, Palette};
use crate::views::review::{self, By, ReviewState};
use crate::worker::{self, JunkMsg, OrphanMsg};
use crate::icons;

#[derive(Default)]
pub struct CleanupState {
    /// Búsqueda en marcha: lo que llega de otra se ignora.
    id: u64,
    junk: Option<Vec<JunkGroup>>,
    orphans: Option<ScanReport>,
    kind: Option<JunkKind>,
    stage: Option<ScanStage>,
    review: ReviewState,
    /// Limpiando temporales: para pararlo, y lo liberado hasta ahora.
    cleaning: Option<(Arc<AtomicBool>, u64)>,
    removing: bool,
    cleaned: Option<CleanOutcome>,
}

impl CleanupState {
    /// Empieza otra búsqueda: lo de antes ya no vale.
    pub fn start(&mut self, id: u64) {
        *self = Self { id, cleaned: self.cleaned.take(), ..Self::default() };
    }

    pub fn busy(&self) -> bool {
        self.cleaning.is_some() || self.removing
    }

    /// (bytes marcados para quitar, programas que ya no están y dejaron algo).
    pub fn found(&self) -> Option<(u64, usize)> {
        let (junk, orphans) = (self.junk.as_ref()?, self.orphans.as_ref()?);
        let owners: HashSet<&str> = orphans.items.iter().filter(|i| i.confidence != Confidence::Low).filter_map(|i| i.owner.as_deref()).collect();
        let bytes = orphans.items.iter().filter(|i| i.selected).map(|i| i.size).chain(junk.iter().filter(|g| g.selected && g.busy.is_none()).map(|g| g.bytes));
        Some((worker::sum_bytes(bytes), owners.len()))
    }

    pub fn badge(&self, lang: Lang) -> Option<String> {
        self.found().filter(|(b, _)| *b >= 1 << 20).map(|(b, _)| fmt_size(lang, b))
    }

    fn picked(&self) -> impl Iterator<Item = &JunkGroup> {
        self.junk.iter().flatten().filter(|g| g.selected && g.busy.is_none())
    }

    fn picked_bytes(&self) -> u64 {
        worker::sum_bytes(self.picked().map(|g| g.bytes))
    }

    /// Título y texto de la pregunta antes de borrar temporales.
    pub fn confirm_text(&self, lang: Lang) -> (String, String) {
        let has = |k: JunkKind| self.picked().any(|g| g.kind == k);
        let mut text = lang.pick("Son archivos temporales y cachés: los programas los crean otra vez si los necesitan. Se borran para siempre.", "These are temporary files and caches: programs create them again when they need them. They are deleted permanently.").to_string();
        if has(JunkKind::RecycleBin) {
            text += lang.pick("\n\nTambién se vacía la papelera: mira antes si hay algo que quieras.", "\n\nThe Recycle Bin is emptied too: check first if there is anything you want.");
        }
        if has(JunkKind::TempDocuments) {
            text += lang.pick("\n\nLos documentos olvidados no se borran: se guardan por si acaso.", "\n\nThe forgotten documents are not deleted: they are kept just in case.");
        }
        (lang.fill("¿Limpiar {}?", "Clean {}?", &[&fmt_size(lang, self.picked_bytes())]), text)
    }
}

/// Qué es cada cosa y qué pasa al quitarla.
fn junk_hint(lang: Lang, k: JunkKind) -> &'static str {
    match k {
        JunkKind::UserTemp => lang.pick("Archivos de paso que nadie toca desde hace más de una semana.", "Temporary files nobody has touched for over a week."),
        JunkKind::WindowsTemp => lang.pick("Lo que Windows y los instaladores ya no usan.", "What Windows and installers no longer use."),
        JunkKind::TempDocuments => lang.pick("Pueden ser tuyos: mira qué hay. Si los quitas, se guardan por si acaso.", "They may be yours: have a look. If you remove them, they are kept just in case."),
        JunkKind::CrashReports => lang.pick("Copias de la memoria de cuando algo se cerró de golpe.", "Memory copies from when something crashed."),
        JunkKind::DriverSetups => lang.pick("Los controladores ya están instalados: esto es solo su instalador.", "The drivers are already installed: this is only their installer."),
        JunkKind::BrowserCache => lang.pick("Copias de páginas visitadas. No toca contraseñas ni marcadores.", "Copies of visited pages. Passwords and bookmarks are not touched."),
        JunkKind::AppCache => lang.pick("Copias que se vuelven a descargar solas.", "Copies that are downloaded again by themselves."),
        JunkKind::GpuCache => lang.pick("Se vuelven a crear solos: el primer rato de un juego puede ir a tirones.", "They are created again: a game may stutter for the first few minutes."),
        JunkKind::RecycleBin => lang.pick("Lo que ya tiraste.", "What you already threw away."),
    }
}

impl RaizApp {
    pub fn rescan_cleanup(&mut self) {
        if self.cleanup.busy() {
            return;
        }
        let id = self.next_id();
        self.cleanup.start(id);
        self.cleanup.cleaned = None;
        worker::scan_cleanup(self.engine.clone(), self.tx.clone(), id);
    }

    pub fn clean_junk(&mut self) {
        let groups: Vec<JunkGroup> = self.cleanup.picked().cloned().collect();
        if groups.is_empty() || self.cleanup.busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cleanup.cleaning = Some((cancel.clone(), 0));
        self.cleanup.cleaned = None;
        worker::clean_junk(self.engine.clone(), self.tx.clone(), self.cleanup.id, groups, cancel);
    }

    fn remove_orphans(&mut self) {
        let lang = self.lang;
        let Some(report) = self.cleanup.orphans.clone().filter(|_| !self.cleanup.busy()) else { return };
        let owners: HashSet<&str> = report.items.iter().filter(|i| i.selected).filter_map(|i| i.owner.as_deref()).collect();
        let name = match owners.len() {
            1 => owners.into_iter().next().unwrap_or_default().to_string(),
            n => lang.count(n, ("programa que ya no está", "programas que ya no están"), ("program that is gone", "programs that are gone")),
        };
        self.cleanup.removing = true;
        worker::remove_orphans(self.engine.clone(), self.tx.clone(), self.cleanup.id, name, report, self.settings.permanent_delete);
    }

    pub fn on_junk(&mut self, ctx: &Context, id: u64, msg: JunkMsg) {
        if id != self.cleanup.id {
            return;
        }
        let lang = self.lang;
        match msg {
            JunkMsg::Kind(k) => self.cleanup.kind = Some(k),
            JunkMsg::Found(g) => {
                self.cleanup.kind = None;
                self.cleanup.junk = Some(g);
            }
            JunkMsg::Freed(b) => {
                if let Some((_, freed)) = &mut self.cleanup.cleaning {
                    *freed = b;
                }
            }
            JunkMsg::Cleaned(res) => {
                self.cleanup.cleaning = None;
                self.cleanup.junk = None;
                crate::diary::junk(&res);
                match res {
                    Ok(out) => {
                        self.cleanup.cleaned = Some(out);
                        self.toast(ctx, ToastKind::Info, lang.fill("{} liberados.", "{} freed.", &[&fmt_size(lang, out.freed)]));
                    }
                    Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e)),
                }
            }
        }
    }

    pub fn on_orphans(&mut self, ctx: &Context, id: u64, msg: OrphanMsg) {
        if id != self.cleanup.id {
            return;
        }
        let lang = self.lang;
        match msg {
            OrphanMsg::Stage(s) => self.cleanup.stage = Some(s),
            OrphanMsg::Report(r) => {
                self.cleanup.stage = None;
                self.cleanup.orphans = Some(*r);
            }
            OrphanMsg::Removed(res) => {
                self.cleanup.removing = false;
                self.cleanup.orphans = None;
                crate::diary::orphans(&res);
                match res {
                    Ok(rec) => {
                        let failed = rec.failed().len();
                        let ok = rec.items.len() - failed;
                        let mut text = lang.count(ok, ("sobra quitada", "sobras quitadas"), ("leftover removed", "leftovers removed"));
                        if failed > 0 {
                            text += &lang.fill("; {} no se pudieron quitar", "; {} could not be removed", &[&failed]);
                        }
                        self.toast(ctx, if ok == 0 && failed > 0 { ToastKind::Error } else { ToastKind::Info }, text + ".");
                        // Se fue una entrada rota de la lista de programas: la lista cambia.
                        if rec.items.iter().any(|i| i.kind == LeftoverKind::UninstallEntry) {
                            self.inv.programs.retain(|p| p.registry_key.as_ref().is_none_or(|k| !rec.items.iter().any(|i| i.location.eq_ignore_ascii_case(&k.display()))));
                            self.inv.revision += 1;
                            self.home.settle();
                        }
                    }
                    Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e)),
                }
            }
        }
    }

    pub fn ui_cleanup(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        kit::page(ui, 900.0, |ui| {
            let mut again = false;
            let busy = self.cleanup.busy() || self.cleanup.junk.is_none() || self.cleanup.orphans.is_none();
            kit::page_head(ui, lang.pick("Limpieza", "Clean-up"), lang.pick("Lo que dejaron los programas que ya no están, y los archivos que ya nadie usa.", "What programs that are gone left behind, and files nobody uses any more."), |ui| {
                again = kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a buscar (F5)", "Search again (F5)"), !busy).clicked();
            });
            if again {
                self.rescan_cleanup();
            }
            ui.add_space(20.0);
            self.orphans_section(ui);
            ui.add_space(30.0);
            self.junk_section(ui);
        });
    }

    fn orphans_section(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let days = if self.settings.permanent_delete { 0 } else { self.settings.quarantine_days as usize };
        section(ui, icons::GHOST, lang.pick("Sobras de programas que ya no están", "Leftovers from programs that are gone"));
        if self.cleanup.removing {
            return working(ui, lang.pick("Quitando… antes se comprueba otra vez que nada haya vuelto a usarse.", "Removing… first it checks again that nothing is back in use."));
        }
        let stage = self.cleanup.stage;
        let Some(report) = self.cleanup.orphans.as_mut() else {
            let text = stage.map_or(lang.pick("Buscando…", "Searching…").to_string(), |s| lang.fill("Buscando… {}", "Searching… {}", &[&stage_label(lang, s)]));
            return working(ui, &text);
        };
        if report.items.is_empty() {
            return clean(ui, lang.pick("Ningún programa ha dejado restos.", "No program left anything behind."));
        }
        if remove_list(ui, lang, report, &mut self.cleanup.review, days, true) {
            self.remove_orphans();
        }
    }

    fn junk_section(&mut self, ui: &mut Ui) {
        let (p, lang) = (Palette::of(ui), self.lang);
        section(ui, icons::BROOM, lang.pick("Archivos temporales y cachés", "Temporary files and caches"));
        if let Some((cancel, freed)) = &self.cleanup.cleaning {
            let stopping = cancel.load(Ordering::SeqCst);
            working(ui, &lang.fill("Limpiando… {} liberados", "Cleaning… {} freed", &[&fmt_size(lang, *freed)]));
            if kit::btn(if stopping { lang.pick("Parando…", "Stopping…") } else { lang.pick("Parar", "Stop") }).enabled(!stopping).show(ui).clicked() {
                cancel.store(true, Ordering::SeqCst);
            }
            return;
        }
        if let Some(out) = self.cleanup.cleaned {
            let mut text = lang.fill("{} liberados.", "{} freed.", &[&fmt_size(lang, out.freed)]);
            if out.kept > 0 {
                text += &lang.fill(" {} de documentos guardados por si acaso, en Historial.", " {} of documents kept just in case, in History.", &[&fmt_size(lang, out.kept)]);
            }
            if out.skipped > 0 {
                text.push(' ');
                text += &lang.count(out.skipped, ("archivo está en uso y se queda.", "archivos están en uso y se quedan."), ("file is in use and stays.", "files are in use and stay."));
            }
            kit::notice(ui, icons::CHECK_CIRCLE, p.accent, &text);
            ui.add_space(4.0);
        }
        let kind = self.cleanup.kind;
        let Some(groups) = self.cleanup.junk.as_mut() else {
            let text = kind.map_or(lang.pick("Buscando…", "Searching…").to_string(), |k| lang.fill("Buscando… {}", "Searching… {}", &[&junk_label(lang, k)]));
            return working(ui, &text);
        };
        if groups.is_empty() {
            return clean(ui, lang.pick("No hay nada que limpiar.", "There is nothing to clean."));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let last = groups.len() - 1;
        for (i, g) in groups.iter_mut().enumerate() {
            junk_row(ui, lang, g, i, i == 0, i == last);
        }
        ui.add_space(12.0);
        let bytes = self.cleanup.picked_bytes();
        let any = self.cleanup.picked().next().is_some();
        if kit::btn(&lang.fill("Limpiar {}", "Clean {}", &[&fmt_size(lang, bytes)])).icon(icons::BROOM).primary().enabled(any).show(ui).clicked() {
            self.confirm = Some(Confirm::CleanJunk);
        }
    }
}

/// La lista de lo que dejaron varios programas y el botón que lo quita. `days`: los que se guarda, 0
/// si se borra para siempre. `free`: nada está usando lo guardado. Devuelve si se pulsó.
pub(super) fn remove_list(ui: &mut Ui, lang: Lang, report: &mut ScanReport, st: &mut ReviewState, days: usize, free: bool) -> bool {
    let p = Palette::of(ui);
    review::list(ui, lang, report, st, By::Owner, true);
    let (n, bytes, permanent) = (report.selected_count(), report.selected_bytes(), days == 0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let text = if n == 0 { lang.pick("Quitar lo marcado", "Remove what is ticked").to_string() } else { lang.fill("Quitar {}", "Remove {}", &[&lang.count(n, ("cosa", "cosas"), ("thing", "things"))]) };
        let b = kit::btn(&text).icon(icons::SHOVEL).enabled(n > 0 && free);
        let go = (if permanent { b.danger() } else { b.primary() }).show(ui).clicked();
        let size = if bytes > 0 { format!("{} · ", fmt_size(lang, bytes)) } else { String::new() };
        ui.label(egui::RichText::new(size + &review::afterwards(lang, report, days)).font(theme::body(14.0)).color(if permanent { p.danger } else { p.dim }));
        go
    })
    .inner
}

pub(super) fn section(ui: &mut Ui, icon: &str, title: &str) {
    let p = Palette::of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::CENTER_CENTER, icon, theme::icon(20.0), p.dim);
    ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, title, theme::display(18.0), p.text);
    ui.add_space(4.0);
}

pub(super) fn working(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    ui.horizontal(|ui| {
        ui.set_min_height(48.0);
        ui.add(egui::Spinner::new().size(18.0).color(p.accent));
        ui.label(egui::RichText::new(text).font(theme::body(14.5)).color(p.dim));
    });
}

fn clean(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    Frame::new().fill(p.soft(p.accent)).corner_radius(12).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            kit::glyph(ui, icons::CHECK_CIRCLE, theme::icon_fill(19.0), p.accent);
            ui.label(egui::RichText::new(text).font(theme::body(14.5)).color(p.text));
        });
    });
}

fn junk_row(ui: &mut Ui, lang: Lang, g: &mut JunkGroup, i: usize, first: bool, last: bool) {
    let p = Palette::of(ui);
    let label = match &g.app {
        Some(app) => format!("{} · {app}", junk_label(lang, g.kind)),
        None => junk_label(lang, g.kind).to_string(),
    };
    let on = g.selected && g.busy.is_none();
    let size = fmt_size(lang, g.bytes);
    // La explicación pasa a dos líneas antes que cortarse.
    let (note, color) = match &g.busy {
        Some(app) => (lang.fill("Cierra {} para poder limpiarla.", "Close {} to clean it.", &[app]), p.warn),
        None => (junk_hint(lang, g.kind).to_string(), p.dim),
    };
    // 48 a la izquierda, 18 a la derecha y 14 antes del tamaño.
    let room = ui.available_width() - 80.0 - kit::galley(ui.painter(), size.as_str(), theme::strong(14.5), p.text).size().x;
    let note = kit::galley_rows(ui.painter(), &note, theme::body(13.0), color, room, 2);
    let line = note.rows.first().map_or(0.0, |r| r.height());
    let extra = note.size().y - line;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0 + extra), if g.busy.is_some() { Sense::hover() } else { Sense::click() });
    resp.widget_info(|| {
        let busy = g.busy.as_ref().map(|app| format!(", {}", lang.fill("Cierra {} para poder limpiarla.", "Close {} to clean it.", &[app])));
        WidgetInfo::selected(Role::CheckBox, g.busy.is_none(), on, format!("{label}, {size}{}", busy.unwrap_or_default()))
    });
    kit::described(&resp, junk_hint(lang, g.kind));
    let resp = if g.busy.is_none() { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let r = |b: bool| if b { 13 } else { 0 };
    let round = egui::CornerRadius { nw: r(first), ne: r(first), sw: r(last), se: r(last) };
    let hot = g.busy.is_none() && (resp.hovered() || resp.has_focus());
    let painter = ui.painter();
    painter.rect_filled(rect, round, if hot { p.card_hover } else { p.card });
    if !first {
        painter.hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
    }
    let y = rect.center().y;
    // Lo que no se puede limpiar ahora se atenúa sin transparencia: se sigue leyendo.
    let fade = |c: Color32| if g.busy.is_some() { p.dim } else { c };
    if g.busy.is_none() {
        kit::paint_tick(painter, pos2(rect.left() + 25.0, y), if on { Tick::On } else { Tick::Off }, resp.hovered(), &p);
    } else {
        painter.text(pos2(rect.left() + 25.0, y), Align2::CENTER_CENTER, icons::LOCK, theme::icon(17.0), p.warn);
    }
    let sr = painter.text(pos2(rect.right() - 18.0, y), Align2::RIGHT_CENTER, size, theme::strong(14.5), fade(p.text));
    let x = rect.left() + 48.0;
    let w = sr.left() - x - 14.0;
    kit::text_fit(painter, pos2(x, y - 9.5 - extra / 2.0), Align2::LEFT_CENTER, &label, theme::strong(14.5), fade(p.text), w);
    painter.galley(pos2(x, y + 10.0 - (extra + line) / 2.0), note, color);
    if resp.has_focus() {
        painter.rect_stroke(rect, round, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    if resp.clicked() {
        g.selected = !g.selected;
    }
    let tip = Rect::from_min_max(pos2(x, rect.top()), pos2(sr.left(), rect.bottom()));
    if !g.items.is_empty() && ui.rect_contains_pointer(tip) {
        // De qué carpetas sale, para quien quiera saberlo.
        ui.interact(tip, Id::unique("basura").with(i), Sense::hover()).on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(520.0);
            for it in g.items.iter().take(6) {
                ui.label(egui::RichText::new(kit::middle_truncate(&it.path, 80)).font(theme::mono(12.0)).color(p.dim));
            }
            if g.items.len() > 6 {
                ui.label(egui::RichText::new(lang.fill("y {} más", "and {} more", &[&lang.number(g.items.len() as u64 - 6)])).font(theme::body(12.5)).color(p.dim));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::Engine;

    #[test]
    fn cuentas_de_la_demo() {
        let e = Engine::demo();
        let mut st = CleanupState::default();
        assert_eq!(st.found(), None);
        st.junk = Some(e.junk(&|_| {}));
        st.orphans = Some(e.orphans(&|_| {}));
        let (bytes, ghosts) = st.found().unwrap();
        assert!(bytes > 1 << 20 && ghosts > 0);
        for lang in [Lang::Es, Lang::En] {
            assert!(st.badge(lang).is_some());
            assert!(st.confirm_text(lang).0.contains(&fmt_size(lang, st.picked_bytes())));
        }
        // Lo ocupado no cuenta ni se manda a limpiar.
        for g in st.junk.as_mut().unwrap() {
            g.selected = true;
            g.busy = Some("Chrome".into());
        }
        assert_eq!(st.picked().count(), 0);
        st.start(9);
        assert!(st.found().is_none() && !st.busy());
    }
}
