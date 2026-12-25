//! Lo que arranca con Windows, con un interruptor que se puede deshacer.

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::SystemTime;

use crate::cmdline;
use crate::lnk;
use crate::model::{FileInfo, Hive, Program};
use crate::platform::{FsEntry, Platform, REG_BINARY, REG_EXPAND_SZ, REG_SZ, RegValue};
use crate::scan::{self, SERVICES};
use crate::tasks;
use crate::winpath;

const CU: Hive = Hive::CurrentUser;
const LM: Hive = Hive::LocalMachine;

/// (rama, clave Run, clave de StartupApproved). Cada una tiene la suya: dos entradas con el mismo
/// nombre en ramas distintas son dos cosas distintas.
pub(crate) const RUN_KEYS: [(Hive, &str, &str); 3] = [
    (CU, r"Software\Microsoft\Windows\CurrentVersion\Run", r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"),
    (LM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"),
    (LM, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32"),
];
const FOLDER_APPROVED_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const FOLDER_APPROVED_LM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const STORE_BASE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// Con estos, la descripción del ejecutable es la del intérprete y no dice nada del programa.
const INTERPRETERS: [&str; 9] = ["rundll32", "cmd", "powershell", "pwsh", "wscript", "cscript", "mshta", "regsvr32", "conhost"];

/// Empresas de seguridad y de controladores: mejor dejarlas (palabras sueltas, sin mayúsculas ni signos).
const KEEP_COMPANIES: [&str; 29] = [
    "microsoft defender", "avast", "avg", "avira", "bitdefender", "eset", "f secure", "withsecure", "kaspersky", "malwarebytes", "mcafee", "norton",
    "symantec", "gen digital", "panda", "sophos", "trend micro", "webroot", "realtek", "nvidia", "amd", "advanced micro devices", "intel", "synaptics",
    "elan", "conexant", "dolby", "qualcomm", "waves",
];

/// Dónde está apuntado que algo arranque con Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupSource {
    /// Valor `value` de la clave Run `key`. `approved`: clave donde Windows guarda si está activado.
    Run { hive: Hive, key: String, value: String, approved: String },
    /// Acceso directo de la carpeta Inicio.
    Folder { file: String, common: bool },
    /// Tarea programada que salta al iniciar sesión o al encender.
    Task { name: String },
    /// App de Microsoft Store: `key` tiene un valor `State`.
    Store { key: String },
    /// Servicio automático. Solo se enseña: desde aquí no se cambia.
    Service { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub id: String,
    /// Nombre para la gente: la descripción del ejecutable, o el del programa.
    pub name: String,
    pub publisher: Option<String>,
    /// Orden completa, tal como la guarda Windows.
    pub command: String,
    pub exe: Option<String>,
    /// Programa instalado al que pertenece (su `id`).
    pub program: Option<String>,
    pub enabled: bool,
    /// Lo que tendría que arrancar ya no existe.
    pub missing: bool,
    /// Seguridad, controladores o parte de Windows: mejor dejarlo como está.
    pub keep: bool,
    pub source: StartupSource,
}

/// Todo lo que arranca con Windows y no es del propio Windows.
pub fn entries(p: &Platform, programs: &[Program]) -> Vec<StartupEntry> {
    let mut b = Builder::new(p, programs);

    for (hive, key, approved) in RUN_KEYS {
        let states = approved_map(p, hive, approved);
        for v in p.reg.values(hive, key) {
            if !matches!(v.kind, REG_SZ | REG_EXPAND_SZ) || v.name.trim().is_empty() {
                continue;
            }
            let Some(command) = v.as_string().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else { continue };
            let id = format!("run:{}:{key}:{}", hive.short(), v.name);
            let source = StartupSource::Run { hive, key: key.into(), value: v.name.clone(), approved: approved.into() };
            let enabled = is_on(states.get(&v.name.to_lowercase()));
            let exe = exe_of(p, &command);
            b.add(id, source, &v.name, command, exe, enabled, None);
        }
    }

    for (common, dir) in [(false, &p.dirs.start_menu), (true, &p.dirs.common_start_menu)] {
        if dir.is_empty() {
            continue;
        }
        let states = approved_map(p, folder_hive(common), folder_approved(common));
        for e in p.fs.list_dir(&winpath::join(dir, "Startup")) {
            if e.is_dir || e.is_link || e.name.trim().is_empty() || e.name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let (command, exe) = shortcut(p, &e);
            let enabled = is_on(states.get(&e.name.to_lowercase()));
            let stem = e.name.rsplit_once('.').map_or(e.name.as_str(), |(s, _)| s);
            let id = format!("folder:{}:{}", if common { "all" } else { "user" }, e.name);
            b.add(id, StartupSource::Folder { file: e.name.clone(), common }, stem, command, exe, enabled, None);
        }
    }

    for t in tasks::list_tasks(p).into_iter().filter(|t| t.runs_at_logon_or_boot) {
        let command = t.commands.first().cloned().unwrap_or_default();
        let exe = exe_of(p, &command);
        let fallback = t.name.rsplit('\\').next().unwrap_or(&t.name).to_string();
        b.add(format!("task:{}", t.name), StartupSource::Task { name: t.name.clone() }, &fallback, command, exe, t.enabled, None);
    }

    for family in p.reg.subkeys(CU, STORE_BASE) {
        for task in p.reg.subkeys(CU, &format!(r"{STORE_BASE}\{family}")) {
            let key = format!(r"{STORE_BASE}\{family}\{task}");
            let Some(state) = store_state(p, &key).filter(|s| *s <= 4) else { continue };
            let program = b.owners.by_family(&family);
            let fallback = family.split('_').next().unwrap_or(&family).to_string();
            b.add(format!("store:{family}\\{task}"), StartupSource::Store { key }, &fallback, String::new(), None, matches!(state, 2 | 4), program);
        }
    }

    for name in p.reg.subkeys(LM, SERVICES) {
        let vals = p.reg.values(LM, &format!(r"{SERVICES}\{name}"));
        let find = |n: &str| vals.iter().find(|v| v.name.eq_ignore_ascii_case(n));
        // 0xC0: plantillas y copias de los servicios de cada usuario, que son de Windows.
        let kind = find("Type").and_then(RegValue::as_u32).unwrap_or(0);
        if find("Start").and_then(RegValue::as_u32) != Some(2) || kind & 0x30 == 0 || kind & 0xC0 != 0 {
            continue;
        }
        let Some(image) = find("ImagePath").and_then(RegValue::as_string).filter(|s| !s.trim().is_empty()) else { continue };
        let Some(exe) = exe_of(p, &scan::service_image(p, &image)).filter(|e| is_drive_path(e)) else { continue };
        if !p.dirs.windows.is_empty() && winpath::is_within(&exe, &p.dirs.windows) {
            continue;
        }
        if b.info(&exe).and_then(|i| i.company).is_some_and(|c| words(&c).iter().any(|w| w == "microsoft")) {
            continue;
        }
        let shown = find("DisplayName").and_then(RegValue::as_string).filter(|n| !n.trim().is_empty() && !n.starts_with('@')).unwrap_or_else(|| name.clone());
        b.add(format!("service:{name}"), StartupSource::Service { name: name.clone() }, &shown, image, Some(exe), true, None);
    }

    b.out.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id.clone()));
    b.out
}

/// Activa o desactiva una entrada sin borrarla.
pub fn set_enabled(p: &Platform, entry: &StartupEntry, enabled: bool) -> io::Result<()> {
    match &entry.source {
        StartupSource::Run { hive, key, value, approved } => {
            let known = RUN_KEYS.iter().any(|(h, k, a)| h == hive && k.eq_ignore_ascii_case(key) && a.eq_ignore_ascii_case(approved));
            if !known {
                return Err(invalid("clave de arranque desconocida"));
            }
            if p.reg.value(*hive, key, value).is_none() {
                return Err(io::Error::new(io::ErrorKind::NotFound, GONE));
            }
            write_approved(p, *hive, approved, value, enabled)
        }
        StartupSource::Folder { file, common } => {
            let plain = !file.is_empty() && file != "." && file != ".." && !file.contains(['\\', '/', ':']);
            let dir = if *common { &p.dirs.common_start_menu } else { &p.dirs.start_menu };
            if !plain || dir.is_empty() {
                return Err(invalid("archivo de la carpeta Inicio no válido"));
            }
            if !p.fs.exists(&winpath::join(&winpath::join(dir, "Startup"), file)) {
                return Err(io::Error::new(io::ErrorKind::NotFound, GONE));
            }
            write_approved(p, folder_hive(*common), folder_approved(*common), file, enabled)
        }
        StartupSource::Task { name } => {
            if !task_name_ok(name) {
                return Err(invalid("tarea no válida"));
            }
            p.sys.set_task_enabled(name, enabled)
        }
        StartupSource::Store { key } => {
            if !store_key_ok(key) {
                return Err(invalid("app de la Store no válida"));
            }
            let state = store_state(p, key).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, GONE))?;
            match state {
                0..=2 if (state == 2) == enabled => return Ok(()),
                0..=2 => {}
                3 | 4 => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "lo decide quien administra este equipo")),
                _ => return Err(invalid("estado desconocido")),
            }
            p.reg.set_value(CU, key, &RegValue::dword("State", if enabled { 2 } else { 1 }))?;
            if enabled {
                // Sin esta marca Windows lo trata como si el usuario nunca lo hubiera permitido.
                p.reg.set_value(CU, key, &RegValue::dword("UserEnabledStartupOnce", 1))?;
            }
            if store_state(p, key).map(|s| s == 2) != Some(enabled) {
                return Err(not_saved());
            }
            Ok(())
        }
        StartupSource::Service { .. } => Err(io::Error::new(io::ErrorKind::Unsupported, "los servicios solo se enseñan")),
    }
}

