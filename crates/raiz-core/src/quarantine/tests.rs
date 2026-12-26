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

/// Una tarea con contraseña guardada no se podría volver a crear: se apaga y se enciende.
#[test]
fn tarea_con_clave() {
    let e = Engine::demo();
    let file = format!(r"{}\Tasks\Copia diaria", e.p.dirs.system32);
    let xml = "\u{feff}<Task><Principals><Principal><LogonType>Password</LogonType></Principal></Principals><Settings><Enabled>true</Enabled></Settings><Actions><Exec><Command>C:\\Foo\\a.exe</Command></Exec></Actions></Task>";
    e.p.fs.write_file(&file, &xml.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).unwrap();
    let on = || tasks::list_tasks(&e.p).into_iter().find(|t| t.name == r"\Copia diaria").map(|t| t.enabled);
    assert_eq!(on(), Some(true));
    let task = leftover(LeftoverKind::ScheduledTask, Target::Task { name: r"\Copia diaria".into() });
    let rec = execute(&e.p, "Foo", std::slice::from_ref(&task), &[], false).unwrap();
    assert_eq!((on(), &rec.items[0].status), (Some(false), &ItemStatus::Done));
    assert!(restore(&e.p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(on(), Some(true));
    // Si ya estaba apagada, sigue apagada al devolver lo demás.
    e.p.sys.set_task_enabled(r"\Copia diaria", false).unwrap();
    let rec = execute(&e.p, "Foo", std::slice::from_ref(&task), &[], false).unwrap();
    assert!(restore(&e.p, &rec.id).unwrap().failed.is_empty());
    assert_eq!((on(), &rec.items[0].status), (Some(false), &ItemStatus::Done));
    // Para siempre es para siempre.
    execute(&e.p, "Foo", &[task], &[], true).unwrap();
    assert_eq!(on(), None);
}

/// Carpeta con un archivo normal y otro que tiene abierto un programa.
fn busy_dir(fs: &MemFs, base: &str) -> (String, String, String) {
    let dir = winpath::join(base, "Foo");
    let (free, busy) = (winpath::join(&dir, "a.dat"), winpath::join(&dir, "in-use.dll"));
    let now = SystemTime::now();
    fs.add_file(&free, 100, now);
    fs.add_file(&busy, 50, now);
    (dir, free, busy)
}

#[test]
fn en_archivos_de_programa_se_borra_al_reiniciar() {
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.program_files);
    fs.locked.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::PendingReboot);
    assert_eq!(rec.items[0].size, 150);
    assert!(!fs.exists(&free));
    let pending = fs.pending_reboot.lock().unwrap().clone();
    assert!(pending.iter().any(|x| x.ends_with("in-use.dll")), "{pending:?}");
    // La copia está en la cuarentena.
    assert!(fs.exists(&winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), r"files\0\Foo\in-use.dll")));
    // Restaurar antes de reiniciar: avisa en vez de pisar nada.
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1);
    assert!(rep.failed[0].1.contains("reinicia"));
}

#[test]
fn en_la_carpeta_del_usuario_no_se_programa_nada_para_el_reinicio() {
    // Allí escribe cualquier programa: hasta el reinicio podría cambiar la carpeta por un enlace
    // a Windows. Lo que está en uso se deja, y se puede devolver lo que ya se había quitado.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Failed(IN_USE.into()));
    assert!(fs.pending_reboot.lock().unwrap().is_empty());
    assert!(!fs.exists(&free) && fs.exists(&busy));
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 0), "{rep:?}");
    assert!(fs.exists(&free) && fs.exists(&busy));
}

