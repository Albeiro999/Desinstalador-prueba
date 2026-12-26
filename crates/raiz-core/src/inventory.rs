//! Inventario de programas instalados (registro + Microsoft Store).
use std::io;

use chrono::NaiveDate;

use crate::cmdline;
use crate::model::{Hive, InstallerKind, Program, ProgramSource, RegKeyRef};
use crate::platform::{Platform, RegValue};
use crate::{store, winpath};

const UNINSTALL_64: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_USER: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

const RUNTIME_MARKERS: &[&str] = &[
    "visual c++",
    "redistributable",
    ".net runtime",
    ".net framework",
    "windows desktop runtime",
    "asp.net core",
    "directx",
    "vcredist",
    "webview2 runtime",
    "java(tm) se runtime",
    "microsoft edge webview2",
];

/// ¿El nombre es el de un runtime compartido (Visual C++, .NET, DirectX...)?
pub fn is_runtime_name(name: &str) -> bool {
    let n = name.to_lowercase();
    RUNTIME_MARKERS.iter().any(|m| n.contains(m))
}

fn text(values: &[RegValue], name: &str) -> Option<String> {
    values
        .iter()
        .find(|v| v.name.eq_ignore_ascii_case(name))
        .and_then(|v| v.as_string())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn number(values: &[RegValue], name: &str) -> Option<u32> {
    values.iter().find(|v| v.name.eq_ignore_ascii_case(name)).and_then(|v| v.as_u32())
}

fn is_kb_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() > 2 && b[..2].eq_ignore_ascii_case(b"KB") && b[2].is_ascii_digit()
}

fn is_msiexec(exe: &str) -> bool {
    let n = winpath::file_name(exe).to_ascii_lowercase();
    n == "msiexec.exe" || n == "msiexec"
}

/// Dirección de una página, sin espacios ni comillas que puedan colar otra cosa.
fn is_web(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    (l.starts_with("https://") || l.starts_with("http://")) && u.len() < 500 && !u.contains(|c: char| c.is_whitespace() || c.is_control() || "\"'<>`|^".contains(c))
}

/// `all`: todas las entradas, también las que no son programas para quitar (componentes,
/// actualizaciones, sin orden de desinstalar); sin nombre, el de la clave.
fn read_entry(p: &Platform, hive: Hive, base: &str, sub: &str, tag: &str, values: Vec<RegValue>, all: bool) -> Option<Program> {
    let path = format!("{base}\\{sub}");
    let name = match text(&values, "DisplayName") {
        Some(n) => n,
        None if all => sub.to_string(),
        None => return None,
    };
    if !all {
        if number(&values, "SystemComponent") == Some(1) || text(&values, "ParentKeyName").is_some() {
            return None;
        }
        if let Some(rt) = text(&values, "ReleaseType") {
            let rt = rt.to_lowercase();
            if ["update", "hotfix", "security update", "service pack"].contains(&rt.as_str()) {
                return None;
            }
        }
        if is_kb_name(&name) {
            return None;
        }
    }
    let uninstall_string = text(&values, "UninstallString");
    let quiet = text(&values, "QuietUninstallString");
    let install_location = text(&values, "InstallLocation")
        .map(|l| p.expand_path(&l))
        .filter(|l| !l.is_empty());
    if !all && uninstall_string.is_none() && quiet.is_none() && install_location.is_none() {
        return None;
    }

    // Ejecutable del desinstalador.
    let cmd_src = uninstall_string.as_deref().or(quiet.as_deref());
    let uninstall_exe = cmd_src
        .and_then(|c| cmdline::split_command(&p.expand(c), &|s| cmdline::is_file(p, s)))
        .map(|(exe, _)| winpath::clean(&exe))
        .filter(|e| !e.is_empty());

    let msi_product_code = {
        let from_key = sub.starts_with('{') && number(&values, "WindowsInstaller") == Some(1);
        let key_code = if from_key { cmdline::pack_guid(sub).map(|_| sub.to_ascii_uppercase()) } else { None };
        key_code.or_else(|| uninstall_string.as_deref().and_then(cmdline::msi_code_from))
    };

    // Muchos MSI no dicen dónde están, pero Windows Installer lo sabe.
    let install_location = install_location.or_else(|| crate::msi::install_dir(p, msi_product_code.as_deref()?));

    let mut installer = cmdline::detect_installer(p, sub, &values, uninstall_exe.as_deref());
    if msi_product_code.is_some() && installer == InstallerKind::Unknown {
        installer = InstallerKind::Msi;
    }

    let is_broken = installer != InstallerKind::Msi
        && match &uninstall_exe {
            Some(exe) if !is_msiexec(exe) && !p.fs.exists(exe) => {
                install_location.as_deref().map(|l| !p.fs.exists(l)).unwrap_or(true)
            }
            _ => false,
        };

    let install_date = text(&values, "InstallDate").and_then(|d| {
        if d.len() == 8 { NaiveDate::parse_from_str(&d, "%Y%m%d").ok() } else { None }
    });
    let estimated_size = number(&values, "EstimatedSize").map(|kb| u64::from(kb) * 1024);

    Some(Program {
        id: format!("reg:{tag}:{sub}"),
        is_runtime: is_runtime_name(&name),
        name,
        publisher: text(&values, "Publisher"),
        version: text(&values, "DisplayVersion"),
        install_location,
        uninstall_string,
        quiet_uninstall_string: quiet,
        display_icon: text(&values, "DisplayIcon"),
        install_date,
        estimated_size,
        registry_key: Some(RegKeyRef::new(hive, path)),
        msi_product_code,
        installer,
        source: ProgramSource::Registry,
        is_broken,
        store: None,
        website: ["URLInfoAbout", "HelpLink", "URLUpdateInfo"].iter().filter_map(|n| text(&values, n)).find(|u| is_web(u)),
    })
}

