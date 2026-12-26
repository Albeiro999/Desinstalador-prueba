//! Fallos provocados: la operación número N que cambia algo falla, sola o como un corte de luz
//! (todo lo de después también falla y luego se abre Raíz otra vez con el mismo disco). Se
//! recorren todas las N y se comprueba que nada de lo elegido se pierde y que lo demás no cambia.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use super::*;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::platform::{FileSystem, FsEntry, KnownDirs, Registry, System};

/// Qué operación falla y cómo.
#[derive(Default)]
struct Fault {
    count: AtomicUsize,
    /// 0: ninguna.
    at: AtomicUsize,
    cut: AtomicBool,
    dead: AtomicBool,
    /// Nada se puede mover (otra unidad, algo en uso): se va por el camino de copiar.
    no_rename: AtomicBool,
    /// Disco lleno: se puede mover, pero no escribir nada nuevo.
    full: AtomicBool,
    /// Escritos sin asegurarlos en el disco: tras un corte de luz aparecen vacíos.
    unsynced: Mutex<Vec<String>>,
}

enum Hit {
    No,
    /// Es la que falla: puede dejar el trabajo a medias.
    Now,
    Dead,
}

impl Fault {
    fn hit(&self) -> Hit {
        if self.dead.load(Ordering::SeqCst) {
            return Hit::Dead;
        }
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        if n != self.at.load(Ordering::SeqCst) {
            return Hit::No;
        }
        if self.cut.load(Ordering::SeqCst) {
            self.dead.store(true, Ordering::SeqCst);
        }
        Hit::Now
    }

    fn op(&self) -> io::Result<()> {
        match self.hit() {
            Hit::No => Ok(()),
            _ => Err(boom()),
        }
    }
}

fn boom() -> io::Error {
    io::Error::other("fallo provocado")
}

struct Reg {
    r: Arc<MemRegistry>,
    f: Arc<Fault>,
}