#[test]
fn una_biblioteca_cargada_se_aparta() {
    let (p, _reg, fs) = mem_platform();
    let (dir, _free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.loaded.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    assert!(!fs.exists(&dir));
    let entry = winpath::join(&p.dirs.quarantine, &rec.id);
    assert_eq!(fs.list_dir(&winpath::join(&entry, "en-uso")).len(), 1);
    // Lo que se programa para el reinicio es lo apartado, donde solo llegan los administradores.
    assert!(fs.pending_reboot.lock().unwrap().iter().all(|x| winpath::is_strictly_within(x, &entry)));
    let rep = restore(&p, &rec.id).unwrap();
    assert!(rep.failed.is_empty(), "{rep:?}");
    assert!(fs.exists(&busy));
}

/// Quita una carpeta con un archivo y devuelve la entrada y la carpeta.
fn removed(p: &Platform, fs: &MemFs, name: &str) -> (Record, String) {
    let dir = winpath::join(&p.dirs.app_data, name);
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    (execute(p, name, &[folder(&dir)], &[], false).unwrap(), dir)
}

#[test]
fn dos_a_la_vez_nunca_comparten_entrada() {
    let (p, _reg, fs) = mem_platform();
    let ids: std::collections::HashSet<String> = (0..40).map(|i| removed(&p, &fs, &format!("P{i}")).0.id).collect();
    assert_eq!(ids.len(), 40);
    assert!(ids.iter().all(|i| valid_id(i)));
}

/// Cambia el manifiesto guardado, como si lo hubiera escrito otro.
fn tamper(p: &Platform, id: &str, f: impl Fn(&mut Manifest)) {
    let dir = record_dir(p, id).unwrap();
    let mut m = load(p, &dir).unwrap();
    f(&mut m);
    save(p, &dir, &m).unwrap();
}

#[test]
fn las_copias_no_salen_de_su_entrada() {
    for bad in [r"..\..\..\Windows\win.ini", r"files\..\..\x", r"C:\Windows\win.ini", r"files\0\a:b", "files", r"otros\0\x", r"files\\x", "files/0/x"] {
        assert!(stored_path(r"C:\q\id", bad).is_err(), "{bad}");
        let (p, _reg, fs) = mem_platform();
        let (rec, dir) = removed(&p, &fs, "Foo");
        tamper(&p, &rec.id, |m| m.entries[0].backup = Backup::Moved { stored: bad.into(), copied: false });
        let rep = restore(&p, &rec.id).unwrap();
        assert_eq!((rep.restored, rep.failed.len()), (0, 1), "{bad}");
        assert!(!fs.exists(&dir));
    }
    assert_eq!(stored_path(r"C:\q\id", r"files\0\Foo").unwrap(), r"C:\q\id\files\0\Foo");
}

#[test]
fn devolver_no_escribe_en_windows() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    let victim = winpath::join(&p.dirs.system32, "drivers");
    tamper(&p, &rec.id, |m| m.entries[0].target = Target::Path { path: victim.clone(), is_dir: true });
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (0, 1));
    assert!(!fs.exists(&victim));
}

#[test]
fn lo_que_puso_otra_cuenta_no_cuenta() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    fs.foreign.lock().unwrap().push(winpath::join(&p.dirs.quarantine, &rec.id));
    assert!(list(&p).is_empty());
    assert!(restore(&p, &rec.id).is_err());
}

#[test]
fn una_entrada_rota_se_ve_y_no_se_vacia_sola() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    fs.write_file(&winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), MANIFEST), b"{\"version\":1,").unwrap();
    let l = list(&p);
    assert!(l.len() == 1 && l[0].damaged && l[0].bytes >= 100, "{l:?}");
    assert!(restore(&p, &rec.id).is_err());
    assert_eq!(purge_older_than(&p, 0).unwrap(), 0);
    assert_eq!(expire(&p, 0, Utc::now() + chrono::Duration::days(90)).unwrap(), 0);
    assert!(delete(&p, &rec.id).unwrap() >= 100);
    assert!(list(&p).is_empty());
}

