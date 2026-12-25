//! Cuarentena: los restos no se borran, se mueven aquí y se pueden devolver.
//!
//! Estructura de cada entrada: `<quarantine>\<id>\manifest.json`, `files\<n>\<nombre>`
//! (archivos y carpetas movidos), `reg\<n>.json` (claves exportadas) y `tasks\<n>.xml`.
//!
//! El manifiesto se escribe ANTES de cada paso (como «interrumpido») y se actualiza
//! después: si el equipo se apaga a medias, lo que se llegó a mover queda anotado y se
//! puede restaurar. Antes de tocar nada se vuelven a comprobar las reglas de seguridad.

use std::cmp::Reverse;
use std::io;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::platform::{Platform, REG_EXPAND_SZ, RegValue};
use crate::{safety, scan, tasks, winpath};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ItemStatus {
    Done,
    PendingReboot,
    Failed(String),
    Restored,
    RestoreFailed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordItem {
    pub kind: LeftoverKind,
    pub location: String,
    pub size: u64,
    pub status: ItemStatus,
}

/// Una desinstalación: lo que se quitó y en qué estado quedó.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub program_name: String,
    pub created: DateTime<Utc>,
    /// Borrado definitivo: no hay copia que restaurar.
    pub permanent: bool,
    pub items: Vec<RecordItem>,
    /// Tamaño de lo que se quitó de su sitio (en la cuarentena, salvo si es definitivo).
    pub bytes: u64,
    pub restored: bool,
    /// Guarda cosas del usuario (partidas, documentos): no se vacía sola.
    #[serde(default)]
    pub personal: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RestoreReport {
    pub restored: usize,
    /// (ubicación, motivo)
    pub failed: Vec<(String, String)>,
    pub needs_reboot: bool,
}

const MANIFEST: &str = "manifest.json";
const MANIFEST_VERSION: u32 = 1;
const INTERRUPTED: &str = "interrumpido";
/// Una clave más grande que esto no se exporta (y por tanto no se toca).
const MAX_KEYS: usize = 20_000;
const MAX_TASK_BYTES: usize = 4 << 20;

// ================================================================== Manifiesto

/// Copia de una clave del registro con todo lo que cuelga de ella.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct RegTree {
    #[serde(default)]
    values: Vec<RegValue>,
    #[serde(default)]
    subkeys: Vec<(String, RegTree)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Backup {
    /// Sin copia (borrado definitivo, o no se llegó a tocar).
    None,
    /// Movido a `stored` (relativo a la carpeta de la entrada).
    Moved { stored: String },
    Key { stored: String },
    Value { value: RegValue },
    /// Posición que ocupaba en el PATH.
    PathEntry { index: usize },
    Service { stored: String },
    Task { stored: String },
    /// Carpeta o clave vacía: se vuelve a crear vacía.
    Container,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    kind: LeftoverKind,
    target: Target,
    location: String,
    size: u64,
    status: ItemStatus,
    backup: Backup,
    #[serde(default)]
    personal: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    id: String,
    program_name: String,
    created: DateTime<Utc>,
    permanent: bool,
    entries: Vec<Entry>,
    #[serde(default)]
    restored: bool,
}

impl Manifest {
    fn record(&self) -> Record {
        let removed = |s: &ItemStatus| matches!(s, ItemStatus::Done | ItemStatus::PendingReboot);
        Record {
            id: self.id.clone(),
            program_name: self.program_name.clone(),
            created: self.created,
            permanent: self.permanent,
            items: self
                .entries
                .iter()
                .map(|e| RecordItem { kind: e.kind, location: e.location.clone(), size: e.size, status: e.status.clone() })
                .collect(),
            bytes: self.entries.iter().filter(|e| removed(&e.status)).map(|e| e.size).sum(),
            restored: self.restored,
            personal: self.entries.iter().any(|e| e.personal && removed(&e.status)),
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn record_dir(p: &Platform, id: &str) -> Result<String> {
    if !valid_id(id) {
        bail!("identificador de cuarentena no válido: {id}");
    }
    if p.dirs.quarantine.is_empty() {
        bail!("no hay carpeta de cuarentena");
    }
    Ok(winpath::join(&p.dirs.quarantine, id))
}

fn new_id(p: &Platform) -> String {
    let base = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let mut id = base.clone();
    let mut n = 1;
    while p.fs.exists(&winpath::join(&p.dirs.quarantine, &id)) {
        n += 1;
        id = format!("{base}-{n}");
    }
    id
}

fn save(p: &Platform, dir: &str, m: &Manifest) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(m).map_err(io::Error::other)?;
    p.fs.write_file(&winpath::join(dir, MANIFEST), &data)
}

fn load(p: &Platform, dir: &str) -> Result<Manifest> {
    let path = winpath::join(dir, MANIFEST);
    let data = p.fs.read_file(&path, 64 << 20).with_context(|| format!("no se pudo leer {path}"))?;
    let m: Manifest = serde_json::from_slice(&data).with_context(|| format!("manifiesto dañado: {path}"))?;
    Ok(m)
}

// ================================================================== Registro

fn export_key(p: &Platform, hive: Hive, path: &str) -> Result<RegTree, String> {
    let mut count = 0usize;
    fn walk(p: &Platform, hive: Hive, path: &str, count: &mut usize, depth: usize) -> Result<RegTree, String> {
        *count += 1;
        if *count > MAX_KEYS || depth > 64 {
            return Err("clave demasiado grande para copiarla con seguridad".into());
        }
        let read_err = |e: io::Error| format!("no se pudo leer {path}: {e}");
        let mut t = RegTree { values: p.reg.try_values(hive, path).map_err(read_err)?, subkeys: Vec::new() };
        for s in p.reg.try_subkeys(hive, path).map_err(read_err)? {
            let child = walk(p, hive, &format!(r"{path}\{s}"), count, depth + 1)?;
            t.subkeys.push((s, child));
        }
        Ok(t)
    }
    walk(p, hive, path, &mut count, 0)
}

/// Vuelve a crear la clave. Los valores que ya existan (más nuevos) no se pisan.
fn import_key(p: &Platform, hive: Hive, path: &str, t: &RegTree) -> io::Result<()> {
    p.reg.create_key(hive, path)?;
    for v in &t.values {
        if p.reg.value(hive, path, &v.name).is_none() {
            p.reg.set_value(hive, path, v)?;
        }
    }
    for (name, child) in &t.subkeys {
        import_key(p, hive, &format!(r"{path}\{name}"), child)?;
    }
    Ok(())
}

fn service_key(name: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{name}")
}

/// Valor de cadena con la misma clase (REG_SZ o REG_EXPAND_SZ) que `like`.
fn string_value(like: &RegValue, data: &str) -> RegValue {
    if like.kind == REG_EXPAND_SZ { RegValue::expand_sz(&like.name, data) } else { RegValue::sz(&like.name, data) }
}

// ================================================================== Archivos

const IGNORABLE: &[&str] = &["desktop.ini", "thumbs.db"];

fn is_ignorable(name: &str) -> bool {
    IGNORABLE.contains(&name.to_lowercase().as_str())
}

fn copy_tree(p: &Platform, from: &str, to: &str) -> io::Result<()> {
    let st = p.fs.stat(from).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, from.to_string()))?;
    if st.is_link {
        // Enlaces, uniones y archivos de la nube (OneDrive): copiarlos no es fiable. Mejor no
        // mover nada que mover sin copia.
        return Err(io::Error::new(io::ErrorKind::Unsupported, format!("contiene un enlace o un archivo en la nube: {from}")));
    }
    if !st.is_dir {
        return p.fs.copy_file(from, to);
    }
    p.fs.create_dir_all(to)?;
    for e in p.fs.list_dir(from) {
        copy_tree(p, &e.path, &winpath::join(to, &e.name))?;
    }
    Ok(())
}

/// Borra un archivo o carpeta. Lo que esté en uso se borra al reiniciar.
/// Devuelve `true` si algo quedó pendiente de reinicio.
fn delete_path(p: &Platform, path: &str) -> io::Result<bool> {
    let Some(st) = p.fs.stat(path) else { return Ok(false) };
    if st.is_link && st.is_dir {
        // Una unión: se quita el enlace, nunca lo que hay detrás.
        return match p.fs.remove_dir(path) {
            Ok(()) => Ok(false),
            Err(_) => p.fs.delete_on_reboot(path).map(|_| true),
        };
    }
    if !st.is_dir {
        return match p.fs.remove_file(path) {
            Ok(()) => Ok(false),
            Err(_) => p.fs.delete_on_reboot(path).map(|_| true),
        };
    }
    if p.fs.remove_dir_all(path).is_ok() && !p.fs.exists(path) {
        return Ok(false);
    }
    // Lo que se pueda ahora; el resto, al reiniciar.
    let mut pending = false;
    for e in p.fs.list_dir(path) {
        pending |= delete_path(p, &e.path)?;
    }
    if p.fs.remove_dir(path).is_err() {
        p.fs.delete_on_reboot(path)?;
        pending = true;
    }
    Ok(pending)
}

/// Mueve a la cuarentena. Si no se puede renombrar (otra unidad, algo en uso), copia y borra.
/// Devuelve `true` si el original quedó pendiente de borrarse al reiniciar.
fn move_path(p: &Platform, from: &str, to: &str) -> io::Result<bool> {
    if p.fs.rename(from, to).is_ok() {
        return Ok(false);
    }
    if let Err(e) = copy_tree(p, from, to) {
        let _ = delete_path(p, to);
        return Err(io::Error::new(e.kind(), format!("no se pudo copiar a la cuarentena: {e}")));
    }
    delete_path(p, from)
}

// ================================================================== Comprobaciones

/// Última línea de defensa: se repite justo antes de tocar cada cosa.
struct Guard<'a> {
    p: &'a Platform,
    other_dirs: Vec<(String, String)>,
    other_keys: Vec<(crate::names::NameKeys, String)>,
    others: &'a [Program],
}

