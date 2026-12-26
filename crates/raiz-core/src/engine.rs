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
use crate::usage::{self, UsageIndex};
use crate::{cmdline, inventory, orphans, rescue, scan, wait, winpath};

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
    /// Ejecutables propios de cada programa (id → nombres): los que comparten dos programas no cuentan.
    exes: Option<Arc<HashMap<String, Vec<String>>>>,
}

/// Carpeta de un programa con otros instalados dentro (la de Steam, con sus juegos). Sirve para
/// medir y avisar, nunca para borrar.
struct Host {
    dir: String,
    /// (carpeta normalizada, nombre) de los que viven dentro.
    guests: Vec<(String, String)>,
}

impl Host {
    /// ¿Es del programa y no de los que viven dentro? `n`: ruta normalizada.
    fn owns(&self, n: &str) -> bool {
        winpath::within_norm(n, &winpath::norm(&self.dir)) && !self.guests.iter().any(|(g, _)| winpath::within_norm(n, g))
    }
}

/// Motor de Raíz. Barato de clonar: compártelo entre hilos.
#[derive(Clone)]
pub struct Engine {
    pub p: Platform,
    cache: Arc<Mutex<Cache>>,
    /// Para que de varios hilos solo uno calcule `exes`.
    exes_gate: Arc<Mutex<()>>,
    /// Por qué no habría punto de restauración, si es que Windows no los da.
    no_points: Arc<Mutex<Option<&'static str>>>,
    /// Lo del usuario que borró el desinstalador de cada programa (por id) y Raíz devolvió.
    put_back: Arc<Mutex<HashMap<String, Vec<Target>>>>,
    /// Redes de desinstaladores a los que se dejó de esperar.
    nets: Arc<Mutex<Vec<rescue::Net>>>,
}

/// ¿Es la propia Raíz, instalada con su instalador? No puede quitarse a sí misma: su programa está
/// en marcha y no podría borrar su propio archivo.
pub fn is_self(prog: &Program) -> bool {
    std::env::current_exe().is_ok_and(|e| lives_in(&e.to_string_lossy(), prog))
}

/// ¿Está `exe` justo en la carpeta de `prog`?
fn lives_in(exe: &str, prog: &Program) -> bool {
    let dir = winpath::parent(exe);
    prog.install_location.as_deref().filter(|d| !d.trim().is_empty()).is_some_and(|d| dir.is_some_and(|mine| winpath::eq(d, &mine)))
}

/// ¿No se sabe dónde está el programa, o solo dónde guarda Windows la copia de su instalador?
/// Entonces lo que ocupan esas carpetas no dice lo que ocupa él.
fn only_setup(dirs: &[String]) -> bool {
    let cached = |d: &String| d.split('\\').any(|s| s.eq_ignore_ascii_case("Package Cache") || s.eq_ignore_ascii_case("InstallShield Installation Information"));
    dirs.iter().all(cached)
}

impl Engine {
    pub fn new(p: Platform) -> Self {
        Self { p, cache: Arc::default(), exes_gate: Arc::default(), no_points: Arc::default(), put_back: Arc::default(), nets: Arc::default() }
    }

