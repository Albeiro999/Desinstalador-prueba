//! Reglas de seguridad: qué no se toca jamás, se haya encontrado como se haya encontrado.
//!
//! Estas comprobaciones se aplican dos veces: al buscar restos y otra vez justo antes de
//! quitarlos (defensa en profundidad).

use crate::model::{Hive, Program};
use crate::names::{NameKeys, NameMatch};
use crate::platform::{KnownDirs, Platform};
use crate::winpath::{self, norm};

/// Nombres de carpetas de primer nivel en Program Files que son de Windows.
const WINDOWS_PROGRAM_DIRS: &[&str] = &[
    "common files", "internet explorer", "microsoft update health tools", "modifiablewindowsapps",
    "reference assemblies", "uninstall information", "windows defender", "windows defender advanced threat protection",
    "windows mail", "windows media player", "windows multimedia platform", "windows nt", "windows photo viewer",
    "windows portable devices", "windows security", "windows sidebar", "windowsapps", "windowspowershell",
    "microsoft.net", "msbuild", "dotnet", "package cache",
];

/// Carpetas de primer nivel en los datos de programa y de usuario que crea Windows, o donde guardan
/// cosas muchos programas a la vez. Lo de dentro sí se puede quitar, con pruebas.
const WINDOWS_DATA_DIRS: &[&str] = &[
    "comms", "connecteddevicesplatform", "crashdumps", "d3dscache", "elevateddiagnostics", "package cache", "packages",
    "peerdistrepub", "placeholdertilelogofolder", "programs", "publishers", "regid.1991-06.com.microsoft",
    "softwaredistribution", "ssh", "usoprivate", "usoshared", "virtualstore", "windowsholographicdevices",
];

/// Carpetas raíz que nunca se borran enteras (sí cosas dentro de ellas, con pruebas).
fn root_dirs(d: &KnownDirs) -> Vec<&str> {
    vec![
        &d.system_drive, &d.windows, &d.system32, &d.program_files, &d.program_files_x86, &d.common_files,
        &d.common_files_x86, &d.program_data, &d.users, &d.public, &d.user_profile, &d.app_data,
        &d.local_app_data, &d.local_low, &d.temp, &d.documents, &d.downloads, &d.desktop, &d.public_desktop,
        &d.pictures, &d.music, &d.videos, &d.start_menu, &d.common_start_menu,
    ]
    .into_iter()
    .map(String::as_str)
    .filter(|s| !s.is_empty())
    .collect()
}

/// ¿Esta ruta está protegida? Protegida = no se puede borrar ni mover, bajo ningún concepto.
/// Los nombres cortos (`C:\PROGRA~1\COMMON~1`) se traducen antes; si no se puede, protegida.
pub fn is_protected_path(p: &Platform, path: &str) -> bool {
    if winpath::has_short_name(path) {
        return match p.fs.long_path(path) {
            Some(long) if !winpath::has_short_name(&long) => is_protected_path_dirs(&p.dirs, &long),
            _ => true,
        };
    }
    is_protected_path_dirs(&p.dirs, path)
}

/// Segmentos de `n` (normalizada) por debajo de la carpeta de perfiles o del perfil.
/// `Some(["ana", "documents", ...])` si está dentro de `C:\Users`.
fn profile_segments(d: &KnownDirs, n: &str) -> Option<Vec<String>> {
    if !d.users.is_empty()
        && let Some(rest) = n.strip_prefix(&format!("{}\\", norm(&d.users))) {
        return Some(rest.split('\\').map(str::to_string).collect());
    }
    // Perfil fuera de C:\Users (poco común): se le da la misma forma.
    if !d.user_profile.is_empty() {
        let up = norm(&d.user_profile);
        if n == up {
            return Some(vec![winpath::file_name(&up)]);
        }
        if let Some(rest) = n.strip_prefix(&format!("{up}\\")) {
            let mut v = vec![winpath::file_name(&up)];
            v.extend(rest.split('\\').map(str::to_string));
            return Some(v);
        }
    }
    None
}

