use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use super::*;
use crate::engine::{Engine, ExecuteOptions};
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::platform::{FileSystem, KnownDirs, Registry};

fn mem_platform() -> (Platform, Arc<MemRegistry>, Arc<MemFs>) {
    let reg = Arc::new(MemRegistry::new());
    let fs = Arc::new(MemFs::new());
    let dirs = KnownDirs::standard("Ana");
    for d in [&dirs.windows, &dirs.system32, &dirs.program_files, &dirs.program_data, &dirs.app_data, &dirs.local_app_data] {
        fs.add_dir(d, SystemTime::now());
    }
    let p = Platform {
        reg: reg.clone(),
        fs: fs.clone(),
        sys: Arc::new(NullSystem::default()),
        env: Arc::new(dirs.env_map()),
        dirs,
        demo: false,
    };
    (p, reg, fs)
}

fn leftover(kind: LeftoverKind, target: Target) -> Leftover {
    Leftover {
        id: 0,
        kind,
        target,
        confidence: Confidence::High,
        evidence: vec![Evidence::UninstallEntry],
        size: 0,
        user_data: false,
        personal: None,
        owner: None,
        selected: true,
    }
}

fn folder(path: &str) -> Leftover {
    leftover(LeftoverKind::Folder, Target::Path { path: path.into(), is_dir: true })
}

#[test]
fn firefox_full_cycle_and_restore() {
    let e = Engine::demo();
    let d = e.p.dirs.clone();
    let prog = e.programs().into_iter().find(|p| p.name.starts_with("Mozilla Firefox")).unwrap();
    let anchors = e.prepare(&prog);
    e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap();
    let mut report = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
    // El perfil (marcadores, contraseñas) no va marcado: aquí se quita a propósito.
    for it in report.items.iter_mut().filter(|i| i.personal.is_some()) {
        assert!(!it.selected);
        it.selected = true;
    }
    let profile = winpath::join(&d.app_data, r"Mozilla\Firefox");
    let prefs = winpath::join(&profile, r"Profiles\x1y2z3.default-release\prefs.js");
    let prefs_before = e.p.fs.read_file(&prefs, 1 << 20).expect("perfil");
    let ow = r"SOFTWARE\Classes\.html\OpenWithProgids";
    let ow_name = "FirefoxHTML-308046B0AF4A39CB";
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_some());
    let task_name = report
        .items
        .iter()
        .find_map(|i| match &i.target {
            Target::Task { name } => Some(name.clone()),
            _ => None,
        })
        .expect("tarea");

    let rec = e.execute(&prog, &report, &ExecuteOptions::default()).unwrap();
    assert!(!rec.permanent);
    for it in &rec.items {
        assert_eq!(it.status, ItemStatus::Done, "{} → {:?}", it.location, it.status);
    }
    assert!(rec.bytes > 0);
    assert!(!e.p.fs.exists(&profile));
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_none());
    assert!(!e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB"));
    assert!(tasks::list_tasks(&e.p).iter().all(|t| t.name != task_name));
    // Lo que no era de Firefox sigue en su sitio.
    assert!(e.p.fs.exists(&winpath::join(&d.app_data, r"Mozilla\Extensions")));
    assert!(e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Mozilla\MaintenanceService\308046B0AF4A39CB"));
    assert_eq!(e.quarantine_bytes(), rec.bytes);

    let records = e.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0], rec);
    // Tiene cosas del usuario: no se vacía sola por mucho tiempo que pase.
    assert!(rec.personal);
    assert_eq!(e.purge_older_than(0).unwrap(), 0);
    assert_eq!(e.records().len(), 1);

    let rep = e.restore(&rec.id).unwrap();
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(rep.restored, rec.items.len());
    assert_eq!(e.p.fs.read_file(&prefs, 1 << 20).unwrap(), prefs_before);
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_some());
    assert!(e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB"));
    assert!(e.p.reg.string(Hive::LocalMachine, r"SOFTWARE\Classes\FirefoxHTML-308046B0AF4A39CB", "").is_some());
    assert!(tasks::list_tasks(&e.p).iter().any(|t| t.name == task_name));
    let after = e.records();
    assert!(after[0].restored);
    assert!(after[0].items.iter().all(|i| i.status == ItemStatus::Restored));
    assert_eq!(e.quarantine_bytes(), 0);
}

