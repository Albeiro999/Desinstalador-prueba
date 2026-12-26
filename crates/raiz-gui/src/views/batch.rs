//! Varios programas seguidos, sin preguntar en cada uno. Cada planta sale de la tierra cuando su
//! programa ya no está.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::epaint::Mesh;
use egui::{Align, Align2, CentralPanel, Color32, Context, Frame, Id, Key, Layout, Margin, Panel, Rect, RichText, Role, ScrollArea, Sense, Shape, Stroke, TextureHandle, Ui, Vec2, WidgetInfo, pos2, vec2};
use raiz_core::model::{Confidence, Evidence, Leftover, Program, ScanReport, Stays};
use raiz_core::quarantine::Record;

use super::cleanup;
use super::home::{self, Pose, SEED};
use super::review::ReviewState;
use super::wizard::Mode;
use crate::app::{Confirm, RaizApp, ToastKind, plant_seed};
use crate::garden::{Ground, Plot, Vigor, disc, sky};
use crate::i18n::{self, Lang, fmt_size};
use crate::rootmap::crumbs;
use crate::theme::{self, Palette, Soil};
use crate::worker::{self, BatchControl, BatchMsg, BatchStatus};
use crate::{icons, kit};

/// Alto de la barra de acciones.
pub const BAR: f32 = 74.0;

struct Item {
    prog: Program,
    /// El inventario olvida los iconos de lo que se va.
    icon: Option<TextureHandle>,
    vigor: Vigor,
    bytes: u64,
    status: BatchStatus,
    /// Cuándo salió de la tierra (segundos de la interfaz).
    pulled: Option<f64>,
    drawn: Option<(Pose, Arc<Mesh>)>,
}

/// Lo que se guardó por si acaso, si se quiere liberar también.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    Yes,
    Emptying,
    Emptied,
}

/// Lo que Raíz no quita sola: no es seguro que sea suyo, o es del usuario. Lo decide él al acabar.
#[derive(Default)]
struct Rest {
    /// Lo de todos los programas junto. Cada cosa lleva su número y el nombre de quien la dejó.
    report: ScanReport,
    /// De qué programa de la tanda es cada número.
    whose: HashMap<u32, usize>,
    review: ReviewState,
    working: bool,
    /// Cuánto se ha quitado de una vez.
    gone: usize,
}

impl Rest {
    /// `tick`: el usuario quiere marcado también lo que «parece suyo».
    fn add(&mut self, i: usize, owner: &str, items: Vec<Leftover>, tick: bool) {
        for mut it in items {
            // Los números de cada búsqueda empiezan otra vez.
            it.id = self.whose.len() as u32;
            it.owner = Some(owner.to_string());
            it.selected = tick && it.confidence == Confidence::Medium && it.personal.is_none();
            self.whose.insert(it.id, i);
            self.report.items.push(it);
        }
    }

    fn is_empty(&self) -> bool {
        self.report.items.is_empty()
    }

    /// Cuánto se ha quedado de ese programa.
    fn of(&self, i: usize) -> usize {
        self.report.items.iter().filter(|it| self.whose.get(&it.id) == Some(&i)).count()
    }

    /// Lo marcado de cada programa, por separado.
    fn picked(&self, items: &[Item]) -> Vec<(usize, Program, Vec<Leftover>)> {
        let own = |i: usize| self.report.items.iter().filter(move |it| it.selected && self.whose.get(&it.id) == Some(&i)).cloned().collect::<Vec<_>>();
        items.iter().enumerate().map(|(i, it)| (i, it.prog.clone(), own(i))).filter(|(.., list)| !list.is_empty()).collect()
    }

    /// Título y explicación de lo que se ha quedado.
    fn text(&self, lang: Lang) -> (String, &'static str) {
        let n = self.report.items.len();
        let mine = self.report.items.iter().filter(|i| i.personal.is_some()).count();
        let title = if n == 1 { lang.pick("Se ha quedado 1 cosa", "1 thing stayed").to_string() } else { lang.fill("Se han quedado {} cosas", "{} things stayed", &[&lang.number(n as u64)]) };
        let why = match mine {
            0 if n == 1 => lang.pick("No es seguro que sea de este programa: Raíz no la quita sin que lo digas tú.", "It is not certain it belongs to this program: Raíz does not remove it unless you say so."),
            1 if n == 1 => lang.pick("Es tuya: Raíz no la quita sin que lo digas tú.", "It is yours: Raíz does not remove it unless you say so."),
            0 => lang.pick("No es seguro que sean de estos programas: Raíz no las quita sin que lo digas tú.", "It is not certain they belong to these programs: Raíz does not remove them unless you say so."),
            m if m == n => lang.pick("Son cosas tuyas: Raíz no las quita sin que lo digas tú.", "They are yours: Raíz does not remove them unless you say so."),
            _ => lang.pick("Son tuyas, o no es seguro que sean de estos programas: Raíz no las quita sin que lo digas tú.", "They are yours, or it is not certain they belong to these programs: Raíz does not remove them unless you say so."),
        };
        (title, why)
    }
}

/// Lo que se ha ganado.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sums {
    /// Liberado ya.
    freed: u64,
    /// Guardado por si acaso: caduca, y se puede vaciar de una vez.
    kept: u64,
    /// Guardado hasta que lo borre el usuario, porque es suyo.
    mine: u64,
}

pub struct BatchState {
    id: u64,
    items: Vec<Item>,
    rest: Rest,
    /// El que se está haciendo aparte, con el asistente encima.
    aside: Option<usize>,
    ctl: BatchControl,
    pub finished: bool,
    permanent: bool,
    kept: Kept,
    /// Creando antes el punto de restauración, o por qué no se pudo.
    point: Option<Result<(), String>>,
    plot: Plot,
    /// Fila a la que ya se movió la lista.
    seen: usize,
}

impl BatchState {
    /// El que toca ahora o, si no hay ninguno en marcha, el último que se hizo.
    fn current(&self) -> usize {
        let running = self.items.iter().position(|i| i.status.running());
        running.or_else(|| self.items.iter().rposition(|i| i.status != BatchStatus::Pending)).unwrap_or(0)
    }

