use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::engine::{Engine, ExecuteOptions};
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::platform::{KnownDirs, RegValue};
use crate::quarantine::ItemStatus;

const SID: &str = "S-1-5-21-1-2-3-1001";
const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const MUI: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
const MENU: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs";
const DESKTOP: &str = r"C:\Users\Ana\Desktop";

fn days_ago(d: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(d * 86_400)
}

/// Un equipo con un programa vivo y las carpetas de siempre.
struct Pc {
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
    sys: NullSystem,
}

impl Pc {
    fn new() -> Self {
        let fs = MemFs::new();
        for d in [r"C:\Windows\System32", r"C:\Program Files", r"C:\Program Files (x86)", r"C:\ProgramData", r"C:\Users\Ana\AppData\Roaming", r"C:\Users\Ana\AppData\Local\Programs", r"C:\Users\Ana\AppData\LocalLow", r"D:\Juegos", MENU, DESKTOP] {
            fs.add_dir(d, days_ago(900));
        }
        fs.add_file(r"C:\Program Files\Vivo\vivo.exe", 1, days_ago(900));
        let sys = NullSystem { pc: Some("PC-DE-ANA".into()), sid: std::sync::Mutex::new(Some(SID.into())), ..Default::default() };
        Self { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys }
    }

    fn sz(&self, hive: Hive, key: &str, name: &str, value: &str) -> &Self {
        self.reg.put(hive, key, RegValue::sz(name, value));
        self
    }

    fn file(&self, path: &str, age: u64) -> &Self {
        self.fs.add_file(path, 1000, days_ago(age));
        self
    }

    fn lnk(&self, path: &str, target: &str) -> &Self {
        self.fs.add_file_bytes(path, lnk::build(target, None, None, None), days_ago(500));
        self
    }

    fn platform(self) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform { reg: self.reg, fs: self.fs, sys: Arc::new(self.sys), env: Arc::new(dirs.env_map()), dirs, demo: false }
    }

    fn find(self) -> Vec<Leftover> {
        let p = self.platform();
        let mut installed = inventory::registry_programs(&p);
        installed.extend(inventory::store_programs(&p));
        find(&p, &installed, &|_| {}).items
    }

    /// Ubicación y confianza de lo que encuentra.
    fn brief(self) -> Vec<(String, Confidence)> {
        self.find().into_iter().map(|i| (i.location(), i.confidence)).collect()
    }
}

use Confidence::{High, Medium};

