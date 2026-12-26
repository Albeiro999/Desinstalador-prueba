//! Archivos temporales: una lista cerrada de sitios que Windows y los programas vuelven a
//! crear solos. Se borran para siempre, sin cuarentena.
//!
//! Dos reglas mandan sobre todo lo demás: lo que `clean` recibe no se cree (los sitios y las
//! reglas se calculan otra vez desde cero) y, ante la duda, no se toca.

use std::collections::HashSet;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};

use crate::model::Hive;
use crate::platform::{FileSystem, FsEntry, Platform, RegValue};
use crate::{personal, safety, scan, startup, tasks, winpath};

const DAY: Duration = Duration::from_secs(86_400);
/// Entradas que se miran dentro de un elemento de Temp buscando documentos.
const MAX_DOCS: usize = 100_000;
/// Entradas que se aceptan al borrar: hay que listar todos los archivos para preguntar si están en uso.
const MAX_CLEAN: usize = 2_000_000;
const MAX_SETUP: usize = 20_000;
const MAX_DEPTH: usize = 64;

const DOC_EXTS: &[&str] = &[
    "doc", "docx", "docm", "xls", "xlsx", "xlsm", "ppt", "pptx", "pptm", "odt", "ods", "odp", "rtf", "pdf", "psd", "ai", "dwg", "dxf", "sv$", "asd", "wbk",
    "xar", "one", "pst", "ost", "kdbx",
];
const DUMPS: &[&str] = &["dmp", "mdmp"];
const DMP: &[&str] = &["dmp"];

/// Cachés de cada perfil de un navegador Chromium y las que cuelgan de `User Data`.
const PROFILE_CACHES: &[&str] = &["Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache"];
const ROOT_CACHES: &[&str] = &["ShaderCache", "GrShaderCache", "GraphiteDawnCache"];
const FIREFOX_CACHES: &[&str] = &["cache2", "startupCache", "jumpListCache"];

/// (navegador, ejecutable).
const BROWSERS: &[(&str, &str)] =
    &[("Chrome", "chrome.exe"), ("Edge", "msedge.exe"), ("Brave", "brave.exe"), ("Vivaldi", "vivaldi.exe"), ("Opera", "opera.exe"), ("Firefox", "firefox.exe")];
/// (navegador, sus datos dentro de `AppData\Local`).
const CHROMIUM: &[(&str, &str)] = &[
    ("Chrome", r"Google\Chrome\User Data"),
    ("Edge", r"Microsoft\Edge\User Data"),
    ("Brave", r"BraveSoftware\Brave-Browser\User Data"),
    ("Vivaldi", r"Vivaldi\User Data"),
    ("Opera", r"Opera Software\Opera Stable"),
];

/// Un programa de la lista cerrada: sus cachés (dentro de `Roaming` o de `Local`) y sus ejecutables.
struct App {
    name: &'static str,
    local: bool,
    dirs: &'static [&'static str],
    exes: &'static [&'static str],
}

const APPS: &[App] = &[
    App { name: "Discord", local: false, dirs: &[r"discord\Cache", r"discord\Code Cache", r"discord\GPUCache"], exes: &["discord.exe"] },
    App { name: "Slack", local: false, dirs: &[r"Slack\Cache", r"Slack\Code Cache", r"Slack\GPUCache"], exes: &["slack.exe"] },
    App { name: "Teams", local: false, dirs: &[r"Microsoft\Teams\Cache", r"Microsoft\Teams\Code Cache", r"Microsoft\Teams\GPUCache"], exes: &["teams.exe"] },
    App {
        name: "VS Code",
        local: false,
        dirs: &[r"Code\Cache", r"Code\Code Cache", r"Code\GPUCache", r"Code\CachedData", r"Code\CachedExtensionVSIXs"],
        exes: &["code.exe"],
    },
    App { name: "Steam", local: true, dirs: &[r"Steam\htmlcache"], exes: &["steam.exe", "steamwebhelper.exe"] },
    App { name: "npm", local: true, dirs: &["npm-cache"], exes: &["node.exe", "npm.exe"] },
    App { name: "pip", local: true, dirs: &[r"pip\Cache"], exes: &["pip.exe", "python.exe", "pythonw.exe"] },
];

/// Dentro de `Local` (con `NVIDIA\PerDriverVersion\DXCache` aparte, que cuelga de `LocalLow`).
const GPU_CACHES: &[&str] = &["D3DSCache", r"NVIDIA\DXCache", r"NVIDIA\GLCache", r"AMD\DxCache", r"AMD\DxcCache", r"AMD\GLCache", r"AMD\VkCache"];

