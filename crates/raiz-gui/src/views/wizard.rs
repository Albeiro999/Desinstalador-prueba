//! Asistente de desinstalación: Preparar → Desinstalar → Buscar restos → Revisar → Listo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use egui::{Align, Align2, Color32, Context, FontId, Frame, Layout, Margin, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use raiz_core::model::*;
use raiz_core::quarantine::{ItemStatus, Record};

use crate::app::{RaizApp, ToastKind};
use crate::i18n::{self, Category, Key, Lang, fmt_size, t, tf};
use crate::settings::Settings;
use crate::theme::Palette;
use crate::widgets::{self, BtnStyle};
use crate::worker::{self, RunOpts, WizMsg, WizNote};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Step {
    Prepare,
    Uninstall,
    Scan,
    Review,
    Done,
}

pub enum DoneState {
    Idle,
    Working,
    Restored(usize),
    Emptied(u64),
    Error(String),
}

pub struct Wizard {
    pub id: u64,
    pub prog: Program,
    pub step: Step,
    pub forced: bool,
    pub anchors: Option<Anchors>,
    pub blockers: Vec<ProcessInfo>,
    pub can_silent: bool,
    pub silent: bool,
    /// Lanzador que hace la desinstalación (Steam...), si lo hay.
    pub launcher: Option<String>,
    pub restore_point: bool,
    pub cancel: Arc<AtomicBool>,
    pub note: Option<WizNote>,
    pub stage: Option<ScanStage>,
    pub report: Option<ScanReport>,
    pub show_doubtful: bool,
    pub permanent: bool,
    pub executing: bool,
    pub exec_error: Option<String>,
    pub record: Option<Record>,
    pub done: DoneState,
    /// Se llegó a ejecutar algo: al volver hay que recargar el inventario.
    pub changed: bool,
}

impl Wizard {
    pub fn new(id: u64, prog: Program, settings: &Settings, forced: bool) -> Self {
        Self {
            id,
            prog,
            step: if forced { Step::Scan } else { Step::Prepare },
            forced,
            anchors: None,
            blockers: Vec::new(),
            can_silent: false,
            silent: false,
            launcher: None,
            restore_point: settings.restore_point,
            cancel: Arc::new(AtomicBool::new(false)),
            note: None,
            stage: None,
            report: None,
            show_doubtful: false,
            permanent: settings.permanent_delete,
            executing: false,
            exec_error: None,
            record: None,
            done: DoneState::Idle,
            changed: forced,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Act {
    None,
    Close,
    Run,
    KillAll,
    Skip,
    ForceScan,
    Execute,
    Finish,
    Undo,
    EmptyNow,
}

fn note_text(lang: Lang, n: &WizNote) -> String {
    match n {
        WizNote::NoUninstaller => t(lang, Key::NoUninstallerNote).to_string(),
        WizNote::UninstallFailed(e) => tf(lang, Key::UninstallFailedNote, &[e]),
    }
}

fn info_box(ui: &mut Ui, p: &Palette, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(text).color(p.text)).wrap());
        });
}

impl RaizApp {
    pub fn start_wizard(&mut self, prog: Program, forced: bool) {
        self.wiz_counter += 1;
        let wz = Wizard::new(self.wiz_counter, prog.clone(), &self.settings, forced);
        let id = wz.id;
        self.wizard = Some(wz);
        worker::wiz_prepare(self.engine.clone(), self.tx.clone(), id, prog, forced);
    }

