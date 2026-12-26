//! La red: lo del usuario, a salvo mientras trabaja un desinstalador que no puede preguntar.
//!
//! Sin ventanas, hay desinstaladores que se llevan también las notas, las partidas o los ajustes: el
//! de Notepad++ borra hasta las notas sin guardar. Antes de abrirlo, cada archivo de esas carpetas
//! recibe un segundo nombre en la de Raíz (un enlace duro: ni se copia ni ocupa) y se apunta lo que
//! hay en el registro. Al acabar, si falta algo del usuario vuelve a su sitio y la red se quita.
//!
//! Queda anotado en el disco antes de empezar: si se va la luz a la mitad, lo que falte vuelve al
//! abrir Raíz otra vez.

use std::io;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::model::{Leftover, Personal, Target};
use crate::platform::{FsEntry, Platform};
use crate::quarantine::{self, RegTree};
use crate::{personal, winpath};

const FOLDER: &str = "red";
const SHEET: &str = "red.json";
/// Con más archivos solo se guarda lo que es del usuario, sin lo que lo acompaña.
const MAX_FILES: usize = 20_000;
/// En otra unidad no hay enlaces: se copia, hasta aquí.
const MAX_COPY: u64 = 2 << 30;
/// Windows tarda un momento en soltar una carpeta recién borrada.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 300 });
const PAUSES: usize = 10;

#[derive(Default, Serialize, Deserialize)]
struct Sheet {
    folders: Vec<Folder>,
    keys: Vec<Key>,
}

#[derive(Serialize, Deserialize)]
struct Folder {
    target: Target,
    files: Vec<File>,
}

#[derive(Serialize, Deserialize)]
struct File {
    /// Su nombre en la red.
    stored: String,
    path: String,
    /// Es del usuario. Si solo falta lo demás, no se devuelve nada.
    yours: bool,
    /// Es una copia: al volver toma los permisos de su sitio.
    #[serde(default)]
    copied: bool,
}

#[derive(Serialize, Deserialize)]
struct Key {
    target: Target,
    tree: RegTree,
}

/// No se ha abierto un desinstalador en silencio porque no se ha podido poner a salvo lo del usuario.
#[derive(Clone, Copy, Debug)]
pub struct Unsafe(pub Personal);

impl std::fmt::Display for Unsafe {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(UNSAFE)
    }
}

impl std::error::Error for Unsafe {}

pub(crate) const UNSAFE: &str = "podría llevarse cosas tuyas y no se han podido poner a salvo. Quítalo con sus ventanas";

/// Una red puesta. Si se pierde sin recogerla, la recoge [`recover`].
pub(crate) struct Net {
    dir: String,
    sheet: Sheet,
}

fn base(p: &Platform) -> Option<String> {
    quarantine::store_dir(p).map(|d| winpath::join(&d, FOLDER))
}

/// Pone la red debajo de lo que hay del usuario en `items`. `home`: las carpetas del programa.
/// `None` si no hay nada que guardar. Si algo suyo no se puede guardar, falla: sin red no se empieza.
pub(crate) fn cast(p: &Platform, items: &[Leftover], home: &[String], game: bool) -> io::Result<Option<Net>> {
    let home: Vec<String> = home.iter().map(|d| winpath::norm(d)).collect();
    let at_home = |path: &str| {
        let n = winpath::norm(path);
        home.iter().any(|h| winpath::within_norm(&n, h))
    };
    let mut found = Vec::new();
    let mut sheet = Sheet::default();
    for it in items.iter().filter(|i| i.personal.is_some()) {
        match &it.target {
            Target::Path { path, .. } => {
                let played = game && !at_home(path) && !p.dirs.user_profile.is_empty() && winpath::is_within(path, &p.dirs.user_profile);
                let mut files = personal::files(p, path, played);
                // En la carpeta del programa, lo demás es el programa.
                files.retain(|(e, yours)| *yours || !at_home(&e.path));
                if files.len() > MAX_FILES {
                    files.retain(|(_, yours)| *yours);
                }
                if files.iter().any(|(_, yours)| *yours) {
                    found.push((it.target.clone(), files));
                }
            }
            Target::RegKey { hive, path } => sheet.keys.push(Key { target: it.target.clone(), tree: quarantine::export_key(p, *hive, path).map_err(io::Error::other)? }),
            _ => {}
        }
    }
    if found.is_empty() && sheet.keys.is_empty() {
        return Ok(None);
    }
    let base = base(p).ok_or(io::ErrorKind::NotFound)?;
    quarantine::secure_store(p)?;
    p.fs.create_dir_all(&base)?;
    let mut net = Net { dir: winpath::join(&base, &format!("{}-{}", Utc::now().format("%Y%m%d-%H%M%S-%3f"), std::process::id())), sheet };
    p.fs.create_dir(&net.dir)?;
    match net.fill(p, found) {
        Ok(()) => Ok(Some(net)),
        Err(e) => {
            net.remove(p);
            Err(e)
        }
    }
}

