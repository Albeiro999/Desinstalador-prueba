//! Cuarentena: los restos no se borran, se mueven aquí y se pueden devolver.
//!
//! Estructura de cada entrada: `<quarantine>\<id>\manifest.json`, `files\<n>\<nombre>`
//! (archivos y carpetas movidos), `reg\<n>.json` (claves exportadas) y `tasks\<n>.xml`.
//!
//! El manifiesto se escribe ANTES de cada paso (como «interrumpido»): si el equipo se apaga
//! a medias, lo que se llegó a mover queda anotado y se puede restaurar. Antes de tocar nada,
//! y también antes de devolverlo, se vuelven a comprobar las reglas de seguridad.
//!
//! Raíz trabaja con permisos de administrador, así que aquí no se cree nada que haya podido
//! escribir otro: la carpeta solo la tocan los administradores, lo que ponga otra cuenta se
//! ignora y las rutas guardadas no pueden salir de su entrada.

use std::cell::Cell;
use std::cmp::Reverse;
use std::hash::{BuildHasher, Hasher};
use std::io;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::platform::{Platform, REG_EXPAND_SZ, RegValue};
use crate::{history, safety, scan, tasks, winpath};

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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// Pasó de los días que se guarda: cuándo se avisó. Se vacía sola a partir de un día
    /// después, para que dé tiempo a devolverla.
    #[serde(default)]
    pub expiry_notice: Option<DateTime<Utc>>,
    /// No se puede leer qué es (un corte de luz a medias, el disco): sus archivos siguen ahí.
    #[serde(default)]
    pub damaged: bool,
    /// La guardó otra cuenta de este equipo: sus días los decide ella, desde aquí no se vacía sola.
    #[serde(default)]
    pub other_account: bool,
}

impl Record {
    /// Cuándo se avisó de que caducaba. No vale un aviso de cuando se guardaban menos días, ni uno
    /// que está por llegar (el reloj del equipo estaba mal).
    pub fn warned(&self, days: u32, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.expiry_notice.filter(|at| *at >= self.created + chrono::Duration::days(i64::from(days)) && *at <= now)
    }

    /// Lo que no se pudo quitar, y por qué.
    pub fn failed(&self) -> Vec<(&str, &str)> {
        self.items.iter().filter_map(|i| if let ItemStatus::Failed(why) = &i.status { Some((i.location.as_str(), why.as_str())) } else { None }).collect()
    }

    /// Cuánto estaba en uso: Windows lo quita al reiniciar.
    pub fn at_restart(&self) -> usize {
        self.items.iter().filter(|i| i.status == ItemStatus::PendingReboot).count()
    }

    /// ¿Se empezó a devolver y no se acabó?
    pub fn half_restored(&self) -> bool {
        !self.restored && self.items.iter().any(|i| matches!(i.status, ItemStatus::Restored | ItemStatus::RestoreFailed(_)))
    }