    pub fn on_wiz_msg(&mut self, ctx: &Context, wid: u64, msg: WizMsg) {
        let lang = self.lang;
        let select_medium = self.settings.select_medium;
        let shot = self.shot.clone();
        let Some(wz) = self.wizard.as_mut().filter(|w| w.id == wid) else { return };
        let mut toast: Option<(ToastKind, String)> = None;
        let mut reload_records = false;
        match msg {
            WizMsg::Prepared { anchors, blockers, can_silent, launcher } => {
                wz.anchors = Some(anchors);
                wz.blockers = blockers;
                wz.can_silent = can_silent;
                wz.launcher = launcher;
            }
            WizMsg::Blockers { list, error } => {
                wz.blockers = list;
                if let Some(e) = error {
                    toast = Some((ToastKind::Error, e));
                }
            }
            WizMsg::RestorePointFailed(e) => toast = Some((ToastKind::Error, tf(lang, Key::RestorePointFailed, &[&e]))),
            WizMsg::Note(n) => wz.note = Some(n),
            WizMsg::Scanning => {
                wz.step = Step::Scan;
                wz.stage = None;
                wz.changed = true;
            }
            WizMsg::Stage(s) => wz.stage = Some(s),
            WizMsg::Report(mut r) => {
                if shot.is_some() && r.items.is_empty() {
                    *r = crate::sample::report(&wz.prog.name);
                }
                if select_medium {
                    for it in &mut r.items {
                        if it.confidence == Confidence::Medium {
                            it.selected = true;
                        }
                    }
                }
                wz.report = Some(*r);
                wz.step = Step::Review;
            }
            WizMsg::Executed(res) => {
                wz.executing = false;
                match res {
                    Ok(mut rec) => {
                        if shot.is_some() && rec.items.is_empty() {
                            if let Some(s) = crate::sample::records().into_iter().next() {
                                rec.items = s.items;
                                rec.bytes = s.bytes;
                            }
                        }
                        wz.record = Some(rec);
                        wz.step = Step::Done;
                        wz.changed = true;
                        reload_records = true;
                    }
                    Err(e) => wz.exec_error = Some(e),
                }
            }
            WizMsg::Restored(res) => match res {
                Ok(rep) => {
                    wz.done = DoneState::Restored(rep.restored);
                    if rep.needs_reboot {
                        toast = Some((ToastKind::Info, t(lang, Key::NeedsReboot).to_string()));
                    }
                    reload_records = true;
                }
                Err(e) => {
                    wz.done = DoneState::Error(e.clone());
                    toast = Some((ToastKind::Error, e));
                }
            },
            WizMsg::Emptied(res) => match res {
                Ok(b) => {
                    wz.done = DoneState::Emptied(b);
                    reload_records = true;
                }
                Err(e) => {
                    wz.done = DoneState::Error(e.clone());
                    toast = Some((ToastKind::Error, e));
                }
            },
        }
        if let Some((k, m)) = toast {
            self.toast(ctx, k, m);
        }
        let auto_run = matches!(shot.as_deref(), Some("wizard-run" | "wizard-run-done"));
        if auto_run && self.wizard.as_ref().is_some_and(|w| w.step == Step::Prepare && w.anchors.is_some() && w.blockers.is_empty()) {
            self.apply_wiz_act(Act::Run);
        }
        let auto_exec = matches!(shot.as_deref(), Some("wizard-done" | "wizard-run-done"));
        if auto_exec && self.wizard.as_ref().is_some_and(|w| w.step == Step::Review && !w.executing && w.record.is_none()) {
            self.apply_wiz_act(Act::Execute);
        }
        if reload_records {
            worker::load_records(self.engine.clone(), self.tx.clone());
        }
    }

