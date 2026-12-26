//! Asistente de desinstalación. A la izquierda, la planta y sus raíces, que aparecen según se
//! encuentran los restos y salen de la tierra al quitarlos; a la derecha, los pasos.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use egui::epaint::Mesh;
use egui::text::LayoutJob;
use egui::{Align, Align2, CentralPanel, Color32, Context, Frame, Key, Layout, Margin, Panel, Pos2, Rect, Response, RichText, Role, ScrollArea, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use raiz_core::engine::ExecuteOptions;
use raiz_core::model::*;
use raiz_core::platform::PROTECTION_OFF;
use raiz_core::quarantine::{ItemStatus, Record};

use crate::app::{Confirm, RaizApp, ToastKind, plant_seed};
use crate::garden::{Ground, Plant, Plot, Roots, Vigor, disc, sky};
use crate::i18n::{self, Category, Lang, fmt_size, stage_label};
use crate::kit;
use crate::rootmap::{RootMap, TwigLook, crumbs};
use crate::settings::Settings;
use crate::theme::{self, Palette, Soil};
use crate::views::review::{self, By, ReviewState};
use crate::worker::{self, BatchStatus, RunOpts, WizMsg, WizNote};
use crate::icons;

const STAGES: [ScanStage; 7] = [ScanStage::Files, ScanStage::Shortcuts, ScanStage::Registry, ScanStage::Classes, ScanStage::Services, ScanStage::Tasks, ScanStage::Finishing];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Su desinstalador y luego los restos.
    Normal,
    /// Sin su desinstalador.
    Forced,
    /// Solo mirar qué tiene repartido por el equipo.
    Look,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Prepare,
    RestorePoint,
    Uninstall,
    Scan,
    Review,
    /// El desinstalador acabó, pero el programa sigue ahí.
    StillThere,
    Done,
}

pub enum DoneState {
    Idle,
    Working,
    Restored(usize),
    Emptied(u64),
}

pub struct Wizard {
    pub id: u64,
    pub prog: Program,
    mode: Mode,
    step: Step,
    /// Cuándo empezó el paso (segundos de la interfaz).
    since: f64,
    anchors: Option<Anchors>,
    blockers: Vec<ProcessInfo>,
    closing: bool,
    can_silent: bool,
    silent: bool,
    /// Programa que hace la desinstalación por él (Steam...).
    launcher: Option<String>,
    restore_point: bool,
    cancel: Arc<AtomicBool>,
    note: Option<WizNote>,
    stage: Option<ScanStage>,
    report: Option<ScanReport>,
    review: ReviewState,
    executing: bool,
    exec_error: Option<String>,
    record: Option<Record>,
    done: DoneState,
    /// Se llegó a hacer algo: al salir hay que volver a mirar los programas.
    changed: bool,
    // ---- Dibujo
    roots: RootMap,
    vigor: Vigor,
    /// Hondura de la raíz de antes de buscar: lo que ocupa.
    depth: f32,
    last_born: f64,
    plot: Plot,
    /// Lo señalado en la lista o en el dibujo: sus raíces se iluminan.
    lit: Vec<String>,
    /// Lo que se ha quitado y cuándo se dio el tirón.
    pulled: Option<(f64, HashSet<String>)>,
}

impl Wizard {
    fn new(id: u64, prog: Program, settings: &Settings, mode: Mode, vigor: Vigor, now: f64) -> Self {
        Self {
            id,
            mode,
            step: if mode == Mode::Normal { Step::Prepare } else { Step::Scan },
            since: now,
            anchors: None,
            blockers: Vec::new(),
            closing: false,
            can_silent: false,
            silent: false,
            launcher: None,
            restore_point: settings.restore_point,
            cancel: Arc::new(AtomicBool::new(false)),
            note: None,
            stage: None,
            report: None,
            review: ReviewState::default(),
            executing: false,
            exec_error: None,
            record: None,
            done: DoneState::Idle,
            changed: false,
            roots: RootMap::new(plant_seed(&prog)),
            vigor,
            depth: how_deep(prog.estimated_size.unwrap_or(0)),
            last_born: 0.0,
            plot: Plot::default(),
            lit: Vec::new(),
            pulled: None,
            prog,
        }
    }

    /// ¿Se cortaría algo si se cierra ahora?
    pub fn busy(&self) -> bool {
        self.executing || matches!(self.step, Step::RestorePoint | Step::Uninstall) || matches!(self.done, DoneState::Working)
    }

    fn go(&mut self, step: Step, now: f64) {
        if self.step != step {
            self.step = step;
            self.since = now;
        }
    }

    /// Una raíz nueva, un poco después de la anterior: salen de una en una.
    fn sprout(&mut self, cat: Category, key: &str, now: f64) {
        let born = now.max(self.last_born + 0.014);
        let before = self.roots.len();
        self.roots.add(cat, key, born);
        if self.roots.len() > before {
            self.last_born = born;
        }
    }

    /// Cómo acabó, para la tanda de la que salió. `None`: el programa sigue ahí.
    fn outcome(&self) -> Option<BatchStatus> {
        // Al salir de la revisión el programa ya no está, salvo que se le buscara a mano.
        let over = self.step == Step::Done || (self.step == Step::Review && self.mode == Mode::Normal);
        let r = self.report.as_ref().filter(|_| over)?;
        let (mut freed, mut bytes, mut mine, mut records) = (r.uninstaller_bytes, 0, 0, Vec::new());
        // Lo que se devolvió vuelve a estar en su sitio.
        let rec = self.record.as_ref().filter(|_| !matches!(self.done, DoneState::Restored(_)));
        if let Some(rec) = rec {
            match self.done {
                DoneState::Emptied(b) => freed = freed.saturating_add(b),
                _ if rec.permanent => freed = freed.saturating_add(rec.bytes),
                _ if rec.personal => mine = rec.bytes,
                _ => {
                    bytes = rec.bytes;
                    records.push(rec.id.clone());
                }
            }
        }
        let failed: Vec<_> = rec.iter().flat_map(|r| r.failed()).map(|(place, why)| (place.to_string(), why.to_string())).collect();
        let count = rec.map_or(0, |r| r.items.len()) - failed.len();
        let rest = r.items.iter().filter(|i| rec.is_none() || !i.selected).cloned().collect();
        Some(BatchStatus::Done { count, later: rec.map_or(0, Record::at_restart), failed, bytes, mine, freed, rest, stays: r.stays(), records })
    }

    fn selected(&self) -> (usize, u64) {
        self.report.as_ref().map_or((0, 0), |r| (r.selected_count(), r.selected_bytes()))
    }
}

/// Lo que pide el usuario.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Close,
    Run,
    Kill,
    ShowWindow,
    /// «Ya terminó»: se deja de esperar y se busca.
    Skip,
    Force,
    Execute,
    Undo,
    Empty,
    Uninstall,
    /// Encender en Windows la protección del sistema.
    Protection,
    /// Abrir la carpeta con cosas del usuario que se irían con el programa.
    Folder,
}

impl RaizApp {
    pub fn start_wizard(&mut self, prog: Program, mode: Mode) {
        // Sin desinstalador no hay nada que preguntar: directo a buscar.
        let mode = if prog.is_broken && mode == Mode::Normal { Mode::Forced } else { mode };
        let id = self.next_id();
        let now = self.tx.now();
        let mut wz = Wizard::new(id, prog.clone(), &self.settings, mode, self.inv.vigor(&prog), now);
        if let Some(b) = self.inv.size(&prog) {
            wz.depth = how_deep(b);
        }
        self.wizard = Some(wz);
        worker::wiz_prepare(self.engine.clone(), self.tx.clone(), id, prog, mode != Mode::Normal);
    }

