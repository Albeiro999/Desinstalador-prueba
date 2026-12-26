//! Búsqueda de restos.
//!
//! Principio: **pruebas, no parecidos**. Un resto es de confianza alta solo si hay una
//! prueba directa (está en la carpeta del programa, un valor apunta a ella, un acceso
//! directo la abre...) o un nombre exacto y distintivo. Los parecidos quedan en media o
//! baja y no se marcan por defecto. Todo pasa después por las reglas de [`crate::safety`].

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use chrono::{DateTime, Utc};

use crate::model::*;
use crate::names::{self, NameKeys, NameMatch};
use crate::platform::{FsEntry, Platform};
use crate::signs::{At, Place, Signs, version_after};
use crate::{cmdline, lnk, personal, safety, startup, tasks, wait, winpath};

use Hive::{CurrentUser as HKCU, LocalMachine as HKLM};

/// Diferencia máxima (segundos) para considerar que algo se creó «a la vez» que el programa.
const TIME_WINDOW_SECS: i64 = 600;
/// Con esta diferencia como mucho parece del mismo instalador. Más allá, lo pudo crear cualquiera.
const SAME_MOMENT_SECS: i64 = 120;

mod traces;

/// Órdenes de un solo uso. Las de siempre están en [`startup::RUN_KEYS`], con su interruptor.
const RUN_ONCE: &[(Hive, &str)] = &[
    (HKCU, r"Software\Microsoft\Windows\CurrentVersion\RunOnce"),
    (HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce"),
    (HKLM, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"),
];

/// Todas las claves de arranque: rama, clave y dónde guarda Windows si está activado.
fn run_keys() -> impl Iterator<Item = (Hive, &'static str, Option<&'static str>)> {
    startup::RUN_KEYS.into_iter().map(|(h, k, a)| (h, k, Some(a))).chain(RUN_ONCE.iter().map(|(h, k)| (*h, *k, None)))
}

pub(crate) const APP_PATHS: &[(Hive, &str)] = &[
    (HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
    (HKLM, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths"),
    (HKCU, r"Software\Microsoft\Windows\CurrentVersion\App Paths"),
];

/// Programas que Windows recuerda haber abierto: los NOMBRES de valor son sus rutas.
pub(crate) const MEMORY_KEYS: [(Hive, &str); 4] = [
    (HKCU, r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache"),
    (HKCU, r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store"),
    (HKCU, r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"),
    (HKLM, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"),
];
/// Otras claves cuyos nombres de valor son rutas.
const PATH_NAMED_KEYS: [(Hive, &str); 2] = [
    (HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\Folders"),
    (HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs"),
];

pub(crate) const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";

pub(crate) const ENV_KEYS: &[(Hive, &str)] = &[
    (HKLM, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
    (HKCU, "Environment"),
];

/// Reglas del cortafuegos de Windows, una por valor: `v2.33|Action=Allow|Dir=In|App=C:\…\x.exe|Name=…|`.
pub(crate) const FIREWALL: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";

/// Nombre y programa de una regla del cortafuegos.
pub(crate) fn firewall_rule(data: &str) -> Option<(String, String)> {
    let field = |key: &str| data.split('|').find_map(|f| f.strip_prefix(key)).map(str::trim).filter(|s| !s.is_empty());
    let app = field("App=")?;
    // `@dll,-123` es un texto traducido de Windows.
    let name = field("Name=").filter(|n| !n.starts_with('@')).map_or_else(|| winpath::file_name(app), str::to_string);
    Some((name, app.to_string()))
}

/// Subclaves de `Software` que nunca se interpretan como fabricante o producto.
pub(crate) const SKIP_SOFTWARE: &[&str] =
    &["microsoft", "classes", "policies", "clients", "wow6432node", "registeredapplications", "odbc", "khronos"];

/// Clases del sistema en las que los programas añaden verbos y manejadores.
const SHELL_CLASSES: &[&str] =
    &["*", "Directory", r"Directory\Background", "Folder", "Drive", "AllFilesystemObjects", "DesktopBackground", "lnkfile"];
const HANDLER_KINDS: &[&str] =
    &["ContextMenuHandlers", "DragDropHandlers", "PropertySheetHandlers", "CopyHookHandlers", "ColumnHandlers"];

/// Clases de nivel superior que no son ProgIDs de programas.
const SKIP_CLASSES: &[&str] = &[
    "clsid", "typelib", "interface", "appid", "installer", "local settings", "wow6432node", "*", "directory",
    "folder", "drive", "allfilesystemobjects", "systemfileassociations", "mime", "applications", "desktopbackground",
    "lnkfile", "exefile", "dllfile", "unknown", "protocols", "media type", "mediafoundation", "directshow",
];

// ================================================================== Carpetas del programa

fn is_system_path(p: &Platform, path: &str) -> bool {
    !p.dirs.windows.is_empty() && winpath::is_within(path, &p.dirs.windows)
}

/// Quita comillas y el `,índice` final de un `DisplayIcon`.
pub(crate) fn strip_icon_index(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    match s.rfind(',') {
        Some(i) if s[i + 1..].trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => {
            s[..i].trim().trim_matches('"').to_string()
        }
        _ => s.to_string(),
    }
}

/// ¿Es una aplicación web de Chrome o Edge? Su orden de desinstalación es del navegador
/// (`chrome.exe --uninstall-app-id=<id>`), pero el programa no es el navegador.
pub fn is_browser_app(prog: &Program) -> bool {
    [&prog.uninstall_string, &prog.quiet_uninstall_string].into_iter().flatten().any(|c| c.to_ascii_lowercase().contains("--uninstall-app-id="))
}

/// `...\User Data\<perfil>\Web Applications\_crx_<id>` (o `...\<sitio>`), sacada del icono. La
/// carpeta del navegador nunca es de la aplicación web.
fn web_app_dir(p: &Platform, prog: &Program) -> Option<String> {
    let icon = winpath::clean(&strip_icon_index(&p.expand(prog.display_icon.as_deref()?)));
    let parts: Vec<&str> = icon.split('\\').collect();
    // Tras `Web Applications` tienen que venir la carpeta de la aplicación y, dentro, el icono.
    let i = parts.iter().position(|s| s.eq_ignore_ascii_case("Web Applications")).filter(|i| i + 2 < parts.len())?;
    let dir = winpath::clean(&parts[..=i + 1].join("\\"));
    (!winpath::has_short_name(&dir) && !is_system_path(p, &dir)).then_some(dir)
}

/// Ejecuta guiones de otros: su carpeta no es la del programa cuyo desinstalador abre.
fn is_interpreter(exe: &str) -> bool {
    let name = winpath::file_name(exe).to_ascii_lowercase();
    ["java", "javaw", "python", "pythonw", "py", "pyw", "node", "ruby", "rubyw", "perl", "wperl", "php", "dotnet", "mono", "autohotkey", "wish", "tclsh"]
        .contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// ¿La carpeta del desinstalador (o del icono) es del programa? No si es la de un intérprete, ni
/// si el programa dice estar en otro sitio y esta no lleva su nombre (el desinstalador común de
/// Adobe o de Autodesk). Una carpeta `{GUID}` es de un solo producto.
fn is_own_dir(keys: &NameKeys, home: Option<&str>, exe: &str, dir: &str) -> bool {
    let named = dir.split('\\').any(|s| keys.product_match(s) >= NameMatch::ExactShort);
    let guid = winpath::file_name(dir).starts_with('{');
    let near = home.is_none_or(|h| winpath::is_within(dir, h) || winpath::is_within(h, dir));
    named || (!is_interpreter(exe) && (guid || near))
}

/// Carpetas candidatas del programa (sin validar): instalación, carpeta del desinstalador y del icono.
/// Si lo declarado es la carpeta del fabricante y el producto está dentro, es la de dentro.
pub fn raw_anchor_dirs(p: &Platform, prog: &Program) -> Vec<String> {
    let keys = NameKeys::new(prog.search_name(), prog.publisher.as_deref());
    let d = &p.dirs;
    let roots = [&d.program_files, &d.program_files_x86, &d.local_app_data, &d.app_data, &d.program_data];
    let mut out: Vec<String> = Vec::new();
    for dir in declared_dirs(p, prog) {
        let leaf = winpath::file_name(&dir);
        let of_vendor = winpath::parent(&dir).is_some_and(|par| roots.iter().any(|r| winpath::eq(r, &par)))
            && keys.vendor_match(&leaf)
            && names::compact(&names::program_key(&leaf)) != keys.full;
        let inside: Vec<String> = if of_vendor {
            p.fs.list_dir(&dir).into_iter().filter(|e| e.is_dir && !e.is_link && keys.product_match(&e.name) >= NameMatch::ExactShort).map(|e| winpath::clean(&e.path)).collect()
        } else {
            Vec::new()
        };
        for x in if inside.is_empty() { vec![dir] } else { inside } {
            if !out.iter().any(|o| winpath::eq(o, &x)) {
                out.push(x);
            }
        }
    }
    out
}

/// Las carpetas tal y como las dice el programa, sin la de un desinstalador que no es suyo.
fn declared_dirs(p: &Platform, prog: &Program) -> Vec<String> {
    said_dirs(p, prog, false)
}

/// Las carpetas que le hacen falta a un programa: las que dice y siempre la de su desinstalador,
/// aunque sea uno común (Adobe, Autodesk, Battle.net). Para proteger lo de los demás se usan estas.
pub(crate) fn needed_dirs(p: &Platform, prog: &Program) -> Vec<String> {
    said_dirs(p, prog, true)
}

fn said_dirs(p: &Platform, prog: &Program, all: bool) -> Vec<String> {
    fn push_dir(dirs: &mut Vec<String>, d: String) {
        let d = winpath::clean(&d);
        // Una ruta relativa («Portal») no es ninguna carpeta: se parecería a cualquiera.
        let absolute = d.as_bytes().get(1..3) == Some(b":\\") || d.starts_with("\\\\");
        if absolute && winpath::depth(&d) >= 1 && !dirs.iter().any(|x| winpath::eq(x, &d)) {
            dirs.push(d);
        }
    }
    let mut dirs: Vec<String> = Vec::new();
    let push = push_dir;
    if prog.is_store() {
        return dirs;
    }
    if is_browser_app(prog) {
        if let Some(d) = web_app_dir(p, prog) {
            push(&mut dirs, d);
        }
        return dirs;
    }
    if let Some(loc) = prog.install_location.as_deref().filter(|s| !s.trim().is_empty()) {
        push(&mut dirs, p.expand_path(loc));
    }
    let keys = NameKeys::new(prog.search_name(), prog.publisher.as_deref());
    let home = dirs.first().cloned();
    let cmd = prog.uninstall_string.as_ref().or(prog.quiet_uninstall_string.as_ref());
    if let Some(cmd) = cmd {
        let expanded = p.expand(cmd);
        // Juegos desinstalados por su lanzador (steam://...): el ejecutable es del lanzador.
        if !expanded.contains("://")
            && let Some((exe, _)) = cmdline::split_command(&expanded, &|s| cmdline::is_file(p, s))
            && !is_system_path(p, &exe)
            && let Some(dir) = winpath::parent(&exe)
            && (all || is_own_dir(&keys, home.as_deref(), &exe, &winpath::clean(&dir))) {
            push(&mut dirs, dir);
        }
    }
    if prog.install_location.as_deref().is_none_or(|s| s.trim().is_empty())
        && let Some(icon) = &prog.display_icon {
        let path = strip_icon_index(&p.expand(icon));
        let ext = winpath::extension(&path).unwrap_or_default();
        if ["exe", "dll", "ico"].contains(&ext.as_str()) && !is_system_path(p, &path)
            && let Some(dir) = winpath::parent(&path)
            && is_own_dir(&keys, None, &path, &winpath::clean(&dir)) {
            push(&mut dirs, dir);
        }
    }
    // Nombres cortos (`C:\PROGRA~1\Foo`): a la forma larga, o fuera si no se puede saber.
    let mut dirs: Vec<String> = dirs
        .into_iter()
        .filter_map(|d| {
            if !winpath::has_short_name(&d) {
                return Some(d);
            }
            p.fs.long_path(&d).filter(|l| !winpath::has_short_name(l)).map(|l| winpath::clean(&l))
        })
        .collect();
    // `...\Programa\bin` o `...\Programa\uninstall`: la carpeta del programa es la de arriba,
    // pero solo si está donde se instalan los programas o se llama como el programa
    // (`C:\Users\Ana\proyecto\bin` no convierte el proyecto en carpeta del programa).
    let generic_leaf = ["bin", "uninstall", "uninst", "uninstaller", "_uninstall", "x64", "x86", "program"];
    let parents: Vec<String> = dirs
        .iter()
        .filter(|d| generic_leaf.contains(&winpath::file_name(d).to_lowercase().as_str()))
        .filter_map(|d| winpath::parent(d))
        .filter(|par| {
            let name = winpath::file_name(par);
            in_install_root(p, par) || keys.product_match(&name) >= NameMatch::ExactShort || keys.vendor_match(&name)
        })
        .collect();
    for d in parents {
        push(&mut dirs, d);
    }
    dirs
}

/// ¿Está donde Windows instala los programas (Program Files, AppData, ProgramData)?
fn in_install_root(p: &Platform, path: &str) -> bool {
    let d = &p.dirs;
    [&d.program_files, &d.program_files_x86, &d.local_app_data, &d.app_data, &d.program_data]
        .iter()
        .any(|r| !r.is_empty() && winpath::is_strictly_within(path, r))
}

/// Carpetas de los demás programas: (ruta normalizada, nombre del programa).
pub fn other_program_dirs(p: &Platform, prog: &Program, all: &[Program]) -> Vec<(String, String)> {
    all.iter()
        .filter(|o| o.id != prog.id)
        .flat_map(|o| needed_dirs(p, o).into_iter().map(|d| (winpath::norm(&d), o.name.clone())))
        .collect()
}

/// Como [`validate_anchor_dirs`], con las carpetas de los demás ya calculadas.
pub fn validate_with(p: &Platform, prog: &Program, dirs: &[String], others: &[(String, String)]) -> Vec<String> {
    let mut ok: Vec<String> =
        dirs.iter().filter(|d| safety::validate_anchor(p, d, prog, others).is_ok()).cloned().collect();
    // Quédate con las más externas.
    ok.sort_by_key(|d| d.len());
    let mut out: Vec<String> = Vec::new();
    for d in ok {
        if !out.iter().any(|o| winpath::is_within(&d, o)) {
            out.push(d);
        }
    }
    out
}

/// Carpetas del programa que es seguro usar como referencia.
pub fn validate_anchor_dirs(p: &Platform, prog: &Program, dirs: &[String], all: &[Program]) -> Vec<String> {
    validate_with(p, prog, dirs, &other_program_dirs(p, prog, all))
}

/// Lo que hay que recordar ANTES de ejecutar el desinstalador.
pub fn prepare(p: &Platform, prog: &Program) -> Anchors {
    let dirs = raw_anchor_dirs(p, prog);
    let mut aliases = Vec::new();
    for d in &dirs {
        if p.fs.exists(d)
            && let Some(short) = p.sys.short_path(d)
            && !winpath::eq(&short, d) {
            aliases.push((d.clone(), winpath::clean(&short)));
        }
    }
    let created = dirs.iter().find_map(|d| p.fs.stat(d).and_then(|e| e.created).map(|c| (d.clone(), DateTime::<Utc>::from(c))));
    let (dir_created_for, dir_created) = match created {
        Some((d, c)) => (Some(d), Some(c)),
        None => (None, None),
    };
    Anchors {
        dir_created,
        dir_created_for,
        msi_product_code: prog.msi_product_code.clone(),
        uninstall_key: prog.registry_key.clone(),
        store_family: prog.store.as_ref().map(|s| s.family_name.clone()),
        size_before: 0,
        measured: Vec::new(),
        unseen: None,
        guests: Vec::new(),
        yours: None,
        startup: startup_states(p, &dirs),
        exes: traces::executables(p, &dirs, 5_000).0,
        dirs,
        aliases,
    }
}

/// Dónde guarda Windows si está activado lo que arranca desde estas carpetas.
fn startup_states(p: &Platform, dirs: &[String]) -> Vec<(Hive, String, String)> {
    let dirs: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).collect();
    let ours = |text: &str| {
        let t = winpath::norm_text(&p.expand(text));
        dirs.iter().any(|d| winpath::text_references(&t, d))
    };
    let mut out = Vec::new();
    for (hive, key, approved) in startup::RUN_KEYS {
        for v in p.reg.values(hive, key) {
            if v.as_string().is_some_and(|s| ours(&s)) {
                out.push((hive, approved.to_string(), v.name));
            }
        }
    }
    for (common, menu) in [(false, &p.dirs.start_menu), (true, &p.dirs.common_start_menu)] {
        for e in p.fs.list_dir(&winpath::join(menu, "Startup")) {
            if startup::shortcut(p, &e).1.is_some_and(|exe| ours(&exe)) {
                out.push((startup::folder_hive(common), startup::folder_approved(common).to_string(), e.name));
            }
        }
    }
    out
}

// ================================================================== Arranque automático

/// Textos (normalizados) de todo lo que arranca con Windows: Run, servicios automáticos y
/// tareas al iniciar sesión o al arrancar.
pub fn autostart_texts(p: &Platform) -> Vec<String> {
    let mut out = Vec::new();
    for (hive, path, _) in run_keys() {
        for v in p.reg.values(hive, path) {
            if let Some(s) = v.as_string() {
                out.push(winpath::norm_text(&p.expand(&s)));
            }
        }
    }
    let base = SERVICES;
    for name in p.reg.subkeys(HKLM, base) {
        let kp = format!(r"{base}\{name}");
        let start = p.reg.value(HKLM, &kp, "Start").and_then(|v| v.as_u32()).unwrap_or(4);
        if start <= 2
            && let Some(img) = p.reg.string(HKLM, &kp, "ImagePath") {
            out.push(winpath::norm_text(&service_image(p, &img)));
        }
    }
    for t in tasks::list_tasks(p) {
        if t.runs_at_logon_or_boot {
            out.extend(t.commands.iter().map(|c| winpath::norm_text(c)));
        }
    }
    out
}

/// ¿Algo de estas carpetas arranca con Windows? (`texts` de [`autostart_texts`]).
pub fn references_any(texts: &[String], dirs: &[String]) -> bool {
    let norms: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).collect();
    texts.iter().any(|t| norms.iter().any(|d| winpath::text_references(t, d)))
}

pub fn has_autostart(p: &Platform, dirs: &[String]) -> bool {
    !dirs.is_empty() && references_any(&autostart_texts(p), dirs)
}

/// Ruta del ejecutable de un servicio: expande variables, quita `\??\` y resuelve `system32\...`.
pub(crate) fn service_image(p: &Platform, image: &str) -> String {
    let mut s = p.expand(image).trim().to_string();
    if let Some(rest) = s.strip_prefix(r"\??\") {
        s = rest.to_string();
    }
    let lower = s.to_lowercase();
    if lower.starts_with(r"system32\") || lower.starts_with(r"\systemroot\") {
        let rest = s.trim_start_matches('\\');
        let rest = rest.strip_prefix("SystemRoot\\").or_else(|| rest.strip_prefix("systemroot\\")).unwrap_or(rest);
        s = winpath::join(&p.dirs.windows, rest);
    }
    s
}

// ================================================================== Búsqueda

/// Lo que vale un nombre como prueba.
struct Weight {
    conf: Confidence,
    ev: Evidence,
    name: NameMatch,
    /// Por el nombre de su carpeta o de su ejecutable.
    own: bool,
}

struct Ctx<'a> {
    p: &'a Platform,
    progress: &'a dyn Fn(ScanEvent),
    prog: &'a Program,
    anchors: &'a Anchors,
    keys: NameKeys,
    /// Carpetas válidas del programa (formas largas).
    dirs: Vec<String>,
    /// Normalizadas, incluidas las formas cortas.
    dir_norms: Vec<String>,
    others: &'a [Program],
    other_dirs: Vec<(String, String)>,
    other_keys: Vec<(NameKeys, String)>,
    /// Los otros nombres con los que guarda lo suyo, y los de los demás.
    signs: Signs,
    other_signs: Vec<(Signs, String)>,
    items: Vec<Leftover>,
    excluded: Vec<Excluded>,
    seen: HashMap<Target, usize>,
    /// Carpetas y claves de fabricante: se borran solo si quedan vacías.
    vendor_dirs: Vec<String>,
    vendor_keys: Vec<(Hive, String)>,
    start_menu_dirs: Vec<String>,
    /// CLSID y ProgID (en minúsculas) del programa.
    clsids: HashSet<String>,
    progids: HashSet<String>,
}

impl<'a> Ctx<'a> {
    fn new(p: &'a Platform, prog: &'a Program, anchors: &'a Anchors, others: &'a [Program], progress: &'a dyn Fn(ScanEvent)) -> Self {
        let mut keys = NameKeys::new(prog.search_name(), prog.publisher.as_deref());
        if prog.is_store() {
            // Lo suyo está en su paquete: la carpeta «Realtek» no es de «Realtek Audio Console»,
            // sino del controlador, que no sale en la lista.
            (keys.name_is_brand, keys.first_word) = (false, String::new());
        }
        let other_dirs = other_program_dirs(p, prog, others);
        let mut raw = anchors.dirs.clone();
        if raw.is_empty() {
            raw = raw_anchor_dirs(p, prog);
        }
        let other_keys: Vec<(NameKeys, String)> = others
            .iter()
            .filter(|o| o.id != prog.id)
            .map(|o| (NameKeys::new(o.search_name(), o.publisher.as_deref()), o.name.clone()))
            .collect();
        // Una carpeta que contiene la de otro programa instalado no es «del programa».
        let dirs: Vec<String> = validate_with(p, prog, &raw, &other_dirs)
            .into_iter()
            .filter(|d| safety::contains_other_program(p, d, &other_keys, &other_dirs).is_none())
            .collect();
        let inside = |d: &str| other_dirs.iter().any(|(o, _)| winpath::is_strictly_within(d, o));
        let signs = Signs::new(p, prog, &dirs, &inside);
        let sign = |o: &Program| {
            let theirs: Vec<String> = other_dirs.iter().filter(|(_, n)| *n == o.name).map(|(d, _)| d.clone()).collect();
            (Signs::new(p, o, &theirs, &inside), o.name.clone())
        };
        let other_signs = others.iter().filter(|o| o.id != prog.id).map(sign).collect();
        let mut dir_norms: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).collect();
        for (long, short) in &anchors.aliases {
            if dirs.iter().any(|d| winpath::eq(d, long)) {
                dir_norms.push(winpath::norm(short));
            }
        }
        Self {
            p,
            progress,
            prog,
            anchors,
            keys,
            dirs,
            dir_norms,
            others,
            other_dirs,
            other_keys,
            signs,
            other_signs,
            items: Vec::new(),
            excluded: Vec::new(),
            seen: HashMap::new(),
            vendor_dirs: Vec::new(),
            vendor_keys: Vec::new(),
            start_menu_dirs: Vec::new(),
            clsids: HashSet::new(),
            progids: HashSet::new(),
        }
    }

    /// ¿El texto (dato del registro, comando) menciona alguna carpeta del programa?
    fn refs(&self, text: &str) -> bool {
        if text.is_empty() || self.dir_norms.is_empty() {
            return false;
        }
        let t = winpath::norm_text(&self.p.expand(text));
        self.dir_norms.iter().any(|d| winpath::text_references(&t, d))
    }

    /// ¿La ruta está dentro de una carpeta del programa?
    fn in_anchor(&self, path: &str) -> bool {
        let n = winpath::norm(&self.p.expand(path));
        self.dir_norms.iter().any(|d| winpath::within_norm(&n, d))
    }

    fn add(&mut self, kind: LeftoverKind, target: Target, conf: Confidence, ev: Evidence) {
        if let Some(&i) = self.seen.get(&target) {
            let it = &mut self.items[i];
            if !it.evidence.contains(&ev) {
                it.evidence.push(ev);
            }
            it.confidence = it.confidence.max(conf);
            return;
        }
        (self.progress)(ScanEvent::Found { kind, location: &target.location() });
        self.seen.insert(target.clone(), self.items.len());
        self.items.push(Leftover { id: 0, kind, target, confidence: conf, evidence: vec![ev], size: 0, user_data: false, personal: None, selected: false, owner: None });
    }

    fn exclude(&mut self, location: String, reason: ExcludeReason) {
        if !self.excluded.iter().any(|e| e.location == location) {
            self.excluded.push(Excluded { location, reason });
        }
    }

    /// Dentro de la carpeta del fabricante: ¿basta el nombre para marcarlo? El nombre entero sí; la
    /// primera palabra sola (`Google\Chrome` al quitar Chrome Remote Desktop) solo si así se llama
    /// además una carpeta del programa (`VideoLAN\VLC`).
    fn vendor_child_confidence(&self, name: &str) -> Confidence {
        let f = names::compact(&names::program_key(name));
        let own = self.dirs.iter().any(|d| names::compact(&names::program_key(&winpath::file_name(d))) == f);
        if own || self.keys.whole_match(name) { Confidence::High } else { Confidence::Medium }
    }

    /// Otro programa instalado con un nombre que encaja igual o mejor con esta carpeta/clave.
    /// `siblings` son los nombres que tiene al lado: si la beta instalada tiene ahí la suya
    /// (`Google\Chrome Beta`), la otra (`Google\Chrome`) no es de ella.
    fn name_owner(&self, name: &str, ours: NameMatch, siblings: &dyn Fn() -> Vec<String>) -> Option<String> {
        let has_its_own = |k: &NameKeys| {
            k.preview && !self.keys.preview && !names::is_preview(name) && siblings().iter().any(|s| names::is_preview(s) && k.product_match(s) >= NameMatch::ExactShort)
        };
        self.other_keys
            .iter()
            .find(|(k, _)| {
                let theirs = k.product_match(name);
                theirs >= NameMatch::ExactShort && theirs >= ours && !has_its_own(k)
            })
            .map(|(_, n)| n.clone())
    }

    /// ¿Se llama como su carpeta o su ejecutable (`LGHUB`, de «Logitech G HUB»)? Si es el nombre del
    /// fabricante, solo vale si no hay nada más suyo instalado.
    fn own_name(&self, name: &str) -> Option<Evidence> {
        let alone = || self.keys.name_is_brand && self.vendor_shared(name).is_none();
        self.signs.own(name).filter(|_| !self.keys.vendor_match(name) || alone()).cloned()
    }

    /// Lo mismo, dentro de la carpeta (o clave) de un fabricante.
    fn own_child(&self, vendor: &str, name: &str) -> bool {
        self.signs.pair(vendor, name) || ((self.keys.vendor_match(vendor) || self.signs.vendor(vendor)) && self.signs.own(name).is_some())
    }

    /// Otro programa instalado que guarda lo suyo con ese nombre.
    fn sign_owner(&self, vendor: Option<&str>, name: &str) -> Option<String> {
        self.other_signs.iter().find(|(s, _)| vendor.map_or_else(|| s.own(name).is_some(), |v| s.pair(v, name))).map(|(_, n)| n.clone())
    }

    fn names_beside(&self, path: &str) -> Vec<String> {
        winpath::parent(path).map(|d| self.p.fs.list_dir(&d).into_iter().map(|e| e.name).collect()).unwrap_or_default()
    }

    /// ¿Otro programa instalado es del mismo fabricante que esta carpeta?
    fn vendor_shared(&self, name: &str) -> Option<String> {
        self.other_keys.iter().find(|(k, _)| k.vendor_match(name)).map(|(_, n)| n.clone())
    }

    /// Otro programa con el que choca una ruta: su carpeta está dentro de la ruta (borrarla
    /// lo rompería) o, si la ruta no es nuestra, la ruta está dentro de su carpeta.
    /// Un juego de Steam vive dentro de la carpeta de Steam: su propia carpeta sí es nuestra.
    fn path_owner(&self, path: &str) -> Option<String> {
        let n = winpath::norm(path);
        let ours = self.in_anchor(path);
        self.other_dirs
            .iter()
            .find(|(od, _)| winpath::within_norm(od, &n) || (!ours && winpath::within_norm(&n, od)))
            .map(|(_, name)| name.clone())
    }

    // -------------------------------------------------------------- Archivos

    fn scan_files(&mut self) {
        // 1. Las carpetas del programa, si siguen existiendo. Fuera de las ubicaciones normales
        //    (D:\Cosas) y sin el nombre del programa, solo confianza media: puede haber de todo.
        for d in self.dirs.clone() {
            if let Some(e) = self.p.fs.stat(&d)
                && e.is_dir {
                let name = winpath::file_name(&d);
                let named = self.keys.product_match(&name) >= NameMatch::ExactShort || self.keys.vendor_match(&name);
                let conf = if in_install_root(self.p, &d) || named { Confidence::High } else { Confidence::Medium };
                self.add(LeftoverKind::Folder, Target::Path { path: e.path, is_dir: true }, conf, Evidence::IsInstallDir);
            }
        }
        // 2. Por nombre en las ubicaciones típicas.
        let d = self.p.dirs.clone();
        let programs_dir = if d.local_app_data.is_empty() { String::new() } else { winpath::join(&d.local_app_data, "Programs") };
        let roots = [
            &d.program_files, &d.program_files_x86, &d.common_files, &d.common_files_x86, &d.program_data,
            &d.app_data, &d.local_app_data, &d.local_low, &programs_dir, &d.temp,
        ];
        for root in roots {
            if root.is_empty() {
                continue;
            }
            for e in self.p.fs.list_dir(root) {
                if e.is_dir && !e.is_link {
                    let name = e.name.clone();
                    self.consider_folder(&e, &name, Confidence::High);
                }
            }
        }
        // Carpetas ocultas del perfil: C:\Users\Ana\.vscode
        if !d.user_profile.is_empty() {
            for e in self.p.fs.list_dir(&d.user_profile) {
                if e.is_dir && !e.is_link && e.name.starts_with('.') {
                    let name = e.name.trim_start_matches('.').to_string();
                    self.consider_folder(&e, &name, Confidence::High);
                }
            }
        }
        // Documentos: datos del usuario. Como mucho, confianza media.
        if !d.documents.is_empty() {
            for e in self.p.fs.list_dir(&d.documents) {
                if e.is_dir && !e.is_link {
                    let name = e.name.clone();
                    self.consider_folder(&e, &name, Confidence::Medium);
                }
            }
        }
        // Las partidas, si las guarda donde casi todos los juegos.
        for (home, folder) in [(&d.documents, "My Games"), (&d.user_profile, "Saved Games")] {
            if home.is_empty() {
                continue;
            }
            for e in self.p.fs.list_dir(&winpath::join(home, folder)) {
                if e.is_dir && !e.is_link {
                    let name = e.name.clone();
                    self.consider_folder(&e, &name, Confidence::Medium);
                }
            }
        }
        // 3. Microsoft Store: datos del paquete.
        if let Some(fam) = &self.anchors.store_family
            && !d.local_app_data.is_empty() {
            let path = winpath::join(&winpath::join(&d.local_app_data, "Packages"), fam);
            if self.p.fs.exists(&path) {
                self.add(LeftoverKind::Folder, Target::Path { path, is_dir: true }, Confidence::High, Evidence::StoreFamily { family: fam.clone() });
            }
        }
    }

    /// Una carpeta de primer nivel: ¿es el producto, el fabricante o nada?
    /// `cap` limita la confianza (Documentos nunca pasa de media).
    fn consider_folder(&mut self, e: &FsEntry, name: &str, cap: Confidence) {
        if self.in_anchor(&e.path) || self.signs.is_not_its(&e.path) {
            return;
        }
        // Se sabe que otros también la usan: por mucho que se llame igual, no se marca sola.
        let cap = if self.signs.keeps(&e.path) == Some(true) { cap.min(Confidence::Medium) } else { cap };
        let Some(m) = self.weigh(None, name) else {
            if self.keys.vendor_match(name) || self.signs.vendor(name) {
                self.consider_vendor(e, name, cap);
            }
            return;
        };
        let keeper = || self.other_signs.iter().find(|(s, _)| s.keeps(&e.path).is_some()).map(|(_, n)| n.clone());
        if let Some(owner) = self.owner(None, name, &m, &|| self.names_beside(&e.path)).or_else(keeper) {
            self.exclude(e.path.clone(), ExcludeReason::SharedWith { program: owner });
            return;
        }
        self.add(LeftoverKind::Folder, Target::Path { path: e.path.clone(), is_dir: true }, m.conf.min(cap), m.ev);
    }

    /// Lo que dice un nombre: el del programa, el de su carpeta o el de su ejecutable. `vendor`: la
    /// carpeta o clave del fabricante en la que está.
    fn weigh(&self, vendor: Option<&str>, name: &str) -> Option<Weight> {
        let m = self.keys.product_match(name);
        let exact = || Evidence::ExactName { name: name.to_string() };
        let own = vendor.is_some_and(|v| self.own_child(v, name));
        // Si del fabricante solo se sabe que está en la ruta de su carpeta, el nombre tiene que ser justo ese.
        if vendor.is_some_and(|v| !own && !self.keys.vendor_match(v)) {
            return None;
        }
        let (conf, ev, own) = match vendor {
            Some(v) if own || m >= NameMatch::ExactShort => {
                let conf = if own { Confidence::High } else { self.vendor_child_confidence(name) };
                (conf, Evidence::VendorAndProduct { vendor: v.to_string(), product: name.to_string() }, own)
            }
            None if m == NameMatch::Exact => (Confidence::High, exact(), false),
            None if self.own_name(name).is_some() => (Confidence::High, self.own_name(name)?, true),
            None if m == NameMatch::ExactShort => (Confidence::Medium, exact(), false),
            _ if m == NameMatch::Partial => (Confidence::Low, Evidence::PartialName { name: name.to_string() }, false),
            _ => return None,
        };
        // Si se llama como su carpeta, vale tanto como su nombre entero.
        Some(Weight { conf, ev, name: if own { m.max(NameMatch::Exact) } else { m }, own })
    }

    /// Otro programa instalado que lo reclama con la misma razón o más.
    fn owner(&self, vendor: Option<&str>, name: &str, m: &Weight, siblings: &dyn Fn() -> Vec<String>) -> Option<String> {
        let alike = m.name == NameMatch::Partial;
        self.name_owner(name, m.name, siblings).or_else(|| if m.own { self.sign_owner(vendor, name) } else { None }).or_else(|| if alike { self.vendor_shared(name) } else { None })
    }

    fn consider_vendor(&mut self, e: &FsEntry, name: &str, cap: Confidence) {
        // Carpeta del fabricante: buscar el producto dentro.
        let vendor = name.to_string();
        let mut found = 0;
        for c in self.p.fs.list_dir(&e.path) {
            if c.is_link || self.in_anchor(&c.path) {
                if self.in_anchor(&c.path) {
                    found += 1;
                }
                continue;
            }
            let Some(m) = self.weigh(Some(name), &c.name).filter(|m| c.is_dir || m.conf > Confidence::Low) else { continue };
            if let Some(owner) = self.owner(Some(name), &c.name, &m, &|| self.names_beside(&c.path)) {
                self.exclude(c.path.clone(), ExcludeReason::SharedWith { program: owner });
                continue;
            }
            if m.conf == Confidence::Low {
                self.add(LeftoverKind::Folder, Target::Path { path: c.path.clone(), is_dir: true }, m.conf, m.ev);
                continue;
            }
            let kind = if c.is_dir { LeftoverKind::Folder } else { LeftoverKind::File };
            self.add(kind, Target::Path { path: c.path.clone(), is_dir: c.is_dir }, m.conf.min(cap), m.ev);
            found += 1;
        }
        if found == 0 && self.keys.vendor_match(name) && self.keys.name_is_brand && self.vendor_shared(name).is_none() {
            // «Zoom» de Zoom Video Communications: la carpeta del fabricante es la del producto.
            let ev = Evidence::VendorAndProduct { vendor: vendor.clone(), product: self.prog.name.clone() };
            self.add(LeftoverKind::Folder, Target::Path { path: e.path.clone(), is_dir: true }, Confidence::Medium.min(cap), ev);
        } else {
            self.vendor_dirs.push(e.path.clone());
        }
    }

    /// Carpetas creadas a la vez que el programa (instaladores que dejan compañía).
    fn scan_time_correlated(&mut self) {
        let Some(t0) = self.anchors.dir_created else { return };
        // La fecha solo sirve si es de una carpeta del programa que ha pasado las reglas
        // (no de Documentos ni de una carpeta compartida).
        let valid = match &self.anchors.dir_created_for {
            Some(d) => self.dirs.iter().any(|x| winpath::eq(x, d)),
            None => !self.dirs.is_empty(),
        };
        if !valid {
            return;
        }
        let d = self.p.dirs.clone();
        let roots = [
            &d.program_data, &d.app_data, &d.local_app_data, &d.local_low, &d.common_files, &d.common_files_x86,
            &d.program_files, &d.program_files_x86,
        ];
        for root in roots {
            if root.is_empty() {
                continue;
            }
            let cands: Vec<(FsEntry, i64)> = self
                .p
                .fs
                .list_dir(root)
                .into_iter()
                .filter(|e| e.is_dir && !e.is_link)
                .filter_map(|e| {
                    let c = DateTime::<Utc>::from(e.created?);
                    let delta = (c - t0).num_seconds();
                    (delta.abs() <= TIME_WINDOW_SECS).then_some((e, delta))
                })
                .collect();
            // Muchas carpetas a la vez = instalación de Windows o restauración: no es una prueba.
            if cands.len() > 6 {
                continue;
            }
            for (e, delta) in cands {
                let covered = self.items.iter().any(|it| match &it.target {
                    Target::Path { path, .. } => winpath::is_within(&e.path, path) || winpath::is_within(path, &e.path),
                    _ => false,
                });
                if covered || self.in_anchor(&e.path) || safety::is_protected_path(self.p, &e.path) {
                    continue;
                }
                if self.path_owner(&e.path).is_some()
                    || self.other_keys.iter().any(|(k, _)| k.product_match(&e.name) >= NameMatch::ExactShort || k.vendor_match(&e.name))
                    || safety::contains_other_program(self.p, &e.path, &self.other_keys, &self.other_dirs).is_some()
                {
                    continue;
                }
                let key = names::program_key(&e.name);
                if !names::is_distinctive(&key) || self.keys.vendor_match(&e.name) {
                    continue;
                }
                let conf = if delta.abs() <= SAME_MOMENT_SECS { Confidence::Medium } else { Confidence::Low };
                self.add(LeftoverKind::Folder, Target::Path { path: e.path.clone(), is_dir: true }, conf, Evidence::CreatedWithInstall { delta_secs: delta });
            }
        }
    }

    // -------------------------------------------------------------- Accesos directos

    fn scan_shortcuts(&mut self) {
        let d = self.p.dirs.clone();
        let quick_launch = if d.app_data.is_empty() {
            String::new()
        } else {
            winpath::join(&d.app_data, r"Microsoft\Internet Explorer\Quick Launch")
        };
        let roots = [(&d.start_menu, 4), (&d.common_start_menu, 4), (&d.desktop, 0), (&d.public_desktop, 0), (&quick_launch, 3)];
        let msi = self.anchors.msi_product_code.as_ref().map(|c| c.to_lowercase());
        for (root, max_depth) in roots {
            if root.is_empty() {
                continue;
            }
            let mut stack = vec![(root.clone(), 0usize)];
            while let Some((dir, depth)) = stack.pop() {
                for e in self.p.fs.list_dir(&dir) {
                    if e.is_link {
                        continue;
                    }
                    if e.is_dir {
                        if depth < max_depth {
                            stack.push((e.path.clone(), depth + 1));
                        }
                        continue;
                    }
                    match winpath::extension(&e.name).as_deref() {
                        Some("lnk") => self.consider_shortcut(&e, msi.as_deref()),
                        Some("url") => self.consider_url(&e),
                        _ => {}
                    }
                }
            }
        }
        // Carpetas del menú Inicio que se quedan vacías.
        for sm in [&d.start_menu, &d.common_start_menu] {
            if sm.is_empty() {
                continue;
            }
            for e in self.p.fs.list_dir(sm) {
                if e.is_dir && !e.is_link {
                    self.start_menu_dirs.push(e.path.clone());
                }
            }
        }
    }

    fn consider_shortcut(&mut self, e: &FsEntry, msi: Option<&str>) {
        let Some(link) = lnk::read(self.p, &e.path) else { return };
        let target = Target::Path { path: e.path.clone(), is_dir: false };
        if let (Some(app), Some(mine)) = (&link.app, &self.prog.store) {
            if app.eq_ignore_ascii_case(&mine.family_name) {
                self.add(LeftoverKind::Shortcut, target, Confidence::High, Evidence::ShortcutTarget { target: self.prog.name.clone() });
            }
            return;
        }
        // Si abre otro programa que está ahí, la carpeta de trabajo o el icono no bastan.
        let opens: Vec<String> = [&link.target, &link.env_target].into_iter().flatten().map(|t| self.p.expand_path(t)).collect();
        let other = opens.iter().any(|t| !self.in_anchor(t) && !is_system_path(self.p, t) && !is_interpreter(t) && cmdline::is_file(self.p, t));
        for path in link.paths() {
            if self.in_anchor(&path) {
                let conf = if other { Confidence::Medium } else { Confidence::High };
                self.add(LeftoverKind::Shortcut, target, conf, Evidence::ShortcutTarget { target: path });
                return;
            }
        }
        // Accesos de Windows Installer («anunciados»): el icono vive en C:\Windows\Installer\{código}.
        if let (Some(code), Some(icon)) = (msi, link.icon_location.as_ref())
            && icon.to_lowercase().contains(code) {
            self.add(LeftoverKind::Shortcut, target, Confidence::High, Evidence::MsiProductCode { code: code.to_uppercase() });
            return;
        }
        // Acceso roto con el nombre del programa.
        let stem = winpath::file_name(&e.name);
        let stem = stem.strip_suffix(".lnk").or_else(|| stem.strip_suffix(".LNK")).unwrap_or(&stem).to_string();
        let m = self.keys.product_match(&stem);
        if m >= NameMatch::ExactShort && self.name_owner(&stem, m, &|| self.names_beside(&e.path)).is_none()
            && let Some(t) = link.target.as_ref().or(link.env_target.as_ref()) {
            let t = self.p.expand_path(t);
            if !self.p.fs.exists(&t) {
                self.add(LeftoverKind::Shortcut, target, Confidence::Medium, Evidence::ShortcutTarget { target: t });
            }
        }
    }

    /// El icono de un juego: lo dice su número (`steam://rungameid/730`), o usa el dibujo del
    /// programa y no es de otro juego que sigue aquí. Un enlace a una web lo pudo guardar el
    /// usuario: no se mira.
    fn consider_url(&mut self, e: &FsEntry) {
        let Some(link) = lnk::read_url(self.p, &e.path).filter(|l| wait::launcher_url(&l.url).is_some()) else { return };
        let game = wait::launcher_game(&link.url);
        let same = |prog: &Program| game.is_some() && wait::game_of(prog) == game;
        if same(self.prog) || (link.icon.is_some_and(|i| self.in_anchor(&i)) && !self.others.iter().any(same)) {
            self.add(LeftoverKind::Shortcut, Target::Path { path: e.path.clone(), is_dir: false }, Confidence::High, Evidence::ShortcutTarget { target: link.url });
        }
    }

    // -------------------------------------------------------------- Registro

    fn scan_registry_names(&mut self) {
        for (hive, base) in [(HKCU, "Software"), (HKLM, "SOFTWARE"), (HKLM, r"SOFTWARE\WOW6432Node")] {
            for sub in self.p.reg.subkeys(hive, base) {
                if SKIP_SOFTWARE.contains(&sub.to_lowercase().as_str()) {
                    continue;
                }
                let path = format!(r"{base}\{sub}");
                if let Some(m) = self.weigh(None, &sub) {
                    if let Some(owner) = self.owner(None, &sub, &m, &|| self.p.reg.subkeys(hive, base)) {
                        self.exclude(format!(r"{}\{path}", hive.short()), ExcludeReason::SharedWith { program: owner });
                        continue;
                    }
                    self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path }, m.conf, m.ev);
                    continue;
                }
                let maker = self.keys.vendor_match(&sub);
                if !maker && !self.signs.vendor(&sub) {
                    continue;
                }
                let mut found = 0;
                for child in self.p.reg.subkeys(hive, &path) {
                    let cpath = format!(r"{path}\{child}");
                    if let Some(m) = self.weigh(Some(&sub), &child) {
                        if let Some(owner) = self.owner(Some(&sub), &child, &m, &|| self.p.reg.subkeys(hive, &path)) {
                            self.exclude(format!(r"{}\{cpath}", hive.short()), ExcludeReason::SharedWith { program: owner });
                            continue;
                        }
                        found += usize::from(m.conf > Confidence::Low);
                        self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path: cpath }, m.conf, m.ev);
                    } else if self.key_tree_refs(hive, &cpath, 3) && self.key_tree_other(hive, &cpath, 3).is_none() {
                        let ev = Evidence::ReferencesInstallDir { data: format!(r"{}\{cpath}", hive.short()) };
                        self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path: cpath }, Confidence::High, ev);
                        found += 1;
                    }
                }
                if found == 0 && maker && self.keys.name_is_brand && self.vendor_shared(&sub).is_none() {
                    let ev = Evidence::VendorAndProduct { vendor: sub.clone(), product: self.prog.name.clone() };
                    self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path: path.clone() }, Confidence::Medium, ev);
                } else {
                    self.vendor_keys.push((hive, path));
                }
            }
        }
    }

    /// Los sitios que se saben de antemano (`signs`).
    fn scan_known(&mut self) {
        for place in std::mem::take(&mut self.signs.places) {
            for (target, version) in self.at(&place) {
                // Otro que también lo usa: solo es suyo si lleva su versión (dos PyCharm instalados).
                let other = self.other_signs.iter().find(|(s, _)| s.places.iter().any(|x| x.at == place.at)).map(|(_, n)| n.clone());
                let mine = version.is_some_and(|v| self.keys.versions.iter().any(|m| *m == v || m.starts_with(&format!("{v}.")) || v.starts_with(&format!("{m}."))));
                let last = winpath::file_name(&target.location());
                let theirs = || match &target {
                    Target::Path { path, .. } => self.path_owner(path),
                    Target::RegKey { hive, path } => self.key_tree_other(*hive, path, 3),
                    _ => None,
                };
                let owner = other.filter(|_| !mine).or_else(|| self.vendor_shared(&last)).or_else(theirs);
                if let Some(program) = owner {
                    self.exclude(target.location(), ExcludeReason::SharedWith { program });
                    continue;
                }
                let kind = if matches!(target, Target::Path { .. }) { LeftoverKind::Folder } else { LeftoverKind::RegistryKey };
                // `PythonCore\3.11` al quitar el 3.12: puede ser de un Python que no se conoce.
                let shared = place.shared && !mine;
                self.add(kind, target, if shared { Confidence::Medium } else { Confidence::High }, Evidence::KnownPlace { shared });
            }
        }
    }

    /// Lo que hay ahora mismo en uno de esos sitios, con la versión que lleva detrás si la lleva.
    fn at(&self, place: &Place) -> Vec<(Target, Option<String>)> {
        match &place.at {
            At::Folder(path) if place.versioned => {
                let (dir, stem) = (winpath::parent(path).unwrap_or_default(), winpath::file_name(path));
                let list = self.p.fs.list_dir(&dir).into_iter().filter(|e| e.is_dir && !e.is_link);
                list.filter_map(|e| Some((version_after(&e.name, &stem)?.to_string(), e.path))).map(|(v, path)| (Target::Path { path, is_dir: true }, Some(v))).collect()
            }
            At::Folder(path) => self.p.fs.stat(path).filter(|e| e.is_dir && !e.is_link && !self.in_anchor(&e.path)).map(|e| (Target::Path { path: e.path, is_dir: true }, None)).into_iter().collect(),
            At::Key(hive, path) if place.versioned => {
                let (dir, stem) = path.rsplit_once('\\').unwrap_or((path, ""));
                let keys = self.p.reg.subkeys(*hive, dir);
                keys.iter().filter_map(|k| Some((version_after(k, stem)?.to_string(), k))).map(|(v, k)| (Target::RegKey { hive: *hive, path: format!(r"{dir}\{k}") }, Some(v))).collect()
            }
            At::Key(hive, path) => if self.p.reg.key_exists(*hive, path) { vec![(Target::RegKey { hive: *hive, path: path.clone() }, None)] } else { Vec::new() },
        }
    }

    /// ¿Algún valor de la clave (o de sus subclaves, hasta `depth`) apunta al programa?
    fn key_tree_refs(&self, hive: Hive, path: &str, depth: usize) -> bool {
        self.key_tree_any(hive, path, depth, &|s| self.refs(s))
    }

    /// El programa cuya carpeta también nombra: entonces es de varios (`Acme\Comun`).
    fn key_tree_other(&self, hive: Hive, path: &str, depth: usize) -> Option<String> {
        let found = std::cell::RefCell::new(None);
        self.key_tree_any(hive, path, depth, &|s| {
            let t = winpath::norm_text(&self.p.expand(s));
            // Lo que contiene al programa (Steam, para un juego suyo) no cuenta.
            let other = self.other_dirs.iter().find(|(d, _)| !self.dir_norms.iter().any(|a| winpath::within_norm(a, d)) && winpath::text_references(&t, d));
            *found.borrow_mut() = other.map(|(_, name)| name.clone());
            other.is_some()
        });
        found.into_inner()
    }

    fn key_tree_any(&self, hive: Hive, path: &str, depth: usize, hit: &dyn Fn(&str) -> bool) -> bool {
        let mut stack = vec![(path.to_string(), 0usize)];
        let mut visited = 0;
        while let Some((k, d)) = stack.pop() {
            visited += 1;
            if visited > 300 {
                break;
            }
            if self.p.reg.values(hive, &k).iter().any(|v| v.as_string().is_some_and(|s| hit(&s))) {
                return true;
            }
            if d < depth {
                for s in self.p.reg.subkeys(hive, &k) {
                    stack.push((format!(r"{k}\{s}"), d + 1));
                }
            }
        }
        false
    }

    fn scan_registry_refs(&mut self) {
        // Entrada de «Agregar o quitar programas».
        if let Some(k) = &self.anchors.uninstall_key
            && self.p.reg.key_exists(k.hive, &k.path) {
            self.add(LeftoverKind::UninstallEntry, Target::RegKey { hive: k.hive, path: k.path.clone() }, Confidence::High, Evidence::UninstallEntry);
        }
        // Windows Installer.
        if let Some(code) = &self.anchors.msi_product_code
            && let Some(packed) = cmdline::pack_guid(code) {
            let mut keys = vec![
                (HKLM, format!(r"SOFTWARE\Classes\Installer\Products\{packed}")),
                (HKLM, format!(r"SOFTWARE\Classes\Installer\Features\{packed}")),
                (HKCU, format!(r"Software\Microsoft\Installer\Products\{packed}")),
                (HKCU, format!(r"Software\Microsoft\Installer\Features\{packed}")),
            ];
            let ud = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";
            for sid in self.p.reg.subkeys(HKLM, ud) {
                keys.push((HKLM, format!(r"{ud}\{sid}\Products\{packed}")));
            }
            for (hive, path) in keys {
                if self.p.reg.key_exists(hive, &path) {
                    self.add(LeftoverKind::InstallerData, Target::RegKey { hive, path }, Confidence::High, Evidence::MsiProductCode { code: code.clone() });
                }
            }
        }
        // Arranque automático.
        let mut states = self.anchors.startup.clone();
        let mut ours: HashSet<(Hive, String, String)> = HashSet::new();
        for (hive, path, approved) in run_keys() {
            for v in self.p.reg.values(hive, path) {
                let Some(s) = v.as_string() else { continue };
                if self.refs(&s) {
                    if let Some(a) = approved {
                        ours.insert((hive, a.to_string(), v.name.to_lowercase()));
                        states.push((hive, a.to_string(), v.name.clone()));
                    }
                    let t = Target::RegValue { hive, path: path.to_string(), name: v.name.clone() };
                    self.add(LeftoverKind::Startup, t, Confidence::High, Evidence::ReferencesInstallDir { data: s });
                }
            }
        }
        for (hive, key, name) in states {
            // El programa ya no arranca con ese nombre, pero otro puede haberlo cogido.
            let taken = startup::RUN_KEYS.iter().any(|(h, run, a)| *h == hive && *a == key && self.p.reg.value(hive, run, &name).is_some());
            let real = self.p.reg.values(hive, &key).into_iter().find(|v| v.name.eq_ignore_ascii_case(&name));
            let Some(v) = real.filter(|_| !taken || ours.contains(&(hive, key.clone(), name.to_lowercase()))) else { continue };
            let t = Target::RegValue { hive, path: key, name: v.name.clone() };
            self.add(LeftoverKind::Startup, t, Confidence::High, Evidence::ReferencesInstallDir { data: v.name });
        }
        // App Paths. Windows enseña la misma clave en las dos vistas (32 y 64 bits): una vez basta.
        let mut seen: HashSet<(Hive, String)> = HashSet::new();
        for (hive, base) in APP_PATHS {
            for exe in self.p.reg.subkeys(*hive, base) {
                let kp = format!(r"{base}\{exe}");
                let value = self.p.reg.string(*hive, &kp, "").unwrap_or_default();
                if !seen.insert((*hive, format!("{exe}|{value}").to_lowercase())) {
                    continue;
                }
                // Manda el ejecutable; el valor `Path` de otro programa puede pasar por nuestra carpeta.
                let own = if value.trim().is_empty() {
                    self.p.reg.values(*hive, &kp).iter().filter_map(|v| v.as_string()).find(|s| self.refs(s))
                } else {
                    Some(value.clone()).filter(|s| self.refs(s))
                };
                if let Some(s) = own {
                    self.add(LeftoverKind::RegistryKey, Target::RegKey { hive: *hive, path: kp }, Confidence::High, Evidence::ReferencesInstallDir { data: s });
                }
            }
        }
        // Variable PATH.
        for (hive, path) in ENV_KEYS {
            let Some(s) = self.p.reg.string(*hive, path, "Path") else { continue };
            for entry in s.split(';').map(str::trim).filter(|e| !e.is_empty()) {
                if self.in_anchor(entry) {
                    let t = Target::PathEntry { hive: *hive, path: path.to_string(), name: "Path".into(), entry: entry.to_string() };
                    self.add(LeftoverKind::PathEntry, t, Confidence::High, Evidence::ReferencesInstallDir { data: entry.to_string() });
                }
            }
        }
        // Cortafuegos.
        for v in self.p.reg.values(HKLM, FIREWALL) {
            let Some((rule, app)) = v.as_string().and_then(|s| firewall_rule(&s)) else { continue };
            if self.refs(&app) {
                let t = Target::RegValue { hive: HKLM, path: FIREWALL.into(), name: v.name.clone() };
                self.add(LeftoverKind::FirewallRule, t, Confidence::High, Evidence::FirewallRule { rule, app });
            }
        }
        // Rastros de uso de Windows.
        for (hive, path) in MEMORY_KEYS.into_iter().chain(PATH_NAMED_KEYS) {
            for v in self.p.reg.values(hive, path) {
                if self.refs(&v.name) {
                    let t = Target::RegValue { hive, path: path.to_string(), name: v.name.clone() };
                    self.add(LeftoverKind::Trace, t, Confidence::High, Evidence::UsageTrace { data: v.name.clone() });
                }
            }
        }
        // Registro como navegador, cliente de correo... (Software\Clients\Tipo\Nombre).
        for (hive, base) in [(HKLM, r"SOFTWARE\Clients"), (HKCU, r"Software\Clients")] {
            for typ in self.p.reg.subkeys(hive, base) {
                let tp = format!(r"{base}\{typ}");
                for name in self.p.reg.subkeys(hive, &tp) {
                    let kp = format!(r"{tp}\{name}");
                    if self.key_tree_refs(hive, &kp, 4) {
                        self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path: kp }, Confidence::High, Evidence::ReferencesInstallDir { data: name.clone() });
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------- Clases (COM, tipos de archivo, menús)

    fn class_key_refs(&self, hive: Hive, kp: &str) -> Option<String> {
        if let Some(s) = self.p.reg.string(hive, &format!(r"{kp}\DefaultIcon"), "")
            && self.refs(&s) {
            return Some(s);
        }
        let shell = format!(r"{kp}\shell");
        for verb in self.p.reg.subkeys(hive, &shell) {
            if let Some(s) = self.p.reg.string(hive, &format!(r"{shell}\{verb}\command"), "")
                && self.refs(&s) {
                return Some(s);
            }
        }
        None
    }

    /// Verbos de una clase que abren el programa, y si la clase entera es suya. No lo es si quien
    /// la abre es otro (`jpegfile`, `Python.File`): entonces solo se quita lo que se le añadió.
    fn class_verbs(&self, hive: Hive, kp: &str) -> (Vec<String>, bool) {
        let shell = format!(r"{kp}\shell");
        let (mut ours, mut open, mut foreign) = (Vec::new(), None, false);
        for verb in self.p.reg.subkeys(hive, &shell) {
            let Some(cmd) = self.p.reg.string(hive, &format!(r"{shell}\{verb}\command"), "").filter(|c| !c.trim().is_empty()) else { continue };
            let mine = self.refs(&cmd);
            if verb.eq_ignore_ascii_case("open") {
                open = Some(mine);
            }
            if mine {
                ours.push(verb);
            } else {
                foreign = true;
            }
        }
        (ours, open.unwrap_or(!foreign))
    }

    fn scan_classes(&mut self) {
        let mut clsids: HashSet<String> = HashSet::new();
        let mut progids: HashSet<String> = HashSet::new();
        let mut exts: Vec<(Hive, String, String)> = Vec::new();
        let bases = [(HKLM, r"SOFTWARE\Classes"), (HKCU, r"Software\Classes")];
        for (hive, base) in bases {
            // Componentes COM.
            let mut clsid_bases = vec![format!(r"{base}\CLSID")];
            if hive == HKLM {
                clsid_bases.push(format!(r"{base}\WOW6432Node\CLSID"));
            }
            for cb in clsid_bases {
                for g in self.p.reg.subkeys(hive, &cb) {
                    let kp = format!(r"{cb}\{g}");
                    let server = ["InprocServer32", "LocalServer32"]
                        .iter()
                        .filter_map(|s| self.p.reg.string(hive, &format!(r"{kp}\{s}"), ""))
                        .find(|s| self.refs(s));
                    if server.is_some() {
                        clsids.insert(g.to_lowercase());
                        self.add(LeftoverKind::ComObject, Target::RegKey { hive, path: kp }, Confidence::High, Evidence::ClsidOfProgram { clsid: g.clone() });
                    }
                }
            }
            // Bibliotecas de tipos.
            let tb = format!(r"{base}\TypeLib");
            for g in self.p.reg.subkeys(hive, &tb) {
                let gp = format!(r"{tb}\{g}");
                // Varias versiones de un programa comparten GUID: solo si todas son suyas.
                let (mut mine, mut foreign) = (false, false);
                for ver in self.p.reg.subkeys(hive, &gp) {
                    for lcid in self.p.reg.subkeys(hive, &format!(r"{gp}\{ver}")) {
                        for plat in ["win32", "win64"] {
                            if let Some(s) = self.p.reg.string(hive, &format!(r"{gp}\{ver}\{lcid}\{plat}"), "") {
                                if self.refs(&s) {
                                    mine = true;
                                } else {
                                    foreign = true;
                                }
                            }
                        }
                    }
                }
                if mine && !foreign {
                    self.add(LeftoverKind::ComObject, Target::RegKey { hive, path: gp }, Confidence::High, Evidence::ClsidOfProgram { clsid: g.clone() });
                }
            }
            // ProgIDs, protocolos y extensiones.
            for top in self.p.reg.subkeys(hive, base) {
                if top.starts_with('.') {
                    exts.push((hive, base.to_string(), top));
                    continue;
                }
                if SKIP_CLASSES.contains(&top.to_lowercase().as_str()) {
                    continue;
                }
                let kp = format!(r"{base}\{top}");
                if self.class_key_refs(hive, &kp).is_some() {
                    let (verbs, whole) = self.class_verbs(hive, &kp);
                    let ev = Evidence::ProgIdOfProgram { progid: top.clone() };
                    if whole && !safety::is_protected_key(hive, &kp) {
                        progids.insert(top.to_lowercase());
                        self.add(LeftoverKind::FileAssociation, Target::RegKey { hive, path: kp }, Confidence::High, ev);
                    } else {
                        for verb in verbs {
                            let path = format!(r"{kp}\shell\{verb}");
                            self.add(LeftoverKind::ShellExtension, Target::RegKey { hive, path }, Confidence::High, ev.clone());
                        }
                    }
                }
            }
            let ab = format!(r"{base}\Applications");
            for app in self.p.reg.subkeys(hive, &ab) {
                let kp = format!(r"{ab}\{app}");
                if self.class_key_refs(hive, &kp).is_some() {
                    self.add(LeftoverKind::FileAssociation, Target::RegKey { hive, path: kp }, Confidence::High, Evidence::ProgIdOfProgram { progid: app.clone() });
                }
            }
            // Verbos en el menú contextual («Abrir con Code»).
            for cls in SHELL_CLASSES {
                let sp = format!(r"{base}\{cls}\shell");
                for verb in self.p.reg.subkeys(hive, &sp) {
                    let vp = format!(r"{sp}\{verb}");
                    let cmd = self.p.reg.string(hive, &format!(r"{vp}\command"), "").unwrap_or_default();
                    let icon = self.p.reg.string(hive, &vp, "Icon").unwrap_or_default();
                    if self.refs(&cmd) || self.refs(&icon) {
                        let data = if cmd.is_empty() { icon } else { cmd };
                        self.add(LeftoverKind::ShellExtension, Target::RegKey { hive, path: vp }, Confidence::High, Evidence::ReferencesInstallDir { data });
                    }
                }
            }
        }
        // Segunda pasada: lo que depende de los CLSID y ProgID encontrados.
        for (hive, base) in bases {
            for cls in SHELL_CLASSES {
                for kind in HANDLER_KINDS {
                    let hp = format!(r"{base}\{cls}\shellex\{kind}");
                    for h in self.p.reg.subkeys(hive, &hp) {
                        let kp = format!(r"{hp}\{h}");
                        let val = self.p.reg.string(hive, &kp, "").unwrap_or_default().to_lowercase();
                        let hit = [val.as_str(), h.to_lowercase().as_str()].iter().find(|c| clsids.contains(**c)).map(|c| c.to_string());
                        if let Some(c) = hit {
                            self.add(LeftoverKind::ShellExtension, Target::RegKey { hive, path: kp }, Confidence::High, Evidence::ClsidOfProgram { clsid: c });
                        }
                    }
                }
            }
        }
        for (hive, base, ext) in exts {
            let ep = format!(r"{base}\{ext}");
            let ow = format!(r"{ep}\OpenWithProgids");
            for v in self.p.reg.values(hive, &ow) {
                if progids.contains(&v.name.to_lowercase()) {
                    let t = Target::RegValue { hive, path: ow.clone(), name: v.name.clone() };
                    self.add(LeftoverKind::FileAssociation, t, Confidence::High, Evidence::ProgIdOfProgram { progid: v.name.clone() });
                }
            }
            if let Some(def) = self.p.reg.string(hive, &ep, "")
                && progids.contains(&def.to_lowercase()) {
                let t = Target::RegValue { hive, path: ep.clone(), name: String::new() };
                self.add(LeftoverKind::FileAssociation, t, Confidence::High, Evidence::ProgIdOfProgram { progid: def });
            }
        }
        let overlay = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers";
        for name in self.p.reg.subkeys(HKLM, overlay) {
            let kp = format!(r"{overlay}\{name}");
            if let Some(v) = self.p.reg.string(HKLM, &kp, "")
                && clsids.contains(&v.to_lowercase()) {
                self.add(LeftoverKind::ShellExtension, Target::RegKey { hive: HKLM, path: kp }, Confidence::High, Evidence::ClsidOfProgram { clsid: v });
            }
        }
        let approved = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved";
        for v in self.p.reg.values(HKLM, approved) {
            if clsids.contains(&v.name.to_lowercase()) {
                let t = Target::RegValue { hive: HKLM, path: approved.into(), name: v.name.clone() };
                self.add(LeftoverKind::ShellExtension, t, Confidence::High, Evidence::ClsidOfProgram { clsid: v.name.clone() });
            }
        }
        self.clsids = clsids;
        self.progids = progids;
    }

    // -------------------------------------------------------------- Servicios y tareas

    fn scan_services(&mut self) {
        let base = SERVICES;
        for name in self.p.reg.subkeys(HKLM, base) {
            let kp = format!(r"{base}\{name}");
            let image = self.p.reg.string(HKLM, &kp, "ImagePath").map(|s| service_image(self.p, &s)).unwrap_or_default();
            let dll = self.p.reg.string(HKLM, &format!(r"{kp}\Parameters"), "ServiceDll").unwrap_or_default();
            let hit = if self.refs(&image) { Some(image) } else if self.refs(&dll) { Some(dll) } else { None };
            if let Some(image) = hit {
                self.add(LeftoverKind::Service, Target::Service { name: name.clone() }, Confidence::High, Evidence::ServiceBinary { image });
            }
        }
    }

    fn scan_tasks(&mut self) {
        for t in tasks::list_tasks(self.p) {
            if let Some(cmd) = t.commands.iter().find(|c| self.refs(c)) {
                let cmd = cmd.clone();
                self.add(LeftoverKind::ScheduledTask, Target::Task { name: t.name.clone() }, Confidence::High, Evidence::TaskCommand { command: cmd });
            }
        }
    }

    // -------------------------------------------------------------- Segunda pasada

    /// Lo que arranca desde carpetas encontradas fuera de las del programa (por nombre o por
    /// fecha): el actualizador de un adware en `ProgramData\SearchBoost`, por ejemplo.
    /// Hereda la confianza de la carpeta.
    fn scan_secondary(&mut self) {
        let folders: Vec<(String, Confidence)> = self
            .items
            .iter()
            .filter_map(|it| match &it.target {
                Target::Path { path, is_dir: true } if !self.in_anchor(path) => Some((winpath::norm(path), it.confidence)),
                _ => None,
            })
            .collect();
        if folders.is_empty() {
            return;
        }
        let hit = |text: &str| -> Option<Confidence> {
            let t = winpath::norm_text(&self.p.expand(text));
            folders.iter().filter(|(d, _)| winpath::text_references(&t, d)).map(|(_, c)| *c).max()
        };
        let mut found: Vec<(LeftoverKind, Target, Confidence, Evidence)> = Vec::new();
        for (hive, path, approved) in run_keys() {
            for v in self.p.reg.values(hive, path) {
                let Some(s) = v.as_string() else { continue };
                if let Some(c) = hit(&s) {
                    let t = Target::RegValue { hive, path: path.to_string(), name: v.name.clone() };
                    found.push((LeftoverKind::Startup, t, c, Evidence::ReferencesInstallDir { data: s }));
                    if let Some(a) = approved.filter(|a| self.p.reg.value(hive, a, &v.name).is_some()) {
                        let t = Target::RegValue { hive, path: a.to_string(), name: v.name.clone() };
                        found.push((LeftoverKind::Startup, t, c, Evidence::ReferencesInstallDir { data: v.name.clone() }));
                    }
                }
            }
        }
        let base = SERVICES;
        for name in self.p.reg.subkeys(HKLM, base) {
            let kp = format!(r"{base}\{name}");
            let image = self.p.reg.string(HKLM, &kp, "ImagePath").map(|s| service_image(self.p, &s)).unwrap_or_default();
            if let Some(c) = hit(&image) {
                found.push((LeftoverKind::Service, Target::Service { name: name.clone() }, c, Evidence::ServiceBinary { image }));
            }
        }
        for t in tasks::list_tasks(self.p) {
            if let Some((cmd, c)) = t.commands.iter().find_map(|cmd| hit(cmd).map(|c| (cmd.clone(), c))) {
                found.push((LeftoverKind::ScheduledTask, Target::Task { name: t.name.clone() }, c, Evidence::TaskCommand { command: cmd }));
            }
        }
        for (kind, target, conf, ev) in found {
            self.add(kind, target, conf, ev);
        }
    }

    // -------------------------------------------------------------- Cierre

    fn finish(mut self, mode: ScanMode, started: Instant) -> ScanReport {
        // Carpetas de fabricante y del menú Inicio que quedarán vacías.
        let path_items: Vec<String> = self
            .items
            .iter()
            .filter_map(|it| match &it.target {
                Target::Path { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        let mut empty_dirs: Vec<String> = Vec::new();
        for dir in self.vendor_dirs.iter().chain(self.start_menu_dirs.iter()) {
            let children = self.p.fs.list_dir(dir);
            let real: Vec<&FsEntry> = children.iter().filter(|c| !ignorable(&c.name)).collect();
            if !real.is_empty() && real.iter().all(|c| path_items.iter().any(|p| winpath::eq(p, &c.path))) {
                empty_dirs.push(dir.clone());
            }
        }
        for dir in empty_dirs {
            self.add(LeftoverKind::Folder, Target::DirIfEmpty { path: dir }, Confidence::High, Evidence::EmptyAfterCleanup);
        }
        let key_items: Vec<(Hive, String, Confidence)> = self
            .items
            .iter()
            .filter_map(|it| match &it.target {
                Target::RegKey { hive, path } => Some((*hive, path.to_lowercase(), it.confidence)),
                _ => None,
            })
            .collect();
        for (hive, path) in self.vendor_keys.clone() {
            let subs = self.p.reg.subkeys(hive, &path);
            let no_values = self.p.reg.values(hive, &path).is_empty();
            let all_found = subs.iter().map(|s| format!(r"{path}\{s}").to_lowercase()).all(|s| key_items.iter().any(|(h, k, _)| *h == hive && *k == s));
            if !subs.is_empty() && no_values && all_found {
                self.add(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive, path }, Confidence::High, Evidence::EmptyAfterCleanup);
            }
        }

        // Aplicaciones registradas que apuntan a claves que se van a quitar.
        for (hive, path) in [(HKLM, r"SOFTWARE\RegisteredApplications"), (HKCU, r"Software\RegisteredApplications")] {
            for v in self.p.reg.values(hive, path) {
                let Some(data) = v.as_string() else { continue };
                let dl = data.to_lowercase();
                // La clave o algo de dentro (`Acme\Foo`, no `Acme\Foo Beta`), con su misma seguridad.
                let dl_rel = dl.split_once('\\').map(|x| x.1).unwrap_or(&dl);
                let hit = key_items.iter().filter(|(h, k, _)| {
                    let rel = k.split_once('\\').map(|x| x.1).unwrap_or(k);
                    *h == hive && winpath::within_norm(dl_rel, rel)
                });
                if let Some(conf) = hit.map(|(_, _, c)| *c).max() {
                    let t = Target::RegValue { hive, path: path.into(), name: v.name.clone() };
                    self.add(LeftoverKind::RegistryValue, t, conf, Evidence::ReferencesInstallDir { data });
                }
            }
        }

        // Seguridad: protegidos y compartidos fuera.
        let mut kept = Vec::new();
        let items = std::mem::take(&mut self.items);
        let (p, prog) = (self.p, self.prog);
        let asked = std::cell::OnceCell::new();
        let others_have = || *asked.get_or_init(|| prog.store.as_ref().and_then(|s| crate::inventory::others_have(p, &s.full_name)));
        for it in items {
            if prog.is_store() && is_common(p, &it.target) && others_have() != Some(false) {
                self.exclude(it.location(), ExcludeReason::OtherAccount);
                continue;
            }
            if is_target_protected(self.p, &it.target) {
                self.exclude(it.location(), ExcludeReason::Protected);
                continue;
            }
            if let Target::Path { path, .. } = &it.target
                && let Some(owner) = self.path_owner(path) {
                self.exclude(path.clone(), ExcludeReason::SharedWith { program: owner });
                continue;
            }
            if let Target::RegKey { hive, path } = &it.target
                && let Some(o) = self.others.iter().find(|o| {
                o.registry_key.as_ref().is_some_and(|k| k.hive == *hive && k.path.eq_ignore_ascii_case(path))
            }) {
                self.exclude(it.location(), ExcludeReason::SharedWith { program: o.name.clone() });
                continue;
            }
            kept.push(it);
        }

        // Quita lo que ya queda cubierto por un elemento padre de igual o más confianza.
        let snapshot = kept.clone();
        kept.retain(|it| {
            !snapshot.iter().any(|p| p.target != it.target && p.confidence >= it.confidence && covers(&p.target, &it.target))
        });

        complete(self.p, &mut kept, &|n| self.dir_norms.iter().any(|a| winpath::within_norm(n, a)), wait::is_game(self.prog));

        let still_installed = mode == ScanMode::AfterUninstall && self.still_installed();
        // Lo que ya se llevó el desinstalador: lo que había (`Engine::prepare`) menos lo que queda.
        let (uninstaller_bytes, left_bytes) = if mode == ScanMode::AfterUninstall && !still_installed {
            let left: u64 = self.anchors.measured.iter().map(|d| self.p.fs.dir_size(d)).sum();
            // Sin carpeta que medir, lo que ha crecido el sitio libre (y no más de lo que decía ocupar).
            let gained = self.anchors.unseen.and_then(|(free, size)| Some(self.p.sys.disk_space(&self.p.dirs.system_drive)?.free.saturating_sub(free).min(size)));
            (self.anchors.size_before.saturating_sub(left).max(gained.unwrap_or(0)), if prog.is_store() { left } else { 0 })
        } else {
            (0, 0)
        };
        let shared = (left_bytes > 0 || self.excluded.iter().any(|x| x.reason == ExcludeReason::OtherAccount)) && others_have() == Some(true);
        ScanReport {
            program_id: self.prog.id.clone(),
            program_name: self.prog.name.clone(),
            items: kept,
            excluded: self.excluded,
            still_installed,
            duration_ms: started.elapsed().as_millis() as u64,
            uninstaller_bytes,
            left_bytes,
            shared,
        }
    }

    /// ¿El programa sigue instalado (el desinstalador falló o se canceló)?
    fn still_installed(&self) -> bool {
        if let Some(store) = &self.prog.store {
            return self.p.sys.store_apps().iter().any(|a| a.full_name == store.full_name);
        }
        let Some(k) = &self.anchors.uninstall_key else { return false };
        if !self.p.reg.key_exists(k.hive, &k.path) {
            return false;
        }
        // La entrada sigue: ¿hay programa detrás?
        let exe_exists = self
            .prog
            .uninstall_string
            .as_ref()
            .and_then(|c| cmdline::split_command(&self.p.expand(c), &|s| cmdline::is_file(self.p, s)))
            .is_some_and(|(exe, _)| self.p.fs.exists(&exe) && !is_system_path(self.p, &exe));
        let dir_has_files = self.dirs.first().is_some_and(|d| !self.p.fs.list_dir(d).is_empty());
        exe_exists || dir_has_files || self.prog.msi_product_code.is_some()
    }
}

/// Archivos que pone el Explorador en cualquier carpeta: no cuentan para decir si está vacía.
pub(crate) fn ignorable(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "desktop.ini" | "thumbs.db")
}

pub(crate) fn is_target_protected(p: &Platform, t: &Target) -> bool {
    match t {
        Target::Path { path, .. } | Target::DirIfEmpty { path } => safety::is_protected_path(p, path),
        // Puede apuntar a `Software\Fabricante`: solo se quita si queda vacía.
        Target::KeyIfEmpty { path, .. } => path.split('\\').filter(|s| !s.is_empty()).count() < 2 || path.to_lowercase().contains(r"\microsoft"),
        Target::RegKey { hive, path } => safety::is_protected_key(*hive, path),
        Target::RegValue { .. } | Target::PathEntry { .. } => false,
        Target::Service { name } => name.trim().is_empty(),
        Target::Task { name } => name.to_lowercase().starts_with(r"\microsoft\"),
    }
}

/// ¿`parent` se llevaría también a `child`?
pub(crate) fn covers(parent: &Target, child: &Target) -> bool {
    match (parent, child) {
        (Target::Path { path: pp, is_dir: true }, Target::Path { path: cp, .. } | Target::DirIfEmpty { path: cp }) => winpath::is_strictly_within(cp, pp),
        (Target::RegKey { hive: ph, path: pp }, Target::RegKey { hive: ch, path: cp } | Target::KeyIfEmpty { hive: ch, path: cp } | Target::RegValue { hive: ch, path: cp, .. }) => {
            let (a, b) = (cp.to_lowercase(), pp.to_lowercase());
            ph == ch && (a.starts_with(&format!(r"{b}\")) || (a == b && matches!(child, Target::RegValue { .. })))
        }
        _ => false,
    }
}

/// ¿Es de todo el equipo, y no solo de quien mira la pantalla?
fn is_common(p: &Platform, target: &Target) -> bool {
    let d = &p.dirs;
    match target {
        Target::Path { path, .. } | Target::DirIfEmpty { path } => {
            let n = winpath::norm(path);
            [&d.program_files, &d.program_files_x86, &d.program_data, &d.public, &d.windows].iter().any(|r| winpath::within_norm(&n, &winpath::norm(r)))
        }
        Target::Service { .. } | Target::Task { .. } => true,
        _ => target.hive() != Some(HKCU),
    }
}

/// Lo que se enseña de cada resto: cuánto ocupa, si son ajustes o cosas del usuario, si va
/// marcado de serie, el orden y el número. `in_program`: ¿está (ruta normalizada) en la
/// carpeta del programa? `game`: lo dejó un juego.
pub(crate) fn complete(p: &Platform, items: &mut Vec<Leftover>, in_program: &dyn Fn(&str) -> bool, game: bool) {
    let d = &p.dirs;
    let user_roots: Vec<String> = [&d.app_data, &d.local_low, &d.documents].iter().filter(|s| !s.is_empty()).map(|s| winpath::norm(s)).collect();
    let profile = winpath::norm(&d.user_profile);
    let mut apart = Vec::new();
    for it in items.iter_mut() {
        if let Target::Path { path, .. } = &it.target {
            it.size = p.fs.dir_size(path);
            let n = winpath::norm(path);
            let dotfolder = winpath::parent(&n).is_some_and(|par| par == profile) && winpath::file_name(&n).starts_with('.');
            it.user_data = (dotfolder || user_roots.iter().any(|r| winpath::within_norm(&n, r))) && !in_program(&n);
            // En las carpetas del usuario, un juego guarda sobre todo las partidas.
            let played = game && winpath::within_norm(&n, &profile) && !in_program(&n);
            it.personal = if played { personal::inspect_game(p, path) } else { personal::inspect(p, path) };
        } else if let Target::RegKey { hive, path } = &it.target {
            it.personal = personal::inspect_key(p, *hive, path);
        }
        it.selected = it.confidence == Confidence::High && it.personal.is_none();
        apart.extend(set_apart(p, it));
    }
    items.append(&mut apart);
    items.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.location().to_lowercase().cmp(&b.location().to_lowercase())));
    for (i, it) in items.iter_mut().enumerate() {
        it.id = i as u32 + 1;
    }
}

/// Lo que ocupa una caché para sacarla aparte: por menos no vale la pena una línea más.
const CACHE_WORTH: u64 = 10 << 20;

/// Una carpeta con cosas del usuario no se marca, pero sus cachés sí se van: pueden ser gigas.
fn set_apart(p: &Platform, it: &mut Leftover) -> Vec<Leftover> {
    let (Confidence::High, Some(_), Target::Path { path, is_dir: true }) = (it.confidence, it.personal, &it.target) else { return Vec::new() };
    let mut out = Vec::new();
    for path in personal::caches(p, path) {
        let size = p.fs.dir_size(&path);
        let is_dir = p.fs.stat(&path).is_some_and(|e| e.is_dir);
        let target = Target::Path { path, is_dir };
        if size < CACHE_WORTH || is_target_protected(p, &target) {
            continue;
        }
        it.size = it.size.saturating_sub(size);
        let kind = if is_dir { it.kind } else { LeftoverKind::File };
        out.push(Leftover { id: 0, kind, target, evidence: vec![Evidence::Cache], size, user_data: false, personal: None, selected: true, ..it.clone() });
    }
    out
}

/// Lo del usuario que el programa tiene ahora en sus carpetas y en el registro, antes de quitarlo.
pub(crate) fn yours(p: &Platform, prog: &Program, others: &[Program]) -> Vec<Leftover> {
    let (anchors, quiet) = (prepare(p, prog), |_: ScanEvent| {});
    let mut ctx = Ctx::new(p, prog, &anchors, others, &quiet);
    ctx.scan_files();
    ctx.scan_registry_names();
    ctx.scan_known();
    let mut items = ctx.finish(ScanMode::Forced, Instant::now()).items;
    items.retain(|i| i.personal.is_some() && i.confidence >= Confidence::Medium);
    items
}

/// Busca los restos de `prog`. `others` son los demás programas instalados (después de
/// desinstalar), para no tocar nada que sea suyo. `progress` recibe cada fase y cada hallazgo.
pub fn scan(
    p: &Platform,
    prog: &Program,
    anchors: &Anchors,
    others: &[Program],
    mode: ScanMode,
    progress: &dyn Fn(ScanEvent),
) -> ScanReport {
    let started = Instant::now();
    let stage = |s| progress(ScanEvent::Stage(s));
    let mut ctx = Ctx::new(p, prog, anchors, others, progress);
    stage(ScanStage::Files);
    ctx.scan_files();
    ctx.scan_time_correlated();
    stage(ScanStage::Shortcuts);
    ctx.scan_shortcuts();
    stage(ScanStage::Registry);
    ctx.scan_registry_names();
    ctx.scan_known();
    ctx.scan_registry_refs();
    stage(ScanStage::Classes);
    ctx.scan_classes();
    ctx.scan_traces();
    stage(ScanStage::Services);
    ctx.scan_services();
    stage(ScanStage::Tasks);
    ctx.scan_tasks();
    ctx.scan_secondary();
    stage(ScanStage::Finishing);
    ctx.finish(mode, started)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ajeno_tests;

#[cfg(test)]
mod populares_tests;

#[cfg(test)]
mod anchor_tests {
    use std::sync::Arc;
    use std::time::SystemTime;

    use super::*;
    use crate::engine::Engine;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{KnownDirs, RegValue};

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application";
    const APP_ICON: &str = r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abcdef\Mi app.ico";

    fn machine(entries: &[(&str, &[(&str, &str)])], files: &[&str]) -> Engine {
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        for f in files {
            fs.add_file(f, 10, t);
        }
        for (key, vals) in entries {
            for (n, v) in *vals {
                reg.put(HKLM, &format!(r"{UNINSTALL}\{key}"), RegValue::sz(n, v));
            }
        }
        let dirs = KnownDirs::standard("Ana");
        Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true })
    }

    fn chrome_app(icon: &str) -> Engine {
        let uninstall = format!(r#""{CHROME}\chrome.exe" --uninstall-app-id=abcdef"#);
        machine(
            &[("chrome-abcdef", &[("DisplayName", "Mi app"), ("UninstallString", &uninstall), ("DisplayIcon", icon), ("InstallLocation", CHROME)])],
            &[&format!(r"{CHROME}\chrome.exe"), APP_ICON, r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cookies"],
        )
    }

    #[test]
    fn una_app_web_nunca_senala_la_carpeta_del_navegador() {
        let e = chrome_app(APP_ICON);
        let prog = e.programs().remove(0);
        assert!(is_browser_app(&prog));
        let app_dir = r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abcdef";
        assert_eq!(raw_anchor_dirs(&e.p, &prog), vec![app_dir.to_string()]);
        let anchors = e.prepare(&prog);
        assert_eq!(anchors.dirs, vec![app_dir.to_string()]);
        let report = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
        for i in &report.items {
            let loc = i.location().to_lowercase();
            assert!(!loc.contains(r"chrome\application") && !loc.ends_with(r"\google\chrome"), "señala el navegador: {loc}");
        }
    }

    #[test]
    fn app_web_sin_su_carpeta_no_tiene_ninguna() {
        // El icono no está en `Web Applications`, está en el navegador, o es el archivo suelto.
        for icon in [format!(r"{CHROME}\chrome.exe,0"), r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\x.ico".to_string(), String::new()] {
            let e = chrome_app(&icon);
            let prog = e.programs().remove(0);
            assert!(raw_anchor_dirs(&e.p, &prog).is_empty(), "{icon}");
            assert!(e.prepare(&prog).dirs.is_empty());
        }
        // Edge guarda la aplicación por sitio.
        let e = machine(
            &[("edge-1", &[("DisplayName", "Sitio"), ("UninstallString", r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --uninstall-app-id=x1"#), ("DisplayIcon", r"C:\Users\Ana\AppData\Local\Microsoft\Edge\User Data\Profile 1\Web Applications\Sitio\i.ico")])],
            &[],
        );
        let prog = e.programs().remove(0);
        assert_eq!(raw_anchor_dirs(&e.p, &prog), vec![r"C:\Users\Ana\AppData\Local\Microsoft\Edge\User Data\Profile 1\Web Applications\Sitio".to_string()]);
    }

    #[test]
    fn un_programa_normal_no_es_app_web() {
        let e = machine(&[("Foo", &[("DisplayName", "Foo"), ("UninstallString", r#""C:\Program Files\Foo\unins000.exe" /S"#)])], &[r"C:\Program Files\Foo\unins000.exe"]);
        assert!(!is_browser_app(&e.programs()[0]));
    }

    #[test]
    fn la_carpeta_del_desinstalador_no_es_de_un_complemento() {
        let main = r"C:\Program Files\Main";
        let e = machine(
            &[
                ("Main", &[("DisplayName", "Main"), ("InstallLocation", main), ("UninstallString", r#""C:\Program Files\Main\unins000.exe""#)]),
                ("Addon", &[("DisplayName", "Complemento"), ("UninstallString", r#""C:\Program Files\Main\addon-unins.exe""#)]),
                ("Solo", &[("DisplayName", "Solo"), ("UninstallString", r#""C:\Program Files\Solo\unins000.exe""#)]),
            ],
            &[r"C:\Program Files\Main\unins000.exe", r"C:\Program Files\Main\addon-unins.exe", r"C:\Program Files\Solo\unins000.exe"],
        );
        let all = e.programs();
        let by = |n: &str| all.iter().find(|p| p.name == n).unwrap();
        let addon = by("Complemento");
        assert_eq!(raw_anchor_dirs(&e.p, addon), vec![main.to_string()], "su desinstalador vive ahí");
        assert!(validate_anchor_dirs(&e.p, addon, &raw_anchor_dirs(&e.p, addon), &all).is_empty(), "pero la carpeta es de Main");
        let solo = by("Solo");
        assert_eq!(validate_anchor_dirs(&e.p, solo, &raw_anchor_dirs(&e.p, solo), &all), vec![r"C:\Program Files\Solo".to_string()]);
    }
}