impl Net {
    fn fill(&mut self, p: &Platform, found: Vec<(Target, Vec<(FsEntry, bool)>)>) -> io::Result<()> {
        let (mut count, mut room) = (0usize, MAX_COPY);
        for (target, files) in found {
            let mut folder = Folder { target, files: Vec::new() };
            for (e, yours) in files {
                count += 1;
                let stored = count.to_string();
                let to = winpath::join(&self.dir, &stored);
                let copied = p.fs.link_file(&e.path, &to).is_err();
                if copied {
                    let copy = if e.size > room { Err(io::ErrorKind::FileTooLarge.into()) } else { p.fs.copy_file(&e.path, &to) };
                    match copy {
                        Ok(()) => room -= e.size,
                        // Se acaba de ir él solo: ya no hay nada que guardar.
                        Err(_) if p.fs.missing(&e.path) => continue,
                        Err(e) if yours => return Err(e),
                        Err(_) => continue,
                    }
                }
                folder.files.push(File { stored, path: e.path, yours, copied });
            }
            self.sheet.folders.push(folder);
        }
        // Sin apunte no hay red que valga: tras un corte de luz no se sabría de dónde es cada cosa.
        let data = serde_json::to_vec(&self.sheet).map_err(io::Error::other)?;
        p.fs.write_atomic(&winpath::join(&self.dir, SHEET), &data)
    }

    /// Devuelve a su sitio lo que falte y quita la red. Da las carpetas y claves que han vuelto.
    pub(crate) fn pull(&self, p: &Platform) -> Vec<Target> {
        let mut back = Vec::new();
        let (mut all, mut pauses) = (true, PAUSES);
        for folder in &self.sheet.folders {
            let mut gone: Vec<&File> = folder.files.iter().filter(|f| p.fs.missing(&f.path)).collect();
            if !gone.iter().any(|f| f.yours) {
                continue;
            }
            // Lo suyo, lo último: si se va la luz, mientras falte se sigue la próxima vez.
            gone.sort_by_key(|f| f.yours);
            for f in gone {
                let mut done = self.put_back(p, f);
                while !done && pauses > 0 {
                    pauses -= 1;
                    std::thread::sleep(PAUSE);
                    done = self.put_back(p, f);
                }
                all &= done;
            }
            back.push(folder.target.clone());
        }
        for k in &self.sheet.keys {
            let Target::RegKey { hive, path } = &k.target else { continue };
            let now = if p.reg.key_exists(*hive, path) { quarantine::export_key(p, *hive, path).ok() } else { None };
            if lost(path, now.as_ref(), &k.tree) {
                all &= quarantine::import_key(p, *hive, path, &k.tree).is_ok();
                back.push(k.target.clone());
            }
        }
        // Si algo no ha podido volver, se intenta otra vez al abrir Raíz.
        if all {
            self.remove(p);
        }
        back
    }

    fn put_back(&self, p: &Platform, f: &File) -> bool {
        let from = winpath::join(&self.dir, &f.stored);
        if !p.fs.exists(&from) {
            return true;
        }
        let Some(parent) = winpath::parent(&f.path) else { return false };
        // El enlace conserva sus permisos; una copia toma los de su sitio.
        p.fs.create_dir_all(&parent).is_ok() && ((!f.copied && p.fs.rename(&from, &f.path).is_ok()) || quarantine::copy_missing(p, &from, &f.path).is_ok())
    }

    /// ¿Tiene algo de lo que se quita o de lo que hay dentro?
    pub(crate) fn holds(&self, t: &Target) -> bool {
        self.sheet.folders.iter().map(|f| &f.target).chain(self.sheet.keys.iter().map(|k| &k.target)).any(|x| x == t || crate::scan::covers(x, t) || crate::scan::covers(t, x))
    }

    /// Quita la red sin devolver nada. El apunte, lo primero: sin él ya no se devuelve.
    pub(crate) fn remove(&self, p: &Platform) {
        let _ = p.fs.remove_file(&winpath::join(&self.dir, SHEET));
        let _ = p.fs.remove_dir_all(&self.dir);
    }
}

