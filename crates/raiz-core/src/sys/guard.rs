//! Cambiar archivos como administrador en carpetas donde escribe cualquiera.
//!
//! Raíz mueve y borra con permisos de administrador dentro de Temp, AppData o ProgramData. Un
//! programa sin permisos podría cambiar allí una carpeta por un enlace a otra (`C:\Windows`,
//! por ejemplo) justo entre que Raíz la mira y la toca. Por eso todo cambio pasa por [`pin`]:
//! sigue la ruta sin fiarse de los enlaces de otras cuentas, abre la carpeta de forma que nadie
//! pueda moverla ni cambiarla (ni a ella ni a las de encima) y comprueba con Windows que es la
//! que tenía que ser. Lo que no cuadra no se toca.

use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_NO_MORE_FILES, ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    COPY_FILE_COPY_SYMLINK, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo,
    FileIdBothDirectoryInfo, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetLongPathNameW, MoveFileExW, OPEN_EXISTING, READ_CONTROL,
};

use super::session::sid_text;
use super::windows::{Handle, from_wide, last_error, to_wide};

/// Dueño de los archivos de Windows.
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
/// Solo SYSTEM y los administradores, sin heredar los permisos de ProgramData.
const PRIVATE_SDDL: &str = "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.to_string())
}

/// Ruta para Windows tal cual está escrita: con `\\?\` no recorta puntos ni espacios finales
/// (`abc.` y `abc` son dos archivos distintos) ni tiene límite de longitud.
pub(super) fn exact(p: &str) -> PathBuf {
    let b = p.as_bytes();
    if p.starts_with(r"\\?\") {
        PathBuf::from(p)
    } else if let Some(rest) = p.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{rest}"))
    } else if b.len() >= 3 && b[1] == b':' && b[2] == b'\\' {
        PathBuf::from(format!(r"\\?\{p}"))
    } else {
        PathBuf::from(p)
    }
}

/// Como [`exact`], pero solo con `\\?\` si hace falta: con ese prefijo no todas las versiones
/// traducen los nombres cortos (`PROGRA~1`).
pub(super) fn plain(p: &str) -> PathBuf {
    let odd = p.len() >= 248 || p.split('\\').any(|s| s.ends_with(['.', ' ']) && s != "." && s != "..");
    if odd { exact(p) } else { PathBuf::from(p) }
}

/// Carpeta y nombre. La carpeta de `C:\x` es `C:\`.
pub(super) fn split(path: &str) -> Option<(&str, &str)> {
    let path = if path.len() > 3 { path.trim_end_matches('\\') } else { path };
    let i = path.rfind('\\')?;
    let name = &path[i + 1..];
    let parent = if i == 2 { &path[..3] } else { &path[..i] };
    (!name.is_empty() && !parent.is_empty()).then_some((parent, name))
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!(r"{dir}\{name}") }
}

/// Abre un archivo o carpeta sin seguirlo si es un enlace.
fn open(path: &str, access: u32, share: u32) -> io::Result<Handle> {
    let w = to_wide(exact(path));
    // SAFETY: `w` termina en NUL; sin atributos de seguridad ni plantilla.
    let h = unsafe {
        CreateFileW(w.as_ptr(), access, share, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut())
    };
    Handle::new(h).ok_or_else(last_error)
}

fn basic_info(h: &Handle) -> io::Result<FILE_BASIC_INFO> {
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: estructura de salida con su tamaño.
    let ok = unsafe { GetFileInformationByHandleEx(h.0, FileBasicInfo, (&raw mut info).cast(), size_of::<FILE_BASIC_INFO>() as u32) };
    if ok == 0 { Err(last_error()) } else { Ok(info) }
}

fn strip_prefix(s: String) -> String {
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s),
    }
}

/// Ruta que Windows da a lo que está abierto, ya sin enlaces.
fn final_path(h: &Handle) -> io::Result<String> {
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `buf` tiene la capacidad indicada.
    let n = unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
    if n == 0 || n >= buf.len() { Err(last_error()) } else { Ok(strip_prefix(from_wide(&buf[..n]))) }
}

