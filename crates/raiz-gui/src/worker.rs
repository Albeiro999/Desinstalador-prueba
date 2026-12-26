//! Hilos de trabajo: todo lo que toca el motor corre fuera del hilo de la interfaz y
//! avisa con mensajes (`std::sync::mpsc`) más un `request_repaint`.
//!
//! Ningún pánico deja a la interfaz esperando: cada trabajo manda siempre un mensaje final.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use raiz_core::Engine;
use raiz_core::cleanup::{CleanOutcome, JunkGroup, JunkKind};
use raiz_core::engine::ExecuteOptions;
use raiz_core::history::HistoryEvent;
use raiz_core::model::*;
use raiz_core::quarantine::{Record, RestoreReport};
use raiz_core::rescue::Unsafe;
use raiz_core::startup::StartupEntry;
use raiz_core::update::Release;
use raiz_core::usage::UsageIndex;

/// Lado de los iconos que se piden a Windows. Se reducen al tamaño de pantalla al pintarlos.
pub const ICON_SIZE: u32 = 64;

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
    /// Hora de la interfaz, en segundos.
    pub fn now(&self) -> f64 {
        self.ctx.input(|i| i.time)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
}

type Res<T> = Result<T, String>;

pub enum Msg {
    /// Inventario. El número distingue una carga de la siguiente: lo atrasado se ignora.
    Inventory(u64, InvMsg),
    Disk(DiskSpace),
    Records(Vec<Record>),
    History(Vec<HistoryEvent>),
    /// La ventana que se eligió: si hubo clic y qué archivo la abrió, si Windows lo dice.
    Picked { clicked: bool, exe: Option<String> },
    /// De qué programa es el archivo de la petición `ask`. `complete`: ¿estaban ya las apps de la Store?
    Found { ask: u64, path: String, complete: bool, program: Option<String> },
    /// Se ha soltado algo que no es un programa ni un acceso directo.
    NotAProgram,
    /// Otra Raíz que se abrió pide enseñar un programa (o solo la ventana).
    Show(Option<String>),
    Wiz(u64, WizMsg),
    Batch(u64, BatchMsg),
    Quarantine(QOp),
    /// El número es cuántos cambios había hecho el usuario al empezar a leer.
    Startup(u64, Vec<StartupEntry>),
    StartupChanged { id: String, enabled: bool, result: Res<()> },
    Orphans(u64, OrphanMsg),
    Junk(u64, JunkMsg),
    /// `asked`: lo pidió el usuario, así que también se le dice que no hay nada nuevo.
    Update { asked: bool, result: Res<Option<Release>> },
}

pub enum InvMsg {
    Programs(Vec<Program>),
    Store(Vec<Program>),
    /// Uso y actividad. El tamaño que trae es el que declara su instalador.
    Stats(String, Box<ProgramStats>),
    /// Lo que ocupa de verdad.
    Size(String, Option<u64>),
    Icon(String, IconImage),
    /// Ya se midió todo.
    Done,
}

pub enum WizNote {
    NoUninstaller,
    UninstallFailed(String),
    /// Falló la búsqueda de restos.
    ScanFailed(String),
}

