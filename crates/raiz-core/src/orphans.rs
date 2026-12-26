//! Sobras de programas que ya no están.
//!
//! Hay dos clases. Las **referencias muertas** apuntan a un archivo del que Windows responde
//! que no existe. Los **fantasmas** son programas que Windows recuerda haber abierto, que no
//! salen en ninguna lista y de los que quedan carpetas o claves. La regla es la misma para
//! todo: si no se sabe, no se propone.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};

use crate::model::*;
use crate::names::{self, NameKeys, NameMatch};
use crate::platform::{FsEntry, KnownDirs, Platform, REG_EXPAND_SZ, REG_SZ, RegValue};
use crate::{cmdline, inventory, lnk, safety, scan, startup, tasks, usage, winpath};

use Hive::{CurrentUser as HKCU, LocalMachine as HKLM};

/// Días sin que cambie nada dentro para proponer la carpeta de un fantasma.
const IDLE_DAYS: i64 = 90;
/// Un programa puede estar abierto varios días: lo que escribe al cerrarse no es de otro.
const GRACE_DAYS: i64 = 7;

/// Variables que valen lo mismo para todas las cuentas del equipo.
const MACHINE_VARS: [&str; 12] = [
    "systemdrive", "systemroot", "windir", "programfiles", "programw6432", "programfiles(x86)", "commonprogramfiles", "commonprogramw6432",
    "commonprogramfiles(x86)", "programdata", "allusersprofile", "public",
];

const PROGRAM_EXTENSIONS: [&str; 5] = ["exe", "com", "bat", "cmd", "scr"];

/// Instaladores y ayudantes: no le dan nombre a ningún programa.
const HELPER_WORDS: [&str; 22] = [
    "setup", "install", "installer", "instalar", "instalador", "instalacion", "instalación", "uninstall", "uninstaller", "uninst", "desinstalar",
    "desinstalador", "update", "updater", "upgrade", "actualizador", "bootstrapper", "redist", "redistributable", "helper", "crash", "crashpad",
];

/// Busca referencias muertas y rastros de programas que ya no están. `installed`: todos los
/// programas, incluidas las apps de la Store.
pub fn find(p: &Platform, installed: &[Program], progress: &dyn Fn(ScanEvent)) -> ScanReport {
    let started = Instant::now();
    let stage = |s| progress(ScanEvent::Stage(s));
    let mut f = Finder { p, judge: Judge::new(p), progress, items: Vec::new(), memories: memories(p), vendors: HashSet::new() };
    let companies = installed.iter().map(|o| &o.publisher).chain(f.memories.iter().map(|m| &m.company)).flatten();
    f.vendors = companies.map(|c| NameKeys::new("", Some(c))).flat_map(|k| [k.vendor, k.vendor_brand]).filter(|v| !v.is_empty()).collect();
    stage(ScanStage::Shortcuts);
    f.shortcuts();
    stage(ScanStage::Registry);
    f.run_keys();
    f.app_paths();
    f.uninstall_entries(installed);
    f.path_entries();
    f.firewall();
    stage(ScanStage::Services);
    f.services();
    stage(ScanStage::Tasks);
    f.tasks();
    stage(ScanStage::Files);
    let homes = f.homes();
    // Sin todas las listas de programas delante no se puede decir que algo ya no está.
    if let Ok(all) = inventory::everything(p) {
        f.ghosts(&all, &homes);
    }
    stage(ScanStage::Finishing);
    f.name_owners(&homes);
    let snapshot = f.items.clone();
    f.items.retain(|i| !scan::is_target_protected(p, &i.target) && !snapshot.iter().any(|o| scan::covers(&o.target, &i.target)));
    scan::complete(p, &mut f.items, &|_| false, false);
    ScanReport { items: f.items, duration_ms: started.elapsed().as_millis() as u64, ..Default::default() }
}

// ================================================================== ¿Sigue ahí?

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Alive,
    /// Windows responde que no existe.
    Gone,
    /// No se puede saber: nunca se propone.
    Unknown,
}

/// De quién son las variables de un texto. `%APPDATA%` solo se puede resolver en lo que es
/// del usuario del escritorio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Me,
    Everyone,
}