    pub fn ui_wizard(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        let mut act = Act::None;
        let qdays = self.settings.quarantine_days;
        let step = self.wizard.as_ref().map(|w| w.step).unwrap_or(Step::Prepare);

        if step == Step::Review {
            let footer = Panel::bottom("wiz_footer")
                .frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(28, 12)))
                .show(ui, |ui| {
                    if let Some(wz) = self.wizard.as_mut() {
                        review_footer(ui, &p, lang, wz, &mut act);
                    }
                });
            let r = footer.response.rect;
            ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, p.border));
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin { left: 28, right: 28, top: 18, bottom: 10 }))
            .show(ui, |ui| {
                let Some(wz) = self.wizard.as_mut() else { return };
                step_bar(ui, &p, lang, wz.step);
                ui.add_space(16.0);
                match wz.step {
                    Step::Prepare => prepare_step(ui, &p, lang, wz, &mut act),
                    Step::Uninstall => uninstall_step(ui, &p, lang, wz, &mut act),
                    Step::Scan => scan_step(ui, &p, lang, wz),
                    Step::Review => review_step(ui, &p, lang, wz, &mut act),
                    Step::Done => done_step(ui, &p, lang, wz, qdays, &mut act),
                }
            });

        self.apply_wiz_act(act);
    }

    fn apply_wiz_act(&mut self, act: Act) {
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        let Some(wz) = self.wizard.as_mut() else { return };
        match act {
            Act::None => {}
            Act::Close => {
                wz.cancel.store(true, Ordering::SeqCst);
                let changed = wz.changed;
                self.wizard = None;
                if changed {
                    self.reload_inventory();
                }
            }
            Act::Finish => {
                self.wizard = None;
                self.reload_inventory();
            }
            Act::Run => {
                let Some(anchors) = wz.anchors.clone() else { return };
                wz.step = Step::Uninstall;
                wz.changed = true;
                wz.cancel.store(false, Ordering::SeqCst);
                let opts = RunOpts { silent: wz.silent && wz.can_silent, restore_point: wz.restore_point };
                worker::wiz_run(engine, tx, wz.id, wz.prog.clone(), anchors, opts, wz.cancel.clone());
            }
            Act::KillAll => {
                let Some(anchors) = wz.anchors.clone() else { return };
                let pids = wz.blockers.iter().map(|b| b.pid).collect();
                worker::wiz_kill(engine, tx, wz.id, anchors, pids);
            }
            Act::Skip => wz.cancel.store(true, Ordering::SeqCst),
            Act::ForceScan => {
                let Some(anchors) = wz.anchors.clone() else { return };
                wz.step = Step::Scan;
                wz.stage = None;
                wz.report = None;
                wz.forced = true;
                worker::wiz_scan(engine, tx, wz.id, wz.prog.clone(), anchors, ScanMode::Forced);
            }
            Act::Execute => {
                let Some(report) = wz.report.clone() else { return };
                wz.executing = true;
                wz.exec_error = None;
                worker::wiz_execute(engine, tx, wz.id, wz.prog.clone(), report, wz.permanent);
            }
            Act::Undo => {
                if let Some(rec) = &wz.record {
                    wz.done = DoneState::Working;
                    worker::wiz_restore(engine, tx, wz.id, rec.id.clone());
                }
            }
            Act::EmptyNow => {
                if let Some(rec) = &wz.record {
                    wz.done = DoneState::Working;
                    worker::wiz_empty(engine, tx, wz.id, rec.id.clone());
                }
            }
        }
    }
}

// ---------------------------------------------------------------- barra de pasos

fn step_bar(ui: &mut Ui, p: &Palette, lang: Lang, current: Step) {
    let steps = [
        (Step::Prepare, Key::StepPrepare),
        (Step::Uninstall, Key::StepUninstall),
        (Step::Scan, Key::StepScan),
        (Step::Review, Key::StepReview),
        (Step::Done, Key::StepDone),
    ];
    widgets::centered(ui, 860.0, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let painter = ui.painter();
        let seg = rect.width() / steps.len() as f32;
        for (i, (step, key)) in steps.iter().enumerate() {
            let left = rect.left() + seg * i as f32;
            let c = Pos2::new(left + 14.0, rect.center().y);
            let done = *step < current || (current == Step::Done && *step == Step::Done);
            let active = *step == current && current != Step::Done;
            if done {
                painter.circle_filled(c, 13.0, p.accent);
                let s = Stroke::new(2.0, p.on_accent);
                painter.line_segment([c + vec2(-4.5, 0.5), c + vec2(-1.5, 3.8)], s);
                painter.line_segment([c + vec2(-1.5, 3.8), c + vec2(5.0, -3.5)], s);
            } else if active {
                painter.circle_filled(c, 13.0, p.accent.gamma_multiply(0.22));
                painter.circle_stroke(c, 13.0, Stroke::new(2.0, p.accent));
                painter.text(c, Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(13.0), p.accent);
            } else {
                painter.circle_stroke(c, 13.0, Stroke::new(1.5, p.border));
                painter.text(c, Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(13.0), p.dim);
            }
            let color = if active || done { p.text } else { p.dim };
            let r = painter.text(Pos2::new(left + 34.0, c.y), Align2::LEFT_CENTER, t(lang, *key), FontId::proportional(14.0), color);
            if i + 1 < steps.len() {
                let line_color = if done { p.accent } else { p.border };
                painter.hline((r.right() + 12.0)..=(left + seg - 10.0), c.y, Stroke::new(2.0, line_color));
            }
        }
    });
}