impl<'a> Guard<'a> {
    fn new(p: &'a Platform, others: &'a [Program]) -> Self {
        let other_dirs = others
            .iter()
            .flat_map(|o| scan::raw_anchor_dirs(p, o).into_iter().map(|d| (winpath::norm(&d), o.name.clone())))
            .collect();
        let other_keys =
            others.iter().map(|o| (crate::names::NameKeys::new(&o.name, o.publisher.as_deref()), o.name.clone())).collect();
        Self { p, other_dirs, other_keys, others }
    }

    fn check(&self, t: &Target) -> Result<(), String> {
        match t {
            Target::Path { path, .. } | Target::DirIfEmpty { path } => {
                if winpath::depth(path) < 2 || safety::is_protected_path(self.p, path) {
                    return Err("ruta protegida de Windows".into());
                }
                let n = winpath::norm(path);
                if let Some((_, name)) = self.other_dirs.iter().find(|(od, _)| winpath::within_norm(od, &n)) {
                    return Err(format!("contiene un programa instalado: {name}"));
                }
                if let Some(name) = safety::contains_other_program(self.p, path, &self.other_keys) {
                    return Err(format!("contiene un programa instalado: {name}"));
                }
                Ok(())
            }
            Target::RegKey { hive, path } => {
                if safety::is_protected_key(*hive, path) {
                    return Err("clave protegida de Windows".into());
                }
                let foreign = self.others.iter().find(|o| {
                    o.registry_key.as_ref().is_some_and(|k| k.hive == *hive && k.path.eq_ignore_ascii_case(path))
                });
                match foreign {
                    Some(o) => Err(format!("es de un programa instalado: {}", o.name)),
                    None => Ok(()),
                }
            }
            Target::KeyIfEmpty { path, .. } => {
                let lower = path.to_lowercase();
                let parts = lower.split('\\').filter(|s| !s.is_empty()).count();
                if parts < 2 || lower.contains(r"\microsoft") || lower.starts_with("microsoft") {
                    return Err("clave protegida de Windows".into());
                }
                Ok(())
            }
            Target::RegValue { path, .. } => {
                let lower = path.to_lowercase();
                if lower == "environment" || lower.ends_with(r"session manager\environment") {
                    return Err("variable de entorno: solo se quitan entradas del PATH".into());
                }
                Ok(())
            }
            Target::PathEntry { name, .. } => {
                if name.eq_ignore_ascii_case("path") { Ok(()) } else { Err("solo se tocan entradas del PATH".into()) }
            }
            Target::Service { name } => {
                if name.trim().is_empty() || name.contains('\\') {
                    return Err("servicio no válido".into());
                }
                let key = service_key(name);
                let image = self.p.reg.string(Hive::LocalMachine, &key, "ImagePath").unwrap_or_default();
                let image = scan::service_image(self.p, &image);
                let dll = self.p.reg.string(Hive::LocalMachine, &format!(r"{key}\Parameters"), "ServiceDll").unwrap_or_default();
                let windows = &self.p.dirs.windows;
                let in_windows = |s: &str| !windows.is_empty() && !s.is_empty() && winpath::is_within(&self.p.expand(s), windows);
                // Un servicio cuyo programa es de Windows (svchost sin DLL propia) no se toca.
                if in_windows(&image) && (dll.is_empty() || in_windows(&dll)) {
                    return Err("servicio de Windows".into());
                }
                Ok(())
            }
            Target::Task { name } => {
                let lower = name.to_lowercase();
                if lower.starts_with(r"\microsoft\") || name.contains("..") {
                    return Err("tarea de Windows".into());
                }
                Ok(())
            }
        }
    }
}