/// De quién es una clave, y si la escriben programas de 32 bits: donde pone «Program Files»
/// ellos veían «Program Files (x86)».
fn place(hive: Hive, key: &str) -> (Owner, bool) {
    (if hive == HKCU { Owner::Me } else { Owner::Everyone }, key.to_lowercase().contains(r"\wow6432node\"))
}

fn within(path: &str, root: &str) -> bool {
    !root.is_empty() && winpath::is_within(path, root)
}

fn is_program(path: &str) -> bool {
    winpath::extension(path).is_some_and(|e| PROGRAM_EXTENSIONS.contains(&e.as_str()))
}

fn stem(path: &str) -> String {
    let name = winpath::file_name(path);
    name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or(name.clone(), |(s, _)| s.to_string())
}

struct Judge<'a> {
    p: &'a Platform,
    /// Unidades que están puestas.
    drives: RefCell<HashMap<String, bool>>,
    /// Lo que se ha visto que sigue ahí (rutas normalizadas) y las órdenes que lo ejecutan.
    alive: RefCell<HashSet<String>>,
    orders: RefCell<Vec<String>>,
}

impl<'a> Judge<'a> {
    fn new(p: &'a Platform) -> Self {
        Self { p, drives: RefCell::default(), alive: RefCell::default(), orders: RefCell::default() }
    }

    /// Resuelve las variables. `None` si queda alguna o si puede ser la de otra cuenta.
    fn expand(&self, text: &str, owner: Owner) -> Option<String> {
        // Entre los `%` impares y los pares están los nombres: `%TEMP%\x` → ["", "TEMP", "\x"].
        let mut names = text.split('%').skip(1).step_by(2);
        if owner == Owner::Everyone && names.any(|n| !MACHINE_VARS.contains(&n.to_lowercase().as_str())) {
            return None;
        }
        let out = self.p.expand(text);
        (out.matches('%').count() < 2).then_some(out)
    }

    fn state(&self, path: &str, wow: bool) -> State {
        let (d, path) = (&self.p.dirs, winpath::clean(path));
        let b = path.as_bytes();
        if b.len() < 4 || !b[0].is_ascii_alphabetic() || &b[1..3] != b":\\" {
            return State::Unknown;
        }
        let mut forms = vec![path.clone()];
        if wow && within(&path, &d.program_files) && !d.program_files_x86.is_empty() {
            forms.extend(path.get(d.program_files.len()..).map(|rest| format!("{}{rest}", d.program_files_x86)));
        }
        if !is_program(&path) {
            let bare = forms.clone();
            forms.extend(bare.iter().flat_map(|f| ["exe", "com", "bat", "cmd"].map(|x| format!("{f}.{x}"))));
        }
        if let Some(f) = forms.iter().find(|f| self.p.fs.exists(f)) {
            self.alive.borrow_mut().insert(winpath::norm(f));
            return State::Alive;
        }
        // De Windows, de Defender o con un nombre corto: no se juzga.
        if safety::is_protected_path(self.p, &path) || winpath::norm(&path).contains(r"\windowsapps\") || !self.ready(&path[..2]) || !forms.iter().all(|f| self.p.fs.missing(f)) {
            return State::Unknown;
        }
        State::Gone
    }

    /// ¿Está puesta la unidad (`D:`)?
    fn ready(&self, drive: &str) -> bool {
        *self.drives.borrow_mut().entry(drive.to_uppercase()).or_insert_with(|| self.p.fs.exists(&format!(r"{drive}\")))
    }

    /// El archivo que ejecuta una orden, y si sigue ahí. `None`: no se juzga.
    fn command(&self, text: &str, owner: Owner, wow: bool) -> Option<(String, State)> {
        let text = self.expand(text, owner)?;
        let text = text.trim();
        if text.trim_start_matches('"').starts_with(r"\\") {
            return None;
        }
        let is_file = |s: &str| self.p.fs.stat(s).is_some_and(|e| !e.is_dir);
        let exists = |s: &str| is_file(s) || (winpath::extension(s).is_none() && is_file(&format!("{s}.exe")));
        let (exe, args) = cmdline::split_command(text, &exists)?;
        let file = if stem(&exe).eq_ignore_ascii_case("rundll32") {
            // `rundll32 "C:\x\y.dll",Entrada`: lo que importa es la DLL.
            let a = args.trim();
            let dll = a.strip_prefix('"').map_or_else(|| a.split(',').next(), |r| r.split('"').next())?.trim();
            winpath::extension(dll).filter(|e| ["dll", "cpl", "ocx"].contains(&e.as_str()))?;
            dll.to_string()
        } else if !text.starts_with('"') && !args.is_empty() && !is_program(&exe) && !exists(&exe) {
            // Sin comillas y cortada por un espacio: no se sabe dónde acaba la ruta.
            return None;
        } else {
            exe
        };
        let file = winpath::clean(&file);
        let state = self.state(&file, wow);
        if state == State::Alive {
            self.orders.borrow_mut().push(winpath::norm_text(text));
        }
        Some((file, state))
    }

    fn on_system_drive(&self, path: &str) -> bool {
        path.get(..2).is_some_and(|d| self.p.dirs.system_drive.get(..2).is_some_and(|s| s.eq_ignore_ascii_case(d)))
    }

    /// En otra unidad puede faltar un disco que se quita y se pone: ahí decide el usuario.
    fn confidence(&self, path: &str) -> Confidence {
        if self.on_system_drive(path) { Confidence::High } else { Confidence::Medium }
    }
}

// ================================================================== Referencias muertas

struct Finder<'a> {
    p: &'a Platform,
    judge: Judge<'a>,
    progress: &'a dyn Fn(ScanEvent),
    items: Vec<Leftover>,
    memories: Vec<Memory>,
    /// Fabricantes conocidos: su carpeta (`Adobe`) no es la de un programa.
    vendors: HashSet<String>,
}

impl<'a> Finder<'a> {
    fn add(&mut self, kind: LeftoverKind, target: Target, confidence: Confidence, owner: &str, evidence: Vec<Evidence>) {
        if self.items.iter().any(|i| i.target == target) {
            return;
        }
        (self.progress)(ScanEvent::Found { kind, location: &target.location() });
        let owner = Some(owner.trim().to_string()).filter(|o| !o.is_empty());
        self.items.push(Leftover { id: 0, kind, target, confidence, evidence, size: 0, user_data: false, personal: None, selected: false, owner });
    }

    fn dead(&mut self, kind: LeftoverKind, target: Target, confidence: Confidence, owner: &str, path: String) {
        self.add(kind, target, confidence, owner, vec![Evidence::MissingTarget { path }]);
    }

    fn shortcuts(&mut self) {
        let (p, d) = (self.p, &self.p.dirs);
        for (root, levels, owner) in [(&d.start_menu, 4, Owner::Me), (&d.common_start_menu, 4, Owner::Everyone), (&d.desktop, 0, Owner::Me), (&d.public_desktop, 0, Owner::Everyone)] {
            let mut stack = if root.is_empty() { Vec::new() } else { vec![(root.clone(), 0)] };
            while let Some((dir, level)) = stack.pop() {
                let entries: Vec<FsEntry> = p.fs.list_dir(&dir).into_iter().filter(|e| !scan::ignorable(&e.name)).collect();
                // `Startup`, `Accessories`... son de Windows: no son la carpeta de un programa.
                let own_folder = level > 0 && !safety::is_protected_path(p, &dir);
                let mut dead: Vec<(&FsEntry, String)> = Vec::new();
                for e in entries.iter().filter(|e| !e.is_link) {
                    if e.is_dir && level < levels {
                        stack.push((e.path.clone(), level + 1));
                    } else if !e.is_dir && winpath::extension(&e.name).as_deref() == Some("lnk") {
                        dead.extend(self.dead_shortcut(e, owner).map(|t| (e, t)));
                    }
                }
                // «Léeme» o «Ayuda» se van con su programa; solos no se juzgan.
                let homes: Vec<String> = dead.iter().filter(|(_, t)| is_program(t)).filter_map(|(_, t)| winpath::parent(t)).collect();
                dead.retain(|(_, t)| is_program(t) || (own_folder && homes.iter().any(|h| winpath::is_within(t, h))));
                let all = own_folder && !dead.is_empty() && dead.len() == entries.len();
                let mut least = Confidence::High;
                let dead: Vec<(String, String)> = dead.into_iter().map(|(e, t)| (e.path.clone(), t)).collect();
                for (path, target) in dead {
                    let name = if own_folder { winpath::file_name(&dir) } else { stem(&path) };
                    let confidence = self.judge.confidence(&target);
                    least = least.min(confidence);
                    self.dead(LeftoverKind::Shortcut, Target::Path { path, is_dir: false }, confidence, &name, target);
                }
                if all {
                    self.add(LeftoverKind::Folder, Target::DirIfEmpty { path: dir.clone() }, least, &winpath::file_name(&dir), vec![Evidence::EmptyAfterCleanup]);
                }
            }
        }
    }

    /// Destino de un acceso directo que ya no lleva a ninguna parte.
    fn dead_shortcut(&self, e: &FsEntry, owner: Owner) -> Option<String> {
        let link = lnk::read(self.p, &e.path)?;
        let mut target: Option<String> = None;
        for t in [&link.target, &link.env_target].into_iter().flatten() {
            let t = winpath::clean(&self.judge.expand(t, owner)?);
            if self.judge.state(&t, false) != State::Gone {
                return None;
            }
            target.get_or_insert(t);
        }
        let target = target?;
        // Los de Windows Installer se reparan solos. Si no se entiende el nombre, no se juzga.
        if link.advertised || link.raw_target.is_some() {
            return None;
        }
        // OneDrive copia accesos directos entre equipos: el programa puede estar en el otro.
        let here = match &link.machine {
            Some(m) => self.p.sys.computer_name().is_some_and(|c| c.chars().take(15).collect::<String>().eq_ignore_ascii_case(m)),
            None => !self.in_onedrive(&e.path),
        };
        // En otra unidad, el disco que hay puesto tiene que ser el mismo de entonces.
        let same_disk = self.judge.on_system_drive(&target) || (link.volume_serial.is_some() && link.volume_serial == self.p.sys.volume_serial(&target[..2]));
        // Windows sigue la pista de los programas que se mueven de carpeta.
        (here && same_disk && self.p.sys.resolve_shortcut(&e.path).is_none()).then_some(target)
    }

    fn in_onedrive(&self, path: &str) -> bool {
        let n = winpath::norm(path);
        n.split('\\').any(|s| s == "onedrive" || s.starts_with("onedrive - "))
            || ["onedrive", "onedriveconsumer", "onedrivecommercial"].iter().filter_map(|v| self.p.env.get(*v)).any(|o| within(path, o))
    }

    fn run_keys(&mut self) {
        for (hive, key, _) in startup::RUN_KEYS {
            let (owner, wow) = place(hive, key);
            for v in self.p.reg.values(hive, key) {
                if !matches!(v.kind, REG_SZ | REG_EXPAND_SZ) || v.name.trim().is_empty() {
                    continue;
                }
                if let Some((exe, State::Gone)) = v.as_string().and_then(|s| self.judge.command(&s, owner, wow)) {
                    let target = Target::RegValue { hive, path: key.into(), name: v.name.clone() };
                    self.dead(LeftoverKind::Startup, target, self.judge.confidence(&exe), &v.name, exe);
                }
            }
        }
    }

    fn app_paths(&mut self) {
        // Windows enseña lo mismo en la rama de 32 bits.
        let mut seen: HashSet<(Hive, String)> = HashSet::new();
        for (hive, base) in scan::APP_PATHS {
            let (owner, wow) = place(*hive, base);
            for sub in self.p.reg.subkeys(*hive, base) {
                let path = format!(r"{base}\{sub}");
                let Some(value) = self.p.reg.string(*hive, &path, "").filter(|v| !v.trim().is_empty()) else { continue };
                if !seen.insert((*hive, format!("{sub}|{value}").to_lowercase())) {
                    continue;
                }
                if let Some((exe, State::Gone)) = self.judge.command(&quoted(&value), owner, wow) {
                    self.dead(LeftoverKind::RegistryKey, Target::RegKey { hive: *hive, path }, self.judge.confidence(&exe), &stem(&sub), exe);
                }
            }
        }
    }

    fn uninstall_entries(&mut self, installed: &[Program]) {
        for prog in installed {
            let Some(k) = &prog.registry_key else { continue };
            if prog.is_runtime || prog.msi_product_code.is_some() || prog.installer == InstallerKind::Msi {
                continue;
            }
            let values = self.p.reg.values(k.hive, &k.path);
            let get = |n: &str| values.iter().find(|v| v.name.eq_ignore_ascii_case(n)).and_then(RegValue::as_string).filter(|s| !s.trim().is_empty());
            if get("BundleCachePath").is_some() || get("BundleProviderKey").is_some() || get("SystemComponent").as_deref() == Some("1") {
                continue;
            }
            let (owner, wow) = place(k.hive, &k.path);
            let Some(order) = get("UninstallString").or_else(|| get("QuietUninstallString")) else { continue };
            let Some((exe, State::Gone)) = self.judge.command(&order, owner, wow) else { continue };
            let gone = |path: &str| self.judge.expand(path, owner).is_some_and(|s| self.judge.state(&s, wow) == State::Gone);
            let (home, icon) = (winpath::parent(&exe), get("DisplayIcon").map(|i| scan::strip_icon_index(&i)));
            // Hacen falta dos pruebas que no sean la misma: el desinstalador, y su carpeta o su icono.
            let sure = match (get("InstallLocation"), &icon) {
                (Some(dir), _) if gone(&dir) => true,
                (None, Some(i)) if gone(i) && winpath::parent(i).map(|d| winpath::norm(&d)) != home.as_ref().map(|d| winpath::norm(d)) => true,
                (None, i) if i.as_ref().is_none_or(|i| gone(i)) && home.as_ref().is_some_and(|d| gone(d)) => false,
                _ => continue,
            };
            let confidence = if sure { self.judge.confidence(&exe) } else { Confidence::Medium };
            self.dead(LeftoverKind::UninstallEntry, Target::RegKey { hive: k.hive, path: k.path.clone() }, confidence, &prog.name, exe);
        }
    }

    /// Solo lo que estaba donde se instalan los programas: `%USERPROFILE%\go\bin` o `.dotnet\tools`
    /// están en el PATH antes de existir.
    fn path_entries(&mut self) {
        let d = &self.p.dirs;
        let roots = [d.program_files.clone(), d.program_files_x86.clone(), d.program_data.clone(), winpath::join(&d.local_app_data, "Programs")];
        for (hive, key) in scan::ENV_KEYS {
            let (owner, _) = place(*hive, key);
            for entry in self.p.reg.string(*hive, key, "Path").unwrap_or_default().split(';').map(str::trim).filter(|e| !e.is_empty()) {
                let Some(full) = self.judge.expand(entry, owner).map(|e| winpath::clean(&e)) else { continue };
                let Some(parent) = winpath::parent(&full) else { continue };
                // `Python312\Scripts` puede no existir aún si `Python312` sigue ahí.
                let program_gone = roots.iter().any(|r| winpath::eq(r, &parent)) || (roots.iter().any(|r| within(&parent, r)) && self.judge.state(&parent, false) == State::Gone);
                if !program_gone || self.judge.state(&full, false) != State::Gone {
                    continue;
                }
                let target = Target::PathEntry { hive: *hive, path: key.to_string(), name: "Path".into(), entry: entry.to_string() };
                self.dead(LeftoverKind::PathEntry, target, Confidence::Medium, "", full);
            }
        }
    }

    fn firewall(&mut self) {
        for v in self.p.reg.values(HKLM, scan::FIREWALL) {
            let Some((rule, app)) = v.as_string().and_then(|s| scan::firewall_rule(&s)) else { continue };
            // Las de Windows (`System`) y las que dependen de quién las mire no se juzgan.
            let Some(exe) = self.judge.expand(&app, Owner::Everyone).map(|e| winpath::clean(&e)).filter(|e| is_program(e)) else { continue };
            if self.judge.state(&exe, false) == State::Gone {
                let target = Target::RegValue { hive: HKLM, path: scan::FIREWALL.into(), name: v.name.clone() };
                let evidence = vec![Evidence::FirewallRule { rule: rule.clone(), app }, Evidence::MissingTarget { path: exe.clone() }];
                self.add(LeftoverKind::FirewallRule, target, self.judge.confidence(&exe), &rule, evidence);
            }
        }
    }

    fn services(&mut self) {
        for name in self.p.reg.subkeys(HKLM, scan::SERVICES) {
            let values = self.p.reg.values(HKLM, &format!(r"{}\{name}", scan::SERVICES));
            let find = |n: &str| values.iter().find(|v| v.name.eq_ignore_ascii_case(n));
            // Solo programas: ni controladores ni los servicios de cada usuario, que son de Windows.
            let kind = find("Type").and_then(RegValue::as_u32).unwrap_or(0);
            if kind & 0x30 == 0 || kind & 0xC0 != 0 || find("DeleteFlag").and_then(RegValue::as_u32) == Some(1) {
                continue;
            }
            let Some(image) = find("ImagePath").and_then(RegValue::as_string).and_then(|i| self.judge.expand(&i, Owner::Everyone)) else { continue };
            let Some((exe, State::Gone)) = self.judge.command(&scan::service_image(self.p, &image), Owner::Everyone, false) else { continue };
            let folder_gone = winpath::parent(&exe).is_some_and(|d| self.judge.state(&d, false) == State::Gone);
            let confidence = if folder_gone { self.judge.confidence(&exe) } else { Confidence::Medium };
            let owner = find("DisplayName").and_then(RegValue::as_string).filter(|n| !n.trim().is_empty() && !n.starts_with('@')).unwrap_or_else(|| name.clone());
            self.dead(LeftoverKind::Service, Target::Service { name }, confidence, &owner, exe);
        }
    }

    fn tasks(&mut self) {
        for t in tasks::list_tasks(self.p) {
            // Con contraseña guardada no se podría devolver.
            if t.other_actions || t.stored_password || t.execs.is_empty() {
                continue;
            }
            let owner = if t.mine { Owner::Me } else { Owner::Everyone };
            let gone: Vec<String> = t
                .execs
                .iter()
                .map_while(|(cmd, args)| {
                    // Algunas llevan los argumentos pegados a la orden: se prueban las dos lecturas.
                    let read = |s: String| self.judge.command(&s, owner, false);
                    let (exe, state) = read(format!("{} {args}", quoted(cmd)))?;
                    let glued = !cmd.starts_with('"') && cmd.contains(' ') && read(cmd.clone()).is_some_and(|(_, s)| s != State::Gone);
                    (state == State::Gone && !glued).then_some(exe)
                })
                .collect();
            if gone.len() == t.execs.len() {
                let confidence = gone.iter().map(|e| self.judge.confidence(e)).min().unwrap_or(Confidence::Medium);
                let owner = t.name.rsplit('\\').next().unwrap_or(&t.name).to_string();
                self.dead(LeftoverKind::ScheduledTask, Target::Task { name: t.name }, confidence, &owner, gone[0].clone());
            }
        }
    }
}

fn quoted(path: &str) -> String {
    format!("\"{}\"", path.trim().trim_matches('"'))
}

// ================================================================== Fantasmas

/// Un ejecutable que Windows recuerda haber abierto.
#[derive(Clone, Default)]
struct Memory {
    exe: String,
    /// Lo que decía ser y su empresa.
    name: Option<String>,
    company: Option<String>,
    /// Los rastros que lo nombran.
    values: Vec<Target>,
}

/// La carpeta de un programa del que falta algo, y todo lo que se recuerda de ella.
struct Home {
    /// Nombre de la carpeta, y del programa si se sabe.
    folder: String,
    name: Option<String>,
    memories: Vec<Memory>,
}

/// Todo lo instalado, para no confundirlo con algo que ya no está.
struct Installed {
    names: Vec<(NameKeys, String)>,
    dirs: Vec<String>,
}

impl Installed {
    fn new(p: &Platform, all: &[&Program]) -> Self {
        let dirs = all.iter().flat_map(|o| scan::raw_anchor_dirs(p, o).into_iter().chain(scan::needed_dirs(p, o)).chain(o.install_location.clone())).map(|d| winpath::norm(&d)).filter(|d| winpath::depth(d) > 0);
        Self { dirs: dirs.collect(), names: all.iter().map(|o| (NameKeys::new(o.search_name(), o.publisher.as_deref()), o.name.clone())).collect() }
    }

    /// ¿Se parece, aunque sea en parte, a algo instalado?
    fn resembles(&self, name: &str, keys: &NameKeys) -> bool {
        self.names.iter().any(|(k, n)| k.product_match(name) != NameMatch::None || keys.product_match(n) != NameMatch::None)
    }

    fn is_vendor(&self, name: &str) -> bool {
        self.names.iter().any(|(k, _)| k.vendor_match(name))
    }

    /// ¿Toca la carpeta de algo instalado, por dentro o por fuera?
    fn touches(&self, dir: &str) -> bool {
        let n = winpath::norm(dir);
        self.dirs.iter().any(|d| winpath::within_norm(d, &n) || winpath::within_norm(&n, d))
    }
}

fn install_roots(d: &KnownDirs) -> Vec<String> {
    let mut roots = vec![d.program_files.clone(), d.program_files_x86.clone(), d.program_data.clone(), d.app_data.clone(), d.local_app_data.clone(), d.local_low.clone()];
    if !d.local_app_data.is_empty() {
        roots.push(winpath::join(&d.local_app_data, "Programs"));
    }
    roots.retain(|r| !r.is_empty());
    roots
}

/// Un nombre propio, aunque sea corto: ni genérico ni de un instalador o un ayudante.
fn is_own_name(name: &str) -> bool {
    let key = names::program_key(name);
    names::is_distinctive(&key) && !key.split(' ').any(|w| HELPER_WORDS.contains(&w) || w.starts_with("unins"))
}

/// ¿Basta para reconocer las carpetas de un programa?
fn is_telling(name: &str) -> bool {
    is_own_name(name) && names::compact(&names::program_key(name)).chars().count() >= 4
}

/// El archivo que le falta a una referencia muerta.
fn missing(i: &Leftover) -> Option<String> {
    match i.evidence.first() {
        // Del PATH falta la carpeta entera.
        Some(Evidence::MissingTarget { path }) if i.kind == LeftoverKind::PathEntry => Some(winpath::join(path, "x")),
        Some(Evidence::MissingTarget { path }) => Some(path.clone()),
        _ => None,
    }
}

/// Los programas que Windows recuerda haber abierto.
fn memories(p: &Platform) -> Vec<Memory> {
    let mut out: BTreeMap<String, Memory> = BTreeMap::new();
    for (hive, key) in scan::MEMORY_KEYS {
        for v in p.reg.values(hive, key) {
            let split = |suffix: &str| {
                let at = v.name.len().checked_sub(suffix.len())?;
                v.name.get(at..)?.eq_ignore_ascii_case(suffix).then(|| v.name[..at].to_string())
            };
            let (friendly, company) = (split(".FriendlyAppName"), split(".ApplicationCompany"));
            let exe = friendly.clone().or_else(|| company.clone()).unwrap_or_else(|| v.name.clone());
            let m = out.entry(winpath::norm(&exe)).or_insert_with(|| Memory { exe: winpath::clean(&exe), ..Default::default() });
            let text = v.as_string().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            if friendly.is_some() {
                // Sin descripción, Windows apunta el nombre del archivo.
                m.name = text.filter(|n| !n.eq_ignore_ascii_case(&winpath::file_name(&exe)));
            } else if company.is_some() {
                m.company = text;
            }
            m.values.push(Target::RegValue { hive, path: key.into(), name: v.name });
        }
    }
    out.into_values().collect()
}

impl Finder<'_> {
    /// La carpeta del programa y su nombre: `C:\Program Files\Foo\bin\foo.exe` →
    /// (`C:\Program Files\Foo`, `Foo`). Si la primera es la del fabricante, la siguiente.
    fn home_of(&self, exe: &str, told: Option<&str>) -> Option<(String, String)> {
        let dir = winpath::parent(exe)?;
        let Some(root) = install_roots(&self.p.dirs).into_iter().filter(|r| winpath::is_strictly_within(&dir, r)).max_by_key(String::len) else {
            return (winpath::depth(&dir) > 0).then(|| (dir.clone(), winpath::file_name(&dir)));
        };
        let mut parts = dir.get(winpath::clean(&root).len()..)?.split('\\').filter(|s| !s.is_empty());
        let first = parts.next()?;
        let path = winpath::join(&root, first);
        let key = names::compact(&names::publisher_key(first));
        let is_itself = told.is_some_and(|t| names::program_key(t) == names::program_key(first));
        // `Discord\app-1.0.9163` es una versión, no otro programa.
        let second = parts.next().filter(|s| self.vendors.contains(&key) && !is_itself && is_telling(s) && !s.to_lowercase().starts_with("app-"));
        Some(second.map_or_else(|| (path.clone(), first.to_string()), |s| (winpath::join(&path, s), s.to_string())))
    }

    /// Todo lo que falta, por la carpeta de su programa: lo que Windows recuerda y lo que
    /// nombran las referencias muertas.
    fn homes(&self) -> BTreeMap<String, Home> {
        let mut gone: Vec<Memory> = self.memories.iter().filter(|m| self.judge.state(&m.exe, false) == State::Gone).cloned().collect();
        for i in &self.items {
            if let Some(exe) = missing(i) {
                // Solo los accesos directos y la lista de programas dicen cómo se llama.
                let named = matches!(i.kind, LeftoverKind::Shortcut | LeftoverKind::UninstallEntry);
                gone.push(Memory { exe, name: i.owner.clone().filter(|_| named), ..Default::default() });
            }
        }
        let mut out: BTreeMap<String, Home> = BTreeMap::new();
        for m in gone {
            if let Some((path, folder)) = self.home_of(&m.exe, m.name.as_deref()) {
                out.entry(winpath::norm(&path)).or_insert_with(|| Home { folder, name: None, memories: Vec::new() }).memories.push(m);
            }
        }
        for h in out.values_mut() {
            let folder = names::program_key(&h.folder);
            let told: Vec<&String> = h.memories.iter().filter_map(|m| m.name.as_ref()).filter(|n| is_own_name(n)).collect();
            let best = told.iter().find(|n| names::program_key(n) == folder).or(told.first()).map(|n| n.to_string());
            h.name = best.or_else(|| Some(h.folder.clone()).filter(|f| is_own_name(f)));
        }
        out
    }

    /// Todo lo de un mismo programa lleva el mismo nombre, venga de donde venga.
    fn name_owners(&mut self, homes: &BTreeMap<String, Home>) {
        for i in 0..self.items.len() {
            let home = missing(&self.items[i]).and_then(|exe| self.home_of(&exe, self.items[i].owner.as_deref()));
            let name = home.and_then(|(h, _)| homes.get(&winpath::norm(&h))).and_then(|h| h.name.clone());
            if name.is_some() {
                self.items[i].owner = name;
            }
        }
        // Una carpeta del menú que se queda vacía es de quien eran sus accesos.
        for i in 0..self.items.len() {
            if let Target::DirIfEmpty { path } = &self.items[i].target {
                let inside = |o: &&Leftover| matches!(&o.target, Target::Path { path: p, is_dir: false } if winpath::is_within(p, path));
                self.items[i].owner = self.items.iter().find(inside).and_then(|o| o.owner.clone()).or(self.items[i].owner.clone());
            }
        }
    }

    fn ghosts(&mut self, all: &[Program], homes: &BTreeMap<String, Home>) {
        let (p, d) = (self.p, &self.p.dirs);
        // Una entrada de la lista sin nada detrás no es un programa instalado.
        let broken = |o: &Program| {
            o.registry_key.as_ref().is_some_and(|k| {
                self.items.iter().any(|i| i.confidence == Confidence::High && matches!(&i.target, Target::RegKey { hive, path } if *hive == k.hive && path.eq_ignore_ascii_case(&k.path)))
            })
        };
        let installed = Installed::new(p, &all.iter().filter(|o| !broken(o)).collect::<Vec<_>>());
        self.judge.alive.borrow_mut().extend(p.sys.processes().into_iter().filter_map(|pr| pr.exe).map(|e| winpath::norm(&e)));
        let alive_files: HashSet<String> = self.judge.alive.borrow().iter().map(|a| winpath::file_name(a)).collect();
        let alive_names: HashSet<String> = self.memories.iter().filter(|m| self.judge.alive.borrow().contains(&winpath::norm(&m.exe))).filter_map(|m| m.name.as_deref()).map(names::program_key).collect();

        // De otra persona del equipo no se sabe qué usa: solo se mira lo de esta.
        let shared = !inventory::other_people(p);
        let common = [&d.program_files, &d.program_files_x86, &d.program_data];
        let folders: Vec<FsEntry> = install_roots(d)
            .iter()
            .filter(|r| shared || !common.iter().any(|c| winpath::eq(c, r)))
            .flat_map(|r| p.fs.list_dir(r))
            .filter(|e| e.is_dir && !e.is_link)
            .collect();
        let bases: &[(Hive, &str)] = &[(HKCU, "Software"), (HKLM, "SOFTWARE"), (HKLM, r"SOFTWARE\WOW6432Node")];
        let software: Vec<(Hive, String, String)> = bases
            .iter()
            .filter(|(h, _)| shared || *h == HKCU)
            .flat_map(|(h, b)| p.reg.subkeys(*h, b).into_iter().map(move |s| (*h, b.to_string(), s)))
            .filter(|(_, _, s)| !scan::SKIP_SOFTWARE.contains(&s.to_lowercase().as_str()))
            .collect();
        let used = usage::build(p);

        for home in homes.values() {
            // Ahí se ejecutan instaladores y cosas de paso.
            let passing = |m: &&Memory| [&d.temp, &d.downloads, &d.desktop, &d.public_desktop].iter().any(|r| within(&m.exe, r));
            let memories: Vec<&Memory> = home.memories.iter().filter(|m| !passing(m)).collect();
            // Se movió, se actualizó o sigue instalado.
            let lives = |m: &&Memory| {
                let file = winpath::norm(&winpath::file_name(&m.exe));
                (is_own_name(&stem(&file)) && alive_files.contains(&file))
                    || m.name.as_ref().is_some_and(|n| is_own_name(n) && alive_names.contains(&names::program_key(n)))
                    || installed.touches(&m.exe)
                    || self.remains(&m.exe).is_some_and(|h| self.has_program(&h, 4))
            };
            if memories.is_empty() || memories.iter().any(lives) {
                continue;
            }
            let mut names: Vec<(NameKeys, &String)> = Vec::new();
            let company = memories.iter().find_map(|m| m.company.as_deref());
            for n in memories.iter().filter_map(|m| m.name.as_ref()).chain([&home.folder]).filter(|n| is_telling(n) && !installed.is_vendor(n)) {
                let keys = NameKeys::new(n, company);
                if !names.iter().any(|(k, _)| *k == keys) {
                    names.push((keys, n));
                }
            }
            if names.is_empty() || names.iter().any(|(k, n)| installed.resembles(n, k)) {
                continue;
            }
            let known = memories.iter().find(|m| m.name.is_some()).unwrap_or(&memories[0]);
            let exe = known.exe.clone();
            let name = home.name.clone().unwrap_or_else(|| names[0].1.clone());
            let last_used = used.last_used_in(&memories.iter().map(|m| m.exe.clone()).collect::<Vec<_>>());

            let exact = |n: &str| names.iter().any(|(k, _)| k.product_match(n) == NameMatch::Exact);
            let vendor = |n: &str| names.iter().any(|(k, _)| k.vendor_match(n));
            let free = |n: &str| !installed.is_vendor(n) && !installed.resembles(n, &NameKeys::new(n, None));

            let mut keys: Vec<(Hive, String)> = Vec::new();
            for (hive, base, sub) in &software {
                let path = format!(r"{base}\{sub}");
                if exact(sub) {
                    if free(sub) {
                        keys.push((*hive, path));
                    }
                } else if vendor(sub) {
                    keys.extend(p.reg.subkeys(*hive, &path).into_iter().filter(|s| exact(s) && free(s)).map(|s| (*hive, format!(r"{path}\{s}"))));
                }
            }
            keys.retain(|(h, k)| !safety::is_protected_key(*h, k));

            let mut dirs: Vec<String> = Vec::new();
            for e in &folders {
                if exact(&e.name) {
                    dirs.push(e.path.clone());
                } else if vendor(&e.name) {
                    dirs.extend(p.fs.list_dir(&e.path).into_iter().filter(|c| c.is_dir && !c.is_link && exact(&c.name)).map(|c| c.path));
                }
            }
            // Donde estaba, aunque la carpeta se llame de otra manera.
            dirs.extend(self.remains(&exe).filter(|h| (shared || !common.iter().any(|c| within(h, c))) && !vendor(&winpath::file_name(h))));

            // Sus claves dicen dónde está ahora: solo se había movido.
            if keys.iter().any(|(h, k)| self.names_a_living_program(*h, k, &dirs)) {
                continue;
            }
            let ghost = Evidence::GhostProgram { name: name.clone(), exe };
            let mut left = 0;
            for dir in dirs {
                if !free(&winpath::file_name(&dir)) || installed.touches(&dir) || self.is_used(&dir) || safety::is_protected_path(p, &dir) || safety::contains_other_program(p, &dir, &installed.names, &[]).is_some() || self.has_program(&dir, 4) {
                    continue;
                }
                if let Some(days) = self.idle_days(&dir, last_used) {
                    left += 1;
                    self.add(LeftoverKind::Folder, Target::Path { path: dir, is_dir: true }, Confidence::Medium, &name, vec![ghost.clone(), Evidence::Untouched { days }]);
                }
            }
            for (hive, path) in keys {
                left += 1;
                self.add(LeftoverKind::RegistryKey, Target::RegKey { hive, path }, Confidence::Medium, &name, vec![ghost.clone()]);
            }
            // Los rastros sueltos no molestan a nadie: solo se enseñan con algo más.
            if left > 0 {
                for t in home.memories.iter().flat_map(|m| m.values.clone()).filter(|t| shared || t.hive() == Some(HKCU)) {
                    self.add(LeftoverKind::Trace, t, Confidence::Medium, &name, vec![ghost.clone()]);
                }
            }
        }
    }

    /// Lo que queda de la carpeta donde estaba el ejecutable, si estaba donde se instalan los
    /// programas.
    fn remains(&self, exe: &str) -> Option<String> {
        let roots = install_roots(&self.p.dirs);
        let mut dir = winpath::parent(exe)?;
        while !self.p.fs.exists(&dir) {
            dir = winpath::parent(&dir)?;
        }
        (roots.iter().any(|r| winpath::is_strictly_within(&dir, r)) && !roots.iter().any(|r| winpath::is_within(r, &dir))).then_some(dir)
    }

    /// ¿Queda algún programa dentro?
    fn has_program(&self, dir: &str, levels: usize) -> bool {
        let entries = self.p.fs.list_dir(dir);
        entries.iter().any(|e| !e.is_dir && winpath::extension(&e.name).as_deref() == Some("exe")) || (levels > 0 && entries.iter().any(|e| e.is_dir && !e.is_link && self.has_program(&e.path, levels - 1)))
    }

    /// ¿Algo que sigue vivo está dentro o la nombra?
    fn is_used(&self, dir: &str) -> bool {
        let n = winpath::norm(dir);
        self.judge.alive.borrow().iter().any(|a| winpath::within_norm(a, &n)) || self.judge.orders.borrow().iter().any(|o| winpath::text_may_reference(o, &n))
    }

    /// ¿Dice esta clave (o las de dentro) dónde hay un programa que sigue ahí?
    fn names_a_living_program(&self, hive: Hive, key: &str, own: &[String]) -> bool {
        let keys = std::iter::once(key.to_string()).chain(self.p.reg.subkeys(hive, key).into_iter().map(|s| format!(r"{key}\{s}")));
        keys.flat_map(|k| self.p.reg.values(hive, &k)).filter_map(|v| v.as_string()).any(|s| {
            let Some(path) = self.judge.expand(&scan::strip_icon_index(&s), Owner::Me) else { return false };
            let path = winpath::clean(&path);
            winpath::depth(&path) > 0
                && !own.iter().any(|o| winpath::is_within(&path, o))
                && self.judge.state(&path, false) == State::Alive
                && !within(&path, &self.p.dirs.windows)
                && (is_program(&path) || self.has_program(&path, 2))
        })
    }

    /// Días que lleva quieta. `None` si no se sabe, si son pocos o si algo la ha tocado
    /// después de que el programa se usara por última vez.
    fn idle_days(&self, dir: &str, last_used: Option<DateTime<Utc>>) -> Option<i64> {
        let touched = DateTime::<Utc>::from(self.p.fs.last_touched(dir)?);
        let days = (Utc::now() - touched).num_days();
        (days >= IDLE_DAYS && last_used.is_none_or(|u| touched <= u + TimeDelta::days(GRACE_DAYS))).then_some(days)
    }
}

#[cfg(test)]
mod tests;
