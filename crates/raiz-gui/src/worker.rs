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
    /// `launcher`: lanzador que hace la desinstalación (Steam...), si lo hay.
    Prepared { anchors: Anchors, blockers: Vec<ProcessInfo>, can_silent: bool, launcher: Option<String> },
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
    /// Esperando a que el usuario confirme en el lanzador (Steam...).
    Launcher(String),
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

/// Texto legible de la carga de un `panic`.
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    let msg = p.downcast_ref::<&str>().map(|s| (*s).to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "error interno".into());
    format!("error interno: {msg}")
}

/// Ejecuta `f`; si entra en pánico devuelve el texto del pánico.
fn catch<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| panic_text(&*p))
}

/// Lanza un hilo cuyo pánico nunca deja a la interfaz esperando: `on_panic` recibe el
/// texto del pánico y debe enviar el mensaje de fallo que lleve a un estado final.
fn spawn_guarded<F, G>(f: F, on_panic: G)
where
    F: FnOnce() + Send + 'static,
    G: FnOnce(String) + Send + 'static,
{
    thread::spawn(move || {
        if let Err(e) = catch(f) {
            let _ = catch(move || on_panic(e));
        }
    });
}

fn empty_report(prog: &Program) -> ScanReport {
    ScanReport { program_id: prog.id.clone(), program_name: prog.name.clone(), items: Vec::new(), excluded: Vec::new(), still_installed: false, duration_ms: 0 }
}

/// Suma de bytes sin desbordar.
pub fn sum_bytes(it: impl IntoIterator<Item = u64>) -> u64 {
    it.into_iter().fold(0u64, u64::saturating_add)
}

// ---------------------------------------------------------------- arranque

pub fn startup(engine: Engine, tx: Tx, days: u32) {
    let programs_sent = Arc::new(AtomicBool::new(false));
    let store_sent = Arc::new(AtomicBool::new(false));
    let (ps, ss, tx2) = (programs_sent.clone(), store_sent.clone(), tx.clone());
    spawn_guarded(
        move || {
            let _ = catch(|| engine.purge_older_than(days));
            tx.send(Msg::Records(catch(|| engine.records()).unwrap_or_default()));
            let progs = catch(|| engine.programs()).unwrap_or_default();
            programs_sent.store(true, Ordering::SeqCst);
            tx.send(Msg::Programs(progs.clone()));

            let (e2, t2, ss2) = (engine.clone(), tx.clone(), store_sent.clone());
            let store_h = thread::spawn(move || {
                let s = catch(|| e2.store_programs()).unwrap_or_default();
                ss2.store(true, Ordering::SeqCst);
                t2.send(Msg::StorePrograms(s.clone()));
                s
            });
            let e3 = engine.clone();
            let usage_h = thread::spawn(move || catch(|| (e3.usage_index(), e3.processes())).unwrap_or_default());
            let (usage, procs) = usage_h.join().unwrap_or_default();

            let mut all = progs.clone();
            run_stats(&engine, &tx, progs, &all, &procs, &usage);
            if let Ok(store) = store_h.join() {
                all.extend(store.iter().cloned());
                run_stats(&engine, &tx, store, &all, &procs, &usage);
            }
        },
        move |_| {
            if !ps.load(Ordering::SeqCst) {
                tx2.send(Msg::Programs(Vec::new()));
            }
            if !ss.load(Ordering::SeqCst) {
                tx2.send(Msg::StorePrograms(Vec::new()));
            }
        },
    );
}

fn run_stats(engine: &Engine, tx: &Tx, todo: Vec<Program>, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) {
    let queue = Mutex::new(VecDeque::from(todo));
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    // Un mutex envenenado sigue sirviendo: la cola no queda a medias.
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some(p) = next else { break };
                    // Si el motor falla con este programa, se envían datos vacíos y se sigue.
                    let st = catch(|| engine.stats(&p, all, procs, usage)).unwrap_or_default();
                    tx.send(Msg::Stats(p.id.clone(), Box::new(st)));
                    if let Ok(Some(img)) = catch(|| engine.icon(&p, 32)) {
                        tx.send(Msg::Icon(p.id.clone(), img));
                    }
                }
            });
        }
    });
}