pub fn is_protected_path_dirs(d: &KnownDirs, path: &str) -> bool {
    let n = norm(path);
    if n.is_empty() || winpath::is_root(&n) || winpath::depth(&n) < 1 || n.starts_with("\\\\") {
        return true;
    }
    if winpath::has_short_name(&n) {
        return true;
    }
    if is_error_report(d, &n) {
        return false;
    }
    // Perfiles: C:\Users\Quien y lo que cuelga directamente de él (Documentos, OneDrive,
    // proyectos...) nunca se tocan enteros. Las carpetas «.algo» sí: son configuración.
    if let Some(segs) = profile_segments(d, &n)
        && (segs.len() <= 1 || (segs.len() == 2 && !segs[1].starts_with('.'))) {
        return true;
    }
    // Raíces conocidas y cualquier antepasado suyo (C:\Users, C:\Users\Ana\AppData...).
    for r in root_dirs(d) {
        let rn = norm(r);
        if n == rn || winpath::within_norm(&rn, &n) {
            return true;
        }
    }
    // Todo lo que esté dentro de Windows.
    if !d.windows.is_empty() && winpath::within_norm(&n, &norm(&d.windows)) {
        return true;
    }
    // Carpetas de Windows dentro de Program Files.
    for pf in [&d.program_files, &d.program_files_x86] {
        if pf.is_empty() {
            continue;
        }
        let pfn = norm(pf);
        if let Some(rest) = n.strip_prefix(&format!("{pfn}\\")) {
            let first = rest.split('\\').next().unwrap_or("");
            if WINDOWS_PROGRAM_DIRS.contains(&first) && !rest.starts_with("common files\\") {
                return true;
            }
            // Common Files: protegida la carpeta y las subcarpetas de Microsoft.
            if rest == "common files" || rest.starts_with("common files\\microsoft shared") || rest.starts_with("common files\\system") || rest.starts_with("common files\\services") {
                return true;
            }
        }
    }
    // Carpetas «Microsoft» de los datos de programa y de usuario, y lo esencial de Windows dentro.
    for base in [&d.program_data, &d.app_data, &d.local_app_data, &d.local_low] {
        if base.is_empty() {
            continue;
        }
        let base = norm(base);
        if n.strip_prefix(&format!("{base}\\")).is_some_and(|name| WINDOWS_DATA_DIRS.contains(&name)) {
            return true;
        }
        let ms = format!("{base}\\microsoft");
        if n == ms {
            return true;
        }
        for sub in ["windows", "crypto", "credentials", "protect", "systemcertificates", "vault", "internet explorer", "windows defender", "windowsapps", "network"] {
            if winpath::within_norm(&n, &format!("{ms}\\{sub}")) && !is_inside_start_menu(d, &n) {
                return true;
            }
        }
    }
    // Carpetas especiales del menú Inicio.
    for sm in [&d.start_menu, &d.common_start_menu] {
        if sm.is_empty() {
            continue;
        }
        let smn = norm(sm);
        for special in ["startup", "accessories", "administrative tools", "system tools", "windows powershell", "windows tools", "maintenance", "accessibility"] {
            if n == format!("{smn}\\{special}") {
                return true;
            }
        }
    }
    // La propia cuarentena, los ajustes y el registro de Raíz.
    let log = if d.local_app_data.is_empty() { String::new() } else { winpath::join(&d.local_app_data, "Raiz") };
    for own in [&d.quarantine, &d.settings, &log] {
        if !own.is_empty() && (winpath::within_norm(&n, &norm(own)) || winpath::within_norm(&norm(own), &n)) {
            return true;
        }
    }
    false
}