pub enum WizMsg {
    /// `launcher`: lanzador que hace la desinstalación (Steam...), si lo hay.
    Prepared { anchors: Box<Anchors>, blockers: Vec<ProcessInfo>, can_silent: bool, launcher: Option<String> },
    Blockers { list: Vec<ProcessInfo>, error: Option<String> },
    /// Creando el punto de restauración.
    RestorePoint,
    RestorePointFailed(String),
    /// Ya está en marcha el desinstalador del programa.
    Uninstalling,
    /// El programa es de un solo usuario y su desinstalador pide permisos de administrador.
    NeedsAdmin { exe: String },
    Note(WizNote),
    /// Empieza la búsqueda de restos.
    Scanning,
    Stage(ScanStage),
    Found { kind: LeftoverKind, location: String },
    Report(Box<ScanReport>),
    Executed(Res<Record>),
    Restored(Res<RestoreReport>),
    Emptied(Res<u64>),
    /// No se encontró la ventana del desinstalador.
    WindowNotFound,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BatchStatus {
    Pending,
    Uninstalling,
    /// Esperando a que el usuario confirme en el lanzador (Steam...).
    Launcher(String),
    Scanning,
    Removing,
    /// `count`: restos quitados, `later` de ellos al reiniciar. `failed`: los que no se pudo, y por
    /// qué. `freed`: lo que liberó el desinstalador. `bytes`: restos guardados, en `records`. `mine`:
    /// los del usuario, que no caducan. `rest`: lo que se deja porque no es seguro que sea suyo, o es
    /// del usuario.
    Done { count: usize, later: usize, failed: Vec<(String, String)>, bytes: u64, mine: u64, freed: u64, rest: Vec<Leftover>, stays: Stays, records: Vec<String> },
    StillInstalled,
    NoUninstaller,
    /// Su desinstalador pide permisos de administrador: hay que hacerlo aparte.
    NeedsAdmin,
    /// Con él se irían cosas del usuario: que lo haga aparte, donde se le avisa.
    Yours(Personal),
    Error(String),
    Skipped,
    Cancelled,
}

impl BatchStatus {
    pub fn running(&self) -> bool {
        matches!(self, Self::Uninstalling | Self::Launcher(_) | Self::Scanning | Self::Removing)
    }
}

pub enum BatchMsg {
    /// Creando antes el punto de restauración.
    RestorePoint,
    RestorePointFailed(String),
    Item(usize, BatchStatus),
    Finished,
    /// Lo que se quitó después de lo que se había quedado de ese programa.
    Rest(usize, Res<Record>),
    RestDone,
}

pub enum QOp {
    Restored { id: String, name: String, result: Res<RestoreReport> },
    Deleted { id: String, name: String, result: Res<u64> },
    AllDeleted(Res<u64>),
}

pub enum OrphanMsg {
    Stage(ScanStage),
    Report(Box<ScanReport>),
    Removed(Res<Record>),
}

pub enum JunkMsg {
    Kind(JunkKind),
    Found(Vec<JunkGroup>),
    Freed(u64),
    Cleaned(Res<CleanOutcome>),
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

/// Ejecuta algo del motor: el error y el pánico acaban en el mismo texto.
fn attempt<R>(f: impl FnOnce() -> anyhow::Result<R>) -> Res<R> {
    catch(f)?.map_err(|e| format!("{e:#}"))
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
    ScanReport { program_id: prog.id.clone(), program_name: prog.name.clone(), ..ScanReport::default() }
}

/// Suma de bytes sin desbordar.
pub fn sum_bytes(it: impl IntoIterator<Item = u64>) -> u64 {
    it.into_iter().fold(0u64, u64::saturating_add)
}

// ---------------------------------------------------------------- inventario

/// Vacía lo caducado de la cuarentena y carga programas, tamaños, iconos y uso.
pub fn load_inventory(engine: Engine, tx: Tx, generation: u64, days: u32) {
    thread::spawn(move || {
        let send = |m: InvMsg| tx.send(Msg::Inventory(generation, m));
        let _ = catch(|| engine.look_restore_points());
        let _ = catch(|| engine.expire(days));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
        let progs = catch(|| engine.programs()).unwrap_or_default();
        send(InvMsg::Programs(progs.clone()));

        // Lo rápido de todos (icono y uso) y después cuánto ocupa cada uno, que es recorrer sus
        // carpetas y puede tardar. Las aplicaciones de la Store llegan más tarde, pero se ponen en la
        // misma cola: un programa enorme no las hace esperar.
        let (know, known) = channel::<Arc<(Vec<ProcessInfo>, UsageIndex)>>();
        let (queue, waiting) = channel::<(Program, Arc<Vec<Program>>)>();
        thread::scope(|s| {
            let (engine, send, progs, later) = (&engine, &send, &progs, queue.clone());
            s.spawn(move || {
                let list = catch(|| engine.store_programs()).unwrap_or_default();
                send(InvMsg::Store(list.clone()));
                let all: Vec<Program> = progs.iter().chain(&list).cloned().collect();
                if let Ok(k) = known.recv() {
                    glance(engine, send, &list, &all, &k.0, &k.1);
                }
                weigh(&later, list, all);
            });
            s.spawn(move || four_at_once(waiting, |(p, all)| send(InvMsg::Size(p.id.clone(), catch(|| engine.size(&p, &all)).unwrap_or(p.estimated_size)))));
            let k = Arc::new((catch(|| engine.processes()).unwrap_or_default(), catch(|| engine.usage_index()).unwrap_or_default()));
            let _ = know.send(k.clone());
            glance(engine, send, progs, progs, &k.0, &k.1);
            weigh(&queue, progs.clone(), progs.clone());
            drop(queue);
        });
        send(InvMsg::Done);
    });
}

/// Icono y uso de cada programa.
fn glance(engine: &Engine, send: &(dyn Fn(InvMsg) + Sync), todo: &[Program], all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) {
    let (queue, waiting) = channel();
    for p in todo {
        let _ = queue.send(p);
    }
    drop(queue);
    four_at_once(waiting, |p| {
        if let Ok(Some(img)) = catch(|| engine.icon(p, ICON_SIZE)) {
            send(InvMsg::Icon(p.id.clone(), img));
        }
        // Si el motor falla con este programa, se envían datos vacíos y se sigue.
        let st = catch(|| engine.activity(p, all, procs, usage)).unwrap_or_else(|_| ProgramStats { size_bytes: p.estimated_size, ..Default::default() });
        send(InvMsg::Stats(p.id.clone(), Box::new(st)));
    });
}

/// Pone a la cola cuánto ocupa cada uno. Primero los que no declaran nada y los más grandes: los que
/// más cambian lo que se ve.
fn weigh(queue: &Sender<(Program, Arc<Vec<Program>>)>, mut todo: Vec<Program>, all: Vec<Program>) {
    let all = Arc::new(all);
    todo.sort_by_key(|p| std::cmp::Reverse(p.estimated_size.unwrap_or(u64::MAX)));
    for p in todo {
        let _ = queue.send((p, all.clone()));
    }
}

/// Hace el trabajo según va llegando, cuatro a la vez. Acaba cuando ya no puede llegar más.
fn four_at_once<T: Send>(todo: Receiver<T>, work: impl Fn(T) + Sync) {
    let todo = Mutex::new(todo);
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    // Un mutex envenenado sigue sirviendo: la cola no queda a medias.
                    let next = todo.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(x) = next else { break };
                    work(x);
                }
            });
        }
    });
}