const SESSION_MANAGER: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
const RUN_ONCE: [(Hive, &str); 3] = [
    (Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
    (Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce"),
    (Hive::LocalMachine, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"),
];

const KINDS: [JunkKind; 9] = [
    JunkKind::UserTemp,
    JunkKind::WindowsTemp,
    JunkKind::TempDocuments,
    JunkKind::CrashReports,
    JunkKind::DriverSetups,
    JunkKind::BrowserCache,
    JunkKind::AppCache,
    JunkKind::GpuCache,
    JunkKind::RecycleBin,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JunkKind {
    /// `%TEMP%` del usuario.
    UserTemp,
    /// `Windows\Temp`.
    WindowsTemp,
    /// Documentos y cosas del usuario que han acabado en `%TEMP%`: sin marcar, y si se eligen
    /// se guardan por si acaso en vez de borrarse.
    TempDocuments,
    /// Volcados de memoria e informes de errores.
    CrashReports,
    /// Carpetas `C:\NVIDIA`, `C:\AMD`... con instaladores de controladores ya usados.
    DriverSetups,
    /// Caché de navegadores.
    BrowserCache,
    /// Caché de otros programas conocidos (Discord, Spotify, Teams...).
    AppCache,
    /// Sombreadores compilados de la tarjeta gráfica.
    GpuCache,
    /// Papelera de reciclaje.
    RecycleBin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JunkItem {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Lo más reciente que hay dentro.
    pub modified: Option<DateTime<Utc>>,
}

/// Una casilla de la pantalla «Limpieza».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JunkGroup {
    pub kind: JunkKind,
    /// Programa del grupo («Chrome»), si el tipo tiene varios.
    pub app: Option<String>,
    pub items: Vec<JunkItem>,
    pub bytes: u64,
    /// Marcado de serie.
    pub selected: bool,
    /// Programa abierto que impide limpiarlo ahora.
    pub busy: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanOutcome {
    pub freed: u64,
    pub removed: usize,
    /// En uso o sin permiso: se quedan donde estaban.
    pub skipped: usize,
    /// Bytes guardados por si acaso (lo que podía ser del usuario).
    pub kept: u64,
}

// ---------------------------------------------------------------- Sitios permitidos

/// Qué se toma de un sitio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Take {
    /// Todos sus hijos directos.
    Any,
    /// Archivos con estas extensiones.
    Ext(&'static [&'static str]),
    /// Carpetas.
    Folders,
    /// Carpetas con un instalador dentro.
    Setup,
    /// El propio sitio es el elemento y es una carpeta de caché: se vacía por dentro.
    This,
    /// El propio sitio es el elemento y es un archivo (`MEMORY.DMP`).
    File,
}

struct Site {
    dir: String,
    take: Take,
}

impl Site {
    fn holds(&self, path: &str) -> bool {
        if matches!(self.take, Take::This | Take::File) {
            return winpath::eq(&self.dir, path);
        }
        winpath::parent(path).is_some_and(|up| winpath::eq(&up, &self.dir))
    }
}

fn age(kind: JunkKind) -> Duration {
    match kind {
        JunkKind::DriverSetups => 30 * DAY,
        JunkKind::UserTemp | JunkKind::WindowsTemp | JunkKind::TempDocuments | JunkKind::CrashReports => 7 * DAY,
        _ => Duration::ZERO,
    }
}

fn absolute(path: &str) -> bool {
    let c = winpath::clean(path);
    let b = c.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

fn ext_in(name: &str, list: &[&str]) -> bool {
    winpath::extension(name).is_some_and(|e| list.contains(&e.as_str()))
}

/// Una fecha de Windows que no pueda hacer saltar a chrono.
fn utc(t: SystemTime) -> Option<DateTime<Utc>> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => DateTime::from_timestamp(i64::try_from(d.as_secs()).ok()?, d.subsec_nanos()),
        Err(e) => DateTime::from_timestamp(i64::try_from(e.duration().as_secs()).ok()?.checked_neg()?, 0),
    }
}

fn item(e: &FsEntry, size: u64, touched: SystemTime) -> JunkItem {
    JunkItem { path: e.path.clone(), is_dir: e.is_dir, size, modified: utc(touched) }
}

fn group(kind: JunkKind, app: Option<&str>, mut items: Vec<JunkItem>, selected: bool, busy: Option<String>) -> Option<JunkGroup> {
    if items.is_empty() {
        return None;
    }
    items.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    let bytes = items.iter().fold(0u64, |t, i| t.saturating_add(i.size));
    Some(JunkGroup { kind, app: app.map(String::from), items, bytes, selected, busy })
}

/// Lo que hay dentro de un elemento, sin seguir enlaces.
struct Tree {
    files: Vec<String>,
    size: u64,
    docs: bool,
    /// Se pasó de `max` entradas o de profundidad: lo medido no es todo.
    partial: bool,
}

fn tree(fs: &dyn FileSystem, root: &FsEntry, max: usize, keep: bool) -> Tree {
    let mut t = Tree { files: Vec::new(), size: 0, docs: false, partial: false };
    if !root.is_dir {
        t.size = root.size;
        t.docs = ext_in(&root.name, DOC_EXTS);
        if keep {
            t.files.push(root.path.clone());
        }
        return t;
    }
    let mut seen = 0usize;
    let mut stack = vec![(root.path.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        for e in fs.list_dir(&dir) {
            seen += 1;
            if seen > max {
                t.partial = true;
                return t;
            }
            if e.is_link {
                continue;
            }
            if e.is_dir {
                if depth >= MAX_DEPTH {
                    t.partial = true;
                    return t;
                }
                stack.push((e.path, depth + 1));
            } else {
                t.size = t.size.saturating_add(e.size);
                t.docs |= ext_in(&e.name, DOC_EXTS);
                if keep {
                    t.files.push(e.path);
                }
            }
        }
    }
    t
}

/// Añade un texto del registro o de una tarea. Con otra copia sin lo que no deja ver dónde acaba
/// una ruta (`a.bat&del x`, un salto de línea), para que `text_may_reference` la encuentre.
fn add_text(out: &mut Vec<String>, t: String) {
    let spaced = t.replace(['\r', '\n', '&', '<', '>', '^'], " ");
    if spaced != t {
        out.push(spaced);
    }
    out.push(t);
}

/// Valores de una clave. `None` si no se pudo leer; una clave que no existe no tiene valores.
fn read(p: &Platform, hive: Hive, key: &str) -> Option<Vec<RegValue>> {
    match p.reg.try_values(hive, key) {
        Ok(v) => Some(v),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// Todo lo que se mira, leído una sola vez.
struct Ctx<'a> {
    p: &'a Platform,
    now: SystemTime,
    /// Ejecutables abiertos (normalizados) y sus nombres en minúsculas.
    exes: Vec<String>,
    names: Vec<String>,
    /// Textos (normalizados) de lo que aún puede ejecutarse o renombrarse: renombrados pendientes,
    /// Run, RunOnce, tareas y servicios.
    pending: Vec<String>,
}

impl<'a> Ctx<'a> {
    /// `None` si algo de lo pendiente no se pudo leer: sin saberlo, no se propone nada.
    fn new(p: &'a Platform) -> Option<Self> {
        let lm = Hive::LocalMachine;
        let mut pending = Vec::new();
        for (hive, key) in startup::RUN_KEYS.iter().map(|k| (k.0, k.1)).chain(RUN_ONCE) {
            for s in read(p, hive, key)?.iter().filter_map(RegValue::as_string) {
                add_text(&mut pending, winpath::norm_text(&p.expand(&s)));
            }
        }
        for v in read(p, lm, SESSION_MANAGER)? {
            if v.name.eq_ignore_ascii_case("PendingFileRenameOperations") || v.name.eq_ignore_ascii_case("PendingFileRenameOperations2") {
                v.as_multi().iter().for_each(|s| add_text(&mut pending, winpath::norm_text(&p.expand(s))));
            }
        }
        let services = match p.reg.try_subkeys(lm, SERVICES) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return None,
        };
        for name in services {
            if let Some(img) = p.reg.string(lm, &format!(r"{SERVICES}\{name}"), "ImagePath") {
                add_text(&mut pending, winpath::norm_text(&scan::service_image(p, &img)));
            }
        }
        // `list_tasks` deja fuera las de Microsoft.
        for t in tasks::list_tasks(p) {
            t.commands.iter().for_each(|c| add_text(&mut pending, winpath::norm_text(c)));
        }
        let (mut exes, mut names) = (Vec::new(), Vec::new());
        for pr in p.sys.processes() {
            names.push(pr.name.to_lowercase());
            if let Some(e) = &pr.exe {
                exes.push(winpath::norm(e));
                // Un proceso lanzado con su ruta corta también está dentro de la carpeta larga.
                exes.extend(winpath::has_short_name(e).then(|| p.fs.long_path(e)).flatten().map(|l| winpath::norm(&l)));
                names.push(winpath::file_name(e).to_lowercase());
            }
        }
        Some(Self { p, now: SystemTime::now(), exes, names, pending })
    }

    /// La ruta, existente, que no es un enlace ni cuelga de uno.
    fn real(&self, path: &str) -> Option<FsEntry> {
        if !absolute(path) {
            return None;
        }
        let e = self.p.fs.stat(path)?;
        if e.is_link {
            return None;
        }
        let mut cur = winpath::clean(path);
        while let Some(up) = winpath::parent(&cur) {
            if !winpath::is_root(&up) && !self.p.fs.stat(&up).is_some_and(|x| !x.is_link) {
                return None;
            }
            cur = up;
        }
        Some(e)
    }

    /// `%TEMP%` o `Windows\Temp` si de verdad es una carpeta de temporales.
    fn temp_dir(&self, path: &str) -> Option<String> {
        let mut t = winpath::clean(path);
        if winpath::has_short_name(&t) {
            t = winpath::clean(&self.p.fs.long_path(&t)?);
            if winpath::has_short_name(&t) {
                return None;
            }
        }
        let name = winpath::file_name(&t).to_lowercase();
        if !absolute(&t) || winpath::depth(&t) < 2 || (name != "temp" && name != "tmp") || !self.real(&t)?.is_dir {
            return None;
        }
        let d = &self.p.dirs;
        let personal = [&d.documents, &d.desktop, &d.downloads, &d.pictures, &d.music, &d.videos, &d.program_files, &d.program_files_x86];
        if personal.iter().any(|f| !f.is_empty() && (winpath::is_within(&t, f) || winpath::is_within(f, &t))) {
            return None;
        }
        if !d.user_profile.is_empty() && winpath::is_within(&d.user_profile, &t) {
            return None;
        }
        if !d.windows.is_empty() {
            let win_temp = winpath::join(&d.windows, "Temp");
            if winpath::is_within(&d.windows, &t) || (winpath::is_within(&t, &d.windows) && !winpath::eq(&t, &win_temp)) {
                return None;
            }
        }
        Some(t)
    }

    fn user_temp(&self) -> Option<String> {
        self.temp_dir(&self.p.dirs.temp)
    }

    fn win_temp(&self) -> Option<String> {
        let w = &self.p.dirs.windows;
        if w.is_empty() { None } else { self.temp_dir(&winpath::join(w, "Temp")) }
    }

    /// Cuántas carpetas de caché de un navegador podría haber (sin comprobar que existan).
    fn browser_dirs(&self, app: &str) -> Vec<String> {
        let lad = &self.p.dirs.local_app_data;
        let mut out: Vec<String> = Vec::new();
        let mut push = |dir: String| {
            if !out.iter().any(|o| winpath::eq(o, &dir)) {
                out.push(dir);
            }
        };
        if app == "Firefox" {
            let root = winpath::join(lad, r"Mozilla\Firefox\Profiles");
            if self.real(&root).is_some_and(|e| e.is_dir) {
                for pr in self.p.fs.list_dir(&root).into_iter().filter(|e| e.is_dir && !e.is_link) {
                    FIREFOX_CACHES.iter().for_each(|n| push(winpath::join(&pr.path, n)));
                }
            }
            return out;
        }
        let Some(&(_, rel)) = CHROMIUM.iter().find(|c| c.0 == app) else { return out };
        let root = winpath::join(lad, rel);
        if !self.real(&root).is_some_and(|e| e.is_dir) {
            return out;
        }
        // Opera guarda su caché en la propia carpeta; los demás, en cada perfil.
        let profiles: Vec<String> = if app == "Opera" {
            vec![root.clone()]
        } else {
            let is_profile = |n: &str| {
                let n = n.to_lowercase();
                n == "default" || n == "guest profile" || n.strip_prefix("profile ").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            };
            self.p.fs.list_dir(&root).into_iter().filter(|e| e.is_dir && !e.is_link && is_profile(&e.name)).map(|e| e.path).collect()
        };
        for pr in &profiles {
            PROFILE_CACHES.iter().for_each(|n| push(winpath::join(pr, n)));
        }
        ROOT_CACHES.iter().for_each(|n| push(winpath::join(&root, n)));
        out
    }

    /// Los sitios permitidos de un tipo, otra vez desde cero y solo los que se pueden leer.
    fn sites(&self, kind: JunkKind, app: Option<&str>) -> Vec<Site> {
        let d = &self.p.dirs;
        let (lad, win) = (&d.local_app_data, &d.windows);
        let mut v: Vec<(String, Take)> = Vec::new();
        match kind {
            JunkKind::UserTemp => {
                let w = self.win_temp();
                // Si %TEMP% es Windows\Temp, es un solo grupo y es el de Windows.
                v.extend(self.user_temp().filter(|u| !w.as_deref().is_some_and(|w| winpath::eq(u, w))).map(|u| (u, Take::Any)));
            }
            JunkKind::WindowsTemp => v.extend(self.win_temp().map(|w| (w, Take::Any))),
            JunkKind::CrashReports => {
                v.push((winpath::join(lad, "CrashDumps"), Take::Ext(DUMPS)));
                v.push((winpath::join(win, "Minidump"), Take::Ext(DUMPS)));
                v.push((winpath::join(win, "MEMORY.DMP"), Take::File));
                let live = winpath::join(win, "LiveKernelReports");
                if self.real(&live).is_some_and(|e| e.is_dir) {
                    v.extend(self.p.fs.list_dir(&live).into_iter().filter(|e| e.is_dir && !e.is_link).map(|e| (e.path, Take::Ext(DMP))));
                }
                v.push((live, Take::Ext(DMP)));
                for base in [lad, &d.program_data] {
                    for q in ["ReportArchive", "ReportQueue"] {
                        v.push((winpath::join(base, &format!(r"Microsoft\Windows\WER\{q}")), Take::Folders));
                    }
                }
            }
            JunkKind::DriverSetups => {
                v.extend(["NVIDIA", "AMD", "Intel"].iter().map(|n| (winpath::join(&d.system_drive, n), Take::Setup)));
            }
            JunkKind::BrowserCache => {
                v.extend(app.into_iter().flat_map(|a| self.browser_dirs(a)).map(|c| (c, Take::This)));
            }
            JunkKind::AppCache => {
                if let Some(a) = APPS.iter().find(|a| app == Some(a.name)) {
                    let base = if a.local { lad } else { &d.app_data };
                    v.extend(a.dirs.iter().map(|s| (winpath::join(base, s), Take::This)));
                }
            }
            JunkKind::GpuCache => {
                v.extend(GPU_CACHES.iter().map(|s| (winpath::join(lad, s), Take::Any)));
                v.push((winpath::join(&d.local_low, r"NVIDIA\PerDriverVersion\DXCache"), Take::Any));
            }
            JunkKind::TempDocuments | JunkKind::RecycleBin => {}
        }
        v.into_iter()
            .filter_map(|(dir, take)| {
                let e = self.real(&dir)?;
                (e.is_dir != (take == Take::File)).then_some(Site { dir: winpath::clean(&dir), take })
            })
            .collect()
    }

    /// ¿Este hijo es de los que se toman del sitio?
    fn accepts(&self, take: Take, e: &FsEntry) -> bool {
        if e.is_link {
            return false;
        }
        match take {
            Take::Any => true,
            Take::This => e.is_dir,
            Take::File => !e.is_dir,
            Take::Ext(x) => !e.is_dir && ext_in(&e.name, x),
            Take::Folders => e.is_dir,
            Take::Setup => e.is_dir && self.has_setup(&e.path),
        }
    }

    fn has_setup(&self, dir: &str) -> bool {
        let mut seen = 0usize;
        let mut stack = vec![(dir.to_string(), 0usize)];
        while let Some((d, depth)) = stack.pop() {
            for e in self.p.fs.list_dir(&d) {
                seen += 1;
                if seen > MAX_SETUP {
                    return false;
                }
                if e.is_link {
                    continue;
                }
                if e.is_dir {
                    if depth < 4 {
                        stack.push((e.path, depth + 1));
                    }
                } else if e.name.eq_ignore_ascii_case("setup.exe") || ext_in(&e.name, &["inf"]) {
                    return true;
                }
            }
        }
        false
    }

    fn children(&self, s: &Site) -> Vec<FsEntry> {
        if matches!(s.take, Take::This | Take::File) {
            return self.p.fs.stat(&s.dir).into_iter().collect();
        }
        self.p.fs.list_dir(&s.dir).into_iter().filter(|e| self.accepts(s.take, e)).collect()
    }

    /// La ruta tal cual, en corto y en largo, normalizadas.
    fn variants(&self, path: &str) -> Vec<String> {
        let mut v = vec![winpath::norm(path)];
        for f in [self.p.sys.short_path(path), self.p.fs.long_path(path)].into_iter().flatten() {
            let n = winpath::norm(&f);
            if !v.contains(&n) {
                v.push(n);
            }
        }
        v
    }

    /// Todas las formas en que algo pendiente puede nombrar la ruta. `%TEMP%` suele llevar el
    /// usuario en corto (`FRANCI~1`) y el resto en largo, así que se mezclan carpeta y nombre.
    fn forms(&self, path: &str) -> Vec<String> {
        let mut v = self.variants(path);
        if let Some(up) = winpath::parent(path) {
            let names: Vec<String> = v.iter().map(|f| winpath::file_name(f)).collect();
            for dir in self.variants(&up) {
                for n in &names {
                    let f = winpath::join(&dir, n);
                    if !v.contains(&f) {
                        v.push(f);
                    }
                }
            }
        }
        v
    }

    /// Las reglas de todo elemento. Devuelve lo último que le pasó, si pasa todas.
    fn vet(&self, kind: JunkKind, e: &FsEntry) -> Option<SystemTime> {
        if e.is_link {
            return None;
        }
        // Lo de Windows tiene su propia lista cerrada; todo lo demás no puede ser algo protegido.
        if !matches!(kind, JunkKind::CrashReports | JunkKind::WindowsTemp) && safety::is_protected_path(self.p, &e.path) {
            return None;
        }
        let forms = self.forms(&e.path);
        if self.exes.iter().any(|x| forms.iter().any(|f| winpath::within_norm(x, f))) {
            return None;
        }
        if self.pending.iter().any(|t| forms.iter().any(|f| winpath::text_may_reference(t, f))) {
            return None;
        }
        let touched = self.p.fs.last_touched(&e.path)?;
        if touched > self.now + DAY || self.now.duration_since(touched).unwrap_or_default() < age(kind) {
            return None;
        }
        Some(touched)
    }

    /// El programa de la lista si tiene algún proceso abierto.
    fn busy(&self, kind: JunkKind, app: Option<&str>) -> Option<String> {
        let exes: &[&str] = match kind {
            JunkKind::BrowserCache => BROWSERS.iter().find(|b| app == Some(b.0)).map(|b| std::slice::from_ref(&b.1))?,
            JunkKind::AppCache => APPS.iter().find(|a| app == Some(a.name)).map(|a| a.exes)?,
            _ => return None,
        };
        exes.iter().any(|x| self.names.iter().any(|n| n == x)).then(|| app.unwrap_or_default().to_string())
    }

    // ------------------------------------------------------------ Buscar

    /// Elementos de Temp: los normales y los que llevan cosas del usuario.
    fn temp_items(&self, kind: JunkKind) -> (Vec<JunkItem>, Vec<JunkItem>) {
        let (mut plain, mut docs) = (Vec::new(), Vec::new());
        for site in self.sites(kind, None) {
            for e in self.children(&site) {
                let Some(t) = self.vet(kind, &e) else { continue };
                let tr = tree(&*self.p.fs, &e, MAX_DOCS, false);
                let size = if tr.partial { self.p.fs.dir_size(&e.path) } else { tr.size };
                let it = item(&e, size, t);
                // Pasarse del límite cuenta como documentos.
                if tr.docs || tr.partial || personal::inspect(self.p, &e.path).is_some() {
                    docs.push(it);
                } else {
                    plain.push(it);
                }
            }
        }
        (plain, docs)
    }

    fn collect(&self, kind: JunkKind, app: Option<&str>) -> Vec<JunkItem> {
        let (mut out, mut seen) = (Vec::new(), HashSet::new());
        for site in self.sites(kind, app) {
            for e in self.children(&site) {
                if !seen.insert(winpath::norm(&e.path)) {
                    continue;
                }
                let Some(t) = self.vet(kind, &e) else { continue };
                let size = if e.is_dir { self.p.fs.dir_size(&e.path) } else { e.size };
                // Una caché vacía no libera nada.
                if size == 0 && matches!(kind, JunkKind::BrowserCache | JunkKind::AppCache) {
                    continue;
                }
                out.push(item(&e, size, t));
            }
        }
        out
    }

    fn groups(&self, kind: JunkKind, docs: &mut Vec<JunkItem>) -> Vec<JunkGroup> {
        let mut out = Vec::new();
        match kind {
            JunkKind::UserTemp | JunkKind::WindowsTemp => {
                let (plain, d) = self.temp_items(kind);
                docs.extend(d);
                // Solo el %TEMP% normal va marcado.
                let normal = self.user_temp().is_some_and(|t| winpath::eq(&t, &winpath::join(&self.p.dirs.local_app_data, "Temp")));
                out.extend(group(kind, None, plain, kind == JunkKind::WindowsTemp || normal, None));
            }
            JunkKind::CrashReports | JunkKind::DriverSetups => out.extend(group(kind, None, self.collect(kind, None), true, None)),
            JunkKind::GpuCache => out.extend(group(kind, None, self.collect(kind, None), false, None)),
            JunkKind::BrowserCache => {
                for &(name, _) in BROWSERS {
                    out.extend(group(kind, Some(name), self.collect(kind, Some(name)), false, self.busy(kind, Some(name))));
                }
            }
            JunkKind::AppCache => {
                for a in APPS {
                    out.extend(group(kind, Some(a.name), self.collect(kind, Some(a.name)), false, self.busy(kind, Some(a.name))));
                }
            }
            JunkKind::TempDocuments | JunkKind::RecycleBin => {}
        }
        out
    }

    // ------------------------------------------------------------ Borrar

    /// Borra un elemento si sigue cumpliendo todo. `None`: se salta.
    fn clean_item(&self, kind: JunkKind, sites: &[Site], path: &str) -> Option<(u64, usize, usize)> {
        let fs = &*self.p.fs;
        let path = winpath::clean(path);
        let e = fs.stat(&path)?;
        let site = sites.iter().find(|s| s.holds(&path) && self.accepts(s.take, &e))?;
        self.vet(kind, &e)?;
        let t = tree(fs, &e, MAX_CLEAN, true);
        if t.partial {
            return None;
        }
        if matches!(kind, JunkKind::UserTemp | JunkKind::WindowsTemp) && (t.docs || personal::inspect(self.p, &path).is_some()) {
            return None;
        }
        // Solo con un «no» claro: si no se pudo mirar, no se borra.
        if self.p.sys.files_in_use(&t.files) != Some(false) {
            return None;
        }
        let (mut removed, mut skipped) = (0, 0);
        let mut tally = |r: io::Result<()>| if r.is_ok() { removed += 1 } else { skipped += 1 };
        if site.take == Take::This {
            for k in fs.list_dir(&path) {
                tally(if k.is_dir { fs.remove_dir_all(&k.path) } else { fs.remove_file(&k.path) });
            }
        } else if e.is_dir {
            tally(fs.remove_dir_all(&path));
        } else {
            tally(fs.remove_file(&path));
        }
        Some((t.size.saturating_sub(fs.dir_size(&path)), removed, skipped))
    }
}

/// Busca qué se puede limpiar. `progress` recibe cada tipo al empezarlo.
pub fn find(p: &Platform, progress: &dyn Fn(JunkKind)) -> Vec<JunkGroup> {
    let cx = Ctx::new(p);
    let (mut out, mut docs) = (Vec::new(), Vec::new());
    for kind in [JunkKind::UserTemp, JunkKind::WindowsTemp] {
        progress(kind);
        if let Some(cx) = &cx {
            out.extend(cx.groups(kind, &mut docs));
        }
    }
    progress(JunkKind::TempDocuments);
    out.extend(group(JunkKind::TempDocuments, None, docs, false, None));
    for kind in KINDS.into_iter().skip(3) {
        progress(kind);
        if kind == JunkKind::RecycleBin {
            if let Some(b) = p.sys.recycle_bin().filter(|b| b.items > 0 || b.bytes > 0) {
                out.push(JunkGroup { kind, app: None, items: Vec::new(), bytes: b.bytes, selected: false, busy: None });
            }
        } else if let Some(cx) = &cx {
            out.extend(cx.groups(kind, &mut Vec::new()));
        }
    }
    out
}

/// Borra los grupos marcados, salvo [`JunkKind::TempDocuments`] (los guarda el motor).
/// `progress` recibe los bytes liberados hasta el momento.
pub fn clean(p: &Platform, groups: &[JunkGroup], cancel: &AtomicBool, progress: &dyn Fn(u64)) -> CleanOutcome {
    let mut out = CleanOutcome::default();
    let cx = Ctx::new(p);
    for g in groups {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !g.selected || g.busy.is_some() || g.kind == JunkKind::TempDocuments {
            continue;
        }
        if g.kind == JunkKind::RecycleBin {
            empty_bin(p, &mut out);
            progress(out.freed);
            continue;
        }
        let app = g.app.as_deref();
        // El programa puede haberse abierto desde que se buscó.
        let Some(cx) = cx.as_ref().filter(|cx| cx.busy(g.kind, app).is_none()) else {
            out.skipped += g.items.len();
            continue;
        };
        let sites = cx.sites(g.kind, app);
        for it in &g.items {
            if cancel.load(Ordering::Relaxed) {
                return out;
            }
            match cx.clean_item(g.kind, &sites, &it.path) {
                Some((freed, removed, skipped)) => {
                    out.freed = out.freed.saturating_add(freed);
                    out.removed += removed;
                    out.skipped += skipped;
                }
                None => out.skipped += 1,
            }
            progress(out.freed);
        }
    }
    out
}

/// De los documentos encontrados en Temp, los que siguen ahí y cumplen las reglas.
pub(crate) fn still_in_temp<'a>(p: &Platform, items: &[&'a JunkItem]) -> Vec<&'a JunkItem> {
    let Some(cx) = Ctx::new(p).filter(|_| !items.is_empty()) else { return Vec::new() };
    let kinds = [JunkKind::UserTemp, JunkKind::WindowsTemp].map(|k| (k, cx.sites(k, None)));
    let ok = |i: &&&JunkItem| {
        let path = winpath::clean(&i.path);
        p.fs.stat(&path).is_some_and(|e| e.is_dir == i.is_dir && kinds.iter().any(|(k, sites)| sites.iter().any(|s| s.holds(&path)) && cx.vet(*k, &e).is_some()))
    };
    items.iter().filter(ok).copied().collect()
}