    pub fn on_wiz_msg(&mut self, ctx: &Context, wid: u64, msg: WizMsg) {
        let lang = self.lang;
        let now = ctx.input(|i| i.time);
        let select_medium = self.settings.select_medium;
        let Some(wz) = self.wizard.as_mut().filter(|w| w.id == wid) else { return };
        crate::diary::wizard(&wz.prog.name, &msg);
        let mut toast: Option<(ToastKind, String)> = None;
        let mut reload = false;
        let mut next: Option<Act> = None;
        match msg {
            WizMsg::Prepared { anchors, blockers, can_silent, launcher } => {
                wz.anchors = Some(*anchors);
                wz.blockers = blockers;
                wz.can_silent = can_silent;
                wz.launcher = launcher;
            }
            WizMsg::Blockers { list, error } => {
                wz.closing = false;
                wz.blockers = list;
                if let Some(e) = error.filter(|_| !wz.blockers.is_empty()) {
                    toast = Some((ToastKind::Error, lang.fill("No se pudo cerrar: {}", "Couldn't close it: {}", &[&i18n::reason(lang, &e)])));
                }
            }
            WizMsg::RestorePoint => wz.go(Step::RestorePoint, now),
            // Sin punto de restauración se sigue: lo que quita Raíz se puede devolver igual.
            WizMsg::RestorePointFailed(e) => toast = Some((ToastKind::Note, i18n::no_restore_point(lang, &e))),
            WizMsg::Uninstalling => wz.go(Step::Uninstall, now),
            WizMsg::NeedsAdmin { exe } => self.confirm = Some(Confirm::NeedsAdmin { exe }),
            WizMsg::Note(n) => wz.note = Some(n),
            WizMsg::Scanning => {
                wz.go(Step::Scan, now);
                wz.stage = None;
                wz.changed |= wz.mode != Mode::Look;
            }
            WizMsg::Stage(s) => wz.stage = Some(s),
            WizMsg::Found { kind, location } => wz.sprout(Category::of_kind(kind), &location, now),
            WizMsg::Report(mut r) => {
                if select_medium {
                    for it in r.items.iter_mut().filter(|i| i.confidence == Confidence::Medium && i.personal.is_none()) {
                        it.selected = true;
                    }
                }
                let here: HashMap<String, Category> = r.items.iter().map(|i| (i.location(), Category::of(i))).collect();
                wz.roots.retain(|k, cat| here.get(k) == Some(&cat));
                for it in &r.items {
                    wz.sprout(Category::of(it), &it.location(), now);
                }
                let empty = r.items.is_empty();
                if r.still_installed && wz.mode == Mode::Normal {
                    wz.go(Step::StillThere, now);
                } else {
                    wz.go(Step::Review, now);
                    if r.items.iter().any(|i| i.personal.is_some()) {
                        wz.review.open("Personal");
                    }
                    // Nada que revisar: se apunta en el historial y listo.
                    if empty && wz.mode != Mode::Look {
                        next = Some(Act::Execute);
                    }
                }
                wz.report = Some(*r);
            }
            WizMsg::Executed(res) => {
                wz.executing = false;
                match res {
                    Ok(rec) => {
                        let gone: HashSet<String> = rec.items.iter().filter(|i| matches!(i.status, ItemStatus::Done | ItemStatus::PendingReboot)).map(|i| i.location.clone()).collect();
                        wz.pulled = Some((now, gone));
                        wz.record = Some(rec);
                        wz.changed = true;
                        wz.go(Step::Done, now);
                        reload = true;
                    }
                    Err(e) => wz.exec_error = Some(e),
                }
            }
            WizMsg::Restored(res) => match res {
                Ok(rep) => {
                    wz.done = DoneState::Restored(rep.restored);
                    if let Some((_, gone)) = &mut wz.pulled {
                        gone.clear();
                    }
                    reload = true;
                    self.restore_notes(ctx, &rep);
                }
                Err(e) => {
                    wz.done = DoneState::Idle;
                    toast = Some((ToastKind::Error, i18n::fail(lang, &e)));
                }
            },
            WizMsg::Emptied(res) => match res {
                Ok(b) => {
                    wz.done = DoneState::Emptied(b);
                    reload = true;
                }
                Err(e) => {
                    wz.done = DoneState::Idle;
                    toast = Some((ToastKind::Error, i18n::fail(lang, &e)));
                }
            },
            WizMsg::WindowNotFound => toast = Some((ToastKind::Note, lang.pick("No encuentro ninguna ventana suya. Mira en la barra de tareas.", "I can't find any of its windows. Look at the taskbar.").into())),
        }
        if let Some((k, m)) = toast {
            self.toast(ctx, k, m);
        }
        if reload {
            worker::load_records(self.engine.clone(), self.tx.clone());
        }
        if let Some(act) = next {
            self.wiz_act(act, now);
        }
    }

    /// Respuesta a si se le dan permisos de administrador a su desinstalador.
    pub fn wiz_admin(&mut self, yes: bool) {
        let now = self.tx.now();
        let Some(wz) = self.wizard.as_mut() else { return };
        if yes {
            self.wiz_run(true);
        } else {
            wz.go(Step::StillThere, now);
        }
    }

    fn wiz_run(&mut self, admin: bool) {
        let Some(wz) = self.wizard.as_mut() else { return };
        let Some(anchors) = wz.anchors.clone() else { return };
        wz.changed = true;
        wz.note = None;
        wz.cancel = Arc::new(AtomicBool::new(false));
        // El punto de restauración se crea una sola vez.
        let restore_point = std::mem::take(&mut wz.restore_point) && !admin;
        let opts = RunOpts { silent: wz.silent && wz.can_silent, restore_point, admin };
        worker::wiz_run(self.engine.clone(), self.tx.clone(), wz.id, wz.prog.clone(), anchors, opts, wz.cancel.clone());
    }

    fn wiz_act(&mut self, act: Act, now: f64) {
        let (engine, tx) = (self.engine.clone(), self.tx.clone());
        let permanent = self.settings.permanent_delete;
        let Some(wz) = self.wizard.as_mut() else { return };
        match act {
            Act::Close => {
                wz.cancel.store(true, Ordering::SeqCst);
                // Salir de la revisión es dejarlo todo como está, pero el programa ya no está: se apunta.
                if wz.step == Step::Review && wz.mode == Mode::Normal && !wz.executing
                    && let Some(mut r) = wz.report.clone() {
                    r.items.iter_mut().for_each(|i| i.selected = false);
                    worker::wiz_execute(engine, tx, 0, wz.prog.clone(), r, ExecuteOptions { permanent, forced: false });
                }
                let (changed, end) = (wz.changed, wz.outcome());
                self.wizard = None;
                if let Some(b) = &mut self.batch {
                    b.back(end, now);
                }
                if changed {
                    self.reload_inventory();
                }
            }
            Act::Run => {
                wz.go(Step::Uninstall, now);
                self.wiz_run(false);
            }
            Act::Kill => {
                let Some(anchors) = wz.anchors.clone() else { return };
                wz.closing = true;
                let pids = wz.blockers.iter().map(|b| b.pid).collect();
                worker::wiz_kill(engine, tx, wz.id, wz.prog.clone(), anchors, pids);
            }
            Act::ShowWindow => worker::wiz_show_window(engine, tx, wz.id),
            Act::Skip => wz.cancel.store(true, Ordering::SeqCst),
            Act::Force => {
                let Some(anchors) = wz.anchors.clone() else { return };
                wz.mode = Mode::Forced;
                wz.report = None;
                wz.go(Step::Scan, now);
                worker::wiz_scan(engine, tx, wz.id, wz.prog.clone(), anchors, ScanMode::Forced);
            }
            Act::Execute => {
                let Some(report) = wz.report.clone() else { return };
                wz.executing = true;
                wz.exec_error = None;
                worker::wiz_execute(engine, tx, wz.id, wz.prog.clone(), report, ExecuteOptions { permanent, forced: wz.mode == Mode::Forced });
            }
            Act::Undo => {
                let Some(id) = wz.record.as_ref().map(|r| r.id.clone()) else { return };
                wz.done = DoneState::Working;
                worker::wiz_restore(engine, tx, wz.id, id);
            }
            Act::Empty => self.confirm = wz.record.as_ref().map(|r| Confirm::EmptyNow { bytes: r.bytes }),
            Act::Uninstall => {
                let prog = wz.prog.clone();
                self.wizard = None;
                self.uninstall(prog);
            }
            Act::Protection | Act::Folder => {}
        }
    }

    /// La enciende el usuario, en la ventana de Windows. Al volver a Raíz se mira otra vez.
    fn turn_on_protection(&mut self, ui: &Ui) {
        let (ctx, lang) = (ui.ctx().clone(), self.lang);
        match self.engine.p.sys.open_protection() {
            Ok(()) => self.toast(&ctx, ToastKind::Note, lang.pick("En la ventana que se abre, elige tu disco, pulsa «Configurar» y marca «Activar protección del sistema».", "In the window that opens, choose your drive, click “Configure” and tick “Turn on system protection”.")),
            Err(_) => self.toast(&ctx, ToastKind::Error, lang.pick("No se pudo abrir. Busca «Crear un punto de restauración» en el menú Inicio.", "Could not open it. Search for “Create a restore point” in the Start menu.")),
        }
    }