/// `\Carpeta\Tarea` sin segmentos vacíos ni `..`, y fuera de `\Microsoft`.
fn task_name_ok(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('\\') else { return false };
    let mut parts = rest.split('\\');
    let first = parts.clone().next().unwrap_or("").trim_end_matches([' ', '.']);
    !first.eq_ignore_ascii_case("microsoft") && parts.all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', ':']))
}

const GONE: &str = "ya no está: quizá lo quitó el propio programa";

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn not_saved() -> io::Error {
    io::Error::other("Windows no ha guardado el cambio")
}

pub(crate) fn folder_hive(common: bool) -> Hive {
    if common { LM } else { CU }
}

pub(crate) fn folder_approved(common: bool) -> &'static str {
    if common { FOLDER_APPROVED_LM } else { FOLDER_APPROVED_CU }
}

/// Primer byte de StartupApproved: par = activado, impar = desactivado; sin valor, activado.
fn is_on(v: Option<&RegValue>) -> bool {
    v.filter(|v| v.kind == REG_BINARY).and_then(|v| v.data.first().copied()).is_none_or(|b| b & 1 == 0)
}

/// Los valores de una clave de StartupApproved, leídos una vez (nombre en minúsculas).
fn approved_map(p: &Platform, hive: Hive, key: &str) -> HashMap<String, RegValue> {
    p.reg.values(hive, key).into_iter().map(|v| (v.name.to_lowercase(), v)).collect()
}

fn approved_enabled(p: &Platform, hive: Hive, key: &str, name: &str) -> bool {
    is_on(p.reg.value(hive, key, name).as_ref())
}

fn filetime_now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    since.as_secs().saturating_add(11_644_473_600).saturating_mul(10_000_000).saturating_add(u64::from(since.subsec_nanos()) / 100)
}

/// Cambia el bit 0 conservando el resto del valor, y lo vuelve a leer.
fn write_approved(p: &Platform, hive: Hive, key: &str, name: &str, enabled: bool) -> io::Result<()> {
    if approved_enabled(p, hive, key, name) == enabled {
        return Ok(());
    }
    let old = p.reg.value(hive, key, name).filter(|v| v.kind == REG_BINARY).map(|v| v.data).unwrap_or_default();
    let mut data = if old.is_empty() { vec![0x02] } else { old };
    data.resize(data.len().max(12), 0);
    if enabled {
        data[0] &= !1;
        data[4..12].fill(0);
    } else {
        data[0] |= 1;
        data[4..12].copy_from_slice(&filetime_now().to_le_bytes());
    }
    p.reg.set_value(hive, key, &RegValue::binary(name, &data))?;
    if approved_enabled(p, hive, key, name) != enabled {
        return Err(not_saved());
    }
    Ok(())
}

fn store_state(p: &Platform, key: &str) -> Option<u32> {
    p.reg.value(CU, key, "State").and_then(|v| v.as_u32())
}

/// `...\SystemAppData\<familia>\<tarea>` y nada más.
fn store_key_ok(key: &str) -> bool {
    let k = key.trim_matches('\\').replace('/', "\\").to_lowercase();
    let Some(rest) = k.strip_prefix(&format!("{}\\", STORE_BASE.to_lowercase())) else { return false };
    let parts: Vec<&str> = rest.split('\\').collect();
    parts.len() == 2 && parts.iter().all(|s| !s.is_empty() && *s != "." && *s != "..")
}

fn is_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' && !s.contains('%')
}

/// Ejecutable de una orden: expande variables y resuelve `rundll32` y compañía.
fn exe_of(p: &Platform, command: &str) -> Option<String> {
    // Solo archivos (`C:\Program Files\Microsoft` no es el ejecutable de `...\Microsoft Office\x.exe`); sin extensión, Windows prueba `.exe`.
    let is_file = |s: &str| p.fs.stat(s).is_some_and(|e| !e.is_dir);
    let exists = |s: &str| is_file(s) || (winpath::extension(s).is_none() && is_file(&format!("{s}.exe")));
    let (mut exe, _) = cmdline::split_command(&p.expand(command), &exists)?;
    if !is_file(&exe) && exists(&exe) {
        exe.push_str(".exe");
    }
    Some(winpath::clean(&cmdline::resolve_bare_exe(p, &exe))).filter(|e| !e.is_empty())
}

/// Orden y ejecutable de un archivo de la carpeta Inicio: el destino de un `.lnk`, o el propio archivo.
pub(crate) fn shortcut(p: &Platform, e: &FsEntry) -> (String, Option<String>) {
    let own = winpath::clean(&e.path);
    if winpath::extension(&own).as_deref() != Some("lnk") {
        return (own.clone(), Some(own));
    }
    let link = lnk::read(p, &e.path);
    let target = link.as_ref().and_then(|l| l.target.as_ref().or(l.env_target.as_ref()));
    let Some(target) = target.map(|t| winpath::clean(&p.expand(t))).filter(|t| !t.is_empty()) else { return (own, None) };
    let args = link.as_ref().and_then(|l| l.arguments.as_deref());
    (format!("\"{target}\"{}", args.map(|a| format!(" {a}")).unwrap_or_default()), Some(target))
}

