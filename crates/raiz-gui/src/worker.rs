//! Hilos de trabajo: todo lo que toca el motor corre fuera del hilo de la interfaz y
//! avisa con mensajes (`std::sync::mpsc`) más un `request_repaint`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use raiz_core::engine::ExecuteOptions;
use raiz_core::model::*;
use raiz_core::quarantine::{Record, RestoreReport};
use raiz_core::usage::UsageIndex;
use raiz_core::Engine;

/// Envía mensajes a la interfaz y la despierta.
#[derive(Clone)]
pub struct Tx {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Tx {
    pub fn new(tx: Sender<Msg>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
}

pub enum Msg {
    Programs(Vec<Program>),
    StorePrograms(Vec<Program>),
    Records(Vec<Record>),
    Stats(String, Box<ProgramStats>),
    Icon(String, IconImage),
    /// Resultado del cazador: id del programa (si se reconoció) y si hubo una ventana.
    Hunted { program: Option<String>, picked: bool },
    Dropped(Option<String>),
    Wiz(u64, WizMsg),
    Batch(u64, BatchMsg),
    Quarantine(QOp),
}

pub enum WizNote {
    NoUninstaller,
    UninstallFailed(String),
}

pub enum WizMsg {
    Prepared { anchors: Anchors, blockers: Vec<ProcessInfo>, can_silent: bool },
    Blockers { list: Vec<ProcessInfo>, error: Option<String> },
    RestorePointFailed(String),
    Note(WizNote),
    /// Empieza la búsqueda de restos.
    Scanning,
    Stage(ScanStage),
    Report(Box<ScanReport>),
    Executed(Result<Record, String>),
    Restored(Result<RestoreReport, String>),
    Emptied(Result<u64, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BatchStatus {
    Pending,
    Uninstalling,
    Scanning,
    Removing,
    Done { count: usize, bytes: u64 },
    StillInstalled,
    NoUninstaller,
    Error(String),
    Cancelled,
}

pub enum BatchMsg {
    Item(usize, BatchStatus),
    Finished,
}

pub enum QOp {
    Restored { name: String, result: Result<RestoreReport, String> },
    Deleted { name: String, result: Result<u64, String> },
    AllDeleted(Result<u64, String>),
}

fn spawn<F: FnOnce() + Send + 'static>(f: F) {
    thread::spawn(f);
}

// ---------------------------------------------------------------- arranque

pub fn startup(engine: Engine, tx: Tx, days: u32) {
    spawn(move || {
        let _ = engine.purge_older_than(days);
        tx.send(Msg::Records(engine.records()));
        let progs = engine.programs();
        tx.send(Msg::Programs(progs.clone()));

        let (e2, t2) = (engine.clone(), tx.clone());
        let store_h = thread::spawn(move || {
            let s = e2.store_programs();
            t2.send(Msg::StorePrograms(s.clone()));
            s
        });
        let e3 = engine.clone();
        let usage_h = thread::spawn(move || (e3.usage_index(), e3.processes()));
        let (usage, procs) = usage_h.join().unwrap_or_default();

        let mut all = progs.clone();
        run_stats(&engine, &tx, progs, &all, &procs, &usage);
        if let Ok(store) = store_h.join() {
            all.extend(store.iter().cloned());
            run_stats(&engine, &tx, store, &all, &procs, &usage);
        }
    });
}

fn run_stats(engine: &Engine, tx: &Tx, todo: Vec<Program>, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) {
    let queue = Mutex::new(VecDeque::from(todo));
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                    let Some(p) = next else { break };
                    let st = engine.stats(&p, all, procs, usage);
                    tx.send(Msg::Stats(p.id.clone(), Box::new(st)));
                    if let Some(img) = engine.icon(&p, 32) {
                        tx.send(Msg::Icon(p.id.clone(), img));
                    }
                }
            });
        }
    });
}

