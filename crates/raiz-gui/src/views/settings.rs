//! Ajustes.

use egui::Ui;

use crate::app::RaizApp;
use crate::kit;

impl RaizApp {
    pub fn ui_settings(&mut self, ui: &mut Ui) {
        kit::page(ui, 760.0, |ui| kit::title(ui, "Ajustes", 27.0));
    }
}