impl Registry for Reg {
    fn subkeys(&self, h: Hive, p: &str) -> Vec<String> {
        self.r.subkeys(h, p)
    }
    fn values(&self, h: Hive, p: &str) -> Vec<RegValue> {
        self.r.values(h, p)
    }
    fn key_exists(&self, h: Hive, p: &str) -> bool {
        self.r.key_exists(h, p)
    }
    fn create_key(&self, h: Hive, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.r.create_key(h, p)
    }
    fn set_value(&self, h: Hive, p: &str, v: &RegValue) -> io::Result<()> {
        self.f.op()?;
        self.r.set_value(h, p, v)
    }
    fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> {
        self.f.op()?;
        self.r.delete_value(h, p, n)
    }
    fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => self.r.delete_key_tree(h, p),
            Hit::Now => {
                // A medias: la primera subclave ya se había ido.
                if let Some(s) = self.r.subkeys(h, p).first() {
                    let _ = self.r.delete_key_tree(h, &format!(r"{p}\{s}"));
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
}

struct Fs {
    fs: Arc<MemFs>,
    f: Arc<Fault>,
}

impl FileSystem for Fs {
    fn stat(&self, p: &str) -> Option<FsEntry> {
        self.fs.stat(p)
    }
    fn list_dir(&self, p: &str) -> Vec<FsEntry> {
        self.fs.list_dir(p)
    }
    fn read_file(&self, p: &str, n: usize) -> Option<Vec<u8>> {
        self.fs.read_file(p, n)
    }
    fn create_dir_all(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.create_dir_all(p)
    }
    fn create_dir(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.create_dir(p)
    }
    fn write_file(&self, p: &str, d: &[u8]) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => {
                self.f.unsynced.lock().unwrap().push(p.to_string());
                self.fs.write_file(p, d)
            }
            Hit::Now => {
                let _ = self.fs.write_file(p, &d[..d.len() / 2]);
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn write_atomic(&self, p: &str, d: &[u8]) -> io::Result<()> {
        self.f.op()?;
        if self.f.full.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.f.unsynced.lock().unwrap().retain(|x| x != p);
        self.fs.write_file(p, d)
    }
    fn rename(&self, a: &str, b: &str) -> io::Result<()> {
        self.f.op()?;
        // Dentro de la misma carpeta siempre se puede.
        if self.f.no_rename.load(Ordering::SeqCst) && winpath::parent(a) != winpath::parent(b) {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        self.fs.rename(a, b)
    }
    fn copy_file(&self, a: &str, b: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => self.fs.copy_file(a, b),
            Hit::Now => {
                // Se va la luz o se llena el disco a media copia: queda un trozo.
                if self.fs.stat(b).is_none() {
                    let data = self.fs.read_file(a, usize::MAX).unwrap_or_default();
                    let _ = self.fs.write_file(b, &data[..data.len() / 2]);
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn link_file(&self, a: &str, b: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.link_file(a, b)
    }
    fn remove_file(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.remove_file(p)
    }
    fn remove_dir(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.remove_dir(p)
    }
    fn remove_dir_all(&self, p: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => self.fs.remove_dir_all(p),
            Hit::Now => {
                // A medias: lo primero de dentro ya se había borrado.
                if let Some(e) = self.fs.list_dir(p).first() {
                    let _ = if e.is_dir { self.fs.remove_dir_all(&e.path) } else { self.fs.remove_file(&e.path) };
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn delete_on_reboot(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.delete_on_reboot(p)
    }
}

/// Servicios y tareas que de verdad desaparecen y vuelven.
struct Sys {
    inner: NullSystem,
    reg: Arc<dyn Registry>,
    fs: Arc<dyn FileSystem>,
    f: Arc<Fault>,
    tasks: String,
}

impl System for Sys {
    fn processes(&self) -> Vec<ProcessInfo> {
        Vec::new()
    }
    fn kill_process(&self, _: u32) -> io::Result<()> {
        Ok(())
    }
    fn run_and_wait(&self, _: &str, _: &str, _: &crate::wait::WaitCtx) -> io::Result<Option<i32>> {
        Ok(Some(0))
    }
    fn open_url(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn stop_and_delete_service(&self, name: &str) -> io::Result<()> {
        self.reg.delete_key_tree(Hive::LocalMachine, &service_key(name))
    }
    fn delete_task(&self, name: &str) -> io::Result<()> {
        self.fs.remove_file(&format!("{}{name}", self.tasks))
    }
    fn create_task_from_xml(&self, name: &str, xml: &str) -> io::Result<()> {
        self.f.op()?;
        let data = self.inner_read(xml)?;
        self.fs.write_atomic(&format!("{}{name}", self.tasks), &data)
    }
    fn create_restore_point(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn store_apps(&self) -> Vec<crate::model::StoreApp> {
        Vec::new()
    }
    fn remove_store_app(&self, _: &str, _: bool) -> io::Result<()> {
        Ok(())
    }
    fn short_path(&self, _: &str) -> Option<String> {
        None
    }
    fn file_icon(&self, _: &str, _: u32) -> Option<crate::model::IconImage> {
        None
    }
    fn pick_window_process(&self, _: Duration, _: &AtomicBool) -> Option<ProcessInfo> {
        None
    }
    fn notify_changes(&self) {}
    fn is_elevated(&self) -> bool {
        self.inner.is_elevated()
    }
    fn user_language(&self) -> String {
        self.inner.user_language()
    }
}

impl Sys {
    fn inner_read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.fs.read_file(path, usize::MAX).filter(|d| !d.is_empty()).ok_or_else(boom)
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

struct World {
    p: Platform,
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
    f: Arc<Fault>,
    items: Vec<Leftover>,
}

fn item(kind: LeftoverKind, target: Target) -> Leftover {
    Leftover { id: 0, kind, target, confidence: Confidence::High, evidence: vec![Evidence::UninstallEntry], size: 0, user_data: false, personal: None, owner: None, selected: true }
}

fn world(no_rename: bool) -> World {
    let reg = Arc::new(MemRegistry::new());
    let fs = Arc::new(MemFs::new());
    let f = Arc::new(Fault::default());
    f.no_rename.store(no_rename, Ordering::SeqCst);
    let dirs = KnownDirs::standard("Ana");
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    for d in [&dirs.windows, &dirs.system32, &dirs.program_files, &dirs.program_data, &dirs.app_data, &dirs.local_app_data] {
        fs.add_dir(d, then);
    }
    let foo = winpath::join(&dirs.app_data, "Foo");
    fs.add_file_bytes(&format!(r"{foo}\a.dat"), b"ajustes del usuario".to_vec(), then);
    fs.add_file_bytes(&format!(r"{foo}\sub\b.dat"), b"partida guardada".to_vec(), then);
    fs.add_file_bytes(&format!(r"{foo}\sub\c.dat"), b"otra cosa mas".to_vec(), then);
    let single = winpath::join(&dirs.program_data, "Foo.cfg");
    fs.add_file_bytes(&single, b"config compartida".to_vec(), then);
    let empty = winpath::join(&dirs.local_app_data, "FooVendor");
    fs.add_dir(&empty, then);
    fs.add_file_bytes(&winpath::join(&dirs.app_data, r"Otro\no.dat"), b"de otro programa".to_vec(), then);
    let tasks = format!(r"{}\Tasks", dirs.system32);
    let xml = "<Task><Actions><Exec><Command>C:\\Foo\\a.exe</Command></Exec></Actions></Task>";
    fs.add_file_bytes(&format!(r"{tasks}\FooTask"), xml.as_bytes().to_vec(), then);

    use Hive::{CurrentUser as Cu, LocalMachine as Lm};
    reg.put(Cu, r"Software\Foo", RegValue::sz("Theme", "dark"));
    reg.put(Cu, r"Software\Foo", RegValue::binary("", &[0, 1, 2]));
    reg.put(Cu, r"Software\Foo\Deep\Er", RegValue::multi_sz("m", &["a", "b"]));
    reg.put(Cu, r"Software\Foo\Deep", RegValue::qword("q", 7));
    reg.key(Cu, r"Software\Foo\Empty");
    reg.key(Cu, r"Software\FooVendor");
    reg.put(Cu, RUN, RegValue::sz("Foo", r"C:\Foo\a.exe"));
    reg.put(Cu, RUN, RegValue::sz("Otro", r"C:\Otro\o.exe"));
    reg.put(Lm, ENV, RegValue::expand_sz("Path", r"%SystemRoot%;C:\Foo\bin;C:\Bar;C:\Foo\bin\;"));
    reg.put(Lm, &service_key("FooSvc"), RegValue::expand_sz("ImagePath", r"C:\Program Files\Foo\svc.exe"));
    reg.put(Lm, &format!(r"{}\Parameters", service_key("FooSvc")), RegValue::dword("x", 3));

    let dynreg: Arc<dyn Registry> = Arc::new(Reg { r: reg.clone(), f: f.clone() });
    let dynfs: Arc<dyn FileSystem> = Arc::new(Fs { fs: fs.clone(), f: f.clone() });
    let p = Platform {
        sys: Arc::new(Sys { inner: NullSystem::default(), reg: dynreg.clone(), fs: dynfs.clone(), f: f.clone(), tasks }),
        reg: dynreg,
        fs: dynfs,
        env: Arc::new(dirs.env_map()),
        dirs,
        demo: false,
    };
    let items = vec![
        item(LeftoverKind::Service, Target::Service { name: "FooSvc".into() }),
        item(LeftoverKind::ScheduledTask, Target::Task { name: r"\FooTask".into() }),
        item(LeftoverKind::Startup, Target::RegValue { hive: Cu, path: RUN.into(), name: "Foo".into() }),
        item(LeftoverKind::PathEntry, Target::PathEntry { hive: Lm, path: ENV.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() }),
        item(LeftoverKind::RegistryKey, Target::RegKey { hive: Cu, path: r"Software\Foo".into() }),
        item(LeftoverKind::Folder, Target::Path { path: foo, is_dir: true }),
        item(LeftoverKind::File, Target::Path { path: single, is_dir: false }),
        item(LeftoverKind::Folder, Target::DirIfEmpty { path: empty }),
        item(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Cu, path: r"Software\FooVendor".into() }),
    ];
    World { p, reg, fs, f, items }
}

/// Todo lo que hay fuera de la carpeta de Raíz: ruta → contenido (y fecha, en los archivos).
type Snapshot = BTreeMap<String, String>;

fn snapshot(w: &World) -> Snapshot {
    let mut out = Snapshot::new();
    let store = winpath::norm(&store_dir(&w.p).unwrap());
    let mut stack = vec![r"C:\".to_string()];
    let mut roots = w.fs.list_dir(r"C:\");
    if roots.is_empty() {
        roots = ["Windows", "Program Files", "ProgramData", "Users"].iter().filter_map(|d| w.fs.stat(&format!(r"C:\{d}"))).collect();
    }
    stack.clear();
    while let Some(e) = roots.pop() {
        if winpath::norm(&e.path) == store {
            continue;
        }
        if e.is_dir {
            out.insert(e.path.to_lowercase(), "carpeta".into());
            roots.extend(w.fs.list_dir(&e.path));
        } else {
            // Una tarea la vuelve a crear Windows: su archivo es nuevo.
            let date = if e.path.ends_with("FooTask") { None } else { e.modified };
            out.insert(e.path.to_lowercase(), format!("{:?} {date:?}", w.fs.read_file(&e.path, usize::MAX)));
        }
    }
    for hive in [Hive::CurrentUser, Hive::LocalMachine] {
        let mut keys: Vec<String> = w.reg.subkeys(hive, "");
        while let Some(k) = keys.pop() {
            let mut values = w.reg.values(hive, &k);
            values.sort_by(|a, b| a.name.cmp(&b.name));
            out.insert(format!("{hive:?}:{}", k.to_lowercase()), format!("{values:?}"));
            keys.extend(w.reg.subkeys(hive, &k).into_iter().map(|s| format!(r"{k}\{s}")));
        }
    }
    out
}

fn diff(a: &Snapshot, b: &Snapshot) -> Vec<String> {
    let mut d: Vec<String> = a.iter().filter(|(k, v)| b.get(*k) != Some(v)).map(|(k, _)| format!("falta o cambia {k}")).collect();
    d.extend(b.keys().filter(|k| !a.contains_key(*k)).map(|k| format!("sobra {k}")));
    d
}

/// Se abre Raíz otra vez con el mismo disco y registro.
fn reboot(w: &World) {
    let cut = w.f.dead.load(Ordering::SeqCst);
    w.f.at.store(0, Ordering::SeqCst);
    w.f.dead.store(false, Ordering::SeqCst);
    let pending: Vec<String> = std::mem::take(&mut *w.fs.pending_reboot.lock().unwrap());
    for p in pending {
        let _ = w.fs.remove_file(&p).or_else(|_| w.fs.remove_dir(&p));
    }
    let unsynced: Vec<String> = std::mem::take(&mut *w.f.unsynced.lock().unwrap());
    if cut {
        for p in unsynced {
            if w.fs.exists(&p) {
                let _ = w.fs.write_file(&p, b"");
            }
        }
    }
}

fn arm(w: &World, n: usize, cut: bool) {
    w.f.count.store(0, Ordering::SeqCst);
    w.f.at.store(n, Ordering::SeqCst);
    w.f.cut.store(cut, Ordering::SeqCst);
}

fn only_entry(w: &World) -> Option<String> {
    list(&w.p).first().map(|r| r.id.clone())
}

/// Devuelve sin fallos y comprueba que todo queda como al principio.
fn check_restores(w: &World, before: &Snapshot, what: &str, bad: &mut Vec<String>) {
    let Some(id) = only_entry(w) else {
        let d = diff(before, &snapshot(w));
        if !d.is_empty() {
            bad.push(format!("{what}: sin entrada y {d:?}"));
        }
        return;
    };
    let report = restore(&w.p, &id);
    let d = diff(before, &snapshot(w));
    if !d.is_empty() {
        bad.push(format!("{what}: al devolver {d:?} · {report:?}"));
    }
}

/// Ejecuta `run` fallando en cada operación N, de las dos maneras y con y sin poder mover.
fn every_n(prepare: impl Fn(&World), run: impl Fn(&World), check: impl Fn(&World, &Snapshot, &str, &mut Vec<String>)) {
    let mut bad = Vec::new();
    for no_rename in [false, true] {
        for cut in [false, true] {
            for n in 1.. {
                let w = world(no_rename);
                let before = snapshot(&w);
                prepare(&w);
                arm(&w, n, cut);
                run(&w);
                let reached = w.f.count.load(Ordering::SeqCst) >= n;
                reboot(&w);
                check(&w, &before, &format!("N={n} corte={cut} copiando={no_rename}"), &mut bad);
                if !reached {
                    break;
                }
                assert!(n < 500);
            }
        }
    }
    assert!(bad.is_empty(), "{} fallos:\n{}", bad.len(), bad.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

fn remove_all(w: &World) {
    let _ = execute(&w.p, "Foo", &w.items, &[], false);
}

#[test]
fn quitar_con_fallos_no_pierde_nada() {
    every_n(|_| {}, remove_all, check_restores);
}

#[test]
fn devolver_con_fallos_se_puede_repetir() {
    every_n(
        remove_all,
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        |w, before, what, bad| {
            check_restores(w, before, what, bad);
            // Y queda como devuelta, sin nada que falle para siempre.
            if let Some(r) = list(&w.p).first().filter(|r| !r.restored) {
                bad.push(format!("{what}: no consta como devuelta {:?}", r.items.iter().filter(|i| i.status != ItemStatus::Restored).collect::<Vec<_>>()));
            }
        },
    );
}

#[test]
fn devolver_a_medias_no_caduca() {
    // Se corta a media devolución y no se vuelve a pedir en meses: lo que falta sigue ahí.
    every_n(
        remove_all,
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        |w, before, what, bad| {
            let started = list(&w.p).first().is_some_and(|r| r.items.iter().any(|i| matches!(i.status, ItemStatus::Restored | ItemStatus::RestoreFailed(_))));
            if !started || diff(before, &snapshot(w)).is_empty() {
                return;
            }
            let later = Utc::now() + chrono::Duration::days(200);
            let _ = expire(&w.p, 3, later);
            let _ = expire(&w.p, 3, later + chrono::Duration::days(2));
            check_restores(w, before, what, bad);
        },
    );
}

#[test]
fn vaciar_con_fallos_no_toca_nada_de_fuera() {
    for days in [false, true] {
        every_n(
            remove_all,
            |w| {
                if days {
                    let later = Utc::now() + chrono::Duration::days(30);
                    let _ = expire(&w.p, 7, later);
                    let _ = expire(&w.p, 7, later + chrono::Duration::days(2));
                } else {
                    let _ = delete(&w.p, &only_entry(w).unwrap());
                }
            },
            |w, _, what, bad| {
                // Vaciar solo toca la carpeta de Raíz: fuera queda como justo después de quitar.
                let other = world(w.f.no_rename.load(Ordering::SeqCst));
                remove_all(&other);
                let d = diff(&snapshot(&other), &snapshot(w));
                if !d.is_empty() {
                    bad.push(format!("{what}: {d:?}"));
                }
            },
        );
    }
}

#[test]
fn definitivo_con_fallos_solo_toca_lo_elegido() {
    every_n(
        |_| {},
        |w| {
            let _ = execute(&w.p, "Foo", &w.items, &[], true);
        },
        |w, before, what, bad| {
            let after = snapshot(w);
            for (k, v) in before.iter().filter(|(k, _)| !k.contains("foo") && !k.ends_with("environment") && !k.ends_with(r"\run")) {
                if after.get(k) != Some(v) {
                    bad.push(format!("{what}: cambia {k}"));
                }
            }
        },
    );
}

#[test]
fn quitado_a_medias_se_devuelve_aunque_la_primera_vez_falle() {
    // Un archivo en uso deja la carpeta a medias, y al devolver falla además otra operación.
    let lock = |w: &World| w.fs.locked.lock().unwrap().push(winpath::join(&w.p.dirs.app_data, r"Foo\sub\c.dat"));
    let mut bad = Vec::new();
    for n in 1.. {
        let w = world(true);
        let before = snapshot(&w);
        lock(&w);
        remove_all(&w);
        let id = only_entry(&w).unwrap();
        arm(&w, n, false);
        let _ = restore(&w.p, &id);
        let reached = w.f.count.load(Ordering::SeqCst) >= n;
        reboot(&w);
        check_restores(&w, &before, &format!("N={n}"), &mut bad);
        if !reached {
            break;
        }
        assert!(n < 500);
    }
    assert!(bad.is_empty(), "{} fallos:\n{}", bad.len(), bad.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn devolver_con_el_disco_lleno_no_deja_un_fallo_para_siempre() {
    let w = world(false);
    remove_all(&w);
    let id = only_entry(&w).unwrap();
    w.f.full.store(true, Ordering::SeqCst);
    // Mueve las cosas a su sitio, pero no puede anotarlo.
    assert!(restore(&w.p, &id).is_err());
    w.f.full.store(false, Ordering::SeqCst);
    let report = restore(&w.p, &id).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
}

/// La red de `rescue`: falle lo que falle y se vaya la luz cuando se vaya, lo del usuario acaba en su sitio.
#[test]
fn la_red_aguanta_cualquier_corte() {
    let mut tried = 0;
    for (no_rename, cut) in [(false, false), (false, true), (true, false), (true, true)] {
        for n in 1.. {
            let w = world(no_rename);
            let foo = winpath::join(&w.p.dirs.app_data, "Foo");
            w.fs.add_file_bytes(&format!(r"{foo}\saves\uno.sav"), b"doscientas horas".to_vec(), SystemTime::UNIX_EPOCH);
            w.reg.put(Hive::CurrentUser, r"Software\Foo\Juego", RegValue::sz("SaveGame0_h1867918426", "nivel 12"));
            let mut items: Vec<Leftover> = w.items.iter().filter(|i| i.location() == foo || i.location() == r"HKCU\Software\Foo").cloned().collect();
            items.iter_mut().for_each(|i| i.personal = Some(Personal::SavedGames));
            assert_eq!(items.len(), 2);
            let before = snapshot(&w);
            arm(&w, n, cut);
            // Sin red no se abre el desinstalador. Con ella, se lo lleva todo.
            if let Ok(net) = crate::rescue::cast(&w.p, &items, &[], false) {
                w.fs.remove_dir_all(&foo).unwrap();
                w.reg.delete_key_tree(Hive::CurrentUser, r"Software\Foo").unwrap();
                net.expect("hay partidas").pull(&w.p);
            }
            let hit = w.f.count.load(Ordering::SeqCst) >= n;
            reboot(&w);
            crate::rescue::recover(&w.p);
            assert_eq!(diff(&before, &snapshot(&w)), Vec::<String>::new(), "operación {n}, sin mover: {no_rename}, corte: {cut}");
            assert!(w.fs.list_dir(r"C:\ProgramData\Raiz\red").is_empty(), "queda una red: operación {n}, corte: {cut}");
            if !hit {
                break;
            }
            tried += 1;
        }
    }
    assert!(tried > 60, "{tried}");
}