// ---------------------------------------------------------------- 1. preparar

fn prepare_step(ui: &mut Ui, p: &Palette, lang: Lang, wz: &mut Wizard, act: &mut Act) {
    widgets::centered(ui, 760.0, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new(tf(lang, Key::PrepTitle, &[&widgets::truncate_chars(&wz.prog.name, 200)])).size(24.0).color(p.text).strong());
            ui.label(RichText::new(t(lang, Key::PrepIntro)).color(p.dim));
            ui.add_space(14.0);
            if wz.prog.is_runtime {
                info_box(ui, p, t(lang, Key::RuntimeWarn), p.warn);
                ui.add_space(12.0);
            }
            // procesos abiertos
            widgets::card(ui, p, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t(lang, Key::ProcsTitle)).size(16.0).color(p.text).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !wz.blockers.is_empty() && widgets::button(ui, t(lang, Key::CloseAll), BtnStyle::danger_outline(p), true).clicked() {
                            *act = Act::KillAll;
                        }
                    });
                });
                ui.add_space(4.0);
                if wz.anchors.is_none() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(16.0).color(p.accent));
                        ui.label(widgets::dim(p, t(lang, Key::Analyzing)));
                    });
                } else if wz.blockers.is_empty() {
                    widgets::icon_label(ui, p, widgets::Icon::Check, RichText::new(t(lang, Key::ProcsNone)).color(p.accent), p.accent);
                } else {
                    ui.label(RichText::new(t(lang, Key::ProcsHint)).color(p.dim).size(13.0));
                    ui.add_space(4.0);
                    for pr in wz.blockers.iter().take(12) {
                        ui.horizontal(|ui| {
                            // Punto dibujado: «●» no está en las fuentes de egui.
                            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 4.0, p.warn);
                            ui.label(RichText::new(&pr.name).color(p.text));
                            ui.label(RichText::new(format!("PID {} · {}", pr.pid, fmt_size(lang, pr.memory))).color(p.dim).size(12.5));
                        });
                    }
                    if wz.blockers.len() > 12 {
                        ui.label(RichText::new(format!("+{}", wz.blockers.len().saturating_sub(12))).color(p.dim));
                    }
                }
            });
            ui.add_space(12.0);
            widgets::card(ui, p, |ui| {
                ui.set_width(ui.available_width());
                widgets::checkbox(ui, p, &mut wz.restore_point, t(lang, Key::CheckRestore), p.text);
                ui.label(RichText::new(t(lang, Key::CheckRestoreHint)).color(p.dim).size(12.5));
                if wz.can_silent {
                    ui.add_space(8.0);
                    widgets::checkbox(ui, p, &mut wz.silent, t(lang, Key::CheckSilent), p.text);
                    ui.label(RichText::new(t(lang, Key::CheckSilentHint)).color(p.dim).size(12.5));
                }
            });
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                let ready = wz.anchors.is_some();
                if widgets::button_sized(ui, t(lang, Key::Uninstall), BtnStyle::primary(p), ready, 150.0).clicked() {
                    *act = Act::Run;
                }
                if widgets::button(ui, t(lang, Key::Cancel), BtnStyle::secondary(p), true).clicked() {
                    *act = Act::Close;
                }
            });
        });
    });
}

// ---------------------------------------------------------------- 2. desinstalar

fn uninstall_step(ui: &mut Ui, p: &Palette, lang: Lang, wz: &mut Wizard, act: &mut Act) {
    widgets::centered(ui, 640.0, |ui| {
        ui.add_space(70.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(46.0).color(p.accent));
            ui.add_space(18.0);
            ui.add(egui::Label::new(RichText::new(tf(lang, Key::Waiting, &[&widgets::truncate_chars(&wz.prog.name, 200)])).size(20.0).color(p.text)).wrap());
            ui.add_space(4.0);
            match &wz.launcher {
                // Steam y compañía: la confirmación está en su ventana, no en un desinstalador.
                Some(name) => {
                    let hint = tf(lang, Key::LauncherHint, &[&widgets::truncate_chars(name, 60)]);
                    ui.add(egui::Label::new(RichText::new(hint).color(p.warn)).wrap());
                }
                None => {
                    ui.label(RichText::new(t(lang, Key::WaitingSub)).color(p.dim));
                }
            }
            ui.add_space(22.0);
            if widgets::button_sized(ui, t(lang, Key::AlreadyDone), BtnStyle::secondary(p), true, 180.0).clicked() {
                *act = Act::Skip;
            }
        });
    });
}