/// ¿Es la carpeta de UN informe de cuelgue (`...\WER\ReportArchive\AppCrash_x`)? Es lo único
/// de las carpetas de Windows en los datos de programa que se puede quitar.
fn is_error_report(d: &KnownDirs, n: &str) -> bool {
    [&d.program_data, &d.local_app_data].iter().filter(|b| !b.is_empty()).any(|base| {
        ["reportarchive", "reportqueue"].iter().any(|queue| {
            n.strip_prefix(&format!("{}\\microsoft\\windows\\wer\\{queue}\\", norm(base)))
                .is_some_and(|leaf| !leaf.contains('\\') && (leaf.starts_with("appcrash_") || leaf.starts_with("apphang_")))
        })
    })
}

fn is_inside_start_menu(d: &KnownDirs, n: &str) -> bool {
    [&d.start_menu, &d.common_start_menu]
        .iter()
        .any(|sm| !sm.is_empty() && winpath::is_strictly_within(n, sm))
}

/// ¿Esta clave del registro está protegida (no se puede borrar entera)?
///
/// Solo se permiten claves concretas: `Software\Fabricante\...`, `Uninstall\X`, `App Paths\X`,
/// `Classes\ProgID`, `Classes\CLSID\{...}`, `Services\X` (vía el gestor de servicios)...
/// Claves de primer nivel de `Software` que nunca se borran enteras.
const SHARED_SOFTWARE_KEYS: &[&str] = &[
    "microsoft", "classes", "policies", "clients", "registeredapplications", "wow6432node", "odbc", "khronos",
    "windows", "description", "defaultusersettings", "setup", "oem", "partner", "intel", "amd", "ati technologies",
    "nvidia corporation", "realtek", "dell", "hp", "hewlett-packard", "lenovo", "asus", "acer", "adobe", "google",
    "mozilla", "javasoft", "oracle", "python", "apple inc.", "apple computer, inc.", "openssh", "wow6432node",
];

pub fn is_protected_key(hive: Hive, path: &str) -> bool {
    let p = path.trim_matches('\\').to_lowercase();
    if p.is_empty() {
        return true;
    }
    let parts: Vec<&str> = p.split('\\').collect();
    let n = parts.len();
    if is_trace_key(hive, &parts) {
        return false;
    }
    // Nada de una o dos piezas: SOFTWARE, SYSTEM, Software\Microsoft, Software\Classes...
    if n < 2 {
        return true;
    }
    let first = parts[0];
    if first != "software" {
        // Fuera de SOFTWARE solo se tocan servicios (y eso pasa por el gestor de servicios)
        // y el entorno (por valores).
        return !(first == "system" && n == 4 && parts[1] == "currentcontrolset" && parts[2] == "services");
    }
    let mut rest: &[&str] = &parts[1..];
    if rest.first() == Some(&"wow6432node") {
        rest = &rest[1..];
    }
    let Some(&top) = rest.first() else { return true };
    if rest.len() < 2 {
        // `Software\7-Zip` (producto sin fabricante) sí; las claves de Windows y las de
        // fabricantes con muchos productos, nunca enteras (solo «si queda vacía», KeyIfEmpty).
        return SHARED_SOFTWARE_KEYS.contains(&top);
    }
    match top {
        "microsoft" => {
            let r: Vec<&str> = rest.to_vec();
            // Permitidas: ...\CurrentVersion\Uninstall\X, App Paths\X, Explorer\ShellIconOverlayIdentifiers\X,
            // y Installer\UserData\<SID>\Products\<packed>.
            let allowed_parents: &[&[&str]] = &[
                &["microsoft", "windows", "currentversion", "uninstall"],
                &["microsoft", "windows", "currentversion", "app paths"],
                &["microsoft", "windows", "currentversion", "explorer", "shelliconoverlayidentifiers"],
                &["microsoft", "installer", "products"],
                &["microsoft", "installer", "features"],
            ];
            for parent in allowed_parents {
                if r.len() == parent.len() + 1 && r[..parent.len()] == **parent {
                    return false;
                }
            }
            // Installer\UserData\<SID>\Products\<packed>
            !(r.len() == 8
                && r[..4] == ["microsoft", "windows", "currentversion", "installer"]
                && r[4] == "userdata"
                && r[6] == "products")
        }
        "classes" => is_protected_class_key(&rest[1..]),
        "policies" | "clients" if rest.len() < 3 => true,
        "registeredapplications" | "wow6432node" => true,
        _ => false,
    }
}