    /// Borra ya lo que se guardó al quitar este programa.
    pub fn wiz_empty(&mut self) {
        let Some(wz) = self.wizard.as_mut().filter(|w| matches!(w.done, DoneState::Idle)) else { return };
        let Some(id) = wz.record.as_ref().map(|r| r.id.clone()) else { return };
        wz.done = DoneState::Working;
        worker::wiz_empty(self.engine.clone(), self.tx.clone(), wz.id, id);
    }

    pub fn ui_wizard(&mut self, ui: &mut Ui) {
        let Some(mut wz) = self.wizard.take() else { return };
        let p = Palette::of(ui);
        let now = ui.input(|i| i.time);
        let side = side_width(ui.available_width());
        // Con poco ancho los márgenes también se estrechan: los botones tienen que caber.
        let margin = if side < 340.0 { 20 } else { 34 };
        Panel::left("tierra").exact_size(side).resizable(false).show_separator_line(false).frame(Frame::NONE).show(ui, |ui| self.soil_pane(ui, &mut wz, now));
        let mut act = None;
        let bar = Frame::new().fill(p.panel).inner_margin(Margin::symmetric(margin, 0));
        let height = bar_height(&wz);
        // Se reserva el sitio de la barra y se añade después del contenido: el tabulador va de
        // arriba abajo.
        let rest = ui.available_rect_before_wrap();
        let cut = rest.bottom() - height.unwrap_or(0.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest.with_max_y(cut)), |ui| {
            CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin { left: margin, right: if margin < 34 { 14 } else { 24 }, top: 20, bottom: 0 })).show(ui, |ui| {
                self.wiz_head(ui, &wz, &mut act);
                match wz.step {
                    Step::Prepare => self.prepare(ui, &mut wz, &mut act),
                    Step::RestorePoint | Step::Uninstall => self.running(ui, &wz, now, &mut act),
                    Step::Scan => self.scanning(ui, &wz),
                    Step::Review => self.reviewing(ui, &mut wz),
                    Step::StillThere => self.still_there(ui, &wz),
                    Step::Done => self.finished(ui, &wz),
                }
            });
        });
        if let Some(h) = height {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest.with_min_y(cut)), |ui| {
                Panel::bottom("acciones").exact_size(h).resizable(false).show_separator_line(false).frame(bar).show(ui, |ui| self.actions_bar(ui, &wz, &mut act));
            });
        }
        let quiet = matches!(wz.step, Step::Prepare | Step::StillThere | Step::Done) || wz.mode == Mode::Look;
        if quiet && !wz.busy() && self.confirm.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Act::Close);
        }
        // Las capturas de la demo recorren el asistente solas.
        if let Some(shot) = self.shot.as_ref().filter(|s| wz.step != Step::Done && (s.starts_with("wizard-run") || s.ends_with("done"))) {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            if shot.starts_with("wizard-run") && wz.step == Step::Prepare && wz.anchors.is_some() && wz.blockers.is_empty() {
                act = Some(Act::Run);
            }
            if shot.ends_with("done") && wz.step == Step::Review && !wz.executing && wz.record.is_none() && now - wz.since > 1.5 {
                act = Some(Act::Execute);
            }
        }
        self.wizard = Some(wz);
        match act {
            Some(Act::Protection) => self.turn_on_protection(ui),
            Some(Act::Folder) => {
                if let Some((dir, _)) = self.wizard.as_ref().and_then(|w| w.anchors.as_ref()?.yours.clone()) {
                    self.open_folder(ui.ctx(), &dir);
                }
            }
            Some(act) => self.wiz_act(act, now),
            None => {}
        }
    }

    // ------------------------------------------------------------ cabecera y barra de acciones

    fn wiz_head(&self, ui: &mut Ui, wz: &Wizard, act: &mut Option<Act>) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            if wz.mode == Mode::Look {
                // Sin llegar al botón de cerrar: si no cabe, en dos líneas.
                ui.scope(|ui| {
                    ui.set_max_width(ui.available_width() - 44.0);
                    kit::dim(ui, lang.pick("Solo mirar: aquí no se quita nada", "Just looking: nothing is removed here"));
                });
            } else {
                let names: &[&str] = match (wz.mode, lang) {
                    (Mode::Normal, Lang::Es) => &["Preparar", "Desinstalar", "Revisar", "Listo"],
                    (Mode::Normal, Lang::En) => &["Prepare", "Uninstall", "Review", "Done"],
                    (_, Lang::Es) => &["Buscar", "Revisar", "Listo"],
                    (_, Lang::En) => &["Search", "Review", "Done"],
                };
                let at = match wz.step {
                    Step::Prepare => 0,
                    Step::RestorePoint | Step::Uninstall | Step::StillThere => 1,
                    Step::Scan => names.len() - 3,
                    Step::Review => names.len() - 2,
                    Step::Done => names.len() - 1,
                };
                stepper(ui, names, at);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let free = !wz.executing && !matches!(wz.done, DoneState::Working);
                if kit::icon_btn(ui, icons::X, lang.pick("Cerrar esta pantalla", "Close this screen"), free).clicked() {
                    *act = Some(Act::Close);
                }
            });
        });
        ui.add_space(14.0);
    }

    fn actions_bar(&self, ui: &mut Ui, wz: &Wizard, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let mut put = |r: Response, a: Act| {
            if r.clicked() {
                *act = Some(a);
            }
        };
        ui.horizontal_centered(|ui| match wz.step {
            Step::Prepare => {
                let ready = wz.anchors.is_some() && !wz.closing;
                put(kit::btn(lang.pick("Desinstalar", "Uninstall")).icon(icons::TRASH).primary().enabled(ready).show(ui), Act::Run);
                put(kit::btn(lang.pick("Cancelar", "Cancel")).ghost().show(ui), Act::Close);
                if !wz.prog.is_store() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let r = kit::btn(lang.pick("Quitar sin su desinstalador", "Remove without its uninstaller")).short(lang.pick("Quitar sin él", "Remove without it")).ghost().small().enabled(ready).show(ui);
                        put(r.on_hover_text(lang.pick("Para cuando su desinstalador falla: Raíz busca todo lo suyo y lo quita", "For when its uninstaller fails: Raíz finds everything that belongs to it and removes it")), Act::Force);
                    });
                }
            }
            Step::Review if wz.mode == Mode::Look => {
                put(kit::btn(lang.pick("Desinstalar", "Uninstall")).icon(icons::TRASH).primary().show(ui), Act::Uninstall);
                put(kit::btn(lang.pick("Cerrar", "Close")).ghost().show(ui), Act::Close);
            }
            Step::Review => {
                if wz.executing {
                    ui.add(egui::Spinner::new().size(20.0).color(p.accent));
                    ui.label(RichText::new(lang.pick("Quitando…", "Removing…")).font(theme::strong(15.0)).color(p.text));
                    return;
                }
                let (n, bytes) = wz.selected();
                let permanent = self.settings.permanent_delete;
                let text = if n == 0 { lang.pick("Terminar sin quitar nada", "Finish without removing anything").to_string() } else { lang.fill("Quitar {}", "Remove {}", &[&lang.count(n, ("cosa", "cosas"), ("thing", "things"))]) };
                let b = kit::btn(&text);
                put(if n == 0 { b } else if permanent { b.icon(icons::TRASH).danger() } else { b.icon(icons::SHOVEL).primary() }.show(ui), Act::Execute);
                if n > 0 {
                    let days = if permanent { 0 } else { self.settings.quarantine_days as usize };
                    let after = wz.report.as_ref().map(|r| review::afterwards(lang, r, days)).unwrap_or_default();
                    let color = if permanent { p.danger } else { p.dim };
                    let mut text = if bytes > 0 { format!("{} · {after}", fmt_size(lang, bytes)) } else { after.clone() };
                    // Si no cabe de una vez, el total arriba y los días debajo.
                    if bytes > 0 && kit::galley(ui.painter(), text.as_str(), theme::body(14.0), color).size().x > ui.available_width() {
                        text = format!("{}\n{after}", fmt_size(lang, bytes));
                    }
                    ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.0)).color(color)).wrap());
                }
            }
            Step::StillThere => {
                put(kit::btn(lang.pick("Volver a intentarlo", "Try again")).icon(icons::ARROWS_CLOCKWISE).primary().show(ui), Act::Run);
                if !wz.prog.is_store() {
                    put(kit::btn(lang.pick("Quitar sin su desinstalador", "Remove without its uninstaller")).short(lang.pick("Quitar sin él", "Remove without it")).icon(icons::SHOVEL).show(ui), Act::Force);
                }
                put(kit::btn(lang.pick("Dejarlo", "Leave it")).ghost().show(ui), Act::Close);
            }
            Step::Done => {
                let working = matches!(wz.done, DoneState::Working);
                put(kit::btn(lang.pick("Listo", "Done")).icon(icons::CHECK).primary().enabled(!working).show(ui), Act::Close);
                let Some(rec) = wz.record.as_ref().filter(|r| !r.permanent && !r.id.is_empty() && matches!(wz.done, DoneState::Idle | DoneState::Working)) else { return };
                let mut back = kit::btn(lang.pick("Devolver los restos", "Put the leftovers back")).short(lang.pick("Devolver", "Put back")).ghost().enabled(!working);
                if rec.bytes == 0 || rec.personal {
                    put(back.show(ui), Act::Undo);
                    return;
                }
                let text = lang.fill("Borrar ya esos {} para siempre", "Delete those {} for good now", &[&fmt_size(lang, rec.bytes)]);
                // El corto se queda sin la cifra (está en la tarjeta de arriba), nunca sin el «para siempre».
                let short = lang.pick("Borrar para siempre", "Delete for good").to_string();
                // «Devolver» va antes y es el primero en acortarse: «para siempre» no se pierde si cabe.
                // Si no cabe ni así, «Devolver» solo cede lo que necesita el corto.
                let gap = ui.spacing().item_spacing.x;
                let full = kit::btn(&text).measure(ui);
                let fits = kit::btn(lang.pick("Devolver", "Put back")).measure(ui) + gap + full <= ui.available_width();
                back = back.leave(gap + if fits { full } else { kit::btn(&short).measure(ui) });
                put(back.show(ui), Act::Undo);
                put(kit::btn(&text).short(&short).enabled(!working).show(ui).on_hover_text(lang.pick("Los restos guardados ya no se podrán devolver.", "The leftovers kept can no longer be put back.")), Act::Empty);
            }
            _ => {}
        });
    }

    // ------------------------------------------------------------ pasos

    fn prepare(&self, ui: &mut Ui, wz: &mut Wizard, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let name = wz.prog.name.clone();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            kit::title(ui, &lang.fill("Desinstalar {}", "Uninstall {}", &[&kit::truncate_chars(&name, 80)]), 27.0);
            let mut facts: Vec<String> = Vec::new();
            facts.extend(wz.prog.publisher.clone());
            facts.extend(wz.prog.version.as_ref().map(|v| lang.fill("versión {}", "version {}", &[v])));
            facts.extend(self.inv.size(&wz.prog).map(|b| fmt_size(lang, b)));
            kit::dim(ui, facts.join("  ·  "));
            ui.add_space(12.0);

            // ---- Lo que hay que saber antes
            ui.spacing_mut().item_spacing.y = 10.0;
            if let Some(a) = wz.anchors.as_ref().filter(|a| !a.guests.is_empty()) {
                let names: Vec<&str> = a.guests.iter().take(4).map(|(_, n)| n.as_str()).collect();
                let more = a.guests.len() - names.len();
                let mut list = names.join(", ");
                if more > 0 {
                    list += &lang.fill(" y {} más", " and {} more", &[&more]);
                }
                kit::notice(ui, icons::WARNING, p.warn, &lang.fill("Dentro de su carpeta viven otros programas: {}. Su desinstalador puede llevárselos también.", "Other programs live inside its folder: {}. Its uninstaller may take them too.", &[&list]));
            }
            if let Some((_, kind)) = wz.anchors.as_ref().and_then(|a| a.yours.as_ref())
                && kit::offer(ui, icons::WARNING, p.warn, &i18n::yours_warning(lang, *kind, wz.prog.is_store()), lang.pick("Abrir carpeta", "Open folder"))
            {
                *act = Some(Act::Folder);
            }
            if wz.prog.is_runtime {
                kit::notice(ui, icons::PUZZLE_PIECE, p.warn, lang.pick("Es un componente que usan otros programas. Si lo quitas, alguno puede dejar de abrirse.", "It is a component other programs use. If you remove it, some may stop opening."));
            }
            if !wz.blockers.is_empty() {
                self.open_now(ui, wz, act);
            }

            // ---- Qué va a pasar
            ui.add_space(4.0);
            let first = match (&wz.launcher, wz.prog.is_store(), wz.silent && wz.can_silent) {
                (Some(l), ..) => lang.fill("{} lo desinstala: se abrirá su ventana y tendrás que confirmar ahí.", "{} uninstalls it: its window will open and you will have to confirm there.", &[l]),
                (_, true, _) => lang.pick("Windows quita la aplicación y borra lo que guardaba.", "Windows removes the app and deletes what it kept.").into(),
                (.., true) => lang.pick("Su propio desinstalador trabaja sin hacer preguntas.", "Its own uninstaller works without asking anything.").into(),
                _ => lang.pick("Se abre su propio desinstalador. Sigue sus pasos.", "Its own uninstaller opens. Follow its steps.").into(),
            };
            let last = if self.settings.permanent_delete {
                lang.pick("Tú eliges qué restos se quitan. Se borran para siempre.", "You choose which leftovers to remove. They are deleted permanently.").to_string()
            } else {
                lang.fill("Tú eliges qué restos se quitan, y se guardan {} por si acaso. El programa no: para volver a usarlo hay que instalarlo.", "You choose which leftovers to remove, and they are kept for {} just in case. The program is not: to use it again you have to install it.", &[&lang.count(self.settings.quarantine_days as usize, ("día", "días"), ("day", "days"))])
            };
            for (i, text) in [first, lang.pick("Raíz busca todo lo que haya dejado por el equipo.", "Raíz looks for everything it left around the computer.").into(), last].iter().enumerate() {
                let w = ui.available_width();
                let g = ui.painter().layout(text.clone(), theme::body(15.0), p.text, w - 44.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y.max(26.0)), Sense::hover());
                kit::read(ui, r, ("paso", i), format!("{}. {text}", i + 1));
                let c = pos2(r.left() + 13.0, r.top() + 13.0);
                ui.painter().circle_filled(c, 13.0, p.soft(p.accent));
                ui.painter().text(c, Align2::CENTER_CENTER, i + 1, theme::display(14.0), p.accent);
                ui.painter().galley(pos2(r.left() + 40.0, r.top() + 13.0 - g.rows.first().map_or(9.0, |x| x.height() / 2.0)), g, p.text);
            }

            // ---- Opciones
            ui.add_space(12.0);
            if wz.can_silent && wz.launcher.is_none() && !wz.prog.is_store() {
                kit::check_row(ui, &mut wz.silent, lang.pick("Sin preguntas", "No questions"), lang.pick("Su desinstalador trabaja solo, sin enseñar ventanas. Algunos borran también sus ajustes. Si se lleva cosas tuyas, como partidas o notas, Raíz las devuelve.", "Its uninstaller works on its own, without showing windows. Some also delete their settings. If it takes things of yours, such as saved games or notes, Raíz puts them back."));
            }
            match self.engine.no_restore_points() {
                None => {
                    kit::check_row(ui, &mut wz.restore_point, lang.pick("Crear antes un punto de restauración de Windows", "Create a Windows restore point first"), &i18n::restore_point_hint(lang, None));
                }
                Some(why) if wz.restore_point => {
                    ui.add_space(4.0);
                    let text = i18n::no_restore_point(lang, why);
                    if why != PROTECTION_OFF {
                        kit::notice(ui, icons::INFO, p.dim, &text);
                    } else if kit::offer(ui, icons::INFO, p.dim, &text, lang.pick("Encenderla…", "Turn it on…")) {
                        *act = Some(Act::Protection);
                    }
                }
                Some(_) => {}
            }
            ui.add_space(16.0);
            kit::follow_focus(ui);
        });
    }

    /// El programa está abierto: hay que cerrarlo antes.
    fn open_now(&self, ui: &mut Ui, wz: &Wizard, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let mut names: Vec<&str> = wz.blockers.iter().map(|b| b.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let shown = names.iter().take(4).copied().collect::<Vec<_>>().join(", ");
        Frame::new().fill(p.soft(p.warn)).corner_radius(12).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                kit::glyph(ui, icons::APP_WINDOW, theme::icon(20.0), p.warn);
                let w = ui.available_width() - 120.0;
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(lang.pick("Está abierto ahora mismo", "It is open right now")).font(theme::strong(14.5)).color(p.text));
                    ui.add(egui::Label::new(RichText::new(lang.fill("{}. Guarda lo que tengas a medias antes de cerrarlo.", "{}. Save your work before closing it.", &[&shown])).font(theme::body(13.5)).color(p.dim)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if wz.closing {
                        ui.add(egui::Spinner::new().size(20.0).color(p.warn));
                    } else if kit::btn(lang.pick("Cerrarlo", "Close it")).small().show(ui).clicked() {
                        *act = Some(Act::Kill);
                    }
                });
            });
        });
    }

    fn running(&self, ui: &mut Ui, wz: &Wizard, now: f64, act: &mut Option<Act>) {
        let lang = self.lang;
        let store = wz.prog.is_store();
        let silent = wz.silent && wz.can_silent;
        let (title, text) = match (wz.step, &wz.launcher) {
            (Step::RestorePoint, _) => (lang.pick("Creando un punto de restauración…", "Creating a restore point…").to_string(), lang.pick("Lo hace Windows y puede tardar un minuto. Después empieza la desinstalación.", "Windows does it and it may take a minute. Then the uninstall starts.").to_string()),
            (_, Some(l)) => (lang.fill("Confirma en {}", "Confirm in {}", &[l]), lang.fill("{} pide que confirmes en su ventana. Raíz espera a que el programa desaparezca y sigue solo.", "{} asks you to confirm in its window. Raíz waits for the program to go away and carries on by itself.", &[l])),
            _ if store || silent => (lang.pick("Desinstalando…", "Uninstalling…").to_string(), lang.pick("No hace falta que hagas nada. Puede tardar unos minutos.", "You don't need to do anything. It may take a few minutes.").to_string()),
            _ => (lang.pick("Sigue los pasos de su desinstalador", "Follow the steps of its uninstaller").to_string(), lang.pick("Se ha abierto en su propia ventana. Cuando termine, Raíz lo nota y busca lo que haya dejado.", "It opened in its own window. When it finishes, Raíz notices and looks for what it left behind.").to_string()),
        };
        kit::title(ui, &title, 27.0);
        kit::dim(ui, text);
        ui.add_space(14.0);
        // Un reloj que avanza dice que sigue vivo, y solo repinta una vez por segundo.
        let secs = (now - wz.since).max(0.0) as u64;
        ui.ctx().request_repaint_after(Duration::from_millis(1000 - ((now - wz.since).max(0.0).fract() * 1000.0) as u64));
        let p = Palette::of(ui);
        ui.horizontal(|ui| {
            kit::glyph(ui, icons::TIMER, theme::icon(20.0), p.accent);
            ui.label(RichText::new(format!("{}:{:02}", secs / 60, secs % 60)).font(theme::display(20.0)).color(p.text));
        });
        if wz.step == Step::Uninstall && !store {
            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                if !silent && kit::btn(lang.pick("Mostrar su ventana", "Show its window")).icon(icons::APP_WINDOW).show(ui).on_hover_text(lang.pick("Por si se ha quedado detrás de otra", "In case it is behind another one")).clicked() {
                    *act = Some(Act::ShowWindow);
                }
                if kit::btn(lang.pick("Ya terminó", "It has finished")).ghost().show(ui).on_hover_text(lang.pick("Deja de esperar y busca los restos ya", "Stop waiting and look for leftovers now")).clicked() {
                    *act = Some(Act::Skip);
                }
            });
        }
    }

    fn scanning(&self, ui: &mut Ui, wz: &Wizard) {
        let (p, lang) = (Palette::of(ui), self.lang);
        kit::title(ui, &lang.fill("Buscando las raíces de {}…", "Looking for the roots of {}…", &[&kit::truncate_chars(&wz.prog.name, 60)]), 27.0);
        kit::dim(ui, lang.count(wz.roots.len(), ("cosa encontrada", "cosas encontradas"), ("thing found", "things found")));
        self.scan_note(ui, wz);
        ui.add_space(14.0);
        let at = wz.stage.and_then(|s| STAGES.iter().position(|x| *x == s)).unwrap_or(0);
        for (i, s) in STAGES.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            let (icon, font, color, text) = match i.cmp(&at) {
                std::cmp::Ordering::Less => (icons::CHECK_CIRCLE, theme::icon_fill(18.0), p.accent, p.dim),
                std::cmp::Ordering::Equal => (icons::MAGNIFYING_GLASS, theme::icon(18.0), p.text, p.text),
                std::cmp::Ordering::Greater => (icons::MINUS, theme::icon(14.0), p.faint, p.faint),
            };
            let state = match i.cmp(&at) {
                std::cmp::Ordering::Less => lang.pick("hecho", "done"),
                std::cmp::Ordering::Equal => lang.pick("buscando ahora", "searching now"),
                std::cmp::Ordering::Greater => lang.pick("pendiente", "waiting"),
            };
            kit::read(ui, r, ("fase", i), format!("{}, {state}", stage_label(lang, *s)));
            ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::CENTER_CENTER, icon, font, color);
            ui.painter().text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, stage_label(lang, *s), if i == at { theme::strong(14.5) } else { theme::body(14.5) }, text);
        }
    }

    /// Lo que salió mal antes de llegar aquí, si algo salió mal.
    fn scan_note(&self, ui: &mut Ui, wz: &Wizard) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let text = match &wz.note {
            None => return,
            Some(WizNote::NoUninstaller) => lang.pick("No tiene desinstalador: Raíz busca y quita lo suyo.", "It has no uninstaller: Raíz finds and removes what belongs to it.").to_string(),
            Some(WizNote::UninstallFailed(e)) => lang.fill("Su desinstalador no se pudo abrir: {}", "Its uninstaller could not be opened: {}", &[&i18n::reason(lang, e)]),
            Some(WizNote::ScanFailed(e)) => lang.fill("La búsqueda se cortó: {}", "The search stopped: {}", &[&i18n::reason(lang, e)]),
        };
        ui.add_space(6.0);
        kit::notice(ui, icons::INFO, if matches!(wz.note, Some(WizNote::NoUninstaller)) { p.info } else { p.warn }, &text);
    }

    fn reviewing(&self, ui: &mut Ui, wz: &mut Wizard) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (mode, forced) = (wz.mode, wz.mode == Mode::Forced);
        let Some(report) = &wz.report else { return };
        let n = report.items.len();
        let bytes = worker::sum_bytes(report.items.iter().map(|i| i.size));
        let things = lang.count(n, ("cosa", "cosas"), ("thing", "things"));
        let name = kit::truncate_chars(&wz.prog.name, 60);
        let (title, sub) = match mode {
            _ if n == 0 && mode == Mode::Look => (lang.fill("{} no tiene raíces", "{} has no roots", &[&name]), lang.pick("Raíz no encuentra nada suyo en el equipo.", "Raíz finds nothing that belongs to it on the computer.").to_string()),
            Mode::Look => (lang.fill("Las raíces de {}", "The roots of {}", &[&name]), lang.fill("{} por el equipo que ocupan {}. Pasa el ratón por la lista o por el dibujo.", "{} around the computer taking up {}. Hover the list or the drawing.", &[&things, &fmt_size(lang, bytes)])),
            _ if n == 0 => (lang.pick("Sin restos", "No leftovers").to_string(), String::new()),
            _ if forced => (lang.fill("{} de {}", "{} from {}", &[&things, &name]), lang.pick("Lo marcado es suyo con seguridad. Quítalo y el programa desaparece.", "What is ticked surely belongs to it. Remove it and the program is gone.").to_string()),
            _ => (lang.fill("Ha dejado {}", "It left {}", &[&things]), lang.fill("{} se ha desinstalado, pero esto se ha quedado. Lo marcado es suyo con seguridad.", "{} has been uninstalled, but this stayed. What is ticked surely belongs to it.", &[&name])),
        };
        let exec_error = wz.exec_error.clone();
        let put_back = report.put_back().filter_map(|i| i.personal).max();
        let head = |ui: &mut Ui, wz: &Wizard| {
            kit::title(ui, &title, 25.0);
            if !sub.is_empty() {
                kit::dim(ui, sub.as_str());
            }
            self.scan_note(ui, wz);
            if let Some(kind) = put_back {
                ui.add_space(6.0);
                let text = lang.fill("Su desinstalador borró sin preguntar cosas tuyas ({}). Raíz las había guardado antes y las ha devuelto a su sitio.", "Its uninstaller deleted things of yours without asking ({}). Raíz had saved them first and put them back.", &[&i18n::personal_things(lang, kind)]);
                kit::notice(ui, icons::SHIELD_CHECK, p.accent, &text);
            }
            if let Some(e) = &exec_error {
                ui.add_space(6.0);
                kit::notice(ui, icons::WARNING_CIRCLE, p.danger, &lang.fill("No se pudo quitar: {}", "Could not remove it: {}", &[&i18n::reason(lang, e)]));
            }
            ui.add_space(10.0);
        };
        // Con la ventana baja la cabecera se desplaza con la lista: fija, casi no la dejaría ver.
        let short = ui.available_height() < 400.0;
        if !short {
            head(ui, wz);
        }
        let mut lit = Vec::new();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if short {
                ui.scope(|ui| {
                    ui.set_max_width(ui.available_width() - 10.0);
                    head(ui, wz);
                });
            }
            Frame::new().inner_margin(Margin { left: 0, right: 10, top: 2, bottom: 20 }).show(ui, |ui| {
                if let Some(report) = wz.report.as_mut() {
                    ui.add_enabled_ui(!wz.executing, |ui| lit = review::list(ui, lang, report, &mut wz.review, By::Category, mode != Mode::Look).hovered);
                }
                kit::follow_focus(ui);
            });
        });
        if lit != wz.lit {
            wz.lit = lit;
            ui.ctx().request_repaint();
        }
    }

    fn still_there(&self, ui: &mut Ui, wz: &Wizard) {
        let (p, lang) = (Palette::of(ui), self.lang);
        kit::title(ui, &lang.fill("{} sigue instalado", "{} is still installed", &[&kit::truncate_chars(&wz.prog.name, 60)]), 27.0);
        kit::dim(ui, lang.pick("Su desinstalador se cerró antes de terminar, o le dijiste que no. Raíz no ha tocado nada.", "Its uninstaller closed before finishing, or you told it not to. Raíz has not touched anything."));
        if let Some(WizNote::UninstallFailed(e)) = &wz.note {
            ui.add_space(8.0);
            kit::notice(ui, icons::WARNING_CIRCLE, p.danger, &i18n::fail(lang, e));
        }
        if !wz.prog.is_store() {
            ui.add_space(12.0);
            kit::dim(ui, lang.pick("Si su desinstalador falla siempre, Raíz puede quitarlo sin él.", "If its uninstaller always fails, Raíz can remove it without it."));
        }
    }

    fn finished(&self, ui: &mut Ui, wz: &Wizard) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let Some(rec) = &wz.record else { return };
        let name = kit::truncate_chars(&wz.prog.name, 60);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            kit::title(ui, &lang.fill("{} ya no está", "{} is gone", &[&name]), 29.0);
            let left = wz.report.as_ref().map_or(0, |r| r.items.iter().filter(|i| !i.selected).count());
            let (failed, later) = (rec.failed(), rec.at_restart() > 0);
            let size = fmt_size(lang, wz.report.as_ref().map_or(0, |r| r.left_bytes));
            let stays = match wz.report.as_ref().map_or(Stays::Nothing, |r| r.stays()) {
                Stays::Nothing => String::new(),
                Stays::OtherAccount => lang.fill("Ya no está en tu cuenta. Otra cuenta la usa: sus archivos ({}) siguen en el disco.", "It is gone from your account. Another one uses it: its files ({}) stay on the disk.", &[&size]),
                Stays::Files => lang.fill("Windows todavía guarda sus archivos ({}) en el disco.", "Windows still keeps its files ({}) on the disk.", &[&size]),
                Stays::Common => lang.pick("Se queda lo que puede usar otra cuenta de este equipo.", "What another account on this computer may use stays.").to_string(),
            };
            if !stays.is_empty() {
                kit::dim(ui, stays.as_str());
            }
            let sub = if !stays.is_empty() && left == 0 {
                String::new()
            } else if rec.items.is_empty() && left == 0 {
                lang.pick("Su desinstalador no ha dejado nada. Limpio de raíz.", "Its uninstaller left nothing behind. Clean down to the root.").to_string()
            } else if left > 0 {
                lang.fill("Se ha quedado lo que no marcaste: {}.", "What you did not tick stayed: {}.", &[&lang.count(left, ("cosa", "cosas"), ("thing", "things"))])
            } else if later || !failed.is_empty() || matches!(wz.done, DoneState::Restored(_)) {
                lang.pick("Para volver a usarlo hay que instalarlo otra vez.", "To use it again you have to install it again.").to_string()
            } else {
                lang.pick("Sin restos. Para volver a usarlo hay que instalarlo otra vez.", "No leftovers. To use it again you have to install it again.").to_string()
            };
            if !sub.is_empty() {
                kit::dim(ui, sub);
            }
            ui.add_space(18.0);

            // ---- Cuentas
            let direct = wz.report.as_ref().map_or(0, |r| r.uninstaller_bytes);
            let (freed, kept) = match wz.done {
                DoneState::Emptied(b) => (direct.saturating_add(b), 0),
                DoneState::Restored(_) => (direct, 0),
                _ if rec.permanent => (direct.saturating_add(rec.bytes), 0),
                _ => (direct, rec.bytes),
            };
            let mut list = Vec::new();
            if freed > 0 {
                list.push(kit::Figure { name: lang.pick("Liberado ya", "Freed now"), value: fmt_size(lang, freed), note: lang.pick("en tu disco", "on your disk").into(), color: p.accent });
            }
            if kept > 0 {
                let note = if rec.personal { lang.pick("tiene cosas tuyas: se queda hasta que lo vacíes tú", "has things of yours: it stays until you empty it").to_string() } else { lang.fill("se borra al abrir Raíz, desde el {}", "deleted when you open Raíz, from {} on", &[&i18n::fmt_day(lang, rec.created, self.settings.quarantine_days)]) };
                list.push(kit::Figure { name: lang.pick("Guardado por si acaso", "Kept just in case"), value: fmt_size(lang, kept), note, color: p.dim });
            }
            kit::figures(ui, &list);
            ui.add_space(16.0);

            // ---- Avisos
            ui.spacing_mut().item_spacing.y = 10.0;
            if let DoneState::Restored(n) = wz.done {
                kit::notice(ui, icons::ARROW_COUNTER_CLOCKWISE, p.info, &lang.count(n, ("resto ha vuelto a su sitio.", "restos han vuelto a su sitio."), ("leftover is back in place.", "leftovers are back in place.")));
            }
            if later {
                kit::notice(ui, icons::POWER, p.info, i18n::at_restart(lang));
            }
            super::failures(ui, lang, &failed);
        });
    }

    // ------------------------------------------------------------ dibujo

    fn soil_pane(&self, ui: &mut Ui, wz: &mut Wizard, now: f64) {
        let r = ui.max_rect();
        let (p, s, lang) = (Palette::of(ui), Soil::of(ui), self.lang);
        let f = kit::feather(ui);
        let still = ui.style().animation_time == 0.0;
        let painter = ui.painter().clone();
        let surface = r.top() + (r.height() * 0.33).clamp(190.0, 330.0);
        let x = r.center().x;
        let ground = Ground {
            rect: Rect::from_min_max(pos2(r.left(), surface), r.max),
            surface,
            bounds: vec![surface + (r.bottom() - surface) * 0.34, surface + (r.bottom() - surface) * 0.7],
            mounds: vec![x],
            seed: plant_seed(&wz.prog) ^ 5,
        };
        let mut air = Mesh::default();
        sky(&mut air, r, surface, p.bg.lerp_to_gamma(p.panel, 0.5), p.horizon());
        painter.add(Shape::mesh(air));
        let (soil, grass) = wz.plot.meshes(&ground, p.dark, f);
        painter.add(Shape::Mesh(soil));
        let foot = pos2(x, ground.top(x) + 2.0);
        let origin = foot + vec2(0.0, 44.0);
        wz.roots.fit(vec2(r.width() - 30.0, r.bottom() - origin.y - 44.0));

        // El tirón: tiembla, sale y se va hacia arriba con sus raíces.
        let t = wz.pulled.as_ref().map(|(at, _)| if still { 99.0 } else { (now - at) as f32 });
        let up = t.map_or(0.0, |t| ((t - 0.35) / 0.95).clamp(0.0, 1.0));
        let lift = -(up * up) * (origin.y - r.top() + wz.roots_height());
        let gone = up >= 1.0;
        let away = vec2(0.0, lift);
        let mut m = Mesh::default();
        if t.is_some_and(|t| t > 0.35) {
            // El hueco que deja.
            let k = up.min(1.0);
            disc(&mut m, foot + vec2(0.0, 7.0), vec2(22.0, 6.5) * k, 0.0, s.layers[3].lerp_to_gamma(Color32::BLACK, 0.35), s.layers[2], f);
        }
        let nothing = HashSet::new();
        let taken = wz.pulled.as_ref().map_or(&nothing, |(_, k)| k);
        if wz.step == Step::Done {
            wz.roots.paint(&mut m, origin, now, &|k| (!taken.contains(k)).then_some(TwigLook::Off), &s, &p, f);
            if !gone {
                wz.roots.paint(&mut m, origin + away, now, &|k| taken.contains(k).then_some(TwigLook::On), &s, &p, f);
            }
        } else {
            // Antes de buscar, una raíz tan honda como lo que ocupa; al buscar, las de verdad.
            let sketch = match wz.step {
                Step::Prepare | Step::RestorePoint | Step::Uninstall | Step::StillThere => 1.0,
                _ if still => 0.0,
                _ => 1.0 - ((now - wz.since) / 0.7).clamp(0.0, 1.0) as f32,
            };
            if sketch > 0.0 {
                let deep = (r.bottom() - origin.y - 60.0) * wz.depth;
                Roots::new(plant_seed(&wz.prog), deep, (r.width() * 0.21).min(112.0)).paint(&mut m, origin, 1.0, s.root.gamma_multiply(sketch), s.tip.gamma_multiply(sketch), 1.0, f);
                if sketch < 1.0 {
                    ui.ctx().request_repaint();
                }
            }
            let picked: Option<HashSet<String>> = wz.report.as_ref().filter(|_| wz.mode != Mode::Look).map(|r| r.items.iter().filter(|i| i.selected).map(Leftover::location).collect());
            let lit: HashSet<&str> = wz.lit.iter().map(String::as_str).collect();
            let look = |k: &str| {
                Some(if lit.contains(k) {
                    TwigLook::Lit
                } else if picked.as_ref().is_none_or(|s| s.contains(k)) {
                    TwigLook::On
                } else {
                    TwigLook::Off
                })
            };
            wz.roots.paint(&mut m, origin, if still { f64::MAX } else { now }, &look, &s, &p, f);
        }
        if !gone {
            let shake = t.filter(|t| *t < 0.5).map_or(0.0, |t| (t * 46.0).sin() * 0.32);
            Plant { seed: plant_seed(&wz.prog), vigor: wz.vigor, height: 128.0 }.paint(&mut m, foot + away, shake, 1.0, &s, f);
        }
        if let Some(t) = t {
            crumbs(&mut m, foot, plant_seed(&wz.prog), t - 0.35, &s, f);
        }
        painter.add(Shape::mesh(m));
        painter.add(Shape::Mesh(grass));
        if !gone {
            let side = 46.0;
            kit::seed(&painter, Rect::from_center_size(foot + vec2(0.0, 22.0) + away, Vec2::splat(side)), &wz.prog.name, self.inv.icons.get(&wz.prog.id), p.dark);
        }
        if t.is_some_and(|t| t < 1.8) || (!still && wz.roots.growing(now)) {
            ui.ctx().request_repaint();
        }

        // ---- Nombres de los grupos y rutas bajo el ratón
        if matches!(wz.step, Step::Scan | Step::Review) {
            let narrow = r.width() < NARROW_SOIL;
            let mut labels: Vec<_> = wz.roots.labels(origin).into_iter().collect();
            // De arriba abajo: el que choca con uno ya puesto baja.
            labels.sort_by(|a, b| a.2.y.total_cmp(&b.2.y));
            let mut placed = Vec::new();
            for (cat, n, at) in labels {
                let n = lang.number(n as u64);
                // Sin sitio para los nombres: el icono del grupo, el mismo que en la lista.
                if narrow { tag_caption(&painter, at, r, &n, cat.icon(), &s) } else { caption(&painter, at, r, &n, cat.label(lang), &s, &mut placed) }
            }
            let hit = ui.interact(r, egui::Id::unique("raices"), Sense::hover());
            hit.widget_info(|| WidgetInfo::labeled(Role::Image, true, lang.fill("Dibujo de {} con {} raíces", "Drawing of {} with {} roots", &[&wz.prog.name, &wz.roots.len()])));
            let over: Vec<String> = hit.hover_pos().and_then(|m| wz.roots.at(origin, m)).map(str::to_string).into_iter().collect();
            if let Some(k) = over.first() {
                let what = wz.report.as_ref().and_then(|r| r.items.iter().find(|i| i.location() == *k)).map(|i| i18n::kind_label(lang, i.kind));
                hit.on_hover_ui_at_pointer(|ui| {
                    ui.set_max_width(420.0);
                    if let Some(w) = what {
                        ui.label(RichText::new(w).font(theme::strong(13.5)).color(p.text));
                    }
                    ui.label(RichText::new(kit::middle_truncate(k, 120)).font(theme::mono(12.0)).color(p.dim));
                });
            }
            // Lo señalado en el dibujo se ilumina también (la lista manda cuando el ratón está en ella).
            if ui.rect_contains_pointer(r) && over != wz.lit {
                wz.lit = over;
                ui.ctx().request_repaint();
            }
        }
    }
}