// ================================================================== Quitar

/// Orden: servicios y tareas primero (sueltan sus archivos), luego registro, archivos y,
/// al final, las carpetas y claves que solo se quitan si han quedado vacías.
fn stage(t: &Target) -> u8 {
    match t {
        Target::Service { .. } => 0,
        Target::Task { .. } => 1,
        Target::RegValue { .. } | Target::PathEntry { .. } => 2,
        Target::RegKey { .. } => 3,
        Target::Path { .. } => 4,
        Target::DirIfEmpty { .. } | Target::KeyIfEmpty { .. } => 5,
    }
}

fn target_depth(t: &Target) -> usize {
    match t {
        Target::Path { path, .. } | Target::DirIfEmpty { path } => winpath::depth(path),
        Target::RegKey { path, .. } | Target::KeyIfEmpty { path, .. } | Target::RegValue { path, .. } => {
            path.split('\\').filter(|s| !s.is_empty()).count()
        }
        _ => 0,
    }
}

struct Run<'a> {
    p: &'a Platform,
    dir: String,
    m: Manifest,
    /// Se pudo escribir el manifiesto: sin él no se hace nada irreversible.
    journal_ok: bool,
}

impl Run<'_> {
    fn save(&mut self) -> bool {
        if save(self.p, &self.dir, &self.m).is_err() {
            self.journal_ok = false;
        }
        self.journal_ok
    }

    /// Anota el paso antes de darlo. `false`: no se pudo anotar, no hay que darlo.
    fn begin(&mut self, it: &Leftover, size: u64, backup: Backup) -> bool {
        self.m.entries.push(Entry {
            kind: it.kind,
            target: it.target.clone(),
            location: it.location(),
            size,
            status: ItemStatus::Failed(INTERRUPTED.into()),
            backup,
            personal: it.personal.is_some(),
        });
        self.save()
    }

    fn finish(&mut self, status: ItemStatus) {
        if let Some(e) = self.m.entries.last_mut() {
            e.status = status;
        }
        self.save();
    }

    /// Anota algo que no se llegó a tocar.
    fn note(&mut self, it: &Leftover, status: ItemStatus) {
        self.m.entries.push(Entry {
            kind: it.kind,
            target: it.target.clone(),
            location: it.location(),
            size: 0,
            status,
            backup: Backup::None,
            personal: false,
        });
        self.save();
    }

    fn sub(&self, folder: &str, n: usize, ext: &str) -> (String, String) {
        let rel = format!(r"{folder}\{n}{ext}");
        (rel.clone(), winpath::join(&self.dir, &rel))
    }

    fn write_artifact(&self, folder: &str, abs: &str, data: &[u8]) -> io::Result<()> {
        self.p.fs.create_dir_all(&winpath::join(&self.dir, folder))?;
        self.p.fs.write_file(abs, data)
    }

    fn remove(&mut self, n: usize, it: &Leftover) {
        let p = self.p;
        let permanent = self.m.permanent;
        let io_status = |r: io::Result<bool>| match r {
            Ok(false) => ItemStatus::Done,
            Ok(true) => ItemStatus::PendingReboot,
            Err(e) => ItemStatus::Failed(e.to_string()),
        };
        match &it.target {
            Target::Path { path, is_dir } => {
                let Some(st) = p.fs.stat(path) else {
                    return self.note(it, ItemStatus::Done);
                };
                let size = if *is_dir || st.is_dir { p.fs.dir_size(path) } else { st.size };
                if permanent {
                    if self.begin(it, size, Backup::None) {
                        self.finish(io_status(delete_path(p, path)));
                    }
                    return;
                }
                let name = winpath::file_name(path);
                let rel = format!(r"files\{n}\{}", if name.is_empty() { "item".to_string() } else { name });
                let abs = winpath::join(&self.dir, &rel);
                if let Err(e) = p.fs.create_dir_all(&winpath::join(&self.dir, &format!(r"files\{n}"))) {
                    return self.note(it, ItemStatus::Failed(format!("no se pudo preparar la cuarentena: {e}")));
                }
                if self.begin(it, size, Backup::Moved { stored: rel }) {
                    self.finish(io_status(move_path(p, path, &abs)));
                }
            }
            Target::DirIfEmpty { path } => {
                if !p.fs.exists(path) {
                    return;
                }
                let children = p.fs.list_dir(path);
                if children.iter().any(|c| !is_ignorable(&c.name)) {
                    return; // Tiene más cosas: se conserva (no es un error).
                }
                if self.begin(it, 0, Backup::Container) {
                    for c in &children {
                        let _ = p.fs.remove_file(&c.path);
                    }
                    let r = p.fs.remove_dir(path).map(|_| false);
                    self.finish(io_status(r));
                }
            }
            Target::KeyIfEmpty { hive, path } => {
                if !p.reg.key_exists(*hive, path)
                    || !p.reg.subkeys(*hive, path).is_empty()
                    || !p.reg.values(*hive, path).is_empty()
                {
                    return;
                }
                if self.begin(it, 0, Backup::Container) {
                    self.finish(io_status(p.reg.delete_key_tree(*hive, path).map(|_| false)));
                }
            }
            Target::RegKey { hive, path } => {
                if !p.reg.key_exists(*hive, path) {
                    return self.note(it, ItemStatus::Done);
                }
                let backup = if permanent {
                    Backup::None
                } else {
                    let tree = match export_key(p, *hive, path) {
                        Ok(t) => t,
                        Err(e) => return self.note(it, ItemStatus::Failed(e)),
                    };
                    let (rel, abs) = self.sub("reg", n, ".json");
                    let data = serde_json::to_vec(&tree).unwrap_or_default();
                    if let Err(e) = self.write_artifact("reg", &abs, &data) {
                        return self.note(it, ItemStatus::Failed(format!("no se pudo guardar la copia: {e}")));
                    }
                    Backup::Key { stored: rel }
                };
                if self.begin(it, 0, backup) {
                    self.finish(io_status(p.reg.delete_key_tree(*hive, path).map(|_| false)));
                }
            }
            Target::RegValue { hive, path, name } => {
                let Some(value) = p.reg.value(*hive, path, name) else {
                    return self.note(it, ItemStatus::Done);
                };
                let backup = if permanent { Backup::None } else { Backup::Value { value } };
                if self.begin(it, 0, backup) {
                    self.finish(io_status(p.reg.delete_value(*hive, path, name).map(|_| false)));
                }
            }
            Target::PathEntry { hive, path, name, entry } => {
                let Some(v) = p.reg.value(*hive, path, name) else {
                    return self.note(it, ItemStatus::Done);
                };
                let current = v.as_string().unwrap_or_default();
                let want = winpath::norm(&p.expand(entry));
                let same = |x: &str| !x.trim().is_empty() && winpath::norm(&p.expand(x.trim())) == want;
                let parts: Vec<&str> = current.split(';').collect();
                let Some(index) = parts.iter().position(|x| same(x)) else {
                    return self.note(it, ItemStatus::Done);
                };
                let kept: Vec<&str> = parts.iter().copied().filter(|x| !same(x)).collect();
                let backup = if permanent { Backup::None } else { Backup::PathEntry { index } };
                if self.begin(it, 0, backup) {
                    let r = p.reg.set_value(*hive, path, &string_value(&v, &kept.join(";")));
                    self.finish(io_status(r.map(|_| false)));
                }
            }
            Target::Service { name } => {
                let key = service_key(name);
                if !p.reg.key_exists(Hive::LocalMachine, &key) {
                    return self.note(it, ItemStatus::Done);
                }
                let backup = if permanent {
                    Backup::None
                } else {
                    let tree = match export_key(p, Hive::LocalMachine, &key) {
                        Ok(t) => t,
                        Err(e) => return self.note(it, ItemStatus::Failed(e)),
                    };
                    let (rel, abs) = self.sub("reg", n, ".json");
                    if let Err(e) = self.write_artifact("reg", &abs, &serde_json::to_vec(&tree).unwrap_or_default()) {
                        return self.note(it, ItemStatus::Failed(format!("no se pudo guardar la copia: {e}")));
                    }
                    Backup::Service { stored: rel }
                };
                if self.begin(it, 0, backup) {
                    let status = match p.sys.stop_and_delete_service(name) {
                        Ok(()) if p.reg.key_exists(Hive::LocalMachine, &key) => ItemStatus::PendingReboot,
                        Ok(()) => ItemStatus::Done,
                        Err(e) => ItemStatus::Failed(e.to_string()),
                    };
                    self.finish(status);
                }
            }
            Target::Task { name } => {
                let Some(info) = tasks::list_tasks(p).into_iter().find(|t| t.name.eq_ignore_ascii_case(name)) else {
                    return self.note(it, ItemStatus::Done);
                };
                let backup = if permanent {
                    Backup::None
                } else {
                    let Some(xml) = p.fs.read_file(&info.file, MAX_TASK_BYTES) else {
                        return self.note(it, ItemStatus::Failed("no se pudo leer la tarea para copiarla".into()));
                    };
                    let (rel, abs) = self.sub("tasks", n, ".xml");
                    if let Err(e) = self.write_artifact("tasks", &abs, &xml) {
                        return self.note(it, ItemStatus::Failed(format!("no se pudo guardar la copia: {e}")));
                    }
                    Backup::Task { stored: rel }
                };
                if self.begin(it, 0, backup) {
                    self.finish(io_status(p.sys.delete_task(&info.name).map(|_| false)));
                }
            }
        }
    }
}

