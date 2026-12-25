//! Pruebas de punta a punta sobre el equipo de demostración: desinstalar con el
//! desinstalador oficial (simulado) y buscar los restos.

use std::sync::atomic::AtomicBool;

use crate::engine::Engine;
use crate::model::*;
use crate::{safety, winpath};

fn engine() -> Engine {
    Engine::demo()
}

fn find(e: &Engine, name: &str) -> Program {
    e.programs()
        .into_iter()
        .find(|p| p.name.starts_with(name))
        .unwrap_or_else(|| panic!("no está en la demo: {name}"))
}

/// Desinstala con el desinstalador oficial y busca los restos.
fn uninstall_and_scan(e: &Engine, name: &str) -> ScanReport {
    let prog = find(e, name);
    let anchors = e.prepare(&prog);
    let out = e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).expect("desinstalador");
    assert!(matches!(out, UninstallOutcome::Finished { .. }), "{name}: {out:?}");
    e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {})
}

fn forced_scan(e: &Engine, name: &str) -> ScanReport {
    let prog = find(e, name);
    let anchors = e.prepare(&prog);
    e.scan(&prog, &anchors, ScanMode::Forced, &|_| {})
}

fn item(r: &ScanReport, pred: impl Fn(&Target) -> bool) -> Option<&Leftover> {
    r.items.iter().find(|i| pred(&i.target))
}

fn path_item<'a>(r: &'a ScanReport, path: &str) -> Option<&'a Leftover> {
    item(r, |t| matches!(t, Target::Path { path: p, .. } | Target::DirIfEmpty { path: p } if winpath::eq(p, path)))
}

fn key_item<'a>(r: &'a ScanReport, hive: Hive, path: &str) -> Option<&'a Leftover> {
    item(r, |t| matches!(t, Target::RegKey { hive: h, path: p } | Target::KeyIfEmpty { hive: h, path: p } if *h == hive && p.eq_ignore_ascii_case(path)))
}

fn dump(r: &ScanReport) -> String {
    let mut s = String::new();
    for i in &r.items {
        let empty = if matches!(i.target, Target::DirIfEmpty { .. } | Target::KeyIfEmpty { .. }) { " (si queda vacía)" } else { "" };
        s.push_str(&format!("  [{:?}{}] {:?} {}{empty}\n", i.confidence, if i.selected { "*" } else { "" }, i.kind, i.location()));
    }
    for x in &r.excluded {
        s.push_str(&format!("  (excluido) {} {:?}\n", x.location, x.reason));
    }
    s
}

#[track_caller]
fn expect_high(r: &ScanReport, it: Option<&Leftover>, what: &str) {
    let Some(it) = it else { panic!("falta {what}\n{}", dump(r)) };
    assert_eq!(it.confidence, Confidence::High, "{what}\n{}", dump(r));
    assert!(it.selected, "{what} debería ir marcado\n{}", dump(r));
}

/// Encontrado con certeza, pero es del usuario: se enseña y no se marca.
#[track_caller]
fn expect_personal(r: &ScanReport, it: Option<&Leftover>, what: Personal) {
    let Some(it) = it else { panic!("falta {what:?}\n{}", dump(r)) };
    assert_eq!((it.confidence, it.personal, it.selected), (Confidence::High, Some(what), false), "{}", dump(r));
}