impl Wizard {
    /// Lo que tienen que subir las raíces para perderse de vista.
    fn roots_height(&self) -> f32 {
        if self.roots.len() == 0 { 180.0 } else { 620.0 }
    }
}

/// Lo mínimo que necesita el lado de la derecha: la lista, los pasos y los botones.
const CONTENT: f32 = 420.0;
/// Por debajo de este ancho de tierra, los nombres de las raíces se montarían unos sobre otros.
const NARROW_SOIL: f32 = 300.0;

/// Ancho del panel de tierra. Con la ventana estrecha cede sitio a lo que hay que leer.
fn side_width(total: f32) -> f32 {
    (total * 0.42).clamp(340.0, 620.0).min((total - CONTENT).max(180.0))
}

/// Parte del hueco de tierra que baja la raíz de antes de buscar, según lo que ocupa.
fn how_deep(bytes: u64) -> f32 {
    (0.56 + (1.0 + bytes as f32 / 1_048_576.0).log10() * 0.1).min(1.0)
}

/// Alto de la barra de acciones; sin acciones no hay barra.
pub fn bar_height(wz: &Wizard) -> Option<f32> {
    match wz.step {
        Step::Prepare | Step::Review | Step::StillThere | Step::Done => Some(74.0),
        _ => None,
    }
}

