//! Varios programas seguidos, sin preguntar en cada uno.

use egui::Ui;
use raiz_core::model::Program;

use crate::app::RaizApp;
use crate::kit;
use crate::worker::{self, BatchControl, BatchMsg, BatchStatus};

pub struct BatchState {
    id: u64,
    items: Vec<(Program, BatchStatus)>,
    ctl: BatchControl,
    pub finished: bool,
}

impl RaizApp {
    pub fn start_batch(&mut self) {
        // En el orden en que se ven en la lista.
        let progs: Vec<Program> = self.inv.programs.iter().filter(|p| self.list.checked.contains(&p.id) && !crate::app::is_self(p)).cloned().collect();
        self.list.checked.clear();
        if progs.is_empty() {
            return;
        }
        let id = self.next_id();
        let ctl = BatchControl::default();
        self.batch = Some(BatchState { id, items: progs.iter().cloned().map(|p| (p, BatchStatus::Pending)).collect(), ctl: ctl.clone(), finished: false });
        worker::batch_run(self.engine.clone(), self.tx.clone(), id, progs, self.settings.restore_point, self.settings.permanent_delete, ctl);
    }

    pub fn on_batch_msg(&mut self, bid: u64, msg: BatchMsg) {
        let Some(b) = self.batch.as_mut().filter(|b| b.id == bid) else { return };
        match msg {
            BatchMsg::Item(i, s) => {
                if let Some(slot) = b.items.get_mut(i) {
                    slot.1 = s;
                }
            }
            BatchMsg::Finished => b.finished = true,
        }
    }

    pub fn ui_batch(&mut self, ui: &mut Ui) {
        kit::title(ui, "Varios", 27.0);
    }
}