    /// Olvida lo calculado (después de desinstalar o restaurar).
    pub fn invalidate(&self) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Cache::default();
    }

    fn with_cache<T>(&self, f: impl FnOnce(&mut Cache) -> T) -> T {
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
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

    /// Ejecutables de cada programa que no lleva ningún otro: Prefetch solo dice el nombre.
    fn own_exes(&self, all: &[Program]) -> Arc<HashMap<String, Vec<String>>> {
        if let Some(e) = self.with_cache(|c| c.exes.clone()) {
            return e;
        }
        let _gate = self.exes_gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = self.with_cache(|c| c.exes.clone()) {
            return e;
        }
        let mut per: HashMap<String, Vec<String>> = HashMap::new();
        for prog in all.iter().filter(|p| !p.is_store() && !scan::is_browser_app(p)) {
            let (mut dirs, mut guests) = (self.program_dirs(prog, all), Vec::new());
            for h in self.hosts(prog, all) {
                dirs.push(h.dir);
                guests.extend(h.guests.into_iter().map(|(g, _)| g));
            }
            per.insert(prog.id.clone(), usage::program_exes(&self.p, &dirs, &guests));
        }
        // Con el nombre recortado como lo guarda Prefetch: dos nombres largos iguales al principio son uno.
        let mut count: HashMap<String, usize> = HashMap::new();
        for name in per.values().flatten() {
            *count.entry(usage::prefetch_key(name)).or_default() += 1;
        }
        let own: HashMap<String, Vec<String>> = per.iter().map(|(id, v)| (id.clone(), v.iter().filter(|n| count[&usage::prefetch_key(n)] == 1).cloned().collect())).collect();
        let own = Arc::new(own);
        self.with_cache(|c| c.exes = Some(own.clone()));
        own
    }

    /// Motor sobre el equipo real (solo Windows).
    pub fn native() -> Result<Self> {
        let e = Self::new(crate::sys::native_platform()?);
        // Le devuelve los permisos a la carpeta de Raíz: el Explorador los abre si alguien
        // entra en ella con «Continuar».
        if e.p.sys.is_elevated() {
            let _ = quarantine::secure_store(&e.p);
            rescue::recover(&e.p);
        }
        Ok(e)
    }

    /// Una sola Raíz cambia cosas a la vez, sea la ventana o `raiz-cli`.
    fn lock(&self) -> Result<Box<dyn Send>> {
        let dir = quarantine::store_dir(&self.p).ok_or_else(|| anyhow!(quarantine::NO_STORE))?;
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

    /// Índice de «última vez usado» (UserAssist, BAM y Prefetch).
    pub fn usage_index(&self) -> UsageIndex {
        crate::usage::build(&self.p)
    }

    pub fn processes(&self) -> Vec<ProcessInfo> {
        self.p.sys.processes()
    }

    /// Carpetas de los demás programas: (normalizada, nombre).
    fn other_dirs(&self, prog: &Program, all: &[Program]) -> Vec<(String, String)> {
        all.iter().filter(|o| o.id != prog.id).flat_map(|o| self.raw_dirs(o).into_iter().map(|d| (winpath::norm(&d), o.name.clone()))).collect()
    }

    /// Carpetas del programa que se pueden usar como referencia (validadas).
    fn program_dirs(&self, prog: &Program, all: &[Program]) -> Vec<String> {
        scan::validate_with(&self.p, prog, &self.raw_dirs(prog), &self.other_dirs(prog, all))
    }

    /// Las carpetas del programa que tienen a otros dentro.
    fn hosts(&self, prog: &Program, all: &[Program]) -> Vec<Host> {
        let dirs: Vec<String> = self.raw_dirs(prog).into_iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok()).collect();
        if dirs.is_empty() {
            return Vec::new();
        }
        let others = self.other_dirs(prog, all);
        let mut out: Vec<Host> = Vec::new();
        for dir in dirs {
            let n = winpath::norm(&dir);
            let guests: Vec<_> = others.iter().filter(|(o, _)| winpath::within_norm(o, &n)).cloned().collect();
            // Si otro dice vivir en la misma carpeta, no se sabe de quién es.
            if !guests.is_empty() && guests.iter().all(|(o, _)| *o != n) && !out.iter().any(|h| winpath::is_within(&dir, &h.dir)) {
                out.push(Host { dir, guests });
            }
        }
        out
    }

    /// Lo que ocupa la carpeta sin contar lo de los que viven dentro.
    fn own_size(&self, host: &Host) -> u64 {
        let mut total = 0u64;
        let mut stack = vec![host.dir.clone()];
        while let Some(dir) = stack.pop() {
            for e in self.p.fs.list_dir(&dir) {
                let n = winpath::norm(&e.path);
                total = total.saturating_add(if e.is_link || host.guests.iter().any(|(g, _)| *g == n) {
                    0
                } else if !e.is_dir {
                    e.size
                } else if host.guests.iter().any(|(g, _)| winpath::within_norm(g, &n)) {
                    stack.push(e.path);
                    0
                } else {
                    self.p.fs.dir_size(&e.path)
                });
            }
        }
        total
    }

    /// Tamaño, uso, procesos y arranque automático de un programa. Puede tardar (calcula
    /// el tamaño de la carpeta): llamar en segundo plano. Las carpetas de los programas y lo
    /// que arranca con Windows se calculan una vez y se reutilizan unos segundos.
    pub fn stats(&self, prog: &Program, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) -> ProgramStats {
        ProgramStats { size_bytes: self.size(prog, all), ..self.activity(prog, all, procs, usage) }
    }

    /// Lo que ocupa en el disco o, si no se sabe dónde está, lo que declara su instalador.
    /// Recorre sus carpetas enteras: es la parte que tarda.
    pub fn size(&self, prog: &Program, all: &[Program]) -> Option<u64> {
        if prog.is_store() {
            return crate::store::size(&self.p, prog).or(prog.estimated_size);
        }
        let dirs = self.program_dirs(prog, all);
        let hosts = self.hosts(prog, all);
        let measured = dirs.iter().filter(|d| self.p.fs.exists(d)).map(|d| self.p.fs.dir_size(d)).chain(hosts.iter().map(|h| self.own_size(h))).reduce(u64::saturating_add);
        if hosts.is_empty() && only_setup(&dirs) { measured.max(prog.estimated_size) } else { measured.or(prog.estimated_size) }
    }

    /// Cuándo se usó, si está abierto y si arranca con Windows. El tamaño es el que declara su instalador.
    pub fn activity(&self, prog: &Program, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) -> ProgramStats {
        let dirs = self.program_dirs(prog, all);
        let hosts = self.hosts(prog, all);
        let mut stats = ProgramStats { size_bytes: prog.estimated_size, ..Default::default() };
        let norms: Vec<String> = dirs.iter().chain(&crate::store::home(&self.p, prog)).map(|d| winpath::norm(d)).collect();
        let is_mine = |n: &str| norms.iter().any(|d| winpath::within_norm(n, d)) || hosts.iter().any(|h| h.owns(n));
        for proc_ in procs {
            if proc_.exe.as_ref().is_some_and(|e| is_mine(&winpath::norm(e))) {
                stats.running_processes += 1;
                stats.ram_bytes += proc_.memory;
            }
        }
        stats.last_used = if let Some(store) = &prog.store {
            usage.last_used_store(&store.family_name)
        } else if scan::is_browser_app(prog) {
            None // su ejecutable es el del navegador: no dice nada de la aplicación
        } else {
            // Sin su lista de ejecutables (no estaba en `all`), Prefetch no se usa: no se sabe de quién es.
            usage.last_used(&is_mine, self.own_exes(all).get(&prog.id).map_or(&[], Vec::as_slice))
        };
        if stats.running_processes > 0 {
            stats.last_used = Some(chrono::Utc::now());
        }
        let texts = self.autostart_texts();
        stats.autostart = (!dirs.is_empty() && scan::references_any(&texts, &dirs))
            || hosts.iter().any(|h| {
                let dir = winpath::norm(&h.dir);
                texts.iter().any(|t| winpath::text_references(t, &dir) && !h.guests.iter().any(|(g, _)| winpath::text_references(t, g)))
            });
        stats
    }

    /// Icono del programa: el que dice, el que guardó Windows Installer, el de su ejecutable o,
    /// a falta de otro, el de su desinstalador.
    pub fn icon(&self, prog: &Program, size: u32) -> Option<IconImage> {
        let from = |spec: String| self.p.sys.file_icon(self.p.expand(&spec).trim().trim_matches('"'), size);
        let of = prog.display_icon.clone().and_then(from).or_else(|| self.msi_icon(prog).and_then(from));
        of.or_else(|| self.main_exe(prog).and_then(from)).or_else(|| prog.uninstall_string.clone().and_then(from))
    }

    fn msi_icon(&self, prog: &Program) -> Option<String> {
        let packed = cmdline::pack_guid(prog.msi_product_code.as_deref()?)?;
        let places = [(Hive::LocalMachine, r"SOFTWARE\Classes\Installer\Products"), (Hive::CurrentUser, r"Software\Microsoft\Installer\Products")];
        places.iter().find_map(|(h, base)| self.p.reg.value(*h, &format!(r"{base}\{packed}"), "ProductIcon")?.as_string()).filter(|s| !s.trim().is_empty())
    }

    /// El ejecutable de su carpeta que más parece el suyo: el que se llama como él o, si no, el mayor.
    fn main_exe(&self, prog: &Program) -> Option<String> {
        if prog.is_store() || scan::is_browser_app(prog) {
            return None;
        }
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let name = plain(&prog.name);
        let dirs = self.raw_dirs(prog).into_iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok());
        dirs.flat_map(|d| [winpath::join(&d, "bin"), d])
            .flat_map(|d| self.p.fs.list_dir(&d))
            .filter(|e| !e.is_dir && winpath::extension(&e.name).as_deref() == Some("exe"))
            .filter_map(|e| {
                let stem = plain(&e.name[..e.name.len() - 4]);
                let other = ["unins", "setup", "updat", "crash", "report", "helper", "install"].iter().any(|w| stem.contains(w));
                (!other).then(|| ((stem.len() > 2 && name.contains(&stem), e.size), e.path))
            })
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, path)| path)
    }

    // ------------------------------------------------------------ Desinstalación

    /// Lo del usuario que se iría con el programa: Windows borra los datos de una app de la Store, y
    /// hay desinstaladores que se llevan su carpeta entera.
    fn yours<'a>(&self, prog: &Program, dirs: impl Iterator<Item = &'a String>) -> Option<(String, Personal)> {
        let places: Vec<String> = match &prog.store {
            Some(s) => vec![winpath::join(&winpath::join(&self.p.dirs.local_app_data, "Packages"), &s.family_name)],
            // Steam solo quita lo que descargó: las partidas se quedan.
            None if self.launcher_of(prog, false).as_deref() == Some("Steam") => return None,
            None => dirs.cloned().collect(),
        };
        places.into_iter().filter_map(|d| crate::personal::inspect(&self.p, &d).map(|k| (d, k))).max_by_key(|(_, k)| *k)
    }

    /// Guarda dónde vive el programa y cuánto ocupa ANTES de desinstalarlo (la carpeta
    /// desaparece después).
    pub fn prepare(&self, prog: &Program) -> Anchors {
        let mut a = scan::prepare(&self.p, prog);
        let all = self.programs();
        a.measured = crate::store::home(&self.p, prog).map_or_else(|| self.program_dirs(prog, &all), |d| vec![d]);
        a.size_before = a.measured.iter().map(|d| self.p.fs.dir_size(d)).sum();
        if let (false, true, Some(size)) = (prog.is_store(), only_setup(&a.measured), prog.estimated_size) {
            a.unseen = self.disk().map(|d| (d.free, size));
        }
        let hosts = self.hosts(prog, &all);
        a.yours = self.yours(prog, a.measured.iter().chain(hosts.iter().map(|h| &h.dir)));
        a.guests = hosts.into_iter().flat_map(|h| h.guests).collect();
        a.guests.sort_by_key(|(_, name)| name.to_lowercase());
        a.guests.dedup_by(|a, b| a.1 == b.1);
        a
    }

    /// Procesos que hay que cerrar antes de desinstalar.
    pub fn blocking_processes(&self, prog: &Program, anchors: &Anchors) -> Vec<ProcessInfo> {
        // Hay instaladores que dicen vivir en «Archivos de programa»: lo de ahí no es suyo.
        let norms: Vec<String> = anchors.dirs.iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok()).map(|d| winpath::norm(d)).collect();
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

    /// Si el usuario tiene apagada la protección del sistema, no se pide: Windows la encendería.
    pub fn create_restore_point(&self, prog: &Program) -> Result<()> {
        self.look_restore_points();
        if let Some(why) = self.no_restore_points() {
            return Err(anyhow!(why));
        }
        Ok(self.p.sys.create_restore_point(&format!("Raíz: antes de desinstalar {}", prog.name))?)
    }

    /// Mira si Windows da puntos de restauración, sin pedirle ninguno. Pueden encenderlos o
    /// apagarlos sin cerrar Raíz.
    pub fn look_restore_points(&self) {
        *self.no_points.lock().unwrap_or_else(|e| e.into_inner()) = self.p.sys.no_restore_points();
    }

    /// Por qué no habría punto de restauración, según se vio la última vez. No tarda nada.
    pub fn no_restore_points(&self) -> Option<&'static str> {
        *self.no_points.lock().unwrap_or_else(|e| e.into_inner())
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
            // Windows guarda los archivos mientras la tenga otra cuenta, aunque ya se borrara, y
            // de las que trae de fábrica guarda una copia para las que se creen.
            let last = inventory::others_have(&self.p, &store.full_name) == Some(false);
            self.p.sys.remove_store_app(&store.full_name, last)?;
            self.invalidate();
            return Ok(UninstallOutcome::Finished { exit_code: Some(0) });
        }
        let Some(cmd) = self.uninstall_command(prog, silent) else {
            return Ok(UninstallOutcome::NoUninstaller);
        };
        // Carpetas del programa (validadas: nunca las de otro programa, como la de Steam).
        let dirs = self.program_dirs(prog, &self.programs());
        let gone = || self.gone(prog, &dirs);
        // Sin ventanas no puede preguntar si se lleva también lo del usuario: se pone una red debajo.
        let net = if cmd.silent && cmd.url.is_none() { self.cast_net(prog, &dirs)? } else { None };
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
        let waiting = !matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::Interrupted);
        let back = match net {
            Some(net) if waiting => net.pull(&self.p),
            // Ya no se le espera, pero puede seguir borrando: la red se queda hasta que se abra Raíz otra vez.
            Some(net) => {
                self.nets.lock().unwrap_or_else(|e| e.into_inner()).push(net);
                Vec::new()
            }
            None => Vec::new(),
        };
        self.put_back.lock().unwrap_or_else(|e| e.into_inner()).insert(prog.id.clone(), back);
        match result {
            Ok(code) => Ok(UninstallOutcome::Finished { exit_code: code }),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Ok(UninstallOutcome::Cancelled),
            Err(e) if wait::needs_admin(&e) => Ok(UninstallOutcome::NeedsAdmin { exe: cmd.exe }),
            Err(e) => Err(e.into()),
        }
    }

    /// Pone a salvo lo del usuario mientras trabaja un desinstalador en silencio.
    fn cast_net(&self, prog: &Program, dirs: &[String]) -> Result<Option<rescue::Net>> {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let items = scan::yours(&self.p, prog, &others);
        rescue::cast(&self.p, &items, dirs, wait::is_game(prog)).map_err(|e| match items.iter().filter_map(|i| i.personal).max() {
            Some(kind) => rescue::Unsafe(kind).into(),
            None => e.into(),
        })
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
        let mut report = scan::scan(&self.p, prog, anchors, &others, mode, progress);
        let put_back = self.put_back.lock().unwrap_or_else(|e| e.into_inner());
        for t in put_back.get(&prog.id).into_iter().flatten() {
            for it in report.items.iter_mut().filter(|i| i.personal.is_some() && (i.target == *t || scan::covers(&i.target, t) || scan::covers(t, &i.target))) {
                it.evidence.insert(0, Evidence::PutBack);
            }
        }
        report
    }

    /// Quita los restos marcados (a la cuarentena, salvo `permanent`) y lo apunta en el
    /// historial. Sin nada marcado no crea ninguna entrada: el `id` del resultado queda vacío.
    pub fn execute(&self, prog: &Program, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let kind = if opts.forced { EventKind::Forced } else { EventKind::Uninstall };
        self.remove(kind, &prog.name, prog.version.clone(), report, &others, opts.permanent)
    }

    /// Quita lo que se quedó al desinstalar un programa y el usuario ha marcado después. Si mientras
    /// tanto se ha vuelto a instalar, lo suyo queda protegido como lo de cualquier otro.
    pub fn execute_rest(&self, prog: &Program, report: &ScanReport, permanent: bool) -> Result<Record> {
        // Si de él solo queda su línea en la lista de Windows, no protege nada.
        let others: Vec<Program> = self.programs().into_iter().filter(|o| !(o.is_broken && o.id == prog.id)).collect();
        self.remove(EventKind::Orphans, &prog.name, prog.version.clone(), report, &others, permanent)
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
        // Lo del usuario que se quita a propósito no puede volver de una red que se quedó puesta.
        self.nets.lock().unwrap_or_else(|e| e.into_inner()).retain(|n| {
            let kept = !selected.iter().any(|i| i.personal.is_some() && n.holds(&i.target));
            if !kept {
                n.remove(&self.p);
            }
            kept
        });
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
        let asked: Vec<&JunkItem> = groups.iter().filter(|g| g.selected && g.kind == JunkKind::TempDocuments).flat_map(|g| &g.items).collect();
        // Lo que llega de fuera no se cree: solo lo que de verdad está suelto en una carpeta Temp.
        let mine = cleanup::still_in_temp(&self.p, &asked);
        out.skipped += asked.len() - mine.len();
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
        let ext = winpath::extension(&target).unwrap_or_default();
        if ext == "lnk"
            && let Some(link) = crate::lnk::read(&self.p, &target) {
            if let Some(app) = link.app {
                return programs.iter().position(|p| p.store.as_ref().is_some_and(|s| s.family_name.eq_ignore_ascii_case(&app)));
            }
            if let Some(t) = link.target.or(link.working_dir) {
                target = self.p.expand_path(&t);
            }
        } else if ext == "url"
            && let Some(link) = crate::lnk::read_url(&self.p, &target) {
            // El icono de un juego: dice cuál es, o usa el dibujo de su programa.
            if let Some(game) = wait::launcher_game(&link.url) {
                return programs.iter().position(|p| wait::game_of(p).as_ref() == Some(&game));
            }
            if let Some(icon) = link.icon.filter(|i| winpath::extension(i).as_deref() == Some("exe")) {
                target = self.p.expand_path(&icon);
            }
        }
        let t = winpath::norm(&target);
        let mut best: Option<(usize, usize)> = None;
        for (i, prog) in programs.iter().enumerate() {
            let hosts = self.hosts(prog, programs).into_iter().filter(|h| h.owns(&t)).map(|h| h.dir);
            let store = [prog.install_location.clone().filter(|_| prog.is_store()), crate::store::home(&self.p, prog)].into_iter().flatten();
            for dir in self.program_dirs(prog, programs).into_iter().chain(hosts).chain(store) {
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
    use crate::platform::{KnownDirs, RegValue};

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

    #[test]
    fn lo_que_se_quedo_se_quita_despues() {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Foo";
        let dirs = KnownDirs::standard("Ana");
        let (reg, fs) = (Arc::new(MemRegistry::new()), Arc::new(MemFs::new()));
        let left = r"C:\Users\Ana\AppData\Local\Foo\datos.bin";
        fs.add_file(left, 5, std::time::SystemTime::now()).add_file(FILES, 1, std::time::SystemTime::now());
        let p = Platform { reg: reg.clone(), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false };
        let e = Engine::new(p);
        let folder = winpath::parent(left).unwrap();
        let thing = Leftover { id: 0, kind: LeftoverKind::Folder, target: Target::Path { path: folder.clone(), is_dir: true }, confidence: Confidence::Medium, evidence: Vec::new(), size: 5, user_data: false, personal: None, owner: Some("Foo".into()), selected: true };
        let report = ScanReport { items: vec![thing], ..Default::default() };

        // Se ha vuelto a instalar ahí mismo: ya no es una sobra.
        reg.put(Hive::LocalMachine, key, RegValue::sz("DisplayName", "Foo")).put(Hive::LocalMachine, key, RegValue::sz("UninstallString", FILES)).put(Hive::LocalMachine, key, RegValue::sz("InstallLocation", &folder));
        let prog = e.programs().into_iter().find(|p| p.name == "Foo").unwrap();
        assert_eq!(e.execute_rest(&prog, &report, false).unwrap().failed().len(), 1);
        assert!(e.p.fs.exists(left));

        // Solo queda su línea en la lista de Windows, sin nada detrás: eso no protege sus restos.
        reg.put(Hive::LocalMachine, key, RegValue::sz("UninstallString", r"C:\Vieja\unins000.exe")).put(Hive::LocalMachine, key, RegValue::sz("InstallLocation", r"C:\Vieja"));
        e.invalidate();
        assert!(e.programs().iter().any(|p| p.id == prog.id && p.is_broken));
        let rec = e.execute_rest(&prog, &report, false).unwrap();
        assert_eq!((rec.failed().len(), rec.items.len(), rec.program_name.as_str()), (0, 1, "Foo"));
        assert!(!e.p.fs.exists(left));
        assert_eq!(e.history()[0].name, "Foo");
    }

    #[test]
    fn si_no_hay_puntos_de_restauracion_se_sabe_sin_pedirlos() {
        let (e, sys) = engine(false);
        let prog = program(Hive::LocalMachine, FILES);
        e.look_restore_points();
        assert_eq!(e.no_restore_points(), None);
        sys.no_points.store(true, Ordering::Relaxed);
        let copy = e.clone();
        e.look_restore_points();
        assert_eq!(copy.no_restore_points(), Some(crate::platform::PROTECTION_OFF), "lo saben todas las copias");
        assert_eq!(e.create_restore_point(&prog).unwrap_err().to_string(), crate::platform::PROTECTION_OFF);
        assert!(sys.calls.lock().unwrap().iter().all(|l| !l.starts_with("restore-point")), "a Windows no se le pide ninguno");
        // La encienden sin cerrar Raíz.
        sys.no_points.store(false, Ordering::Relaxed);
        copy.create_restore_point(&prog).unwrap();
        assert_eq!(e.no_restore_points(), None);
    }

    /// Las apps de la Store se miden, se ven abiertas y cuentan lo que liberan. Los juegos de Xbox
    /// también, aunque estén detrás de un enlace.
    #[test]
    fn las_apps_de_la_store_ocupan_y_liberan() {
        const REAL: &str = r"C:\XboxGames\Carreras\Content";
        let t = std::time::SystemTime::now();
        let dirs = KnownDirs::standard("Ana");
        let fs = MemFs::new();
        fs.add_file(r"C:\Program Files\WindowsApps\Chat\chat.exe", 700, t)
            .add_file(&format!(r"{REAL}\juego.exe"), 9000, t)
            .add_link_to(r"C:\Program Files\WindowsApps\Carreras", REAL, t)
            .add_link(r"C:\Program Files\WindowsApps\Rota", t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |name: &str| Program {
            id: format!("store:{name}"),
            name: name.into(),
            source: ProgramSource::Store,
            install_location: Some(format!(r"C:\Program Files\WindowsApps\{name}")),
            store: Some(StoreInfo { full_name: format!("{name}_1_x64__abc"), family_name: format!("{name}_abc") }),
            ..Default::default()
        };
        let all = [app("Chat"), app("Carreras"), app("Rota"), app("NoEsta")];
        assert_eq!(all.each_ref().map(|p| e.size(p, &all)), [Some(700), Some(9000), None, None]);
        let procs = [ProcessInfo { pid: 7, name: "juego.exe".into(), exe: Some(format!(r"{REAL}\juego.exe")), memory: 5 }];
        let usage = e.usage_index();
        assert_eq!(all.each_ref().map(|p| e.activity(p, &all, &procs, &usage).running_processes), [0, 1, 0, 0]);
        // Son de Windows: se miden, pero nunca se ofrece quitar nada de ahí.
        assert!(e.program_dirs(&all[1], &all).is_empty());
        let anchors = e.prepare(&all[1]);
        assert_eq!(anchors.size_before, 9000);
        let freed = || e.scan(&all[1], &anchors, ScanMode::AfterUninstall, &|_| {}).uninstaller_bytes;
        assert_eq!(freed(), 0, "sigue ahí: no se ha liberado nada");
        for dir in [REAL, r"C:\Program Files\WindowsApps\Carreras"] {
            e.p.fs.remove_dir_all(dir).unwrap();
        }
        assert_eq!(freed(), 9000);
    }

    /// Una app de la Store se reconoce por su ejecutable y por su icono del escritorio, que no lleva
    /// ninguna ruta. Windows lo deja roto al quitarla: también es un resto.
    #[test]
    fn el_icono_de_una_app_de_la_store() {
        let (dirs, fs, t) = (KnownDirs::standard("Ana"), MemFs::new(), std::time::SystemTime::now());
        let icon = |name: &str| format!(r"C:\Users\Ana\Desktop\{name}.lnk");
        for name in ["Chat", "Otra", "NoEsta"] {
            fs.add_file_bytes(&icon(name), crate::lnk::build_app(&format!("Acme.{name}_cv1g1gvanyjgm!App")), t);
        }
        fs.add_file(r"C:\Program Files\WindowsApps\Chat\chat.exe", 1, t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |name: &str| Program {
            id: format!("store:{name}"),
            name: name.into(),
            source: ProgramSource::Store,
            install_location: Some(format!(r"C:\Program Files\WindowsApps\{name}")),
            store: Some(StoreInfo { full_name: format!("Acme.{name}_1_x64__cv1g1gvanyjgm"), family_name: format!("Acme.{name}_CV1G1GVANYJGM") }),
            ..Default::default()
        };
        let all = [app("Chat"), app("Otra")];
        assert_eq!([&icon("Chat"), &icon("Otra"), &icon("NoEsta"), r"C:\Program Files\WindowsApps\Chat\chat.exe", r"C:\Program Files\WindowsApps\x.exe"].map(|f| e.program_for_path(&all, f)), [Some(0), Some(1), None, Some(0), None]);
        let r = e.scan(&all[0], &e.prepare(&all[0]), ScanMode::Forced, &|_| {});
        assert_eq!(r.items.iter().map(|i| (i.location(), i.selected)).collect::<Vec<_>>(), [(icon("Chat"), true)]);
    }

    /// Windows no borra los archivos de una app mientras la tenga alguien, y cuenta también las
    /// cuentas que ya no existen. Lo que es de todo el equipo se queda si la usa otra cuenta.
    #[test]
    fn de_una_app_de_la_store_se_van_los_archivos_si_nadie_mas_la_usa() {
        let (ana, bob, old) = ("S-1-5-21-7-1001", "S-1-5-21-7-1002", "S-1-5-21-9-1000");
        let run = |having: Option<Vec<&str>>, me: Option<&str>| {
            let (dirs, reg, fs, t) = (KnownDirs::standard("Ana"), MemRegistry::new(), MemFs::new(), std::time::SystemTime::now());
            fs.add_file(r"C:\Program Files\WindowsApps\Clipper\clip.exe", 700, t).add_dir(r"C:\Users\Ana", t).add_dir(r"C:\Users\Bob", t);
            fs.add_file(r"C:\ProgramData\Clipper Studio\comun.db", 5, t).add_file(r"C:\Users\Ana\AppData\Local\Clipper Studio\mio.db", 5, t);
            for (sid, name) in [(ana, "Ana"), (bob, "Bob")] {
                reg.put(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}"), RegValue::sz("ProfileImagePath", &format!(r"C:\Users\{name}")));
            }
            for hive in [Hive::LocalMachine, Hive::CurrentUser] {
                reg.put(hive, r"SOFTWARE\Clipper Studio", RegValue::sz("Idioma", "es"));
            }
            let sys = Arc::new(NullSystem { store_users: having.map(|l| l.iter().map(|s| s.to_string()).collect()), sid: std::sync::Mutex::new(me.map(str::to_string)), ..Default::default() });
            let e = Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false });
            let app = Program {
                id: "store:clip".into(),
                name: "Clipper Studio".into(),
                source: ProgramSource::Store,
                install_location: Some(r"C:\Program Files\WindowsApps\Clipper".into()),
                store: Some(StoreInfo { full_name: "Clipper_1_x64__abc".into(), family_name: "Clipper_abc".into() }),
                ..Default::default()
            };
            let anchors = e.prepare(&app);
            e.run_uninstaller(&app, true, false, &AtomicBool::new(false)).unwrap();
            let r = e.scan(&app, &anchors, ScanMode::AfterUninstall, &|_| {});
            let last = sys.calls.lock().unwrap().iter().any(|c| c.starts_with("store-remove-last "));
            assert_eq!(r.left_bytes, 700, "el Windows de mentira no borra nada");
            let found: Vec<String> = r.items.iter().map(|i| i.location()).collect();
            for (place, common) in [(r"C:\ProgramData\Clipper Studio", true), (r"HKLM\SOFTWARE\Clipper Studio", true), (r"C:\Users\Ana\AppData\Local\Clipper Studio", false), (r"HKCU\SOFTWARE\Clipper Studio", false)] {
                let kept = r.excluded.iter().any(|x| x.location.eq_ignore_ascii_case(place) && x.reason == ExcludeReason::OtherAccount);
                assert_eq!((found.iter().any(|f| f.eq_ignore_ascii_case(place)), kept), (last || !common, common && !last), "{place}: {found:?} {:?}", r.excluded);
            }
            // Con mi versión ya borrada del disco, lo que es de todos se sigue quedando, y se dice.
            let gone = ScanReport { left_bytes: 0, ..r.clone() }.stays();
            assert_eq!(gone, if last { Stays::Nothing } else { Stays::Common });
            (last, r.stays())
        };
        assert_eq!(run(Some(vec![ana]), Some(ana)), (true, Stays::Files));
        assert_eq!(run(Some(vec![old, ana]), Some("s-1-5-21-7-1001")), (true, Stays::Files), "la otra cuenta ya no existe");
        assert_eq!(run(Some(vec![]), None), (true, Stays::Files), "no la tiene nadie");
        assert_eq!(run(Some(vec![bob, ana]), Some(ana)), (false, Stays::OtherAccount), "la usa Bob: se la queda, y se dice");
        assert_eq!(run(Some(vec!["S-1-5-18", ana]), Some(ana)), (false, Stays::OtherAccount), "ni idea de quién es: no se toca");
        assert_eq!(run(None, Some(ana)), (false, Stays::Files), "Windows no lo quiere decir");
        assert_eq!(run(Some(vec![ana]), None), (false, Stays::Files), "no se sabe quién mira");
    }

    #[test]
    fn el_icono_que_no_se_dice_se_busca() {
        let (dirs, reg, fs, t) = (KnownDirs::standard("Ana"), MemRegistry::new(), MemFs::new(), std::time::SystemTime::now());
        for (file, size) in [("unins000.exe", 90), ("grande.exe", 80), ("FooPlayer.exe", 5), ("leeme.txt", 99), (r"bin\foo.exe", 6), (r"datos\otro.exe", 70)] {
            fs.add_file(&format!(r"C:\Program Files\Foo\{file}"), size, t);
        }
        fs.add_file(r"C:\Program Files\Bar\uno.exe", 1, t).add_file(r"C:\Program Files\Bar\dos.exe", 2, t);
        reg.put(Hive::LocalMachine, r"SOFTWARE\Classes\Installer\Products\68AB67CA330133017706CB5110E47A00", RegValue::sz("ProductIcon", r"C:\Windows\Installer\x.ico"));
        let e = Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let at = |name: &str, dir: &str| Program { id: name.into(), name: name.into(), install_location: Some(dir.into()), ..Default::default() };
        assert_eq!(e.main_exe(&at("Foo Player 2", r"C:\Program Files\Foo")).as_deref(), Some(r"C:\Program Files\Foo\bin\foo.exe"), "se llama como él, y es el mayor de los dos");
        assert_eq!(e.main_exe(&at("Bar", r"C:\Program Files\Bar")).as_deref(), Some(r"C:\Program Files\Bar\dos.exe"));
        // Un sitio que no es suyo no dice nada.
        assert_eq!(e.main_exe(&at("Mala", r"C:\Program Files")), None);
        let msi = Program { msi_product_code: Some("{AC76BA86-1033-1033-7760-BC15014EA700}".into()), ..at("Msi", "") };
        assert_eq!(e.msi_icon(&msi).as_deref(), Some(r"C:\Windows\Installer\x.ico"));
        assert_eq!(e.msi_icon(&at("Foo", "")), None);
    }

    /// Python y el SDK de Windows solo dicen dónde está la copia de su instalador: lo que ocupan
    /// es lo que declaran, y lo que se gana al quitarlos, lo que crece el sitio libre.
    #[test]
    fn lo_que_no_dice_donde_vive_tambien_ocupa() {
        const SETUP: &str = r"C:\ProgramData\Package Cache\{5a1b}\python-3.12.exe";
        let (dirs, fs, sys, t) = (KnownDirs::standard("Ana"), MemFs::new(), Arc::new(NullSystem::default()), std::time::SystemTime::now());
        fs.add_file(SETUP, 30, t).add_file(r"C:\Program Files\Foo\foo.exe", 30, t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |id: &str, exe: &str, size: Option<u64>| Program { id: id.into(), name: id.into(), uninstall_string: Some(format!("\"{exe}\" /uninstall")), estimated_size: size, ..Default::default() };
        let all = [app("Python 3.12", SETUP, Some(900)), app("Pequeño", SETUP, Some(5)), app("Foo", r"C:\Program Files\Foo\foo.exe", Some(900)), app("Sin nada", r"C:\Program Files\Bar\x.exe", None)];
        assert_eq!(all.each_ref().map(|p| e.size(p, std::slice::from_ref(p))), [Some(900), Some(30), Some(30), None]);
        let gained = |p: &Program, before: u64, after: u64| {
            let disk = |free| *sys.disk.lock().unwrap() = Some(DiskSpace { total: 10_000, free });
            disk(before);
            let a = e.prepare(p);
            disk(after);
            e.scan(p, &a, ScanMode::AfterUninstall, &|_| {}).uninstaller_bytes
        };
        assert_eq!(gained(&all[0], 1000, 1600), 600);
        assert_eq!(gained(&all[0], 1000, 9000), 900, "no más de lo que dice ocupar");
        assert_eq!(gained(&all[0], 1000, 400), 0);
        assert_eq!(gained(&all[2], 1000, 1600), 0, "su carpeta sigue ahí");
    }

    // ------------------------------------------------------------ Uso

    fn age(t: Option<chrono::DateTime<Utc>>) -> Option<i64> {
        t.map(|t| (Utc::now() - t).num_days())
    }

    /// Equipo con Foo y Bar (los dos con `tool.exe`), una app web de Chrome y Prefetch.
    fn usage_machine(track: bool) -> (Engine, Vec<Program>) {
        let dirs = KnownDirs::standard("Ana");
        let reg = Arc::new(MemRegistry::new());
        let fs = MemFs::new();
        let now = std::time::SystemTime::now();
        let day = |d: u64| now - Duration::from_secs(d * 86_400);
        for f in ["Foo\\foo.exe", "Foo\\tool.exe", "Foo\\setup.exe", "Foo\\unins000.exe", "Bar\\bar.exe", "Bar\\bin\\tool.exe"] {
            fs.add_file(&format!(r"C:\Program Files\{f}"), 1, now);
        }
        fs.add_file(r"C:\Program Files\Google\Chrome\Application\chrome.exe", 1, now);
        fs.add_file(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abc\app.ico", 1, now);
        for (f, d) in [("FOO.EXE", 40), ("TOOL.EXE", 1), ("SETUP.EXE", 0), ("BAR.EXE", 400)] {
            fs.add_file(&format!(r"C:\Windows\Prefetch\{f}-1A2B3C4D.pf"), 1, day(d));
        }
        let un = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for (key, name, loc) in [("Foo", "Foo", r"C:\Program Files\Foo"), ("Bar", "Bar", r"C:\Program Files\Bar")] {
            reg.put(Hive::LocalMachine, &format!(r"{un}\{key}"), RegValue::sz("DisplayName", name));
            reg.put(Hive::LocalMachine, &format!(r"{un}\{key}"), RegValue::sz("InstallLocation", loc));
        }
        let app = format!(r"{un}\chrome-abc");
        reg.put(Hive::LocalMachine, &app, RegValue::sz("DisplayName", "Mi app"));
        reg.put(Hive::LocalMachine, &app, RegValue::sz("UninstallString", r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --uninstall-app-id=abc"#));
        reg.put(Hive::LocalMachine, &app, RegValue::sz("DisplayIcon", r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abc\app.ico"));
        // Chrome se usó hoy, y una app de la Store hace 3 días.
        let ua = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";
        for (name, d) in [(r"C:\Program Files\Google\Chrome\Application\chrome.exe", 0), ("Fam_abc!App", 3)] {
            let mut data = vec![0u8; 72];
            data[60..68].copy_from_slice(&crate::usage::utc_to_filetime(Utc::now() - chrono::Duration::days(d)).to_le_bytes());
            reg.put(Hive::CurrentUser, ua, RegValue::binary(&crate::usage::rot13(name), &data));
        }
        if !track {
            reg.put(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", RegValue::dword("Start_TrackProgs", 0));
        }
        let p = Platform { reg, fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false };
        let e = Engine::new(p);
        let mut progs = e.programs();
        progs.push(Program { id: "store:fam".into(), name: "Tienda".into(), source: ProgramSource::Store, store: Some(StoreInfo { full_name: "Fam_1_x64__abc".into(), family_name: "FAM_abc".into() }), ..Default::default() });
        (e, progs)
    }

    #[test]
    fn el_uso_sale_de_prefetch_sin_confundir_programas() {
        let (e, progs) = usage_machine(true);
        let usage = e.usage_index();
        assert!(usage.tracking);
        let last = |name: &str| age(e.stats(progs.iter().find(|p| p.name == name).unwrap(), &progs, &[], &usage).last_used);
        // `tool.exe` lo llevan Foo y Bar: no es de ninguno. `setup.exe` y `unins000.exe` son genéricos.
        assert_eq!(last("Foo"), Some(40));
        assert_eq!(last("Bar"), Some(400));
        // Cada uno de los dos solo vale si el otro no lo comparte (con uno solo, sí contaría).
        let solo = [progs[1].clone()];
        e.invalidate();
        assert_eq!(age(e.stats(&solo[0], &solo, &[], &usage).last_used), Some(1));
        // Un programa que no está en la lista que se da no tiene lista de ejecutables: sin Prefetch.
        e.invalidate();
        assert_eq!(e.stats(&solo[0], &[], &[], &usage).last_used, None);
    }

    #[test]
    fn las_apps_de_la_tienda_van_por_familia_y_las_web_no_tienen_datos() {
        let (e, progs) = usage_machine(true);
        let usage = e.usage_index();
        let stats = |name: &str| e.stats(progs.iter().find(|p| p.name == name).unwrap(), &progs, &[], &usage);
        assert_eq!(age(stats("Tienda").last_used), Some(3));
        let web = stats("Mi app");
        assert_eq!(web.last_used, None, "Chrome se usó hoy, pero la app web no es Chrome");
        assert!(web.size_bytes.is_some_and(|s| s <= 1), "ni mide la carpeta del navegador");
    }

    /// Steam vive en la misma carpeta que sus juegos: se mide sin ellos, y se avisa.
    #[test]
    fn un_programa_con_otros_dentro() {
        let e = Engine::demo();
        let progs = e.programs();
        let find = |name: &str| progs.iter().find(|p| p.name == name).unwrap();
        let (steam, game) = (find("Steam"), find("Hollow Grove"));
        assert!(e.program_dirs(steam, &progs).is_empty(), "nunca se borra la carpeta de los juegos");
        let usage = e.usage_index();
        let procs = e.processes();
        let s = e.stats(steam, &progs, &procs, &usage);
        let all = e.p.fs.dir_size(r"C:\Program Files (x86)\Steam");
        let hollow = e.stats(game, &progs, &procs, &usage).size_bytes.unwrap();
        assert_eq!(s.size_bytes, Some(all - hollow));
        assert!(s.running_processes > 0 && s.autostart && s.last_used.is_some());

        let a = e.prepare(steam);
        assert_eq!(a.guests.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["Hollow Grove"]);
        assert_eq!(e.blocking_processes(steam, &a).iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["steam.exe"]);
        assert!(e.prepare(game).guests.is_empty());
        let at = |path: &str| e.program_for_path(&progs, path).map(|i| progs[i].name.as_str());
        assert_eq!(at(r"C:\Program Files (x86)\Steam\steam.exe"), Some("Steam"));
        assert_eq!(at(r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove\HollowGrove.exe"), Some("Hollow Grove"));
        // Sus iconos del escritorio no son `.lnk`.
        let icon = |url: &str, icon: &str| {
            let path = r"C:\Users\Ana\Desktop\Juego.url";
            e.p.fs.write_file(path, format!("[InternetShortcut]\r\nURL={url}\r\nIconFile={icon}\r\n").as_bytes()).unwrap();
            at(path)
        };
        let ico = r"C:\Program Files (x86)\Steam\steam\games\e1f4c0b8a3d27690.ico";
        assert_eq!(icon("steam://rungameid/1234560", ico), Some("Hollow Grove"));
        assert_eq!(icon("steam://launch/1234560/dialog", ""), Some("Hollow Grove"));
        assert_eq!(icon("steam://rungameid/99", ico), None, "un juego que ya no está no es Steam");
        assert_eq!(icon("com.epicgames.launcher://apps/x", r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove\HollowGrove.exe"), Some("Hollow Grove"));
        assert_eq!(icon("https://example.com", ico), None);
    }

    /// Lo del usuario que se borraría con el programa se avisa antes: después no hay vuelta atrás.
    #[test]
    fn avisa_de_lo_tuyo_que_se_iria_con_el() {
        let e = Engine::demo();
        let (progs, apps) = (e.programs(), e.store_programs());
        let find = |name: &str| progs.iter().find(|p| p.name == name).unwrap();
        let (app, steam, game) = (&apps[0], find("Steam"), find("Hollow Grove"));
        let put = |path: &str| {
            e.p.fs.create_dir_all(&winpath::parent(path).unwrap()).unwrap();
            e.p.fs.write_file(path, b"algo").unwrap();
        };
        assert_eq!(e.prepare(app).yours, None);
        assert_eq!(e.prepare(steam).yours, None);

        let data = format!(r"C:\Users\Ana\AppData\Local\Packages\{}", app.store.as_ref().unwrap().family_name);
        put(&format!(r"{data}\LocalState\plum.sqlite"));
        assert_eq!(e.prepare(app).yours, Some((data, Personal::Documents)));

        // Steam solo quita de un juego lo que descargó. Al quitar Steam sí se va todo.
        let at = r"C:\Program Files (x86)\Steam";
        put(&format!(r"{at}\steamapps\common\Hollow Grove\saves\uno.dat"));
        assert_eq!(e.prepare(game).yours, None);
        assert_eq!(e.prepare(steam).yours, Some((at.to_string(), Personal::SavedGames)));
    }

    /// Un instalador que dice vivir en «Archivos de programa» no cierra los demás programas.
    #[test]
    fn solo_se_cierra_lo_suyo() {
        let e = Engine::demo();
        let mut prog = e.programs().into_iter().find(|p| p.name.contains("VLC")).unwrap();
        for dir in [r"C:\Program Files", r"C:\Program Files (x86)", r"C:\Users\Ana\AppData\Local", r"C:\"] {
            prog.install_location = Some(dir.into());
            let a = Anchors { dirs: vec![dir.into()], ..Default::default() };
            assert!(e.blocking_processes(&prog, &a).is_empty(), "{dir}");
        }
    }

    #[test]
    fn los_documentos_de_temp_se_guardan_y_solo_esos() {
        let e = Engine::demo();
        let mut groups = e.junk(&|_| {});
        groups.retain(|g| g.kind == JunkKind::TempDocuments);
        groups[0].selected = true;
        let real = groups[0].items.len();
        // Alguien cuela un documento que no está en Temp.
        let doc = r"C:\Users\Ana\Documents\tesis.docx";
        e.p.fs.create_dir_all(r"C:\Users\Ana\Documents").unwrap();
        e.p.fs.write_file(doc, b"tesis").unwrap();
        groups[0].items.push(JunkItem { path: doc.into(), is_dir: false, size: 5, modified: None });
        let out = e.clean_junk(&groups, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(e.p.fs.exists(doc));
        assert_eq!((out.freed, out.removed, out.skipped), (0, 0, 1));
        assert!(real > 0 && out.kept > 0 && !e.p.fs.exists(&groups[0].items[0].path));
        assert_eq!(e.records()[0].items.len(), real);
    }

    #[test]
    fn sin_seguimiento_lo_viejo_es_sin_datos() {
        let (e, progs) = usage_machine(false);
        let usage = e.usage_index();
        assert!(!usage.tracking);
        let foo = progs.iter().find(|p| p.name == "Foo").unwrap();
        assert_eq!(e.stats(foo, &progs, &[], &usage).last_used, None, "hace 40 días no se sabe, no es «sin usar»");
        let tienda = progs.iter().find(|p| p.name == "Tienda").unwrap();
        assert_eq!(age(e.stats(tienda, &progs, &[], &usage).last_used), Some(3), "pero lo de hace 3 días es verdad");
    }
}