/// Pasos del asistente: el actual en negrita, los hechos con una marca.
fn stepper(ui: &mut Ui, names: &[&str], at: usize) {
    let p = Palette::of(ui);
    let gs: Vec<_> = names.iter().enumerate().map(|(i, n)| kit::galley(ui.painter(), *n, if i == at { theme::strong(13.5) } else { theme::body(13.5) }, if i == at { p.text } else { p.dim })).collect();
    let text: f32 = gs.iter().map(|g| g.size().x).sum();
    // Deja sitio al botón de cerrar; si hace falta, los pasos se juntan.
    let gap = ((ui.available_width() - 44.0 - text) / (names.len() - 1) as f32).clamp(14.0, 34.0);
    let w: f32 = text + gap * (names.len() - 1) as f32;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}/{}: {}", at + 1, names.len(), names[at])));
    let mut x = r.left();
    for (i, g) in gs.into_iter().enumerate() {
        let w = g.size().x;
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, p.text);
        if i == at {
            ui.painter().hline(x..=x + w, r.bottom() + 1.0, Stroke::new(2.0, p.accent));
        }
        x += w;
        if i + 1 < names.len() {
            ui.painter().text(pos2(x + gap / 2.0, r.center().y), Align2::CENTER_CENTER, icons::CARET_RIGHT, theme::icon(12.0), p.faint);
        }
        x += gap;
    }
}