    /// Desde cuándo se vacía al abrir Raíz, si ya se avisó y aún se puede devolver.
    pub fn leaves(&self, days: u32, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let stays = self.restored || self.permanent || self.personal || self.damaged || self.other_account || self.half_restored();
        self.warned(days, now).filter(|_| !stays).map(|at| at + chrono::Duration::hours(NOTICE_HOURS))
    }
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
const INTERRUPTED: &str = "se interrumpió a medias";
const IN_USE: &str = "lo tiene abierto otro programa";
const GONE_COPY: &str = "la copia ya no está";
const NEWER_VALUE: &str = "ahora tiene otro valor más nuevo; no se toca";
const NEWER_RAIZ: &str = "lo escribió una versión más nueva de Raíz: ";
const OCCUPIED: &str = "ya hay algo en ese sitio";
const NEEDS_REBOOT: &str = "aún no se ha borrado: reinicia el equipo y vuelve a intentarlo";
const OTHER_ACCOUNT: &str = "lo quitó otra cuenta de este equipo: hay que devolverlo desde ella";
/// Una sobra que, al ir a quitarla, ya no lo era.
pub(crate) const CAME_BACK: &str = "ha vuelto: ya no es una sobra";
const HAS_PROGRAM: &str = "contiene un programa instalado: ";
const OF_PROGRAM: &str = "es de un programa instalado: ";
const NO_COPY: &str = "no se pudo guardar la copia: ";
/// Pasa en un Windows sin `ProgramData`, o con las variables de entorno borradas.
pub(crate) const NO_STORE: &str = "Windows no dice dónde está su carpeta ProgramData, y ahí es donde Raíz guarda las cosas";
const NOT_KEPT: &str = "eso ya no está guardado";
const NOT_NOTED: &str = "no se pudo apuntar, así que no se ha tocado";
/// Lo que se avisa antes de vaciar algo caducado.
const NOTICE_HOURS: i64 = 24;

/// Motivos de fallo que ve el usuario, en sus dos idiomas. Los que acaban en «: » llevan
/// detrás el detalle.
pub(crate) const REASONS: &[(&str, &str)] = &[
    (INTERRUPTED, "it was interrupted halfway"),
    (IN_USE, "another program has it open"),
    (GONE_COPY, "the copy is gone"),
    (OCCUPIED, "there is already something in that place"),
    (NEEDS_REBOOT, "it is not deleted yet: restart the PC and try again"),
    (OTHER_ACCOUNT, "another account on this PC removed it: put it back from that account"),
    (CAME_BACK, "it is back: no longer a leftover"),
    (HAS_PROGRAM, "it contains an installed program: "),
    (OF_PROGRAM, "it belongs to an installed program: "),
    (NO_COPY, "the copy could not be saved: "),
    (NO_STORE, "Windows does not say where its ProgramData folder is, and that is where Raíz keeps things"),
    (NOT_KEPT, "that is no longer kept"),
    (NOT_NOTED, "it could not be written down, so it was left alone"),
    ("no hay nada guardado con ese código: ", "nothing is kept under that code: "),
    ("se borró para siempre: no hay copia", "it was deleted for good: there is no copy"),
    ("no se pudo crear la carpeta ", "could not create the folder "),
    ("no se pudo escribir en ", "could not write to "),
    ("no se pudo leer ", "could not read "),
    ("no se pudo vaciar ", "could not empty "),
    ("no se pudo apuntar lo que se ha devuelto", "what was put back could not be written down"),
    ("apunte dañado: ", "damaged record: "),
    ("no lo escribió Raíz: ", "not written by Raíz: "),
    ("es de Windows: nunca se toca", "part of Windows: never touched"),
    ("solo se tocan entradas del PATH", "only PATH entries are touched"),
    ("clave demasiado grande para copiarla con seguridad", "key too large to copy safely"),
    ("contiene un enlace o un archivo en la nube: ", "it contains a link or a cloud file: "),
    (NEWER_VALUE, "it has a newer value now; left alone"),
    (NEWER_RAIZ, "a newer version of Raíz wrote it: "),
    ("ya existe un servicio con ese nombre", "a service with that name already exists"),
    ("ya existe una tarea con ese nombre", "a task with that name already exists"),
    ("copia dañada", "damaged copy"),
];
const WINDOWS_ONLY: &str = "es de Windows: nunca se toca";
/// Una clave más grande que esto no se exporta (y por tanto no se toca).
const MAX_KEYS: usize = 20_000;
const MAX_TASK_BYTES: usize = 4 << 20;

// ================================================================== Manifiesto

/// Copia de una clave del registro con todo lo que cuelga de ella.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct RegTree {
    #[serde(default)]
    pub(crate) values: Vec<RegValue>,
    #[serde(default)]
    pub(crate) subkeys: Vec<(String, RegTree)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Backup {
    /// Sin copia (borrado definitivo, o no se llegó a tocar).
    None,
    /// Movido a `stored` (relativo a la carpeta de la entrada). `copied`: no se pudo mover
    /// tal cual y se guardó una copia; al devolverla también se copia, para que tome los
    /// permisos de su sitio.
    Moved {
        stored: String,
        #[serde(default)]
        copied: bool,
    },
    Key { stored: String },
    Value { value: RegValue },
    /// Posición que ocupaba en el PATH. `removed`: cada trozo quitado, tal como estaba escrito,
    /// con su sitio, para devolver el valor idéntico.
    PathEntry {
        index: usize,
        #[serde(default)]
        removed: Vec<(usize, String)>,
    },
    Service { stored: String },
    Task { stored: String },
    /// Tarea con contraseña guardada: no se podría volver a crear, así que solo se desactiva.
    TaskOff,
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
    /// Lo que haya en el destino es suyo (se quitó o se devolvió a medias): se completa lo que
    /// falte.
    #[serde(default)]
    merging: bool,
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
    /// De quién es lo de `HKCU`: solo se devuelve a la misma cuenta.
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    expiry_notice: Option<DateTime<Utc>>,
}

impl Manifest {
    fn record(&self) -> Record {
        // Sigue guardado: lo quitado, lo que no se pudo devolver y lo que se quitó a medias (de
        // eso, parte puede estar ya solo en la copia).
        let kept = |e: &Entry| match &e.status {
            ItemStatus::Done | ItemStatus::PendingReboot | ItemStatus::RestoreFailed(_) => true,
            ItemStatus::Failed(why) => matches!(e.backup, Backup::Moved { copied, .. } if copied || why == INTERRUPTED),
            ItemStatus::Restored => false,
        };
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
            bytes: self.entries.iter().filter(|e| kept(e)).map(|e| e.size).sum(),
            restored: self.restored,
            personal: self.entries.iter().any(|e| e.personal && kept(e)),
            expiry_notice: self.expiry_notice,
            damaged: false,
            other_account: false,
        }
    }