#[test]
fn locked_files_are_deleted_on_reboot() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    let now = SystemTime::now();
    fs.add_dir(&dir, now);
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, now);
    fs.add_file(&winpath::join(&dir, "in-use.dll"), 50, now);
    fs.locked.lock().unwrap().push(winpath::join(&dir, "in-use.dll"));

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::PendingReboot);
    assert_eq!(rec.items[0].size, 150);
    assert!(!fs.exists(&winpath::join(&dir, "a.dat")));
    let pending = fs.pending_reboot.lock().unwrap().clone();
    assert!(pending.iter().any(|x| x.ends_with("in-use.dll")), "{pending:?}");
    // La copia está en la cuarentena.
    let stored = winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), r"files\0\Foo\in-use.dll");
    assert!(fs.exists(&stored));
    // Restaurar antes de reiniciar: avisa en vez de pisar nada.
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1);
    assert!(rep.failed[0].1.contains("reinicia"));
}

#[test]
fn guard_blocks_protected_and_shared() {
    let (p, reg, fs) = mem_platform();
    let now = SystemTime::now();
    let vendor = winpath::join(&p.dirs.program_files, "Acme");
    let other_dir = winpath::join(&vendor, "Other App");
    fs.add_dir(&other_dir, now);
    let other = Program {
        id: "reg:HKLM64:Other".into(),
        name: "Other App".into(),
        install_location: Some(other_dir.clone()),
        registry_key: Some(RegKeyRef::new(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other")),
        ..Default::default()
    };
    reg.key(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other");
    let items = [
        folder(&p.dirs.system32),
        folder(&vendor),
        leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Microsoft".into() }),
        leftover(
            LeftoverKind::UninstallEntry,
            Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other".into() },
        ),
        leftover(LeftoverKind::Trace, Target::RegValue { hive: Hive::CurrentUser, path: "Environment".into(), name: "TEMP".into() }),
    ];
    let rec = execute(&p, "X", &items, std::slice::from_ref(&other), false).unwrap();
    assert_eq!(rec.items.len(), items.len());
    for it in &rec.items {
        assert!(matches!(it.status, ItemStatus::Failed(_)), "{} → {:?}", it.location, it.status);
    }
    assert!(fs.exists(&other_dir));
    assert!(reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other"));
}

#[test]
fn path_entry_keeps_kind_and_position() {
    let (p, reg, _fs) = mem_platform();
    let env = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    reg.put(Hive::LocalMachine, env, RegValue::expand_sz("Path", r"%SystemRoot%\system32;C:\Foo\bin;C:\Bar"));
    let item = leftover(
        LeftoverKind::PathEntry,
        Target::PathEntry { hive: Hive::LocalMachine, path: env.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() },
    );
    let rec = execute(&p, "Foo", &[item], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    let v = reg.value(Hive::LocalMachine, env, "Path").unwrap();
    assert_eq!(v.kind, REG_EXPAND_SZ);
    assert_eq!(v.as_string().unwrap(), r"%SystemRoot%\system32;C:\Bar");
    restore(&p, &rec.id).unwrap();
    let v = reg.value(Hive::LocalMachine, env, "Path").unwrap();
    assert_eq!(v.as_string().unwrap(), r"%SystemRoot%\system32;C:\Foo\bin;C:\Bar");
}

#[test]
fn empty_containers_only_when_empty() {
    let (p, reg, fs) = mem_platform();
    let now = SystemTime::now();
    let a = winpath::join(&p.dirs.app_data, "VendorA");
    let b = winpath::join(&p.dirs.app_data, "VendorB");
    fs.add_dir(&a, now);
    fs.add_file(&winpath::join(&a, "desktop.ini"), 1, now);
    fs.add_dir(&b, now);
    fs.add_file(&winpath::join(&b, "other.txt"), 1, now);
    reg.key(Hive::CurrentUser, r"Software\VendorA");
    reg.put(Hive::CurrentUser, r"Software\VendorB\Other", RegValue::dword("x", 1));
    let items = [
        leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: a.clone() }),
        leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: b.clone() }),
        leftover(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Hive::CurrentUser, path: r"Software\VendorA".into() }),
        leftover(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Hive::CurrentUser, path: r"Software\VendorB".into() }),
    ];
    let rec = execute(&p, "X", &items, &[], false).unwrap();
    // Solo se anota lo que se quitó; lo que tenía más cosas se conserva sin error.
    assert_eq!(rec.items.len(), 2, "{:?}", rec.items);
    assert!(!fs.exists(&a) && fs.exists(&b));
    assert!(!reg.key_exists(Hive::CurrentUser, r"Software\VendorA"));
    assert!(reg.key_exists(Hive::CurrentUser, r"Software\VendorB\Other"));
}