/// Cuántas cosas hay en un grupo y su icono, bajo su raíz: para la tierra estrecha.
fn tag_caption(painter: &egui::Painter, at: Pos2, r: Rect, n: &str, icon: &str, s: &Soil) {
    let (a, b) = (kit::galley(painter, icon, theme::icon(13.0), s.dim), kit::galley(painter, n, theme::display(14.0), s.text));
    let size = vec2(a.size().x + 3.0 + b.size().x, a.size().y.max(b.size().y));
    let top = pos2((at.x - size.x / 2.0).clamp(r.left() + 6.0, r.right() - size.x - 6.0), at.y.min(r.bottom() - size.y - 4.0));
    let c = s.layers[2].gamma_multiply(0.9);
    painter.rect_filled(Rect::from_min_size(top, size).expand2(vec2(4.0, 0.0)), 8, c);
    painter.galley(pos2(top.x, top.y + (size.y - a.size().y) / 2.0), a, s.dim);
    painter.galley(pos2(top.x + size.x - b.size().x, top.y + (size.y - b.size().y) / 2.0), b, s.text);
}

/// Cuántas cosas hay en un grupo y cómo se llama, bajo su raíz.
fn caption(painter: &egui::Painter, at: Pos2, r: Rect, n: &str, label: &str, s: &Soil, placed: &mut Vec<Rect>) {
    let line = |text: &str, font, color, rows| {
        let mut job = LayoutJob::simple(text.into(), font, color, 88.0);
        job.halign = Align::Center;
        job.wrap.max_rows = rows;
        painter.layout_job(job)
    };
    let (a, b) = (line(n, theme::display(15.0), s.text, 1), line(label, theme::body(11.5), s.dim, 2));
    let h = a.size().y + b.size().y;
    let wide = a.size().x.max(b.size().x);
    let spot = Rect::from_min_size(pos2(at.x.clamp(r.left() + 48.0, r.right() - 48.0) - wide / 2.0, at.y), vec2(wide, h));
    let spot = clear_of(spot, placed, r.bottom() - 4.0);
    placed.push(spot);
    let top = spot.center_top();
    let dy = a.size().y - 1.0;
    // Un poco de tierra detrás: ni raíces ni líneas cruzan las letras.
    let mut back = Mesh::default();
    let c = s.layers[1].lerp_to_gamma(s.layers[3], ((top.y - r.top()) / r.height()).clamp(0.0, 1.0)).gamma_multiply(0.86);
    disc(&mut back, top + vec2(0.0, h / 2.0), vec2(a.size().x.max(b.size().x) / 2.0 + 14.0, h / 2.0 + 10.0), 0.0, c, c.gamma_multiply(0.0), 1.0);
    painter.add(Shape::mesh(back));
    painter.galley(top, a, s.text);
    painter.galley(top + vec2(0.0, dy), b, s.dim);
}

