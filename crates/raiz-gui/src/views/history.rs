//! Historial: lo que se guarda por si acaso y todo lo que se quitó alguna vez.

use egui::Ui;
use raiz_core::history::HistoryEvent;

use crate::app::RaizApp;
use crate::kit;

#[derive(Default)]
pub struct HistoryState {
    events: Option<Vec<HistoryEvent>>,
}

impl HistoryState {
    pub fn set_events(&mut self, events: Vec<HistoryEvent>) {
        self.events = Some(events);
    }
}

impl RaizApp {
    pub fn ui_history(&mut self, ui: &mut Ui) {
        kit::page(ui, 900.0, |ui| kit::title(ui, "Historial", 27.0));
    }
}