#[test]
fn firefox_after_uninstall() {
    let e = engine();
    let d = e.p.dirs.clone();
    let r = uninstall_and_scan(&e, "Mozilla Firefox");
    assert!(!r.still_installed, "{}", dump(&r));

    let roaming = winpath::join(&d.app_data, r"Mozilla\Firefox");
    expect_personal(&r, path_item(&r, &roaming), Personal::BrowserProfile);
    assert!(path_item(&r, &roaming).unwrap().user_data, "el perfil son datos del usuario");
    expect_high(&r, path_item(&r, &winpath::join(&d.local_app_data, r"Mozilla\Firefox")), "caché de Firefox");
    expect_high(&r, key_item(&r, Hive::CurrentUser, r"Software\Mozilla\Firefox"), "HKCU Firefox");
    expect_high(&r, key_item(&r, Hive::LocalMachine, r"SOFTWARE\Mozilla\Mozilla Firefox"), "HKLM Firefox");
    expect_high(&r, key_item(&r, Hive::LocalMachine, r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB"), "navegador registrado");
    expect_high(&r, key_item(&r, Hive::LocalMachine, r"SOFTWARE\Classes\FirefoxHTML-308046B0AF4A39CB"), "ProgID FirefoxHTML");
    let ow = item(&r, |t| matches!(t, Target::RegValue { path, name, .. } if path.ends_with(r".html\OpenWithProgids") && name.starts_with("FirefoxHTML")));
    expect_high(&r, ow, ".html OpenWithProgids");
    expect_high(&r, path_item(&r, &winpath::join(&d.common_start_menu, "Firefox.lnk")), "acceso del menú Inicio");
    expect_high(&r, path_item(&r, &winpath::join(&d.public_desktop, "Firefox.lnk")), "acceso del escritorio");
    let task = item(&r, |t| matches!(t, Target::Task { name } if name.contains("Firefox Default Browser Agent")));
    expect_high(&r, task, "tarea del agente");

    // Lo de Mozilla Maintenance Service (sigue instalado) no se toca.
    let bad = r.items.iter().find(|i| {
        let l = i.location().to_lowercase();
        l.contains("maintenance") || matches!(&i.target, Target::Service { .. })
    });
    assert!(bad.is_none(), "tocó Mozilla Maintenance Service: {bad:?}\n{}", dump(&r));
    // La carpeta del fabricante no se borra entera: tiene más cosas.
    assert!(path_item(&r, &winpath::join(&d.app_data, "Mozilla")).is_none(), "{}", dump(&r));
    assert!(key_item(&r, Hive::LocalMachine, r"SOFTWARE\Mozilla").is_none(), "{}", dump(&r));
    // El valor .html por defecto (htmlfile) no es de Firefox.
    assert!(item(&r, |t| matches!(t, Target::RegKey { path, .. } if path.to_lowercase().ends_with(r"classes\.html"))).is_none());
}

#[test]
fn reglas_del_cortafuegos() {
    let e = engine();
    let rule = |name: &str, app: &str| {
        let data = format!("v2.33|Action=Allow|Active=TRUE|Dir=In|App={app}|Name={name}|Desc=x|");
        e.p.reg.set_value(Hive::LocalMachine, super::FIREWALL, &crate::platform::RegValue::sz(name, &data)).unwrap();
    };
    rule("suya", r"%ProgramFiles%\mozilla firefox\plugin-container.exe");
    rule("de otro", r"C:\Program Files\Mozilla Firefox Beta\firefox.exe");
    rule("de Windows", "System");
    rule("servicio", r"%SystemRoot%\system32\svchost.exe");
    e.p.reg.set_value(Hive::LocalMachine, super::FIREWALL, &crate::platform::RegValue::sz("sin programa", "v2.33|Action=Allow|LPort=80|Name=x|")).unwrap();
    let r = uninstall_and_scan(&e, "Mozilla Firefox");
    let found: Vec<&Leftover> = r.items.iter().filter(|i| i.kind == LeftoverKind::FirewallRule).collect();
    assert_eq!(found.len(), 3, "{}", dump(&r));
    for it in &found {
        expect_high(&r, Some(it), "regla");
    }
    let proof = Evidence::FirewallRule { rule: "suya".into(), app: r"%ProgramFiles%\mozilla firefox\plugin-container.exe".into() };
    assert!(found.iter().any(|i| i.evidence.contains(&proof)), "{found:?}");
}

/// Visual Studio Code y su edición Insiders viven en carpetas con el mismo principio.
#[test]
fn lo_de_la_edicion_beta_no_es_de_la_normal() {
    let e = engine();
    let code = find(&e, "Microsoft Visual Studio Code");
    let dir = code.install_location.clone().unwrap();
    let (cu, exe) = (Hive::CurrentUser, format!(r"{dir} Insiders\Code - Insiders.exe"));
    e.p.fs.create_dir_all(&format!(r"{dir} Insiders")).unwrap();
    e.p.fs.write_file(&exe, b"x").unwrap();
    let set = |key: &str, name: &str, value: &str| e.p.reg.set_value(cu, key, &crate::platform::RegValue::sz(name, value)).unwrap();
    let entry = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{1C1F2C4B-INSIDERS}_is1";
    set(entry, "DisplayName", "Microsoft Visual Studio Code Insiders (User)");
    set(entry, "InstallLocation", &format!(r"{dir} Insiders"));
    set(entry, "UninstallString", &format!(r#""{dir} Insiders\unins000.exe""#));
    // Con comillas y sin ellas.
    set(r"Software\Microsoft\Windows\CurrentVersion\Run", "Insiders", &format!("\"{exe}\" --oculto"));
    set(r"Software\Microsoft\Windows\CurrentVersion\Run", "Insiders 2", &format!("{exe} --oculto"));
    set(r"Software\Classes\*\shell\VSCodeInsiders\command", "", &format!("\"{exe}\" \"%1\""));
    set(r"Software\Classes\VSCodeInsiders.txt\shell\open\command", "", &format!("\"{exe}\" \"%1\""));
    set(r"Software\Classes\VSCodeInsiders.txt\DefaultIcon", "", &format!("{exe},0"));
    set(r"Software\Classes\Applications\Code - Insiders.exe\shell\open\command", "", &format!("\"{exe}\" \"%1\""));
    set(r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache", &format!("{exe}.FriendlyAppName"), "Insiders");
    set("Environment", "Path", &format!(r"{dir}\bin;{dir} Insiders\bin"));
    let r = uninstall_and_scan(&e, "Microsoft Visual Studio Code (User)");
    let theirs: Vec<String> = r.items.iter().map(|i| format!("{} {:?}", i.location(), i.evidence)).filter(|s| s.contains("Insiders")).collect();
    assert!(theirs.is_empty(), "{theirs:#?}\n{}", dump(&r));
    assert!(item(&r, |t| matches!(t, Target::PathEntry { .. })).is_some(), "la suya sí\n{}", dump(&r));
}

/// Un MSI que no dice dónde está (PuTTY): la carpeta sale de Windows Installer.
#[test]
fn msi_sin_carpeta() {
    let e = engine();
    let (lm, code, component) = (Hive::LocalMachine, "{0F2A1D3C-5B6E-4F70-8A9B-C0D1E2F30415}", "0".repeat(32));
    let product = crate::cmdline::pack_guid(code).unwrap();
    let ud = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18";
    let set = |key: &str, name: &str, value: &str| e.p.reg.set_value(lm, key, &crate::platform::RegValue::sz(name, value)).unwrap();
    let entry = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{code}");
    set(&entry, "DisplayName", "Terminal Fina 0.81 (64-bit)");
    set(&entry, "UninstallString", &format!("MsiExec.exe /X{code}"));
    set(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "Fina", r#""C:\Program Files\Fina\agente.exe""#);
    e.p.fs.create_dir_all(r"C:\Program Files\Fina").unwrap();
    e.p.fs.write_file(r"C:\Program Files\Fina\fina.exe", b"x").unwrap();
    assert_eq!(find(&e, "Terminal Fina").install_location, None);
    // Un GUID de ceros se abrevia con veinte `!`.
    set(&format!(r"{ud}\Products\{product}\Features"), "Main", &"!".repeat(20));
    set(&format!(r"{ud}\Components\{component}"), &product, r"C:\Program Files\Fina\fina.exe");
    assert_eq!(find(&e, "Terminal Fina").install_location.as_deref(), Some(r"C:\Program Files\Fina"));
    let r = forced_scan(&e, "Terminal Fina");
    expect_high(&r, path_item(&r, r"C:\Program Files\Fina"), "su carpeta");
    expect_high(&r, item(&r, |t| matches!(t, Target::RegValue { name, .. } if name == "Fina")), "su arranque");
}

#[test]
fn nvidia_vendor_folder_is_shared() {
    let e = engine();
    let d = e.p.dirs.clone();
    let r = uninstall_and_scan(&e, "NVIDIA GeForce Experience");
    for root in [&d.program_files, &d.program_data, &d.local_app_data] {
        let vendor = winpath::join(root, "NVIDIA Corporation");
        // Solo «si queda vacía» (DirIfEmpty): nunca entera.
        let whole = item(&r, |t| matches!(t, Target::Path { path, .. } if winpath::eq(path, &vendor)));
        assert!(whole.is_none(), "{vendor} es compartida con el controlador\n{}", dump(&r));
    }
    for k in [r"SOFTWARE\NVIDIA Corporation", r"SOFTWARE\NVIDIA Corporation\Global"] {
        let whole = item(&r, |t| matches!(t, Target::RegKey { path, .. } if path.eq_ignore_ascii_case(k)));
        assert!(whole.is_none(), "{k} es compartida\n{}", dump(&r));
    }
    // Su caché sí.
    let cef = winpath::join(&d.local_app_data, r"NVIDIA Corporation\NVIDIA GeForce Experience");
    expect_high(&r, path_item(&r, &cef), "caché de GeForce Experience");
}

#[test]
fn steam_game_stays_inside_its_folder() {
    let e = engine();
    let d = e.p.dirs.clone();
    let prog = find(&e, "Hollow Grove");
    let anchors = e.prepare(&prog);
    assert_eq!(anchors.dirs.len(), 1, "{:?}", anchors.dirs);
    assert!(anchors.dirs[0].ends_with(r"steamapps\common\Hollow Grove"), "{:?}", anchors.dirs);
    let r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
    let steam = find(&e, "Steam");
    let steam_dir = super::raw_anchor_dirs(&e.p, &steam).into_iter().next().expect("carpeta de Steam");
    for i in &r.items {
        if let Target::Path { path, .. } | Target::DirIfEmpty { path } = &i.target {
            assert!(
                !winpath::is_within(&steam_dir, path),
                "nunca borrar la carpeta de Steam ni algo que la contenga: {path}\n{}",
                dump(&r)
            );
        }
    }
    expect_high(&r, path_item(&r, &anchors.dirs[0]), "carpeta del juego");
    let saves = winpath::join(&d.local_low, r"Moonfern Studio\Hollow Grove");
    expect_personal(&r, path_item(&r, &saves), Personal::SavedGames);
}

#[test]
fn steam_game_uninstall_asks_steam_and_finishes() {
    // Antes se esperaba al proceso de steam.exe, que nunca se cierra: se quedaba colgado.
    let e = engine();
    let prog = find(&e, "Hollow Grove");
    assert_eq!(e.launcher_of(&prog, true).as_deref(), Some("Steam"));
    let anchors = e.prepare(&prog);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let t0 = std::time::Instant::now();
    let out = e.run_uninstaller(&prog, true, false, &cancel).unwrap();
    assert!(matches!(out, UninstallOutcome::Finished { .. }), "{out:?}");
    assert!(t0.elapsed() < std::time::Duration::from_secs(60));
    assert!(!e.p.fs.exists(&anchors.dirs[0]), "el juego se desinstaló");
    let steam = find(&e, "Steam");
    let steam_dir = super::raw_anchor_dirs(&e.p, &steam).into_iter().next().expect("carpeta de Steam");
    assert!(e.p.fs.exists(&winpath::join(&steam_dir, "steam.exe")), "Steam sigue instalado");
    let found = std::cell::RefCell::new(Vec::new());
    let r = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|ev| {
        if let ScanEvent::Found { location, .. } = ev {
            found.borrow_mut().push(location.to_string());
        }
    });
    assert!(!r.still_installed, "{}", dump(&r));
    assert!(anchors.size_before > 0 && r.uninstaller_bytes == anchors.size_before, "{} de {}", r.uninstaller_bytes, anchors.size_before);
    for it in r.items.iter().filter(|i| i.evidence[0] != Evidence::EmptyAfterCleanup) {
        assert!(found.borrow().contains(&it.location()), "la búsqueda no avisó de {}", it.location());
    }
}

#[test]
fn launcher_wait_stops_when_cancelled() {
    let e = engine();
    let prog = find(&e, "Hollow Grove");
    let cancel = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(e.run_uninstaller(&prog, true, false, &cancel).unwrap(), UninstallOutcome::Cancelled);
}

#[test]
fn adware_created_with_install_is_medium() {
    let e = engine();
    let d = e.p.dirs.clone();
    let r = uninstall_and_scan(&e, "Free PDF Converter");
    let sb = path_item(&r, &winpath::join(&d.program_data, "SearchBoost"));
    let Some(sb) = sb else { panic!("falta SearchBoost\n{}", dump(&r)) };
    assert_eq!(sb.confidence, Confidence::Medium, "{}", dump(&r));
    assert!(!sb.selected, "lo de confianza media no se marca solo");
    assert!(sb.evidence.iter().any(|ev| matches!(ev, Evidence::CreatedWithInstall { .. })));
    // Su actualizador arranca con Windows: también aparece, con la misma confianza.
    let run = item(&r, |t| matches!(t, Target::RegValue { name, .. } if name == "SearchBoost Updater"));
    let Some(run) = run else { panic!("falta el arranque de SearchBoost\n{}", dump(&r)) };
    assert_eq!(run.confidence, Confidence::Medium);
    assert!(!run.selected);
}

#[test]
fn broken_program_forced_scan() {
    let e = engine();
    let d = e.p.dirs.clone();
    let r = forced_scan(&e, "OldGame");
    expect_high(&r, path_item(&r, &winpath::join(&d.app_data, "OldGame")), "datos de OldGame");
    expect_high(&r, key_item(&r, Hive::CurrentUser, r"Software\Pixel Forge\OldGame"), "clave de OldGame");
    let lnk = winpath::join(&d.common_start_menu, r"OldGame\OldGame.lnk");
    let folder = winpath::join(&d.common_start_menu, "OldGame");
    assert!(
        path_item(&r, &lnk).is_some() || path_item(&r, &folder).is_some(),
        "acceso directo roto\n{}",
        dump(&r)
    );
    assert!(r.items.iter().any(|i| i.kind == LeftoverKind::UninstallEntry), "{}", dump(&r));
}

#[test]
fn msi_installer_data_is_found() {
    let e = engine();
    let r = forced_scan(&e, "Adobe Acrobat");
    let packed = "68AB67CA330133017706CB5110E47A00";
    let msi: Vec<_> = r
        .items
        .iter()
        .filter(|i| i.kind == LeftoverKind::InstallerData && i.location().contains(packed))
        .collect();
    assert!(!msi.is_empty(), "{}", dump(&r));
    assert!(msi.iter().all(|i| i.confidence == Confidence::High));
}

/// Para todos los programas de la demo: nunca nada protegido, nunca la carpeta de otro programa.
#[test]
fn invariants_for_every_program() {
    let e = engine();
    let all = e.programs();
    for prog in &all {
        let anchors = e.prepare(prog);
        let r = e.scan(prog, &anchors, ScanMode::Forced, &|_| {});
        let others: Vec<Program> = all.iter().filter(|o| o.id != prog.id).cloned().collect();
        let other_dirs = super::other_program_dirs(&e.p, prog, &others);
        for i in &r.items {
            match &i.target {
                Target::Path { path, .. } => {
                    assert!(!safety::is_protected_path(&e.p, path), "{}: protegido {path}", prog.name);
                    let n = winpath::norm(path);
                    if let Some((od, owner)) = other_dirs.iter().find(|(od, _)| winpath::within_norm(od, &n)) {
                        panic!("{}: {path} contiene la carpeta de {owner} ({od})\n{}", prog.name, dump(&r));
                    }
                }
                Target::RegKey { hive, path } => {
                    assert!(!safety::is_protected_key(*hive, path), "{}: clave protegida {path}", prog.name);
                    let foreign = others.iter().any(|o| {
                        o.registry_key.as_ref().is_some_and(|k| k.hive == *hive && k.path.eq_ignore_ascii_case(path))
                    });
                    assert!(!foreign, "{}: entrada de desinstalación de otro programa {path}", prog.name);
                }
                Target::Task { name } => assert!(!name.to_lowercase().starts_with(r"\microsoft\")),
                _ => {}
            }
        }
    }
}

/// `cargo test -p raiz-core print_reports -- --ignored --nocapture`: informes de toda la demo.
#[test]
#[ignore]
fn print_reports() {
    let e = engine();
    for prog in e.programs() {
        let anchors = e.prepare(&prog);
        let r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
        println!("== {} ({} elementos, {} excluidos)\n{}", prog.name, r.items.len(), r.excluded.len(), dump(&r));
    }
}

#[test]
fn stats_are_consistent_and_cached() {
    let e = engine();
    let all = e.programs();
    let procs = e.processes();
    let usage = e.usage_index();
    let ff = all.iter().find(|p| p.name.starts_with("Mozilla Firefox")).unwrap();
    let t = std::time::Instant::now();
    let first: Vec<ProgramStats> = all.iter().map(|p| e.stats(p, &all, &procs, &usage)).collect();
    let cold = t.elapsed();
    let t = std::time::Instant::now();
    let second: Vec<ProgramStats> = all.iter().map(|p| e.stats(p, &all, &procs, &usage)).collect();
    assert!(t.elapsed() <= cold * 2 + std::time::Duration::from_millis(50));
    for (a, b) in first.iter().zip(&second) {
        assert_eq!(a.size_bytes, b.size_bytes);
        assert_eq!(a.autostart, b.autostart);
    }
    let i = all.iter().position(|p| p.id == ff.id).unwrap();
    assert!(first[i].size_bytes.unwrap_or(0) > 100 << 20, "{:?}", first[i]);
    // Discord y Spotify arrancan con Windows; 7-Zip no.
    for (name, auto) in [("Discord", true), ("Spotify", true), ("7-Zip", false)] {
        let i = all.iter().position(|p| p.name.starts_with(name)).unwrap();
        assert_eq!(first[i].autostart, auto, "{name}");
    }
}

// ---------------------------------------------------------------- Instaladores hostiles

mod hostile {
    use std::sync::Arc;
    use std::time::SystemTime;

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{KnownDirs, Platform, RegValue};

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

    fn machine(entries: &[(&str, &str, &str)]) -> Engine {
        let reg = Arc::new(MemRegistry::new());
        let fs = Arc::new(MemFs::new());
        let dirs = KnownDirs::standard("Ana");
        let now = SystemTime::now();
        let old = now - std::time::Duration::from_secs(400 * 24 * 3600);
        for f in [r"C:\Program Files\Acme\Suite\suite.exe", r"C:\Program Files\Acme\Acme Tool\tool.exe"] {
            fs.add_file(f, 10, old);
        }
        for f in [
            r"C:\Windows\System32\kernel32.dll",
            r"C:\Users\Ana\Documents\Thesis\tesis.docx",
            r"C:\Users\Ana\OneDrive\fotos\a.jpg",
            r"C:\Users\Ana\proyecto\bin\uninst.exe",
            r"C:\Users\Ana\proyecto\src\main.rs",
            r"D:\Stuff\Things\file.bin",
        ] {
            fs.add_file(f, 10, now);
        }
        for (key, name, loc) in entries {
            let k = format!(r"{UNINSTALL}\{key}");
            reg.put(Hive::LocalMachine, &k, RegValue::sz("DisplayName", name));
            reg.put(Hive::LocalMachine, &k, RegValue::sz("Publisher", "Evil Corp"));
            reg.put(Hive::LocalMachine, &k, RegValue::sz("InstallLocation", loc));
            reg.put(Hive::LocalMachine, &k, RegValue::sz("UninstallString", r"C:\Windows\System32\cmd.exe /c exit"));
        }
        Engine::new(Platform {
            reg,
            fs,
            sys: Arc::new(NullSystem::default()),
            env: Arc::new(dirs.env_map()),
            dirs,
            demo: false,
        })
    }

    fn report(e: &Engine, name: &str) -> ScanReport {
        let prog = e.programs().into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}"));
        let anchors = e.prepare(&prog);
        e.scan(&prog, &anchors, ScanMode::Forced, &|_| {})
    }

    fn paths(r: &ScanReport) -> Vec<(String, Confidence)> {
        r.items
            .iter()
            .filter_map(|i| match &i.target {
                Target::Path { path, .. } | Target::DirIfEmpty { path } => Some((path.clone(), i.confidence)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dotdot_and_trailing_dots_never_reach_windows() {
        let e = machine(&[
            ("A", "Evil A", r"C:\Program Files\Foo\..\..\Windows"),
            ("B", "Evil B", r"C:\Windows.\System32"),
            ("C", "Evil C", r"C:\PROGRA~1\COMMON~1"),
        ]);
        for name in ["Evil A", "Evil B", "Evil C"] {
            let r = report(&e, name);
            for (p, _) in paths(&r) {
                assert!(!winpath::is_within(&p, r"C:\Windows"), "{name}: {p}\n{}", dump(&r));
                assert!(!winpath::eq(&p, r"C:\Program Files"), "{name}: {p}");
            }
        }
    }

    #[test]
    fn personal_folders_are_never_program_folders() {
        let e = machine(&[
            ("A", "Evil A", r"C:\Users\Ana\Documents\Thesis"),
            ("B", "Evil B", r"C:\Users\Ana\OneDrive"),
            ("C", "Evil C", r"C:\Users\Bob"),
            ("D", "Evil D", r"C:\Users\Ana\proyecto\bin"),
        ]);
        for name in ["Evil A", "Evil B", "Evil C", "Evil D"] {
            let r = report(&e, name);
            assert!(paths(&r).is_empty(), "{name}\n{}", dump(&r));
        }
    }

    #[test]
    fn unusual_install_dir_is_only_medium() {
        let e = machine(&[("A", "Evil A", r"D:\Stuff\Things"), ("B", "Evil B", r"D:\Stuff")]);
        let r = report(&e, "Evil A");
        let found = paths(&r);
        assert_eq!(found, vec![(r"D:\Stuff\Things".to_string(), Confidence::Medium)], "{}", dump(&r));
        assert!(paths(&report(&e, "Evil B")).is_empty(), "D:\\Stuff es demasiado general");
    }

    #[test]
    fn folder_holding_another_program_is_not_ours() {
        // «Acme Tool» (MSI, sin carpeta registrada) vive dentro de la carpeta de «Acme Suite».
        let e = machine(&[("A", "Acme Suite", r"C:\Program Files\Acme"), ("B", "Acme Tool", "")]);
        let r = report(&e, "Acme Suite");
        assert!(
            paths(&r).iter().all(|(p, _)| !winpath::eq(p, r"C:\Program Files\Acme")),
            "{}",
            dump(&r)
        );
    }
}

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// ¿Está entre los restos el estado de arranque `name` de esta rama?
fn state_item(r: &ScanReport, hive: Hive, name: &str) -> bool {
    item(r, |t| matches!(t, Target::RegValue { hive: h, path, name: n } if *h == hive && path.eq_ignore_ascii_case(APPROVED) && n == name)).is_some()
}

#[test]
fn el_interruptor_de_arranque_es_solo_el_suyo() {
    use crate::platform::RegValue;
    let e = engine();
    let on = RegValue::binary("Spotify", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    e.p.reg.set_value(Hive::CurrentUser, APPROVED, &on).unwrap();
    // Otra cosa que se llama igual y arranca para todo el equipo.
    e.p.reg.set_value(Hive::LocalMachine, RUN, &RegValue::sz("Spotify", r"C:\Otra\cosa.exe")).unwrap();
    e.p.reg.set_value(Hive::LocalMachine, APPROVED, &on).unwrap();
    let r = forced_scan(&e, "Spotify");
    assert!(state_item(&r, Hive::CurrentUser, "Spotify"), "{}", dump(&r));
    assert!(!state_item(&r, Hive::LocalMachine, "Spotify"), "{}", dump(&r));
}

#[test]
fn el_desinstalador_olvida_el_interruptor_de_arranque() {
    use crate::platform::RegValue;
    let e = engine();
    e.p.reg.set_value(Hive::CurrentUser, APPROVED, &RegValue::binary("Spotify", &[3; 12])).unwrap();
    let prog = find(&e, "Spotify");
    let anchors = e.prepare(&prog);
    e.p.reg.delete_value(Hive::CurrentUser, RUN, "Spotify").unwrap();
    let r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
    assert!(state_item(&r, Hive::CurrentUser, "Spotify"), "{}", dump(&r));
    // Si otro programa ya usa ese nombre, el interruptor es suyo.
    e.p.reg.set_value(Hive::CurrentUser, RUN, &RegValue::sz("Spotify", r"C:\Otra\cosa.exe")).unwrap();
    let r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
    assert!(!state_item(&r, Hive::CurrentUser, "Spotify"), "{}", dump(&r));
}