    fn gone(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.status, BatchStatus::Done { .. })).count()
    }

    /// ¿Se cortaría algo si se cierra ahora?
    pub fn busy(&self) -> bool {
        !self.finished || self.rest.working
    }

    fn sums(&self) -> Sums {
        let mut s = Sums::default();
        for i in &self.items {
            if let BatchStatus::Done { bytes, mine, freed, .. } = i.status {
                s.freed = s.freed.saturating_add(freed);
                s.kept = s.kept.saturating_add(bytes);
                s.mine = s.mine.saturating_add(mine);
            }
        }
        if self.permanent || self.kept == Kept::Emptied { Sums { freed: s.freed.saturating_add(s.kept), kept: 0, ..s } } else { s }
    }

    /// Cómo va el programa `i`. `tick`: el usuario quiere marcado también lo que «parece suyo».
    fn put(&mut self, i: usize, mut s: BatchStatus, tick: bool, now: f64) {
        let Some(it) = self.items.get_mut(i) else { return };
        if let BatchStatus::Done { rest, .. } = &mut s {
            self.rest.add(i, &it.prog.name, std::mem::take(rest), tick);
            it.pulled = Some(now);
        }
        it.status = s;
    }

    /// Se cierra el asistente del que se hacía aparte. `s`: cómo acabó, si es que ya no está.
    pub fn back(&mut self, s: Option<BatchStatus>, now: f64) {
        if let (Some(i), Some(s)) = (self.aside.take(), s) {
            self.reopen();
            self.put(i, s, false, now);
        }
    }

    /// Lo de antes ya se vació: a partir de aquí se guarda otra vez.
    fn reopen(&mut self) {
        if self.kept != Kept::Emptied {
            return;
        }
        for it in &mut self.items {
            if let BatchStatus::Done { bytes, freed, records, .. } = &mut it.status {
                *freed = freed.saturating_add(std::mem::take(bytes));
                records.clear();
            }
        }
        self.kept = Kept::Yes;
    }

    /// El usuario ha quitado también algo de lo que se había quedado del programa `i`.
    fn removed(&mut self, i: usize, rec: &Record) {
        self.reopen();
        let bad: HashMap<&str, &str> = rec.failed().into_iter().collect();
        let done: HashSet<&str> = rec.items.iter().map(|x| x.location.as_str()).filter(|x| !bad.contains_key(x)).collect();
        let Rest { report, whose, gone, .. } = &mut self.rest;
        *gone += done.len();
        report.items.retain(|it| whose.get(&it.id) != Some(&i) || !done.contains(it.location().as_str()));
        if let Some(BatchStatus::Done { count, later, failed, bytes, mine, freed, records, .. }) = self.items.get_mut(i).map(|it| &mut it.status) {
            *count += done.len();
            *later += rec.at_restart();
            if rec.permanent {
                *freed = freed.saturating_add(rec.bytes);
            } else if rec.personal {
                *mine = mine.saturating_add(rec.bytes);
            } else {
                *bytes = bytes.saturating_add(rec.bytes);
                records.push(rec.id.clone());
            }
            // Lo que ya falló antes y ahora ha salido bien (o ha vuelto a fallar) no se repite.
            failed.retain(|(place, _)| !done.contains(place.as_str()) && !bad.contains_key(place.as_str()));
            failed.extend(bad.iter().map(|(place, why)| (place.to_string(), why.to_string())));
        }
    }

    /// Se vació lo guardado (o no se pudo).
    pub fn on_emptied(&mut self, ok: bool) {
        if self.kept == Kept::Emptying {
            self.kept = if ok { Kept::Emptied } else { Kept::Yes };
        }
    }
}

enum Act {
    Skip,
    Stop,
    Empty,
    /// Quitar lo marcado de lo que se ha quedado.
    Rest,
    Back,
    /// Hacer este aparte, con el asistente.
    Open(usize),
}

impl RaizApp {
    pub fn start_batch(&mut self) {
        // En el orden en que se ven en la lista.
        let progs: Vec<Program> = self.inv.programs.iter().filter(|p| self.list.checked.contains(&p.id) && !raiz_core::engine::is_self(p)).cloned().collect();
        self.list.checked.clear();
        if progs.is_empty() {
            return;
        }
        let id = self.next_id();
        let ctl = BatchControl::default();
        let item = |p: &Program| Item { icon: self.inv.icons.get(&p.id).cloned(), vigor: self.inv.vigor(p), bytes: self.inv.size(p).unwrap_or(0), prog: p.clone(), status: BatchStatus::Pending, pulled: None, drawn: None };
        let permanent = self.settings.permanent_delete;
        self.batch = Some(BatchState { id, items: progs.iter().map(item).collect(), rest: Rest::default(), aside: None, ctl: ctl.clone(), finished: false, permanent, kept: Kept::Yes, point: None, plot: Plot::default(), seen: 0 });
        worker::batch_run(self.engine.clone(), self.tx.clone(), id, progs, self.settings.restore_point, permanent, ctl);
    }

    pub fn on_batch_msg(&mut self, ctx: &Context, bid: u64, msg: BatchMsg) {
        let (now, lang, tick) = (self.tx.now(), self.lang, self.settings.select_medium);
        let mut toast = None;
        let Some(b) = self.batch.as_mut().filter(|b| b.id == bid) else { return };
        crate::diary::batch(&msg, |i| b.items.get(i).map(|x| x.prog.name.clone()));
        match msg {
            BatchMsg::RestorePoint => b.point = Some(Ok(())),
            BatchMsg::RestorePointFailed(e) => b.point = Some(Err(e)),
            BatchMsg::Item(i, s) => {
                b.point = b.point.take().filter(Result::is_err);
                b.put(i, s, tick, now);
            }
            BatchMsg::Finished => b.finished = true,
            BatchMsg::Rest(i, Ok(rec)) => b.removed(i, &rec),
            BatchMsg::Rest(_, Err(e)) => toast = Some((ToastKind::Error, i18n::fail(lang, &e))),
            BatchMsg::RestDone => {
                b.rest.working = false;
                if b.rest.gone > 0 {
                    toast = Some((ToastKind::Info, lang.count(b.rest.gone, ("cosa quitada.", "cosas quitadas."), ("thing removed.", "things removed."))));
                }
            }
        }
        if let Some((kind, text)) = toast {
            self.toast(ctx, kind, text);
        }
    }