pub fn load_records(engine: Engine, tx: Tx) {
    spawn(move || tx.send(Msg::Records(engine.records())));
}

// ---------------------------------------------------------------- cazador y arrastrar

pub fn hunt(engine: Engine, tx: Tx, programs: Vec<Program>, cancel: Arc<AtomicBool>) {
    spawn(move || {
        let proc_ = engine.pick_window(Duration::from_secs(10), &cancel);
        let msg = match proc_ {
            None => Msg::Hunted { program: None, picked: false },
            Some(p) => {
                let id = p
                    .exe
                    .as_deref()
                    .and_then(|exe| engine.program_for_path(&programs, exe))
                    .map(|i| programs[i].id.clone());
                Msg::Hunted { program: id, picked: true }
            }
        };
        tx.send(msg);
    });
}

pub fn lookup_path(engine: Engine, tx: Tx, programs: Vec<Program>, path: String) {
    spawn(move || {
        let id = engine.program_for_path(&programs, &path).map(|i| programs[i].id.clone());
        tx.send(Msg::Dropped(id));
    });
}

// ---------------------------------------------------------------- asistente

pub fn wiz_prepare(engine: Engine, tx: Tx, wid: u64, prog: Program, then_force: bool) {
    spawn(move || {
        let anchors = engine.prepare(&prog);
        let blockers = engine.blocking_processes(&anchors);
        let can_silent = engine.can_uninstall_silently(&prog);
        tx.send(Msg::Wiz(wid, WizMsg::Prepared { anchors: anchors.clone(), blockers, can_silent }));
        if then_force {
            wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, ScanMode::Forced);
        }
    });
}

pub fn wiz_kill(engine: Engine, tx: Tx, wid: u64, anchors: Anchors, pids: Vec<u32>) {
    spawn(move || {
        let mut error = None;
        for pid in pids {
            if let Err(e) = engine.kill(pid) {
                error.get_or_insert(e.to_string());
            }
        }
        thread::sleep(Duration::from_millis(300));
        let list = engine.blocking_processes(&anchors);
        tx.send(Msg::Wiz(wid, WizMsg::Blockers { list, error }));
    });
}

pub struct RunOpts {
    pub silent: bool,
    pub restore_point: bool,
}

/// Punto de restauración, desinstalador oficial y búsqueda de restos.
pub fn wiz_run(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, opts: RunOpts, cancel: Arc<AtomicBool>) {
    spawn(move || {
        if opts.restore_point {
            if let Err(e) = engine.create_restore_point(&prog) {
                tx.send(Msg::Wiz(wid, WizMsg::RestorePointFailed(e.to_string())));
            }
        }
        let mode = match engine.run_uninstaller(&prog, opts.silent, &cancel) {
            Ok(UninstallOutcome::NoUninstaller) => {
                tx.send(Msg::Wiz(wid, WizMsg::Note(WizNote::NoUninstaller)));
                ScanMode::Forced
            }
            Ok(_) => ScanMode::AfterUninstall,
            Err(e) => {
                tx.send(Msg::Wiz(wid, WizMsg::Note(WizNote::UninstallFailed(e.to_string()))));
                ScanMode::AfterUninstall
            }
        };
        wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, mode);
    });
}

pub fn wiz_scan(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, mode: ScanMode) {
    spawn(move || wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, mode));
}

fn wiz_scan_inner(engine: &Engine, tx: &Tx, wid: u64, prog: &Program, anchors: &Anchors, mode: ScanMode) {
    tx.send(Msg::Wiz(wid, WizMsg::Scanning));
    let report = engine.scan(prog, anchors, mode, &|stage| tx.send(Msg::Wiz(wid, WizMsg::Stage(stage))));
    tx.send(Msg::Wiz(wid, WizMsg::Report(Box::new(report))));
}