fn send_records(engine: &Engine, tx: &Tx) {
    tx.send(Msg::Records(catch(|| engine.records()).unwrap_or_default()));
    tx.send(Msg::History(catch(|| engine.history()).unwrap_or_default()));
}

fn send_disk(engine: &Engine, tx: &Tx) {
    if let Ok(Some(d)) = catch(|| engine.disk()) {
        tx.send(Msg::Disk(d));
    }
}

pub fn load_records(engine: Engine, tx: Tx) {
    thread::spawn(move || {
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
    });
}

// ---------------------------------------------------------------- elegir ventana y arrastrar

pub fn hunt(engine: Engine, tx: Tx, cancel: Arc<AtomicBool>) {
    let tx2 = tx.clone();
    spawn_guarded(
        move || {
            let window = engine.pick_window(Duration::from_secs(10), &cancel);
            tx.send(Msg::Picked { clicked: window.is_some(), exe: window.and_then(|p| p.exe) });
        },
        move |_| tx2.send(Msg::Picked { clicked: false, exe: None }),
    );
}

/// De qué programa de la lista es un archivo.
pub fn lookup_path(engine: Engine, tx: Tx, ask: u64, programs: Vec<Program>, complete: bool, path: String) {
    thread::spawn(move || {
        let program = catch(|| engine.program_for_path(&programs, &path).and_then(|i| programs.get(i)).map(|p| p.id.clone())).unwrap_or_default();
        tx.send(Msg::Found { ask, path, complete, program });
    });
}

// ---------------------------------------------------------------- asistente

/// Por si han encendido o apagado la protección del sistema con Raíz abierta.
pub fn look_restore_points(engine: Engine, tx: Tx) {
    thread::spawn(move || {
        let _ = catch(|| engine.look_restore_points());
        tx.ctx.request_repaint();
    });
}