    /// Borra ya lo que se guardó al quitar estos programas.
    pub fn batch_empty(&mut self) {
        let Some(b) = self.batch.as_mut().filter(|b| b.kept == Kept::Yes) else { return };
        b.kept = Kept::Emptying;
        let ids = b.items.iter().filter_map(|i| if let BatchStatus::Done { records, .. } = &i.status { Some(records) } else { None }).flatten().filter(|r| self.records.iter().any(|x| x.id == **r)).cloned().collect();
        worker::q_delete_all(self.engine.clone(), self.tx.clone(), ids);
    }

    pub fn ui_batch(&mut self, ui: &mut Ui) {
        let Some(mut b) = self.batch.take() else { return };
        let p = Palette::of(ui);
        // Al acabar, lo que se ha quedado necesita más sitio que las plantas.
        let still = ui.style().animation_time == 0.0;
        let flying = !still && b.items.iter().filter_map(|i| i.pulled).any(|at| self.tx.now() - at < 1.8);
        let low = ui.ctx().animate_bool_with_time(Id::unique(("hilera-baja", b.id)), b.finished && !b.rest.is_empty() && !flying, if still { 0.0 } else { 0.5 });
        let strip = strip_height(ui.available_height(), low);
        let mut act = None;
        Panel::top("plantas").exact_size(strip).resizable(false).show_separator_line(false).frame(Frame::NONE).show(ui, |ui| self.batch_garden(ui, &mut b));
        // La barra se añade después de la lista: el tabulador va de arriba abajo.
        let rest = ui.available_rect_before_wrap();
        let cut = rest.bottom() - BAR;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest.with_max_y(cut)), |ui| {
            CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin { left: 34, right: 20, top: 20, bottom: 0 })).show(ui, |ui| self.batch_list(ui, &mut b, &mut act));
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest.with_min_y(cut)), |ui| {
            Panel::bottom("acciones-varios").exact_size(BAR).resizable(false).show_separator_line(false).frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(34, 0))).show(ui, |ui| self.batch_bar(ui, &b, &mut act));
        });
        if !b.busy() && self.confirm.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Act::Back);
        }
        match act {
            Some(Act::Skip) => b.ctl.skip(),
            Some(Act::Stop) => b.ctl.stop(),
            Some(Act::Empty) => self.confirm = Some(Confirm::EmptyNow { bytes: b.sums().kept }),
            Some(Act::Rest) => {
                (b.rest.working, b.rest.gone) = (true, 0);
                worker::batch_rest(self.engine.clone(), self.tx.clone(), b.id, b.rest.picked(&b.items), b.permanent);
            }
            Some(Act::Back) => return self.reload_inventory(),
            Some(Act::Open(i)) => {
                // El asistente se pone encima. Al cerrarlo se vuelve aquí, con todo como estaba.
                let it = &b.items[i];
                let (prog, mode) = (it.prog.clone(), if it.status == BatchStatus::NoUninstaller { Mode::Forced } else { Mode::Normal });
                b.aside = Some(i);
                self.start_wizard(prog, mode);
            }
            None => {}
        }
        self.batch = Some(b);
    }

    fn batch_bar(&self, ui: &mut Ui, b: &BatchState, act: &mut Option<Act>) {
        let lang = self.lang;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if b.finished {
                let free = !b.rest.working;
                if kit::btn(lang.pick("Volver a la lista", "Back to the list")).icon(icons::CHECK).primary().enabled(free).show(ui).clicked() {
                    *act = Some(Act::Back);
                }
                let kept = b.sums().kept;
                if kept > 0 {
                    let text = if b.kept == Kept::Emptying { lang.pick("Vaciando…", "Emptying…").to_string() } else { lang.fill("Borrar ya esos {} para siempre", "Delete those {} for good now", &[&fmt_size(lang, kept)]) };
                    if kit::btn(&text).enabled(free && b.kept == Kept::Yes).show(ui).on_hover_text(lang.pick("Lo guardado de estos programas ya no se podrá devolver.", "What is kept from these programs can no longer be put back.")).clicked() {
                        *act = Some(Act::Empty);
                    }
                }
                return;
            }
            let stopping = b.ctl.stopping();
            let waiting = b.items.iter().any(|i| matches!(i.status, BatchStatus::Uninstalling | BatchStatus::Launcher(_)));
            if kit::btn(lang.pick("Saltar este", "Skip this one")).icon(icons::SKIP_FORWARD).enabled(waiting && !stopping).show(ui).on_hover_text(lang.pick("Deja este como esté y pasa al siguiente. Si su desinstalador sigue abierto, puedes terminarlo a mano.", "Leaves this one as it is and goes on to the next. If its uninstaller is still open, you can finish it by hand.")).clicked() {
                *act = Some(Act::Skip);
            }
            if kit::btn(if stopping { lang.pick("Parando…", "Stopping…") } else { lang.pick("Parar", "Stop") }).icon(icons::STOP).ghost().enabled(!stopping).show(ui).on_hover_text(lang.pick("Termina lo que está haciendo y no sigue con los demás.", "Finishes what it is doing and does not go on with the rest.")).clicked() {
                *act = Some(Act::Stop);
            }
        });
    }

    fn batch_list(&self, ui: &mut Ui, b: &mut BatchState, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (n, gone, at) = (b.items.len(), b.gone(), b.current());
        let Sums { freed, kept, mine } = b.sums();
        let later = b.finished && b.items.iter().any(|i| matches!(i.status, BatchStatus::Done { later: 1.., .. }));
        let (title, sub) = if !b.finished {
            (
                lang.fill("Desinstalando {} de {}", "Uninstalling {} of {}", &[&(at + 1), &n]),
                match &b.point {
                    Some(Ok(())) => lang.pick("Antes, un punto de restauración de Windows. Tarda un minuto…", "First, a Windows restore point. It takes a minute…"),
                    _ => lang.pick("Van uno detrás de otro. Puedes seguir usando el equipo.", "They go one after another. You can keep using the computer."),
                }
                .to_string(),
            )
        } else {
            let title = match gone {
                0 => lang.pick("No se ha quitado ninguno", "None was removed").to_string(),
                g if g == n => lang.count(g, ("programa ya no está", "programas ya no están"), ("program is gone", "programs are gone")),
                g => lang.fill("{} de {} programas ya no están", "{} of {} programs are gone", &[&g, &n]),
            };
            let sub = if !b.rest.is_empty() {
                lang.pick("Abajo decides qué hacer con lo que se ha quedado.", "Decide below what to do with what stayed.").to_string()
            } else if gone < n {
                lang.pick("Los que faltan puedes hacerlos aparte.", "You can do the remaining ones separately.").to_string()
            } else if b.items.iter().any(|i| matches!(&i.status, BatchStatus::Done { failed, .. } if !failed.is_empty())) {
                lang.pick("Algún resto no se pudo quitar: abajo está cuál y por qué.", "Some leftover could not be removed: see below which one and why.").to_string()
            } else {
                let stays = |s: &[Stays]| b.items.iter().any(|i| matches!(&i.status, BatchStatus::Done { stays, .. } if s.contains(stays)));
                if stays(&[Stays::Files, Stays::OtherAccount]) {
                    lang.pick("Windows todavía guarda los archivos de alguno.", "Windows still keeps the files of some of them.").to_string()
                } else if stays(&[Stays::Common]) {
                    lang.pick("Se queda lo que puede usar otra cuenta de este equipo.", "What another account on this computer may use stays.").to_string()
                } else if later {
                    lang.pick("Falta reiniciar Windows.", "Windows has to restart.").to_string()
                } else {
                    lang.pick("Limpio de raíz.", "Clean down to the root.").to_string()
                }
            };
            (title, sub)
        };
        kit::title(ui, &title, 27.0);
        kit::dim(ui, sub);
        ui.add_space(12.0);
        let point = b.point.as_ref().and_then(|r| r.as_ref().err()).map(|e| (icons::INFO, p.dim, i18n::no_restore_point(lang, e)));
        for (icon, color, text) in point.into_iter().chain(later.then(|| (icons::POWER, p.info, i18n::at_restart(lang).to_string()))) {
            // Tan ancho como las filas.
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width() - 14.0);
                kit::notice(ui, icon, color, &text);
            });
            ui.add_space(8.0);
        }
        // Al acabar es otra lista, desde arriba: lo primero es lo que se ha ganado.
        ScrollArea::vertical().id_salt(("tanda", b.id, b.finished)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 14.0);
            let held = kept.saturating_add(mine);
            if b.finished && freed.saturating_add(held) > 0 {
                let mut list = Vec::new();
                if freed > 0 {
                    list.push(kit::Figure { name: lang.pick("Liberado ya", "Freed now"), value: fmt_size(lang, freed), note: lang.pick("en tu disco", "on your disk").into(), color: p.accent });
                }
                if held > 0 {
                    let days = lang.count(self.settings.quarantine_days as usize, ("día", "días"), ("day", "days"));
                    let note = match (kept, mine) {
                        (_, 0) => lang.fill("se borra al abrir Raíz, pasados {}", "deleted when you open Raíz, after {}", &[&days]),
                        (0, _) => lang.pick("es tuyo: se queda hasta que lo borres tú, en Historial", "it is yours: it stays until you delete it, in History").to_string(),
                        _ => lang.fill("{}, y lo tuyo hasta que lo borres tú", "{}, and what is yours until you delete it", &[&days]),
                    };
                    list.push(kit::Figure { name: lang.pick("Guardado por si acaso", "Kept just in case"), value: fmt_size(lang, held), note, color: p.dim });
                }
                kit::figures(ui, &list);
                ui.add_space(12.0);
            }
            if b.finished && !b.rest.is_empty() {
                self.batch_rest(ui, b, act);
                ui.add_space(20.0);
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let (finished, working) = (b.finished, b.rest.working);
            for (i, it) in b.items.iter().enumerate() {
                let rect = batch_row(ui, lang, it, b.rest.of(i), i, finished, (!working).then_some(&mut *act));
                if i == at && !finished && b.seen != at {
                    b.seen = at;
                    ui.scroll_to_rect(rect.expand(30.0), None);
                }
            }
            if finished {
                let failed: Vec<(&str, &str)> = b.items.iter().filter_map(|i| if let BatchStatus::Done { failed, .. } = &i.status { Some(failed) } else { None }).flatten().map(|(place, why)| (place.as_str(), why.as_str())).collect();
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                super::failures(ui, lang, &failed);
            }
            ui.add_space(20.0);
            kit::follow_focus(ui);
        });
    }

    /// Lo que se ha quedado de todos, por programa: aquí se marca y se quita.
    fn batch_rest(&self, ui: &mut Ui, b: &mut BatchState, act: &mut Option<Act>) {
        let lang = self.lang;
        let (title, why) = b.rest.text(lang);
        cleanup::section(ui, icons::QUESTION, &title);
        kit::dim(ui, why);
        ui.add_space(8.0);
        if b.rest.working {
            return cleanup::working(ui, lang.pick("Quitando…", "Removing…"));
        }
        let days = if b.permanent { 0 } else { self.settings.quarantine_days as usize };
        ui.scope(|ui| {
            if cleanup::remove_list(ui, lang, &mut b.rest.report, &mut b.rest.review, days, b.kept != Kept::Emptying) {
                *act = Some(Act::Rest);
            }
        });
    }

    /// La hilera de plantas: la que toca se mueve, las hechas dejan su hueco.
    fn batch_garden(&self, ui: &mut Ui, b: &mut BatchState) {
        let r = ui.max_rect();
        let (p, s) = (Palette::of(ui), Soil::of(ui));
        let f = kit::feather(ui);
        let now = ui.input(|i| i.time);
        let still = ui.style().animation_time == 0.0;
        let painter = ui.painter().clone();
        let n = b.items.len().max(1) as f32;
        let surface = r.top() + r.height() * 0.45;
        let wide = r.width() - 80.0;
        let col = (wide / n).clamp(66.0, 150.0);
        let spare = col * n - wide;
        // Si no caben todas, la que toca queda en el centro.
        let shift = if spare > 0.0 { (col * (b.current() as f32 + 0.5) - wide / 2.0).clamp(0.0, spare) } else { spare / 2.0 };
        let shift = if still { shift } else { ui.ctx().animate_value_with_time(Id::unique("hilera"), shift, 0.7) };
        let xs: Vec<f32> = (0..b.items.len()).map(|i| r.left() + 40.0 - shift + col * (i as f32 + 0.5)).collect();
        let ground = Ground { rect: Rect::from_min_max(pos2(r.left(), surface), r.max), surface, bounds: vec![surface + (r.bottom() - surface) * 0.55], mounds: xs.clone(), seed: 23 };
        let mut air = Mesh::default();
        sky(&mut air, r, surface, p.bg.lerp_to_gamma(p.panel, 0.5), p.horizon());
        painter.add(Shape::mesh(air));
        let (soil, grass) = b.plot.meshes(&ground, p.dark, f);
        painter.add(Shape::Mesh(soil));

        let room = r.bottom() - surface - SEED - 12.0;
        let most = b.items.iter().map(|i| home::depth(i.bytes)).fold(1.0, f32::max);
        let mut seeds = Vec::new();
        for (it, &x) in b.items.iter_mut().zip(&xs) {
            if x < r.left() - col || x > r.right() + col {
                continue;
            }
            let foot = pos2(x, ground.top(x) + 2.0);
            let t = it.pulled.map(|at| if still { 99.0 } else { (now - at) as f32 });
            let up = t.map_or(0.0, |t| ((t - 0.35) / 0.8).clamp(0.0, 1.0));
            let away = vec2(0.0, -up * up * (r.height() + 90.0));
            if let Some(t) = t.filter(|t| *t > 0.3) {
                let mut hole = Mesh::default();
                disc(&mut hole, foot + vec2(0.0, 6.0), vec2(19.0, 5.5) * ((t - 0.3) * 4.0).min(1.0), 0.0, s.layers[3].lerp_to_gamma(Color32::BLACK, 0.35), s.layers[2], f);
                crumbs(&mut hole, foot, plant_seed(&it.prog), t - 0.35, &s, f);
                painter.add(Shape::mesh(hole));
                let k = ((t - 1.0) * 3.0).clamp(0.0, 1.0);
                painter.text(foot + vec2(0.0, 30.0), Align2::CENTER_CENTER, icons::CHECK_CIRCLE, theme::icon_fill(21.0), s.grass.lerp_to_gamma(s.text, 0.45).gamma_multiply(k));
            }
            if t.is_some_and(|t| t < 1.8) {
                ui.ctx().request_repaint();
            }
            if up >= 1.0 {
                continue;
            }
            let running = it.status.running() && !still;
            let sway = match t {
                Some(t) if t < 0.5 => (t * 46.0).sin() * 0.32,
                None if running => (now * 2.6).sin() as f32 * 0.13,
                _ => 0.0,
            };
            if running {
                let mut glow = Mesh::default();
                let k = 0.32 + 0.12 * (now * 2.6).cos() as f32;
                disc(&mut glow, foot + vec2(0.0, 18.0), Vec2::splat(44.0), 0.0, p.accent.gamma_multiply(k), Color32::TRANSPARENT, f);
                painter.add(Shape::mesh(glow));
            }
            let deep = room * (0.35 + 0.65 * home::depth(it.bytes) / most);
            let pose = Pose { foot: foot + away, depth: deep, spread: (col * 0.40).min(46.0), height: (surface - r.top() - 26.0).min(92.0), grow: 1.0, sway, lit: 0.0, vigor: it.vigor, dark: p.dark, feather: f };
            if it.drawn.as_ref().is_none_or(|(d, _)| *d != pose) {
                it.drawn = Some((pose, Arc::new(home::draw(plant_seed(&it.prog), &pose, &s, &p))));
            }
            if let Some((_, mesh)) = &it.drawn {
                painter.add(Shape::Mesh(mesh.clone()));
            }
            seeds.push((foot + vec2(0.0, 18.0) + away, it));
        }
        painter.add(Shape::Mesh(grass));
        for (c, it) in seeds {
            kit::seed(&painter, Rect::from_center_size(c, Vec2::splat(32.0)), &it.prog.name, it.icon.as_ref(), p.dark);
            if failed(&it.status) {
                painter.circle_filled(c + vec2(15.0, -14.0), 9.5, s.layers[2]);
                painter.text(c + vec2(15.0, -14.0), Align2::CENTER_CENTER, icons::WARNING_CIRCLE, theme::icon_fill(18.0), p.warn);
            }
        }
        let resp = ui.interact(r, Id::unique("hilera-dibujo"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, self.lang.fill("Dibujo: {} de {} plantas fuera de la tierra", "Drawing: {} of {} plants out of the ground", &[&b.gone(), &b.items.len()])));
    }
}