/// Palabras en minúsculas, sin signos.
fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn is_interpreter(exe: &str) -> bool {
    let name = winpath::file_name(exe).to_lowercase();
    INTERPRETERS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// Seguridad, controladores o parte de Windows.
fn is_keep(p: &Platform, exe: Option<&str>, publisher: Option<&str>) -> bool {
    let d = &p.dirs;
    let bases = [(&d.windows, ""), (&d.program_files, "Windows Defender"), (&d.program_files_x86, "Windows Defender"), (&d.program_data, r"Microsoft\Windows Defender")];
    let in_roots = exe.is_some_and(|e| bases.iter().any(|(base, sub)| !base.is_empty() && winpath::is_within(e, &if sub.is_empty() { base.to_string() } else { winpath::join(base, sub) })));
    in_roots
        || publisher.is_some_and(|c| {
            let w = words(c);
            KEEP_COMPANIES.iter().any(|k| {
                let k: Vec<&str> = k.split(' ').collect();
                w.windows(k.len()).any(|win| win.iter().zip(&k).all(|(a, b)| a == b))
            })
        })
}

/// Programas instalados y sus carpetas, calculadas una vez; la validación, solo de los que hacen falta.
struct Owners<'a> {
    p: &'a Platform,
    programs: &'a [Program],
    raw: Vec<Vec<String>>,
    raw_norm: Vec<Vec<String>>,
    /// (carpeta normalizada, nombre, programa) de todos.
    all: Vec<(String, String, usize)>,
    valid: Vec<Option<Vec<String>>>,
}

impl<'a> Owners<'a> {
    fn new(p: &'a Platform, programs: &'a [Program]) -> Self {
        let raw: Vec<Vec<String>> = programs.iter().map(|g| scan::raw_anchor_dirs(p, g)).collect();
        let raw_norm: Vec<Vec<String>> = raw.iter().map(|ds| ds.iter().map(|d| winpath::norm(d)).collect()).collect();
        let all = raw_norm.iter().enumerate().flat_map(|(i, ds)| ds.iter().map(move |d| (d.clone(), programs[i].name.clone(), i))).collect();
        Self { p, programs, raw, raw_norm, all, valid: vec![None; programs.len()] }
    }

    /// Carpetas válidas del programa `i`, normalizadas.
    fn valid(&mut self, i: usize) -> &[String] {
        self.valid[i].get_or_insert_with(|| {
            let others: Vec<(String, String)> = self.all.iter().filter(|o| o.2 != i).map(|o| (o.0.clone(), o.1.clone())).collect();
            scan::validate_with(self.p, &self.programs[i], &self.raw[i], &others).iter().map(|d| winpath::norm(d)).collect()
        })
    }

    /// ¿Está justo en la carpeta de `i`, que tiene dentro las de otros (Steam y sus juegos)?
    fn hosts(&self, i: usize, exe: &str) -> bool {
        winpath::parent(exe).is_some_and(|dir| self.raw[i].iter().any(|d| winpath::eq(d, &dir)) && !scan::validate_with(self.p, &self.programs[i], &[dir], &[]).is_empty())
    }

    /// Programa cuya carpeta (la más honda) contiene el ejecutable.
    fn of(&mut self, exe: &str) -> Option<usize> {
        let n = winpath::norm(exe);
        let mut best: Option<(usize, usize)> = None;
        for i in 0..self.programs.len() {
            if !self.raw_norm[i].iter().any(|d| winpath::within_norm(&n, d)) {
                continue;
            }
            let depth = self.valid(i).iter().filter(|d| winpath::within_norm(&n, d)).map(|d| winpath::depth(d)).max();
            let depth = depth.or_else(|| self.hosts(i, exe).then(|| winpath::depth(&n).saturating_sub(1)));
            if let Some(d) = depth.filter(|d| best.is_none_or(|(bd, _)| *d > bd)) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    }

    fn by_family(&self, family: &str) -> Option<usize> {
        self.programs.iter().position(|g| g.store.as_ref().is_some_and(|s| s.family_name.eq_ignore_ascii_case(family)))
    }
}

struct Builder<'a> {
    p: &'a Platform,
    owners: Owners<'a>,
    infos: HashMap<String, Option<FileInfo>>,
    seen: HashSet<String>,
    out: Vec<StartupEntry>,
}

impl<'a> Builder<'a> {
    fn new(p: &'a Platform, programs: &'a [Program]) -> Self {
        Self { p, owners: Owners::new(p, programs), infos: HashMap::new(), seen: HashSet::new(), out: Vec::new() }
    }

    fn info(&mut self, exe: &str) -> Option<FileInfo> {
        let p = self.p;
        self.infos.entry(winpath::norm(exe)).or_insert_with(|| p.sys.file_info(exe)).clone()
    }