pub fn wiz_prepare(engine: Engine, tx: Tx, wid: u64, prog: Program, then_force: bool) {
    thread::spawn(move || {
        let _ = catch(|| engine.look_restore_points());
        let anchors = catch(|| engine.prepare(&prog)).unwrap_or_default();
        let blockers = catch(|| engine.blocking_processes(&prog, &anchors)).unwrap_or_default();
        let can_silent = catch(|| engine.can_uninstall_silently(&prog)).unwrap_or(false);
        let launcher = catch(|| engine.launcher_of(&prog, false)).unwrap_or_default();
        tx.send(Msg::Wiz(wid, WizMsg::Prepared { anchors: Box::new(anchors.clone()), blockers, can_silent, launcher }));
        if then_force {
            wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, ScanMode::Forced);
        }
    });
}

pub fn wiz_kill(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, pids: Vec<u32>) {
    thread::spawn(move || {
        let mut error = None;
        for pid in pids {
            if let Err(e) = attempt(|| engine.kill(pid)) {
                error.get_or_insert(e);
            }
        }
        thread::sleep(Duration::from_millis(300));
        let list = catch(|| engine.blocking_processes(&prog, &anchors)).unwrap_or_default();
        tx.send(Msg::Wiz(wid, WizMsg::Blockers { list, error }));
    });
}

#[derive(Clone, Copy)]
pub struct RunOpts {
    pub silent: bool,
    pub restore_point: bool,
    /// El usuario aceptó darle permisos de administrador al desinstalador.
    pub admin: bool,
}

/// Lo que más se atasca es el desinstalador de cada programa: se apunta cuál era y cómo acabó.
fn run_uninstaller(engine: &Engine, prog: &Program, silent: bool, admin: bool, cancel: &AtomicBool) -> anyhow::Result<UninstallOutcome> {
    if let Some(c) = engine.uninstall_command(prog, silent) {
        crate::crash::log(&format!("{}: se abre {}", prog.name, c.url.as_deref().unwrap_or(&c.command_line)));
    }
    let r = engine.run_uninstaller(prog, silent, admin, cancel);
    match &r {
        Ok(UninstallOutcome::Finished { exit_code: Some(n) }) => crate::crash::log(&format!("{}: su desinstalador ha terminado con el código {n}.", prog.name)),
        Ok(UninstallOutcome::Finished { .. }) => crate::crash::log(&format!("{}: su desinstalador ha terminado.", prog.name)),
        Ok(UninstallOutcome::Cancelled) => crate::crash::log(&format!("{}: se ha dejado de esperar a su desinstalador.", prog.name)),
        _ => {}
    }
    r
}

/// Punto de restauración, desinstalador oficial y búsqueda de restos.
pub fn wiz_run(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, opts: RunOpts, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        let send = |m| tx.send(Msg::Wiz(wid, m));
        if opts.restore_point {
            // Si no los hay, ya lo dice la primera pantalla. Pero pueden haberlos encendido con ella delante.
            let told = engine.no_restore_points();
            let _ = catch(|| engine.look_restore_points());
            if let (Some(_), Some(why)) = (told, engine.no_restore_points()) {
                crate::crash::log(&format!("{}: sin punto de restauración: {why}.", prog.name));
            } else {
                send(WizMsg::RestorePoint);
                if let Err(e) = attempt(|| engine.create_restore_point(&prog)) {
                    send(WizMsg::RestorePointFailed(e));
                }
            }
        }
        send(WizMsg::Uninstalling);
        let mode = match attempt(|| run_uninstaller(&engine, &prog, opts.silent, opts.admin, &cancel)) {
            Ok(UninstallOutcome::NeedsAdmin { exe }) => return send(WizMsg::NeedsAdmin { exe }),
            Ok(UninstallOutcome::NoUninstaller) => {
                send(WizMsg::Note(WizNote::NoUninstaller));
                ScanMode::Forced
            }
            Ok(_) => ScanMode::AfterUninstall,
            Err(e) => {
                send(WizMsg::Note(WizNote::UninstallFailed(e)));
                ScanMode::AfterUninstall
            }
        };
        wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, mode);
    });
}

pub fn wiz_show_window(engine: Engine, tx: Tx, wid: u64) {
    thread::spawn(move || {
        if !catch(|| engine.p.sys.show_uninstaller_window()).unwrap_or(false) {
            tx.send(Msg::Wiz(wid, WizMsg::WindowNotFound));
        }
    });
}