/// La misma ruta con los nombres largos de cada carpeta.
pub(super) fn long_name(path: &str) -> Option<String> {
    let w = to_wide(plain(path));
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `w` termina en NUL; `buf` tiene la capacidad indicada.
    let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| strip_prefix(from_wide(&buf[..n])))
}

// ================================================================== Dueños y permisos

/// ¿El dueño es Windows o los administradores? Una cuenta sin permisos no puede hacer que lo
/// suyo parezca de ellos.
pub(super) fn owned_by_admin(path: &str) -> bool {
    let Ok(h) = open(path, READ_CONTROL, SHARE_ALL) else { return false };
    let mut owner: PSID = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `owner` apunta dentro de `sd`, que se libera después de usarlo.
    unsafe {
        let r = GetSecurityInfo(h.0, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut sd);
        let ok = r == ERROR_SUCCESS
            && !owner.is_null()
            && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(owner, WinLocalSystemSid) != 0
                || sid_text(owner).as_deref() == Some(TRUSTED_INSTALLER));
        if !sd.is_null() {
            LocalFree(sd);
        }
        ok
    }
}

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn private() -> io::Result<Self> {
        let w = to_wide(PRIVATE_SDDL);
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: texto terminado en NUL; `sd` se libera en `drop`.
        let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) };
        if ok == 0 { Err(last_error()) } else { Ok(Self(sd)) }
    }

    fn dacl(&self) -> io::Result<*mut ACL> {
        let (mut present, mut defaulted) = (0, 0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: descriptor válido; `acl` apunta dentro de él.
        let ok = unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted) };
        if ok == 0 || present == 0 || acl.is_null() { Err(last_error()) } else { Ok(acl) }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: lo reservó ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// Crea una carpeta que solo pueden abrir los administradores, o le devuelve esos permisos si
/// ya era suya. Si la puso otra cuenta (o es un enlace), la aparta con otro nombre.
pub(super) fn create_private_dir(path: &str) -> io::Result<()> {
    let sd = Descriptor::private()?;
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
    let w = to_wide(exact(path));
    for n in 0..20 {
        // SAFETY: `w` termina en NUL; `sa` y su descriptor viven durante la llamada.
        if unsafe { CreateDirectoryW(w.as_ptr(), &sa) } != 0 {
            return Ok(());
        }
        let e = last_error();
        if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(e);
        }
        let md = std::fs::symlink_metadata(exact(path))?;
        let normal = md.file_attributes() & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == FILE_ATTRIBUTE_DIRECTORY;
        if normal && owned_by_admin(path) {
            let plain = to_wide(path);
            // SAFETY: `plain` termina en NUL y la lista de permisos vive en `sd`.
            let r = unsafe {
                SetNamedSecurityInfoW(
                    plain.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    sd.dacl()?,
                    std::ptr::null(),
                )
            };
            return if r == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(r as i32)) };
        }
        move_new(&exact(path), &exact(&format!("{path}.apartada-{}-{n}", std::process::id())))?;
    }
    Err(refused("no se pudo preparar la carpeta de Raíz"))
}

// ================================================================== Sujetar carpetas

/// Carpeta abierta de forma que nadie puede moverla, borrarla ni cambiarla por un enlace, ni a
/// ella ni a las que la contienen, mientras viva este valor.
pub(super) struct Pin {
    _handle: Handle,
    /// Ruta sin enlaces.
    real: String,
}

impl Pin {
    pub(super) fn child(&self, name: &str) -> PathBuf {
        exact(&join(&self.real, name))
    }
}

