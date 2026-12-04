//! Pestaña «Ajustes».

use egui::{Frame, Margin, RichText, ScrollArea, Ui};

use crate::app::RaizApp;
use crate::i18n::{Key, t, tf};
use crate::settings::{LangPref, ThemePref};
use crate::theme::Palette;
use crate::widgets;

impl RaizApp {
    pub fn ui_settings(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        egui::CentralPanel::default().frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(28, 22))).show(ui, |ui| {
            widgets::centered(ui, 780.0, |ui| ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(RichText::new(t(lang, Key::TabSettings)).size(24.0).color(p.text).strong());
                ui.add_space(12.0);
                let s = &mut self.settings;

                widgets::section_title(ui, &p, t(lang, Key::SGeneral));
                widgets::card(ui, &p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, Key::SLanguage)).color(p.text));
                        ui.add_space(16.0);
                        for (v, k) in [(LangPref::Auto, Key::LangAuto), (LangPref::Es, Key::LangEs), (LangPref::En, Key::LangEn)] {
                            if widgets::chip(ui, &p, t(lang, k), s.language == v).clicked() {
                                s.language = v;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t(lang, Key::STheme)).color(p.text));
                        ui.add_space(16.0);
                        for (v, k) in [(ThemePref::Dark, Key::ThemeDark), (ThemePref::Light, Key::ThemeLight), (ThemePref::System, Key::ThemeSystem)] {
                            if widgets::chip(ui, &p, t(lang, k), s.theme == v).clicked() {
                                s.theme = v;
                            }
                        }
                    });
                });
                ui.add_space(14.0);

                widgets::section_title(ui, &p, t(lang, Key::SSafety));
                widgets::card(ui, &p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(t(lang, Key::SQDays)).color(p.text));
                    ui.label(RichText::new(t(lang, Key::SQDaysHint)).color(p.dim).size(12.5));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().slider_width = 320.0;
                        ui.add(egui::Slider::new(&mut s.quarantine_days, 1..=90).show_value(false));
                        ui.label(RichText::new(tf(lang, Key::SDays, &[&s.quarantine_days])).color(p.accent));
                    });
                    ui.add_space(10.0);
                    widgets::checkbox(ui, &p, &mut s.restore_point, t(lang, Key::SRestorePoint), p.text);
                    ui.add_space(6.0);
                    widgets::checkbox(ui, &p, &mut s.select_medium, t(lang, Key::SSelectMedium), p.text);
                    ui.label(RichText::new(t(lang, Key::SSelectMediumHint)).color(p.dim).size(12.5));
                    ui.add_space(6.0);
                    widgets::checkbox(ui, &p, &mut s.permanent_delete, t(lang, Key::SPermanent), p.danger);
                    if s.permanent_delete {
                        widgets::icon_label(ui, &p, widgets::Icon::Warn, RichText::new(t(lang, Key::SPermanentWarn)).color(p.danger).size(12.5), p.danger);
                    }
                });
                ui.add_space(14.0);

                widgets::section_title(ui, &p, t(lang, Key::About));
                widgets::card(ui, &p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(52.0, 52.0)));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new("Raíz").size(20.0).color(p.text).strong());
                            ui.label(RichText::new(tf(lang, Key::VersionFmt, &[&env!("CARGO_PKG_VERSION")])).color(p.dim));
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(t(lang, Key::AboutText)).color(p.text)).wrap());
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(widgets::dim(&p, t(lang, Key::LicenseMit)));
                        ui.label(widgets::dim(&p, "·"));
                        ui.label(widgets::dim(&p, format!("{}:", t(lang, Key::Repository))));
                        ui.add(egui::Label::new(RichText::new("github.com/…/raiz").color(p.accent)).selectable(true));
                    });
                });
            }));
        });
    }
}