    /// ¿Es de la cuenta que tiene Raíz abierto? Si no se sabe, sí.
    fn is_own(&self, p: &Platform) -> bool {
        match (&self.user, p.sys.user_sid()) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
            _ => true,
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn record_dir(p: &Platform, id: &str) -> Result<String> {
    if !valid_id(id) {
        bail!("no hay nada guardado con ese código: {id}");
    }
    if p.dirs.quarantine.is_empty() {
        bail!(NO_STORE);
    }
    Ok(winpath::join(&p.dirs.quarantine, id))
}

/// Carpeta de Raíz para todos los usuarios: la cuarentena, el historial y el candado.
pub(crate) fn store_dir(p: &Platform) -> Option<String> {
    winpath::parent(&p.dirs.quarantine)
}

/// Crea la carpeta de Raíz (o le devuelve sus permisos) para que solo la toquen los
/// administradores.
pub(crate) fn secure_store(p: &Platform) -> io::Result<()> {
    match store_dir(p) {
        Some(d) => p.fs.create_private_dir(&d),
        None => Err(io::ErrorKind::NotFound.into()),
    }
}

/// Crea la carpeta de una entrada nueva. El nombre lleva una parte al azar y no puede existir:
/// dos copias de Raíz nunca acaban en la misma.
fn new_entry(p: &Platform) -> io::Result<(String, String)> {
    let base = Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..20 {
        let random = std::collections::hash_map::RandomState::new().build_hasher().finish() as u16;
        let id = format!("{base}-{random:04x}");
        let dir = winpath::join(&p.dirs.quarantine, &id);
        match p.fs.create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

fn save(p: &Platform, dir: &str, m: &Manifest) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(m).map_err(io::Error::other)?;
    p.fs.write_atomic(&winpath::join(dir, MANIFEST), &data)
}

fn load(p: &Platform, dir: &str) -> Result<Manifest> {
    let path = winpath::join(dir, MANIFEST);
    if !p.fs.is_trusted(dir) || !p.fs.is_trusted(&path) {
        bail!("no lo escribió Raíz: {path}");
    }
    let data = p.fs.read_file(&path, 64 << 20).with_context(|| format!("no se pudo leer {path}"))?;
    let m: Manifest = serde_json::from_slice(&data).with_context(|| format!("apunte dañado: {path}"))?;
    // Lo de una versión más nueva no se toca: al guardarlo se perdería lo que aquí no se entiende.
    if m.version > MANIFEST_VERSION {
        bail!("{NEWER_RAIZ}{path}");
    }
    Ok(m)
}

/// Ruta de una copia guardada. Solo vale dentro de las carpetas de su propia entrada.
fn stored_path(dir: &str, rel: &str) -> Result<String, String> {
    let mut parts = rel.split('\\');
    let ok = matches!(parts.next(), Some("files" | "reg" | "tasks"))
        && parts.clone().count() > 0
        && parts.all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains([':', '/']));
    if ok { Ok(winpath::join(dir, rel)) } else { Err("copia dañada".into()) }
}

// ================================================================== Registro

pub(crate) fn export_key(p: &Platform, hive: Hive, path: &str) -> Result<RegTree, String> {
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

/// Vuelve a crear la clave. Los valores que ya existan (más nuevos) no se pisan. `true`: había
/// alguno distinto, así que la copia todavía hace falta.
pub(crate) fn import_key(p: &Platform, hive: Hive, path: &str, t: &RegTree) -> io::Result<bool> {
    p.reg.create_key(hive, path)?;
    let mut newer = false;
    for v in &t.values {
        match p.reg.value(hive, path, &v.name) {
            None => p.reg.set_value(hive, path, v)?,
            Some(now) => newer |= now.kind != v.kind || now.data != v.data,
        }
    }
    for (name, child) in &t.subkeys {
        newer |= import_key(p, hive, &format!(r"{path}\{name}"), child)?;
    }
    Ok(newer)
}

fn service_key(name: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{name}")
}

/// Valor de cadena con la misma clase (REG_SZ o REG_EXPAND_SZ) que `like`.
fn string_value(like: &RegValue, data: &str) -> RegValue {
    if like.kind == REG_EXPAND_SZ { RegValue::expand_sz(&like.name, data) } else { RegValue::sz(&like.name, data) }
}

// ================================================================== Archivos

/// Nombre de un archivo mientras se está devolviendo copiándolo.
const COPYING: &str = "~raiz-devolviendo.tmp";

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
    // Si no se puede ver todo lo que hay, no hay copia: después se borraría el original.
    for e in p.fs.try_list_dir(from)? {
        copy_tree(p, &e.path, &winpath::join(to, &e.name))?;
    }
    Ok(())
}

/// Solo los administradores pueden cambiar lo que hay aquí: Windows puede borrarlo al
/// reiniciar sin que nadie haya puesto otra cosa en su lugar.
pub(crate) fn admin_only(p: &Platform, path: &str) -> bool {
    let d = &p.dirs;
    let store = store_dir(p).unwrap_or_default();
    [&d.program_files, &d.program_files_x86, &store].iter().any(|r| !r.is_empty() && winpath::is_strictly_within(path, r))
}

fn in_use() -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, IN_USE)
}

/// Quita cosas de su sitio para siempre. Lo que no se deja borrar (una biblioteca cargada) se
/// aparta dentro de la entrada, donde solo llegan los administradores.
struct Remover<'a> {
    p: &'a Platform,
    /// Carpeta de la entrada de la cuarentena.
    dir: &'a str,
    aside: Cell<usize>,
}

impl<'a> Remover<'a> {
    fn new(p: &'a Platform, dir: &'a str) -> Self {
        Self { p, dir, aside: Cell::new(0) }
    }