/// Alto de la hilera de plantas. Con la ventana baja cede sitio a la lista, y también (`low`, de 0 a
/// 1) cuando hay que decidir sobre lo que se ha quedado.
fn strip_height(total: f32, low: f32) -> f32 {
    // 74 de la barra de abajo y 220 de título y un par de filas.
    let most = (total - 294.0).max(140.0);
    let (full, small) = ((total * 0.36).clamp(214.0, 340.0).min(most), (total * 0.2).clamp(140.0, 190.0).min(most));
    egui::lerp(full..=small, low)
}

/// No salió: se puede intentar aparte.
fn failed(s: &BatchStatus) -> bool {
    matches!(s, BatchStatus::StillInstalled | BatchStatus::NoUninstaller | BatchStatus::NeedsAdmin | BatchStatus::Yours(_) | BatchStatus::Error(_))
}

/// `left`: cuánto se ha quedado de él.
fn status_text(lang: Lang, s: &BatchStatus, left: usize) -> String {
    match s {
        BatchStatus::Pending => lang.pick("Espera su turno", "Waiting its turn").into(),
        BatchStatus::Uninstalling => lang.pick("Desinstalando. Si abre una ventana, sigue sus pasos.", "Uninstalling. If it opens a window, follow its steps.").into(),
        BatchStatus::Launcher(who) => lang.fill("Confirma en la ventana de {}", "Confirm in the {} window", &[who]),
        BatchStatus::Scanning => lang.pick("Buscando lo que ha dejado…", "Looking for what it left…").into(),
        BatchStatus::Removing => lang.pick("Quitando sus restos…", "Removing its leftovers…").into(),
        BatchStatus::Done { count, failed, stays, rest, .. } => {
            let mut t = match stays {
                Stays::OtherAccount => lang.pick("Ya no está en tu cuenta. Otra la usa: sus archivos siguen en el disco.", "Gone from your account. Another one uses it: its files stay on the disk."),
                Stays::Files => lang.pick("Ya no está, pero Windows todavía guarda sus archivos.", "Gone, but Windows still keeps its files."),
                Stays::Common => lang.pick("Ya no está. Se queda lo que puede usar otra cuenta.", "Gone. What another account may use stays."),
                Stays::Nothing if *count == 0 && failed.is_empty() && left == 0 => lang.pick("Ya no está. No dejó nada.", "Gone. It left nothing."),
                Stays::Nothing => lang.pick("Ya no está.", "Gone."),
            }
            .to_string();
            if *count > 0 {
                t += &format!(" {}.", lang.count(*count, ("resto quitado", "restos quitados"), ("leftover removed", "leftovers removed")));
            }
            if !failed.is_empty() {
                t += &format!(" {}.", lang.count(failed.len(), ("no se pudo quitar", "no se pudieron quitar"), ("could not be removed", "could not be removed")));
            }
            match left {
                0 => {}
                1 => t += lang.pick(" Se ha quedado 1 cosa.", " 1 thing stayed."),
                n => t += &lang.fill(" Se han quedado {} cosas.", " {} things stayed.", &[&lang.number(n as u64)]),
            }
            if rest.iter().any(|i| i.evidence.contains(&Evidence::PutBack)) {
                t += lang.pick(" Su desinstalador borró cosas tuyas y Raíz las ha devuelto.", " Its uninstaller deleted things of yours and Raíz put them back.");
            }
            t
        }
        BatchStatus::StillInstalled => lang.pick("Sigue instalado: su desinstalador no llegó al final.", "Still installed: its uninstaller did not finish.").into(),
        BatchStatus::NoUninstaller => lang.pick("No tiene desinstalador. Raíz puede quitarlo sin él.", "It has no uninstaller. Raíz can remove it without one.").into(),
        BatchStatus::NeedsAdmin => lang.pick("Su desinstalador pide permisos de administrador: hazlo aparte.", "Its uninstaller asks for administrator permissions: do it separately.").into(),
        BatchStatus::Yours(k) => lang.fill("Se llevaría cosas tuyas: {}. Hazlo aparte.", "It would take things of yours: {}. Do it separately.", &[&i18n::personal_things(lang, *k)]),
        BatchStatus::Error(e) => i18n::fail(lang, e),
        BatchStatus::Skipped => lang.pick("Saltado", "Skipped").into(),
        BatchStatus::Cancelled => lang.pick("No se ha tocado", "Not touched").into(),
    }
}