/// Programas clásicos de las claves Uninstall (HKLM 64, HKLM 32, HKCU).
pub fn registry_programs(p: &Platform) -> Vec<Program> {
    let mut out: Vec<Program> = Vec::new();
    let mut seen64: Vec<((String, String), Option<String>)> = Vec::new();
    for (hive, base, tag) in [
        (Hive::LocalMachine, UNINSTALL_64, "HKLM64"),
        (Hive::LocalMachine, UNINSTALL_32, "HKLM32"),
        (Hive::CurrentUser, UNINSTALL_USER, "HKCU"),
    ] {
        for sub in p.reg.subkeys(hive, base) {
            let values = p.reg.values(hive, &format!("{base}\\{sub}"));
            let Some(prog) = read_entry(p, hive, base, &sub, tag, values, false) else { continue };
            // La misma entrada escrita en las dos vistas. Si dicen carpetas distintas, son dos instalaciones.
            let key = (prog.name.to_lowercase(), prog.version.clone().unwrap_or_default().to_lowercase());
            let dir = prog.install_location.as_deref().map(winpath::norm);
            match tag {
                "HKLM64" => {
                    seen64.push((key, dir));
                }
                "HKLM32" if seen64.iter().any(|(k, d)| *k == key && (d.is_none() || dir.is_none() || *d == dir)) => continue,
                _ => {}
            }
            out.push(prog);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out
}

fn sorted(mut v: Vec<Program>) -> Vec<Program> {
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    v
}

/// Aplicaciones de Microsoft Store desinstalables.
pub fn store_programs(p: &Platform) -> Vec<Program> {
    let apps = p.sys.store_apps().into_iter();
    sorted(apps.filter(|a| !a.is_framework && !a.non_removable && (a.signature_kind == "Store" || a.signature_kind == "Developer")).map(|a| store::describe(p, a)).collect())
}

/// Todo lo que Windows tiene instalado, sin filtrar: también componentes, actualizaciones,
/// entradas sin desinstalador y apps de la Store de todos los usuarios. Sirve para saber si
/// algo sigue instalado, no para enseñarlo. Cualquier fallo de lectura es un error: con una
/// lista incompleta no se puede decir que algo ya no está.
pub fn everything(p: &Platform) -> io::Result<Vec<Program>> {
    let mut out = Vec::new();
    for (hive, base, tag) in [(Hive::LocalMachine, UNINSTALL_64, "HKLM64"), (Hive::LocalMachine, UNINSTALL_32, "HKLM32"), (Hive::CurrentUser, UNINSTALL_USER, "HKCU")] {
        // Una rama que no existe (nadie instaló nada para este usuario) está vacía; otro fallo, no se sabe.
        let subs = match p.reg.try_subkeys(hive, base) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => r?,
        };
        for sub in subs {
            let values = p.reg.try_values(hive, &format!("{base}\\{sub}"))?;
            out.extend(read_entry(p, hive, base, &sub, tag, values, true));
        }
    }
    out.extend(p.sys.all_store_apps()?.into_iter().map(store::program));
    Ok(sorted(out))
}

const PROFILE_LIST: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

/// SID de una cuenta de persona, no de un servicio de Windows.
fn is_person(sid: &str) -> bool {
    ["S-1-5-21-", "S-1-12-1-"].iter().any(|pre| sid.get(..pre.len()).is_some_and(|h| h.eq_ignore_ascii_case(pre)))
}

/// El SID, escrito siempre igual. `S-1-5-21-…-1001.bak` es el perfil de la cuenta `S-1-5-21-…-1001`.
fn who(sid: &str) -> String {
    sid.to_ascii_lowercase().trim_end_matches(".bak").to_string()
}

/// Las personas que usan el equipo: las que tienen su carpeta de perfil. `None` si no se sabe.
fn accounts(p: &Platform) -> Option<Vec<String>> {
    let lives = |sid: &str| match p.reg.try_values(Hive::LocalMachine, &format!(r"{PROFILE_LIST}\{sid}")) {
        Ok(v) => text(&v, "ProfileImagePath").map(|d| p.expand_path(&d)).is_some_and(|d| !d.is_empty() && !p.fs.missing(&d)),
        Err(_) => true,
    };
    let subs = p.reg.try_subkeys(Hive::LocalMachine, PROFILE_LIST).ok()?;
    let mut all: Vec<String> = subs.iter().filter(|s| is_person(s) && lives(s)).map(|s| who(s)).collect();
    all.sort();
    all.dedup();
    Some(all)
}

/// ¿Hay en el equipo otra persona además de quien mira la pantalla? Si no se sabe quién mira,
/// vale que haya más de una; si no se puede leer, se supone que sí.
pub fn other_people(p: &Platform) -> bool {
    let Some(all) = accounts(p) else { return true };
    match p.sys.user_sid() {
        Some(me) => all.iter().any(|s| *s != who(&me)),
        None => all.len() > 1,
    }
}

/// ¿Tiene otra persona del equipo esta app de la Store? Windows cuenta también las cuentas que ya
/// se borraron, y esas no la usan. `None` si no se sabe.
pub(crate) fn others_have(p: &Platform, full_name: &str) -> Option<bool> {
    let having = p.sys.store_app_users(full_name).ok()?;
    if having.is_empty() {
        return Some(false);
    }
    let (me, all) = (who(&p.sys.user_sid()?), accounts(p)?);
    Some(having.iter().map(|s| who(s)).any(|s| s != me && (!is_person(&s) || all.contains(&s))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::model::{ProcessInfo, StoreApp, IconImage};
    use crate::platform::{KnownDirs, System};
    use std::collections::HashMap;
    use std::io;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    struct StoreSys {
        inner: NullSystem,
        apps: Vec<StoreApp>,
        sid: Option<String>,
        fail_all: bool,
    }
    impl System for StoreSys {
        fn processes(&self) -> Vec<ProcessInfo> { self.inner.processes() }
        fn kill_process(&self, pid: u32) -> io::Result<()> { self.inner.kill_process(pid) }
        fn run_and_wait(&self, e: &str, c: &str, x: &crate::wait::WaitCtx) -> io::Result<Option<i32>> { self.inner.run_and_wait(e, c, x) }
        fn open_url(&self, u: &str) -> io::Result<()> { self.inner.open_url(u) }
        fn stop_and_delete_service(&self, n: &str) -> io::Result<()> { self.inner.stop_and_delete_service(n) }
        fn delete_task(&self, n: &str) -> io::Result<()> { self.inner.delete_task(n) }
        fn create_task_from_xml(&self, n: &str, x: &str) -> io::Result<()> { self.inner.create_task_from_xml(n, x) }
        fn create_restore_point(&self, d: &str) -> io::Result<()> { self.inner.create_restore_point(d) }
        fn store_apps(&self) -> Vec<StoreApp> { self.apps.clone() }
        fn remove_store_app(&self, f: &str, last: bool) -> io::Result<()> { self.inner.remove_store_app(f, last) }
        fn short_path(&self, p: &str) -> Option<String> { self.inner.short_path(p) }
        fn file_icon(&self, p: &str, s: u32) -> Option<IconImage> { self.inner.file_icon(p, s) }
        fn pick_window_process(&self, t: Duration, c: &AtomicBool) -> Option<ProcessInfo> { self.inner.pick_window_process(t, c) }
        fn notify_changes(&self) { self.inner.notify_changes() }
        fn is_elevated(&self) -> bool { self.inner.is_elevated() }
        fn user_language(&self) -> String { self.inner.user_language() }
        fn user_sid(&self) -> Option<String> { self.sid.clone() }
        fn package_text(&self, full_name: &str, resource: &str) -> Option<String> {
            (full_name == "Microsoft.Calc_1.0_x64__abc" && resource == "ms-resource:AppStoreName").then(|| "Calculadora".into())
        }
        fn all_store_apps(&self) -> io::Result<Vec<StoreApp>> {
            if self.fail_all { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(self.apps.clone()) }
        }
    }

    /// Registro que falla al leer lo que se le diga.
    struct Flaky(MemRegistry, &'static str);
    impl Flaky {
        fn check(&self, path: &str) -> io::Result<()> {
            if path.to_lowercase().contains(self.1) { Err(io::Error::from(io::ErrorKind::PermissionDenied)) } else { Ok(()) }
        }
    }
    impl crate::platform::Registry for Flaky {
        fn subkeys(&self, h: Hive, p: &str) -> Vec<String> { self.0.subkeys(h, p) }
        fn values(&self, h: Hive, p: &str) -> Vec<RegValue> { self.0.values(h, p) }
        fn key_exists(&self, h: Hive, p: &str) -> bool { self.0.key_exists(h, p) }
        fn create_key(&self, h: Hive, p: &str) -> io::Result<()> { self.0.create_key(h, p) }
        fn set_value(&self, h: Hive, p: &str, v: &RegValue) -> io::Result<()> { self.0.set_value(h, p, v) }
        fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> { self.0.delete_value(h, p, n) }
        fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> { self.0.delete_key_tree(h, p) }
        fn try_subkeys(&self, h: Hive, p: &str) -> io::Result<Vec<String>> { self.check(p).map(|()| self.0.subkeys(h, p)) }
        fn try_values(&self, h: Hive, p: &str) -> io::Result<Vec<RegValue>> { self.check(p).map(|()| self.0.values(h, p)) }
    }

    fn plat(reg: MemRegistry, fs: MemFs, apps: Vec<StoreApp>) -> Platform {
        plat_with(Arc::new(reg), fs, apps, None, false)
    }

    fn plat_with(reg: Arc<dyn crate::platform::Registry>, fs: MemFs, apps: Vec<StoreApp>, sid: Option<&str>, fail_all: bool) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform {
            reg,
            fs: Arc::new(fs),
            sys: Arc::new(StoreSys { inner: NullSystem::default(), apps, sid: sid.map(String::from), fail_all }),
            env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
            dirs,
            demo: true,
        }
    }

    fn entry(reg: &MemRegistry, hive: Hive, base: &str, key: &str, vals: Vec<RegValue>) {
        for v in vals {
            reg.put(hive, &format!("{base}\\{key}"), v);
        }
    }

    fn app(name: &str, fw: bool, nr: bool, sig: &str) -> StoreApp {
        StoreApp {
            name: name.into(),
            display_name: None,
            opens_several: false,
            app_id: None,
            in_start: None,
            publisher: None,
            version: Some("1.0".into()),
            full_name: format!("{name}_1.0_x64__abc"),
            family_name: format!("{name}_abc"),
            install_location: Some(format!(r"C:\Program Files\WindowsApps\{name}")),
            is_framework: fw,
            non_removable: nr,
            signature_kind: sig.into(),
        }
    }

    #[test]
    fn reads_registry() {
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        fs.add_file(r"C:\Program Files\Foo\unins000.exe", 10, t);
        fs.add_dir(r"C:\Program Files\Foo", t);
        fs.add_file(r"C:\Program Files\Bar\uninst.exe", 10, t);
        let b = UNINSTALL_64;
        entry(&reg, Hive::LocalMachine, b, "Foo_is1", vec![
            RegValue::sz("DisplayName", " Foo App "),
            RegValue::sz("Publisher", "Foo Inc"),
            RegValue::sz("DisplayVersion", "1.2"),
            RegValue::expand_sz("InstallLocation", r"%ProgramFiles%\Foo\"),
            RegValue::sz("UninstallString", r#""C:\Program Files\Foo\unins000.exe" /SILENT"#),
            RegValue::sz("InstallDate", "20240315"),
            RegValue::dword("EstimatedSize", 100),
        ]);
        entry(&reg, Hive::LocalMachine, b, "{AC76BA86-1033-1033-7760-BC15014EA700}", vec![
            RegValue::sz("DisplayName", "Adobe Reader"),
            RegValue::sz("UninstallString", "MsiExec.exe /I{AC76BA86-1033-1033-7760-BC15014EA700}"),
            RegValue::dword("WindowsInstaller", 1),
            RegValue::sz("InstallDate", "2024-03-15"),
        ]);
        entry(&reg, Hive::LocalMachine, b, "Bar", vec![
            RegValue::sz("DisplayName", "Bar"),
            RegValue::sz("UninstallString", r"C:\Program Files\Bar\uninst.exe"),
        ]);
        entry(&reg, Hive::LocalMachine, b, "Broken", vec![
            RegValue::sz("DisplayName", "Broken App"),
            RegValue::sz("UninstallString", r#""C:\Gone\u.exe""#),
            RegValue::sz("InstallLocation", r"C:\Gone"),
        ]);
        entry(&reg, Hive::LocalMachine, b, "NotBroken", vec![
            RegValue::sz("DisplayName", "Folder Only"),
            RegValue::sz("UninstallString", r#""C:\Gone\u.exe""#),
            RegValue::sz("InstallLocation", r"C:\Program Files\Foo"),
        ]);
        entry(&reg, Hive::LocalMachine, b, "VC", vec![
            RegValue::sz("DisplayName", "Microsoft Visual C++ 2015-2022 Redistributable (x64)"),
            RegValue::sz("UninstallString", "MsiExec.exe /X{AC76BA86-1033-1033-7760-BC15014EA701}"),
        ]);
        // Excluidos
        entry(&reg, Hive::LocalMachine, b, "Sys", vec![RegValue::sz("DisplayName", "Sys"), RegValue::sz("UninstallString", "x"), RegValue::dword("SystemComponent", 1)]);
        entry(&reg, Hive::LocalMachine, b, "Par", vec![RegValue::sz("DisplayName", "Par"), RegValue::sz("UninstallString", "x"), RegValue::sz("ParentKeyName", "Foo")]);
        entry(&reg, Hive::LocalMachine, b, "Upd", vec![RegValue::sz("DisplayName", "Upd"), RegValue::sz("UninstallString", "x"), RegValue::sz("ReleaseType", "Security Update")]);
        entry(&reg, Hive::LocalMachine, b, "KB1", vec![RegValue::sz("DisplayName", "KB5001234"), RegValue::sz("UninstallString", "x")]);
        entry(&reg, Hive::LocalMachine, b, "NoName", vec![RegValue::sz("UninstallString", "x")]);
        entry(&reg, Hive::LocalMachine, b, "Nothing", vec![RegValue::sz("DisplayName", "Nothing")]);
        // 32 bits duplicado y distinto
        entry(&reg, Hive::LocalMachine, UNINSTALL_32, "Foo_is1", vec![
            RegValue::sz("DisplayName", "Foo App"), RegValue::sz("DisplayVersion", "1.2"), RegValue::sz("UninstallString", r"C:\Program Files\Foo\unins000.exe"),
        ]);
        entry(&reg, Hive::LocalMachine, UNINSTALL_32, "Old", vec![
            RegValue::sz("DisplayName", "aaa Old32"), RegValue::sz("InstallLocation", r"C:\Old"),
        ]);
        entry(&reg, Hive::CurrentUser, UNINSTALL_USER, "Usr", vec![
            RegValue::sz("DisplayName", "User App"), RegValue::sz("UninstallString", r"C:\Program Files\Foo\unins000.exe"),
        ]);

        let p = plat(reg, fs, vec![]);
        let list = registry_programs(&p);
        let names: Vec<&str> = list.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["aaa Old32", "Adobe Reader", "Bar", "Broken App", "Folder Only", "Foo App", "Microsoft Visual C++ 2015-2022 Redistributable (x64)", "User App"]);
        let by = |id: &str| list.iter().find(|x| x.id == id).unwrap();
        let foo = by("reg:HKLM64:Foo_is1");
        assert_eq!(foo.name, "Foo App");
        assert_eq!(foo.install_location.as_deref(), Some(r"C:\Program Files\Foo"));
        assert_eq!(foo.installer, InstallerKind::Inno);
        assert_eq!(foo.estimated_size, Some(102400));
        assert_eq!(foo.install_date, NaiveDate::from_ymd_opt(2024, 3, 15));
        assert!(!foo.is_broken);
        assert!(list.iter().all(|x| x.id != "reg:HKLM32:Foo_is1"));
        let msi = by("reg:HKLM64:{AC76BA86-1033-1033-7760-BC15014EA700}");
        assert_eq!(msi.installer, InstallerKind::Msi);
        assert_eq!(msi.msi_product_code.as_deref(), Some("{AC76BA86-1033-1033-7760-BC15014EA700}"));
        assert!(!msi.is_broken);
        assert_eq!(msi.install_date, None);
        assert!(by("reg:HKLM64:Broken").is_broken);
        assert!(!by("reg:HKLM64:NotBroken").is_broken);
        assert!(!by("reg:HKLM64:Bar").is_broken);
        assert!(by("reg:HKLM64:VC").is_runtime);
        assert!(!by("reg:HKCU:Usr").is_runtime);
        assert!(by("reg:HKLM32:Old").uninstall_string.is_none());
        assert_eq!(by("reg:HKCU:Usr").registry_key.as_ref().unwrap().hive, Hive::CurrentUser);
    }

    #[test]
    fn store_filters() {
        let mut a = app("Good", false, false, "Store");
        a.display_name = Some("Buena App".into());
        let apps = vec![
            a,
            app("Fw", true, false, "Store"),
            app("NoRem", false, true, "Store"),
            app("Sys", false, false, "System"),
            app("Dev", false, false, "Developer"),
        ];
        let p = plat(MemRegistry::new(), MemFs::new(), apps);
        let list = store_programs(&p);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Buena App");
        assert_eq!(list[0].id, "store:Good_1.0_x64__abc");
        assert!(list[0].is_store());
        assert_eq!(list[0].store.as_ref().unwrap().family_name, "Good_abc");
        assert_eq!(list[1].name, "Dev");
    }

    /// Cada app con su nombre, y las que no se abren desde el menú Inicio, con los componentes.
    #[test]
    fn la_store_con_nombres_que_se_entienden() {
        let fs = MemFs::new();
        let card = |name: &str, xml: &str| {
            fs.add_file_bytes(&format!(r"C:\Program Files\WindowsApps\{name}\AppxManifest.xml"), xml.as_bytes().to_vec(), SystemTime::UNIX_EPOCH);
        };
        let xml = |name: &str, by: &str, list: &str| {
            format!(r#"<Package><Properties><DisplayName>{name}</DisplayName><PublisherDisplayName>{by}</PublisherDisplayName></Properties><Applications><Application Id="App"><uap:VisualElements AppListEntry="{list}"/></Application></Applications></Package>"#)
        };
        card("Microsoft.Calc", &xml("ms-resource:AppStoreName", "Microsoft Corporation", "default"));
        card("Microsoft.WebpImageExtension", &xml("Webp Image Extensions", "Microsoft Corporation", "none"));
        card("Acme.Oficina", &xml("Oficina", "Acme", "default"));
        card("453637B3.Music", &xml("ms-resource:NoSeSabe", "Music AB", "default"));
        let with = |name: &str, publisher: &str, shown: Option<&str>, in_start: Option<bool>| StoreApp {
            publisher: Some(publisher.into()),
            display_name: shown.map(String::from),
            app_id: shown.map(|_| format!("{name}_abc!Main")),
            in_start,
            ..app(name, false, false, "Store")
        };
        let code = "24803D75-212C-471A-BC57-9EF86AB91435";
        let apps = vec![
            with("Microsoft.Calc", "Microsoft Corporation", None, None),
            with("Microsoft.WebpImageExtension", "Microsoft Corporation", None, Some(false)),
            with("453637B3.Music", code, None, Some(false)),
            with("Acme.Chat", code, Some("Chat"), Some(true)),
            with("Microsoft.Xbox.TCUI", "Microsoft Corporation", None, Some(false)),
            with("Acme.Desconocida", code, None, None),
            // Pone varias cosas en el menú Inicio: vale el nombre de todo, si se sabe.
            StoreApp { opens_several: true, ..with("Acme.Oficina", "Acme", Some("Hojas"), Some(true)) },
            StoreApp { opens_several: true, ..with("Acme.Correo", "Acme", Some("Agenda"), Some(true)) },
        ];
        let p = plat(MemRegistry::new(), fs, apps);
        let list = store_programs(&p);
        let seen: Vec<_> = list.iter().map(|x| (x.name.as_str(), x.publisher.as_deref(), x.is_runtime, x.display_icon.as_deref().unwrap_or_default())).collect();
        assert_eq!(
            seen,
            [
                ("Agenda", Some("Acme"), false, r"shell:AppsFolder\Acme.Correo_abc!Main"),
                ("Calculadora", Some("Microsoft Corporation"), false, r"shell:AppsFolder\Microsoft.Calc_abc!App"),
                ("Chat", None, false, r"shell:AppsFolder\Acme.Chat_abc!Main"),
                // Su ficha no se puede leer y no se sabe si sale en el menú Inicio: mejor enseñarla.
                ("Desconocida", None, false, ""),
                ("Music", Some("Music AB"), false, r"shell:AppsFolder\453637B3.Music_abc!App"),
                ("Oficina", Some("Acme"), false, r"shell:AppsFolder\Acme.Oficina_abc!Main"),
                ("Webp Image Extensions", Some("Microsoft Corporation"), true, ""),
                ("Xbox TCUI", Some("Microsoft Corporation"), true, ""),
            ]
        );
        // A una pieza se la busca por su nombre técnico: el otro puede ser el de un programa.
        let by = |n: &str| list.iter().find(|x| x.name == n).unwrap().search_name().to_string();
        assert_eq!((by("Webp Image Extensions"), by("Calculadora")), ("Microsoft.WebpImageExtension".into(), "Calculadora".into()));
    }

    #[test]
    fn runtime_names() {
        assert!(is_runtime_name("Microsoft .NET Runtime - 8.0.1"));
        assert!(is_runtime_name("DIRECTX Extra"));
        assert!(!is_runtime_name("Firefox"));
    }

    #[test]
    fn everything_no_filtra_nada() {
        let reg = MemRegistry::new();
        let b = UNINSTALL_64;
        entry(&reg, Hive::LocalMachine, b, "Sys", vec![RegValue::sz("DisplayName", "Sys"), RegValue::dword("SystemComponent", 1)]);
        entry(&reg, Hive::LocalMachine, b, "Par", vec![RegValue::sz("DisplayName", "Par"), RegValue::sz("UninstallString", "x"), RegValue::sz("ParentKeyName", "Foo")]);
        entry(&reg, Hive::LocalMachine, b, "Upd", vec![RegValue::sz("DisplayName", "Upd"), RegValue::sz("ReleaseType", "Security Update")]);
        entry(&reg, Hive::LocalMachine, b, "KB1", vec![RegValue::sz("DisplayName", "KB5001234")]);
        entry(&reg, Hive::LocalMachine, b, "SinNombre", vec![RegValue::sz("UninstallString", "x")]);
        entry(&reg, Hive::LocalMachine, b, "NombreVacio", vec![RegValue::sz("DisplayName", "  ")]);
        entry(&reg, Hive::LocalMachine, b, "Nada", vec![RegValue::sz("DisplayName", "Nada")]);
        entry(&reg, Hive::LocalMachine, UNINSTALL_32, "Foo", vec![RegValue::sz("DisplayName", "Foo")]);
        entry(&reg, Hive::LocalMachine, UNINSTALL_32, "Foo2", vec![RegValue::sz("DisplayName", "Foo")]);
        entry(&reg, Hive::CurrentUser, UNINSTALL_USER, "Usr", vec![RegValue::sz("DisplayName", "User App")]);
        let mut fw = app("Fw", true, false, "Store");
        fw.display_name = Some("Marco".into());
        let p = plat(reg, MemFs::new(), vec![fw, app("Sys", false, true, "System")]);
        let all = everything(&p).unwrap();
        let names: Vec<&str> = all.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["Foo", "Foo", "KB5001234", "Marco", "Nada", "NombreVacio", "Par", "SinNombre", "Sys", "Sys", "Upd", "User App"]);
        assert!(all.iter().any(|x| x.is_store() && x.name == "Marco"), "también los marcos de la Store");
        // Ninguna de esas entradas es un programa para quitar.
        assert!(registry_programs(&p).is_empty());
    }

    #[test]
    fn everything_falla_si_algo_no_se_pudo_leer() {
        let reg = || {
            let r = MemRegistry::new();
            entry(&r, Hive::LocalMachine, UNINSTALL_64, "Ok", vec![RegValue::sz("DisplayName", "Ok")]);
            entry(&r, Hive::LocalMachine, UNINSTALL_64, "Mala", vec![RegValue::sz("DisplayName", "Mala")]);
            r
        };
        let ok = plat_with(Arc::new(Flaky(reg(), "no-existe")), MemFs::new(), vec![], None, false);
        assert_eq!(everything(&ok).unwrap().len(), 2);
        // No se puede listar la rama, ni leer una clave, ni las apps de la Store.
        assert!(everything(&plat_with(Arc::new(Flaky(reg(), "wow6432node")), MemFs::new(), vec![], None, false)).is_err());
        assert!(everything(&plat_with(Arc::new(Flaky(reg(), "uninstall\\mala")), MemFs::new(), vec![], None, false)).is_err());
        assert!(everything(&plat_with(Arc::new(reg()), MemFs::new(), vec![], None, true)).is_err());
    }

    /// Como Windows: una rama que no existe da `NotFound`.
    struct Strict(MemRegistry);
    impl crate::platform::Registry for Strict {
        fn subkeys(&self, h: Hive, p: &str) -> Vec<String> { self.0.subkeys(h, p) }
        fn values(&self, h: Hive, p: &str) -> Vec<RegValue> { self.0.values(h, p) }
        fn key_exists(&self, h: Hive, p: &str) -> bool { self.0.key_exists(h, p) }
        fn create_key(&self, h: Hive, p: &str) -> io::Result<()> { self.0.create_key(h, p) }
        fn set_value(&self, h: Hive, p: &str, v: &RegValue) -> io::Result<()> { self.0.set_value(h, p, v) }
        fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> { self.0.delete_value(h, p, n) }
        fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> { self.0.delete_key_tree(h, p) }
        fn try_subkeys(&self, h: Hive, p: &str) -> io::Result<Vec<String>> {
            if self.0.key_exists(h, p) { Ok(self.0.subkeys(h, p)) } else { Err(io::ErrorKind::NotFound.into()) }
        }
        fn try_values(&self, h: Hive, p: &str) -> io::Result<Vec<RegValue>> {
            if self.0.key_exists(h, p) { Ok(self.0.values(h, p)) } else { Err(io::ErrorKind::NotFound.into()) }
        }
    }

    #[test]
    fn everything_sin_alguna_rama_no_es_un_error() {
        // Un usuario sin nada instalado para él no tiene `HKCU\...\Uninstall`.
        let reg = MemRegistry::new();
        entry(&reg, Hive::LocalMachine, UNINSTALL_64, "Ok", vec![RegValue::sz("DisplayName", "Ok")]);
        let p = plat_with(Arc::new(Strict(reg)), MemFs::new(), vec![], None, false);
        assert_eq!(everything(&p).unwrap().len(), 1);
    }

    const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

    fn profile(reg: &MemRegistry, sid: &str, path: Option<&str>) {
        reg.key(Hive::LocalMachine, &format!(r"{PROFILES}\{sid}"));
        if let Some(path) = path {
            reg.put(Hive::LocalMachine, &format!(r"{PROFILES}\{sid}"), RegValue::expand_sz("ProfileImagePath", path));
        }
    }

    fn people(profiles: &[(&str, Option<&str>)], me: Option<&str>) -> bool {
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        for d in [r"C:\Users\Ana", r"C:\Users\Bob", r"C:\Windows\ServiceProfiles\LocalService"] {
            fs.add_dir(d, SystemTime::UNIX_EPOCH);
        }
        for (sid, path) in profiles {
            profile(&reg, sid, *path);
        }
        other_people(&plat_with(Arc::new(reg), fs, vec![], me, false))
    }

    const ANA: (&str, Option<&str>) = ("S-1-5-21-1-1001", Some(r"C:\Users\Ana"));
    const BOB: (&str, Option<&str>) = ("S-1-5-21-1-1002", Some(r"%SystemDrive%\Users\Bob"));
    const SYSTEM: (&str, Option<&str>) = ("S-1-5-18", Some(r"C:\Windows\system32\config\systemprofile"));
    const SERVICE: (&str, Option<&str>) = ("S-1-5-19", Some(r"C:\Windows\ServiceProfiles\LocalService"));

    #[test]
    fn other_people_cuenta_personas_con_perfil() {
        assert!(!people(&[ANA, SYSTEM, SERVICE], Some("S-1-5-21-1-1001")), "las cuentas del sistema no son personas");
        assert!(people(&[ANA, BOB, SYSTEM], Some("S-1-5-21-1-1001")));
        assert!(people(&[ANA, BOB], Some("s-1-5-21-1-1002")), "sin distinguir mayúsculas: ahora la otra es Ana");
        assert!(!people(&[ANA, ("S-1-5-21-1-1002", Some(r"C:\Users\Fantasma"))], Some("S-1-5-21-1-1001")), "perfil sin carpeta");
        assert!(!people(&[ANA, ("S-1-5-21-1-1002", None)], Some("S-1-5-21-1-1001")), "perfil sin ruta");
        assert!(people(&[ANA, ("S-1-12-1-5-6-7-8", Some(r"C:\Users\Bob"))], Some("S-1-5-21-1-1001")), "cuenta de Microsoft o de la empresa");
        assert!(!people(&[ANA, ("S-1-12-2-5", Some(r"C:\Users\Bob"))], Some("S-1-5-21-1-1001")));
    }

    #[test]
    fn other_people_el_bak_es_la_misma_cuenta() {
        let bak = ("S-1-5-21-1-1001.bak", Some(r"C:\Users\Ana"));
        assert!(!people(&[ANA, bak], Some("S-1-5-21-1-1001")));
        assert!(!people(&[ANA, bak], None));
        assert!(people(&[BOB, bak], Some("S-1-5-21-1-1001")), "el perfil de Bob sigue siendo de otra persona");
        assert!(people(&[ANA, ("S-1-5-21-1-1002.bak", Some(r"C:\Users\Bob"))], Some("S-1-5-21-1-1001")));
    }

    #[test]
    fn other_people_sin_saber_quien_mira() {
        assert!(!people(&[ANA, SYSTEM], None));
        assert!(!people(&[], None));
        assert!(people(&[ANA, BOB], None), "con dos cuentas y sin saber cuál es, hay otra");
        assert!(!people(&[ANA, ("S-1-5-21-1-1002", Some(r"C:\Users\Fantasma"))], None));
    }

    #[test]
    fn other_people_ante_la_duda_dice_que_si() {
        // Perfil del que no se sabe si existe (disco sin responder).
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        fs.add_dir(r"C:\Users\Ana", SystemTime::UNIX_EPOCH);
        profile(&reg, ANA.0, ANA.1);
        profile(&reg, BOB.0, Some(r"D:\Users\Bob"));
        fs.unknown.lock().unwrap().push(r"D:\Users\Bob".into());
        assert!(other_people(&plat_with(Arc::new(reg), fs, vec![], Some(ANA.0), false)));
        // Lista de perfiles ilegible.
        let reg = MemRegistry::new();
        profile(&reg, ANA.0, ANA.1);
        assert!(other_people(&plat_with(Arc::new(Flaky(reg, "profilelist")), MemFs::new(), vec![], Some(ANA.0), false)));
        // Perfil ilegible.
        let reg = MemRegistry::new();
        profile(&reg, ANA.0, ANA.1);
        profile(&reg, BOB.0, BOB.1);
        assert!(other_people(&plat_with(Arc::new(Flaky(reg, "1002")), MemFs::new(), vec![], Some(ANA.0), false)));
    }
}