    /// `Ok(true)`: se borrará al reiniciar.
    fn file(&self, path: &str) -> io::Result<bool> {
        let fs = &self.p.fs;
        if fs.remove_file(path).is_ok() {
            return Ok(false);
        }
        // Windows no deja borrar un programa o una biblioteca en marcha, pero sí moverlos.
        let folder = winpath::join(self.dir, "en-uso");
        if !winpath::is_within(path, &folder) && fs.create_dir_all(&folder).is_ok() {
            for _ in 0..1000 {
                self.aside.set(self.aside.get() + 1);
                let to = winpath::join(&folder, &self.aside.get().to_string());
                if fs.exists(&to) {
                    continue;
                }
                if fs.rename(path, &to).is_ok() {
                    let _ = fs.delete_on_reboot(&to);
                    return Ok(false);
                }
                break;
            }
        }
        if admin_only(self.p, path) { fs.delete_on_reboot(path).map(|()| true) } else { Err(in_use()) }
    }

    /// Un archivo o una carpeta entera. Sigue con lo demás aunque algo esté en uso.
    fn tree(&self, path: &str) -> io::Result<bool> {
        let fs = &self.p.fs;
        let Some(st) = fs.stat(path) else { return Ok(false) };
        if st.is_dir && st.is_link {
            // Una unión: se quita el enlace, nunca lo que hay detrás.
            return fs.remove_dir(path).map(|()| false);
        }
        if !st.is_dir {
            return self.file(path);
        }
        if fs.remove_dir_all(path).is_ok() && !fs.exists(path) {
            return Ok(false);
        }
        let mut pending = false;
        let mut failed = None;
        for e in fs.list_dir(path) {
            match self.tree(&e.path) {
                Ok(p) => pending |= p,
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        if fs.remove_dir(path).is_err() {
            if failed.is_none() && admin_only(self.p, path) {
                fs.delete_on_reboot(path)?;
                pending = true;
            } else {
                failed = failed.or_else(|| Some(in_use()));
            }
        }
        failed.map_or(Ok(pending), Err)
    }
}

/// Copia a su sitio solo lo que falte: nunca pisa nada. `true`: algo de lo que ya había allí
/// no es igual que lo guardado, así que la copia todavía hace falta.
pub(crate) fn copy_missing(p: &Platform, from: &str, to: &str) -> io::Result<bool> {
    let st = p.fs.stat(from).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, GONE_COPY))?;
    if st.is_link {
        return Err(io::Error::new(io::ErrorKind::Unsupported, format!("contiene un enlace o un archivo en la nube: {from}")));
    }
    if !st.is_dir {
        if let Some(now) = p.fs.stat(to) {
            // La copia conserva la fecha: con el mismo tamaño y fecha es el mismo archivo.
            return Ok(!is_ignorable(&st.name) && (now.is_dir || now.size != st.size || now.modified != st.modified));
        }
        // Se copia con otro nombre y se renombra: en su sitio nunca queda un archivo a medias.
        let Some(parent) = winpath::parent(to) else { return Err(io::ErrorKind::InvalidInput.into()) };
        let tmp = winpath::join(&parent, COPYING);
        let _ = p.fs.remove_file(&tmp);
        return p.fs.copy_file(from, &tmp).and_then(|()| p.fs.rename(&tmp, to)).map(|()| false).inspect_err(|_| {
            let _ = p.fs.remove_file(&tmp);
        });
    }
    p.fs.create_dir_all(to)?;
    let mut differs = false;
    for e in p.fs.try_list_dir(from)? {
        differs |= copy_missing(p, &e.path, &winpath::join(to, &e.name))?;
    }
    Ok(differs)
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
            .flat_map(|o| scan::needed_dirs(p, o).into_iter().map(|d| (winpath::norm(&d), o.name.clone())))
            .collect();
        let other_keys =
            others.iter().map(|o| (crate::names::NameKeys::new(o.search_name(), o.publisher.as_deref()), o.name.clone())).collect();
        Self { p, other_dirs, other_keys, others }
    }

    fn check(&self, t: &Target) -> Result<(), String> {
        match t {
            Target::Path { path, .. } | Target::DirIfEmpty { path } => {
                if winpath::depth(path) < 2 || safety::is_protected_path(self.p, path) {
                    return Err(WINDOWS_ONLY.into());
                }
                let n = winpath::norm(path);
                if let Some((_, name)) = self.other_dirs.iter().find(|(od, _)| winpath::within_norm(od, &n)) {
                    return Err(format!("{HAS_PROGRAM}{name}"));
                }
                if let Some(name) = safety::contains_other_program(self.p, path, &self.other_keys, &self.other_dirs) {
                    return Err(format!("{HAS_PROGRAM}{name}"));
                }
                Ok(())
            }
            Target::RegKey { hive, path } => {
                if safety::is_protected_key(*hive, path) {
                    return Err(WINDOWS_ONLY.into());
                }
                let foreign = self.others.iter().find(|o| {
                    o.registry_key.as_ref().is_some_and(|k| k.hive == *hive && k.path.eq_ignore_ascii_case(path))
                });
                match foreign {
                    Some(o) => Err(format!("{OF_PROGRAM}{}", o.name)),
                    None => Ok(()),
                }
            }
            Target::KeyIfEmpty { path, .. } => {
                let lower = path.to_lowercase();
                let parts = lower.split('\\').filter(|s| !s.is_empty()).count();
                if parts < 2 || lower.contains(r"\microsoft") || lower.starts_with("microsoft") {
                    return Err(WINDOWS_ONLY.into());
                }
                Ok(())
            }
            Target::RegValue { path, .. } => {
                let lower = path.to_lowercase();
                if lower == "environment" || lower.ends_with(r"session manager\environment") {
                    return Err("solo se tocan entradas del PATH".into());
                }
                Ok(())
            }
            Target::PathEntry { name, .. } => {
                if name.eq_ignore_ascii_case("path") { Ok(()) } else { Err("solo se tocan entradas del PATH".into()) }
            }
            Target::Service { name } => {
                if name.trim().is_empty() || name.contains('\\') {
                    return Err(WINDOWS_ONLY.into());
                }
                let key = service_key(name);
                let image = self.p.reg.string(Hive::LocalMachine, &key, "ImagePath").unwrap_or_default();
                let image = scan::service_image(self.p, &image);
                let dll = self.p.reg.string(Hive::LocalMachine, &format!(r"{key}\Parameters"), "ServiceDll").unwrap_or_default();
                let windows = &self.p.dirs.windows;
                let in_windows = |s: &str| !windows.is_empty() && !s.is_empty() && winpath::is_within(&self.p.expand(s), windows);
                // Un servicio cuyo programa es de Windows (svchost sin DLL propia) no se toca.
                if in_windows(&image) && (dll.is_empty() || in_windows(&dll)) {
                    return Err(WINDOWS_ONLY.into());
                }
                Ok(())
            }
            Target::Task { name } => {
                let lower = name.to_lowercase();
                if lower.starts_with(r"\microsoft\") || name.contains("..") {
                    return Err(WINDOWS_ONLY.into());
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

fn io_status(r: io::Result<bool>) -> ItemStatus {
    match r {
        Ok(false) => ItemStatus::Done,
        Ok(true) => ItemStatus::PendingReboot,
        Err(e) => ItemStatus::Failed(e.to_string()),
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
            merging: false,
        });
        self.save()
    }

    /// El resultado del último paso. Se escribe en disco con el paso siguiente: si se va la
    /// luz antes, consta como interrumpido y se puede devolver igual.
    fn finish(&mut self, status: ItemStatus) {
        if let Some(e) = self.m.entries.last_mut() {
            e.status = status;
        }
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
            merging: false,
        });
    }

    fn sub(&self, folder: &str, n: usize, ext: &str) -> (String, String) {
        let rel = format!(r"{folder}\{n}{ext}");
        (rel.clone(), winpath::join(&self.dir, &rel))
    }

    fn write_artifact(&self, folder: &str, abs: &str, data: &[u8]) -> io::Result<()> {
        self.p.fs.create_dir_all(&winpath::join(&self.dir, folder))?;
        // Asegurada en el disco: justo después se borra el original.
        self.p.fs.write_atomic(abs, data)
    }

    /// Se lleva un archivo o una carpeta a lo guardado.
    fn keep(&mut self, n: usize, it: &Leftover, path: &str, size: u64) {
        let p = self.p;
        let name = winpath::file_name(path);
        let rel = format!(r"files\{n}\{}", if name.is_empty() { "item".to_string() } else { name });
        let abs = winpath::join(&self.dir, &rel);
        if let Err(e) = p.fs.create_dir_all(&winpath::join(&self.dir, &format!(r"files\{n}"))) {
            return self.note(it, ItemStatus::Failed(format!("{NO_COPY}{e}")));
        }
        if !self.begin(it, size, Backup::Moved { stored: rel.clone(), copied: false }) {
            return;
        }
        if p.fs.rename(path, &abs).is_ok() {
            return self.finish(ItemStatus::Done);
        }
        // Otra unidad, o algo de dentro en uso: se copia entero y luego se quita.
        if let Err(e) = copy_tree(p, path, &abs) {
            let _ = p.fs.remove_dir_all(&winpath::join(&self.dir, &format!(r"files\{n}")));
            return self.finish(ItemStatus::Failed(e.to_string()));
        }
        if let Some(e) = self.m.entries.last_mut() {
            e.backup = Backup::Moved { stored: rel, copied: true };
        }
        if self.save() {
            let status = io_status(Remover::new(p, &self.dir).tree(path));
            self.finish(status);
        }
    }

    fn remove(&mut self, n: usize, it: &Leftover) {
        let p = self.p;
        let permanent = self.m.permanent;
        match &it.target {
            Target::Path { path, is_dir } => {
                let Some(st) = p.fs.stat(path) else {
                    return self.note(it, ItemStatus::Done);
                };
                let size = if *is_dir || st.is_dir { p.fs.dir_size(path) } else { st.size };
                if permanent {
                    if self.begin(it, size, Backup::None) {
                        let status = io_status(Remover::new(p, &self.dir).tree(path));
                        self.finish(status);
                    }
                    return;
                }
                self.keep(n, it, path, size);
            }
            Target::DirIfEmpty { path } => {
                if !p.fs.exists(path) {
                    return;
                }
                let children = p.fs.list_dir(path);
                if children.iter().any(|c| !is_ignorable(&c.name)) {
                    return; // Tiene más cosas: se conserva (no es un error).
                }
                // Con un desktop.ini (el icono o el nombre que le puso alguien) no está vacía del
                // todo: se guarda entera, para que vuelva igual.
                if !permanent && !children.is_empty() {
                    return self.keep(n, it, path, children.iter().map(|c| c.size).sum());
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
                // Si no se puede leer lo de dentro, no se sabe si está vacía.
                if !p.reg.key_exists(*hive, path)
                    || !p.reg.try_subkeys(*hive, path).is_ok_and(|k| k.is_empty())
                    || !p.reg.try_values(*hive, path).is_ok_and(|v| v.is_empty())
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
                        return self.note(it, ItemStatus::Failed(format!("{NO_COPY}{e}")));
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
                let removed = parts.iter().enumerate().filter(|(_, x)| same(x)).map(|(i, x)| (i, x.to_string())).collect();
                let backup = if permanent { Backup::None } else { Backup::PathEntry { index, removed } };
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
                        return self.note(it, ItemStatus::Failed(format!("{NO_COPY}{e}")));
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
                if info.stored_password && !permanent {
                    if !info.enabled {
                        // Ya estaba apagada: al devolver tiene que seguir así.
                        return self.note(it, ItemStatus::Done);
                    }
                    if self.begin(it, 0, Backup::TaskOff) {
                        self.finish(io_status(p.sys.set_task_enabled(&info.name, false).map(|_| false)));
                    }
                    return;
                }
                let backup = if permanent {
                    Backup::None
                } else {
                    let Some(xml) = p.fs.read_file(&info.file, MAX_TASK_BYTES) else {
                        return self.note(it, ItemStatus::Failed(format!("{NO_COPY}{}", info.file)));
                    };
                    let (rel, abs) = self.sub("tasks", n, ".xml");
                    if let Err(e) = self.write_artifact("tasks", &abs, &xml) {
                        return self.note(it, ItemStatus::Failed(format!("{NO_COPY}{e}")));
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
    if p.dirs.quarantine.is_empty() {
        bail!(NO_STORE);
    }
    secure_store(p).and_then(|()| p.fs.create_dir_all(&p.dirs.quarantine)).with_context(|| format!("no se pudo crear la carpeta {}", p.dirs.quarantine))?;
    let (id, dir) = new_entry(p).with_context(|| format!("no se pudo escribir en {}", p.dirs.quarantine))?;
    let m = Manifest {
        version: MANIFEST_VERSION,
        id,
        program_name: name.to_string(),
        created: Utc::now(),
        permanent,
        entries: Vec::new(),
        restored: false,
        user: p.sys.user_sid(),
        expiry_notice: None,
    };
    save(p, &dir, &m).with_context(|| format!("no se pudo escribir en {dir}"))?;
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
                status: ItemStatus::Failed(NOT_NOTED.into()),
                backup: Backup::None,
                personal: false,
                merging: false,
            });
            continue;
        }
        match guard.check(&it.target) {
            Err(why) => run.note(it, ItemStatus::Failed(why)),
            Ok(()) => run.remove(n, it),
        }
    }
    run.save();
    Ok(run.m.record())
}

// ================================================================== Restaurar

enum Undo {
    Nothing,
    Restored { reboot: bool },
}

/// `starting` se llama justo antes de cambiar algo (`true`: rellenando el destino), para que
/// quede anotado si se va la luz.
fn restore_one(p: &Platform, guard: &Guard, dir: &str, e: &Entry, same_user: bool, starting: &mut dyn FnMut(bool)) -> Result<Undo, String> {
    let was_failed = matches!(e.status, ItemStatus::Failed(_));
    let stored_abs = |rel: &str| stored_path(dir, rel);
    if e.backup == Backup::None {
        return Ok(Undo::Nothing);
    }
    guard.check(&e.target)?;
    if !same_user && e.target.hive() == Some(Hive::CurrentUser) {
        return Err(OTHER_ACCOUNT.into());
    }
    match (&e.backup, &e.target) {
        (Backup::Moved { stored, copied }, Target::Path { path, .. } | Target::DirIfEmpty { path }) => {
            let src = stored_abs(stored)?;
            if !p.fs.exists(&src) {
                // Ya no hay copia que perder. Si en el sitio hay algo, es que se devolvió y no se
                // pudo anotar (un corte de luz, el disco lleno).
                if p.fs.exists(path) {
                    return Ok(if was_failed { Undo::Nothing } else { Undo::Restored { reboot: false } });
                }
                return if was_failed { Ok(Undo::Nothing) } else { Err(GONE_COPY.into()) };
            }
            let taken = p.fs.exists(path);
            if taken && e.status == ItemStatus::PendingReboot {
                return Err(NEEDS_REBOOT.into());
            }
            // Si se quedó a medias (algo estaba en uso), se completa lo que falte. Y a una carpeta que
            // estaba vacía le basta con su desktop.ini, aunque alguien la haya vuelto a crear.
            if taken && !e.merging && !matches!(e.target, Target::DirIfEmpty { .. }) {
                return Err(OCCUPIED.into());
            }
            if let Some(parent) = winpath::parent(path) {
                p.fs.create_dir_all(&parent).map_err(|e| e.to_string())?;
            }
            // Lo que se movió conserva sus permisos y vuelve tal cual; lo que se copió toma
            // los de su sitio.
            starting(false);
            if *copied || p.fs.rename(&src, path).is_err() {
                starting(true);
                if copy_missing(p, &src, path).map_err(|e| e.to_string())? {
                    return Err(OCCUPIED.into());
                }
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Key { stored }, Target::RegKey { hive, path }) => {
            let tree = read_tree(p, &stored_abs(stored)?)?;
            starting(false);
            if import_key(p, *hive, path, &tree).map_err(|e| e.to_string())? {
                return Err(NEWER_VALUE.into());
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Service { stored }, Target::Service { name }) => {
            let tree = read_tree(p, &stored_abs(stored)?)?;
            let key = service_key(name);
            // Uno idéntico es el nuestro, devuelto sin que se pudiera anotar; salvo si aún está
            // pendiente de borrarse.
            let ours = || e.status != ItemStatus::PendingReboot && export_key(p, Hive::LocalMachine, &key).is_ok_and(|now| now == tree);
            if p.reg.key_exists(Hive::LocalMachine, &key) && !e.merging && !ours() {
                return Err("ya existe un servicio con ese nombre".into());
            }
            starting(true);
            if import_key(p, Hive::LocalMachine, &service_key(name), &tree).map_err(|e| e.to_string())? {
                return Err(NEWER_VALUE.into());
            }
            // Windows carga los servicios del registro al arrancar.
            Ok(Undo::Restored { reboot: true })
        }
        (Backup::Value { value }, Target::RegValue { hive, path, .. }) => {
            match p.reg.value(*hive, path, &value.name) {
                Some(now) if now == *value => {}
                Some(_) => return Err(NEWER_VALUE.into()),
                None => {
                    starting(false);
                    p.reg.set_value(*hive, path, value).map_err(|e| e.to_string())?;
                }
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::PathEntry { index, removed }, Target::PathEntry { hive, path, name, entry }) => {
            let v = p.reg.value(*hive, path, name).unwrap_or_else(|| RegValue::expand_sz(name, ""));
            let current = v.as_string().unwrap_or_default();
            let want = winpath::norm(&p.expand(entry));
            // Los huecos («;;» o «;» al final) se conservan: cuentan para la posición y para dejarlo igual.
            let mut parts: Vec<String> = if current.is_empty() { Vec::new() } else { current.split(';').map(str::to_string).collect() };
            if !parts.iter().any(|x| !x.trim().is_empty() && winpath::norm(&p.expand(x.trim())) == want) {
                // Los manifiestos sin `removed` solo sabían la primera posición.
                let fallback = [(*index, entry.clone())];
                for (i, text) in if removed.is_empty() { &fallback[..] } else { removed.as_slice() } {
                    parts.insert((*i).min(parts.len()), text.clone());
                }
                starting(false);
                p.reg.set_value(*hive, path, &string_value(&v, &parts.join(";"))).map_err(|e| e.to_string())?;
            }
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Task { stored }, Target::Task { name }) => {
            let src = stored_abs(stored)?;
            if !p.fs.exists(&src) {
                return Err(GONE_COPY.into());
            }
            if tasks::list_tasks(p).iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
                // La crea Windows de una vez: si ya se había pedido, es esta.
                if e.merging {
                    return Ok(Undo::Restored { reboot: false });
                }
                return if was_failed { Ok(Undo::Nothing) } else { Err("ya existe una tarea con ese nombre".into()) };
            }
            starting(true);
            p.sys.create_task_from_xml(name, &src).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::TaskOff, Target::Task { name }) => {
            starting(false);
            p.sys.set_task_enabled(name, true).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Container, Target::DirIfEmpty { path }) => {
            starting(false);
            p.fs.create_dir_all(path).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        (Backup::Container, Target::KeyIfEmpty { hive, path }) => {
            starting(false);
            p.reg.create_key(*hive, path).map_err(|e| e.to_string())?;
            Ok(Undo::Restored { reboot: false })
        }
        _ => Err("copia dañada".into()),
    }
}

fn read_tree(p: &Platform, path: &str) -> Result<RegTree, String> {
    let data = p.fs.read_file(path, 256 << 20).ok_or(GONE_COPY)?;
    serde_json::from_slice(&data).map_err(|_| "copia dañada".to_string())
}

/// Devuelve todo a su sitio, en orden inverso al que se quitó.
pub fn restore(p: &Platform, id: &str) -> Result<RestoreReport> {
    let dir = record_dir(p, id)?;
    let mut m = load(p, &dir)?;
    if m.permanent {
        bail!("se borró para siempre: no hay copia");
    }
    let same_user = m.is_own(p);
    let guard = Guard::new(p, &[]);
    let mut rep = RestoreReport::default();
    for i in (0..m.entries.len()).rev() {
        if m.entries[i].status == ItemStatus::Restored {
            continue;
        }
        // Se quitó a medias: lo que sigue en el sitio es suyo. Se anota en la entrada porque, si
        // esta devolución falla, el estado deja de decirlo.
        if matches!(m.entries[i].status, ItemStatus::Failed(_)) && matches!(m.entries[i].backup, Backup::Moved { copied: true, .. } | Backup::Service { .. }) {
            m.entries[i].merging = true;
        }
        let entry = m.entries[i].clone();
        let mut starting = |merging: bool| {
            m.entries[i].status = ItemStatus::RestoreFailed(INTERRUPTED.into());
            m.entries[i].merging |= merging;
            let _ = save(p, &dir, &m);
        };
        match restore_one(p, &guard, &dir, &entry, same_user, &mut starting) {
            Ok(Undo::Nothing) => {}
            Ok(Undo::Restored { reboot }) => {
                m.entries[i].status = ItemStatus::Restored;
                rep.restored += 1;
                rep.needs_reboot |= reboot;
            }
            Err(msg) => {
                // Si Windows no llegó a crear la tarea, una con ese nombre no sería la nuestra.
                if matches!(entry.target, Target::Task { .. }) {
                    m.entries[i].merging = false;
                }
                rep.failed.push((m.entries[i].location.clone(), msg.clone()));
                m.entries[i].status = ItemStatus::RestoreFailed(msg);
            }
        }
        let _ = save(p, &dir, &m);
    }
    m.restored = rep.failed.is_empty();
    save(p, &dir, &m).context("no se pudo apuntar lo que se ha devuelto")?;
    if m.restored {
        // Las copias ya no hacen falta; el manifiesto queda como historial.
        let bin = Remover::new(p, &dir);
        for sub in ["files", "reg", "tasks"] {
            let _ = bin.tree(&winpath::join(&dir, sub));
        }
        // Que conste como devuelto aunque luego se vacíe la entrada.
        let _ = history::persist(p);
    }
    Ok(rep)
}

// ================================================================== Listar y vaciar

/// Entradas de la cuarentena, la más reciente primero. Las que haya puesto otra cuenta no
/// cuentan; las que no se pueden leer salen como dañadas, con lo que ocupan.
pub fn list(p: &Platform) -> Vec<Record> {
    if p.dirs.quarantine.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Record> = p
        .fs
        .list_dir(&p.dirs.quarantine)
        .into_iter()
        .filter(|e| e.is_dir && !e.is_link && valid_id(&e.name) && p.fs.is_trusted(&e.path))
        .filter_map(|e| match load(p, &e.path) {
            Ok(m) => Some(Record { other_account: !m.is_own(p), ..m.record() }),
            Err(_) => {
                let bytes = p.fs.dir_size(&e.path);
                let created = e.created.map(DateTime::<Utc>::from).unwrap_or_else(Utc::now);
                (bytes > 0).then(|| Record { id: e.name.clone(), created, bytes, damaged: true, ..Default::default() })
            }
        })
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Vacía una entrada: lo que había en ella se borra para siempre. Devuelve los bytes liberados.
pub fn delete(p: &Platform, id: &str) -> Result<u64> {
    let dir = record_dir(p, id)?;
    if !p.fs.exists(&dir) {
        bail!(NOT_KEPT);
    }
    let bytes = p.fs.dir_size(&dir);
    Remover::new(p, &dir).tree(&dir).with_context(|| format!("no se pudo vaciar {dir}"))?;
    Ok(bytes.saturating_sub(p.fs.dir_size(&dir)))
}

/// Lo que lleva guardado más de `days` días, salvo las cosas del usuario, lo que se empezó a
/// devolver y no se acabó, y lo dañado: eso solo se vacía a mano, una por una.
fn older_than(p: &Platform, days: u32, now: DateTime<Utc>) -> Vec<Record> {
    let limit = chrono::Duration::days(i64::from(days));
    list(p).into_iter().filter(|r| now - r.created >= limit && !r.personal && !r.damaged && !r.half_restored()).collect()
}

/// Vacía ahora lo que lleve más de `days` días. Devuelve los bytes liberados.
pub fn purge_older_than(p: &Platform, days: u32) -> Result<u64> {
    let mut total = 0;
    let mut failed = None;
    // Una que no se deje vaciar no detiene a las demás.
    for r in older_than(p, days, Utc::now()) {
        match delete(p, &r.id) {
            Ok(bytes) => total += bytes,
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    failed.map_or(Ok(total), Err)
}

/// Lo mismo, solo y sin prisas: la primera vez que ve algo caducado lo avisa, para que dé
/// tiempo a devolverlo, y lo vacía a partir de un día después. Lo de otra cuenta espera a que
/// Raíz se abra desde ella: puede querer guardarlo más días. Devuelve los bytes liberados.
pub fn expire(p: &Platform, days: u32, now: DateTime<Utc>) -> Result<u64> {
    let mut total = 0;
    let mut failed = None;
    for r in older_than(p, days, now).into_iter().filter(|r| !r.other_account) {
        let done = match r.warned(days, now) {
            Some(at) if now - at >= chrono::Duration::hours(NOTICE_HOURS) => delete(p, &r.id),
            Some(_) => Ok(0),
            None => notice(p, &r.id, now).map(|()| 0),
        };
        match done {
            Ok(bytes) => total += bytes,
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    failed.map_or(Ok(total), Err)
}

fn notice(p: &Platform, id: &str, now: DateTime<Utc>) -> Result<()> {
    let dir = record_dir(p, id)?;
    let mut m = load(p, &dir)?;
    m.expiry_notice = Some(now);
    save(p, &dir, &m).with_context(|| format!("no se pudo escribir en {dir}"))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod faults;