// ---------------------------------------------------------------- 3. buscar

fn scan_step(ui: &mut Ui, p: &Palette, lang: Lang, wz: &Wizard) {
    widgets::centered(ui, 640.0, |ui| {
        ui.add_space(70.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(46.0).color(p.accent));
            ui.add_space(18.0);
            ui.add(egui::Label::new(RichText::new(tf(lang, Key::Scanning, &[&widgets::truncate_chars(&wz.prog.name, 200)])).size(20.0).color(p.text)).wrap());
            ui.add_space(4.0);
            ui.label(RichText::new(t(lang, Key::ScanningSub)).color(p.dim));
            ui.add_space(18.0);
            let (frac, label) = match wz.stage {
                Some(s) => {
                    let i = match s {
                        ScanStage::Files => 0,
                        ScanStage::Shortcuts => 1,
                        ScanStage::Registry => 2,
                        ScanStage::Classes => 3,
                        ScanStage::Services => 4,
                        ScanStage::Tasks => 5,
                        ScanStage::Finishing => 6,
                    };
                    ((i as f32 + 0.5) / 7.0, i18n::stage_label(lang, s))
                }
                None => (0.03, t(lang, Key::Analyzing)),
            };
            ui.add(egui::ProgressBar::new(frac).desired_width(380.0).fill(p.accent).corner_radius(4));
            ui.add_space(6.0);
            ui.label(RichText::new(label).color(p.text));
            if let Some(n) = &wz.note {
                ui.add_space(14.0);
                info_box(ui, p, &note_text(lang, n), p.warn);
            } else if wz.forced {
                ui.add_space(14.0);
                info_box(ui, p, t(lang, Key::ForcedNote), p.warn);
            }
        });
    });
}

// ---------------------------------------------------------------- 4. revisar

fn review_footer(ui: &mut Ui, p: &Palette, lang: Lang, wz: &mut Wizard, act: &mut Act) {
    let (count, bytes) = wz.report.as_ref().map(|r| (r.selected_count(), r.selected_bytes())).unwrap_or((0, 0));
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            widgets::checkbox(ui, p, &mut wz.permanent, t(lang, Key::PermanentDelete), p.danger);
            if wz.permanent {
                widgets::icon_label(ui, p, widgets::Icon::Warn, RichText::new(t(lang, Key::PermanentWarn)).color(p.danger).size(12.5), p.danger);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = if count == 1 { tf(lang, Key::RemoveOne, &[&fmt_size(lang, bytes)]) } else { tf(lang, Key::RemoveBtn, &[&count, &fmt_size(lang, bytes)]) };
            let style = if wz.permanent { BtnStyle::danger(p) } else { BtnStyle::primary(p) };
            let enabled = count > 0 && !wz.executing;
            if widgets::button_sized(ui, &label, style, enabled, 190.0).clicked() {
                *act = Act::Execute;
            }
            if widgets::button(ui, t(lang, Key::RemoveNothing), BtnStyle::secondary(p), !wz.executing).clicked() {
                *act = Act::Close;
            }
            if wz.executing {
                ui.add(egui::Spinner::new().size(18.0).color(p.accent));
                ui.label(widgets::dim(p, t(lang, Key::Removing)));
            }
            if let Some(e) = &wz.exec_error {
                ui.label(RichText::new(e).color(p.danger).size(12.5));
            }
        });
    });
}