/// Ruta de una carpeta con sus enlaces ya seguidos. Solo sigue los que puso un administrador.
fn resolve(dir: &str, depth: u32) -> io::Result<String> {
    if depth > 8 {
        return Err(refused("demasiados enlaces seguidos"));
    }
    let mut parts = dir.split('\\');
    let drive = parts.next().filter(|d| d.len() == 2 && d.ends_with(':')).ok_or_else(|| refused("solo se cambian cosas en unidades de este equipo"))?;
    let mut cur = format!(r"{drive}\");
    for name in parts.filter(|n| !n.is_empty()) {
        if matches!(name, "." | "..") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let next = join(&cur, name);
        let md = std::fs::symlink_metadata(exact(&next))?;
        if !md.file_type().is_symlink() {
            cur = next;
            continue;
        }
        if !owned_by_admin(&next) {
            return Err(refused("la ruta pasa por un enlace que no puso un administrador"));
        }
        let to = std::fs::read_link(exact(&next))?.to_string_lossy().into_owned();
        let to = strip_prefix(to);
        cur = if to.starts_with("Volume{") {
            // Un disco montado en una carpeta: la carpeta es la que es.
            next
        } else if to.as_bytes().get(1) == Some(&b':') {
            resolve(&to, depth + 1)?
        } else {
            return Err(refused("la ruta pasa por un enlace que no se puede seguir"));
        };
    }
    Ok(cur)
}

/// Sujeta una carpeta que existe.
pub(super) fn pin(dir: &str) -> io::Result<Pin> {
    let real = resolve(dir, 0)?;
    // Sin FILE_SHARE_DELETE: Windows no deja mover ni borrar esta carpeta ni las de encima.
    let handle = open(&real, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
    if basic_info(&handle)?.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY && !real.ends_with('\\') {
        // Un disco montado en una carpeta también es un punto de reanálisis: se comprueba abajo.
        let volume = std::fs::read_link(exact(&real)).is_ok_and(|t| t.to_string_lossy().contains("Volume{"));
        if !volume {
            return Err(refused("no es una carpeta normal"));
        }
    }
    let want = long_name(&real).unwrap_or_else(|| real.clone());
    if final_path(&handle)?.to_lowercase() != want.to_lowercase() {
        return Err(refused("la carpeta ha cambiado de sitio mientras se trabajaba en ella"));
    }
    Ok(Pin { _handle: handle, real })
}

/// Sujeta la carpeta de `path` y da su ruta segura.
fn pinned(path: &str) -> io::Result<(Pin, PathBuf)> {
    let (dir, name) = split(path).ok_or(io::ErrorKind::InvalidInput)?;
    let p = pin(dir)?;
    let full = p.child(name);
    Ok((p, full))
}

// ================================================================== Cambios

/// Mueve sin pisar nada y sin cambiar de unidad.
fn move_new(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    let (a, b) = (to_wide(from), to_wide(to));
    // SAFETY: rutas terminadas en NUL.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } == 0 { Err(last_error()) } else { Ok(()) }
}

pub(super) fn rename(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    move_new(&from, &to)
}

pub(super) fn copy_file(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    let (a, b) = (to_wide(from), to_wide(&to));
    // Un enlace se copia como enlace: nunca se lee lo que tiene detrás, que podría ser algo que
    // solo ven los administradores.
    let flags = COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK;
    // SAFETY: rutas terminadas en NUL; sin función de progreso ni cancelación.
    let ok = unsafe { CopyFileExW(a.as_ptr(), b.as_ptr(), None, std::ptr::null(), std::ptr::null_mut(), flags) };
    if ok == 0 { Err(last_error()) } else { settle(&to) }
}

/// Un segundo nombre para el mismo archivo (un enlace duro). Falla si no es la misma unidad.
pub(super) fn link_file(from: &str, to: &str) -> io::Result<()> {
    let (_a, from) = pinned(from)?;
    let (_b, to) = pinned(to)?;
    std::fs::hard_link(from, to)
}

/// Espera a que un archivo recién copiado esté de verdad en el disco: Windows lo tiene unos
/// segundos en la memoria, y después de copiar se borra el original.
fn settle(path: &std::path::Path) -> io::Result<()> {
    let md = std::fs::symlink_metadata(path)?;
    if md.file_type().is_symlink() {
        return Ok(());
    }
    let read_only = md.permissions().readonly();
    let mark = |on: bool| {
        let mut perms = md.permissions();
        perms.set_readonly(on);
        std::fs::set_permissions(path, perms)
    };
    if read_only {
        mark(false)?;
    }
    // Si su carpeta no deja escribir ni a los administradores, no hay más que hacer.
    let done = std::fs::OpenOptions::new().write(true).open(path).map_or(Ok(()), |f| f.sync_all());
    if read_only {
        mark(true)?;
    }
    done
}

pub(super) fn remove_file(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    let Err(e) = std::fs::remove_file(&path) else { return Ok(()) };
    let md = std::fs::symlink_metadata(&path)?;
    if md.file_attributes() & FILE_ATTRIBUTE_READONLY == 0 {
        return Err(e);
    }
    let mut perms = md.permissions();
    #[allow(clippy::permissions_set_readonly_false)] // En Windows solo quita el atributo.
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms)?;
    std::fs::remove_file(&path)
}

pub(super) fn remove_dir(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::remove_dir(path)
}

/// La biblioteca estándar borra carpetas sin seguir enlaces, aunque los pongan a mitad.
pub(super) fn remove_dir_all(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::remove_dir_all(path)
}

pub(super) fn create_dir(path: &str) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::create_dir(path)
}