pub fn load_records(engine: Engine, tx: Tx) {
    let tx2 = tx.clone();
    spawn_guarded(move || tx.send(Msg::Records(engine.records())), move |_| tx2.send(Msg::Records(Vec::new())));
}

// ---------------------------------------------------------------- cazador y arrastrar

pub fn hunt(engine: Engine, tx: Tx, programs: Vec<Program>, cancel: Arc<AtomicBool>) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let proc_ = engine.pick_window(Duration::from_secs(10), &cancel);
            let msg = match proc_ {
                None => Msg::Hunted { program: None, picked: false },
                Some(p) => {
                    let id = p
                        .exe
                        .as_deref()
                        .and_then(|exe| engine.program_for_path(&programs, exe))
                        .and_then(|i| programs.get(i))
                        .map(|p| p.id.clone());
                    Msg::Hunted { program: id, picked: true }
                }
            };
            tx.send(msg);
        },
        move |_| tx2.send(Msg::Hunted { program: None, picked: false }),
    );
}

pub fn lookup_path(engine: Engine, tx: Tx, programs: Vec<Program>, path: String) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let id = engine.program_for_path(&programs, &path).and_then(|i| programs.get(i)).map(|p| p.id.clone());
            tx.send(Msg::Dropped(id));
        },
        move |_| tx2.send(Msg::Dropped(None)),
    );
}

// ---------------------------------------------------------------- asistente

pub fn wiz_prepare(engine: Engine, tx: Tx, wid: u64, prog: Program, then_force: bool) {
    let (tx2, prog2) = (tx.clone(), prog.clone());
    let prepared = Arc::new(AtomicBool::new(false));
    let prepared2 = prepared.clone();
    spawn_guarded(
        move || {
            let anchors = engine.prepare(&prog);
            let blockers = engine.blocking_processes(&anchors);
            let can_silent = engine.can_uninstall_silently(&prog);
            let launcher = engine.launcher_of(&prog, false);
            prepared.store(true, Ordering::SeqCst);
            tx.send(Msg::Wiz(wid, WizMsg::Prepared { anchors: anchors.clone(), blockers, can_silent, launcher }));
            if then_force {
                wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, ScanMode::Forced);
            }
        },
        move |e| {
            if !prepared2.load(Ordering::SeqCst) {
                tx2.send(Msg::Wiz(wid, WizMsg::Prepared { anchors: Anchors::default(), blockers: Vec::new(), can_silent: false, launcher: None }));
            }
            if then_force {
                tx2.send(Msg::Wiz(wid, WizMsg::Note(WizNote::UninstallFailed(e))));
                tx2.send(Msg::Wiz(wid, WizMsg::Report(Box::new(empty_report(&prog2)))));
            }
        },
    );
}

pub fn wiz_kill(engine: Engine, tx: Tx, wid: u64, anchors: Anchors, pids: Vec<u32>) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let mut error = None;
            for pid in pids {
                if let Err(e) = engine.kill(pid) {
                    error.get_or_insert(e.to_string());
                }
            }
            thread::sleep(Duration::from_millis(300));
            let list = engine.blocking_processes(&anchors);
            tx.send(Msg::Wiz(wid, WizMsg::Blockers { list, error }));
        },
        move |e| tx2.send(Msg::Wiz(wid, WizMsg::Blockers { list: Vec::new(), error: Some(e) })),
    );
}

pub struct RunOpts {
    pub silent: bool,
    pub restore_point: bool,
}

/// Fallo inesperado durante el asistente: nota + informe vacío para llegar a «Revisar».
fn wiz_fail_to_report(tx: &Tx, wid: u64, prog: &Program, e: String) {
    tx.send(Msg::Wiz(wid, WizMsg::Note(WizNote::UninstallFailed(e))));
    tx.send(Msg::Wiz(wid, WizMsg::Report(Box::new(empty_report(prog)))));
}