/// ¿Falta en `now` algo del usuario que había en `then`?
fn lost(path: &str, now: Option<&RegTree>, then: &RegTree) -> bool {
    let gone = |name: &str| !now.is_some_and(|n| n.values.iter().any(|v| v.name.eq_ignore_ascii_case(name)));
    let below = |name: &str| now.and_then(|n| n.subkeys.iter().find(|(x, _)| x.eq_ignore_ascii_case(name))).map(|(_, t)| t);
    (personal::of_key(path, &then.values).is_some() && (now.is_none() || then.values.iter().any(|v| gone(&v.name))))
        || then.subkeys.iter().any(|(name, sub)| lost(&format!(r"{path}\{name}"), below(name), sub))
}

/// Recoge las redes de un Raíz que se cerró a la mitad: lo que falte vuelve a su sitio.
pub(crate) fn recover(p: &Platform) {
    let nets: Vec<_> = base(p).map(|d| p.fs.list_dir(&d)).unwrap_or_default().into_iter().filter(|e| e.is_dir && !e.is_link && p.fs.is_trusted(&e.path)).collect();
    if nets.is_empty() {
        return;
    }
    // La de otro Raíz que sigue abierto está en uso.
    let me = std::process::id();
    let open: Vec<u32> = p.sys.processes().into_iter().filter(|x| x.pid != me && x.name.to_lowercase().starts_with("raiz")).map(|x| x.pid).collect();
    for e in nets {
        let owner = e.name.rsplit('-').next().and_then(|n| n.parse::<u32>().ok());
        if owner.is_some_and(|pid| open.contains(&pid)) {
            continue;
        }
        let sheet = p.fs.read_file(&winpath::join(&e.path, SHEET), 256 << 20).and_then(|d| serde_json::from_slice(&d).ok());
        let net = Net { dir: e.path, sheet: Sheet::default() };
        match sheet {
            Some(sheet) => _ = Net { sheet, ..net }.pull(p),
            // Sin apunte no se llegó a abrir ningún desinstalador.
            None => net.remove(p),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::SystemTime;

    use super::*;
    use crate::engine::Engine;
    use crate::mem::{Job, MemFs, MemRegistry, NullSystem};
    use crate::model::*;
    use crate::platform::{FileSystem, KnownDirs, RegValue, Registry};

    const HOME: &str = r"C:\Program Files\Notepad++";
    const DATA: &str = r"C:\Users\Ana\AppData\Roaming\Notepad++";
    const NOTE: &str = r"C:\Users\Ana\AppData\Roaming\Notepad++\backup\new 1@2026-12-26_101010";
    const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Notepad++";

    struct Pc {
        fs: Arc<MemFs>,
        reg: Arc<MemRegistry>,
    }

    /// Notepad++ con una nota sin guardar, sus ajustes y una caché.
    fn pc() -> Pc {
        let (fs, now) = (Arc::new(MemFs::new()), SystemTime::now());
        for (path, data) in [
            (format!(r"{HOME}\notepad++.exe"), "programa"),
            (format!(r"{HOME}\uninstall.exe"), "adiós"),
            (NOTE.into(), "la lista de la compra"),
            (format!(r"{DATA}\session.xml"), "<nota/>"),
            (format!(r"{DATA}\config.xml"), "<ajustes/>"),
            (format!(r"{DATA}\cache\trozo.bin"), "caché"),
        ] {
            fs.add_file_bytes(&path, data.as_bytes().to_vec(), now);
        }
        let reg = Arc::new(MemRegistry::new());
        for (name, data) in [("DisplayName", "Notepad++ (64-bit x64)"), ("Publisher", "Notepad++ Team"), ("InstallLocation", HOME), ("UninstallString", r"C:\Program Files\Notepad++\uninstall.exe"), ("QuietUninstallString", r#""C:\Program Files\Notepad++\uninstall.exe" /S"#)] {
            reg.set_value(Hive::LocalMachine, KEY, &RegValue::sz(name, data)).unwrap();
        }
        Pc { fs, reg }
    }

    impl Pc {
        /// Raíz en este equipo, con lo que hace el desinstalador.
        fn raiz(&self, job: impl Fn(&MemFs, &MemRegistry) + Send + Sync + 'static) -> Engine {
            let dirs = KnownDirs::standard("Ana");
            let (fs, reg) = (self.fs.clone(), self.reg.clone());
            let sys = NullSystem { job: Job(Some(Box::new(move || job(&fs, &reg)))), ..Default::default() };
            Engine::new(Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys: Arc::new(sys), env: Arc::new(dirs.env_map()), dirs, demo: false })
        }

        fn text(&self, path: &str) -> Option<String> {
            self.fs.read_file(path, 999).map(|d| String::from_utf8(d).unwrap())
        }
    }

    /// Lo que hace de verdad el de Notepad++ cuando no puede preguntar.
    fn takes_all(fs: &MemFs, reg: &MemRegistry) {
        fs.remove_dir_all(HOME).unwrap();
        fs.remove_dir_all(DATA).unwrap();
        reg.delete_key_tree(Hive::LocalMachine, KEY).unwrap();
    }

    fn nets(e: &Engine) -> usize {
        e.p.fs.list_dir(&base(&e.p).unwrap()).len()
    }

    /// Lo quita y mira lo que queda.
    fn quit(e: &Engine, silent: bool) -> ScanReport {
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, silent, false, &AtomicBool::new(false)).unwrap();
        e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {})
    }

    #[test]
    fn las_notas_que_borra_el_desinstalador_vuelven() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        let r = quit(&e, true);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
        assert_eq!(pc.text(&format!(r"{DATA}\session.xml")).as_deref(), Some("<nota/>"), "sin ella, Notepad++ no enseñaría la nota");
        assert!(!pc.fs.exists(&format!(r"{DATA}\cache")) && !pc.fs.exists(HOME), "ni la caché ni el programa son del usuario");
        let it = r.items.iter().find(|i| i.location() == DATA).unwrap();
        assert_eq!((it.personal, it.selected, &it.evidence[0]), (Some(Personal::Documents), false, &Evidence::PutBack));
        assert_eq!(nets(&e), 0, "la red se quita");
    }

    /// Con sus ventanas, el desinstalador pregunta: manda lo que se le conteste.
    #[test]
    fn si_pregunta_el_no_se_mete_nadie() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        quit(&e, false);
        assert!(!pc.fs.exists(DATA));
    }

    #[test]
    fn lo_que_no_es_del_usuario_se_va() {
        let pc = pc();
        let e = pc.raiz(|fs, reg| {
            fs.remove_dir_all(HOME).unwrap();
            fs.remove_file(&format!(r"{DATA}\config.xml")).unwrap();
            fs.write_file(NOTE, b"otra cosa").unwrap();
            reg.delete_key_tree(Hive::LocalMachine, KEY).unwrap();
        });
        let r = quit(&e, true);
        assert!(!pc.fs.exists(&format!(r"{DATA}\config.xml")), "la nota sigue en su sitio: no hay nada que devolver");
        assert_eq!(pc.text(NOTE).as_deref(), Some("otra cosa"), "lo que está no se toca");
        assert!(r.items.iter().all(|i| !i.evidence.contains(&Evidence::PutBack)));
        assert_eq!(nets(&e), 0);
    }

    /// Los servidores apuntados en el registro son del usuario igual que un archivo.
    #[test]
    fn las_claves_tambien_vuelven() {
        let site = r"Software\Martin Prikryl\WinSCP 2\Sessions\casa";
        let app = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\winscp3_is1";
        let pc = pc();
        for (name, data) in [("DisplayName", "WinSCP 6.3.5"), ("Publisher", "Martin Prikryl"), ("InstallLocation", r"C:\Program Files (x86)\WinSCP"), ("UninstallString", r#""C:\Program Files (x86)\WinSCP\unins000.exe""#)] {
            pc.reg.set_value(Hive::LocalMachine, app, &RegValue::sz(name, data)).unwrap();
        }
        pc.fs.add_file(r"C:\Program Files (x86)\WinSCP\unins000.exe", 1, SystemTime::now());
        pc.reg.set_value(Hive::CurrentUser, site, &RegValue::sz("HostName", "example.com")).unwrap();
        pc.reg.set_value(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt", &RegValue::dword("DDExtEnabled", 1)).unwrap();
        let run = |job: fn(&MemRegistry)| {
            let e = pc.raiz(move |_, reg| job(reg));
            let prog = e.programs().into_iter().find(|p| p.name.starts_with("WinSCP")).unwrap();
            e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap();
            assert_eq!(nets(&e), 0);
        };
        run(|reg| reg.delete_key_tree(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt").unwrap());
        assert!(!pc.reg.key_exists(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt"), "eso es del programa");
        run(|reg| reg.delete_key_tree(Hive::CurrentUser, r"Software\Martin Prikryl").unwrap());
        assert_eq!(pc.reg.string(Hive::CurrentUser, site, "HostName").as_deref(), Some("example.com"));
    }

    /// Se cierra Raíz de golpe (o se va la luz) con el desinstalador a medias.
    #[test]
    fn lo_que_se_quedo_a_medias_vuelve_al_abrir() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        // Se deja de esperar: el desinstalador sigue a lo suyo.
        assert_eq!(e.run_uninstaller(&prog, true, false, &AtomicBool::new(true)).unwrap(), UninstallOutcome::Cancelled);
        assert!(!pc.fs.exists(NOTE) && nets(&e) == 1);
        // Otro Raíz abierto a la vez no la toca: puede que haga falta todavía.
        let mine = e.p.fs.list_dir(&base(&e.p).unwrap())[0].path.clone();
        let theirs = format!("{}-1000", mine.rsplit_once('-').unwrap().0);
        pc.fs.rename(&mine, &theirs).unwrap();
        let mut p = e.p.clone();
        p.sys = Arc::new(NullSystem { running: vec![r"C:\Program Files\Raiz\raiz.exe".into()], ..Default::default() });
        recover(&p);
        assert!(!pc.fs.exists(NOTE));
        // Se cerró: su red se recoge, y la que se quedó sin apuntar se tira.
        pc.fs.create_dir_all(r"C:\ProgramData\Raiz\red\20261226-101010-000-7").unwrap();
        recover(&e.p);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
        assert_eq!(nets(&e), 0);
    }

    /// Lo que el usuario quita después a propósito no resucita.
    #[test]
    fn lo_quitado_a_proposito_no_vuelve() {
        let pc = pc();
        let e = pc.raiz(|_, _| {});
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, true, false, &AtomicBool::new(true)).unwrap();
        let mut r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
        r.items.retain(|i| i.location() == DATA);
        r.items[0].selected = true;
        e.execute(&prog, &r, &crate::engine::ExecuteOptions { permanent: true, forced: true }).unwrap();
        assert_eq!(nets(&e), 0);
        recover(&e.p);
        assert!(!pc.fs.exists(NOTE));
    }

    /// Los datos que están en otra unidad se copian: allí no hay enlaces.
    #[test]
    fn en_otra_unidad_se_copia() {
        let pc = pc();
        let mut e = pc.raiz(|fs, _| fs.remove_dir_all(r"D:\Datos\Notepad++").unwrap());
        e.p.dirs.app_data = r"D:\Datos".into();
        let note = r"D:\Datos\Notepad++\backup\new 2@2026-12-26_111111";
        pc.fs.add_file_bytes(note, b"en otro disco".to_vec(), SystemTime::now());
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap();
        assert_eq!(pc.text(note).as_deref(), Some("en otro disco"));
    }

    /// Si la carpeta de datos tiene dentro la del programa, vuelven las partidas y no el programa.
    #[test]
    fn de_la_carpeta_del_programa_solo_vuelve_lo_tuyo() {
        let home = r"C:\Users\Ana\AppData\Local\osu!";
        let pc = pc();
        for f in ["osu!.exe", "osu!.db", "scores.db", r"Skins\Mía\cursor.png"] {
            pc.fs.add_file(&format!(r"{home}\{f}"), 9, SystemTime::now());
        }
        for (name, data) in [("DisplayName", "osu!"), ("Publisher", "ppy Pty Ltd"), ("InstallLocation", home), ("QuietUninstallString", r#""C:\Users\Ana\AppData\Local\osu!\osu!.exe" -uninstall -quiet"#), ("UninstallString", r#""C:\Users\Ana\AppData\Local\osu!\osu!.exe" -uninstall"#)] {
            pc.reg.set_value(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\osu", &RegValue::sz(name, data)).unwrap();
        }
        let e = pc.raiz(move |fs, _| fs.remove_dir_all(home).unwrap());
        let prog = e.programs().into_iter().find(|p| p.name == "osu!").unwrap();
        e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap();
        assert!(pc.fs.exists(&format!(r"{home}\scores.db")) && !pc.fs.exists(&format!(r"{home}\osu!.exe")) && !pc.fs.exists(&format!(r"{home}\osu!.db")));
    }

    /// Si no se pueden poner a salvo, el desinstalador ni se abre.
    #[test]
    fn sin_red_no_se_empieza() {
        let pc = pc();
        let mut e = pc.raiz(|_, _| panic!("se ha abierto"));
        e.p.dirs.app_data = r"D:\Datos".into();
        pc.fs.add_file(r"D:\Datos\Notepad++\backup\new 2@2026-12-26_111111", MAX_COPY + 1, SystemTime::now());
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let why = e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(why.downcast_ref::<Unsafe>().map(|u| u.0), Some(Personal::Documents));
        assert_eq!(nets(&e), 0);
        let english = crate::text::reason(crate::text::Lang::En, &why.to_string());
        assert!(english.starts_with("it could take"), "{english}");
    }
}