fn empty_bin(p: &Platform, out: &mut CleanOutcome) {
    let Some(before) = p.sys.recycle_bin().filter(|b| b.items > 0 || b.bytes > 0) else { return };
    if p.sys.empty_recycle_bin().is_err() {
        out.skipped += 1;
    }
    // Lo liberado es lo que de verdad falta ahora; si no se puede mirar, no se cuenta.
    if let Some(after) = p.sys.recycle_bin() {
        out.freed = out.freed.saturating_add(before.bytes.saturating_sub(after.bytes));
        out.removed += usize::try_from(before.items.saturating_sub(after.items)).unwrap_or(usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::model::{IconImage, ProcessInfo, RecycleBin, StoreApp};
    use crate::platform::{KnownDirs, Registry, System};

    const MB: u64 = 1 << 20;
    const T: &str = r"C:\Users\Ana\AppData\Local\Temp";

    fn ago(days: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(days * 86_400)
    }

    /// Un Windows con procesos, papelera y archivos en uso que se pueden cambiar.
    #[derive(Default)]
    struct Sys {
        inner: NullSystem,
        procs: Mutex<Vec<ProcessInfo>>,
        bin: Mutex<Option<RecycleBin>>,
        /// Lo que esté dentro de estas rutas está en uso.
        in_use: Mutex<Vec<String>>,
        /// No se puede saber si algo está en uso.
        blind: AtomicBool,
        short: Mutex<Vec<(String, String)>>,
    }

    impl System for Sys {
        fn processes(&self) -> Vec<ProcessInfo> {
            self.procs.lock().unwrap().clone()
        }
        fn kill_process(&self, pid: u32) -> io::Result<()> {
            self.inner.kill_process(pid)
        }
        fn run_and_wait(&self, e: &str, c: &str, x: &crate::wait::WaitCtx) -> io::Result<Option<i32>> {
            self.inner.run_and_wait(e, c, x)
        }
        fn open_url(&self, u: &str) -> io::Result<()> {
            self.inner.open_url(u)
        }
        fn stop_and_delete_service(&self, n: &str) -> io::Result<()> {
            self.inner.stop_and_delete_service(n)
        }
        fn delete_task(&self, n: &str) -> io::Result<()> {
            self.inner.delete_task(n)
        }
        fn create_task_from_xml(&self, n: &str, x: &str) -> io::Result<()> {
            self.inner.create_task_from_xml(n, x)
        }
        fn create_restore_point(&self, d: &str) -> io::Result<()> {
            self.inner.create_restore_point(d)
        }
        fn store_apps(&self) -> Vec<StoreApp> {
            Vec::new()
        }
        fn remove_store_app(&self, f: &str, last: bool) -> io::Result<()> {
            self.inner.remove_store_app(f, last)
        }
        fn short_path(&self, path: &str) -> Option<String> {
            self.short.lock().unwrap().iter().find(|(l, _)| winpath::eq(l, path)).map(|(_, s)| s.clone())
        }
        fn file_icon(&self, p: &str, s: u32) -> Option<IconImage> {
            self.inner.file_icon(p, s)
        }
        fn pick_window_process(&self, t: Duration, c: &AtomicBool) -> Option<ProcessInfo> {
            self.inner.pick_window_process(t, c)
        }
        fn notify_changes(&self) {}
        fn is_elevated(&self) -> bool {
            true
        }
        fn user_language(&self) -> String {
            "es-ES".into()
        }
        fn recycle_bin(&self) -> Option<RecycleBin> {
            *self.bin.lock().unwrap()
        }
        fn empty_recycle_bin(&self) -> io::Result<()> {
            *self.bin.lock().unwrap() = Some(RecycleBin::default());
            Ok(())
        }
        fn files_in_use(&self, files: &[String]) -> Option<bool> {
            if self.blind.load(Ordering::Relaxed) {
                return None;
            }
            let used = self.in_use.lock().unwrap().clone();
            Some(files.iter().any(|f| used.iter().any(|u| winpath::is_within(f, u))))
        }
    }

    /// Registro que no deja leer el administrador de sesión.
    struct Blind(MemRegistry);

    impl Registry for Blind {
        fn subkeys(&self, h: Hive, p: &str) -> Vec<String> {
            self.0.subkeys(h, p)
        }
        fn values(&self, h: Hive, p: &str) -> Vec<RegValue> {
            self.0.values(h, p)
        }
        fn key_exists(&self, h: Hive, p: &str) -> bool {
            self.0.key_exists(h, p)
        }
        fn create_key(&self, h: Hive, p: &str) -> io::Result<()> {
            self.0.create_key(h, p)
        }
        fn set_value(&self, h: Hive, p: &str, v: &RegValue) -> io::Result<()> {
            self.0.set_value(h, p, v)
        }
        fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> {
            self.0.delete_value(h, p, n)
        }
        fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> {
            self.0.delete_key_tree(h, p)
        }
        fn try_values(&self, h: Hive, p: &str) -> io::Result<Vec<RegValue>> {
            if p == SESSION_MANAGER { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(self.0.values(h, p)) }
        }
    }

    struct W {
        p: Platform,
        fs: Arc<MemFs>,
        reg: Arc<MemRegistry>,
        sys: Arc<Sys>,
    }

    fn world() -> W {
        let dirs = KnownDirs::standard("Ana");
        let (fs, reg, sys) = (Arc::new(MemFs::new()), Arc::new(MemRegistry::new()), Arc::new(Sys::default()));
        fs.add_dir(T, ago(400));
        fs.add_dir(r"C:\Windows\Temp", ago(400));
        let p = Platform { reg: reg.clone(), fs: fs.clone(), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: true };
        W { p, fs, reg, sys }
    }

    fn proc(name: &str, exe: &str) -> ProcessInfo {
        ProcessInfo { pid: 1, name: name.into(), exe: Some(exe.into()), memory: 0 }
    }

    fn found(p: &Platform, kind: JunkKind) -> Vec<JunkGroup> {
        find(p, &|_| {}).into_iter().filter(|g| g.kind == kind).collect()
    }

    fn paths(g: &JunkGroup) -> Vec<&str> {
        g.items.iter().map(|i| i.path.as_str()).collect()
    }

    fn clean_all(p: &Platform, gs: &[JunkGroup]) -> CleanOutcome {
        clean(p, gs, &AtomicBool::new(false), &|_| {})
    }

    #[test]
    fn temporales_por_edad_y_ordenados_por_tamano() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\chico.tmp"), 10, ago(8));
        w.fs.add_file(&format!(r"{T}\grande\a.bin"), 5 * MB, ago(30));
        w.fs.add_file(&format!(r"{T}\grande\b.bin"), MB, ago(30));
        w.fs.add_file(&format!(r"{T}\reciente.tmp"), 99 * MB, ago(6));
        w.fs.add_file(&format!(r"{T}\hoy.tmp"), 99 * MB, ago(0));
        // Vieja por fuera, nueva por dentro: lo más nuevo manda.
        w.fs.add_file(&format!(r"{T}\mezcla\viejo.bin"), 7 * MB, ago(90));
        w.fs.add_file(&format!(r"{T}\mezcla\nuevo.bin"), 1, ago(1));
        let g = &found(&w.p, JunkKind::UserTemp)[0];
        assert_eq!(paths(g), vec![format!(r"{T}\grande"), format!(r"{T}\chico.tmp")]);
        assert_eq!((g.bytes, g.items[0].size, g.items[0].is_dir), (6 * MB + 10, 6 * MB, true));
        assert!(g.selected && g.busy.is_none() && g.app.is_none());
        assert!(g.items[0].modified.is_some());
        assert!(found(&w.p, JunkKind::WindowsTemp).is_empty());
    }

    #[test]
    fn fechas_futuras_y_enlaces_no_se_proponen() {
        let w = world();
        let future = SystemTime::now() + 3 * DAY;
        w.fs.add_file(&format!(r"{T}\del-futuro.tmp"), 5, future);
        w.fs.add_file(&format!(r"{T}\dentro\a.tmp"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\dentro\b.tmp"), 5, future);
        w.fs.add_link(&format!(r"{T}\union"), ago(30));
        w.fs.add_file(&format!(r"{T}\union\x.tmp"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\bien.tmp"), 5, ago(30));
        assert_eq!(paths(&found(&w.p, JunkKind::UserTemp)[0]), vec![format!(r"{T}\bien.tmp")]);
    }

    #[test]
    fn lo_que_nombra_algo_pendiente_se_queda() {
        let w = world();
        for n in ["a", "b", "c", "d", "e", "f", "g", "libre"] {
            w.fs.add_file(&format!(r"{T}\{n}\x.bin"), 5, ago(30));
        }
        let lm = Hive::LocalMachine;
        let rename = RegValue::multi_sz("PendingFileRenameOperations", &[&format!(r"\??\{T}\a\x.bin"), "", &format!(r"!\??\{T}\b"), ""]);
        w.reg.put(lm, SESSION_MANAGER, rename);
        w.reg.put(lm, SESSION_MANAGER, RegValue::multi_sz("PendingFileRenameOperations2", &[&format!(r"\??\{T}\c\x.bin"), "*1"]));
        w.reg.put(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Run", RegValue::expand_sz("d", r#""%TEMP%\d\x.bin" /s"#));
        w.reg.put(lm, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce", RegValue::sz("e", &format!(r"{T}\e\x.bin")));
        w.reg.put(lm, &format!(r"{SERVICES}\Servicio"), RegValue::sz("ImagePath", &format!(r#"\??\{T}\f\x.bin -k x"#)));
        w.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Mia", tasks::build_task_xml(&format!(r"{T}\g\x.bin"), "", true), ago(100));
        assert_eq!(paths(&found(&w.p, JunkKind::UserTemp)[0]), vec![format!(r"{T}\libre")]);
    }

    #[test]
    fn rutas_cortas_tambien_cuentan() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\Carpeta larga\x.bin"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\otra\x.bin"), 5, ago(30));
        w.sys.short.lock().unwrap().push((format!(r"{T}\Carpeta larga"), r"C:\Users\Ana\AppData\Local\Temp\CARPET~1".into()));
        w.reg.put(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", RegValue::sz("x", r"C:\Users\Ana\AppData\Local\Temp\CARPET~1\x.bin"));
        assert_eq!(paths(&found(&w.p, JunkKind::UserTemp)[0]), vec![format!(r"{T}\otra")]);
    }

    #[test]
    fn el_usuario_en_corto_y_el_resto_en_largo_tambien_cuenta() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\Carpeta larga\x.bin"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\otra\x.bin"), 5, ago(30));
        {
            let mut short = w.sys.short.lock().unwrap();
            short.push((T.into(), r"C:\Users\FRANCI~1\AppData\Local\Temp".into()));
            short.push((format!(r"{T}\Carpeta larga"), r"C:\Users\FRANCI~1\AppData\Local\Temp\CARPET~1".into()));
        }
        // %TEMP% con el usuario en corto y el nombre de la carpeta en largo.
        w.reg.put(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\RunOnce", RegValue::sz("a", r"C:\Users\FRANCI~1\AppData\Local\Temp\Carpeta larga\x.bin"));
        assert_eq!(paths(&found(&w.p, JunkKind::UserTemp)[0]), vec![format!(r"{T}\otra")]);
    }

    #[test]
    fn una_ruta_seguida_de_un_operador_o_un_salto_de_linea_sigue_siendo_la_ruta() {
        let w = world();
        for n in ["a", "b", "c", "d", "libre"] {
            w.fs.add_file(&format!(r"{T}\{n}.bat"), 5, ago(30));
        }
        let run = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        w.reg.put(Hive::LocalMachine, run, RegValue::sz("a", &format!(r"cmd /c {T}\a.bat&del x")));
        w.reg.put(Hive::LocalMachine, run, RegValue::sz("b", &format!(r"cmd /c {T}\b.bat>log")));
        w.reg.put(Hive::LocalMachine, run, RegValue::sz("c", &format!("{T}\\c.bat\r\nnotepad")));
        w.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Mia", tasks::build_task_xml("cmd.exe", &format!("/c {T}\\d.bat^&x"), true), ago(100));
        assert_eq!(paths(&found(&w.p, JunkKind::UserTemp)[0]), vec![format!(r"{T}\libre.bat")]);
    }

    #[test]
    fn un_sitio_que_no_es_del_tipo_que_toca_no_se_borra() {
        let w = world();
        // MEMORY.DMP hecha carpeta y una «Cache» que es un archivo: ni se vacía ni se borra.
        w.fs.add_file(r"C:\Windows\MEMORY.DMP\dentro.bin", 5, ago(30));
        let ud = r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data";
        w.fs.add_file(&format!(r"{ud}\Default\Cache"), 5, ago(30));
        w.fs.add_file(&format!(r"{ud}\Default\GPUCache\x"), 5, ago(30));
        assert!(found(&w.p, JunkKind::CrashReports).is_empty());
        let gs = found(&w.p, JunkKind::BrowserCache);
        assert_eq!(paths(&gs[0]), vec![format!(r"{ud}\Default\GPUCache")]);
        let forge = |kind, app: Option<&str>, path: &str| JunkGroup { kind, app: app.map(String::from), items: vec![JunkItem { path: path.into(), is_dir: false, size: 1, modified: None }], bytes: 1, selected: true, busy: None };
        let out = clean_all(&w.p, &[forge(JunkKind::CrashReports, None, r"C:\Windows\MEMORY.DMP"), forge(JunkKind::BrowserCache, Some("Chrome"), &format!(r"{ud}\Default\Cache"))]);
        assert_eq!((out.removed, out.skipped, out.freed), (0, 2, 0));
        assert!(w.fs.exists(r"C:\Windows\MEMORY.DMP\dentro.bin") && w.fs.exists(&format!(r"{ud}\Default\Cache")));
    }

    #[test]
    fn si_una_cache_falla_a_medias_solo_cuenta_lo_que_se_borro() {
        let w = world();
        let c = r"C:\Users\Ana\AppData\Local\npm-cache";
        w.fs.add_file(&format!(r"{c}\libre"), 100, ago(1));
        w.fs.add_file(&format!(r"{c}\bloqueado\x"), 40, ago(1));
        w.fs.add_file(&format!(r"{c}\otro"), 7, ago(1));
        let mut gs = found(&w.p, JunkKind::AppCache);
        gs[0].selected = true;
        w.fs.locked.lock().unwrap().push(format!(r"{c}\bloqueado\x"));
        let out = clean_all(&w.p, &gs);
        assert_eq!((out.freed, out.removed, out.skipped), (107, 2, 1));
        assert!(w.fs.exists(&format!(r"{c}\bloqueado\x")) && !w.fs.exists(&format!(r"{c}\libre")));
        // Un temporal bloqueado no cuenta nada.
        w.fs.add_file(&format!(r"{T}\atascado\x.bin"), 9, ago(30));
        w.fs.locked.lock().unwrap().push(format!(r"{T}\atascado"));
        let out = clean_all(&w.p, &found(&w.p, JunkKind::UserTemp));
        assert_eq!((out.freed, out.removed, out.skipped), (0, 0, 1));
    }

    #[test]
    fn sin_poder_leer_lo_pendiente_no_se_propone_nada() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\a.tmp"), 5, ago(30));
        w.fs.add_file(r"C:\Windows\Temp\b.tmp", 5, ago(30));
        w.sys.procs.lock().unwrap().clear();
        let p = Platform { reg: Arc::new(Blind(MemRegistry::new())), ..w.p.clone() };
        *w.sys.bin.lock().unwrap() = Some(RecycleBin { items: 2, bytes: 9 });
        let kinds: Vec<_> = find(&p, &|_| {}).iter().map(|g| g.kind).collect();
        assert_eq!(kinds, vec![JunkKind::RecycleBin]);
        let forged = [JunkGroup { kind: JunkKind::UserTemp, app: None, items: found(&w.p, JunkKind::UserTemp)[0].items.clone(), bytes: 5, selected: true, busy: None }];
        let out = clean_all(&p, &forged);
        assert_eq!((out.removed, out.skipped), (0, 1));
        assert!(w.fs.exists(&format!(r"{T}\a.tmp")));
    }

    #[test]
    fn un_proceso_dentro_o_un_archivo_en_uso_lo_dejan_donde_esta() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\con-proceso\app.exe"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\libre\x.bin"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\usada\x.bin"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\usada\y.bin"), 5, ago(30));
        w.sys.procs.lock().unwrap().push(proc("app.exe", &format!(r"{T}\con-proceso\app.exe")));
        let g = found(&w.p, JunkKind::UserTemp);
        assert_eq!(g[0].items.len(), 2);
        // Un solo archivo en uso salva la carpeta entera: todo o nada.
        w.sys.in_use.lock().unwrap().push(format!(r"{T}\usada\y.bin"));
        let out = clean_all(&w.p, &g);
        assert_eq!((out.removed, out.skipped, out.freed), (1, 1, 5));
        assert!(w.fs.exists(&format!(r"{T}\usada\x.bin")) && !w.fs.exists(&format!(r"{T}\libre")));
        // Si no se puede saber si está en uso, tampoco.
        w.sys.in_use.lock().unwrap().clear();
        w.sys.blind.store(true, Ordering::Relaxed);
        let out = clean_all(&w.p, &g);
        assert_eq!((out.removed, out.skipped, out.freed), (0, 2, 0));
        assert!(w.fs.exists(&format!(r"{T}\usada\y.bin")));
    }

    #[test]
    fn solo_vale_un_temp_que_sea_de_verdad_un_temp() {
        for (temp, ok, marked) in [
            (r"C:\Users\Ana\AppData\Local\Temp", true, true),
            (r"C:\Users\Ana\AppData\Local\Tmp", true, false),
            (r"D:\Cosas\Temp", true, false),
            (r"C:\Temp", false, false),
            (r"C:\Users\Ana\Documents\Temp", false, false),
            (r"C:\Users\Ana\Documents", false, false),
            (r"C:\Users\Ana\Desktop\Temp", false, false),
            (r"C:\Users\Ana\Temp\Downloads", false, false),
            (r"C:\Users\Ana\Pictures\Tmp", false, false),
            (r"C:\Users\Ana\AppData\Local\Temp\..\..\..\Documents", false, false),
            (r"C:\Users\FRANCI~1\AppData\Local\Temp", false, false),
            (r"C:\Windows\Temp\Temp", false, false),
            (r"C:\Users\Ana\Temp", true, false),
            (r"C:\Users\Ana\AppData\Local\Cache", false, false),
            (r"C:\Windows\System32\Temp", false, false),
            (r"C:\Program Files\Foo\Temp", false, false),
            (r"\\servidor\recurso\Temp", false, false),
            ("Temp", false, false),
            ("", false, false),
        ] {
            let mut w = world();
            w.p.dirs.temp = temp.into();
            if !temp.is_empty() && !temp.starts_with('\\') && temp.contains('\\') {
                w.fs.add_file(&format!(r"{temp}\x.tmp"), 5, ago(30));
            }
            let g = found(&w.p, JunkKind::UserTemp);
            assert_eq!(!g.is_empty(), ok, "{temp}");
            assert_eq!(g.first().is_some_and(|g| g.selected), marked, "{temp}");
        }
    }

    #[test]
    fn un_temp_que_es_un_enlace_o_cuelga_de_uno_no_vale() {
        let mut w = world();
        w.fs.add_link(r"C:\Enlace", ago(400));
        w.fs.add_file(r"C:\Enlace\Temp\x.tmp", 5, ago(30));
        w.p.dirs.temp = r"C:\Enlace\Temp".into();
        assert!(found(&w.p, JunkKind::UserTemp).is_empty());
        let w2 = world();
        w2.fs.add_link(r"C:\Users\Ana\AppData\Local\Temp\Tmp", ago(400));
        let mut p = w2.p.clone();
        p.dirs.temp = r"C:\Users\Ana\AppData\Local\Temp\Tmp".into();
        assert!(found(&p, JunkKind::UserTemp).is_empty());
    }

    #[test]
    fn si_temp_es_windows_temp_hay_un_solo_grupo() {
        let mut w = world();
        w.p.dirs.temp = r"C:\Windows\Temp".into();
        w.fs.add_file(r"C:\Windows\Temp\x.tmp", 5, ago(30));
        let gs = find(&w.p, &|_| {});
        assert_eq!(gs.len(), 1);
        assert!(gs[0].kind == JunkKind::WindowsTemp && gs[0].selected);
    }

    #[test]
    fn temporales_de_windows_van_marcados() {
        let w = world();
        w.fs.add_file(r"C:\Windows\Temp\a.log", 4, ago(10));
        w.fs.add_file(r"C:\Windows\Temp\b.log", 40, ago(2));
        let g = &found(&w.p, JunkKind::WindowsTemp)[0];
        assert_eq!(paths(g), vec![r"C:\Windows\Temp\a.log"]);
        assert!(g.selected);
    }

    #[test]
    fn los_documentos_de_temp_salen_aparte_y_sin_marcar() {
        let w = world();
        w.fs.add_file(&format!(r"{T}\carta.DOCX"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\proyecto\a\b\c\plano.dwg"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\claves\mia.kdbx"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\partida\saves\slot1.dat"), 5, ago(30));
        w.fs.add_file(&format!(r"{T}\basura.tmp"), 5, ago(30));
        w.fs.add_file(r"C:\Windows\Temp\hoja.xlsx", 5, ago(30));
        let gs = find(&w.p, &|_| {});
        let docs = gs.iter().find(|g| g.kind == JunkKind::TempDocuments).unwrap();
        assert!(!docs.selected);
        assert_eq!(docs.items.len(), 5);
        let user = gs.iter().find(|g| g.kind == JunkKind::UserTemp).unwrap();
        assert_eq!(paths(user), vec![format!(r"{T}\basura.tmp")]);
        // Los grupos de documentos nunca se borran, ni forzándolos.
        let mut forged = docs.clone();
        forged.selected = true;
        assert_eq!(clean_all(&w.p, &[forged]), CleanOutcome::default());
        assert!(w.fs.exists(&format!(r"{T}\carta.DOCX")));
    }

    #[test]
    fn pasarse_del_limite_cuenta_como_documentos() {
        let w = world();
        for i in 0..6 {
            w.fs.add_file(&format!(r"{T}\mucho\f{i}.bin"), 1, ago(30));
        }
        let root = w.p.fs.stat(&format!(r"{T}\mucho")).unwrap();
        let t = tree(&*w.p.fs, &root, 6, true);
        assert!(!t.partial && t.files.len() == 6 && t.size == 6 && !t.docs);
        assert!(tree(&*w.p.fs, &root, 5, true).partial);
        // Y una carpeta de veras honda no se recorre sin fin.
        let hondo = (0..70).map(|i| format!("d{i}")).collect::<Vec<_>>().join(r"\");
        w.fs.add_file(&format!(r"{T}\hondo\{hondo}\x.bin"), 1, ago(30));
        let root = w.p.fs.stat(&format!(r"{T}\hondo")).unwrap();
        assert!(tree(&*w.p.fs, &root, 1000, false).partial);
    }

    #[test]
    fn volcados_e_informes() {
        let w = world();
        let lad = r"C:\Users\Ana\AppData\Local";
        w.fs.add_file(&format!(r"{lad}\CrashDumps\a.dmp"), 7, ago(10));
        w.fs.add_file(&format!(r"{lad}\CrashDumps\b.mdmp"), 3, ago(10));
        w.fs.add_file(&format!(r"{lad}\CrashDumps\notas.txt"), 99, ago(10));
        w.fs.add_file(&format!(r"{lad}\CrashDumps\nuevo.dmp"), 99, ago(2));
        w.fs.add_file(r"C:\Windows\Minidump\c.dmp", 5, ago(10));
        w.fs.add_file(r"C:\Windows\MEMORY.DMP", 50, ago(10));
        w.fs.add_file(r"C:\Windows\LiveKernelReports\d.dmp", 11, ago(10));
        w.fs.add_file(r"C:\Windows\LiveKernelReports\WATCHDOG\e.dmp", 13, ago(10));
        w.fs.add_file(r"C:\Windows\LiveKernelReports\WATCHDOG\hondo\f.dmp", 99, ago(10));
        w.fs.add_file(r"C:\Windows\LiveKernelReports\g.txt", 99, ago(10));
        w.fs.add_file(&format!(r"{lad}\Microsoft\Windows\WER\ReportArchive\Crash_1\Report.wer"), 17, ago(10));
        w.fs.add_file(&format!(r"{lad}\Microsoft\Windows\WER\ReportQueue\Crash_2\Report.wer"), 19, ago(1));
        w.fs.add_file(&format!(r"{lad}\Microsoft\Windows\WER\ReportQueue\suelto.wer"), 99, ago(10));
        w.fs.add_file(r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\Crash_3\Report.wer", 23, ago(10));
        let g = &found(&w.p, JunkKind::CrashReports)[0];
        assert!(g.selected);
        let mut names: Vec<_> = g.items.iter().map(|i| winpath::file_name(&i.path)).collect();
        names.sort();
        assert_eq!(names, ["Crash_1", "Crash_3", "MEMORY.DMP", "a.dmp", "b.mdmp", "c.dmp", "d.dmp", "e.dmp"]);
        assert_eq!(g.bytes, 7 + 3 + 5 + 50 + 11 + 13 + 17 + 23);
        assert_eq!(g.items[0].path, r"C:\Windows\MEMORY.DMP");
    }

    #[test]
    fn instaladores_de_controladores_con_su_instalador_dentro() {
        let w = world();
        w.fs.add_file(r"C:\NVIDIA\DisplayDriver\560\Win\setup.exe", 100, ago(60));
        w.fs.add_file(r"C:\NVIDIA\Hondo\a\b\c\d\SETUP.EXE", 10, ago(60));
        w.fs.add_file(r"C:\NVIDIA\Demasiado\a\b\c\d\e\setup.exe", 10, ago(60));
        w.fs.add_file(r"C:\AMD\Chipset\x\paquete.inf", 20, ago(60));
        w.fs.add_file(r"C:\AMD\MisCosas\notas.txt", 30, ago(60));
        w.fs.add_file(r"C:\Intel\Reciente\setup.exe", 40, ago(10));
        w.fs.add_file(r"C:\Intel\suelto.inf", 40, ago(60));
        let g = &found(&w.p, JunkKind::DriverSetups)[0];
        assert!(g.selected);
        assert_eq!(paths(g), vec![r"C:\NVIDIA\DisplayDriver", r"C:\AMD\Chipset", r"C:\NVIDIA\Hondo"]);
        let out = clean_all(&w.p, std::slice::from_ref(g));
        assert_eq!((out.removed, out.freed), (3, 130));
        assert!(w.fs.exists(r"C:\NVIDIA") && w.fs.exists(r"C:\AMD\MisCosas\notas.txt") && !w.fs.exists(r"C:\NVIDIA\Hondo"));
    }

    #[test]
    fn cache_de_navegadores_solo_las_carpetas_de_cache() {
        let w = world();
        let ud = r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data";
        for f in [r"Default\Cache\Cache_Data\a", r"Default\Code Cache\js\a", r"Profile 2\GPUCache\a", r"Guest Profile\DawnCache\a", r"ShaderCache\a", r"Default\Service Worker\CacheStorage\a", r"Default\IndexedDB\a", r"Default\Local Storage\a", r"Profile x\Cache\a", r"Otra\Cache\a"] {
            w.fs.add_file(&format!(r"{ud}\{f}"), 10, ago(1));
        }
        w.fs.add_file(&format!(r"{ud}\Default\Cache\vacia\x"), 0, ago(1));
        w.fs.add_dir(&format!(r"{ud}\Default\GPUCache"), ago(1));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Opera Software\Opera Stable\Cache\a", 7, ago(1));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Opera Software\Opera Stable\Local Storage\a", 7, ago(1));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Mozilla\Firefox\Profiles\x.default\cache2\entries\a", 9, ago(1));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Mozilla\Firefox\Profiles\x.default\storage\a", 9, ago(1));
        let gs = found(&w.p, JunkKind::BrowserCache);
        let apps: Vec<_> = gs.iter().map(|g| g.app.as_deref().unwrap()).collect();
        assert_eq!(apps, ["Chrome", "Opera", "Firefox"]);
        assert!(gs.iter().all(|g| !g.selected && g.busy.is_none()));
        let mut chrome: Vec<_> = gs[0].items.iter().map(|i| i.path.strip_prefix(&format!(r"{ud}\")).unwrap().to_string()).collect();
        chrome.sort();
        assert_eq!(chrome, [r"Default\Cache", r"Default\Code Cache", r"Guest Profile\DawnCache", r"Profile 2\GPUCache", "ShaderCache"]);
        assert_eq!(gs[1].items[0].path, r"C:\Users\Ana\AppData\Local\Opera Software\Opera Stable\Cache");
        assert!(gs[2].items[0].path.ends_with("cache2"));
    }

    #[test]
    fn con_el_programa_abierto_se_enseña_pero_no_se_limpia() {
        let w = world();
        let c = r"C:\Users\Ana\AppData\Roaming\discord\Cache\Cache_Data";
        w.fs.add_file(&format!(r"{c}\a"), 10, ago(1));
        w.sys.procs.lock().unwrap().push(proc("Discord.exe", r"C:\Users\Ana\AppData\Local\Discord\app-1\Discord.exe"));
        let mut gs = found(&w.p, JunkKind::AppCache);
        assert_eq!(gs[0].busy.as_deref(), Some("Discord"));
        gs[0].selected = true;
        assert_eq!(clean_all(&w.p, &gs), CleanOutcome::default());
        assert!(w.fs.exists(&format!(r"{c}\a")));
        // Aunque lo marcado diga que no está abierto, se mira otra vez.
        gs[0].busy = None;
        let out = clean_all(&w.p, &gs);
        assert_eq!((out.removed, out.skipped, out.freed), (0, 1, 0));
        w.sys.procs.lock().unwrap().clear();
        assert_eq!(clean_all(&w.p, &gs).removed, 1);
    }

    #[test]
    fn la_cache_se_vacia_por_dentro_y_la_carpeta_se_queda() {
        let w = world();
        let lad = r"C:\Users\Ana\AppData\Local";
        w.fs.add_file(&format!(r"{lad}\npm-cache\_cacache\a"), 100, ago(1));
        w.fs.add_file(&format!(r"{lad}\npm-cache\b"), 50, ago(1));
        w.fs.add_file(&format!(r"{lad}\pip\Cache\x"), 5, ago(1));
        w.fs.add_file(&format!(r"{lad}\pip\config.ini"), 1, ago(1));
        w.fs.add_file(&format!(r"{lad}\Steam\htmlcache\a"), 8, ago(1));
        w.fs.add_file(&format!(r"{lad}\Steam\steam.exe"), 8, ago(1));
        let mut gs = found(&w.p, JunkKind::AppCache);
        assert_eq!(gs.iter().map(|g| g.app.as_deref().unwrap()).collect::<Vec<_>>(), ["Steam", "npm", "pip"]);
        gs.iter_mut().for_each(|g| g.selected = true);
        let seen = Mutex::new(Vec::new());
        let out = clean(&w.p, &gs, &AtomicBool::new(false), &|b| seen.lock().unwrap().push(b));
        assert_eq!((out.freed, out.removed, out.skipped), (163, 4, 0));
        assert_eq!(*seen.lock().unwrap(), [8, 158, 163]);
        assert!(w.fs.exists(&format!(r"{lad}\npm-cache")) && !w.fs.exists(&format!(r"{lad}\npm-cache\b")));
        assert!(w.fs.exists(&format!(r"{lad}\pip\config.ini")) && w.fs.exists(&format!(r"{lad}\Steam\steam.exe")));
        assert!(found(&w.p, JunkKind::AppCache).is_empty());
    }

    #[test]
    fn sombreadores_de_la_grafica() {
        let w = world();
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\D3DSCache\abc\x.bin", 30, ago(5));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\NVIDIA\GLCache\y.bin", 20, ago(5));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\NVIDIA\Otra\z.bin", 99, ago(5));
        w.fs.add_file(r"C:\Users\Ana\AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache\w.bin", 10, ago(5));
        let g = &found(&w.p, JunkKind::GpuCache)[0];
        assert_eq!((g.bytes, g.selected), (60, false));
        assert_eq!(g.items[0].path, r"C:\Users\Ana\AppData\Local\D3DSCache\abc");
    }

    #[test]
    fn papelera_se_vacia_y_lo_liberado_es_lo_que_falto() {
        let w = world();
        assert!(found(&w.p, JunkKind::RecycleBin).is_empty());
        *w.sys.bin.lock().unwrap() = Some(RecycleBin { items: 0, bytes: 0 });
        assert!(found(&w.p, JunkKind::RecycleBin).is_empty());
        *w.sys.bin.lock().unwrap() = Some(RecycleBin { items: 4, bytes: 1000 });
        let g = &found(&w.p, JunkKind::RecycleBin)[0];
        assert!(g.items.is_empty() && !g.selected && g.bytes == 1000);
        assert_eq!(clean_all(&w.p, std::slice::from_ref(g)), CleanOutcome::default());
        let out = clean_all(&w.p, &[JunkGroup { selected: true, ..g.clone() }]);
        assert_eq!((out.freed, out.removed, out.skipped), (1000, 4, 0));
        assert!(found(&w.p, JunkKind::RecycleBin).is_empty());
    }

    #[test]
    fn clean_no_se_fia_de_lo_que_le_pasan() {
        let w = world();
        w.fs.add_file(r"C:\Users\Ana\Documents\carta.txt", 5, ago(90));
        w.fs.add_file(r"C:\Windows\System32\drivers\x.sys", 5, ago(90));
        w.fs.add_file(&format!(r"{T}\ok\a.bin"), 5, ago(90));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Login Data", 5, ago(90));
        w.fs.add_file(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache\a", 5, ago(90));
        w.fs.add_link(&format!(r"{T}\enlace"), ago(90));
        w.fs.add_file(&format!(r"{T}\enlace\x.bin"), 5, ago(90));
        let bad = |kind, app: Option<&str>, path: &str| JunkGroup {
            kind,
            app: app.map(String::from),
            items: vec![JunkItem { path: path.into(), is_dir: false, size: 1, modified: None }],
            bytes: 1,
            selected: true,
            busy: None,
        };
        let gs = [
            bad(JunkKind::UserTemp, None, r"C:\Users\Ana\Documents\carta.txt"),
            bad(JunkKind::UserTemp, None, r"C:\Windows\System32\drivers\x.sys"),
            bad(JunkKind::WindowsTemp, None, &format!(r"{T}\ok")),
            bad(JunkKind::UserTemp, None, T),
            bad(JunkKind::UserTemp, None, &format!(r"{T}\ok\a.bin")),
            bad(JunkKind::UserTemp, None, &format!(r"{T}\..\..\..\Documents\carta.txt")),
            bad(JunkKind::UserTemp, None, &format!(r"{T}\enlace")),
            bad(JunkKind::UserTemp, None, &format!(r"{T}\enlace\x.bin")),
            bad(JunkKind::UserTemp, None, r"C:\"),
            bad(JunkKind::UserTemp, None, ""),
            bad(JunkKind::BrowserCache, None, r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache"),
            bad(JunkKind::BrowserCache, Some("Nope"), r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache"),
            bad(JunkKind::BrowserCache, Some("Chrome"), r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Login Data"),
            bad(JunkKind::BrowserCache, Some("Chrome"), r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache\a"),
            bad(JunkKind::DriverSetups, None, r"C:\Users"),
            bad(JunkKind::GpuCache, None, r"C:\Users\Ana\AppData\Local"),
            bad(JunkKind::CrashReports, None, r"C:\Windows\System32\drivers\x.sys"),
            bad(JunkKind::UserTemp, None, &format!(r"{T}\ok")),
        ];
        // Solo la última, hija directa de Temp y del tipo que toca, se puede borrar.
        let out = clean_all(&w.p, &gs);
        assert_eq!((out.removed, out.skipped, out.freed), (1, 17, 5));
        for f in [r"C:\Users\Ana\Documents\carta.txt", r"C:\Windows\System32\drivers\x.sys", r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Login Data", r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache\a"] {
            assert!(w.fs.exists(f), "{f}");
        }
        assert!(w.fs.exists(&format!(r"{T}\enlace\x.bin")) && !w.fs.exists(&format!(r"{T}\ok\a.bin")));
    }

    #[test]
    fn lo_que_cambia_entre_buscar_y_borrar_se_salta() {
        let w = world();
        for n in ["se-usa", "nuevo", "con-doc", "corre", "queda"] {
            w.fs.add_file(&format!(r"{T}\{n}\x.bin"), 5, ago(30));
        }
        let mut g = found(&w.p, JunkKind::UserTemp).remove(0);
        g.items.sort_by(|a, b| a.path.cmp(&b.path));
        w.fs.add_file(&format!(r"{T}\nuevo\hoy.bin"), 5, ago(0));
        w.fs.add_file(&format!(r"{T}\con-doc\tesis.pdf"), 5, ago(30));
        w.sys.procs.lock().unwrap().push(proc("x.exe", &format!(r"{T}\corre\x.exe")));
        w.reg.put(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\RunOnce", RegValue::sz("r", &format!(r"{T}\se-usa\x.bin")));
        let out = clean_all(&w.p, &[g]);
        assert_eq!((out.removed, out.skipped), (1, 4));
        assert!(!w.fs.exists(&format!(r"{T}\queda")) && w.fs.exists(&format!(r"{T}\corre\x.bin")) && w.fs.exists(&format!(r"{T}\con-doc\x.bin")));
    }

    #[test]
    fn se_puede_cancelar_entre_elementos() {
        let w = world();
        for n in ["a", "b", "c"] {
            w.fs.add_file(&format!(r"{T}\{n}\x.bin"), 5, ago(30));
        }
        let g = found(&w.p, JunkKind::UserTemp);
        let cancel = AtomicBool::new(false);
        let out = clean(&w.p, &g, &cancel, &|_| cancel.store(true, Ordering::Relaxed));
        assert_eq!((out.removed, out.freed), (1, 5));
        assert_eq!(w.fs.list_dir(T).len(), 2);
        assert_eq!(clean(&w.p, &g, &cancel, &|_| {}), CleanOutcome::default());
    }

    #[test]
    fn la_papelera_y_lo_demas_se_avisan_por_tipos() {
        let w = world();
        let seen = Mutex::new(Vec::new());
        find(&w.p, &|k| seen.lock().unwrap().push(k));
        assert_eq!(*seen.lock().unwrap(), KINDS);
    }

    #[test]
    fn fechas_rotas_no_hacen_saltar_a_nadie() {
        assert!(utc(UNIX_EPOCH - Duration::from_secs(11_644_473_600)).is_some());
        assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(86_400)).unwrap().timestamp(), 86_400);
        // En Windows una fecha tan lejana ni siquiera se puede escribir.
        assert!(UNIX_EPOCH.checked_add(Duration::from_secs(u64::MAX / 2)).is_none_or(|t| utc(t).is_none()));
        assert!(absolute("C:") && !absolute("") && !absolute(r"\\srv\x") && !absolute("Temp"));
    }

    #[test]
    fn la_demo_tiene_de_todo_y_se_limpia() {
        let p = crate::demo::demo_platform();
        let gs = find(&p, &|_| {});
        let kinds: Vec<_> = gs.iter().map(|g| g.kind).collect();
        for k in KINDS {
            assert!(kinds.contains(&k), "{k:?}");
        }
        let total: u64 = gs.iter().map(|g| g.bytes).sum();
        assert!((2 << 30..6 << 30).contains(&total), "{total}");
        let all: Vec<&str> = gs.iter().flat_map(|g| g.items.iter().map(|i| i.path.as_str())).collect();
        assert!(all.iter().all(|p| !p.contains("descarga-de-hoy") && !p.contains("build-cache")));
        let docs = gs.iter().find(|g| g.kind == JunkKind::TempDocuments).unwrap();
        assert!(docs.items.len() == 1 && docs.items[0].path.ends_with(".docx"));
        let discord = gs.iter().find(|g| g.app.as_deref() == Some("Discord")).unwrap();
        assert_eq!(discord.busy.as_deref(), Some("Discord"));
        let chrome = gs.iter().find(|g| g.app.as_deref() == Some("Chrome")).unwrap();
        assert!(chrome.busy.is_none() && chrome.items.len() == 4);
        let mut marked = gs.clone();
        marked.iter_mut().for_each(|g| g.selected = g.kind != JunkKind::TempDocuments);
        let out = clean_all(&p, &marked);
        // Discord está abierto en la demo: ni se toca ni cuenta como saltado.
        assert_eq!(out.skipped, 0);
        assert!(p.fs.exists(r"C:\Users\Ana\AppData\Roaming\discord\Cache\Cache_Data\data_3"));
        assert!(out.freed > 2 << 30);
        assert!(p.sys.recycle_bin().is_some_and(|b| b.bytes == 0));
        assert!(p.fs.exists(r"C:\Users\Ana\AppData\Local\Temp\descarga-de-hoy.tmp") && p.fs.exists(r"C:\Users\Ana\Documents\Facturas 2024.xlsx"));
        assert!(p.fs.exists(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Bookmarks"));
        assert!(p.fs.exists(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Service Worker\CacheStorage\a"));
    }
}