pub fn wiz_scan(engine: Engine, tx: Tx, wid: u64, prog: Program, anchors: Anchors, mode: ScanMode) {
    thread::spawn(move || wiz_scan_inner(&engine, &tx, wid, &prog, &anchors, mode));
}

fn wiz_scan_inner(engine: &Engine, tx: &Tx, wid: u64, prog: &Program, anchors: &Anchors, mode: ScanMode) {
    let send = |m| tx.send(Msg::Wiz(wid, m));
    send(WizMsg::Scanning);
    let progress = |ev: ScanEvent| {
        send(match ev {
            ScanEvent::Stage(s) => WizMsg::Stage(s),
            ScanEvent::Found { kind, location } => WizMsg::Found { kind, location: location.to_string() },
        });
    };
    let report = catch(|| engine.scan(prog, anchors, mode, &progress)).unwrap_or_else(|e| {
        send(WizMsg::Note(WizNote::ScanFailed(e)));
        empty_report(prog)
    });
    send(WizMsg::Report(Box::new(report)));
}

pub fn wiz_execute(engine: Engine, tx: Tx, wid: u64, prog: Program, report: ScanReport, opts: ExecuteOptions) {
    thread::spawn(move || {
        tx.send(Msg::Wiz(wid, WizMsg::Executed(attempt(|| engine.execute(&prog, &report, &opts)))));
        send_disk(&engine, &tx);
    });
}

pub fn wiz_restore(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    thread::spawn(move || tx.send(Msg::Wiz(wid, WizMsg::Restored(attempt(|| engine.restore(&record_id))))));
}

pub fn wiz_empty(engine: Engine, tx: Tx, wid: u64, record_id: String) {
    thread::spawn(move || {
        tx.send(Msg::Wiz(wid, WizMsg::Emptied(attempt(|| engine.delete_record(&record_id)))));
        send_disk(&engine, &tx);
    });
}

// ---------------------------------------------------------------- varios a la vez

/// Órdenes para la desinstalación de varios: parar todo o saltarse el actual.
#[derive(Clone, Default)]
pub struct BatchControl {
    stop: Arc<AtomicBool>,
    skip: Arc<AtomicBool>,
}

impl BatchControl {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.skip.store(true, Ordering::SeqCst);
    }
    pub fn skip(&self) {
        self.skip.store(true, Ordering::SeqCst);
    }
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// Procesa un programa y anota cada fase con `set`.
fn batch_one(engine: &Engine, prog: &Program, ctl: &BatchControl, permanent: bool, set: &dyn Fn(BatchStatus)) {
    let silent = engine.can_uninstall_silently(prog);
    // Steam y compañía piden confirmación en su propia ventana: se avisa.
    set(match engine.launcher_of(prog, silent) {
        Some(name) => BatchStatus::Launcher(name),
        None => BatchStatus::Uninstalling,
    });
    let anchors = engine.prepare(prog);
    if let Some((_, kind)) = anchors.yours {
        return set(BatchStatus::Yours(kind));
    }
    match run_uninstaller(engine, prog, silent, false, &ctl.skip) {
        Err(e) => return set(e.downcast_ref::<Unsafe>().map_or_else(|| BatchStatus::Error(format!("{e:#}")), |u| BatchStatus::Yours(u.0))),
        Ok(UninstallOutcome::Cancelled) => return set(if ctl.stopping() { BatchStatus::Cancelled } else { BatchStatus::Skipped }),
        Ok(UninstallOutcome::NoUninstaller) => return set(BatchStatus::NoUninstaller),
        Ok(UninstallOutcome::NeedsAdmin { .. }) => return set(BatchStatus::NeedsAdmin),
        Ok(UninstallOutcome::Finished { .. }) => {}
    }
    set(BatchStatus::Scanning);
    let report = engine.scan(prog, &anchors, ScanMode::AfterUninstall, &|_| {});
    if report.still_installed {
        return set(BatchStatus::StillInstalled);
    }
    set(BatchStatus::Removing);
    let stays = report.stays();
    match engine.execute(prog, &report, &ExecuteOptions { permanent, forced: false }) {
        Ok(rec) => {
            let failed: Vec<_> = rec.failed().into_iter().map(|(place, why)| (place.to_string(), why.to_string())).collect();
            let rest = report.items.into_iter().filter(|i| !i.selected).collect();
            set(BatchStatus::Done { count: rec.items.len() - failed.len(), later: rec.at_restart(), failed, bytes: rec.bytes, mine: 0, freed: report.uninstaller_bytes, rest, stays, records: vec![rec.id] });
        }
        Err(e) => set(BatchStatus::Error(format!("{e:#}"))),
    }
}