    /// Añade una entrada si su id no estaba ya. `program`: el programa si ya se sabe (Store).
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, id: String, source: StartupSource, fallback: &str, command: String, exe: Option<String>, enabled: bool, program: Option<usize>) {
        let id = id.to_lowercase();
        if !self.seen.insert(id.clone()) {
            return;
        }
        let missing = exe.as_deref().is_some_and(|e| is_drive_path(e) && self.p.fs.missing(e));
        let program = program.or_else(|| exe.as_deref().and_then(|e| self.owners.of(e)));
        let prog = program.map(|i| &self.owners.programs[i]);
        let interpreter = exe.as_deref().is_some_and(is_interpreter);
        let info = match exe.as_deref() {
            Some(e) if !missing && !interpreter && is_drive_path(e) => self.info(e),
            _ => None,
        };
        let text = |s: Option<&String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let name = text(info.as_ref().and_then(|i| i.description.as_ref())).or_else(|| text(prog.map(|g| &g.name))).unwrap_or_else(|| fallback.to_string());
        let publisher = text(info.as_ref().and_then(|i| i.company.as_ref())).or_else(|| text(prog.and_then(|g| g.publisher.as_ref())));
        let keep = is_keep(self.p, exe.as_deref(), publisher.as_deref());
        self.out.push(StartupEntry { id, name, publisher, command, exe, program: prog.map(|g| g.id.clone()), enabled, missing, keep, source });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{FileSystem, KnownDirs, Registry};
    use std::sync::Arc;

    const RUN_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_LM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    const RUN_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const APPROVED_LM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const APPROVED_WOW: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
    const T: SystemTime = SystemTime::UNIX_EPOCH;

    struct M {
        reg: Arc<MemRegistry>,
        fs: Arc<MemFs>,
        p: Platform,
    }

    fn platform(reg: Arc<dyn Registry>, fs: Arc<dyn FileSystem>) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform { reg, fs, sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map().into_iter().collect()), dirs, demo: true }
    }

    fn m() -> M {
        let (reg, fs) = (Arc::new(MemRegistry::new()), Arc::new(MemFs::new()));
        M { p: platform(reg.clone(), fs.clone()), reg, fs }
    }

    fn prog(id: &str, name: &str, location: &str) -> Program {
        Program { id: id.into(), name: name.into(), publisher: Some(format!("{name} Inc")), install_location: Some(location.into()), ..Default::default() }
    }

    fn get(es: &[StartupEntry], id: &str) -> StartupEntry {
        es.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("falta {id}")).clone()
    }

    fn by_value(es: &[StartupEntry], value: &str) -> StartupEntry {
        es.iter().find(|e| matches!(&e.source, StartupSource::Run { value: v, .. } if v == value)).unwrap_or_else(|| panic!("falta {value}")).clone()
    }

    fn approved_data(m: &M, hive: Hive, key: &str, name: &str) -> Vec<u8> {
        m.reg.value(hive, key, name).unwrap().data
    }

    /// Registro que falla al escribir o que dice que escribió y no lo hizo.
    struct Broken {
        inner: Arc<MemRegistry>,
        silent: bool,
    }

    impl Registry for Broken {
        fn subkeys(&self, h: Hive, p: &str) -> Vec<String> {
            self.inner.subkeys(h, p)
        }
        fn values(&self, h: Hive, p: &str) -> Vec<RegValue> {
            self.inner.values(h, p)
        }
        fn key_exists(&self, h: Hive, p: &str) -> bool {
            self.inner.key_exists(h, p)
        }
        fn create_key(&self, h: Hive, p: &str) -> io::Result<()> {
            self.inner.create_key(h, p)
        }
        fn set_value(&self, _: Hive, _: &str, _: &RegValue) -> io::Result<()> {
            if self.silent { Ok(()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
        }
        fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> {
            self.inner.delete_value(h, p, n)
        }
        fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> {
            self.inner.delete_key_tree(h, p)
        }
    }

    /// Sistema de archivos que nunca sabe si algo falta (permiso denegado, unidad desconectada).
    struct Opaque(Arc<MemFs>);

    impl FileSystem for Opaque {
        fn stat(&self, p: &str) -> Option<crate::platform::FsEntry> {
            self.0.stat(p)
        }
        fn list_dir(&self, p: &str) -> Vec<crate::platform::FsEntry> {
            self.0.list_dir(p)
        }
        fn read_file(&self, p: &str, n: usize) -> Option<Vec<u8>> {
            self.0.read_file(p, n)
        }
        fn create_dir(&self, p: &str) -> io::Result<()> {
            self.0.create_dir(p)
        }
        fn create_dir_all(&self, p: &str) -> io::Result<()> {
            self.0.create_dir_all(p)
        }
        fn write_file(&self, p: &str, d: &[u8]) -> io::Result<()> {
            self.0.write_file(p, d)
        }
        fn rename(&self, a: &str, b: &str) -> io::Result<()> {
            self.0.rename(a, b)
        }
        fn copy_file(&self, a: &str, b: &str) -> io::Result<()> {
            self.0.copy_file(a, b)
        }
        fn remove_file(&self, p: &str) -> io::Result<()> {
            self.0.remove_file(p)
        }
        fn remove_dir(&self, p: &str) -> io::Result<()> {
            self.0.remove_dir(p)
        }
        fn remove_dir_all(&self, p: &str) -> io::Result<()> {
            self.0.remove_dir_all(p)
        }
        fn delete_on_reboot(&self, p: &str) -> io::Result<()> {
            self.0.delete_on_reboot(p)
        }
        fn missing(&self, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn startup_approved_cuatro_bytes_y_valor_que_falta() {
        let m = m();
        for (byte, enabled) in [(0x02u8, true), (0x06, true), (0x03, false), (0x07, false)] {
            let name = format!("v{byte}");
            m.reg.put(CU, RUN_CU, RegValue::sz(&name, r"C:\a\x.exe"));
            m.reg.put(CU, APPROVED_CU, RegValue::binary(&name, &[byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
            assert_eq!(by_value(&entries(&m.p, &[]), &name).enabled, enabled, "byte {byte:#04x}");
        }
        m.reg.put(CU, RUN_CU, RegValue::sz("sin_valor", r"C:\a\x.exe"));
        m.reg.put(CU, RUN_CU, RegValue::sz("vacio", r"C:\a\x.exe"));
        m.reg.put(CU, APPROVED_CU, RegValue::binary("vacio", &[]));
        m.reg.put(CU, RUN_CU, RegValue::sz("dword", r"C:\a\x.exe"));
        m.reg.put(CU, APPROVED_CU, RegValue::dword("dword", 3));
        let es = entries(&m.p, &[]);
        assert!(by_value(&es, "sin_valor").enabled);
        assert!(by_value(&es, "vacio").enabled);
        assert!(by_value(&es, "dword").enabled);
    }

    #[test]
    fn run_ida_y_vuelta_conserva_el_resto_del_valor() {
        let m = m();
        m.reg.put(LM, RUN_WOW, RegValue::sz("Viejo", r"C:\Program Files (x86)\Viejo\v.exe"));
        let original = [0x06, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0x99, 0x98];
        m.reg.put(LM, APPROVED_WOW, RegValue::binary("Viejo", &original));
        let e = by_value(&entries(&m.p, &[]), "Viejo");
        assert!(e.enabled);
        set_enabled(&m.p, &e, false).unwrap();
        let off = approved_data(&m, LM, APPROVED_WOW, "Viejo");
        assert_eq!((off.len(), off[0], off[1..4].to_vec(), off[12..].to_vec()), (14, 0x07, vec![0, 0, 0], vec![0x99, 0x98]));
        assert!(off[4..12].iter().any(|b| *b != 0));
        assert!(!by_value(&entries(&m.p, &[]), "Viejo").enabled);
        set_enabled(&m.p, &e, true).unwrap();
        let on = approved_data(&m, LM, APPROVED_WOW, "Viejo");
        assert_eq!(on, [0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x99, 0x98]);
        assert!(by_value(&entries(&m.p, &[]), "Viejo").enabled);
    }

    #[test]
    fn ida_y_vuelta_en_run_carpeta_y_store() {
        let m = m();
        let d = &m.p.dirs;
        m.reg.put(CU, RUN_CU, RegValue::sz("Usuario", r"C:\a\u.exe"));
        m.reg.put(LM, RUN_LM, RegValue::sz("Todos", r"C:\a\t.exe"));
        m.reg.put(LM, RUN_WOW, RegValue::sz("Antiguo", r"C:\a\w.exe"));
        m.fs.add_file(&format!(r"{}\Startup\mio.lnk", d.start_menu), 10, T);
        m.fs.add_file(&format!(r"{}\Startup\comun.bat", d.common_start_menu), 10, T);
        let store = format!(r"{STORE_BASE}\Fam_abc\Arranque");
        m.reg.put(CU, &store, RegValue::dword("State", 2));
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 6);
        for e in &es {
            assert!(e.enabled, "{}", e.id);
            set_enabled(&m.p, e, false).unwrap();
            assert!(!get(&entries(&m.p, &[]), &e.id).enabled, "{}", e.id);
            set_enabled(&m.p, e, false).unwrap();
            set_enabled(&m.p, e, true).unwrap();
            assert!(get(&entries(&m.p, &[]), &e.id).enabled, "{}", e.id);
        }
        // Cada interruptor en su sitio.
        assert!(m.reg.value(CU, APPROVED_CU, "Usuario").is_some());
        assert!(m.reg.value(LM, APPROVED_LM, "Todos").is_some());
        assert!(m.reg.value(LM, APPROVED_WOW, "Antiguo").is_some());
        assert!(m.reg.value(CU, FOLDER_APPROVED_CU, "mio.lnk").is_some());
        assert!(m.reg.value(LM, FOLDER_APPROVED_LM, "comun.bat").is_some());
        assert_eq!(m.reg.value(CU, &store, "State").unwrap().as_u32(), Some(2));
        // Desactivar una app de la Store pone 1 y respeta lo que ya estuviera desactivado (0).
        let e = get(&es, "store:fam_abc\\arranque");
        set_enabled(&m.p, &e, false).unwrap();
        assert_eq!(m.reg.value(CU, &store, "State").unwrap().as_u32(), Some(1));
        m.reg.put(CU, &store, RegValue::dword("State", 0));
        set_enabled(&m.p, &e, false).unwrap();
        assert_eq!(m.reg.value(CU, &store, "State").unwrap().as_u32(), Some(0));
    }

    #[test]
    fn ida_y_vuelta_de_una_tarea() {
        let p = crate::demo::demo_platform();
        let id = r"task:\logi options+ agent";
        let e = get(&entries(&p, &[]), id);
        assert!(e.enabled);
        set_enabled(&p, &e, false).unwrap();
        assert!(!get(&entries(&p, &[]), id).enabled);
        let xml = p.fs.read_file(r"C:\Windows\System32\Tasks\Logi Options+ Agent", 1 << 20).unwrap();
        let text = String::from_utf16_lossy(&xml[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
        assert!(text.contains("<Settings><Enabled>false</Enabled></Settings>"));
        assert!(text.contains("<LogonTrigger><Enabled>true</Enabled></LogonTrigger>"));
        set_enabled(&p, &e, true).unwrap();
        assert!(get(&entries(&p, &[]), id).enabled);
        // Una tarea que no existe y una de Microsoft no se tocan.
        let falsa = StartupEntry { source: StartupSource::Task { name: r"\No existe".into() }, ..e.clone() };
        assert_eq!(set_enabled(&p, &falsa, false).unwrap_err().kind(), io::ErrorKind::NotFound);
        let ms = StartupEntry { source: StartupSource::Task { name: r"\Microsoft\Windows\Defrag\ScheduledDefrag".into() }, ..e };
        assert_eq!(set_enabled(&p, &ms, false).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(p.fs.exists(r"C:\Windows\System32\Tasks\Microsoft\Windows\Defrag\ScheduledDefrag"));
    }

    #[test]
    fn un_fallo_al_escribir_se_devuelve() {
        let m = m();
        m.reg.put(CU, RUN_CU, RegValue::sz("A", r"C:\a\x.exe"));
        m.reg.put(CU, &format!(r"{STORE_BASE}\F_1\T"), RegValue::dword("State", 2));
        m.fs.add_file(&format!(r"{}\Startup\a.lnk", m.p.dirs.start_menu), 1, T);
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 3);
        for silent in [false, true] {
            let p = platform(Arc::new(Broken { inner: m.reg.clone(), silent }), m.fs.clone());
            for e in &es {
                let err = set_enabled(&p, e, false).unwrap_err();
                assert_eq!(err.kind() == io::ErrorKind::PermissionDenied, !silent, "{} {err}", e.id);
                assert!(entries(&p, &[]).iter().all(|x| x.enabled), "no debe haber cambiado nada");
            }
        }
        // NullSystem no sabe cambiar tareas.
        let tarea = StartupEntry { source: StartupSource::Task { name: r"\X".into() }, ..es[0].clone() };
        assert!(set_enabled(&m.p, &tarea, false).is_err());
    }

    #[test]
    fn lo_que_no_se_puede_cambiar_no_se_toca() {
        let m = m();
        let base = format!(r"{STORE_BASE}\F_1\T");
        for (state, kind) in [(3, io::ErrorKind::PermissionDenied), (4, io::ErrorKind::PermissionDenied), (9, io::ErrorKind::InvalidInput)] {
            m.reg.put(CU, &base, RegValue::dword("State", state));
            let e = StartupEntry { id: "x".into(), name: "x".into(), publisher: None, command: String::new(), exe: None, program: None, enabled: true, missing: false, keep: false, source: StartupSource::Store { key: base.clone() } };
            let err = set_enabled(&m.p, &e, state == 3).unwrap_err();
            assert_eq!(err.kind(), if state == 9 { io::ErrorKind::InvalidInput } else { kind }, "State {state}");
            assert_eq!(m.reg.value(CU, &base, "State").unwrap().as_u32(), Some(state));
        }
        // Estados 3 y 4 se enseñan, 9 no.
        let es = entries(&m.p, &[]);
        assert!(es.is_empty());
        m.reg.put(CU, &base, RegValue::dword("State", 4));
        assert!(entries(&m.p, &[])[0].enabled);
        m.reg.put(CU, &base, RegValue::dword("State", 3));
        assert!(!entries(&m.p, &[])[0].enabled);
        // Claves inventadas: ni Run, ni Store, ni carpeta fuera de Inicio.
        let src = [
            StartupSource::Run { hive: CU, key: RUN_CU.into(), value: "No".into(), approved: r"Software\Otra".into() },
            StartupSource::Run { hive: CU, key: RUN_CU.into(), value: "No existe".into(), approved: APPROVED_CU.into() },
            StartupSource::Store { key: r"Software\Classes\Algo".into() },
            StartupSource::Store { key: format!(r"{STORE_BASE}\F\..\T") },
            StartupSource::Folder { file: r"..\x.lnk".into(), common: false },
            StartupSource::Folder { file: "no.lnk".into(), common: true },
            StartupSource::Service { name: "Spooler".into() },
        ];
        for source in src {
            let e = StartupEntry { id: "x".into(), name: "x".into(), publisher: None, command: String::new(), exe: None, program: None, enabled: true, missing: false, keep: false, source };
            assert!(set_enabled(&m.p, &e, false).is_err(), "{:?}", e.source);
        }
        assert!(!m.reg.key_exists(CU, APPROVED_CU));
        assert!(!m.reg.key_exists(LM, FOLDER_APPROVED_LM));
    }

    #[test]
    fn missing_solo_si_windows_dice_que_no_existe() {
        let m = m();
        m.fs.add_file(r"C:\Hay\esta.exe", 1, T);
        for (v, cmd) in [
            ("falta", r#""C:\Ya\no\esta.exe" -x"#),
            ("hay", r"C:\Hay\esta.exe /s"),
            ("sin_ruta", "no_existe.exe"),
            ("variable", r"%NOEXISTE%\a.exe"),
            ("red", r"\\servidor\recurso\a.exe"),
            ("relativa", r"carpeta\a.exe"),
        ] {
            m.reg.put(CU, RUN_CU, RegValue::sz(v, cmd));
        }
        let es = entries(&m.p, &[]);
        let miss: Vec<(&str, bool)> = ["falta", "hay", "sin_ruta", "variable", "red", "relativa"].iter().map(|v| (*v, by_value(&es, v).missing)).collect();
        assert_eq!(miss, [("falta", true), ("hay", false), ("sin_ruta", false), ("variable", false), ("red", false), ("relativa", false)]);
        // Si el sistema no sabe, `false`.
        let p = platform(m.reg.clone(), Arc::new(Opaque(m.fs.clone())));
        assert!(entries(&p, &[]).iter().all(|e| !e.missing));
    }

    #[test]
    fn keep_por_carpeta_y_por_empresa() {
        let m = m();
        let p = &m.p;
        for exe in [r"C:\Windows\System32\RtkAudUService64.exe", r"c:\windows\x.exe", r"C:\Program Files\Windows Defender\MpCmdRun.exe", r"C:\ProgramData\Microsoft\Windows Defender\Platform\1\MsMpEng.exe"] {
            assert!(is_keep(p, Some(exe), None), "{exe}");
        }
        for exe in [r"C:\Windowsx\a.exe", r"C:\Program Files\Windows Defender Falso\a.exe", r"C:\Program Files\Spotify\a.exe"] {
            assert!(!is_keep(p, Some(exe), Some("Spotify AB")), "{exe}");
        }
        for c in [
            "Microsoft Defender", "AVAST Software s.r.o.", "AVG Technologies", "Avira Operations GmbH", "BitDefender SRL", "ESET, spol. s r.o.", "F-Secure Corporation", "WithSecure",
            "Kaspersky Lab", "Malwarebytes", "McAfee, LLC", "NortonLifeLock Inc. / Norton", "Symantec Corporation", "Gen Digital Inc.", "Panda Security", "Sophos Ltd", "Trend Micro Inc.",
            "Webroot", "Realtek Semiconductor Corp.", "NVIDIA Corporation", "Advanced Micro Devices, Inc.", "AMD", "Intel(R) Corporation", "Synaptics Incorporated", "ELAN Microelectronics",
            "Conexant Systems", "Dolby Laboratories", "Qualcomm Atheros", "Waves Audio Ltd.",
        ] {
            assert!(is_keep(p, None, Some(c)), "{c}");
        }
        for c in ["Intelligent Systems", "Pandora Media", "Microsoft Corporation", "Spotify AB", "Hamdan Co", "Wavesome", ""] {
            assert!(!is_keep(p, None, Some(c)), "{c}");
        }
        assert!(!is_keep(p, None, None));
    }

    #[test]
    fn interpretes_no_dan_nombre() {
        for e in [r"C:\Windows\System32\rundll32.exe", "RunDll32.EXE", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "cmd", "wscript.exe"] {
            assert!(is_interpreter(e), "{e}");
        }
        for e in [r"C:\a\cmdx.exe", r"C:\cmd\a.exe", "rundll32.dll"] {
            assert!(!is_interpreter(e), "{e}");
        }
    }

    #[test]
    fn programa_mas_hondo_cuando_una_carpeta_esta_dentro_de_otra() {
        let m = m();
        let progs = [prog("a", "Suite", r"C:\Program Files\Suite"), prog("b", "Suite Pro", r"C:\Program Files\Suite\Pro"), prog("c", "Otro", r"C:\Program Files\Otro")];
        for (v, exe) in [("pro", r"C:\Program Files\Suite\Pro\bin\p.exe"), ("suite", r"C:\Program Files\Suite\s.exe"), ("otro", r"C:\Program Files\Otro\o.exe"), ("ninguno", r"C:\Program Files\Otro2\o.exe"), ("dentro", r"C:\Program Files\Suite\extra\x.exe"), ("mayus", r"c:\PROGRAM FILES\suite\PRO\p.EXE")] {
            m.reg.put(CU, RUN_CU, RegValue::sz(v, exe));
        }
        let es = entries(&m.p, &progs);
        let prog_of = |v: &str| by_value(&es, v).program;
        assert_eq!(prog_of("pro").as_deref(), Some("b"));
        assert_eq!(prog_of("mayus").as_deref(), Some("b"));
        // La carpeta de Suite tiene dentro la de Suite Pro: solo es suyo lo que está justo en ella.
        assert_eq!(prog_of("suite").as_deref(), Some("a"));
        assert_eq!(prog_of("dentro"), None);
        assert_eq!(prog_of("otro").as_deref(), Some("c"));
        assert_eq!(prog_of("ninguno"), None);
        let e = by_value(&es, "otro");
        assert_eq!((e.name.as_str(), e.publisher.as_deref()), ("Otro", Some("Otro Inc")));
    }

    #[test]
    fn app_de_la_store_por_familia() {
        let m = m();
        let mut store = prog("store:X", "Mi app", "");
        store.install_location = None;
        store.source = crate::model::ProgramSource::Store;
        store.store = Some(crate::model::StoreInfo { full_name: "X_1_x64__abc".into(), family_name: "Mi.App_abc".into() });
        m.reg.put(CU, &format!(r"{STORE_BASE}\mi.app_ABC\Inicio"), RegValue::dword("State", 2));
        m.reg.put(CU, &format!(r"{STORE_BASE}\Otra.App_abc\Inicio"), RegValue::dword("State", 1));
        m.reg.put(CU, &format!(r"{STORE_BASE}\Sin.Estado_abc\Inicio"), RegValue::sz("Nombre", "x"));
        let es = entries(&m.p, &[store]);
        assert_eq!(es.len(), 2);
        let e = get(&es, r"store:mi.app_abc\inicio");
        assert_eq!((e.name.as_str(), e.program.as_deref(), e.enabled, e.exe.clone()), ("Mi app", Some("store:X"), true, None));
        let o = get(&es, r"store:otra.app_abc\inicio");
        assert_eq!((o.name.as_str(), o.program.clone(), o.enabled), ("Otra.App", None, false));
    }

    #[test]
    fn ids_estables_y_sin_repetir() {
        let m = m();
        let d = &m.p.dirs;
        // Mismo nombre en tres sitios distintos y mismo archivo en las dos carpetas Inicio.
        for (h, k) in [(CU, RUN_CU), (LM, RUN_LM), (LM, RUN_WOW)] {
            m.reg.put(h, k, RegValue::sz("Igual", r"C:\a\x.exe"));
            m.reg.put(h, k, RegValue::sz("Otro", r"C:\a\y.exe"));
        }
        m.fs.add_file(&format!(r"{}\Startup\Igual.lnk", d.start_menu), 1, T);
        m.fs.add_file(&format!(r"{}\Startup\Igual.lnk", d.common_start_menu), 1, T);
        m.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Igual", tasks::build_task_xml(r"C:\a\x.exe", "", true), T);
        m.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Carpeta\Igual", tasks::build_task_xml(r"C:\a\x.exe", "", true), T);
        m.reg.put(CU, &format!(r"{STORE_BASE}\Igual_1\Igual"), RegValue::dword("State", 2));
        m.reg.put(LM, r"SYSTEM\CurrentControlSet\Services\Igual", RegValue::dword("Start", 2));
        m.reg.put(LM, r"SYSTEM\CurrentControlSet\Services\Igual", RegValue::dword("Type", 16));
        m.reg.put(LM, r"SYSTEM\CurrentControlSet\Services\Igual", RegValue::sz("ImagePath", r"C:\a\s.exe"));
        let a = entries(&m.p, &[]);
        let b = entries(&m.p, &[]);
        assert_eq!(a, b);
        let ids: HashSet<&str> = a.iter().map(|e| e.id.as_str()).collect();
        assert_eq!((a.len(), ids.len()), (12, 12));
        assert!(a.iter().all(|e| e.id == e.id.to_lowercase()));
        // Un cambio de mayúsculas del nombre no cambia el id.
        m.reg.delete_value(CU, RUN_CU, "Igual").unwrap();
        m.reg.put(CU, RUN_CU, RegValue::sz("IGUAL", r"C:\a\x.exe"));
        let c = entries(&m.p, &[]);
        assert!(c.iter().any(|e| e.id == get(&a, &format!("run:hkcu:{}:igual", RUN_CU.to_lowercase())).id));
    }

    #[test]
    fn nombres_no_latinos_en_ida_y_vuelta() {
        let m = m();
        for n in ["Привет мир", "日本語のアプリ", "Ñandú ☃", "ΑΒΓ"] {
            m.reg.put(CU, RUN_CU, RegValue::sz(n, r"C:\a\x.exe"));
            m.fs.add_file(&format!(r"{}\Startup\{n}.lnk", m.p.dirs.start_menu), 1, T);
        }
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 8);
        for e in &es {
            set_enabled(&m.p, e, false).unwrap();
        }
        assert!(entries(&m.p, &[]).iter().all(|e| !e.enabled));
        for e in &es {
            set_enabled(&m.p, e, true).unwrap();
        }
        assert!(entries(&m.p, &[]).iter().all(|e| e.enabled));
    }

    #[test]
    fn orden_por_nombre_sin_mayusculas() {
        let m = m();
        for n in ["zeta", "Alfa", "beta", "Árbol"] {
            m.reg.put(CU, RUN_CU, RegValue::sz(n, r"C:\a\x.exe"));
        }
        let names: Vec<String> = entries(&m.p, &[]).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Alfa", "beta", "zeta", "Árbol"]);
    }

    #[test]
    fn no_se_listan_runonce_vacios_ni_desktop_ini() {
        let m = m();
        let d = &m.p.dirs;
        m.reg.put(CU, r"Software\Microsoft\Windows\CurrentVersion\RunOnce", RegValue::sz("Una vez", r"C:\a\x.exe"));
        m.reg.put(LM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce", RegValue::sz("Una vez", r"C:\a\x.exe"));
        m.reg.put(CU, RUN_CU, RegValue::sz("", r"C:\a\x.exe"));
        m.reg.put(CU, RUN_CU, RegValue::sz("Vacio", ""));
        m.reg.put(CU, RUN_CU, RegValue::sz("Espacios", "   "));
        m.reg.put(CU, RUN_CU, RegValue::dword("Numero", 7));
        m.reg.put(CU, RUN_CU, RegValue::binary("Binario", &[1, 2]));
        m.reg.put(CU, RUN_CU, RegValue::multi_sz("Multi", &[r"C:\a\x.exe", r"C:\a\y.exe"]));
        m.reg.put(CU, RUN_CU, RegValue::expand_sz("Bueno", r"%ProgramFiles%\a\x.exe"));
        m.fs.add_file(&format!(r"{}\Startup\desktop.ini", d.start_menu), 1, T);
        m.fs.add_file(&format!(r"{}\Startup\DESKTOP.INI", d.common_start_menu), 1, T);
        m.fs.add_dir(&format!(r"{}\Startup\Subcarpeta", d.start_menu), T);
        m.fs.add_link(&format!(r"{}\Startup\enlace.lnk", d.start_menu), T);
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 1);
        assert_eq!(es[0].exe.as_deref(), Some(r"C:\Program Files\a\x.exe"));
        assert_eq!(es[0].command, r"%ProgramFiles%\a\x.exe");
    }

    #[test]
    fn accesos_directos_y_archivos_de_la_carpeta_inicio() {
        let m = m();
        let d = &m.p.dirs;
        let start = format!(r"{}\Startup", d.start_menu);
        m.fs.add_file_bytes(&format!(r"{start}\Bueno.lnk"), crate::lnk::build(r"C:\Hay\app.exe", Some(r"C:\Hay"), Some("--min"), None), T);
        m.fs.add_file_bytes(&format!(r"{start}\Roto.lnk"), vec![1, 2, 3, 4, 5], T);
        m.fs.add_file_bytes(&format!(r"{start}\Vacio.lnk"), vec![], T);
        m.fs.add_file(&format!(r"{start}\script.cmd"), 5, T);
        m.fs.add_file(r"C:\Hay\app.exe", 5, T);
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 4);
        let b = get(&es, "folder:user:bueno.lnk");
        assert_eq!((b.exe.as_deref(), b.command.as_str(), b.missing, b.name.as_str()), (Some(r"C:\Hay\app.exe"), r#""C:\Hay\app.exe" --min"#, false, "Bueno"));
        for id in ["folder:user:roto.lnk", "folder:user:vacio.lnk"] {
            let e = get(&es, id);
            assert_eq!((e.exe, e.missing), (None, false));
        }
        let s = get(&es, "folder:user:script.cmd");
        assert_eq!(s.exe.as_deref(), Some(format!(r"{start}\script.cmd").as_str()));
        // El destino desaparece: se nota.
        m.fs.remove_file(r"C:\Hay\app.exe").unwrap();
        assert!(get(&entries(&m.p, &[]), "folder:user:bueno.lnk").missing);
    }

    #[test]
    fn tareas_solo_al_iniciar_y_fuera_de_microsoft() {
        let m = m();
        let t = |name: &str, logon: bool| m.fs.add_file_bytes(&format!(r"C:\Windows\System32\Tasks{name}"), tasks::build_task_xml(r"C:\a\x.exe", "-z", logon), T);
        t(r"\Al inicio", true);
        t(r"\Calendario", false);
        t(r"\Microsoft\Windows\Cosa", true);
        let off = "<Task><Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers><Settings><Enabled>false</Enabled></Settings><Actions><Exec><Command>C:\\a\\off.exe</Command></Exec></Actions></Task>";
        m.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Apagada", off.as_bytes().to_vec(), T);
        let es = entries(&m.p, &[]);
        assert_eq!(es.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [r"task:\al inicio", r"task:\apagada"]);
        assert!(es[0].enabled && !es[1].enabled);
        assert_eq!((es[0].command.as_str(), es[0].exe.as_deref(), es[0].missing), (r"C:\a\x.exe", Some(r"C:\a\x.exe"), true));
    }

    #[test]
    fn servicios_automaticos_de_terceros() {
        let m = m();
        let svc = |name: &str, start: u32, ty: u32, image: &str| {
            let k = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
            m.reg.put(LM, &k, RegValue::dword("Start", start));
            m.reg.put(LM, &k, RegValue::dword("Type", ty));
            m.reg.put(LM, &k, RegValue::expand_sz("ImagePath", image));
        };
        svc("Bueno", 2, 0x10, r#""C:\Program Files\Bueno\b.exe" -s"#);
        svc("Compartido", 2, 0x20, r"C:\Program Files\Bueno\c.exe");
        svc("Manual", 3, 0x10, r"C:\Program Files\Bueno\m.exe");
        svc("Controlador", 2, 1, r"\SystemRoot\System32\drivers\x.sys");
        svc("DeWindows", 2, 0x20, r"%SystemRoot%\System32\svchost.exe -k netsvcs");
        svc("EnWindows", 2, 0x10, r"C:\Windows\Temp\a.exe");
        svc("SinRuta", 2, 0x10, "svchost.exe");
        svc("Vacio", 2, 0x10, "");
        m.reg.put(LM, r"SYSTEM\CurrentControlSet\Services\SinImagen", RegValue::dword("Start", 2));
        let es = entries(&m.p, &[]);
        let ids: Vec<&str> = es.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["service:bueno", "service:compartido"]);
        assert!(es.iter().all(|e| e.enabled && !e.keep && matches!(e.source, StartupSource::Service { .. })));
        assert_eq!(es[0].command, r#""C:\Program Files\Bueno\b.exe" -s"#);
        assert_eq!(set_enabled(&m.p, &es[0], false).unwrap_err().kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn datos_rotos_no_hacen_panico() {
        let m = m();
        let raros = [
            "\"", "\"\"", "\"C:\\sin cerrar", "C:", "C:\\", "\\", ".", "..\\..\\x.exe", "ñandú ☃ 日本語.exe /s", "\u{0}", "a\u{0}b", " \t ", "%", "%%", "%a", "C:\\a b c d e f g.exe -x \"y z\"",
            "😀😀😀", "\\\\?\\C:\\a\\x.exe", "\\\\?\\", "C:\\a\\..\\..\\..\\x.exe", "x.exe.exe.exe",
        ];
        for (i, v) in raros.iter().enumerate() {
            m.reg.put(CU, RUN_CU, RegValue::sz(&format!("r{i}"), v));
            m.reg.put(CU, APPROVED_CU, RegValue::binary(&format!("r{i}"), &[7]));
        }
        m.reg.put(CU, RUN_CU, RegValue::sz("ñandú ☃", "x"));
        m.fs.add_file_bytes(&format!(r"{}\Startup\☃ 😀.lnk", m.p.dirs.start_menu), vec![0x4C, 0, 0, 0, 1, 20, 2], T);
        let es = entries(&m.p, &[prog("p", "", ""), prog("q", "\u{0}", r"C:\"), prog("r", "x", "%no%")]);
        assert!(!es.is_empty());
        for e in &es {
            let _ = set_enabled(&m.p, e, true);
            let _ = set_enabled(&m.p, e, false);
        }
    }

    #[test]
    fn la_demo_entera() {
        let p = crate::demo::demo_platform();
        let e = crate::engine::Engine::new(p.clone());
        let mut programs = e.programs();
        programs.extend(e.store_programs());
        let es = entries(&p, &programs);
        let line = |e: &StartupEntry| {
            let flags = [(e.enabled, "activada"), (!e.enabled, "desactivada"), (e.missing, "falta"), (e.keep, "mejor dejarlo")];
            let flags: Vec<&str> = flags.iter().filter(|f| f.0).map(|f| f.1).collect();
            let src = match &e.source {
                StartupSource::Run { hive, approved, .. } => format!("run {} {}", hive.short(), approved.rsplit('\\').next().unwrap_or("")),
                StartupSource::Folder { common, .. } => format!("carpeta {}", if *common { "todos" } else { "usuario" }),
                StartupSource::Task { .. } => "tarea".into(),
                StartupSource::Store { .. } => "store".into(),
                StartupSource::Service { .. } => "servicio".into(),
            };
            format!("{} | {} | {} | {} | {}", e.name, e.publisher.as_deref().unwrap_or("-"), src, e.program.as_deref().unwrap_or("-"), flags.join(","))
        };
        let got: Vec<String> = es.iter().map(line).collect();
        let want = [
            "Adobe Acrobat Update Service | Adobe Inc. | servicio | - | activada",
            "Discord | Discord Inc. | run HKCU Run | reg:HKCU:Discord | activada",
            "Everything | voidtools | carpeta usuario | - | desactivada",
            "Logi Options+ Agent | Logitech | tarea | - | activada",
            "Microsoft OneDrive | Microsoft Corporation | run HKCU Run | - | activada",
            "Nimbus Backup Service | - | servicio | - | activada,falta",
            "NVIDIA Container | NVIDIA Corporation | servicio | - | activada,mejor dejarlo",
            "PixelForge Tray | - | run HKCU Run | - | activada,falta",
            "QuickNotes Updater | - | run HKCU Run | - | activada,falta",
            "Realtek HD Audio Universal Service | Realtek Semiconductor | run HKLM Run | - | activada,mejor dejarlo",
            "SearchBoost Update Service | SearchBoost Ltd. | run HKLM Run | - | activada",
            "Spotify | Spotify AB | run HKCU Run | reg:HKCU:Spotify | activada",
            "Steam Client Bootstrapper | Valve Corporation | run HKCU Run | reg:HKLM32:Steam | desactivada",
            "Windows Security notification icon | Microsoft Corporation | run HKLM Run | - | activada,mejor dejarlo",
            "Xbox | Microsoft Corporation | store | store:Microsoft.GamingApp_2407.1001.14.0_x64__8wekyb3d8bbwe | activada",
        ];
        assert_eq!(got, want, "{got:#?}");
    }

    #[test]
    fn la_orden_se_parte_por_archivos_y_no_por_carpetas() {
        let m = m();
        m.fs.add_file(r"C:\Program Files\Microsoft Office\root\o.exe", 1, T);
        m.fs.add_file(r"C:\Program Files\Foo\foo.exe", 1, T);
        m.fs.add_dir(r"C:\Program Files\Microsoft", T);
        for (v, cmd) in [
            ("office", r"C:\Program Files\Microsoft Office\root\o.exe /x"),
            ("sin_ext", r"C:\Program Files\Foo\foo --min"),
            ("sin_ext_falta", r"C:\Program Files\Nada\nada --min"),
            ("argumento_exe", r"C:\Program Files\Foo\falta.exe otro.exe"),
        ] {
            m.reg.put(CU, RUN_CU, RegValue::sz(v, cmd));
        }
        let es = entries(&m.p, &[]);
        let got: Vec<(Option<String>, bool)> = ["office", "sin_ext", "sin_ext_falta", "argumento_exe"].iter().map(|v| (by_value(&es, v).exe, by_value(&es, v).missing)).collect();
        let want = [
            (r"C:\Program Files\Microsoft Office\root\o.exe", false),
            (r"C:\Program Files\Foo\foo.exe", false),
            (r"C:\Program", true),
            (r"C:\Program Files\Foo\falta.exe", true),
        ];
        assert_eq!(got, want.map(|(e, missing)| (Some(e.to_string()), missing)));
    }

    #[test]
    fn el_mismo_programa_en_hkcu_y_hklm_se_cambia_por_separado() {
        let m = m();
        m.reg.put(CU, RUN_CU, RegValue::sz("Igual", r"C:\a\x.exe"));
        m.reg.put(LM, RUN_LM, RegValue::sz("Igual", r"C:\a\x.exe"));
        let es = entries(&m.p, &[]);
        assert_eq!(es.len(), 2);
        let (cu, lm) = (es.iter().find(|e| e.id.contains(":hkcu:")).unwrap().clone(), es.iter().find(|e| e.id.contains(":hklm:")).unwrap().clone());
        set_enabled(&m.p, &lm, false).unwrap();
        let es = entries(&m.p, &[]);
        assert_eq!((get(&es, &cu.id).enabled, get(&es, &lm.id).enabled), (true, false));
        set_enabled(&m.p, &cu, false).unwrap();
        set_enabled(&m.p, &lm, true).unwrap();
        let es = entries(&m.p, &[]);
        assert_eq!((get(&es, &cu.id).enabled, get(&es, &lm.id).enabled), (false, true));
        assert!(m.reg.value(LM, APPROVED_WOW, "Igual").is_none());
    }

    #[test]
    fn nombres_de_tarea_raros_se_rechazan_sin_tocar_nada() {
        let p = crate::demo::demo_platform();
        let e = get(&entries(&p, &[]), r"task:\logi options+ agent");
        let antes = p.fs.read_file(r"C:\Windows\System32\Tasks\Logi Options+ Agent", 1 << 20);
        for name in [r"\\Microsoft\Windows\X", r"\Microsoft", r"\MICROSOFT\x", r"\Microsoft .\x", r"\Microsoft...\x", r"\a\..\Logi Options+ Agent", r"\.\x", r"\a\\b", r"\a\", r"Logi Options+ Agent", "", r"\", "/Microsoft/x", r"\c:\x"] {
            let falsa = StartupEntry { source: StartupSource::Task { name: name.into() }, ..e.clone() };
            assert_eq!(set_enabled(&p, &falsa, false).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name:?}");
        }
        assert_eq!(p.fs.read_file(r"C:\Windows\System32\Tasks\Logi Options+ Agent", 1 << 20), antes);
    }

    #[test]
    fn solo_se_lee_la_descripcion_de_archivos_locales() {
        let p = crate::demo::demo_platform();
        for (v, cmd) in [("red", r"\\servidor\recurso\Spotify.exe"), ("suelto", "Spotify.exe"), ("local", r"C:\Users\Ana\AppData\Roaming\Spotify\Spotify.exe")] {
            p.reg.set_value(CU, RUN_CU, &RegValue::sz(v, cmd)).unwrap();
        }
        let es = entries(&p, &[]);
        assert_eq!((by_value(&es, "red").name.as_str(), by_value(&es, "suelto").name.as_str()), ("red", "suelto"));
    }

    #[test]
    fn cuatrocientos_programas_y_trescientas_entradas() {
        let m = m();
        let progs: Vec<Program> = (0..400).map(|i| prog(&format!("p{i}"), &format!("Programa{i}"), &format!(r"C:\Program Files\Casa{i}\Programa{i}"))).collect();
        for i in 0..300 {
            m.reg.put(CU, RUN_CU, RegValue::sz(&format!("e{i}"), &format!(r#""C:\Program Files\Casa{i}\Programa{i}\bin\a.exe" -x"#)));
        }
        let es = entries(&m.p, &progs);
        assert_eq!(es.len(), 300);
        for e in &es {
            let StartupSource::Run { value, .. } = &e.source else { unreachable!() };
            let i = &value[1..];
            assert_eq!(e.program.as_deref(), Some(format!("p{i}").as_str()), "{value}");
        }
    }
}