pub(super) fn create_dir_all(path: &str) -> io::Result<()> {
    let mut missing: Vec<&str> = Vec::new();
    let mut cur = path;
    loop {
        match std::fs::symlink_metadata(exact(cur)) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let (dir, name) = split(cur).ok_or(e)?;
                missing.push(name);
                cur = dir;
            }
            Err(e) => return Err(e),
        }
    }
    let mut at = pin(cur)?;
    for name in missing.into_iter().rev() {
        match std::fs::create_dir(at.child(name)) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        at = pin(&join(&at.real, name))?;
    }
    Ok(())
}

pub(super) fn write_file(path: &str, data: &[u8]) -> io::Result<()> {
    let (_p, path) = pinned(path)?;
    std::fs::write(path, data)
}

pub(super) fn write_atomic(path: &str, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let (dir, name) = split(path).ok_or(io::ErrorKind::InvalidInput)?;
    let p = pin(dir)?;
    let tmp = p.child(&format!("{name}.tmp"));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    // En el disco antes de sustituir el bueno.
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p.child(name)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Abre (y crea) un archivo sin compartirlo con nadie. Se suelta al cerrar Raíz, también si se
/// cierra de golpe.
pub(super) fn lock(path: &str) -> io::Result<Box<dyn Send>> {
    use std::os::windows::fs::OpenOptionsExt;
    let (_p, path) = pinned(path)?;
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path)?;
    Ok(Box::new(f))
}

// ================================================================== Mirar

/// `true` solo si Windows responde que no existe y nada en el camino es un enlace a algo que no
/// está (un disco externo sin conectar).
pub(super) fn missing(path: &str) -> bool {
    let gone = |e: &io::Error| matches!(e.raw_os_error(), Some(2 | 3));
    match std::fs::symlink_metadata(exact(path)) {
        Err(e) if gone(&e) => {}
        _ => return false,
    }
    let mut cur = path;
    while let Some((dir, _)) = split(cur) {
        if std::fs::metadata(exact(dir)).is_ok() {
            return true;
        }
        match std::fs::symlink_metadata(exact(dir)) {
            Err(e) if gone(&e) => cur = dir,
            _ => return false,
        }
    }
    // Ni siquiera está la unidad.
    false
}

fn file_time(ft: i64) -> Option<SystemTime> {
    const UNIX: i64 = 116_444_736_000_000_000;
    // Segundos y fracción por separado: en nanosegundos no caben las fechas muy lejanas.
    let t = u64::try_from(ft - UNIX).ok().filter(|t| *t > 0)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(t / 10_000_000, (t % 10_000_000) as u32 * 100))
}

fn newest_of(creation: i64, write: i64, change: i64) -> Option<SystemTime> {
    file_time(creation.max(write).max(change))
}