fn review_step(ui: &mut Ui, p: &Palette, lang: Lang, wz: &mut Wizard, act: &mut Act) {
    let Some(report) = wz.report.as_mut() else { return };
    let wid = wz.id;
    let visible: Vec<usize> = (0..report.items.len()).filter(|&i| report.items[i].confidence != Confidence::Low).collect();
    let doubtful = report.items.len().saturating_sub(visible.len());
    let vis_bytes: u64 = worker::sum_bytes(visible.iter().map(|&i| report.items[i].size));
    widgets::centered(ui, 920.0, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(n) = &wz.note {
                info_box(ui, p, &note_text(lang, n), p.warn);
            } else if wz.forced {
                info_box(ui, p, t(lang, Key::ForcedNote), p.warn);
            }
            if report.still_installed {
                Frame::new()
                    .fill(p.warn.gamma_multiply(0.12))
                    .stroke(Stroke::new(1.0, p.warn.gamma_multiply(0.5)))
                    .corner_radius(9)
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                            widgets::paint_icon_glyph(ui.painter(), r.center() + vec2(0.0, 2.0), 8.0, widgets::Icon::Warn, p.warn, p.on_accent);
                            ui.add(egui::Label::new(RichText::new(t(lang, Key::StillInstalled)).color(p.text)).wrap());
                        });
                        ui.horizontal(|ui| {
                            if widgets::button(ui, t(lang, Key::ForceAnyway), BtnStyle::primary(p), true).clicked() {
                                *act = Act::ForceScan;
                            }
                            if widgets::button(ui, t(lang, Key::Cancel), BtnStyle::secondary(p), true).clicked() {
                                *act = Act::Close;
                            }
                        });
                    });
            }
            // resumen grande
            let title = if visible.is_empty() {
                t(lang, Key::FoundNone).to_string()
            } else if visible.len() == 1 {
                tf(lang, Key::FoundOne, &[&fmt_size(lang, vis_bytes)])
            } else {
                tf(lang, Key::FoundFmt, &[&visible.len(), &fmt_size(lang, vis_bytes)])
            };
            ui.label(RichText::new(title).size(26.0).color(p.text).strong());
            ui.label(RichText::new(t(lang, Key::ReviewHint)).color(p.dim));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, t(lang, Key::SelectRecommended), BtnStyle::secondary(p), true).clicked() {
                    for it in &mut report.items {
                        it.selected = it.confidence == Confidence::High;
                    }
                }
                if widgets::button(ui, t(lang, Key::SelectNone), BtnStyle::secondary(p), true).clicked() {
                    for it in &mut report.items {
                        it.selected = false;
                    }
                }
                if doubtful > 0 {
                    let key = if wz.show_doubtful { Key::HideDoubtful } else { Key::ShowDoubtful };
                    if widgets::button(ui, &tf(lang, key, &[&doubtful]), BtnStyle::ghost(p), true).clicked() {
                        wz.show_doubtful = !wz.show_doubtful;
                        if !wz.show_doubtful {
                            for it in &mut report.items {
                                if it.confidence == Confidence::Low {
                                    it.selected = false;
                                }
                            }
                        }
                    }
                }
            });
            ui.add_space(4.0);

            // grupos
            for cat in Category::ALL {
                let idxs: Vec<usize> = (0..report.items.len())
                    .filter(|&i| Category::of(report.items[i].kind) == cat && (wz.show_doubtful || report.items[i].confidence != Confidence::Low))
                    .collect();
                if idxs.is_empty() {
                    continue;
                }
                let sel = idxs.iter().filter(|&&i| report.items[i].selected).count();
                let title = format!("{}  ·  {}/{}", cat.label(lang), sel, idxs.len());
                widgets::card(ui, p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::CollapsingHeader::new(RichText::new(title).size(15.0).color(p.text).strong())
                        .id_salt((wid, cat as u8))
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.add_space(4.0);
                            for i in idxs {
                                leftover_row(ui, p, lang, &mut report.items[i]);
                            }
                        });
                });
            }

            // protegido
            if !report.excluded.is_empty() {
                widgets::card(ui, p, |ui| {
                    ui.set_width(ui.available_width());
                    egui::CollapsingHeader::new(RichText::new(tf(lang, Key::ProtectedTitle, &[&report.excluded.len()])).size(15.0).color(p.dim).strong())
                        .id_salt((wid, "excluded"))
                        .default_open(false)
                        .show(ui, |ui| {
                            for e in &report.excluded {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("•").color(p.dim));
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.add(egui::Label::new(RichText::new(&e.location).monospace().color(p.text).size(12.5)).truncate());
                                        ui.label(RichText::new(i18n::exclude_reason(lang, &e.reason)).color(p.dim).size(12.5));
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        });
                });
            }
            ui.add_space(10.0);
        });
    });
}