/// Quita los restos. Sin `permanent`, todo va a la cuarentena y se puede restaurar.
/// `others`: los demás programas instalados, que nunca se tocan.
pub fn execute(p: &Platform, name: &str, items: &[Leftover], others: &[Program], permanent: bool) -> Result<Record> {
    let id = new_id(p);
    let dir = record_dir(p, &id)?;
    p.fs.create_dir_all(&dir).with_context(|| format!("no se pudo crear la cuarentena en {dir}"))?;
    let m = Manifest {
        version: MANIFEST_VERSION,
        id,
        program_name: name.to_string(),
        created: Utc::now(),
        permanent,
        entries: Vec::new(),
        restored: false,
    };
    save(p, &dir, &m).with_context(|| format!("no se pudo escribir en la cuarentena ({dir})"))?;
    let guard = Guard::new(p, others);
    let mut run = Run { p, dir, m, journal_ok: true };

    let mut order: Vec<&Leftover> = items.iter().collect();
    order.sort_by_key(|it| (stage(&it.target), Reverse(target_depth(&it.target))));
    for (n, it) in order.into_iter().enumerate() {
        if !run.journal_ok {
            // Sin manifiesto no se hace nada más: no se podría deshacer.
            run.m.entries.push(Entry {
                kind: it.kind,
                target: it.target.clone(),
                location: it.location(),
                size: 0,
                status: ItemStatus::Failed("no se pudo escribir el registro de la cuarentena".into()),
                backup: Backup::None,
                personal: false,
            });
            continue;
        }
        match guard.check(&it.target) {
            Err(why) => run.note(it, ItemStatus::Failed(why)),
            Ok(()) => run.remove(n, it),
        }
    }
    Ok(run.m.record())
}