#[test]
fn lo_caducado_avisa_antes_de_irse() {
    let (p, _reg, fs) = mem_platform();
    let (rec, dir) = removed(&p, &fs, "Foo");
    let day = chrono::Duration::days(1);
    let t0 = rec.created;
    let notice = || list(&p)[0].expiry_notice;
    assert_eq!(expire(&p, 7, t0 + day * 6).unwrap(), 0);
    assert_eq!(notice(), None);
    // Aunque Raíz lleve un año sin abrirse, primero avisa.
    let t1 = t0 + day * 365;
    assert_eq!(expire(&p, 7, t1).unwrap(), 0);
    assert_eq!(notice(), Some(t1));
    assert_eq!(expire(&p, 7, t1 + chrono::Duration::hours(23)).unwrap(), 0);
    // El reloj estaba adelantado y se ha corregido: avisa otra vez.
    let t2 = t0 + day * 10;
    assert_eq!(expire(&p, 7, t2).unwrap(), 0);
    assert_eq!(notice(), Some(t2));
    // Con más días por delante, el aviso ya no vale: ni se borra ni se dice que ha caducado.
    assert_eq!((expire(&p, 90, t2 + day).unwrap(), list(&p)[0].warned(90, t2 + day), list(&p)[0].warned(7, t2)), (0, None, Some(t2)));
    // Lo que se dice al abrir: desde cuándo. De lo que no se va solo, nada.
    let r = list(&p).remove(0);
    assert_eq!((r.leaves(7, t2), r.leaves(90, t2)), (Some(t2 + day), None));
    assert_eq!(r.leaves(7, t0 + day), None, "se avisó con el reloj adelantado: aún no toca");
    for stays in [Record { personal: true, ..r.clone() }, Record { restored: true, ..r.clone() }, Record { other_account: true, ..r.clone() }, Record { damaged: true, ..r }] {
        assert_eq!(stays.leaves(7, t2), None);
    }
    assert!(expire(&p, 7, t2 + day).unwrap() >= 100);
    assert!(list(&p).is_empty() && !fs.exists(&dir));
}

#[test]
fn lo_de_otra_cuenta_lo_devuelve_ella() {
    let (mut p, reg, fs) = mem_platform();
    let sys = Arc::new(NullSystem::default());
    p.sys = sys.clone();
    let who = |sid: &str| *sys.sid.lock().unwrap() = Some(format!("S-1-5-21-1-2-3-{sid}"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "dark"));
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    let key = leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Foo".into() });
    who("1001");
    let rec = execute(&p, "Foo", &[key, folder(&dir)], &[], false).unwrap();
    who("1002");
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 1), "{rep:?}");
    assert_eq!(rep.failed[0].1, OTHER_ACCOUNT);
    assert!(!reg.key_exists(Hive::CurrentUser, r"Software\Foo"));
    // Desde la suya sí vuelve lo que faltaba.
    who("1001");
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 0), "{rep:?}");
    assert_eq!(reg.string(Hive::CurrentUser, r"Software\Foo", "Theme").as_deref(), Some("dark"));
}