#[test]
fn permanent_cannot_be_restored_and_purge() {
    let (p, _reg, fs) = mem_platform();
    let now = SystemTime::now();
    let dir = winpath::join(&p.dirs.local_app_data, "Junk");
    fs.add_dir(&dir, now);
    fs.add_file(&winpath::join(&dir, "big.bin"), 5000, now);
    let rec = execute(&p, "Junk", &[folder(&dir)], &[], true).unwrap();
    assert!(rec.permanent);
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    assert!(!fs.exists(&dir));
    assert!(restore(&p, &rec.id).is_err());

    let dir2 = winpath::join(&p.dirs.local_app_data, "Junk2");
    fs.add_dir(&dir2, now);
    fs.add_file(&winpath::join(&dir2, "big.bin"), 7000, now);
    let rec2 = execute(&p, "Junk2", &[folder(&dir2)], &[], false).unwrap();
    assert_ne!(rec.id, rec2.id);
    assert_eq!(list(&p).len(), 2);
    let freed = purge_older_than(&p, 0).unwrap();
    assert!(freed >= 7000, "{freed}");
    assert!(list(&p).is_empty());
    assert!(delete(&p, "../../Windows").is_err());
}

#[test]
fn never_moves_without_a_full_copy() {
    // No se puede renombrar (algo en uso) y dentro hay un enlace o un archivo de la nube:
    // la copia no sería completa, así que no se toca nada.
    let (p, _reg, fs) = mem_platform();
    let now = SystemTime::now();
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, now);
    fs.add_link(&winpath::join(&dir, "cloud.docx"), now);
    fs.locked.lock().unwrap().push(winpath::join(&dir, "a.dat"));
    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert!(matches!(rec.items[0].status, ItemStatus::Failed(_)), "{:?}", rec.items[0].status);
    assert!(fs.exists(&winpath::join(&dir, "a.dat")));
    assert!(fs.exists(&winpath::join(&dir, "cloud.docx")));
    assert!(fs.pending_reboot.lock().unwrap().is_empty());
}

#[test]
fn restore_never_overwrites_newer_data() {
    let (p, reg, _fs) = mem_platform();
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    reg.put(Hive::CurrentUser, run, RegValue::sz("Foo", r"C:\Foo\old.exe"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "dark"));
    let items = [
        leftover(LeftoverKind::Startup, Target::RegValue { hive: Hive::CurrentUser, path: run.into(), name: "Foo".into() }),
        leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Foo".into() }),
    ];
    let rec = execute(&p, "Foo", &items, &[], false).unwrap();
    assert!(rec.items.iter().all(|i| i.status == ItemStatus::Done));
    // El programa se reinstala y escribe valores nuevos.
    reg.put(Hive::CurrentUser, run, RegValue::sz("Foo", r"C:\Foo\new.exe"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "light"));
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1, "{rep:?}");
    assert_eq!(reg.string(Hive::CurrentUser, run, "Foo").unwrap(), r"C:\Foo\new.exe");
    assert_eq!(reg.string(Hive::CurrentUser, r"Software\Foo", "Theme").unwrap(), "light");
    // Una restauración fallida no se vacía sola.
    assert_eq!(purge_older_than(&p, 0).unwrap(), 0);
    assert_eq!(list(&p).len(), 1);
}
