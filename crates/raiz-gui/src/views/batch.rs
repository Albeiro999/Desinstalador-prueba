//! Desinstalación en lote: se procesa un programa tras otro.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use egui::{Align, Color32, Frame, Layout, Margin, RichText, ScrollArea, Ui, vec2};
use raiz_core::model::Program;

use crate::app::RaizApp;
use crate::i18n::{Key, Lang, fmt_size, t, tf};
use crate::theme::Palette;
use crate::widgets::{self, BtnStyle};
use crate::worker::{self, BatchMsg, BatchStatus};

pub struct BatchState {
    pub id: u64,
    pub items: Vec<(Program, BatchStatus)>,
    pub cancel: Arc<AtomicBool>,
    pub finished: bool,
}

impl RaizApp {
    pub fn start_batch(&mut self) {
        let progs: Vec<Program> = self.programs.iter().filter(|p| self.checked.contains(&p.id)).cloned().collect();
        if progs.is_empty() {
            return;
        }
        self.checked.clear();
        self.wiz_counter += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.batch = Some(BatchState { id: self.wiz_counter, items: progs.iter().cloned().map(|p| (p, BatchStatus::Pending)).collect(), cancel: cancel.clone(), finished: false });
        worker::batch_run(self.engine.clone(), self.tx.clone(), self.wiz_counter, progs, self.settings.restore_point, cancel);
    }

    pub fn on_batch_msg(&mut self, bid: u64, msg: BatchMsg) {
        let Some(b) = self.batch.as_mut().filter(|b| b.id == bid) else { return };
        match msg {
            BatchMsg::Item(i, s) => {
                if let Some(slot) = b.items.get_mut(i) {
                    slot.1 = s;
                }
            }
            BatchMsg::Finished => {
                b.finished = true;
                worker::load_records(self.engine.clone(), self.tx.clone());
            }
        }
    }

    pub fn ui_batch(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        let mut back = false;
        let mut stop = false;
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(28, 22))).show(ui, |ui| {
            let Some(b) = self.batch.as_ref() else { return };
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(lang, Key::BatchTitle)).size(24.0).color(p.text).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if b.finished {
                        if widgets::button_sized(ui, t(lang, Key::BackToList), BtnStyle::primary(&p), true, 160.0).clicked() {
                            back = true;
                        }
                    } else {
                        let stopping = b.cancel.load(Ordering::SeqCst);
                        if widgets::button(ui, t(lang, if stopping { Key::BatchStopping } else { Key::BatchStop }), BtnStyle::danger_outline(&p), !stopping).clicked() {
                            stop = true;
                        }
                    }
                });
            });
            if b.finished {
                let (ok, bad, bytes) = b.items.iter().fold((0, 0, 0u64), |(ok, bad, by), (_, s)| match s {
                    BatchStatus::Done { bytes, .. } => (ok + 1, bad, by.saturating_add(*bytes)),
                    _ => (ok, bad + 1, by),
                });
                ui.label(RichText::new(tf(lang, Key::BatchSummary, &[&ok, &bad, &fmt_size(lang, bytes)])).size(16.0).color(p.accent));
                ui.label(widgets::dim(&p, t(lang, Key::BatchNote)));
            }
            ui.add_space(10.0);
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for (prog, status) in &b.items {
                    batch_row(ui, &p, lang, prog, status);
                }
            });
        });
        if stop {
            if let Some(b) = &self.batch {
                b.cancel.store(true, Ordering::SeqCst);
            }
        }
        if back {
            self.batch = None;
            self.reload_inventory();
        }
    }
}

fn batch_row(ui: &mut Ui, p: &Palette, lang: Lang, prog: &Program, status: &BatchStatus) {
    let (text, color, busy): (String, Color32, bool) = match status {
        BatchStatus::Pending => (t(lang, Key::BatchPending).into(), p.dim, false),
        BatchStatus::Uninstalling => (t(lang, Key::BatchUninstalling).into(), p.accent, true),
        BatchStatus::Launcher(name) => (tf(lang, Key::BatchLauncher, &[&widgets::truncate_chars(name, 60)]), p.warn, true),
        BatchStatus::Scanning => (t(lang, Key::BatchScanning).into(), p.accent, true),
        BatchStatus::Removing => (t(lang, Key::BatchRemoving).into(), p.accent, true),
        BatchStatus::Done { count, bytes } => (tf(lang, Key::BatchDone, &[count, &fmt_size(lang, *bytes)]), p.accent, false),
        BatchStatus::StillInstalled => (t(lang, Key::BatchStillInstalled).into(), p.warn, false),
        BatchStatus::NoUninstaller => (t(lang, Key::BatchNoUninstaller).into(), p.warn, false),
        BatchStatus::Error(e) => (tf(lang, Key::BatchFailed, &[&widgets::truncate_chars(e, 600)]), p.danger, false),
        BatchStatus::Cancelled => (t(lang, Key::BatchCancelled).into(), p.dim, false),
    };
    widgets::card(ui, p, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
            widgets::paint_avatar(ui.painter(), r.center(), 14.0, &prog.name, p.dark);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(widgets::truncate_chars(&prog.name, 200)).size(15.0).color(p.text));
                ui.label(RichText::new(&text).size(13.0).color(color));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if busy {
                    ui.add(egui::Spinner::new().size(20.0).color(p.accent));
                } else {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
                    match status {
                        BatchStatus::Done { .. } => widgets::paint_icon_glyph(ui.painter(), r.center(), 10.0, widgets::Icon::Check, p.accent, p.on_accent),
                        BatchStatus::Pending | BatchStatus::Cancelled => {
                            ui.painter().circle_filled(r.center(), 3.0, p.dim);
                        }
                        _ => widgets::paint_icon_glyph(ui.painter(), r.center(), 10.0, widgets::Icon::Warn, color, p.on_accent),
                    }
                }
            });
        });
    });
}