fn leftover_row(ui: &mut Ui, p: &Palette, lang: Lang, it: &mut Leftover) {
    let h = 36.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let painter = ui.painter_at(rect);
    if resp.hovered() {
        painter.rect_filled(rect, 7, p.card_hover);
    }
    let cy = rect.center().y;
    let check_rect = Rect::from_min_size(rect.min, vec2(30.0, h));
    let over_check = resp.hover_pos().is_some_and(|pos| check_rect.contains(pos));
    widgets::paint_checkbox(&painter, check_rect, it.selected, over_check, p);
    painter.circle_filled(Pos2::new(rect.left() + 42.0, cy), 4.5, p.confidence(it.confidence));

    // de derecha a izquierda: ¿por qué?, tamaño, insignia «tus datos»
    let why_text = t(lang, Key::Why).to_string();
    let why_galley = painter.layout_no_wrap(why_text, FontId::proportional(13.0), p.accent);
    let why_rect = Rect::from_min_size(Pos2::new(rect.right() - 12.0 - why_galley.size().x - 8.0, cy - 12.0), vec2(why_galley.size().x + 16.0, 24.0));
    let why_resp = ui.interact(why_rect, ui.scope_id().with(("why", it.id)), Sense::hover());
    if why_resp.hovered() {
        painter.rect_filled(why_rect, 6, p.accent.gamma_multiply(0.15));
    }
    painter.galley(why_rect.center() - why_galley.size() / 2.0, why_galley, p.accent);

    let size_text = if it.size > 0 { fmt_size(lang, it.size) } else { String::new() };
    let size_left = why_rect.left() - 12.0 - 70.0;
    painter.text(Pos2::new(why_rect.left() - 12.0, cy), Align2::RIGHT_CENTER, size_text, FontId::proportional(13.0), p.dim);
    let conf_left = size_left - 8.0 - 50.0;
    painter.text(Pos2::new(conf_left, cy), Align2::LEFT_CENTER, i18n::confidence_label(lang, it.confidence), FontId::proportional(12.5), p.confidence(it.confidence));
    let size_left = conf_left;
    let mut loc_right = size_left - 4.0;
    if it.user_data {
        let w = widgets::badge_width(&painter, t(lang, Key::UserData));
        let r = widgets::paint_badge(&painter, Pos2::new(size_left - w - 4.0, cy - 10.0), t(lang, Key::UserData), p.warn, 0.14);
        loc_right = r.left() - 10.0;
        let hit = ui.interact(r, ui.scope_id().with(("ud", it.id)), Sense::hover());
        hit.on_hover_text(t(lang, Key::UserDataTip));
    }
    if matches!(it.target, raiz_core::Target::DirIfEmpty { .. } | raiz_core::Target::KeyIfEmpty { .. }) {
        let w = widgets::badge_width(&painter, t(lang, Key::IfEmpty));
        let r = widgets::paint_badge(&painter, Pos2::new(loc_right - w, cy - 10.0), t(lang, Key::IfEmpty), p.dim, 0.14);
        loc_right = r.left() - 10.0;
        let hit = ui.interact(r, ui.scope_id().with(("ie", it.id)), Sense::hover());
        hit.on_hover_text(t(lang, Key::IfEmptyTip));
    }
    let loc = it.location();
    let mono = FontId::monospace(13.0);
    let char_w = painter.layout_no_wrap("0000000000".into(), mono.clone(), p.text).size().x / 10.0;
    let max_chars = (((loc_right - (rect.left() + 56.0)) / char_w) as usize).max(8);
    let shown = widgets::middle_truncate(&loc, max_chars);
    painter.text(Pos2::new(rect.left() + 56.0, cy), Align2::LEFT_CENTER, shown, mono, p.text);

    if why_resp.hovered() {
        why_resp.clone().on_hover_ui(|ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(t(lang, Key::WhyTitle)).strong().color(p.text));
            ui.add_space(2.0);
            widgets::dot_label(ui, p.confidence(it.confidence), &tf(lang, Key::ConfLabel, &[&i18n::confidence_label(lang, it.confidence)]), p.dim);
            ui.add_space(4.0);
            for e in &it.evidence {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(p.accent));
                    ui.add(egui::Label::new(RichText::new(i18n::evidence_text(lang, e)).color(p.text).size(13.0)).wrap());
                });
            }
        });
    } else if resp.hovered() {
        let kind = i18n::kind_label(lang, it.kind);
        resp.clone().on_hover_text(format!("{loc}\n{kind}"));
    }
    if resp.clicked() && !why_resp.hovered() {
        it.selected = !it.selected;
    }
}

