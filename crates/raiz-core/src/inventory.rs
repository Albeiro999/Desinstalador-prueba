//! Inventario de programas instalados (registro + Microsoft Store).
use std::collections::HashSet;

use chrono::NaiveDate;

use crate::cmdline;
use crate::model::{Hive, InstallerKind, Program, ProgramSource, RegKeyRef, StoreInfo};
use crate::platform::{Platform, RegValue};
use crate::winpath;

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

fn read_entry(p: &Platform, hive: Hive, base: &str, sub: &str, tag: &str) -> Option<Program> {
    let path = format!("{base}\\{sub}");
    let values = p.reg.values(hive, &path);
    let name = text(&values, "DisplayName")?;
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
    let uninstall_string = text(&values, "UninstallString");
    let quiet = text(&values, "QuietUninstallString");
    let install_location = text(&values, "InstallLocation")
        .map(|l| p.expand_path(&l))
        .filter(|l| !l.is_empty());
    if uninstall_string.is_none() && quiet.is_none() && install_location.is_none() {
        return None;
    }

    // Ejecutable del desinstalador.
    let cmd_src = uninstall_string.as_deref().or(quiet.as_deref());
    let uninstall_exe = cmd_src
        .and_then(|c| cmdline::split_command(&p.expand(c), &|s| p.fs.exists(s)))
        .map(|(exe, _)| winpath::clean(&exe))
        .filter(|e| !e.is_empty());

    let msi_product_code = {
        let from_key = sub.starts_with('{') && number(&values, "WindowsInstaller") == Some(1);
        let key_code = if from_key { cmdline::pack_guid(sub).map(|_| sub.to_ascii_uppercase()) } else { None };
        key_code.or_else(|| uninstall_string.as_deref().and_then(cmdline::msi_code_from))
    };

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
    let mut seen64: HashSet<(String, String)> = HashSet::new();
    for (hive, base, tag) in [
        (Hive::LocalMachine, UNINSTALL_64, "HKLM64"),
        (Hive::LocalMachine, UNINSTALL_32, "HKLM32"),
        (Hive::CurrentUser, UNINSTALL_USER, "HKCU"),
    ] {
        for sub in p.reg.subkeys(hive, base) {
            let Some(prog) = read_entry(p, hive, base, &sub, tag) else { continue };
            let key = (prog.name.to_lowercase(), prog.version.clone().unwrap_or_default().to_lowercase());
            match tag {
                "HKLM64" => {
                    seen64.insert(key);
                }
                "HKLM32" if seen64.contains(&key) => continue,
                _ => {}
            }
            out.push(prog);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Aplicaciones de Microsoft Store desinstalables.
pub fn store_programs(p: &Platform) -> Vec<Program> {
    let mut out: Vec<Program> = p
        .sys
        .store_apps()
        .into_iter()
        .filter(|a| !a.is_framework && !a.non_removable && (a.signature_kind == "Store" || a.signature_kind == "Developer"))
        .map(|a| {
            let name = a.display_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| a.name.clone());
            Program {
                id: format!("store:{}", a.full_name),
                is_runtime: false,
                name,
                publisher: a.publisher,
                version: a.version,
                install_location: a.install_location.map(|l| winpath::clean(&l)).filter(|l| !l.is_empty()),
                uninstall_string: None,
                quiet_uninstall_string: None,
                display_icon: None,
                install_date: None,
                estimated_size: None,
                registry_key: None,
                msi_product_code: None,
                installer: InstallerKind::Unknown,
                source: ProgramSource::Store,
                is_broken: false,
                store: Some(StoreInfo { full_name: a.full_name, family_name: a.family_name }),
                website: None,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out
}

pub fn everything(p: &Platform) -> std::io::Result<Vec<Program>> {
    Ok(registry_programs(p).into_iter().chain(store_programs(p)).collect())
}

pub fn other_people(_p: &Platform) -> bool {
    false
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
        fn remove_store_app(&self, f: &str) -> io::Result<()> { self.inner.remove_store_app(f) }
        fn short_path(&self, p: &str) -> Option<String> { self.inner.short_path(p) }
        fn file_icon(&self, p: &str, s: u32) -> Option<IconImage> { self.inner.file_icon(p, s) }
        fn pick_window_process(&self, t: Duration, c: &AtomicBool) -> Option<ProcessInfo> { self.inner.pick_window_process(t, c) }
        fn notify_changes(&self) { self.inner.notify_changes() }
        fn is_elevated(&self) -> bool { self.inner.is_elevated() }
        fn user_language(&self) -> String { self.inner.user_language() }
    }

    fn plat(reg: MemRegistry, fs: MemFs, apps: Vec<StoreApp>) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform {
            reg: Arc::new(reg),
            fs: Arc::new(fs),
            sys: Arc::new(StoreSys { inner: NullSystem::default(), apps }),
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

    #[test]
    fn runtime_names() {
        assert!(is_runtime_name("Microsoft .NET Runtime - 8.0.1"));
        assert!(is_runtime_name("DIRECTX Extra"));
        assert!(!is_runtime_name("Firefox"));
    }
}