/// Los rastros que están donde si no no se toca nada: una clave concreta, del nivel exacto.
fn is_trace_key(hive: Hive, parts: &[&str]) -> bool {
    match (hive, parts) {
        (Hive::CurrentUser, ["control panel", "notifyiconsettings", id]) => id.chars().all(|c| c.is_ascii_digit()),
        (Hive::CurrentUser, ["system", "gameconfigstore", "children", _]) => true,
        (Hive::LocalMachine, ["system", "currentcontrolset", "services", "eventlog", _, _]) => true,
        (_, ["software", rest @ ..]) => {
            let rest = rest.strip_prefix(&["wow6432node"]).unwrap_or(rest);
            match rest {
                ["microsoft", "windows", "currentversion", "capabilityaccessmanager", "consentstore", _, "nonpackaged", exe] => exe.contains('#'),
                ["microsoft", "windows", "currentversion", "explorer", "desktop" | "mycomputer", "namespace", clsid] => clsid.starts_with('{'),
                ["microsoft", "windows", "currentversion", "explorer", "autoplayhandlers", "handlers", _] => true,
                ["microsoft", "windows", "windows error reporting", "localdumps", exe] => exe.ends_with(".exe"),
                ["microsoft", "radar", "heapleakdetection", "diagnosedapplications", exe] => exe.ends_with(".exe"),
                ["microsoft", "tracing", key] => key.ends_with("_rasapi32") || key.ends_with("_rasmancs"),
                ["microsoft", "edge", "nativemessaginghosts", _] => true,
                _ => false,
            }
        }
        _ => false,
    }
}

/// Claves dentro de `Classes` (lo que se ve como HKCR).
fn is_protected_class_key(rest: &[&str]) -> bool {
    let Some(&top) = rest.first() else { return true };
    const SYSTEM_CLASSES: &[&str] = &[
        "*", "directory", "folder", "drive", "allfilesystemobjects", "exefile", "dllfile", "lnkfile", "batfile",
        "cmdfile", "comfile", "regfile", "msi.package", "inffile", "txtfile", "htmlfile", "http", "https", "mailto",
        "clsid", "interface", "typelib", "appid", "installer", "local settings", "wow6432node", "systemfileassociations",
        "unknown", "applications", "mime", "protocols", "directshow", "media type", "mediafoundation", "shell",
        "launcher.systemsettings", "microsoft.website", "ms-settings", "jpegfile", "pngfile", "giffile", "paint.picture",
    ];
    const SYSTEM_EXTENSIONS: &[&str] = &[
        ".exe", ".dll", ".lnk", ".bat", ".cmd", ".com", ".reg", ".msi", ".inf", ".sys", ".txt", ".url", ".scr",
        ".cpl", ".ps1", ".vbs", ".js", ".htm", ".html", ".zip", ".jpg", ".png",
    ];
    if top.starts_with('.') {
        // Una extensión nunca se borra entera (otros programas pueden usarla).
        return true;
    }
    if rest.len() == 1 {
        return SYSTEM_CLASSES.contains(&top) || top.starts_with("windows.") || top.starts_with("microsoft.");
    }
    match top {
        // Registro de Windows Installer de un producto: Installer\Products\<packed>.
        "installer" => !(rest.len() == 3 && (rest[1] == "products" || rest[1] == "features")),
        // CLSID\{guid}, TypeLib\{guid}, Applications\x.exe: permitidas (con pruebas).
        "clsid" | "typelib" | "applications" => rest.len() != 2,
        "wow6432node" => !(rest.len() == 3 && rest[1] == "clsid"),
        // Verbos de shell y manejadores dentro de clases del sistema:
        // *\shell\Verbo, Directory\Background\shell\Verbo, *\shellex\ContextMenuHandlers\Nombre...
        _ if SYSTEM_CLASSES.contains(&top) || SYSTEM_EXTENSIONS.contains(&top) => {
            let r: Vec<&str> = rest.iter().skip(1).copied().collect();
            let r: Vec<&str> = if r.first() == Some(&"background") { r[1..].to_vec() } else { r };
            let ok = (r.len() == 2 && r[0] == "shell") || (r.len() == 3 && r[0] == "shellex");
            !ok
        }
        // Subclave de un ProgID del programa: se permite.
        _ => false,
    }
}