/// Baja un rótulo hasta que no pise ninguno de los ya puestos, sin salirse por abajo.
fn clear_of(mut spot: Rect, placed: &[Rect], floor: f32) -> Rect {
    for _ in 0..=placed.len() {
        let Some(hit) = placed.iter().find(|p| p.intersects(spot)) else { break };
        spot = spot.translate(vec2(0.0, hit.bottom() + 1.0 - spot.top()));
    }
    spot.translate(vec2(0.0, (floor - spot.bottom()).min(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_rotulos_de_las_raices_no_se_pisan() {
        let at = |x, y| Rect::from_min_size(pos2(x, y), vec2(90.0, 32.0));
        let first = at(100.0, 500.0);
        let second = clear_of(at(140.0, 518.0), &[first], 640.0);
        assert!(!second.intersects(first) && second.top() > first.bottom());
        // El que no choca no se mueve, y ninguno se sale por abajo.
        assert_eq!(clear_of(at(300.0, 500.0), &[first], 640.0), at(300.0, 500.0));
        assert!(clear_of(at(300.0, 630.0), &[], 640.0).bottom() <= 640.0);
    }

    /// Lo que se le cuenta a la tanda de la que salió.
    #[test]
    fn como_acabo_el_que_se_hizo_aparte() {
        use raiz_core::quarantine::RecordItem;
        let thing = |id, selected| Leftover { id, kind: LeftoverKind::File, target: Target::Path { path: format!(r"C:\{id}"), is_dir: false }, confidence: Confidence::High, evidence: Vec::new(), size: 5, user_data: false, personal: None, selected, owner: None };
        let mut wz = Wizard::new(1, Program::default(), &Settings::default(), Mode::Normal, Vigor::Stump, 0.0);
        assert!(wz.outcome().is_none(), "sin empezar");
        wz.report = Some(ScanReport { items: vec![thing(1, true), thing(2, true), thing(3, false)], uninstaller_bytes: 100, ..ScanReport::default() });
        wz.step = Step::StillThere;
        assert!(wz.outcome().is_none(), "sigue instalado");

        // Cerrar la revisión es dejarlo todo: el programa ya no está y sus restos sí.
        wz.step = Step::Review;
        let look = |wz: &Wizard| {
            let Some(BatchStatus::Done { count, failed, bytes, mine, freed, rest, records, .. }) = wz.outcome() else { panic!("ya no está") };
            (count, failed.len(), bytes, mine, freed, rest.len(), records.len())
        };
        assert_eq!(look(&wz), (0, 0, 0, 0, 100, 3, 0));

        let item = |id: u32, status| RecordItem { kind: LeftoverKind::File, location: format!(r"C:\{id}"), size: 5, status };
        wz.record = Some(Record { id: "r".into(), items: vec![item(1, ItemStatus::Done), item(2, ItemStatus::Failed("en uso".into()))], bytes: 5, ..Record::default() });
        wz.step = Step::Done;
        assert_eq!(look(&wz), (1, 1, 5, 0, 100, 1, 1));
        wz.done = DoneState::Emptied(5);
        assert_eq!(look(&wz), (1, 1, 0, 0, 105, 1, 0));
        wz.done = DoneState::Restored(1);
        assert_eq!(look(&wz), (0, 0, 0, 0, 100, 3, 0), "lo devuelto vuelve a estar");
        // Lo del usuario no se vacía de una vez con lo de los demás.
        wz.done = DoneState::Idle;
        wz.record.as_mut().unwrap().personal = true;
        assert_eq!(look(&wz), (1, 1, 0, 5, 100, 1, 0));
        wz.record.as_mut().unwrap().permanent = true;
        assert_eq!(look(&wz), (1, 1, 0, 0, 105, 1, 0), "borrado para siempre: no está guardado");

        // Buscado a mano y cerrado sin quitar nada: el programa sigue ahí.
        wz.mode = Mode::Forced;
        wz.step = Step::Review;
        assert!(wz.outcome().is_none());
    }

    #[test]
    fn el_panel_de_tierra_cede_sitio() {
        // Letra muy grande en 900×620: la lista se queda con lo que necesita.
        assert!(643.0 - side_width(643.0) >= CONTENT);
        assert!(side_width(643.0) < NARROW_SOIL);
        // A tamaño normal, como siempre.
        for total in [900.0, 1240.0, 1600.0f32] {
            assert_eq!(side_width(total), (total * 0.42).clamp(340.0, 620.0), "{total}");
        }
    }

    #[test]
    fn los_pasos_caben_con_el_boton_de_cerrar() {
        // Lo que queda a la derecha en la ventana mínima con letra muy grande.
        let room = 643.0 - side_width(643.0) - 34.0;
        for names in [["Preparar", "Desinstalar", "Revisar", "Listo"], ["Prepare", "Uninstall", "Review", "Done"]] {
            kit::measure(room, |ui| {
                ui.horizontal(|ui| {
                    stepper(ui, &names, 2);
                    assert!(ui.min_rect().width() + 42.0 <= room, "{names:?}: {}", ui.min_rect().width());
                });
            });
        }
    }
}