#[test]
fn de_uno_en_uno() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    let lock = winpath::join(&store_dir(&p).unwrap(), "raiz.lock");
    fs.locked.lock().unwrap().push(lock);
    let e = Engine::new(p);
    let err = e.purge_older_than(0).unwrap_err();
    assert!(err.downcast_ref::<crate::engine::Busy>().is_some(), "{err}");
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
fn path_con_huecos_vuelve_identico() {
    let (p, reg, _fs) = mem_platform();
    let env = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let before = r"C:\A;;C:\Foo\bin;C:\Bar;";
    reg.put(Hive::LocalMachine, env, RegValue::expand_sz("Path", before));
    let item = leftover(
        LeftoverKind::PathEntry,
        Target::PathEntry { hive: Hive::LocalMachine, path: env.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() },
    );
    let rec = execute(&p, "Foo", &[item], &[], false).unwrap();
    assert_eq!(reg.string(Hive::LocalMachine, env, "Path").unwrap(), r"C:\A;;C:\Bar;");
    restore(&p, &rec.id).unwrap();
    assert_eq!(reg.string(Hive::LocalMachine, env, "Path").unwrap(), before);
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

/// El `desktop.ini` guarda el icono o el nombre que alguien le puso a la carpeta.
#[test]
fn una_carpeta_vacia_vuelve_con_su_desktop_ini() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.app_data, "Vendor");
    let ini = winpath::join(&dir, "desktop.ini");
    let item = || [leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: dir.clone() })];
    let put = |text: &[u8]| {
        fs.add_dir(&dir, SystemTime::now());
        fs.add_file_bytes(&ini, text.to_vec(), SystemTime::now());
    };
    put(b"[.ShellClassInfo]");
    let rec = execute(&p, "X", &item(), &[], false).unwrap();
    assert!(!fs.exists(&dir) && rec.items[0].status == ItemStatus::Done);
    assert!(restore(&p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(fs.read_file(&ini, 99).unwrap(), b"[.ShellClassInfo]");
    // Si la carpeta ya está otra vez, solo se pone lo que falte: nada se pisa ni se queja.
    for now in [None, Some(b"otro".to_vec())] {
        let rec = execute(&p, "X", &item(), &[], false).unwrap();
        fs.add_dir(&dir, SystemTime::now());
        if let Some(text) = &now {
            put(text);
        }
        assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
        assert_eq!(fs.read_file(&ini, 99).unwrap(), now.unwrap_or(b"[.ShellClassInfo]".to_vec()));
    }
    // En definitivo no se guarda nada.
    execute(&p, "X", &item(), &[], true).unwrap();
    assert!(!fs.exists(&dir));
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
    // Fallan los dos: en la clave hay un valor distinto y la copia con el viejo aún hace falta.
    assert_eq!(rep.failed.len(), 2, "{rep:?}");
    assert!(rep.failed.iter().all(|f| f.1 == NEWER_VALUE), "{rep:?}");
    assert!(!list(&p)[0].restored);
    assert_eq!(reg.string(Hive::CurrentUser, run, "Foo").unwrap(), r"C:\Foo\new.exe");
    assert_eq!(reg.string(Hive::CurrentUser, r"Software\Foo", "Theme").unwrap(), "light");
    // Una restauración fallida no se vacía sola.
    assert_eq!(purge_older_than(&p, 0).unwrap(), 0);
    assert_eq!(list(&p).len(), 1);
}

#[test]
fn completar_lo_a_medias_no_tira_la_copia_de_lo_que_ha_cambiado() {
    // Algo en uso deja la carpeta a medias; el programa vuelve a escribir un archivo que ya se
    // había quitado. Devolver no lo pisa, pero la copia con lo de antes tiene que quedarse.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy.clone());
    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Failed(IN_USE.into()));
    fs.write_file(&free, b"ajustes de fabrica").unwrap();

    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1, "{rep:?}");
    assert_eq!(rep.failed[0].1, OCCUPIED);
    assert_eq!(fs.read_file(&free, 100).unwrap(), b"ajustes de fabrica");
    let copy = winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), r"files\0\Foo\a.dat");
    assert_eq!(fs.stat(&copy).unwrap().size, 100, "se ha tirado la única copia del original");
    // Quitado el nuevo, se puede devolver el de antes.
    fs.remove_file(&free).unwrap();
    assert!(restore(&p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(fs.stat(&free).unwrap().size, 100);
}

#[test]
fn lo_tuyo_quitado_a_medias_tampoco_caduca() {
    // Una carpeta con partidas guardadas y un archivo en uso: parte ya solo está en la copia.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy);
    let mut mine = folder(&dir);
    mine.personal = Some(Personal::SavedGames);
    let rec = execute(&p, "Foo", &[mine], &[], false).unwrap();
    assert!(matches!(rec.items[0].status, ItemStatus::Failed(_)) && !fs.exists(&free));
    assert!(rec.personal, "tiene cosas del usuario guardadas");
    assert_eq!(rec.bytes, 150, "la copia ocupa sitio y hay que decirlo");
    let later = Utc::now() + chrono::Duration::days(200);
    expire(&p, 7, later).unwrap();
    assert_eq!(expire(&p, 7, later + chrono::Duration::days(2)).unwrap(), 0);
    assert_eq!(list(&p).len(), 1);
}

#[test]
fn una_cuenta_no_vacia_antes_de_tiempo_lo_de_otra() {
    // Ana tiene puesto 90 días; Leo, los 7 de serie. Leo abre Raíz dos días seguidos.
    let (mut p, _reg, fs) = mem_platform();
    let sys = Arc::new(NullSystem::default());
    p.sys = sys.clone();
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1001".into());
    removed(&p, &fs, "DeAna");
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1002".into());
    let later = Utc::now() + chrono::Duration::days(8);
    expire(&p, 7, later).unwrap();
    expire(&p, 7, later + chrono::Duration::days(2)).unwrap();
    let kept = list(&p);
    assert!(kept.len() == 1 && kept[0].other_account && kept[0].expiry_notice.is_none(), "a Ana aún le quedaban 80 días");
    // Cuando Raíz se abre desde la cuenta de Ana, mandan sus días.
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1001".into());
    assert!(!list(&p)[0].other_account);
    let late = Utc::now() + chrono::Duration::days(91);
    expire(&p, 90, late).unwrap();
    assert!(expire(&p, 90, late + chrono::Duration::days(2)).unwrap() > 0 && list(&p).is_empty());
}