/// Punto de restauración, desinstalador oficial y búsqueda de restos.
pub fn wiz_run(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, opts: RunOpts, cancel: Arc<AtomicBool>) {
    let (tx2, prog2) = (tx.clone(), prog.clone());
    spawn_guarded(
        move || {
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
        },
        move |e| wiz_fail_to_report(&tx2, wid, &prog2, e),
    );
}

pub fn wiz_scan(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, mode: ScanMode) {
    let (tx2, prog2) = (tx.clone(), prog.clone());
    spawn_guarded(move || wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, mode), move |e| wiz_fail_to_report(&tx2, wid, &prog2, e));
}

fn wiz_scan_inner(engine: &Engine, tx: &Tx, wid: u64, prog: &Program, anchors: &Anchors, mode: ScanMode) {
    tx.send(Msg::Wiz(wid, WizMsg::Scanning));
    let report = engine.scan(prog, anchors, mode, &|stage| tx.send(Msg::Wiz(wid, WizMsg::Stage(stage))));
    tx.send(Msg::Wiz(wid, WizMsg::Report(Box::new(report))));
}

pub fn wiz_execute(engine: Engine, tx: Tx, wid: u64, prog: Program, report: ScanReport, permanent: bool) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let r = engine.execute(&prog, &report, &ExecuteOptions { permanent }).map_err(|e| e.to_string());
            tx.send(Msg::Wiz(wid, WizMsg::Executed(r)));
        },
        move |e| tx2.send(Msg::Wiz(wid, WizMsg::Executed(Err(e)))),
    );
}

pub fn wiz_restore(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let r = engine.restore(&record_id).map_err(|e| e.to_string());
            tx.send(Msg::Wiz(wid, WizMsg::Restored(r)));
        },
        move |e| tx2.send(Msg::Wiz(wid, WizMsg::Restored(Err(e)))),
    );
}

pub fn wiz_empty(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let r = engine.delete_record(&record_id).map_err(|e| e.to_string());
            tx.send(Msg::Wiz(wid, WizMsg::Emptied(r)));
        },
        move |e| tx2.send(Msg::Wiz(wid, WizMsg::Emptied(Err(e)))),
    );
}

// ---------------------------------------------------------------- lote

/// Procesa un programa del lote y anota cada fase con `set`.
fn batch_one(engine: &Engine, prog: &Program, cancel: &AtomicBool, set: &dyn Fn(BatchStatus)) {
    let silent = engine.can_uninstall_silently(prog);
    // Steam y compañía piden confirmación en su propia ventana: se avisa.
    set(match engine.launcher_of(prog, silent) {
        Some(name) => BatchStatus::Launcher(name),
        None => BatchStatus::Uninstalling,
    });
    let anchors = engine.prepare(prog);
    match engine.run_uninstaller(prog, silent, cancel) {
        Err(e) => return set(BatchStatus::Error(e.to_string())),
        Ok(UninstallOutcome::Cancelled) => return set(BatchStatus::Cancelled),
        Ok(UninstallOutcome::NoUninstaller) => return set(BatchStatus::NoUninstaller),
        Ok(UninstallOutcome::Finished { .. }) => {}
    }
    set(BatchStatus::Scanning);
    let mut report = engine.scan(prog, &anchors, ScanMode::AfterUninstall, &|_| {});
    if report.still_installed {
        return set(BatchStatus::StillInstalled);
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

pub fn batch_run(engine: Engine, tx: Tx, bid: u64, progs: Vec<Program>, restore_point: bool, cancel: Arc<AtomicBool>) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            if restore_point {
                if let Some(first) = progs.first() {
                    let _ = catch(|| engine.create_restore_point(first));
                }
            }
            for (i, prog) in progs.iter().enumerate() {
                let set = |s: BatchStatus| tx.send(Msg::Batch(bid, BatchMsg::Item(i, s)));
                if cancel.load(Ordering::SeqCst) {
                    set(BatchStatus::Cancelled);
                    continue;
                }
                // Un pánico en un programa lo marca como fallido y el lote sigue.
                if let Err(e) = catch(|| batch_one(&engine, prog, &cancel, &set)) {
                    set(BatchStatus::Error(e));
                }
            }
            tx.send(Msg::Batch(bid, BatchMsg::Finished));
        },
        move |_| tx2.send(Msg::Batch(bid, BatchMsg::Finished)),
    );
}

