//! Fachada del motor: la única API que usan la interfaz y la CLI.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::model::*;
use crate::platform::Platform;
use crate::quarantine::{self, Record, RestoreReport};
use crate::usage::UsageIndex;
use crate::{cmdline, inventory, scan, wait, winpath};

/// Opciones al quitar los restos.
#[derive(Clone, Debug, Default)]
pub struct ExecuteOptions {
    /// Borrar definitivamente en vez de mover a la cuarentena (no se puede deshacer).
    pub permanent: bool,
}

/// Cuánto vale lo calculado sobre el equipo (carpetas de programas, arranque automático).
const CACHE_TTL: Duration = Duration::from_secs(30);

/// Cálculos caros que comparten todas las llamadas a [`Engine::stats`].
#[derive(Default)]
struct Cache {
    at: Option<Instant>,
    /// Carpetas (sin validar) de cada programa, por id.
    dirs: HashMap<String, Vec<String>>,
    autostart: Option<Arc<Vec<String>>>,
}

/// Motor de Raíz. Barato de clonar: compártelo entre hilos.
#[derive(Clone)]
pub struct Engine {
    pub p: Platform,
    cache: Arc<Mutex<Cache>>,
}

impl Engine {
    pub fn new(p: Platform) -> Self {
        Self { p, cache: Arc::default() }
    }

    /// Olvida lo calculado (después de desinstalar o restaurar).
    pub fn invalidate(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    fn with_cache<T>(&self, f: impl FnOnce(&mut Cache) -> T) -> T {
        let mut c = self.cache.lock().unwrap();
        if c.at.is_none_or(|t| t.elapsed() > CACHE_TTL) {
            *c = Cache { at: Some(Instant::now()), ..Cache::default() };
        }
        f(&mut c)
    }

    fn raw_dirs(&self, prog: &Program) -> Vec<String> {
        if let Some(d) = self.with_cache(|c| c.dirs.get(&prog.id).cloned()) {
            return d;
        }
        let d = scan::raw_anchor_dirs(&self.p, prog);
        self.with_cache(|c| c.dirs.insert(prog.id.clone(), d.clone()));
        d
    }

    fn autostart_texts(&self) -> Arc<Vec<String>> {
        if let Some(a) = self.with_cache(|c| c.autostart.clone()) {
            return a;
        }
        let a = Arc::new(scan::autostart_texts(&self.p));
        self.with_cache(|c| c.autostart = Some(a.clone()));
        a
    }

    /// Motor sobre el equipo real (solo Windows).
    pub fn native() -> Result<Self> {
        Ok(Self::new(crate::sys::native_platform()?))
    }

    /// Motor con datos de demostración: nada toca el equipo.
    pub fn demo() -> Self {
        Self::new(crate::demo::demo_platform())
    }

    pub fn is_demo(&self) -> bool {
        self.p.demo
    }

    // ------------------------------------------------------------ Inventario

    /// Programas clásicos (registro). Rápido.
    pub fn programs(&self) -> Vec<Program> {
        inventory::registry_programs(&self.p)
    }

    /// Aplicaciones de Microsoft Store. Lento (segundos): llamar en segundo plano.
    pub fn store_programs(&self) -> Vec<Program> {
        inventory::store_programs(&self.p)
    }

    /// Índice de «última vez usado» (UserAssist + BAM).
    pub fn usage_index(&self) -> UsageIndex {
        crate::usage::build(&self.p)
    }

    pub fn processes(&self) -> Vec<ProcessInfo> {
        self.p.sys.processes()
    }

    /// Carpetas del programa que se pueden usar como referencia (validadas).
    fn program_dirs(&self, prog: &Program, all: &[Program]) -> Vec<String> {
        let anchors = self.raw_dirs(prog);
        let others: Vec<(String, String)> = all
            .iter()
            .filter(|o| o.id != prog.id)
            .flat_map(|o| self.raw_dirs(o).into_iter().map(|d| (winpath::norm(&d), o.name.clone())))
            .collect();
        scan::validate_with(&self.p, prog, &anchors, &others)
    }

    /// Tamaño, uso, procesos y arranque automático de un programa. Puede tardar (calcula
    /// el tamaño de la carpeta): llamar en segundo plano. Las carpetas de los programas y lo
    /// que arranca con Windows se calculan una vez y se reutilizan unos segundos.
    pub fn stats(&self, prog: &Program, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) -> ProgramStats {
        let dirs = self.program_dirs(prog, all);
        let mut stats = ProgramStats::default();
        if let Some(first) = dirs.first() {
            stats.size_bytes = Some(self.p.fs.dir_size(first));
        } else if let Some(est) = prog.estimated_size {
            stats.size_bytes = Some(est);
        }
        let norms: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).collect();
        for proc_ in procs {
            if let Some(exe) = &proc_.exe {
                let e = winpath::norm(exe);
                if norms.iter().any(|d| winpath::within_norm(&e, d)) {
                    stats.running_processes += 1;
                    stats.ram_bytes += proc_.memory;
                }
            }
        }
        stats.last_used = usage.last_used_in(&dirs);
        if stats.running_processes > 0 {
            stats.last_used = Some(chrono::Utc::now());
        }
        stats.autostart = !dirs.is_empty() && scan::references_any(&self.autostart_texts(), &dirs);
        stats
    }

