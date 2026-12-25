//! Arranque: lo que se abre solo con Windows, con un interruptor que se puede deshacer.

use std::collections::HashSet;

use egui::{Context, Ui};
use raiz_core::startup::{StartupEntry, StartupSource};

use crate::app::{RaizApp, ToastKind};
use crate::i18n;
use crate::kit;
use crate::worker;

#[derive(Default)]
pub struct StartupState {
    entries: Option<Vec<StartupEntry>>,
    /// Los que se están cambiando ahora mismo.
    working: HashSet<String>,
}

impl StartupState {
    pub fn set(&mut self, list: Vec<StartupEntry>) {
        self.entries = Some(list);
        self.working.clear();
    }

    /// Cuántos programas se abren solos (los servicios no cuentan: no se ven).
    pub fn enabled(&self) -> Option<usize> {
        self.entries.as_ref().map(|v| v.iter().filter(|e| e.enabled && !e.missing && !matches!(e.source, StartupSource::Service { .. })).count())
    }
}

impl RaizApp {
    pub fn set_startup(&mut self, id: &str, on: bool) {
        let Some(e) = self.startup.entries.iter().flatten().find(|e| e.id == id).cloned() else { return };
        if self.startup.working.insert(id.to_string()) {
            worker::set_startup(self.engine.clone(), self.tx.clone(), e, on);
        }
    }

    pub fn on_startup_changed(&mut self, ctx: &Context, id: &str, on: bool, result: Result<(), String>) {
        self.startup.working.remove(id);
        match result {
            Ok(()) => {
                if let Some(e) = self.startup.entries.iter_mut().flatten().find(|e| e.id == id) {
                    e.enabled = on;
                }
            }
            Err(e) => self.toast(ctx, ToastKind::Error, i18n::reason(self.lang, &e)),
        }
    }

    pub fn ui_startup(&mut self, ui: &mut Ui) {
        kit::page(ui, 900.0, |ui| kit::title(ui, "Arranque", 27.0));
    }
}