#[test]
fn arranque() {
    const FOO: &str = r"C:\Program Files\Foo\foo.exe";
    let dead = |hive: Hive, key: &str, cmd: &str| {
        let pc = Pc::new();
        pc.sz(hive, key, "X", cmd);
        pc.file(r"C:\Program Files (x86)\Antiguo\a.exe", 900);
        pc.fs.unknown.lock().unwrap().push(r"C:\Program Files\Cerrado".into());
        pc.find().first().map(|i| (i.confidence, i.evidence[0].clone()))
    };
    let at = |path: &str, c: Confidence| Some((c, Evidence::MissingTarget { path: path.into() }));
    for (cmd, path, c) in [
        (r#""C:\Program Files\Foo\foo.exe" /min"#, FOO, High),
        (r"C:\Program Files\Foo\foo.exe -x", FOO, High),
        (r"%ProgramFiles%\Foo\foo.exe", FOO, High),
        (r"%APPDATA%\Foo\foo.exe", r"C:\Users\Ana\AppData\Roaming\Foo\foo.exe", High),
        (r#"rundll32.exe "C:\Program Files\Foo\a.dll",Start x"#, r"C:\Program Files\Foo\a.dll", High),
        (r"C:\Windows\System32\rundll32.exe C:\Foo\a.dll,Start", r"C:\Foo\a.dll", High),
        // Otra unidad: puede ser un disco que se quita y se pone.
        (r"D:\Foo\foo.exe", r"D:\Foo\foo.exe", Medium),
    ] {
        assert_eq!(dead(HKCU, RUN, cmd), at(path, c), "{cmd}");
    }
    for cmd in [
        r"C:\Program Files\Vivo\vivo.exe",
        r"C:\Program Files\Vivo\vivo -min",
        r"C:\Program Files\Foo Bar\foo -x",
        r"%DESCONOCIDA%\foo.exe",
        r"rundll32 C:\Foo\a.dll Start",
        r"\\servidor\x\foo.exe",
        r"Z:\foo.exe",
        r"C:\Windows\System32\nada.exe",
        r"C:\Program Files\WindowsApps\Foo\foo.exe",
        r"C:\PROGRA~1\Foo\foo.exe",
        r"C:\Program Files\Cerrado\foo.exe",
        "foo.exe",
        "",
    ] {
        assert_eq!(dead(HKCU, RUN, cmd), None, "{cmd}");
    }
    // Lo de todo el equipo no puede usar las variables de Ana.
    assert_eq!(dead(HKLM, RUN, r"%APPDATA%\Foo\foo.exe"), None);
    // Los programas de 32 bits ven «Program Files (x86)» donde pone «Program Files».
    let wow = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    assert_eq!(dead(HKLM, wow, r"C:\Program Files\Antiguo\a.exe"), None);
    assert!(dead(HKLM, RUN, r"C:\Program Files\Antiguo\a.exe").is_some());
}

#[test]
fn accesos_directos() {
    let pc = Pc::new();
    let foo = r"C:\Program Files\Foo\foo.exe";
    pc.lnk(&format!(r"{DESKTOP}\Foo.lnk"), foo);
    pc.lnk(&format!(r"{DESKTOP}\Vivo.lnk"), r"C:\Program Files\Vivo\vivo.exe");
    pc.lnk(&format!(r"{DESKTOP}\Informe.lnk"), r"C:\Program Files\Foo\informe.pdf");
    // La carpeta del programa se va entera: también «Ayuda», que está en la suya.
    pc.lnk(&format!(r"{MENU}\Foo\Foo.lnk"), foo);
    pc.lnk(&format!(r"{MENU}\Foo\Ayuda.lnk"), r"C:\Program Files\Foo\docs\ayuda.html");
    // Aquí queda algo que no se sabe de quién es.
    pc.lnk(&format!(r"{MENU}\Bar\Bar.lnk"), r"C:\Program Files\Bar\bar.exe");
    pc.file(&format!(r"{MENU}\Bar\Web.url"), 500);
    pc.lnk(&format!(r"{MENU}\Startup\Foo al inicio.lnk"), foo);
    let mut got: Vec<(String, Option<String>)> = pc.find().into_iter().inspect(|i| assert!(i.confidence == High && i.selected)).map(|i| (i.location(), i.owner)).collect();
    got.sort();
    let want = |p: String, o: &str| (p, Some(o.to_string()));
    assert_eq!(got, [
        want(format!(r"{MENU}\Bar\Bar.lnk"), "Bar"),
        want(format!(r"{MENU}\Foo"), "Foo"),
        want(format!(r"{MENU}\Foo\Ayuda.lnk"), "Foo"),
        want(format!(r"{MENU}\Foo\Foo.lnk"), "Foo"),
        want(format!(r"{MENU}\Startup\Foo al inicio.lnk"), "Foo"),
        want(format!(r"{DESKTOP}\Foo.lnk"), "Foo"),
    ]);
}

/// Añade a un acceso directo el equipo donde se hizo y el disco del destino.
fn made_at(mut b: Vec<u8>, machine: Option<&str>, serial: u32) -> Vec<u8> {
    // Cabecera (0x4C) + LinkInfo; VolumeID empieza en 0x24 y su número de serie va 8 bytes después.
    let at = 0x4C + 0x24 + 8;
    b[at..at + 4].copy_from_slice(&serial.to_le_bytes());
    if let Some(m) = machine {
        b.truncate(b.len() - 4);
        for v in [0x60u32, 0xA000_0003, 0x58, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let mut name = m.as_bytes().to_vec();
        name.resize(0x50, 0);
        b.extend_from_slice(&name);
        b.extend_from_slice(&[0; 4]);
    }
    b
}

#[test]
fn accesos_de_otro_sitio() {
    let found = |path: &str, target: &str, machine: Option<&str>, serial: u32, change: &dyn Fn(&mut Pc)| {
        let mut pc = Pc::new();
        pc.fs.add_dir(r"E:\", days_ago(900));
        pc.sys.serials.push(("E:".into(), 7));
        pc.fs.add_file_bytes(path, made_at(lnk::build(target, None, None, None), machine, serial), days_ago(500));
        change(&mut pc);
        pc.find().len()
    };
    let (desk, foo) = (r"C:\Users\Ana\Desktop\Foo.lnk", r"C:\Program Files\Foo\foo.exe");
    let same = |_: &mut Pc| {};
    assert_eq!(found(desk, foo, None, 0, &same), 1);
    assert_eq!(found(desk, foo, Some("pc-de-ana"), 0, &same), 1);
    // Lo trajo OneDrive de otro equipo.
    assert_eq!(found(desk, foo, Some("portatil"), 0, &same), 0);
    assert_eq!(found(desk, foo, Some("pc-de-ana"), 0, &|pc| pc.sys.pc = None), 0);
    let cloud = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\OneDrive - Casa\Foo.lnk";
    assert_eq!(found(cloud, foo, None, 0, &same), 0);
    assert_eq!(found(cloud, foo, Some("pc-de-ana"), 0, &same), 2, "y su carpeta");
    // Otro disco con la misma letra.
    assert_eq!(found(desk, r"E:\Foo\foo.exe", None, 7, &same), 1);
    assert_eq!(found(desk, r"E:\Foo\foo.exe", None, 8, &same), 0);
    assert_eq!(found(desk, r"E:\Foo\foo.exe", None, 0, &same), 0);
    // Windows sabe a dónde se movió.
    assert_eq!(found(desk, foo, None, 0, &|pc| pc.sys.moved.push(desk.into())), 0);
    // De Windows Installer: se repara solo.
    let advertised = |pc: &mut Pc| {
        let mut b = lnk::build(foo, None, None, None);
        b[0x15] |= 0x10;
        pc.fs.add_file_bytes(desk, b, days_ago(500));
    };
    assert_eq!(found(desk, foo, None, 0, &advertised), 0);
}

#[test]
fn tareas() {
    let exec = |c: &str, a: &str| format!("<Exec><Command>{c}</Command><Arguments>{a}</Arguments></Exec>");
    let found = |principal: &str, actions: &str| {
        let pc = Pc::new();
        let xml = format!("<Task><Principals><Principal>{principal}</Principal></Principals><Actions>{actions}</Actions></Task>");
        pc.fs.add_file_bytes(r"C:\Windows\System32\Tasks\Foo\Avisar", xml.into_bytes(), days_ago(500));
        pc.brief()
    };
    let gone = exec(r"C:\Program Files\Foo\foo.exe", "/x");
    let alive = exec(r"C:\Program Files\Vivo\vivo.exe", "");
    let hit = vec![(r"Tarea programada: \Foo\Avisar".to_string(), High)];
    assert_eq!(found("", &gone), hit);
    assert_eq!(found("", &format!("{gone}{}", exec("&quot;%ProgramFiles%\\Foo\\b.exe&quot;", ""))), hit);
    assert_eq!(found("", &format!("{gone}{alive}")), []);
    assert_eq!(found("", &format!("{gone}<ComHandler><ClassId>x</ClassId></ComHandler>")), []);
    assert_eq!(found("", ""), []);
    // Con los argumentos pegados a la orden, el programa sigue ahí.
    assert_eq!(found("", &exec(r"C:\Program Files\Vivo\vivo.exe /x", "")), []);
    // Con contraseña guardada no se podría devolver.
    assert_eq!(found("<LogonType>Password</LogonType>", &gone), []);
    // %APPDATA% solo es el de Ana si la tarea es de Ana.
    let hers = exec(r"%APPDATA%\Foo\foo.exe", "");
    assert_eq!(found(&format!("<UserId>{SID}</UserId>"), &hers), hit);
    assert_eq!(found("<UserId>S-1-5-21-1-2-3-1002</UserId>", &hers), []);
    assert_eq!(found("<GroupId>S-1-5-32-545</GroupId>", &hers), []);
}

#[test]
fn servicios() {
    let found = |kind: u32, image: &str, change: &dyn Fn(&Pc, &str)| {
        let pc = Pc::new();
        let key = r"SYSTEM\CurrentControlSet\Services\FooSvc";
        pc.reg.put(HKLM, key, RegValue::dword("Type", kind));
        pc.sz(HKLM, key, "ImagePath", image).sz(HKLM, key, "DisplayName", "Foo Service");
        change(&pc, key);
        pc.find().first().map(|i| (i.confidence, i.owner.clone().unwrap()))
    };
    let foo = r#""C:\Program Files\Foo\svc.exe" -k"#;
    let same = |_: &Pc, _: &str| {};
    let hit = |c: Confidence| Some((c, "Foo".to_string()));
    assert_eq!(found(0x10, foo, &same), hit(High));
    assert_eq!(found(0x120, r"\??\C:\Program Files\Foo\svc.exe", &same), hit(High));
    // Su carpeta sigue ahí: puede estar a medio actualizar.
    assert_eq!(found(0x10, foo, &|pc, _| { pc.file(r"C:\Program Files\Foo\datos.db", 500); }), hit(Medium));
    for (kind, image) in [(1, r"\??\C:\Program Files\Foo\foo.sys"), (0x60, foo), (0xE0, foo), (0x20, r"%SystemRoot%\system32\svchost.exe -k x"), (0x10, r"%LOCALAPPDATA%\Foo\svc.exe"), (0x10, r"C:\Program Files\Vivo\vivo.exe"), (0x10, r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18\MsMpEng.exe"), (0x10, r"C:\Program Files\Windows Defender\NisSrv.exe")] {
        assert_eq!(found(kind, image, &same), None, "{kind:x} {image}");
    }
    assert_eq!(found(0x10, foo, &|pc, key| { pc.reg.put(HKLM, key, RegValue::dword("DeleteFlag", 1)); }), None);
}

#[test]
fn app_paths_y_path() {
    let pc = Pc::new();
    let (a, b) = (r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths");
    for base in [a, b] {
        pc.sz(HKLM, &format!(r"{base}\foo.exe"), "", r"C:\Program Files\Foo\foo.exe").sz(HKLM, &format!(r"{base}\vivo.exe"), "", r"C:\Program Files\Vivo\vivo.exe");
    }
    pc.file(r"C:\Users\Ana\AppData\Local\Programs\Python\Python312\python.exe", 500);
    let machine = r"C:\Windows\System32;C:\Program Files\Foo\bin\;C:\Program Files\Vivo;C:\Program Files\Vivo\extra;%USERPROFILE%\x;D:\Cosas\bin;C:\Program Files\Viejo";
    pc.sz(HKLM, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment", "Path", machine);
    pc.sz(HKCU, "Environment", "Path", r"%USERPROFILE%\go\bin;%APPDATA%\npm;%LOCALAPPDATA%\Programs\Python\Python312\Scripts;%LOCALAPPDATA%\Programs\Baz\bin");
    let env = |h: &str, e: &str| (format!(r"{h} → Path → {e}"), Medium);
    let mut got = pc.brief();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    let system = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    assert_eq!(got, [
        env(r"HKCU\Environment", r"%LOCALAPPDATA%\Programs\Baz\bin"),
        (format!(r"HKLM\{a}\foo.exe"), High),
        env(system, r"C:\Program Files\Foo\bin\"),
        env(system, r"C:\Program Files\Viejo"),
    ]);
}

#[test]
fn entradas_de_la_lista() {
    let found = |values: &[(&str, &str)]| {
        let pc = Pc::new();
        let key = format!(r"{UNINSTALL}\Foo");
        pc.sz(HKLM, &key, "DisplayName", "Foo").sz(HKLM, &key, "UninstallString", r#""C:\Program Files\Foo\uninst.exe" /S"#);
        for (n, v) in values {
            pc.sz(HKLM, &key, n, v);
        }
        pc.find().first().map(|i| i.confidence)
    };
    assert_eq!(found(&[("InstallLocation", r"C:\Program Files\Foo\")]), Some(High));
    assert_eq!(found(&[("InstallLocation", r"C:\Program Files\Vivo")]), None);
    // Sin carpeta hace falta otra prueba que no sea la misma.
    assert_eq!(found(&[("DisplayIcon", r"C:\Program Files\Foo App\foo.exe,0")]), Some(High));
    assert_eq!(found(&[("DisplayIcon", r"C:\Program Files\Foo\foo.exe")]), Some(Medium));
    assert_eq!(found(&[("DisplayIcon", r"C:\Program Files\Vivo\vivo.exe")]), None);
    assert_eq!(found(&[]), Some(Medium));
    let there = ("InstallLocation", r"C:\Program Files\Foo");
    for other in [
        ("UninstallString", "MsiExec.exe /X{AC76BA86-1033-1033-7760-BC15014EA700}"),
        ("UninstallString", r"C:\Program Files\Vivo\vivo.exe /u"),
        ("UninstallString", r"%LOCALAPPDATA%\Foo\uninst.exe"),
        ("BundleCachePath", r"C:\ProgramData\Package Cache\x\setup.exe"),
        ("DisplayName", "Microsoft Visual C++ 2015 Redistributable"),
    ] {
        assert_eq!(found(&[there, other]), None, "{other:?}");
    }
}

// ================================================================== Fantasmas

/// «Nebula Editor» se quitó hace tiempo y dejó sus ajustes.
fn nebula() -> Pc {
    let pc = Pc::new();
    let exe = r"C:\Program Files\Nebula\nebula.exe";
    pc.sz(HKCU, MUI, &format!("{exe}.FriendlyAppName"), "Nebula Editor").sz(HKCU, MUI, &format!("{exe}.ApplicationCompany"), "Nebula Labs, Inc.");
    pc.sz(HKCU, r"Software\Nebula Labs\Nebula Editor", "Tema", "oscuro");
    pc.file(r"C:\Users\Ana\AppData\Roaming\Nebula Editor\ajustes.json", 200);
    // Windows apunta lo que se abre.
    used(&pc, r"C:\Windows\notepad.exe", 1);
    pc
}

fn used(pc: &Pc, exe: &str, days: u64) {
    let mut data = vec![0u8; 72];
    data[60..68].copy_from_slice(&usage::utc_to_filetime(days_ago(days).into()).to_le_bytes());
    pc.reg.put(HKCU, r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{X}\Count", RegValue::binary(&usage::rot13(exe), &data));
}

fn install(pc: &Pc, name: &str, publisher: &str) {
    let key = format!(r"{UNINSTALL}\{name}");
    pc.sz(HKLM, &key, "DisplayName", name).sz(HKLM, &key, "Publisher", publisher).sz(HKLM, &key, "UninstallString", r"C:\Program Files\Vivo\vivo.exe /u");
}

#[test]
fn fantasma() {
    let pc = nebula();
    pc.sz(HKCU, RUN, "nbtray", r"C:\Program Files\Nebula\bin\tray.exe");
    pc.file(r"C:\ProgramData\Nebula\cache.bin", 200).file(r"C:\Program Files\Nebula\registro.log", 200);
    install(&pc, "Vivo", "Vivo Inc.");
    used(&pc, r"C:\Program Files\Nebula\nebula.exe", 205);
    let mut items = pc.find();
    // Lo que apuntaba a su carpeta lleva el mismo nombre, y eso sí es seguro.
    let run = items.remove(items.iter().position(|i| i.kind == LeftoverKind::Startup).unwrap());
    assert_eq!((run.owner.as_deref(), run.selected), (Some("Nebula Editor"), true));
    assert!(items.iter().all(|i| i.confidence == Medium && !i.selected && i.owner.as_deref() == Some("Nebula Editor")));
    assert!(items.iter().all(|i| matches!(&i.evidence[0], Evidence::GhostProgram { name, .. } if name == "Nebula Editor")));
    let got: Vec<String> = items.iter().map(Leftover::location).collect();
    let exe = r"C:\Program Files\Nebula\nebula.exe";
    assert_eq!(got, [
        r"C:\Program Files\Nebula".to_string(),
        r"C:\ProgramData\Nebula".into(),
        r"C:\Users\Ana\AppData\Roaming\Nebula Editor".into(),
        r"HKCU\Software\Nebula Labs\Nebula Editor".into(),
        format!(r"HKCU\{MUI} → {exe}.ApplicationCompany"),
        format!(r"HKCU\{MUI} → {exe}.FriendlyAppName"),
    ]);
    assert_eq!(items[0].evidence[1], Evidence::Untouched { days: 200 });
}

/// Un acceso directo roto también sirve de pista.
#[test]
fn fantasma_de_un_acceso_roto() {
    let pc = Pc::new();
    pc.lnk(&format!(r"{MENU}\Nebula Editor\Nebula Editor.lnk"), r"C:\Program Files\Nebula Editor\nebula.exe");
    pc.file(r"C:\Users\Ana\AppData\Roaming\Nebula Editor\ajustes.json", 200);
    let got: Vec<(String, bool)> = pc.find().iter().map(|i| (i.location(), i.selected)).collect();
    assert!(got.contains(&(r"C:\Users\Ana\AppData\Roaming\Nebula Editor".into(), false)), "{got:?}");
}

#[test]
fn no_es_un_fantasma() {
    let roaming = r"C:\Users\Ana\AppData\Roaming\Nebula Editor";
    let exe = r"C:\Program Files\Nebula\nebula.exe";
    type Change = Box<dyn Fn(&mut Pc)>;
    let cases: Vec<(&str, Change)> = vec![
        ("sigue instalado", Box::new(|pc| install(pc, "Nebula Editor 4.2", "Nebula Labs, Inc."))),
        ("se parece a algo instalado", Box::new(|pc| install(pc, "Nebula Editor Pro", "Otra gente"))),
        ("se movió", Box::new(|pc| { pc.file(r"D:\Apps\nebula.exe", 5).sz(HKCU, MUI, r"D:\Apps\nebula.exe.FriendlyAppName", "Otro nombre"); })),
        ("se actualizó y cambió de archivo", Box::new(|pc| { pc.file(r"D:\Apps\nb4.exe", 5).sz(HKCU, MUI, r"D:\Apps\nb4.exe.FriendlyAppName", "Nebula Editor"); })),
        ("está abierto desde otro sitio", Box::new(|pc| pc.sys.running.push(r"D:\Apps\nebula.exe".into()))),
        ("queda otro programa en su carpeta", Box::new(|pc| { pc.file(r"C:\Program Files\Nebula\bin\visor.exe", 500); })),
        ("no se sabe si está", Box::new(|pc| pc.fs.unknown.lock().unwrap().push(r"C:\Program Files\Nebula".into()))),
        ("sus claves dicen dónde está", Box::new(|pc| { pc.file(r"D:\Apps\Nebula\n4.exe", 5).sz(HKCU, r"Software\Nebula Labs\Nebula Editor\Setup", "Dir", r"D:\Apps\Nebula"); })),
    ];
    assert_eq!(nebula().find().len(), 4);
    for (why, change) in cases {
        let mut pc = nebula();
        change(&mut pc);
        assert_eq!(pc.brief(), [], "{why}");
    }

    // La carpeta no, pero lo demás sí.
    let cases: Vec<(&str, Change)> = vec![
        ("algo ha escrito dentro hace poco", Box::new(move |pc| { pc.file(&format!(r"{roaming}\nuevo.txt"), 30); })),
        ("algo escribió dentro después del último uso", Box::new(move |pc| used(pc, exe, 300))),
        ("hay un programa abierto dentro", Box::new(move |pc| pc.sys.running.push(format!(r"{roaming}\ayudante.scr")))),
        ("algo que arranca con Windows la usa", Box::new(move |pc| { pc.sz(HKCU, RUN, "Vivo", &format!(r#""C:\Program Files\Vivo\vivo.exe" --datos "{roaming}\x""#)); })),
        ("tiene un programa dentro", Box::new(move |pc| { pc.file(&format!(r"{roaming}\bin\a.exe"), 200); })),
    ];
    for (why, change) in cases {
        let mut pc = nebula();
        change(&mut pc);
        assert!(!pc.brief().iter().any(|(l, _)| l == roaming), "{why}");
    }
}

/// Sin la lista completa de lo instalado no se señala a nadie, y lo que es de todo el equipo no
/// se toca si lo puede estar usando otra persona.
#[test]
fn fantasmas_con_cuidado() {
    let mut pc = nebula();
    pc.sz(HKCU, RUN, "nbtray", r"C:\Program Files\Nebula\bin\tray.exe");
    pc.sys.no_store_list = true;
    assert_eq!(pc.brief(), [(format!(r"HKCU\{RUN} → nbtray"), High)]);

    let shared = |others: bool| {
        let pc = nebula();
        pc.sz(HKLM, r"SOFTWARE\Nebula Editor", "Dir", "x").file(r"C:\ProgramData\Nebula\cache.bin", 200).file(r"C:\Program Files\Nebula\registro.log", 200);
        pc.sz(HKLM, &format!(r"{PROFILES}\{SID}"), "ProfileImagePath", r"C:\Users\Ana");
        if others {
            pc.file(r"C:\Users\Berto\NTUSER.DAT", 1).sz(HKLM, &format!(r"{PROFILES}\S-1-5-21-1-2-3-1002"), "ProfileImagePath", r"C:\Users\Berto");
        }
        let found: Vec<String> = pc.brief().into_iter().map(|(l, _)| l).collect();
        (found.iter().filter(|l| ["HKLM", r"C:\ProgramData", r"C:\Program Files"].iter().any(|s| l.starts_with(s))).count(), found.len())
    };
    assert_eq!(shared(false), (3, 7));
    assert_eq!(shared(true), (0, 4));
}

/// Lo que se abre una vez y se tira no es un programa que ya no está.
#[test]
fn de_paso() {
    for (exe, name) in [
        (r"C:\Users\Ana\Downloads\Nebula Editor.exe", "Nebula Editor"),
        (r"C:\Users\Ana\AppData\Local\Temp\x\nebula.exe", "Nebula Editor"),
        (r"C:\Users\Ana\Desktop\nebula.exe", "Nebula Editor"),
        (r"D:\Setup\nebula.exe", "Nebula Editor Setup"),
        (r"D:\bin\setup.exe", "setup.exe"),
        (r"D:\bin\n.exe", "Update"),
    ] {
        let pc = Pc::new();
        pc.sz(HKCU, MUI, &format!("{exe}.FriendlyAppName"), name);
        for f in ["Nebula Editor", "Nebula Editor Setup", "Setup", "bin", "Update"] {
            pc.file(&format!(r"C:\Users\Ana\AppData\Roaming\{f}\a.txt"), 400);
        }
        assert_eq!(pc.brief(), [], "{exe}");
    }
}

/// Lo que puede estar en la carpeta de un fantasma y es del usuario, va aparte.
#[test]
fn partidas_de_un_fantasma() {
    let pc = nebula();
    pc.file(r"C:\Users\Ana\AppData\Roaming\Nebula Editor\saves\partida1.sav", 300);
    let items = pc.find();
    let dir = items.iter().find(|i| i.kind == LeftoverKind::Folder).unwrap();
    assert_eq!((dir.personal, dir.user_data, dir.size), (Some(Personal::SavedGames), true, 2000));
}

/// Entre buscar y pulsar, el programa se ha vuelto a instalar.
#[test]
fn ha_vuelto() {
    let pc = Pc::new();
    let foo = r"C:\Program Files\Foo\foo.exe";
    pc.sz(HKCU, RUN, "Foo", foo).lnk(&format!(r"{DESKTOP}\Foo.lnk"), foo).lnk(&format!(r"{DESKTOP}\Bar.lnk"), r"C:\Program Files\Bar\bar.exe");
    let fs = pc.fs.clone();
    let e = Engine::new(pc.platform());
    let report = e.orphans(&|_| {});
    assert_eq!(report.selected_count(), 3);
    fs.add_file(foo, 1, SystemTime::now());

    let record = e.execute_orphans("Sobras", &report, &ExecuteOptions::default()).unwrap();
    let got: Vec<(String, bool)> = record.items.iter().map(|i| (i.location.clone(), i.status == ItemStatus::Done)).collect();
    assert_eq!(got.len(), 3);
    for (location, done) in got {
        assert_eq!(done, location.ends_with("Bar.lnk"), "{location}");
    }
    assert!(e.p.reg.value(HKCU, RUN, "Foo").is_some() && e.p.fs.exists(&format!(r"{DESKTOP}\Foo.lnk")));
    assert_eq!(e.history()[0].items, 1);

    // Y si ha vuelto todo, no se apunta nada.
    fs.add_file(r"C:\Program Files\Bar\bar.exe", 1, SystemTime::now());
    e.restore(&record.id).unwrap();
    let again = e.execute_orphans("Sobras", &report, &ExecuteOptions::default()).unwrap();
    assert!(again.id.is_empty() && again.items.len() == 3 && e.history().len() == 1);
}

#[test]
fn reglas_del_cortafuegos() {
    let rule = |app: &str| format!("v2.33|Action=Allow|Active=TRUE|Dir=In|App={app}|Name=Regla|");
    let pc = Pc::new();
    for (name, app) in [
        ("muerta", r"C:\Program Files\Foo\foo.exe"),
        ("en otra unidad", r"D:\Juegos\Foo\foo.exe"),
        ("viva", r"%ProgramFiles%\Vivo\vivo.exe"),
        ("de Windows", "System"),
        ("servicio", r"%SystemRoot%\system32\svchost.exe"),
        ("de cada cuenta", r"%LOCALAPPDATA%\Foo\foo.exe"),
        ("unidad que no está", r"X:\Foo\foo.exe"),
        ("en red", r"\\servidor\foo\foo.exe"),
    ] {
        pc.sz(HKLM, scan::FIREWALL, name, &rule(app));
    }
    pc.sz(HKLM, scan::FIREWALL, "sin programa", "v2.33|Action=Allow|LPort=80|Name=Regla|");
    let at = |name: &str| format!(r"HKLM\{} → {name}", scan::FIREWALL);
    assert_eq!(pc.brief(), [(at("en otra unidad"), Medium), (at("muerta"), High)]);
}