// ---------------------------------------------------------------- 5. listo

fn done_step(ui: &mut Ui, p: &Palette, lang: Lang, wz: &mut Wizard, qdays: u32, act: &mut Act) {
    widgets::centered(ui, 760.0, |ui| {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                widgets::paint_icon_glyph(ui.painter(), r.center(), 15.0, widgets::Icon::Check, p.accent, p.on_accent);
                ui.label(RichText::new(tf(lang, Key::DoneTitle, &[&widgets::truncate_chars(&wz.prog.name, 200)])).size(28.0).color(p.accent).strong());
            });
            let (bytes, permanent, items) = match &wz.record {
                Some(r) => (r.bytes, r.permanent, r.items.clone()),
                None => (0, false, Vec::new()),
            };
            widgets::card(ui, p, |ui| {
                ui.set_width(ui.available_width());
                let freed = permanent || matches!(wz.done, DoneState::Emptied(_));
                ui.label(widgets::dim(p, t(lang, if freed { Key::DoneFreed } else { Key::DoneMoved })));
                ui.label(RichText::new(fmt_size(lang, bytes)).size(34.0).color(p.text).strong());
                ui.add_space(4.0);
                match &wz.done {
                    DoneState::Restored(n) => {
                        ui.label(RichText::new(tf(lang, Key::DoneRestored, &[n])).color(p.accent));
                    }
                    DoneState::Emptied(b) => {
                        ui.label(RichText::new(tf(lang, Key::DoneEmptied, &[&fmt_size(lang, *b)])).color(p.accent));
                    }
                    DoneState::Error(e) => {
                        ui.label(RichText::new(e).color(p.danger));
                    }
                    _ if items.is_empty() => {
                        ui.label(widgets::dim(p, t(lang, Key::DoneNothing)));
                    }
                    _ if permanent => {
                        ui.label(widgets::dim(p, t(lang, Key::DonePermanent)));
                    }
                    _ => {
                        ui.label(RichText::new(tf(lang, Key::DoneQuarantine, &[&qdays])).color(p.text));
                    }
                }
                let can_act = !permanent && !items.is_empty() && matches!(wz.done, DoneState::Idle);
                if can_act || matches!(wz.done, DoneState::Working) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let enabled = can_act;
                        if widgets::button(ui, t(lang, Key::Undo), BtnStyle::secondary(p), enabled).clicked() {
                            *act = Act::Undo;
                        }
                        if widgets::button(ui, t(lang, Key::EmptyNow), BtnStyle::danger_outline(p), enabled).clicked() {
                            *act = Act::EmptyNow;
                        }
                        if matches!(wz.done, DoneState::Working) {
                            ui.add(egui::Spinner::new().size(18.0).color(p.accent));
                        }
                    });
                }
            });
            // fallidos o pendientes de reinicio
            let problems: Vec<_> = items.iter().filter(|i| matches!(i.status, ItemStatus::Failed(_) | ItemStatus::PendingReboot)).collect();
            if !problems.is_empty() {
                widgets::card(ui, p, |ui| {
                    ui.set_width(ui.available_width());
                    let failed = problems.iter().any(|i| matches!(i.status, ItemStatus::Failed(_)));
                    ui.label(RichText::new(if failed { t(lang, Key::FailedItems) } else { t(lang, Key::RebootItems) }).color(p.warn).strong());
                    for i in problems {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("•").color(p.warn));
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add(egui::Label::new(RichText::new(&i.location).monospace().size(12.5).color(p.text)).truncate());
                                ui.label(RichText::new(i18n::item_status(lang, &i.status)).color(p.dim).size(12.5));
                            });
                        });
                    }
                });
            }
            ui.add_space(8.0);
            if widgets::button_sized(ui, t(lang, Key::BackToList), BtnStyle::primary(p), true, 180.0).clicked() {
                *act = Act::Finish;
            }
        });
    });
}
