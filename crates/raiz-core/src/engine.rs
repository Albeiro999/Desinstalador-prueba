//! Fachada del motor: la única API que usan la interfaz y la CLI.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use chrono::Utc;

use crate::cleanup::{self, CleanOutcome, JunkGroup, JunkItem, JunkKind};
use crate::history::{self, EventKind, Fate, HistoryEvent};
use crate::model::*;
use crate::platform::Platform;
use crate::quarantine::{self, ItemStatus, Record, RecordItem, RestoreReport};
use crate::startup::{self, StartupEntry};
use crate::update::{self, Release};
use crate::usage::UsageIndex;
use crate::{cmdline, inventory, orphans, scan, wait, winpath};

/// Opciones al quitar los restos.
#[derive(Clone, Debug, Default)]
pub struct ExecuteOptions {
    /// Borrar definitivamente en vez de mover a la cuarentena (no se puede deshacer).
    pub permanent: bool,
    /// No se ejecutó el desinstalador (para el historial).
    pub forced: bool,
}

/// Cuánto vale lo calculado sobre el equipo (carpetas de programas, arranque automático).
const CACHE_TTL: Duration = Duration::from_secs(30);
/// Lo que se espera a que otra copia de Raíz termine lo que está haciendo.
const LOCK_WAIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });

/// Otra copia de Raíz está cambiando cosas.
#[derive(Clone, Copy, Debug)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Raíz ya está trabajando en otra ventana. Espera a que termine.")
    }
}