pub fn batch_run(engine: Engine, tx: Tx, bid: u64, progs: Vec<Program>, restore_point: bool, permanent: bool, ctl: BatchControl) {
    thread::spawn(move || {
        if let Some(first) = progs.first().filter(|_| restore_point) {
            tx.send(Msg::Batch(bid, BatchMsg::RestorePoint));
            if let Err(e) = attempt(|| engine.create_restore_point(first)) {
                tx.send(Msg::Batch(bid, BatchMsg::RestorePointFailed(e)));
            }
        }
        for (i, prog) in progs.iter().enumerate() {
            let set = |s: BatchStatus| tx.send(Msg::Batch(bid, BatchMsg::Item(i, s)));
            ctl.skip.store(false, Ordering::SeqCst);
            if ctl.stopping() {
                set(BatchStatus::Cancelled);
                continue;
            }
            // Un pánico en un programa lo marca como fallido y se sigue con el siguiente.
            if let Err(e) = catch(|| batch_one(&engine, prog, &ctl, permanent, &set)) {
                set(BatchStatus::Error(e));
            }
        }
        tx.send(Msg::Batch(bid, BatchMsg::Finished));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
    });
}

/// Quita lo que se había quedado de varios programas y el usuario ha marcado. El número es el del
/// programa en la tanda.
pub fn batch_rest(engine: Engine, tx: Tx, bid: u64, todo: Vec<(usize, Program, Vec<Leftover>)>, permanent: bool) {
    thread::spawn(move || {
        for (i, prog, items) in todo {
            // Lo del usuario se guarda aparte: con lo demás, nada de aquello caducaría.
            let (mine, other): (Vec<Leftover>, Vec<Leftover>) = items.into_iter().partition(|it| it.personal.is_some());
            for items in [other, mine].into_iter().filter(|x| !x.is_empty()) {
                let report = ScanReport { items, ..ScanReport::default() };
                let res = attempt(|| engine.execute_rest(&prog, &report, permanent));
                tx.send(Msg::Batch(bid, BatchMsg::Rest(i, res)));
            }
        }
        tx.send(Msg::Batch(bid, BatchMsg::RestDone));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
    });
}

// ---------------------------------------------------------------- lo guardado por si acaso

pub fn q_restore(engine: Engine, tx: Tx, id: String, name: String) {
    thread::spawn(move || {
        let result = attempt(|| engine.restore(&id));
        tx.send(Msg::Quarantine(QOp::Restored { id, name, result }));
        send_records(&engine, &tx);
    });
}

pub fn q_delete(engine: Engine, tx: Tx, id: String, name: String) {
    thread::spawn(move || {
        let result = attempt(|| engine.delete_record(&id));
        tx.send(Msg::Quarantine(QOp::Deleted { id, name, result }));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
    });
}

pub fn q_delete_all(engine: Engine, tx: Tx, ids: Vec<String>) {
    thread::spawn(move || {
        let mut total = 0u64;
        let mut err = None;
        for id in ids {
            match attempt(|| engine.delete_record(&id)) {
                Ok(b) => total = total.saturating_add(b),
                Err(e) => {
                    err.get_or_insert(e);
                }
            }
        }
        tx.send(Msg::Quarantine(QOp::AllDeleted(err.map_or(Ok(total), Err))));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
    });
}

// ---------------------------------------------------------------- limpieza, arranque y avisos

/// Repaso en segundo plano al abrir: arranque, temporales y sobras, uno detrás de otro.
pub fn survey(engine: Engine, tx: Tx, id: u64, changes: u64, programs: Vec<Program>) {
    thread::spawn(move || {
        tx.send(Msg::Startup(changes, catch(|| engine.startup_entries(&programs)).unwrap_or_default()));
        junk_inner(&engine, &tx, id);
        orphans_inner(&engine, &tx, id);
    });
}