/// ¿Es seguro usar esta carpeta como «carpeta del programa»?
/// Rechaza raíces, carpetas del sistema y carpetas compartidas con otros programas.
/// `other_dirs`: carpetas de los demás programas instalados, ya normalizadas, con su nombre.
pub fn validate_anchor(p: &Platform, dir: &str, prog: &Program, other_dirs: &[(String, String)]) -> Result<(), String> {
    let n = norm(dir);
    if is_protected_path(p, dir) {
        return Err("protegida".into());
    }
    // Dentro de un perfil, un programa solo vive en AppData o en una carpeta «.algo».
    // Nunca en Documentos, Escritorio, Descargas, OneDrive o un proyecto del usuario.
    if let Some(segs) = profile_segments(&p.dirs, &n) {
        let ok = segs.len() >= 3 && (segs[1] == "appdata" || segs[1].starts_with('.'));
        if !ok {
            return Err("carpeta personal del usuario".into());
        }
    }
    // En otras unidades, una carpeta de primer nivel (D:\Juegos) solo vale si se llama como el programa.
    if winpath::depth(&n) < 2 {
        let keys = NameKeys::new(prog.search_name(), prog.publisher.as_deref());
        if keys.product_match(&winpath::file_name(dir)) < NameMatch::ExactShort {
            return Err("demasiado general".into());
        }
    }
    // Directamente bajo una raíz de datos con un nombre genérico (AppData\Local\Programs).
    let name = winpath::file_name(dir).to_lowercase();
    if ["programs", "common", "shared", "bin", "temp", "games", "apps", "tools"].contains(&name.as_str()) {
        return Err("demasiado general".into());
    }
    // La carpeta común de complementos (`Common Files\VST3`, `obs-plugins\64bit`) es de todos.
    if ["vst", "vst2", "vst3", "vstplugins", "plug-ins", "plugins", "addons", "extensions", "obs-plugins"].contains(&name.as_str()) {
        return Err("demasiado general".into());
    }
    if ["64bit", "32bit", "x64", "x86", "data", "mods"].contains(&name.as_str()) && other_dirs.iter().any(|(on, _)| n != *on && winpath::within_norm(&n, on)) {
        return Err("demasiado general".into());
    }
    for (on, other_name) in other_dirs {
        // La carpeta contiene la de otro programa (carpeta del fabricante, biblioteca de juegos)
        // o es la misma.
        if winpath::within_norm(on, &n) {
            return Err(format!("compartida con {other_name}"));
        }
    }
    Ok(())
}