/// Lo más reciente (creado, modificado o movido) de un elemento y de todo lo que tiene dentro.
/// No sigue enlaces. `None` si algo no se pudo leer.
pub(super) fn last_touched(path: &str) -> Option<SystemTime> {
    let info = basic_info(&open(path, FILE_READ_ATTRIBUTES, SHARE_ALL).ok()?).ok()?;
    let mut newest = newest_of(info.CreationTime, info.LastWriteTime, info.ChangeTime)?;
    if info.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != FILE_ATTRIBUTE_DIRECTORY {
        return Some(newest);
    }
    let mut buf = vec![0u64; 8192];
    let mut stack = vec![path.to_string()];
    while let Some(dir) = stack.pop() {
        let h = open(&dir, FILE_LIST_DIRECTORY, SHARE_ALL).ok()?;
        loop {
            // SAFETY: `buf` está alineado a 8 bytes y tiene el tamaño indicado.
            let ok = unsafe { GetFileInformationByHandleEx(h.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32) };
            if ok == 0 {
                if last_error().raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                    break;
                }
                return None;
            }
            let mut at = 0usize;
            loop {
                // SAFETY: Windows deja en `buf` registros seguidos; `NextEntryOffset` lleva al
                // siguiente y el nombre va detrás de cada uno, con su longitud en bytes.
                let (e, name) = unsafe {
                    let e = &*buf.as_ptr().cast::<u8>().add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                    let name = std::slice::from_raw_parts(e.FileName.as_ptr(), e.FileNameLength as usize / 2);
                    (e, String::from_utf16_lossy(name))
                };
                if name != "." && name != ".." {
                    if let Some(t) = newest_of(e.CreationTime, e.LastWriteTime, e.ChangeTime) {
                        newest = newest.max(t);
                    }
                    if e.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == FILE_ATTRIBUTE_DIRECTORY {
                        stack.push(join(&dir, &name));
                    }
                }
                if e.NextEntryOffset == 0 {
                    break;
                }
                at += e.NextEntryOffset as usize;
            }
        }
    }
    Some(newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn text(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    /// Une dos carpetas (`mklink /J`). `false` si aquí no se puede (Wine).
    fn junction(link: &Path, to: &Path) -> bool {
        let ok = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(to).output().is_ok_and(|o| o.status.success());
        ok && std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink())
    }

    #[test]
    fn separa_carpeta_y_nombre() {
        assert_eq!(split(r"C:\a\b"), Some((r"C:\a", "b")));
        assert_eq!(split(r"C:\a\"), Some((r"C:\", "a")));
        assert_eq!(split(r"C:\"), None);
        assert_eq!(exact(r"C:\a."), PathBuf::from(r"\\?\C:\a."));
        assert_eq!(exact(r"\\servidor\x"), PathBuf::from(r"\\?\UNC\servidor\x"));
    }

    #[test]
    fn cambios_normales() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        create_dir_all(&format!(r"{root}\a\b\c")).unwrap();
        write_atomic(&format!(r"{root}\a\b\c\uno.txt"), b"1").unwrap();
        write_atomic(&format!(r"{root}\a\b\c\uno.txt"), b"2").unwrap();
        assert_eq!(std::fs::read(format!(r"{root}\a\b\c\uno.txt")).unwrap(), b"2");
        assert!(!Path::new(&format!(r"{root}\a\b\c\uno.txt.tmp")).exists());
        let (uno, dos) = (format!(r"{root}\a\b\c\uno.txt"), format!(r"{root}\a\dos.txt"));
        let read_only = |f: &str, on: bool| {
            let mut perms = std::fs::metadata(f).unwrap().permissions();
            perms.set_readonly(on);
            std::fs::set_permissions(f, perms).unwrap();
        };
        // Asegurar la copia en el disco no le cambia ni la fecha ni el «solo lectura».
        read_only(&uno, true);
        copy_file(&uno, &dos).unwrap();
        let (a, b) = (std::fs::metadata(&uno).unwrap(), std::fs::metadata(&dos).unwrap());
        assert!(b.permissions().readonly() && a.file_attributes() == b.file_attributes() && a.modified().unwrap() == b.modified().unwrap());
        read_only(&uno, false);
        read_only(&dos, false);
        assert!(copy_file(&format!(r"{root}\a\b\c\uno.txt"), &format!(r"{root}\a\dos.txt")).is_err());
        rename(&format!(r"{root}\a\b"), &format!(r"{root}\z")).unwrap();
        assert!(rename(&format!(r"{root}\a\dos.txt"), &format!(r"{root}\z\c\uno.txt")).is_err());
        read_only(&dos, true);
        remove_file(&dos).unwrap();
        remove_dir(&format!(r"{root}\a")).unwrap();
        remove_dir_all(&format!(r"{root}\z")).unwrap();
        assert!(create_dir(&root).is_err());
        assert!(rename(r"\\servidor\x\y", &root).is_err());
    }

    #[test]
    fn no_sigue_enlaces_de_otros() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let (real, link) = (format!(r"{root}\importante"), format!(r"{root}\enlace"));
        std::fs::create_dir(&real).unwrap();
        std::fs::write(format!(r"{real}\no-tocar.txt"), "x").unwrap();
        if !junction(Path::new(&link), Path::new(&real)) {
            return;
        }
        // Quitar el enlace no toca lo que hay detrás.
        let victim = format!(r"{link}\no-tocar.txt");
        if !owned_by_admin(&link) {
            assert!(remove_file(&victim).is_err());
            assert!(rename(&victim, &format!(r"{root}\robado.txt")).is_err());
            assert!(write_file(&format!(r"{link}\nuevo.txt"), b"x").is_err());
            assert!(create_dir_all(&format!(r"{link}\a\b")).is_err());
        }
        remove_dir_all(&link).unwrap();
        assert!(Path::new(&format!(r"{real}\no-tocar.txt")).exists());
    }

    #[test]
    fn sujeta_la_carpeta() {
        let t = tempfile::tempdir().unwrap();
        let root = long_name(&text(t.path())).unwrap();
        let dir = format!(r"{root}\a\b");
        std::fs::create_dir_all(&dir).unwrap();
        let p = pin(&dir).unwrap();
        assert!(std::fs::rename(&dir, format!(r"{root}\a\c")).is_err());
        drop(p);
        std::fs::rename(&dir, format!(r"{root}\a\c")).unwrap();
    }

    #[test]
    fn falta_de_verdad() {
        let t = tempfile::tempdir().unwrap();
        let root = text(t.path());
        assert!(missing(&format!(r"{root}\nada\de\nada.exe")));
        assert!(!missing(&root));
        // Una unidad que no está: no se sabe.
        let free = (b'E'..=b'Y').rev().map(|c| format!(r"{}:\", c as char)).find(|d| std::fs::metadata(d).is_err()).unwrap();
        assert!(!missing(&format!(r"{free}Juegos\x.exe")));
        // Un enlace a una carpeta que ya no está: tampoco.
        let (real, link) = (t.path().join("fuera"), t.path().join("enlace"));
        std::fs::create_dir(&real).unwrap();
        if junction(&link, &real) {
            std::fs::remove_dir(&real).unwrap();
            assert!(!missing(&format!(r"{}\x.exe", text(&link))));
        }
    }

    #[test]
    fn lo_copiado_es_reciente() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("a").join("b");
        std::fs::create_dir_all(&dir).unwrap();
        let f = std::fs::File::create(dir.join("viejo.dat")).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(86_400 * 900)).unwrap();
        drop(f);
        let newest = last_touched(&text(&t.path().join("a"))).unwrap();
        assert!(newest.elapsed().unwrap_or_default() < Duration::from_secs(600));
        assert_eq!(last_touched(&text(&t.path().join("no-esta"))), None);
    }

    #[test]
    fn un_solo_dueno_del_candado() {
        let t = tempfile::tempdir().unwrap();
        let path = format!(r"{}\raiz.lock", long_name(&text(t.path())).unwrap());
        let a = lock(&path).unwrap();
        assert!(lock(&path).is_err());
        drop(a);
        assert!(lock(&path).is_ok());
    }
}