fn junk_inner(engine: &Engine, tx: &Tx, id: u64) {
    let groups = catch(|| engine.junk(&|k| tx.send(Msg::Junk(id, JunkMsg::Kind(k))))).unwrap_or_default();
    tx.send(Msg::Junk(id, JunkMsg::Found(groups)));
}

fn orphans_inner(engine: &Engine, tx: &Tx, id: u64) {
    let progress = |ev: ScanEvent| {
        if let ScanEvent::Stage(s) = ev {
            tx.send(Msg::Orphans(id, OrphanMsg::Stage(s)));
        }
    };
    let report = catch(|| engine.orphans(&progress)).unwrap_or_default();
    tx.send(Msg::Orphans(id, OrphanMsg::Report(Box::new(report))));
}

/// Vuelve a buscar temporales y sobras.
pub fn scan_cleanup(engine: Engine, tx: Tx, id: u64) {
    thread::spawn(move || {
        junk_inner(&engine, &tx, id);
        orphans_inner(&engine, &tx, id);
    });
}

pub fn clean_junk(engine: Engine, tx: Tx, id: u64, groups: Vec<JunkGroup>, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        let progress = |b| tx.send(Msg::Junk(id, JunkMsg::Freed(b)));
        let out = attempt(|| engine.clean_junk(&groups, &cancel, &progress));
        tx.send(Msg::Junk(id, JunkMsg::Cleaned(out)));
        send_records(&engine, &tx);
        send_disk(&engine, &tx);
        junk_inner(&engine, &tx, id);
    });
}

pub fn remove_orphans(engine: Engine, tx: Tx, id: u64, name: String, report: ScanReport, permanent: bool) {
    thread::spawn(move || {
        let r = attempt(|| engine.execute_orphans(&name, &report, &ExecuteOptions { permanent, forced: false }));
        tx.send(Msg::Orphans(id, OrphanMsg::Removed(r)));
        send_records(&engine, &tx);
        orphans_inner(&engine, &tx, id);
    });
}

pub fn load_startup(engine: Engine, tx: Tx, changes: u64, programs: Vec<Program>) {
    thread::spawn(move || tx.send(Msg::Startup(changes, catch(|| engine.startup_entries(&programs)).unwrap_or_default())));
}

pub fn set_startup(engine: Engine, tx: Tx, entry: StartupEntry, enabled: bool) {
    thread::spawn(move || {
        let result = attempt(|| engine.set_startup_enabled(&entry, enabled));
        tx.send(Msg::StartupChanged { id: entry.id, enabled, result });
    });
}