    /// Icono del programa (a partir de `DisplayIcon` o del desinstalador).
    pub fn icon(&self, prog: &Program, size: u32) -> Option<IconImage> {
        let candidates = [prog.display_icon.clone(), prog.uninstall_string.clone()];
        for c in candidates.into_iter().flatten() {
            let path = self.p.expand(&c);
            let path = path.trim().trim_matches('"').to_string();
            if let Some(img) = self.p.sys.file_icon(&path, size) {
                return Some(img);
            }
        }
        None
    }

    // ------------------------------------------------------------ Desinstalación

    /// Guarda dónde vive el programa ANTES de desinstalarlo (la carpeta desaparece después).
    pub fn prepare(&self, prog: &Program) -> Anchors {
        scan::prepare(&self.p, prog)
    }

    /// Procesos que hay que cerrar antes de desinstalar.
    pub fn blocking_processes(&self, anchors: &Anchors) -> Vec<ProcessInfo> {
        let norms: Vec<String> = anchors.dirs.iter().map(|d| winpath::norm(d)).collect();
        let me = std::process::id();
        self.p
            .sys
            .processes()
            .into_iter()
            .filter(|pr| pr.pid != me)
            .filter(|pr| {
                pr.exe.as_ref().is_some_and(|e| {
                    let e = winpath::norm(e);
                    norms.iter().any(|d| winpath::within_norm(&e, d))
                })
            })
            .collect()
    }

    pub fn kill(&self, pid: u32) -> Result<()> {
        Ok(self.p.sys.kill_process(pid)?)
    }

    pub fn create_restore_point(&self, prog: &Program) -> Result<()> {
        Ok(self.p.sys.create_restore_point(&format!("Raíz: antes de desinstalar {}", prog.name))?)
    }

    /// Comando del desinstalador oficial. `silent` intenta que no haga preguntas.
    pub fn uninstall_command(&self, prog: &Program, silent: bool) -> Option<UninstallCommand> {
        cmdline::build_uninstall_command(&self.p, prog, silent)
    }

    /// ¿Se puede desinstalar sin ventanas (para la desinstalación en lote)?
    pub fn can_uninstall_silently(&self, prog: &Program) -> bool {
        prog.is_store() || self.uninstall_command(prog, true).is_some_and(|c| c.silent)
    }

    /// Ejecuta el desinstalador oficial y espera a que acabe del todo.
    pub fn run_uninstaller(&self, prog: &Program, silent: bool, cancel: &AtomicBool) -> Result<UninstallOutcome> {
        if let Some(store) = &prog.store {
            self.p.sys.remove_store_app(&store.full_name)?;
            self.invalidate();
            return Ok(UninstallOutcome::Finished { exit_code: Some(0) });
        }
        let Some(cmd) = self.uninstall_command(prog, silent) else {
            return Ok(UninstallOutcome::NoUninstaller);
        };
        // Carpetas del programa (validadas: nunca las de otro programa, como la de Steam).
        let dirs = self.program_dirs(prog, &self.programs());
        let gone = || self.gone(prog, &dirs);
        let result = match &cmd.url {
            // Steam y compañía: se le pide al lanzador y se espera a que el juego desaparezca.
            Some(url) => self.p.sys.open_url(url).and_then(|()| wait::wait_for_launcher(cancel, &gone)).map(|_| None),
            None => {
                let ctx = wait::WaitCtx { cancel, gone: &gone, own_dirs: &dirs };
                self.p.sys.run_and_wait(&cmd.exe, &cmd.command_line, &ctx)
            }
        };
        self.invalidate();
        match result {
            Ok(code) => Ok(UninstallOutcome::Finished { exit_code: code }),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Ok(UninstallOutcome::Cancelled),
            Err(e) => Err(e.into()),
        }
    }