/// Sin `act`, sus botones no se pueden pulsar.
fn batch_row(ui: &mut Ui, lang: Lang, it: &Item, left: usize, i: usize, finished: bool, act: Option<&mut Option<Act>>) -> Rect {
    let p = Palette::of(ui);
    let status = status_text(lang, &it.status, left);
    // Lo que ocupan la semilla y, a la derecha, la marca, la cifra o el botón.
    let taken = 60.0 + if failed(&it.status) && finished { 190.0 } else { 100.0 };
    let two = kit::galley(ui.painter(), status.as_str(), theme::body(13.0), p.dim).size().x > ui.available_width() - taken;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if two { 74.0 } else { 58.0 }), Sense::hover());
    resp.widget_info(|| {
        let size = match it.status {
            BatchStatus::Done { bytes, mine, freed, .. } if freed.saturating_add(bytes).saturating_add(mine) > 0 => format!(" {}", fmt_size(lang, freed.saturating_add(bytes).saturating_add(mine))),
            _ => String::new(),
        };
        WidgetInfo::labeled(Role::Label, true, format!("{}: {status}{size}", it.prog.name))
    });
    if !ui.is_rect_visible(rect) {
        return rect;
    }
    let painter = ui.painter().clone();
    if i > 0 {
        painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
    }
    let y = rect.center().y;
    let running = it.status.running();
    let quiet = matches!(it.status, BatchStatus::Pending | BatchStatus::Skipped | BatchStatus::Cancelled);
    kit::seed(&painter, Rect::from_center_size(pos2(rect.left() + 18.0, y), Vec2::splat(32.0)), &it.prog.name, it.icon.as_ref(), p.dark);

    // ---- A la derecha: cuánto se fue, o qué se puede hacer
    let mut right = rect.right() - 4.0;
    let mark = |icon: &str, c: Color32| painter.text(pos2(right - 10.0, y), Align2::CENTER_CENTER, icon, theme::icon_fill(20.0), c);
    match &it.status {
        s if s.running() => {
            // Pintado, no colocado: `put` movería el sitio de la fila siguiente.
            egui::Spinner::new().color(p.accent).paint_at(ui, Rect::from_center_size(pos2(right - 10.0, y), Vec2::splat(18.0)));
        }
        BatchStatus::Done { bytes, mine, freed, .. } => {
            mark(icons::CHECK_CIRCLE, p.accent);
            let total = freed.saturating_add(*bytes).saturating_add(*mine);
            if total > 0 {
                let t = painter.text(pos2(right - 30.0, y), Align2::RIGHT_CENTER, fmt_size(lang, total), theme::strong(14.5), p.text);
                right = t.left();
            }
        }
        s if failed(s) => {
            mark(icons::WARNING_CIRCLE, p.warn);
            if finished {
                let slot = Rect::from_min_max(pos2(right - 190.0, rect.top()), pos2(right - 30.0, rect.bottom()));
                let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(Layout::right_to_left(Align::Center)));
                let b = kit::btn(lang.pick("Hacerlo aparte", "Do it separately")).small().enabled(act.is_some()).show(&mut sub);
                kit::named(&b, lang.fill("Hacer {} aparte", "Do {} separately", &[&it.prog.name]));
                if let Some(act) = act.filter(|_| b.clicked()) {
                    *act = Some(Act::Open(i));
                }
                right = b.rect.left();
            }
        }
        _ => {}
    }
    if right > rect.right() - 30.0 {
        right = rect.right() - 30.0;
    }
    let x = rect.left() + 46.0;
    let w = right - x - 14.0;
    let up = if two { 8.0 } else { 0.0 };
    kit::text_fit(&painter, pos2(x, y - 9.5 - up), Align2::LEFT_CENTER, &it.prog.name, theme::strong(14.5), if quiet { p.dim } else { p.text }, w);
    let color = if matches!(it.status, BatchStatus::Launcher(_)) || failed(&it.status) { p.warn } else if running { p.text } else { p.dim };
    let g = kit::galley_rows(&painter, &status, theme::body(13.0), color, w, if two { 2 } else { 1 });
    let first = g.rows.first().map_or(0.0, |r| r.height());
    painter.galley(pos2(x, y + 10.0 - up - first / 2.0), g, color);
    if ui.rect_contains_pointer(Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()))) && matches!(it.status, BatchStatus::Error(_)) {
        resp.on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(420.0);
            ui.label(RichText::new(&status).font(theme::body(13.5)).color(p.text));
        });
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::model::{LeftoverKind, Personal, Target};
    use raiz_core::quarantine::{ItemStatus, RecordItem};

    fn state(list: Vec<BatchStatus>) -> BatchState {
        let items = list.into_iter().map(|status| Item { prog: Program::default(), icon: None, vigor: Vigor::Stump, bytes: 0, status, pulled: None, drawn: None }).collect();
        BatchState { id: 1, items, rest: Rest::default(), aside: None, ctl: BatchControl::default(), finished: true, permanent: false, kept: Kept::Yes, point: None, plot: Plot::default(), seen: 0 }
    }

    fn done(count: usize, bad: usize, freed: u64, bytes: u64) -> BatchStatus {
        BatchStatus::Done { count, later: 0, failed: vec![Default::default(); bad], bytes, mine: 0, freed, rest: Vec::new(), stays: Stays::Nothing, records: vec!["r".into()] }
    }

    #[test]
    fn cuentas_del_final() {
        let mut b = state(vec![done(1, 0, 100, 20), BatchStatus::Skipped, done(1, 0, u64::MAX, 5)]);
        assert_eq!(b.gone(), 2);
        assert_eq!(b.sums(), Sums { freed: u64::MAX, kept: 25, mine: 0 });
        // Solo cuenta como liberado cuando de verdad se vació.
        b.kept = Kept::Emptying;
        b.on_emptied(false);
        assert_eq!(b.sums().kept, 25);
        b.kept = Kept::Emptying;
        b.on_emptied(true);
        assert_eq!(b.sums().kept, 0);
    }

    #[test]
    fn las_plantas_dejan_sitio_a_la_lista() {
        // Ventana mínima con letra muy grande (443 puntos de alto): quedan al menos 220 para la lista.
        assert!(443.0 - BAR - strip_height(443.0, 0.0) >= 220.0);
        // A tamaño normal, como siempre.
        for total in [620.0, 800.0, 1000.0f32] {
            assert_eq!(strip_height(total, 0.0), (total * 0.36).clamp(214.0, 340.0), "{total}");
            // Cuando hay que decidir, la lista gana sitio.
            assert!(strip_height(total, 1.0) <= 190.0, "{total}");
        }
    }

    #[test]
    fn el_que_toca() {
        use BatchStatus::*;
        assert_eq!(state(vec![Pending, Pending]).current(), 0);
        assert_eq!(state(vec![Skipped, Scanning, Pending]).current(), 1);
        assert_eq!(state(vec![Skipped, StillInstalled, Pending]).current(), 1);
        assert_eq!(state(vec![]).current(), 0);
    }

    #[test]
    fn todos_los_estados_tienen_texto() {
        use BatchStatus::*;
        for s in [Pending, Uninstalling, Launcher("Steam".into()), Scanning, Removing, StillInstalled, NoUninstaller, NeedsAdmin, Yours(Personal::SavedGames), Error("x".into()), Skipped, Cancelled, done(0, 0, 0, 0)] {
            for lang in [Lang::Es, Lang::En] {
                assert!(!status_text(lang, &s, 1).is_empty());
            }
            assert!(!(s.running() && failed(&s)));
        }
        let say = |count, left, to: Stays| {
            let mut s = done(count, 0, 0, 0);
            if let Done { stays, .. } = &mut s {
                *stays = to;
            }
            status_text(Lang::Es, &s, left)
        };
        assert_eq!(say(0, 0, Stays::Nothing), "Ya no está. No dejó nada.");
        // Lo que no se quita porque no es seguro, o es del usuario, no se calla.
        assert_eq!(say(0, 1, Stays::Nothing), "Ya no está. Se ha quedado 1 cosa.");
        assert_eq!(say(2, 3, Stays::Nothing), "Ya no está. 2 restos quitados. Se han quedado 3 cosas.");
        // De una app de la Store no siempre se van sus archivos, y se dice aunque dejara algo más.
        assert_eq!(say(0, 0, Stays::Files), "Ya no está, pero Windows todavía guarda sus archivos.");
        assert_eq!(say(0, 0, Stays::Common), "Ya no está. Se queda lo que puede usar otra cuenta.");
        assert_eq!(say(1, 0, Stays::OtherAccount), "Ya no está en tu cuenta. Otra la usa: sus archivos siguen en el disco. 1 resto quitado.");
        // Lo que no se pudo quitar no se cuenta como quitado, ni se calla.
        assert_eq!(status_text(Lang::Es, &done(9, 2, 0, 0), 0), "Ya no está. 9 restos quitados. 2 no se pudieron quitar.");
        assert_eq!(status_text(Lang::Es, &done(0, 1, 0, 0), 0), "Ya no está. 1 no se pudo quitar.");
    }

    /// Lo que se queda de cada programa se junta en una lista, y al quitarlo se va de ella y suma.
    #[test]
    fn lo_que_se_queda_lo_decide_el_usuario() {
        let thing = |path: &str, confidence, personal| Leftover { id: 1, kind: LeftoverKind::File, target: Target::Path { path: path.into(), is_dir: false }, confidence, evidence: Vec::new(), size: 7, user_data: false, personal, selected: false, owner: None };
        let mut b = state(vec![done(1, 0, 100, 20), BatchStatus::Skipped, done(0, 0, 0, 0)]);
        for (i, it) in b.items.iter_mut().enumerate() {
            it.prog.name = format!("P{i}");
        }
        b.rest.add(0, "P0", vec![thing(r"C:\a", Confidence::Medium, None), thing(r"C:\partida", Confidence::High, Some(Personal::SavedGames))], true);
        b.rest.add(2, "P2", vec![thing(r"C:\b", Confidence::Medium, None), thing(r"C:\duda", Confidence::Low, None)], true);
        assert_eq!((b.rest.of(0), b.rest.of(1), b.rest.of(2)), (2, 0, 2));
        // Marcado solo lo que «parece suyo»: ni lo del usuario ni lo dudoso.
        let todo = b.rest.picked(&b.items);
        assert_eq!(todo.iter().map(|(i, p, r)| (*i, p.name.as_str(), r.iter().map(Leftover::location).collect::<Vec<_>>())).collect::<Vec<_>>(), [(0, "P0", vec![r"C:\a".to_string()]), (2, "P2", vec![r"C:\b".to_string()])]);
        assert_eq!(b.rest.text(Lang::Es), ("Se han quedado 4 cosas".into(), "Son tuyas, o no es seguro que sean de estos programas: Raíz no las quita sin que lo digas tú."));

        let rec = |path: &str, status| Record { id: "r2".into(), items: vec![RecordItem { kind: LeftoverKind::File, location: path.into(), size: 7, status }], bytes: 7, ..Record::default() };
        b.removed(0, &rec(r"C:\a", ItemStatus::Done));
        assert_eq!((b.rest.of(0), b.sums()), (1, Sums { freed: 100, kept: 27, mine: 0 }));
        assert_eq!(status_text(Lang::Es, &b.items[0].status, b.rest.of(0)), "Ya no está. 2 restos quitados. Se ha quedado 1 cosa.");
        // Lo que falla sigue en la lista para volver a intentarlo, y no se repite entre los fallos.
        for _ in 0..2 {
            b.removed(2, &Record { bytes: 0, ..rec(r"C:\b", ItemStatus::Failed("en uso".into())) });
        }
        assert_eq!(b.rest.of(2), 2);
        assert!(matches!(&b.items[2].status, BatchStatus::Done { count: 0, failed, .. } if failed.len() == 1), "{:?}", b.items[2].status);
        b.removed(2, &rec(r"C:\b", ItemStatus::Done));
        assert!(matches!(&b.items[2].status, BatchStatus::Done { count: 1, failed, .. } if failed.is_empty()), "{:?}", b.items[2].status);
        // Tras vaciar lo guardado, lo que se quita después se vuelve a guardar.
        b.kept = Kept::Emptied;
        assert_eq!(b.sums(), Sums { freed: 134, kept: 0, mine: 0 });
        b.removed(2, &rec(r"C:\duda", ItemStatus::Done));
        assert_eq!((b.sums(), b.rest.of(2)), (Sums { freed: 134, kept: 7, mine: 0 }, 0));
        // Lo del usuario no caduca ni se va al vaciar lo demás.
        b.removed(0, &Record { personal: true, ..rec(r"C:\partida", ItemStatus::Done) });
        assert_eq!((b.sums(), b.rest.is_empty()), (Sums { freed: 134, kept: 7, mine: 7 }, true));
        b.kept = Kept::Emptied;
        assert_eq!(b.sums(), Sums { freed: 141, kept: 0, mine: 7 });
        // Borrado para siempre no queda guardado en ninguna parte, sea de quien sea.
        b.removed(0, &Record { personal: true, permanent: true, ..rec(r"C:\otra", ItemStatus::Done) });
        assert_eq!(b.sums(), Sums { freed: 148, kept: 0, mine: 7 });
    }

    /// Lo que no salió se hace aparte, y al volver la tanda sigue ahí con lo suyo.
    #[test]
    fn al_volver_de_hacer_uno_aparte_sigue_todo() {
        let thing = |path: &str| Leftover { id: 0, kind: LeftoverKind::File, target: Target::Path { path: path.into(), is_dir: false }, confidence: Confidence::Medium, evidence: Vec::new(), size: 7, user_data: false, personal: None, selected: true, owner: None };
        let mut b = state(vec![done(1, 0, 100, 20), BatchStatus::StillInstalled]);
        b.rest.add(0, "P0", vec![thing(r"C:\a")], false);
        // Se cierra sin acabar: nada cambia.
        b.aside = Some(1);
        b.back(None, 1.0);
        assert_eq!((b.gone(), b.aside, b.rest.of(0)), (1, None, 1));
        // Se acaba: cuenta con los demás, y lo que no se marcó se suma a lo que se queda, sin marcar.
        b.aside = Some(1);
        let mut end = done(2, 0, 50, 5);
        if let BatchStatus::Done { rest, .. } = &mut end {
            rest.push(thing(r"C:\b"));
        }
        b.back(Some(end), 2.0);
        assert_eq!((b.gone(), b.rest.of(0), b.rest.of(1), b.sums()), (2, 1, 1, Sums { freed: 150, kept: 25, mine: 0 }));
        assert!(b.rest.picked(&b.items).is_empty());
        // Un asistente que no salió de aquí no toca nada.
        b.back(Some(BatchStatus::Skipped), 3.0);
        assert_eq!(b.gone(), 2);
    }
}