impl std::error::Error for Busy {}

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
        let e = Self::new(crate::sys::native_platform()?);
        // Le devuelve los permisos a la carpeta de Raíz: el Explorador los abre si alguien
        // entra en ella con «Continuar».
        if e.p.sys.is_elevated() {
            let _ = quarantine::secure_store(&e.p);
        }
        Ok(e)
    }

    /// Una sola Raíz cambia cosas a la vez, sea la ventana o `raiz-cli`.
    fn lock(&self) -> Result<Box<dyn Send>> {
        let dir = quarantine::store_dir(&self.p).ok_or_else(|| anyhow!("no hay carpeta de Raíz"))?;
        quarantine::secure_store(&self.p)?;
        let path = winpath::join(&dir, "raiz.lock");
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match self.p.fs.lock(&path) {
                Ok(l) => return Ok(l),
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(150)),
                Err(_) => return Err(Busy.into()),
            }
        }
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

    /// Guarda dónde vive el programa y cuánto ocupa ANTES de desinstalarlo (la carpeta
    /// desaparece después).
    pub fn prepare(&self, prog: &Program) -> Anchors {
        let mut a = scan::prepare(&self.p, prog);
        a.size_before = self.program_dirs(prog, &self.programs()).iter().map(|d| self.p.fs.dir_size(d)).sum();
        a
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
    ///
    /// Los programas instalados solo para un usuario se desinstalan con sus permisos, no con los
    /// de administrador: su orden la pudo cambiar cualquier programa. Si aun así los pide, se
    /// le dan cuando el archivo está donde solo escriben los administradores o cuando `admin`
    /// dice que el usuario ya ha aceptado.
    pub fn run_uninstaller(&self, prog: &Program, silent: bool, admin: bool, cancel: &AtomicBool) -> Result<UninstallOutcome> {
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
                let per_user = prog.registry_key.as_ref().is_some_and(|k| k.hive == Hive::CurrentUser);
                let run = |as_user: bool| self.p.sys.run_and_wait(&cmd.exe, &cmd.command_line, &wait::WaitCtx { cancel, gone: &gone, own_dirs: &dirs, as_user });
                match run(per_user && !admin) {
                    Err(e) if wait::needs_admin(&e) && per_user && !admin && self.p.sys.is_elevated() && quarantine::admin_only(&self.p, &cmd.exe) => run(false),
                    r => r,
                }
            }
        };
        self.invalidate();
        match result {
            Ok(code) => Ok(UninstallOutcome::Finished { exit_code: code }),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Ok(UninstallOutcome::Cancelled),
            Err(e) if wait::needs_admin(&e) => Ok(UninstallOutcome::NeedsAdmin { exe: cmd.exe }),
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

    /// Busca los restos. `progress` recibe cada fase y cada hallazgo.
    pub fn scan(&self, prog: &Program, anchors: &Anchors, mode: ScanMode, progress: &dyn Fn(ScanEvent)) -> ScanReport {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        scan::scan(&self.p, prog, anchors, &others, mode, progress)
    }

    /// Quita los restos marcados (a la cuarentena, salvo `permanent`) y lo apunta en el
    /// historial. Sin nada marcado no crea ninguna entrada: el `id` del resultado queda vacío.
    pub fn execute(&self, prog: &Program, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let kind = if opts.forced { EventKind::Forced } else { EventKind::Uninstall };
        self.remove(kind, &prog.name, prog.version.clone(), report, &others, opts.permanent)
    }

    fn remove(&self, kind: EventKind, name: &str, version: Option<String>, report: &ScanReport, others: &[Program], permanent: bool) -> Result<Record> {
        let selected: Vec<Leftover> = report.items.iter().filter(|i| i.selected).cloned().collect();
        let _lock = self.lock()?;
        let record = if selected.is_empty() {
            Record { program_name: name.to_string(), created: Utc::now(), permanent, ..Default::default() }
        } else {
            quarantine::execute(&self.p, name, &selected, others, permanent)?
        };
        self.invalidate();
        if !selected.is_empty() {
            self.p.sys.notify_changes();
        }
        // El historial es informativo: si no se puede escribir, lo demás ya está hecho.
        let _ = history::add(&self.p, HistoryEvent {
            id: if record.id.is_empty() { record.created.format("%Y%m%d-%H%M%S-%3f").to_string() } else { record.id.clone() },
            when: record.created,
            kind,
            name: name.to_string(),
            version,
            items: record.items.iter().filter(|i| matches!(i.status, ItemStatus::Done | ItemStatus::PendingReboot)).count(),
            uninstaller_bytes: report.uninstaller_bytes,
            leftover_bytes: record.bytes,
            record: (!record.id.is_empty()).then(|| record.id.clone()),
            fate: if permanent || record.id.is_empty() { Fate::Freed } else { Fate::Kept },
        });
        Ok(record)
    }

    // ------------------------------------------------------------ Limpieza

    /// Sobras de programas que ya no están. Lento: llamar en segundo plano.
    pub fn orphans(&self, progress: &dyn Fn(ScanEvent)) -> ScanReport {
        let mut installed = self.programs();
        installed.extend(self.store_programs());
        orphans::find(&self.p, &installed, progress)
    }

    /// Quita las sobras marcadas. Todos los programas instalados quedan protegidos salvo los
    /// que ya solo son una entrada rota de la lista.
    ///
    /// Entre buscar y pulsar pueden pasar horas: antes de tocar nada se vuelve a juzgar todo con
    /// las mismas reglas, y lo que haya vuelto a la vida se salta y se dice.
    pub fn execute_orphans(&self, name: &str, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let now: std::collections::HashSet<Target> = self.orphans(&|_| {}).items.into_iter().map(|i| i.target).collect();
        let (report, back): (Vec<Leftover>, Vec<Leftover>) = report.items.iter().filter(|i| i.selected).cloned().partition(|i| now.contains(&i.target));
        let report = &ScanReport { items: report, ..Default::default() };
        let gone = |o: &Program| {
            o.registry_key.as_ref().is_some_and(|k| {
                report.items.iter().any(|i| i.selected && matches!(&i.target, Target::RegKey { hive, path } if *hive == k.hive && path.eq_ignore_ascii_case(&k.path)))
            })
        };
        let others: Vec<Program> = self.programs().into_iter().filter(|o| !(o.is_broken && gone(o))).collect();
        let mut record = if report.items.is_empty() {
            Record { program_name: name.to_string(), created: Utc::now(), permanent: opts.permanent, ..Default::default() }
        } else {
            self.remove(EventKind::Orphans, name, None, report, &others, opts.permanent)?
        };
        record.items.extend(back.iter().map(|i| RecordItem { kind: i.kind, location: i.location(), size: i.size, status: ItemStatus::Failed(quarantine::CAME_BACK.into()) }));
        Ok(record)
    }

    /// Archivos temporales que se pueden borrar.
    pub fn junk(&self, progress: &dyn Fn(JunkKind)) -> Vec<JunkGroup> {
        cleanup::find(&self.p, progress)
    }

    /// Borra los temporales marcados (para siempre) y lo apunta en el historial. Lo que podía
    /// ser del usuario no se borra: se guarda por si acaso.
    pub fn clean_junk(&self, groups: &[JunkGroup], cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<CleanOutcome> {
        let mut out = {
            let _lock = self.lock()?;
            cleanup::clean(&self.p, groups, cancel, progress)
        };
        if out.removed > 0 {
            let when = Utc::now();
            let _ = history::add(&self.p, HistoryEvent {
                id: when.format("%Y%m%d-%H%M%S-%3f").to_string(),
                when,
                kind: EventKind::Junk,
                name: String::new(),
                version: None,
                items: out.removed,
                uninstaller_bytes: 0,
                leftover_bytes: out.freed,
                record: None,
                fate: Fate::Freed,
            });
        }
        let mine: Vec<&JunkItem> = groups.iter().filter(|g| g.selected && g.kind == JunkKind::TempDocuments).flat_map(|g| &g.items).collect();
        if !mine.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let items = mine.iter().zip(0..).map(|(i, id)| Leftover {
                id,
                kind: if i.is_dir { LeftoverKind::Folder } else { LeftoverKind::File },
                target: Target::Path { path: i.path.clone(), is_dir: i.is_dir },
                confidence: Confidence::Medium,
                evidence: Vec::new(),
                size: i.size,
                user_data: true,
                personal: Some(crate::personal::inspect(&self.p, &i.path).unwrap_or(Personal::Documents)),
                owner: None,
                selected: true,
            });
            let report = ScanReport { items: items.collect(), ..Default::default() };
            let record = self.remove(EventKind::Junk, "Temp", None, &report, &self.programs(), false)?;
            out.kept = record.bytes;
            out.skipped += record.items.iter().filter(|i| matches!(i.status, ItemStatus::Failed(_))).count();
        }
        Ok(out)
    }

    // ------------------------------------------------------------ Arranque, historial y avisos

    pub fn startup_entries(&self, programs: &[Program]) -> Vec<StartupEntry> {
        startup::entries(&self.p, programs)
    }

    pub fn set_startup_enabled(&self, entry: &StartupEntry, enabled: bool) -> Result<()> {
        startup::set_enabled(&self.p, entry, enabled)?;
        self.invalidate();
        Ok(())
    }

    /// Todo lo que se quitó alguna vez, lo último primero.
    pub fn history(&self) -> Vec<HistoryEvent> {
        history::load(&self.p)
    }

    /// La última versión publicada, si es más nueva que esta. En la demo nunca pregunta.
    pub fn check_update(&self) -> Result<Option<Release>> {
        if self.is_demo() { Ok(None) } else { update::check(&self.p) }
    }

    /// Espacio del disco de Windows.
    pub fn disk(&self) -> Option<DiskSpace> {
        self.p.sys.disk_space(&self.p.dirs.system_drive)
    }

    // ------------------------------------------------------------ Cuarentena

    pub fn records(&self) -> Vec<Record> {
        quarantine::list(&self.p)
    }

    pub fn restore(&self, record_id: &str) -> Result<RestoreReport> {
        let _lock = self.lock()?;
        let r = quarantine::restore(&self.p, record_id)?;
        self.invalidate();
        self.p.sys.notify_changes();
        Ok(r)
    }

    /// Vacía una entrada de la cuarentena. Devuelve los bytes liberados.
    pub fn delete_record(&self, record_id: &str) -> Result<u64> {
        let _lock = self.lock()?;
        quarantine::delete(&self.p, record_id)
    }

    /// Vacía ahora lo que lleve más de `days` días. Devuelve los bytes liberados.
    pub fn purge_older_than(&self, days: u32) -> Result<u64> {
        let _lock = self.lock()?;
        quarantine::purge_older_than(&self.p, days)
    }

    /// Avisa de lo caducado y vacía lo que ya se avisó hace un día. Para llamarlo al abrir.
    pub fn expire(&self, days: u32) -> Result<u64> {
        let _lock = self.lock()?;
        quarantine::expire(&self.p, days, Utc::now())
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::KnownDirs;

    const USER: &str = r"C:\Users\Ana\AppData\Local\Foo\unins000.exe";
    const FILES: &str = r"C:\Program Files\Foo\unins000.exe";

    fn engine(asks_admin: bool) -> (Engine, Arc<NullSystem>) {
        let dirs = KnownDirs::standard("Ana");
        let sys = Arc::new(NullSystem::default());
        sys.asks_admin.store(asks_admin, Ordering::Relaxed);
        let fs = MemFs::new();
        fs.add_file(USER, 1, std::time::SystemTime::now()).add_file(FILES, 1, std::time::SystemTime::now());
        let p = Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false };
        (Engine::new(p), sys)
    }

    fn program(hive: Hive, exe: &str) -> Program {
        Program {
            id: "x".into(),
            name: "Foo".into(),
            uninstall_string: Some(format!(r#""{exe}""#)),
            registry_key: Some(RegKeyRef::new(hive, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Foo")),
            ..Default::default()
        }
    }

    /// Resultado y con qué permisos se intentó cada vez.
    fn run(asks_admin: bool, hive: Hive, exe: &str, admin: bool) -> (UninstallOutcome, Vec<bool>) {
        let (e, sys) = engine(asks_admin);
        let out = e.run_uninstaller(&program(hive, exe), false, admin, &AtomicBool::new(false)).unwrap();
        let calls = sys.calls.lock().unwrap().iter().filter(|c| c.starts_with("run")).map(|c| !c.starts_with("run-user")).collect();
        (out, calls)
    }

    #[test]
    fn a_cada_desinstalador_sus_permisos() {
        let done = UninstallOutcome::Finished { exit_code: Some(0) };
        // De todo el equipo: su orden solo la escribe un administrador.
        assert_eq!(run(false, Hive::LocalMachine, FILES, false), (done.clone(), vec![true]));
        // Solo del usuario: con los permisos del usuario.
        assert_eq!(run(false, Hive::CurrentUser, USER, false), (done.clone(), vec![false]));
        // Pide permisos y su archivo solo lo cambian los administradores: se le dan.
        assert_eq!(run(true, Hive::CurrentUser, FILES, false), (done.clone(), vec![false, true]));
        // Pide permisos desde una carpeta donde escribe cualquiera: decide la persona.
        assert_eq!(run(true, Hive::CurrentUser, USER, false), (UninstallOutcome::NeedsAdmin { exe: USER.into() }, vec![false]));
        assert_eq!(run(true, Hive::CurrentUser, USER, true), (done, vec![true]));
    }
}