/// Aquí se guardan desinstaladores, piezas y datos: que haya algo suyo no dice que viva ahí.
const NOT_A_HOME: &[&str] = &[r"\programdata\", r"\appdata\roaming\", r"\installshield installation information\", r"\common files\", r"\windows\"];

/// ¿La carpeta tiene dentro, a primer nivel, la de otro programa instalado? Hay programas MSI que
/// solo dejan esa pista: que se llama como ellos. Si el otro vive en otro sitio es una pieza que se
/// llama igual, como la carpeta `PuTTY` de WinSCP. `other_dirs`: como en [`validate_anchor`].
pub fn contains_other_program(p: &Platform, dir: &str, others: &[(NameKeys, String)], other_dirs: &[(String, String)]) -> Option<String> {
    let at = norm(dir);
    p.fs.list_dir(dir).into_iter().filter(|e| e.is_dir).find_map(|e| {
        let same: Vec<&(NameKeys, String)> = others.iter().filter(|(k, _)| k.product_match(&e.name) == NameMatch::Exact).collect();
        let first = same.first()?;
        // Con dos versiones instaladas, una puede estar fuera y la otra ser justo esta.
        (homes_outside(p, &at, &same, other_dirs) < same.len()).then(|| first.1.clone())
    })
}

/// En cuántos sitios distintos, fuera de `dir`, vive de verdad alguno de esos programas: una carpeta
/// con su nombre y un ejecutable. La dice él, o está donde se instalan los programas (y entonces el
/// ejecutable también se llama así: una carpeta vacía o la de su lanzador no es él).
fn homes_outside(p: &Platform, dir: &str, same: &[&(NameKeys, String)], other_dirs: &[(String, String)]) -> usize {
    let outside = |at: &str| !winpath::within_norm(at, dir) && !NOT_A_HOME.iter().any(|x| format!(r"{at}\").contains(x));
    let named = |s: &str| same.iter().any(|(k, _)| k.product_match(s) == NameMatch::Exact);
    let exe = |at: &str, any: bool| {
        let has = |d: &str| p.fs.list_dir(d).iter().any(|f| !f.is_dir && f.name.to_lowercase().strip_suffix(".exe").is_some_and(|stem| any || named(stem)));
        has(at) || has(&winpath::join(at, "bin"))
    };
    let mut homes: Vec<String> =
        other_dirs.iter().filter(|(at, who)| same.iter().any(|(_, n)| n == who) && outside(at) && at.split('\\').any(named) && exe(at, true)).map(|(at, _)| at.clone()).collect();
    let d = &p.dirs;
    let programs = if d.local_app_data.is_empty() { String::new() } else { winpath::join(&d.local_app_data, "Programs") };
    let folders = |d: &str| p.fs.list_dir(d).into_iter().filter(|e| e.is_dir && !e.is_link).map(|e| e.path).collect::<Vec<_>>();
    for home in [&d.program_files, &d.program_files_x86, &programs].into_iter().filter(|r| !r.is_empty()).flat_map(|r| folders(r)) {
        if named(&winpath::file_name(&home)) {
            // Suelto, o una carpeta por versión (`Python\Python312`).
            let found = if exe(&home, false) { vec![home] } else { folders(&home).into_iter().filter(|v| exe(v, false)).collect() };
            homes.extend(found.iter().map(|h| norm(h)).filter(|h| outside(h)));
        }
    }
    // Una dentro de otra es la misma.
    homes.sort_by_key(|h| h.len());
    let mut out: Vec<String> = Vec::new();
    for h in homes {
        if !out.iter().any(|o| winpath::within_norm(&h, o)) {
            out.push(h);
        }
    }
    out.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> KnownDirs {
        KnownDirs::standard("Ana")
    }

    #[test]
    fn protected_paths() {
        let d = dirs();
        for p in [
            r"C:\", r"C:\Windows", r"C:\Windows\System32\drivers\x.sys", r"C:\Program Files", r"C:\Users",
            r"C:\Users\Ana", r"C:\Users\Ana\AppData", r"C:\Users\Ana\AppData\Roaming", r"C:\Users\Ana\Documents",
            r"C:\ProgramData\Microsoft", r"C:\ProgramData\Microsoft\Windows\Start Menu",
            r"C:\Program Files\Common Files", r"C:\Program Files\Common Files\microsoft shared\ink",
            r"C:\Program Files\Windows Defender", r"C:\Users\Ana\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
            r"C:\ProgramData\Raiz\quarantine\x", r"C:\Users\Ana\AppData\Local\Raiz\raiz.log", r"C:\Users\Ana\AppData\Roaming\Raiz", r"C:\Users\Ana\AppData\Local\Packages", r"D:\", r"\\server\share",
            r"C:\Program Files\Foo\..\..\Windows", r"C:\Windows.\System32", r"C:\PROGRA~1\WINDOW~1",
            r"C:\PROGRA~1\COMMON~1", r"C:\Users\Bob", r"C:\Users\Ana\OneDrive", r"C:\Users\Ana\source",
            r"C:\Users\Bob\Documents", r"C:\Users\Ana\AppData\Local\D3DSCache", r"C:\ProgramData\Package Cache", r"C:\Users\Ana\AppData\Local\VirtualStore",
        ] {
            assert!(is_protected_path_dirs(&d, p), "debería estar protegida: {p}");
        }
        for p in [
            r"C:\Program Files\Mozilla Firefox", r"C:\Program Files (x86)\Common Files\Steam",
            r"C:\Users\Ana\AppData\Roaming\Mozilla\Firefox", r"C:\ProgramData\SearchBoost",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Firefox.lnk",
            r"C:\Users\Ana\AppData\Local\Packages\Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe",
            r"D:\Juegos\Hollow Grove", r"C:\Users\Ana\AppData\Local\Programs\Cosa", r"C:\ProgramData\Package Cache\{5a1b}",
        ] {
            assert!(!is_protected_path_dirs(&d, p), "no debería estar protegida: {p}");
        }
    }

    #[test]
    fn los_rastros_permiten_solo_la_clave_exacta() {
        use Hive::*;
        for (h, k) in [
            (CurrentUser, r"Control Panel\NotifyIconSettings"),
            (CurrentUser, r"Control Panel\NotifyIconSettings\x"),
            (LocalMachine, r"Control Panel\NotifyIconSettings\1"),
            (CurrentUser, r"System\GameConfigStore\Children"),
            (LocalMachine, r"SYSTEM\CurrentControlSet\Services\EventLog\Application"),
            (LocalMachine, r"SOFTWARE\Microsoft\Tracing"),
            (CurrentUser, r"Software\Microsoft\Edge\NativeMessagingHosts"),
            (LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged"),
            (LocalMachine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe"),
            (LocalMachine, r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps"),
        ] {
            assert!(is_protected_key(h, k), "debería estar protegida: {k}");
        }
        let d = dirs();
        for p in [r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive", r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\Kernel_1", r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive\AppCrash_a\x"] {
            assert!(is_protected_path_dirs(&d, p), "debería estar protegida: {p}");
        }
    }

    #[test]
    fn protected_keys() {
        use Hive::*;
        for k in [
            "SOFTWARE", r"SOFTWARE\Microsoft", r"SOFTWARE\Mozilla", r"SOFTWARE\Classes", r"SOFTWARE\Classes\CLSID",
            r"SOFTWARE\Classes\.html", r"SOFTWARE\Classes\exefile", r"SOFTWARE\Classes\*",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            r"SYSTEM\CurrentControlSet\Services", r"SYSTEM\CurrentControlSet\Control", r"SOFTWARE\WOW6432Node",
            r"SOFTWARE\Classes\*\shell", r"SOFTWARE\Policies\Foo", r"SOFTWARE\Adobe", r"SOFTWARE\WOW6432Node\Google",
        ] {
            assert!(is_protected_key(LocalMachine, k), "debería estar protegida: {k}");
        }
        for k in [
            r"SOFTWARE\Mozilla\Mozilla Firefox", r"SOFTWARE\WOW6432Node\Valve\Steam",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\firefox.exe",
            r"SOFTWARE\Classes\CLSID\{23170F69-40C1-278A-1000-000100020000}", r"SOFTWARE\Classes\VLC.mp4",
            r"SOFTWARE\Classes\*\shell\VSCode", r"SOFTWARE\Classes\Directory\Background\shell\VSCode",
            r"SOFTWARE\Classes\*\shellex\ContextMenuHandlers\7-Zip", r"SYSTEM\CurrentControlSet\Services\MozillaMaintenance",
            r"SOFTWARE\Classes\Installer\Products\68AB67CA330133017706CB5110E47A00",
            r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB", r"SOFTWARE\7-Zip", r"SOFTWARE\WOW6432Node\WinRAR",
        ] {
            assert!(!is_protected_key(LocalMachine, k), "no debería estar protegida: {k}");
        }
    }
}