// ================================================================== Restaurar

enum Undo {
    Nothing,
    Restored { reboot: bool },
}

fn restore_one(p: &Platform, dir: &str, e: &Entry) -> Result<Undo, String> {
    let was_failed = matches!(e.status, ItemStatus::Failed(_));
    let stored_abs = |rel: &str| winpath::join(dir, rel);
    match (&e.backup, &e.target) {
        (Backup::None, _) => Ok(Undo::Nothing),
        (Backup::Moved { stored }, Target::Path { path, .. }) => {
            let src = stored_abs(stored);
            if !p.fs.exists(&src) {
                return if was_failed { Ok(Undo::Nothing) } else { Err("la copia ya no está en la cuarentena".into()) };
            }
            if p.fs.exists(path) {
                return Err(if matches!(e.status, ItemStatus::PendingReboot) {
                    "aún no se ha borrado: reinicia el equipo y vuelve a restaurar".into()
                } else {
                    "ya existe algo en esa ruta".into()
                });
            }
            if let Some(parent) = winpath::parent(path) {
                p.fs.create_dir_all(&parent).map_err(|e| e.to_string())?;
            }
            move_path(p, &src, path).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Key { stored }, Target::RegKey { hive, path }) => {
            let tree = read_tree(p, &stored_abs(stored))?;
            import_key(p, *hive, path, &tree).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Service { stored }, Target::Service { name }) => {
            if p.reg.key_exists(Hive::LocalMachine, &service_key(name)) && !was_failed {
                return Err("ya existe un servicio con ese nombre".into());
            }
            let tree = read_tree(p, &stored_abs(stored))?;
            import_key(p, Hive::LocalMachine, &service_key(name), &tree).map_err(|e| e.to_string())?;
            // Windows carga los servicios del registro al arrancar.
            Ok(Undo::Restored { reboot: true })
        }
        (Backup::Value { value }, Target::RegValue { hive, path, .. }) => {
            match p.reg.value(*hive, path, &value.name) {
                Some(now) if now == *value => {}
                Some(_) => return Err("ahora tiene otro valor más nuevo; no se toca".into()),
                None => p.reg.set_value(*hive, path, value).map_err(|e| e.to_string())?,
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::PathEntry { index }, Target::PathEntry { hive, path, name, entry }) => {
            let v = p.reg.value(*hive, path, name).unwrap_or_else(|| RegValue::expand_sz(name, ""));
            let current = v.as_string().unwrap_or_default();
            let want = winpath::norm(&p.expand(entry));
            let mut parts: Vec<String> =
                current.split(';').filter(|s| !s.trim().is_empty()).map(str::to_string).collect();
            if !parts.iter().any(|x| winpath::norm(&p.expand(x.trim())) == want) {
                parts.insert((*index).min(parts.len()), entry.clone());
                p.reg.set_value(*hive, path, &string_value(&v, &parts.join(";"))).map_err(|e| e.to_string())?;
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Task { stored }, Target::Task { name }) => {
            let src = stored_abs(stored);
            if !p.fs.exists(&src) {
                return Err("la copia de la tarea ya no está".into());
            }
            if tasks::list_tasks(p).iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
                return if was_failed { Ok(Undo::Nothing) } else { Err("ya existe una tarea con ese nombre".into()) };
            }
            p.sys.create_task_from_xml(name, &src).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Container, Target::DirIfEmpty { path }) => {
            p.fs.create_dir_all(path).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Container, Target::KeyIfEmpty { hive, path }) => {
            p.reg.create_key(*hive, path).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        _ => Err("copia que no corresponde al elemento".into()),
    }
}

fn read_tree(p: &Platform, path: &str) -> Result<RegTree, String> {
    let data = p.fs.read_file(path, 256 << 20).ok_or("la copia del registro ya no está")?;
    serde_json::from_slice(&data).map_err(|e| format!("copia del registro dañada: {e}"))
}

/// Devuelve todo a su sitio, en orden inverso al que se quitó.
pub fn restore(p: &Platform, id: &str) -> Result<RestoreReport> {
    let dir = record_dir(p, id)?;
    let mut m = load(p, &dir)?;
    if m.permanent {
        bail!("Se borró definitivamente: no hay copia que restaurar.");
    }
    let mut rep = RestoreReport::default();
    for i in (0..m.entries.len()).rev() {
        if m.entries[i].status == ItemStatus::Restored {
            continue;
        }
        match restore_one(p, &dir, &m.entries[i]) {
            Ok(Undo::Nothing) => {}
            Ok(Undo::Restored { reboot }) => {
                m.entries[i].status = ItemStatus::Restored;
                rep.restored += 1;
                rep.needs_reboot |= reboot;
            }
            Err(msg) => {
                rep.failed.push((m.entries[i].location.clone(), msg.clone()));
                m.entries[i].status = ItemStatus::RestoreFailed(msg);
            }
        }
        let _ = save(p, &dir, &m);
    }
    m.restored = rep.failed.is_empty();
    save(p, &dir, &m).context("no se pudo actualizar el registro de la cuarentena")?;
    if m.restored {
        // Las copias ya no hacen falta; el manifiesto queda como historial.
        for sub in ["files", "reg", "tasks"] {
            let _ = delete_path(p, &winpath::join(&dir, sub));
        }
    }
    Ok(rep)
}

// ================================================================== Listar y vaciar

/// Entradas de la cuarentena, la más reciente primero.
pub fn list(p: &Platform) -> Vec<Record> {
    if p.dirs.quarantine.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Record> = p
        .fs
        .list_dir(&p.dirs.quarantine)
        .into_iter()
        .filter(|e| e.is_dir && !e.is_link && valid_id(&e.name))
        .filter_map(|e| load(p, &e.path).ok())
        .map(|m| m.record())
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Vacía una entrada: lo que había en ella se borra para siempre. Devuelve los bytes liberados.
pub fn delete(p: &Platform, id: &str) -> Result<u64> {
    let dir = record_dir(p, id)?;
    if !p.fs.exists(&dir) {
        bail!("no existe la entrada {id} en la cuarentena");
    }
    let bytes = p.fs.dir_size(&dir);
    delete_path(p, &dir).with_context(|| format!("no se pudo vaciar {dir}"))?;
    Ok(bytes)
}

/// Vacía las entradas con más de `days` días, salvo las que guardan cosas del usuario: esas
/// solo se vacían a mano. Devuelve los bytes liberados.
pub fn purge_older_than(p: &Platform, days: u32) -> Result<u64> {
    let cutoff = Utc::now() - chrono::Duration::days(i64::from(days));
    let mut total = 0;
    for r in list(p) {
        // Si una restauración falló, se conserva: quizá se quiera reintentar.
        let restore_failed = r.items.iter().any(|i| matches!(i.status, ItemStatus::RestoreFailed(_)));
        if r.created <= cutoff && !restore_failed && !r.personal {
            total += delete(p, &r.id)?;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests;