    /// Si el programa se desinstala desde un lanzador (Steam...), su nombre: el usuario tendrá
    /// que confirmar en la ventana del lanzador.
    pub fn launcher_of(&self, prog: &Program, silent: bool) -> Option<String> {
        self.uninstall_command(prog, silent).and_then(|c| c.launcher)
    }

    /// ¿Queda rastro del programa? Su entrada de desinstalación y sus carpetas.
    fn gone(&self, prog: &Program, dirs: &[String]) -> wait::Gone {
        let Some(k) = &prog.registry_key else { return wait::Gone::No };
        if self.p.reg.key_exists(k.hive, &k.path) {
            return wait::Gone::No;
        }
        if dirs.iter().any(|d| !self.p.fs.list_dir(d).is_empty()) { wait::Gone::Entry } else { wait::Gone::All }
    }

    /// Busca los restos. `progress` recibe cada fase.
    pub fn scan(&self, prog: &Program, anchors: &Anchors, mode: ScanMode, progress: &dyn Fn(ScanStage)) -> ScanReport {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        scan::scan(&self.p, prog, anchors, &others, mode, progress)
    }

    /// Quita los restos marcados (a la cuarentena, salvo `permanent`).
    pub fn execute(&self, prog: &Program, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let selected: Vec<Leftover> = report.items.iter().filter(|i| i.selected).cloned().collect();
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let record = quarantine::execute(&self.p, &prog.name, &selected, &others, opts.permanent)?;
        self.invalidate();
        self.p.sys.notify_changes();
        Ok(record)
    }

    // ------------------------------------------------------------ Cuarentena

    pub fn records(&self) -> Vec<Record> {
        quarantine::list(&self.p)
    }

    pub fn restore(&self, record_id: &str) -> Result<RestoreReport> {
        let r = quarantine::restore(&self.p, record_id)?;
        self.invalidate();
        self.p.sys.notify_changes();
        Ok(r)
    }

    /// Vacía una entrada de la cuarentena. Devuelve los bytes liberados.
    pub fn delete_record(&self, record_id: &str) -> Result<u64> {
        quarantine::delete(&self.p, record_id)
    }

    /// Vacía lo que lleve más de `days` días. Devuelve los bytes liberados.
    pub fn purge_older_than(&self, days: u32) -> Result<u64> {
        quarantine::purge_older_than(&self.p, days)
    }

    pub fn quarantine_bytes(&self) -> u64 {
        self.records().iter().filter(|r| !r.restored && !r.permanent).map(|r| r.bytes).sum()
    }

    // ------------------------------------------------------------ Modo cazador

    /// Programa al que pertenece un archivo, acceso directo o ejecutable.
    pub fn program_for_path(&self, programs: &[Program], path: &str) -> Option<usize> {
        let mut target = winpath::clean(path);
        if winpath::extension(&target).as_deref() == Some("lnk") {
            if let Some(link) = self.p.fs.read_file(&target, 1 << 20).and_then(|b| crate::lnk::parse(&b)) {
                if let Some(t) = link.target.or(link.working_dir) {
                    target = self.p.expand_path(&t);
                }
            }
        }
        let t = winpath::norm(&target);
        let mut best: Option<(usize, usize)> = None;
        for (i, prog) in programs.iter().enumerate() {
            for dir in self.program_dirs(prog, programs) {
                let d = winpath::norm(&dir);
                if winpath::within_norm(&t, &d) && best.is_none_or(|(_, len)| d.len() > len) {
                    best = Some((i, d.len()));
                }
            }
        }
        best.map(|(i, _)| i)
    }

    /// Espera a que el usuario haga clic en una ventana y devuelve su proceso.
    pub fn pick_window(&self, timeout: Duration, cancel: &AtomicBool) -> Option<ProcessInfo> {
        self.p.sys.pick_window_process(timeout, cancel)
    }
}