// ---------------------------------------------------------------- cuarentena

pub fn q_restore(engine: Engine, tx: Tx, id: String, name: String) {
    let (tx2, name2, e2) = (tx.clone(), name.clone(), engine.clone());
    spawn_guarded(
        move || {
            let result = engine.restore(&id).map_err(|e| e.to_string());
            tx.send(Msg::Quarantine(QOp::Restored { name, result }));
            tx.send(Msg::Records(engine.records()));
        },
        move |e| {
            tx2.send(Msg::Quarantine(QOp::Restored { name: name2, result: Err(e) }));
            tx2.send(Msg::Records(catch(|| e2.records()).unwrap_or_default()));
        },
    );
}

pub fn q_delete(engine: Engine, tx: Tx, id: String, name: String) {
    let (tx2, name2, e2) = (tx.clone(), name.clone(), engine.clone());
    spawn_guarded(
        move || {
            let result = engine.delete_record(&id).map_err(|e| e.to_string());
            tx.send(Msg::Quarantine(QOp::Deleted { name, result }));
            tx.send(Msg::Records(engine.records()));
        },
        move |e| {
            tx2.send(Msg::Quarantine(QOp::Deleted { name: name2, result: Err(e) }));
            tx2.send(Msg::Records(catch(|| e2.records()).unwrap_or_default()));
        },
    );
}

pub fn q_delete_all(engine: Engine, tx: Tx, ids: Vec<String>) {
    let (tx2, e2) = (tx.clone(), engine.clone());
    spawn_guarded(
        move || {
            let mut total = 0u64;
            let mut err = None;
            for id in ids {
                match catch(|| engine.delete_record(&id)) {
                    Ok(Ok(b)) => total = total.saturating_add(b),
                    Ok(Err(e)) => {
                        err.get_or_insert(e.to_string());
                    }
                    Err(e) => {
                        err.get_or_insert(e);
                    }
                }
            }
            tx.send(Msg::Quarantine(QOp::AllDeleted(match err {
                Some(e) => Err(e),
                None => Ok(total),
            })));
            tx.send(Msg::Records(engine.records()));
        },
        move |e| {
            tx2.send(Msg::Quarantine(QOp::AllDeleted(Err(e))));
            tx2.send(Msg::Records(catch(|| e2.records()).unwrap_or_default()));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn catch_reports_panic_text() {
        assert_eq!(catch(|| 5), Ok(5));
        assert_eq!(catch(|| -> u8 { panic!("boom") }).unwrap_err(), "error interno: boom");
        let s = String::from("fmt");
        assert!(catch(move || -> u8 { panic!("{s}") }).unwrap_err().contains("fmt"));
    }

    #[test]
    fn guarded_runs_fallback_on_panic() {
        let (tx, rx) = channel::<String>();
        let tx2 = tx.clone();
        spawn_guarded(move || panic!("x"), move |e| tx2.send(e).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().contains('x'));
        spawn_guarded(move || tx.send("ok".into()).unwrap(), |_| panic!("no debe llamarse"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "ok");
    }

    #[test]
    fn sums_saturate() {
        assert_eq!(sum_bytes([u64::MAX, 5, u64::MAX]), u64::MAX);
        assert_eq!(sum_bytes(std::iter::empty()), 0);
        assert_eq!(sum_bytes([1, 2, 3]), 6);
    }

    #[test]
    fn empty_report_is_empty() {
        let p = Engine::demo().programs().remove(0);
        assert!(empty_report(&p).items.is_empty());
    }
}