pub fn check_update(engine: Engine, tx: Tx, asked: bool) {
    thread::spawn(move || tx.send(Msg::Update { asked, result: attempt(|| engine.check_update()) }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catch_reports_panic_text() {
        assert_eq!(catch(|| 5), Ok(5));
        assert_eq!(catch(|| -> u8 { panic!("boom") }).unwrap_err(), "error interno: boom");
        let s = String::from("fmt");
        assert!(catch(move || -> u8 { panic!("{s}") }).unwrap_err().contains("fmt"));
        assert_eq!(attempt(|| anyhow::bail!("no se pudo")) as Res<()>, Err("no se pudo".into()));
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

    /// El uso de todos se sabe antes de ponerse a medir, y al acabar no falta nada.
    #[test]
    fn el_uso_llega_antes_que_el_tamano() {
        let engine = Engine::demo();
        let (tx, rx) = channel();
        load_inventory(engine.clone(), Tx::new(tx, egui::Context::default()), 7, 7);
        let (mut progs, mut store, mut stats, mut sizes) = (Vec::new(), Vec::new(), std::collections::HashMap::new(), std::collections::HashMap::new());
        loop {
            match rx.recv_timeout(Duration::from_secs(60)).expect("no termina de mirar") {
                Msg::Inventory(7, InvMsg::Programs(v)) => progs = v,
                Msg::Inventory(7, InvMsg::Store(v)) => store = v,
                Msg::Inventory(7, InvMsg::Stats(id, st)) => assert!(stats.insert(id, st).is_none()),
                Msg::Inventory(7, InvMsg::Size(id, size)) => {
                    assert!(stats.contains_key(&id), "{id}: tamaño antes que uso");
                    assert!(store.iter().any(|p| p.id == id) || progs.iter().all(|p| stats.contains_key(&p.id)), "se pone a medir sin saber aún el uso de todos");
                    assert!(sizes.insert(id, size).is_none());
                }
                Msg::Inventory(7, InvMsg::Done) => break,
                _ => {}
            }
        }
        assert!(!progs.is_empty() && !store.is_empty());
        let all: Vec<Program> = progs.iter().chain(&store).cloned().collect();
        let (procs, usage) = (engine.processes(), engine.usage_index());
        for p in &all {
            let full = engine.stats(p, &all, &procs, &usage);
            assert_eq!(sizes[&p.id], full.size_bytes, "{}", p.name);
            assert_eq!((stats[&p.id].last_used.is_some(), stats[&p.id].autostart), (full.last_used.is_some(), full.autostart), "{}", p.name);
        }
        assert_eq!((stats.len(), sizes.len()), (all.len(), all.len()));
    }

    /// Un archivo de una app de la Store solo se reconoce cuando ya están en la lista.
    #[test]
    fn de_que_programa_es_un_archivo() {
        let engine = Engine::demo();
        let (progs, store) = (engine.programs(), engine.store_programs());
        let (tx, rx) = channel();
        let tx = Tx::new(tx, egui::Context::default());
        let ask = |list: &[Program], complete: bool, file: &str| {
            lookup_path(engine.clone(), tx.clone(), 7, list.to_vec(), complete, file.into());
            match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                Msg::Found { ask: 7, path, complete: c, program } if path == file && c == complete => program,
                _ => panic!("contesta otra cosa"),
            }
        };
        let app = store.iter().find(|p| p.name.contains("Clipchamp")).unwrap();
        let exe = format!(r"{}\Clipchamp.exe", app.install_location.as_deref().unwrap());
        assert_eq!(ask(&progs, false, &exe), None);
        assert_eq!(ask(&store, true, &exe).as_ref(), Some(&app.id));
        let vlc = progs.iter().find(|p| p.name.contains("VLC")).unwrap();
        assert_eq!(ask(&progs, false, &format!(r"{}\vlc.exe", vlc.install_location.as_deref().unwrap())).as_ref(), Some(&vlc.id));
    }

    /// Lo que llega tarde no espera a que acabe lo que más tarda.
    #[test]
    fn uno_enorme_no_hace_esperar_a_los_demas() {
        let (queue, waiting) = channel();
        let (done, small) = channel();
        let small = Mutex::new(small);
        thread::scope(|s| {
            s.spawn(|| {
                four_at_once(waiting, |n: u32| {
                    if n > 0 {
                        done.send(n).unwrap();
                    } else {
                        let small = small.lock().unwrap();
                        assert!((1..=9).all(|_| small.recv_timeout(Duration::from_secs(60)).is_ok()), "los demás esperan al enorme");
                    }
                });
            });
            (0..=9).for_each(|n| queue.send(n).unwrap());
            drop(queue);
        });
    }

    /// Varios programas de la demo: saltar uno no para los demás, y parar sí.
    #[test]
    fn lote_salta_y_para() {
        let engine = Engine::demo();
        let progs: Vec<Program> = ["7-Zip", "VLC", "WinRAR"].iter().map(|n| engine.programs().into_iter().find(|p| p.name.contains(n)).unwrap()).collect();
        let (tx, rx) = channel();
        let ctl = BatchControl::default();
        batch_run(engine, Tx::new(tx, egui::Context::default()), 1, progs, false, false, ctl.clone());
        let mut last = vec![BatchStatus::Pending; 3];
        loop {
            match rx.recv_timeout(Duration::from_secs(60)).expect("el lote no termina") {
                Msg::Batch(1, BatchMsg::Item(i, s)) => {
                    if s == BatchStatus::Uninstalling {
                        match i {
                            0 => ctl.skip(),
                            2 => ctl.stop(),
                            _ => {}
                        }
                    }
                    last[i] = s;
                }
                Msg::Batch(1, BatchMsg::Finished) => break,
                _ => {}
            }
        }
        assert_eq!(last[0], BatchStatus::Skipped);
        assert!(matches!(last[1], BatchStatus::Done { freed, .. } if freed > 0), "{:?}", last[1]);
        assert_eq!(last[2], BatchStatus::Cancelled);
    }
}
