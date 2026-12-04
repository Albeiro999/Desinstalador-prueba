//! Pestaña «Cuarentena».

use egui::{Align, Frame, Layout, Margin, RichText, ScrollArea, Ui};
use raiz_core::quarantine::Record;

use crate::app::{Confirm, RaizApp};
use crate::i18n::{self, Key, Lang, fmt_datetime, fmt_size, t, tf};
use crate::theme::Palette;
use crate::widgets::{self, BtnStyle};
use crate::worker;

enum QAct {
    None,
    Restore(String, String),
    Delete(String, String),
}

impl RaizApp {
    pub fn ui_quarantine(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        let mut act = QAct::None;
        let mut empty_all = false;
        let total: u64 = worker::sum_bytes(self.records.iter().filter(|r| !r.restored).map(|r| r.bytes));
        let days = self.settings.quarantine_days;
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(28, 22))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(t(lang, Key::QTitle)).size(24.0).color(p.text).strong());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tf(lang, Key::QTotal, &[&fmt_size(lang, total)])).size(15.0).color(p.accent));
                        ui.label(widgets::dim(&p, format!("· {}", tf(lang, Key::QAuto, &[&days]))));
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let any = self.records.iter().any(|r| !r.restored && !r.permanent);
                    if widgets::button(ui, t(lang, Key::QEmptyAll), BtnStyle::danger_outline(&p), any).clicked() {
                        empty_all = true;
                    }
                });
            });
            ui.add_space(12.0);
            if self.records.is_empty() {
                ui.add_space(50.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(72.0, 72.0)).tint(egui::Color32::WHITE.gamma_multiply(0.5)));
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(widgets::dim(&p, t(lang, Key::QEmpty))).wrap());
                });
                return;
            }
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let mut recs: Vec<&Record> = self.records.iter().collect();
                recs.sort_by_key(|r| std::cmp::Reverse(r.created));
                for r in recs {
                    record_card(ui, &p, lang, r, &mut act);
                }
            });
        });
        match act {
            QAct::None => {}
            QAct::Restore(id, name) => worker::q_restore(self.engine.clone(), self.tx.clone(), id, name),
            QAct::Delete(id, name) => self.confirm = Some(Confirm::QuarantineOne { id, name }),
        }
        if empty_all {
            self.confirm = Some(Confirm::QuarantineAll);
        }
    }
}

fn record_card(ui: &mut Ui, p: &Palette, lang: Lang, r: &Record, act: &mut QAct) {
    widgets::card(ui, p, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(widgets::truncate_chars(&r.program_name, 200)).size(16.5).color(p.text).strong());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(widgets::dim(p, fmt_datetime(lang, r.created)));
                    ui.label(widgets::dim(p, "·"));
                    let n = r.items.len();
                    ui.label(widgets::dim(p, if n == 1 { t(lang, Key::QItemOne).to_string() } else { tf(lang, Key::QItems, &[&n]) }));
                    ui.label(widgets::dim(p, "·"));
                    ui.label(RichText::new(fmt_size(lang, r.bytes)).color(p.text));
                    let (label, color) = if r.restored {
                        (t(lang, Key::QStateRestored), p.dim)
                    } else if r.permanent {
                        (t(lang, Key::QStatePermanent), p.danger)
                    } else {
                        (t(lang, Key::QStateStored), p.accent)
                    };
                    widgets::badge(ui, label, color);
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let live = !r.restored && !r.permanent;
                if widgets::button(ui, t(lang, Key::QDelete), BtnStyle::danger_outline(p), !r.restored && !r.permanent).clicked() {
                    *act = QAct::Delete(r.id.clone(), r.program_name.clone());
                }
                if widgets::button(ui, t(lang, Key::QRestore), BtnStyle::primary(p), live).clicked() {
                    *act = QAct::Restore(r.id.clone(), r.program_name.clone());
                }
            });
        });
        if !r.items.is_empty() {
            egui::CollapsingHeader::new(RichText::new(t(lang, Key::QDetails)).color(p.dim).size(13.5)).id_salt(("rec", &r.id)).show(ui, |ui| {
                for it in &r.items {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("•").color(p.dim));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(egui::Label::new(RichText::new(&it.location).monospace().size(12.5).color(p.text)).truncate());
                            let status = i18n::item_status(lang, &it.status);
                            let size = if it.size > 0 { format!(" · {}", fmt_size(lang, it.size)) } else { String::new() };
                            let color = match it.status {
                                raiz_core::quarantine::ItemStatus::Failed(_) | raiz_core::quarantine::ItemStatus::RestoreFailed(_) => p.danger,
                                raiz_core::quarantine::ItemStatus::PendingReboot => p.warn,
                                _ => p.dim,
                            };
                            ui.label(RichText::new(format!("{} · {}{}", i18n::kind_label(lang, it.kind), status, size)).color(color).size(12.0));
                        });
                    });
                }
            });
        }
    });
}