pub fn wiz_execute(engine: Engine, tx: Tx, wid: u64, prog: Program, report: ScanReport, permanent: bool) {
    spawn(move || {
        let r = engine.execute(&prog, &report, &ExecuteOptions { permanent }).map_err(|e| e.to_string());
        tx.send(Msg::Wiz(wid, WizMsg::Executed(r)));
    });
}

pub fn wiz_restore(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    spawn(move || {
        let r = engine.restore(&record_id).map_err(|e| e.to_string());
        tx.send(Msg::Wiz(wid, WizMsg::Restored(r)));
    });
}

pub fn wiz_empty(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    spawn(move || {
        let r = engine.delete_record(&record_id).map_err(|e| e.to_string());
        tx.send(Msg::Wiz(wid, WizMsg::Emptied(r)));
    });
}

// ---------------------------------------------------------------- lote

pub fn batch_run(engine: Engine, tx: Tx, bid: u64, progs: Vec<Program>, restore_point: bool, cancel: Arc<AtomicBool>) {
    spawn(move || {
        if restore_point {
            if let Some(first) = progs.first() {
                let _ = engine.create_restore_point(first);
            }
        }
        for (i, prog) in progs.iter().enumerate() {
            let set = |s: BatchStatus| tx.send(Msg::Batch(bid, BatchMsg::Item(i, s)));
            if cancel.load(Ordering::SeqCst) {
                set(BatchStatus::Cancelled);
                continue;
            }
            set(BatchStatus::Uninstalling);
            let silent = engine.can_uninstall_silently(prog);
            let anchors = engine.prepare(prog);
            match engine.run_uninstaller(prog, silent, &cancel) {
                Err(e) => {
                    set(BatchStatus::Error(e.to_string()));
                    continue;
                }
                Ok(UninstallOutcome::Cancelled) => {
                    set(BatchStatus::Cancelled);
                    continue;
                }
                Ok(UninstallOutcome::NoUninstaller) => {
                    set(BatchStatus::NoUninstaller);
                    continue;
                }
                Ok(UninstallOutcome::Finished { .. }) => {}
            }
            set(BatchStatus::Scanning);
            let mut report = engine.scan(prog, &anchors, ScanMode::AfterUninstall, &|_| {});
            if report.still_installed {
                set(BatchStatus::StillInstalled);
                continue;
            }
            for it in &mut report.items {
                it.selected = it.confidence == Confidence::High;
            }
            set(BatchStatus::Removing);
            match engine.execute(prog, &report, &ExecuteOptions { permanent: false }) {
                Ok(rec) => set(BatchStatus::Done { count: report.selected_count(), bytes: rec.bytes }),
                Err(e) => set(BatchStatus::Error(e.to_string())),
            }
        }
        tx.send(Msg::Batch(bid, BatchMsg::Finished));
    });
}

// ---------------------------------------------------------------- cuarentena

pub fn q_restore(engine: Engine, tx: Tx, id: String, name: String) {
    spawn(move || {
        let result = engine.restore(&id).map_err(|e| e.to_string());
        tx.send(Msg::Quarantine(QOp::Restored { name, result }));
        tx.send(Msg::Records(engine.records()));
    });
}

pub fn q_delete(engine: Engine, tx: Tx, id: String, name: String) {
    spawn(move || {
        let result = engine.delete_record(&id).map_err(|e| e.to_string());
        tx.send(Msg::Quarantine(QOp::Deleted { name, result }));
        tx.send(Msg::Records(engine.records()));
    });
}

pub fn q_delete_all(engine: Engine, tx: Tx, ids: Vec<String>) {
    spawn(move || {
        let mut total = 0u64;
        let mut err = None;
        for id in ids {
            match engine.delete_record(&id) {
                Ok(b) => total += b,
                Err(e) => {
                    err.get_or_insert(e.to_string());
                }
            }
        }
        tx.send(Msg::Quarantine(QOp::AllDeleted(match err {
            Some(e) => Err(e),
            None => Ok(total),
        })));
        tx.send(Msg::Records(engine.records()));
    });
}
