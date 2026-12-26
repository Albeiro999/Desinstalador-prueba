//! Implementación real para Windows: registro (winreg), archivos (std::fs) y sistema (Win32).
//!
//! Todo el `unsafe` vive en funciones pequeñas con su comentario `// SAFETY:`.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::Foundation::{
    CloseHandle, FALSE, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, POINT, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows_sys::Win32::Globalization::{CP_OEMCP, GetUserDefaultLocaleName, MultiByteToWideChar};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW, GetShortPathNameW, GetVolumeInformationW,
    MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList, QueryInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOP,
    SERVICE_STOPPED,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, GetCurrentProcess, GetExitCodeProcess, GetProcessId, OpenProcess, OpenProcessToken,
    PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    ResumeThread, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesCommonX86, FOLDERID_ProgramFilesX86, FOLDERID_Programs,
    FOLDERID_Public, FOLDERID_PublicDesktop, FOLDERID_RoamingAppData, FOLDERID_System, FOLDERID_UserProfiles,
    FOLDERID_Videos, FOLDERID_Windows, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, FindWindowExW, GA_ROOT, GetAncestor, GetCursorPos, GetIconInfo, GetWindowThreadProcessId, HICON, HWND_BROADCAST,
    ICONINFO, PrivateExtractIconsW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE, WindowFromPoint,
};
use windows_sys::core::GUID;
use winreg::RegKey;
use winreg::RegValue as RawRegValue;
use winreg::enums::*;

use super::{guard, session, shell};
use crate::model::{DiskSpace, FileInfo, Hive, IconImage, ProcessInfo, RecycleBin, StoreApp};
use crate::platform::{FileSystem, FsEntry, KnownDirs, Platform, RegValue, Registry, System, point_made};
use crate::wait::{self, Running, UninstallWait, WaitCtx, WaitKind};
use crate::winpath;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ---------------------------------------------------------------- Utilidades

pub(super) fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

pub(super) fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end]).to_string_lossy().into_owned()
}

pub(super) fn last_error() -> io::Error {
    // SAFETY: GetLastError no tiene precondiciones.
    let code = unsafe { GetLastError() };
    io::Error::from_raw_os_error(code as i32)
}

/// Handle del núcleo que se cierra al salir de ámbito.
pub(super) struct Handle(pub(super) HANDLE);

impl Handle {
    /// `None` si el handle es nulo o inválido.
    pub(super) fn new(h: HANDLE) -> Option<Self> {
        if h.is_null() || h == INVALID_HANDLE_VALUE { None } else { Some(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: el handle es válido y propiedad de este guard.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

type ScHandle = windows_sys::Win32::System::Services::SC_HANDLE;

/// Handle del administrador de servicios.
struct ScGuard(ScHandle);

impl Drop for ScGuard {
    fn drop(&mut self) {
        // SAFETY: el handle es válido y propiedad de este guard.
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

// ---------------------------------------------------------------- Registro

#[derive(Debug, Default)]
pub struct WinRegistry;

/// Rama y ruta de verdad. `HKCU` es siempre la de quien mira la pantalla, aunque los permisos
/// de administrador los haya dado otra cuenta.
fn locate(hive: Hive, path: &str) -> (RegKey, String) {
    let path = path.trim_matches('\\');
    match (hive, session::foreign()) {
        (Hive::LocalMachine, _) => (RegKey::predef(HKEY_LOCAL_MACHINE), path.to_string()),
        (Hive::CurrentUser, None) => (RegKey::predef(HKEY_CURRENT_USER), path.to_string()),
        (Hive::CurrentUser, Some(s)) => (RegKey::predef(HKEY_USERS), format!(r"{}\{path}", s.sid).trim_end_matches('\\').to_string()),
    }
}

fn open_key(hive: Hive, path: &str, access: u32) -> io::Result<RegKey> {
    let (root, path) = locate(hive, path);
    root.open_subkey_with_flags(path, access | KEY_WOW64_64KEY)
}

fn reg_type_from_u32(kind: u32) -> io::Result<winreg::enums::RegType> {
    Ok(match kind {
        0 => REG_NONE,
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        8 => REG_RESOURCE_LIST,
        9 => REG_FULL_RESOURCE_DESCRIPTOR,
        10 => REG_RESOURCE_REQUIREMENTS_LIST,
        11 => REG_QWORD,
        other => {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("tipo de valor no soportado: {other}")));
        }
    })
}

impl Registry for WinRegistry {
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String> {
        match open_key(hive, path, KEY_READ) {
            Ok(k) => k.enum_keys().filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    fn values(&self, hive: Hive, path: &str) -> Vec<RegValue> {
        let Ok(key) = open_key(hive, path, KEY_READ) else { return Vec::new() };
        key.enum_values()
            .filter_map(Result::ok)
            .map(|(name, v)| RegValue { name, kind: v.vtype as u32, data: v.bytes.into_owned() })
            .collect()
    }

    fn key_exists(&self, hive: Hive, path: &str) -> bool {
        open_key(hive, path, KEY_READ).is_ok()
    }

    fn try_subkeys(&self, hive: Hive, path: &str) -> io::Result<Vec<String>> {
        open_key(hive, path, KEY_READ)?.enum_keys().collect()
    }

    fn try_values(&self, hive: Hive, path: &str) -> io::Result<Vec<RegValue>> {
        open_key(hive, path, KEY_READ)?
            .enum_values()
            .map(|r| r.map(|(name, v)| RegValue { name, kind: v.vtype as u32, data: v.bytes.into_owned() }))
            .collect()
    }

    fn create_key(&self, hive: Hive, path: &str) -> io::Result<()> {
        let (root, path) = locate(hive, path);
        root.create_subkey_with_flags(path, KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY).map(|_| ())
    }

    fn set_value(&self, hive: Hive, path: &str, value: &RegValue) -> io::Result<()> {
        let vtype = reg_type_from_u32(value.kind)?;
        let (root, path) = locate(hive, path);
        let (key, _) = root.create_subkey_with_flags(path, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
        let raw = RawRegValue { bytes: std::borrow::Cow::Borrowed(&value.data), vtype };
        key.set_raw_value(&value.name, &raw)
    }

    fn delete_value(&self, hive: Hive, path: &str, name: &str) -> io::Result<()> {
        open_key(hive, path, KEY_SET_VALUE)?.delete_value(name)
    }

    fn delete_key_tree(&self, hive: Hive, path: &str) -> io::Result<()> {
        let path = path.trim_matches('\\');
        let (parent, leaf) = match path.rfind('\\') {
            Some(i) => (&path[..i], &path[i + 1..]),
            None => ("", path),
        };
        if leaf.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no se puede borrar la raíz de una rama"));
        }
        let access = DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_SET_VALUE;
        let parent_key = match open_key(hive, parent, access) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        match parent_key.delete_subkey_all(leaf) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
        // RegDeleteTree ya elimina la propia clave; esto cubre el caso de que quede algún resto.
        match parent_key.delete_subkey_with_flags(leaf, KEY_WOW64_64KEY) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

// ---------------------------------------------------------------- Archivos

#[derive(Debug, Default)]
pub struct WinFs;

fn trim_trailing_sep(p: &str) -> &str {
    if p.len() <= 3 { p } else { p.trim_end_matches('\\') }
}

fn entry_from_meta(path: String, name: String, md: &std::fs::Metadata) -> FsEntry {
    let attrs = md.file_attributes();
    FsEntry {
        path,
        name,
        is_dir: attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
        is_link: attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        size: md.len(),
        created: md.created().ok(),
        modified: md.modified().ok(),
    }
}

fn join_win(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!(r"{dir}\{name}") }
}

impl FileSystem for WinFs {
    fn stat(&self, path: &str) -> Option<FsEntry> {
        let path = trim_trailing_sep(path);
        let md = std::fs::symlink_metadata(guard::exact(path)).ok()?;
        let (parent, input_name) = match path.rfind('\\') {
            Some(i) => (&path[..=i], &path[i + 1..]),
            None => ("", path),
        };
        // El nombre real (con sus mayúsculas) lo da el sistema al enumerar el padre.
        let real = if input_name.is_empty() || input_name.ends_with(':') {
            input_name.to_string()
        } else {
            real_name(path).unwrap_or_else(|| input_name.to_string())
        };
        let full = format!("{parent}{real}");
        Some(entry_from_meta(full, real, &md))
    }

    fn list_dir(&self, path: &str) -> Vec<FsEntry> {
        let dir = trim_trailing_sep(path);
        let Ok(rd) = std::fs::read_dir(guard::exact(dir)) else { return Vec::new() };
        rd.filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                // DirEntry::metadata en Windows no sigue enlaces.
                let md = e.metadata().ok()?;
                Some(entry_from_meta(join_win(dir, &name), name, &md))
            })
            .collect()
    }

    fn try_list_dir(&self, path: &str) -> io::Result<Vec<FsEntry>> {
        let dir = trim_trailing_sep(path);
        std::fs::read_dir(guard::exact(dir))?
            .map(|e| {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                let md = e.metadata()?;
                Ok(entry_from_meta(join_win(dir, &name), name, &md))
            })
            .collect()
    }

    fn read_file(&self, path: &str, max_bytes: usize) -> Option<Vec<u8>> {
        let f = std::fs::File::open(guard::exact(path)).ok()?;
        let mut buf = Vec::new();
        f.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
        Some(buf)
    }

    // Todo lo que cambia algo pasa por `guard`: ver allí por qué.

    fn create_dir_all(&self, path: &str) -> io::Result<()> {
        guard::create_dir_all(path)
    }

    fn create_dir(&self, path: &str) -> io::Result<()> {
        guard::create_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8]) -> io::Result<()> {
        guard::write_file(path, data)
    }

    fn write_atomic(&self, path: &str, data: &[u8]) -> io::Result<()> {
        guard::write_atomic(path, data)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        guard::rename(from, to)
    }

    fn copy_file(&self, from: &str, to: &str) -> io::Result<()> {
        guard::copy_file(from, to)
    }

    fn link_file(&self, from: &str, to: &str) -> io::Result<()> {
        guard::link_file(from, to)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        guard::remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        guard::remove_dir(path)
    }

    fn remove_dir_all(&self, path: &str) -> io::Result<()> {
        guard::remove_dir_all(path)
    }

    fn create_private_dir(&self, path: &str) -> io::Result<()> {
        guard::create_private_dir(path)
    }

    fn is_trusted(&self, path: &str) -> bool {
        guard::owned_by_admin(path)
    }

    fn lock(&self, path: &str) -> io::Result<Box<dyn Send>> {
        guard::lock(path)
    }

    fn exists(&self, path: &str) -> bool {
        std::fs::symlink_metadata(guard::exact(trim_trailing_sep(path))).is_ok()
    }

    fn missing(&self, path: &str) -> bool {
        guard::missing(trim_trailing_sep(path))
    }

    fn last_touched(&self, path: &str) -> Option<SystemTime> {
        guard::last_touched(trim_trailing_sep(path))
    }

    fn delete_on_reboot(&self, path: &str) -> io::Result<()> {
        let wide = to_wide(guard::exact(path));
        move_file_delay(&wide)
    }

    fn long_path(&self, path: &str) -> Option<String> {
        guard::long_name(path)
    }

    fn real_path(&self, path: &str) -> Option<String> {
        let real = std::fs::canonicalize(guard::exact(path)).ok()?;
        let real = real.to_str()?.strip_prefix(r"\\?\")?.to_string();
        // Un volumen sin letra (`Volume{…}`) no tiene ruta que se pueda enseñar ni medir igual.
        (real.as_bytes().get(1..3) == Some(b":\\")).then_some(real)
    }

    fn dir_size(&self, path: &str) -> u64 {
        let root = trim_trailing_sep(path);
        let Ok(md) = std::fs::symlink_metadata(guard::exact(root)) else { return 0 };
        if md.file_attributes() & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return md.len();
        }
        if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return 0;
        }
        let mut total = 0u64;
        let mut stack = vec![guard::exact(root)];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.filter_map(Result::ok) {
                let Ok(md) = e.metadata() else { continue };
                let attrs = md.file_attributes();
                if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
                if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    stack.push(e.path());
                } else {
                    total += md.len();
                }
            }
        }
        total
    }
}

/// Nombre real (mayúsculas del disco) del último componente.
fn real_name(path: &str) -> Option<String> {
    let w = to_wide(guard::exact(path));
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `w` termina en NUL; `data` es la estructura de salida; el buscador se cierra.
    unsafe {
        let h = FindFirstFileW(w.as_ptr(), &mut data);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        FindClose(h);
    }
    Some(from_wide(&data.cFileName)).filter(|n| !n.is_empty())
}

fn move_file_delay(wide: &[u16]) -> io::Result<()> {
    // SAFETY: `wide` termina en NUL y vive durante la llamada; el destino nulo pide borrar.
    let ok = unsafe { MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    if ok == 0 { Err(last_error()) } else { Ok(()) }
}

// ---------------------------------------------------------------- Sistema

#[derive(Debug, Default)]
pub struct WinSystem;

pub(super) fn open_process(access: u32, pid: u32) -> Option<Handle> {
    // SAFETY: OpenProcess no recibe punteros; el handle se envuelve en un guard.
    Handle::new(unsafe { OpenProcess(access, FALSE, pid) })
}

/// La misma ruta con los nombres largos, si los traía cortos y existe.
fn long_form(path: String) -> String {
    if winpath::has_short_name(&path) { WinFs.long_path(&path).unwrap_or(path) } else { path }
}

/// El archivo de un proceso, con los nombres largos. Windows da la ruta con la que se abrió, y la
/// carpeta temporal de quien tiene más de ocho letras en el nombre es `C:\Users\FRANCI~1\…`: sin
/// esto, la copia que abre ahí un desinstalador no parecería estar en la carpeta temporal.
fn process_exe(h: &Handle, buf: &mut [u16]) -> Option<String> {
    let mut len = buf.len() as u32;
    // SAFETY: `buf` tiene `len` elementos escribibles; `len` se actualiza con lo escrito.
    let ok = unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) };
    if ok == 0 { None } else { Some(long_form(from_wide(&buf[..len as usize]))) }
}

fn process_memory(h: &Handle) -> u64 {
    // SAFETY: estructura de salida de tamaño conocido, inicializada a cero.
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if K32GetProcessMemoryInfo(h.0, &mut pmc, pmc.cb) != 0 { pmc.WorkingSetSize as u64 } else { 0 }
    }
}

fn snapshot_processes() -> Vec<(u32, String)> {
    // SAFETY: instantánea de procesos; el handle lo cierra el guard.
    let Some(snap) = Handle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // SAFETY: PROCESSENTRY32W es un POD; dwSize se fija antes de usarla.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: `entry` es válida y tiene dwSize correcto.
    let mut ok = unsafe { Process32FirstW(snap.0, &mut entry) };
    while ok != 0 {
        out.push((entry.th32ProcessID, from_wide(&entry.szExeFile)));
        // SAFETY: igual que arriba.
        ok = unsafe { Process32NextW(snap.0, &mut entry) };
    }
    out
}

fn job_active_processes(job: HANDLE) -> Option<u32> {
    // SAFETY: estructura de salida del tamaño indicado.
    unsafe {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
        let ok = QueryInformationJobObject(
            job,
            JobObjectBasicAccountingInformation,
            (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        if ok != 0 { Some(info.ActiveProcesses) } else { None }
    }
}

/// Lista de procesos de un job (cabecera + ids), con el mismo diseño que
/// `JOBOBJECT_BASIC_PROCESS_ID_LIST` y sitio para 512 procesos.
#[repr(C)]
struct JobPidList {
    assigned: u32,
    listed: u32,
    ids: [usize; 512],
}

/// Procesos activos del job.
fn job_pids(job: HANDLE) -> Option<Vec<u32>> {
    // SAFETY: estructura de salida del tamaño indicado, con el diseño que espera Windows.
    unsafe {
        let mut list: Box<JobPidList> = Box::new(std::mem::zeroed());
        let ok = QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            (&mut *list as *mut JobPidList).cast(),
            std::mem::size_of::<JobPidList>() as u32,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return None;
        }
        let n = (list.listed as usize).min(list.ids.len());
        Some(list.ids[..n].iter().map(|&id| id as u32).collect())
    }
}

/// Procesos del job (sin contar el principal) que son parte de la desinstalación. Los ajenos
/// (navegador, lanzadores, el Explorador) no cuentan: pueden quedarse abiertos para siempre.
fn job_helpers(job: HANDLE, main_pid: u32, own: &[String], temp: &[String], system: &[String], buf: &mut [u16]) -> u32 {
    let Some(pids) = job_pids(job) else {
        // Sin la lista, se cuentan todos (lo prudente es seguir esperando).
        return job_active_processes(job).unwrap_or(0).saturating_sub(1);
    };
    pids.into_iter()
        .filter(|&pid| pid != main_pid)
        .filter(|&pid| {
            match open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid).and_then(|h| process_exe(&h, buf)) {
                Some(exe) => wait::is_helper(&exe, own, temp, system),
                // No se pudo mirar (p. ej. acaba de cerrarse): cuenta, y se vuelve a mirar enseguida.
                None => true,
            }
        })
        .count() as u32
}

/// Lanza un proceso suspendido. Devuelve (proceso, hilo principal).
fn create_suspended(exe: &str, command_line: &str) -> io::Result<(Handle, Handle)> {
    let exe_w = to_wide(exe);
    let mut cmd_w = to_wide(command_line);
    // SAFETY: STARTUPINFOW y PROCESS_INFORMATION son POD; los buffers terminan en NUL y el de la
    // línea de comandos es mutable como exige CreateProcessW.
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            exe_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            FALSE,
            CREATE_SUSPENDED,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        if ok == 0 {
            return Err(last_error());
        }
        match (Handle::new(pi.hProcess), Handle::new(pi.hThread)) {
            (Some(p), Some(t)) => Ok((p, t)),
            _ => Err(io::Error::other("CreateProcessW devolvió handles inválidos")),
        }
    }
}

fn resume_thread(t: &Handle) -> io::Result<()> {
    // SAFETY: handle de hilo válido.
    if unsafe { ResumeThread(t.0) } == u32::MAX { Err(last_error()) } else { Ok(()) }
}

fn assign_to_job(job: &Handle, process: &Handle) -> bool {
    // SAFETY: ambos handles son válidos.
    unsafe { AssignProcessToJobObject(job.0, process.0) != 0 }
}

fn wait_object(h: &Handle, ms: u32) -> bool {
    // SAFETY: handle válido.
    unsafe { WaitForSingleObject(h.0, ms) == WAIT_OBJECT_0 }
}

fn exit_code(h: &Handle) -> io::Result<u32> {
    let mut code = 0u32;
    // SAFETY: puntero a variable local.
    if unsafe { GetExitCodeProcess(h.0, &mut code) } == 0 { Err(last_error()) } else { Ok(code) }
}

/// Programa de Windows con su ruta completa: por el nombre solo, Windows miraría antes en la
/// carpeta de Raíz (Descargas, quizá), y lo que hubiera allí tendría permisos de administrador.
pub(super) fn system_exe(rest: &str) -> String {
    format!(r"{}\{rest}", known_dirs().system32)
}

fn run_hidden(program: &str, args: &[&str]) -> io::Result<std::process::Output> {
    Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output()
}

/// Lo que escribe una herramienta de consola: con las letras de MS-DOS de cada idioma.
fn console_text(bytes: &[u8]) -> String {
    let Ok(len) = i32::try_from(bytes.len()) else { return String::new() };
    let mut out = vec![0u16; bytes.len() * 2];
    // SAFETY: entrada y salida con el tamaño indicado; con cero bytes no lee ni escribe nada.
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, out.as_mut_ptr(), out.len() as i32) };
    String::from_utf16_lossy(&out[..usize::try_from(n).unwrap_or(0)])
}

/// Si no fue bien, el motivo es lo que haya dicho Windows, en su idioma.
fn check_output(out: std::process::Output, read: impl Fn(&[u8]) -> String) -> io::Result<()> {
    if out.status.success() {
        return Ok(());
    }
    let said = [&out.stderr, &out.stdout].map(|b| read(b).trim().to_string()).into_iter().find(|t| !t.is_empty());
    Err(io::Error::other(said.unwrap_or_else(|| match out.status.code() {
        Some(code) => format!("Windows no dijo por qué: código {code}"),
        None => "Windows no dijo por qué".into(),
    })))
}

/// Ejecuta un guion fijo. Lo que venga de fuera va en `arg`, que el guion lee de
/// `$env:RAIZ_ARG`: nunca se mezcla con las órdenes, lleve las comillas que lleve.
fn powershell(script: &str, arg: &str) -> io::Result<std::process::Output> {
    Command::new(system_exe(r"WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        // Si Raíz se abre desde PowerShell 7, heredaría la lista de sus módulos, y este no puede cargarlos.
        .env_remove("PSModulePath")
        .env("RAIZ_ARG", arg)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

/// Igual, para lo que hace algo. Si falla, el motivo es la frase de Windows, sin la línea, la
/// columna ni los códigos con que la rodea PowerShell.
fn powershell_do(script: &str, arg: &str) -> io::Result<()> {
    // Sin la barra de progreso, que con la salida recogida acaba escrita como un error.
    let script = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop'; try {{ {script} }} catch {{ $_.Exception.Message; exit 1 }}");
    check_output(powershell(&script, arg)?, |b| String::from_utf8_lossy(b).into_owned())
}

// -- Servicios

fn open_scm() -> io::Result<ScGuard> {
    // SAFETY: nombres nulos = equipo local y base de datos activa.
    let h = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if h.is_null() { Err(last_error()) } else { Ok(ScGuard(h)) }
}

fn open_service(scm: &ScGuard, name: &str, access: u32) -> io::Result<ScGuard> {
    let w = to_wide(name);
    // SAFETY: `w` termina en NUL; `scm` es un handle válido.
    let h = unsafe { OpenServiceW(scm.0, w.as_ptr(), access) };
    if h.is_null() { Err(last_error()) } else { Ok(ScGuard(h)) }
}

fn service_state(svc: &ScGuard) -> Option<u32> {
    // SAFETY: SERVICE_STATUS es POD de salida.
    unsafe {
        let mut st: SERVICE_STATUS = std::mem::zeroed();
        if QueryServiceStatus(svc.0, &mut st) != 0 { Some(st.dwCurrentState) } else { None }
    }
}

fn service_stop(svc: &ScGuard) -> bool {
    // SAFETY: SERVICE_STATUS es POD de salida.
    unsafe {
        let mut st: SERVICE_STATUS = std::mem::zeroed();
        ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) != 0
    }
}

fn service_delete(svc: &ScGuard) -> io::Result<()> {
    // SAFETY: handle con permiso DELETE.
    if unsafe { DeleteService(svc.0) } == 0 { Err(last_error()) } else { Ok(()) }
}

const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
const ERROR_SERVICE_MARKED_FOR_DELETE: i32 = 1072;

// -- Iconos

/// Libera el HICON.
struct IconGuard(HICON);
impl Drop for IconGuard {
    fn drop(&mut self) {
        // SAFETY: el icono es válido y propiedad del guard.
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

struct GdiBitmap(HBITMAP);
impl Drop for GdiBitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Windows lo creó para nosotros y no lo tiene nadie más.
            unsafe {
                DeleteObject(self.0.cast());
            }
        }
    }
}

struct DcGuard(windows_sys::Win32::Graphics::Gdi::HDC);
impl Drop for DcGuard {
    fn drop(&mut self) {
        // SAFETY: DC creado con CreateCompatibleDC.
        unsafe {
            DeleteDC(self.0);
        }
    }
}

fn split_icon_spec(spec: &str) -> (String, i32) {
    let spec = spec.trim();
    if let Some(i) = spec.rfind(',')
        && let Ok(idx) = spec[i + 1..].trim().parse::<i32>() {
        return (spec[..i].trim().trim_matches('"').to_string(), idx);
    }
    (spec.trim_matches('"').to_string(), 0)
}

fn extract_icon(path: &str, index: i32, size: u32) -> Option<IconGuard> {
    let w = to_wide(path);
    let mut icon: HICON = std::ptr::null_mut();
    let mut id = 0u32;
    // SAFETY: `w` termina en NUL; se pide 1 icono y hay espacio para uno en `icon` e `id`.
    let n = unsafe { PrivateExtractIconsW(w.as_ptr(), index, size as i32, size as i32, &mut icon, &mut id, 1, 0) };
    if n == 0 || n == u32::MAX || icon.is_null() { None } else { Some(IconGuard(icon)) }
}

fn dib_pixels(dc: &DcGuard, bmp: &GdiBitmap, w: i32, h: i32) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    // SAFETY: BITMAPINFO describe 32 bpp top-down; `buf` tiene exactamente w*h*4 bytes.
    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let lines = GetDIBits(dc.0, bmp.0, 0, h as u32, buf.as_mut_ptr().cast(), &mut bmi, DIB_RGB_COLORS);
        if lines == 0 { None } else { Some(buf) }
    }
}

fn bitmap_size(bmp: &GdiBitmap) -> Option<(i32, i32)> {
    // SAFETY: BITMAP es POD de salida con el tamaño indicado.
    unsafe {
        let mut bm: BITMAP = std::mem::zeroed();
        let n = GetObjectW(bmp.0.cast(), std::mem::size_of::<BITMAP>() as i32, (&mut bm as *mut BITMAP).cast());
        if n == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 { None } else { Some((bm.bmWidth, bm.bmHeight)) }
    }
}

fn icon_bitmaps(icon: &IconGuard) -> Option<(GdiBitmap, GdiBitmap)> {
    // SAFETY: ICONINFO es POD de salida; los bitmaps devueltos son nuestros.
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon.0, &mut info) == 0 {
            return None;
        }
        Some((GdiBitmap(info.hbmColor), GdiBitmap(info.hbmMask)))
    }
}

fn icon_to_rgba(icon: &IconGuard) -> Option<IconImage> {
    let (color, mask) = icon_bitmaps(icon)?;
    if color.0.is_null() {
        return None;
    }
    let (w, h) = bitmap_size(&color)?;
    // SAFETY: DC compatible con la pantalla, liberado por el guard.
    let dc = DcGuard(unsafe { CreateCompatibleDC(std::ptr::null_mut()) });
    if dc.0.is_null() {
        return None;
    }
    let mut px = dib_pixels(&dc, &color, w, h)?;
    if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        // Sin canal alfa: la opacidad la da la máscara (píxel negro = opaco).
        let m = if mask.0.is_null() { None } else { dib_pixels(&dc, &mask, w, h) };
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let opaque = m.as_ref().map(|m| m[i * 4] == 0 && m[i * 4 + 1] == 0 && m[i * 4 + 2] == 0).unwrap_or(true);
            p[3] = if opaque { 255 } else { 0 };
        }
    }
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2); // BGRA -> RGBA
    }
    Some(IconImage { width: w as u32, height: h as u32, rgba: px })
}

/// Dibujo que da el Explorador: 32 bits, con el color ya multiplicado por la transparencia.
/// Se queda con `bmp` y lo suelta.
pub(super) fn shell_bitmap_to_rgba(bmp: HBITMAP) -> Option<IconImage> {
    let bmp = GdiBitmap(bmp);
    if bmp.0.is_null() {
        return None;
    }
    let (w, h) = bitmap_size(&bmp)?;
    // SAFETY: DC compatible con la pantalla, liberado por el guard.
    let dc = DcGuard(unsafe { CreateCompatibleDC(std::ptr::null_mut()) });
    if dc.0.is_null() {
        return None;
    }
    let mut px = dib_pixels(&dc, &bmp, w, h)?;
    unmultiply(&mut px);
    Some(IconImage { width: w as u32, height: h as u32, rgba: px })
}

/// De BGRA multiplicado a RGBA. Si nada es opaco, el dibujo no llevaba transparencia.
fn unmultiply(px: &mut [u8]) {
    let flat = px.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        match p[3] {
            _ if flat => p[3] = 255,
            0 | 255 => {}
            a => p[..3].iter_mut().for_each(|c| *c = (u16::from(*c) * 255 / u16::from(a)).min(255) as u8),
        }
    }
}

// -- Ventanas

fn lbutton_down() -> bool {
    // SAFETY: GetAsyncKeyState no tiene precondiciones.
    let s = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) };
    (s as u16) & 0x8000 != 0
}

fn pid_under_cursor() -> Option<u32> {
    // SAFETY: POINT es POD de salida; las llamadas siguientes aceptan cualquier HWND.
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) == 0 {
            return None;
        }
        let hwnd: HWND = WindowFromPoint(pt);
        if hwnd.is_null() {
            return None;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let target = if root.is_null() { hwnd } else { root };
        let mut pid = 0u32;
        GetWindowThreadProcessId(target, &mut pid);
        // El marco de muchas apps de la Store es de Windows: la app es la ventana que lleva dentro.
        let app = FindWindowExW(target, std::ptr::null_mut(), to_wide("Windows.UI.Core.CoreWindow").as_ptr(), std::ptr::null());
        if !app.is_null() {
            GetWindowThreadProcessId(app, &mut pid);
        }
        if pid == 0 { None } else { Some(pid) }
    }
}

fn broadcast_setting_change() {
    let env = to_wide("Environment");
    // SAFETY: `env` termina en NUL y vive durante la llamada (que es síncrona).
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            3000,
            std::ptr::null_mut(),
        );
    }
}

fn notify_shell() {
    // SAFETY: SHCNE_ASSOCCHANGED con IDLIST admite elementos nulos.
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

// -- Store

fn json_items(v: &serde_json::Value) -> Vec<&serde_json::Value> {
    match v {
        serde_json::Value::Array(a) => a.iter().collect(),
        serde_json::Value::Object(_) => vec![v],
        _ => Vec::new(),
    }
}

fn json_str(v: &serde_json::Value, key: &str) -> Option<String> {
    match v.get(key)? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn json_bool(v: &serde_json::Value, key: &str) -> bool {
    match v.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(serde_json::Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn signature_kind(v: &serde_json::Value) -> String {
    match v.get("SignatureKind") {
        Some(serde_json::Value::Number(n)) => match n.as_i64() {
            Some(0) => "None",
            Some(1) => "Developer",
            Some(2) => "Enterprise",
            Some(3) => "Store",
            Some(4) => "System",
            _ => "None",
        }
        .to_string(),
        Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
        _ => "None".to_string(),
    }
}

/// Extrae el `CN=` de un nombre distinguido (`CN=Foo, O=Bar` o `CN="Foo, Inc."`).
fn publisher_cn(dn: &str) -> String {
    let Some(pos) = dn.find("CN=") else { return dn.to_string() };
    let rest = &dn[pos + 3..];
    let mut out = String::new();
    if let Some(quoted) = rest.strip_prefix('"') {
        let mut chars = quoted.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    out.push('"');
                    chars.next();
                } else {
                    break;
                }
            } else {
                out.push(c);
            }
        }
    } else {
        out = rest.split(',').next().unwrap_or("").trim().to_string();
    }
    if out.is_empty() { dn.to_string() } else { out }
}

/// `mine`: el menú Inicio que se leyó es el de la persona a la que pertenecen las apps.
fn parse_store_apps(packages: &serde_json::Value, start_apps: &serde_json::Value, mine: bool) -> Vec<StoreApp> {
    // Familia → nombre y app de la primera entrada, y cuántas tiene.
    let mut start: HashMap<String, (String, String, usize)> = HashMap::new();
    for sa in json_items(start_apps) {
        let (Some(id), Some(name)) = (json_str(sa, "AppID"), json_str(sa, "Name")) else { continue };
        if let Some((family, _)) = id.split_once('!') {
            start.entry(family.to_lowercase()).or_insert((name, id, 0)).2 += 1;
        }
    }
    // Un menú Inicio vacío es que no se pudo leer.
    let known = mine && !start.is_empty();
    json_items(packages)
        .into_iter()
        .filter_map(|p| {
            let full_name = json_str(p, "PackageFullName")?;
            let family_name = json_str(p, "PackageFamilyName").unwrap_or_default();
            let entry = start.get(&family_name.to_lowercase());
            let in_start = if entry.is_some() { Some(true) } else { known.then_some(false) };
            Some(StoreApp {
                name: json_str(p, "Name").unwrap_or_else(|| full_name.clone()),
                display_name: entry.map(|e| e.0.clone()),
                opens_several: entry.is_some_and(|e| e.2 > 1),
                app_id: entry.map(|e| e.1.clone()),
                in_start,
                publisher: json_str(p, "Publisher").map(|d| publisher_cn(&d)),
                version: json_str(p, "Version"),
                full_name,
                family_name,
                install_location: json_str(p, "InstallLocation"),
                is_framework: json_bool(p, "IsFramework"),
                non_removable: json_bool(p, "NonRemovable"),
                signature_kind: signature_kind(p),
            })
        })
        .collect()
}

/// Todas las versiones de la app de `$env:RAIZ_ARG` que hay en el equipo, las tenga quien las tenga.
/// Es de la misma si coinciden el nombre y el final, que es de quien la firma.
const SAME_APP: &str = "Get-AppxPackage -AllUsers -Name ($env:RAIZ_ARG.Split('_')[0]) | Where-Object { $_.PackageFamilyName.EndsWith($env:RAIZ_ARG.Substring($env:RAIZ_ARG.LastIndexOf('_'))) }";

fn ps_json(script: &str, arg: &str) -> Option<serde_json::Value> {
    let out = powershell(&format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {script}"), arg).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim().trim_start_matches('\u{feff}');
    if text.is_empty() {
        return Some(serde_json::Value::Array(Vec::new()));
    }
    serde_json::from_str(text).ok()
}

impl System for WinSystem {
    fn processes(&self) -> Vec<ProcessInfo> {
        let mut buf = vec![0u16; 32768];
        snapshot_processes()
            .into_iter()
            .map(|(pid, name)| {
                let (exe, memory) = match open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid) {
                    Some(h) => (process_exe(&h, &mut buf), process_memory(&h)),
                    None => (None, 0),
                };
                ProcessInfo { pid, name, exe, memory }
            })
            .collect()
    }

    fn kill_process(&self, pid: u32) -> io::Result<()> {
        let h = open_process(PROCESS_TERMINATE, pid).ok_or_else(last_error)?;
        // SAFETY: handle con permiso PROCESS_TERMINATE.
        if unsafe { TerminateProcess(h.0, 1) } == 0 { Err(last_error()) } else { Ok(()) }
    }

    fn run_and_wait(&self, exe: &str, command_line: &str, ctx: &WaitCtx) -> io::Result<Option<i32>> {
        // SAFETY: crea un job sin nombre ni atributos de seguridad.
        let job = Handle::new(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        let (process, thread) = match session::session().filter(|_| ctx.as_user && self.is_elevated()) {
            Some(s) => s.spawn_suspended(exe, command_line).map_err(|e| match e.raw_os_error() {
                // Windows no sabe lanzarlo sin permisos (el servicio «Inicio de sesión
                // secundario» está desactivado): como si los pidiera el programa.
                Some(1058 | 1062 | 1314) => io::Error::from_raw_os_error(wait::ELEVATION_REQUIRED),
                _ => e,
            })?,
            None => create_suspended(exe, command_line)?,
        };
        // Si el proceso ya está en otro job que no lo permite, se espera solo al principal.
        let in_job = job.as_ref().map(|j| assign_to_job(j, &process)).unwrap_or(false);
        resume_thread(&thread)?;
        drop(thread);
        // SAFETY: handle de proceso válido.
        let main_pid = unsafe { GetProcessId(process.0) };
        let dirs = known_dirs();
        let temp = [dirs.temp.clone(), format!(r"{}\Temp", dirs.windows), format!(r"{}\SystemTemp", dirs.windows)];
        let system = [dirs.system32.clone(), format!(r"{}\SysWOW64", dirs.windows)];
        // Con los nombres largos, como los archivos de los procesos con que se comparan.
        let mut own: Vec<String> = ctx.own_dirs.iter().cloned().map(long_form).collect();
        // La carpeta del desinstalador también, salvo que sea una carpeta general
        // («C:\Program Files»): entonces todo lo instalado contaría como suyo.
        let general = [
            &dirs.program_files, &dirs.program_files_x86, &dirs.common_files, &dirs.common_files_x86,
            &dirs.program_data, &dirs.windows, &dirs.users, &dirs.user_profile, &dirs.app_data, &dirs.local_app_data,
        ];
        own.extend(winpath::parent(exe).map(long_form).filter(|d| !winpath::is_root(d) && !general.iter().any(|g| winpath::eq(d, g))));
        let mut buf = vec![0u16; 32_768];
        let _waiting = Waiting;
        Waiting::set(vec![main_pid]);
        let mut policy = UninstallWait::new(WaitKind::Process, Instant::now());
        let mut gone = wait::Gone::No;
        let mut checked: Option<Instant> = None;
        loop {
            if ctx.cancel.load(Ordering::Relaxed) {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let main = !wait_object(&process, 200);
            let helpers = match (&job, in_job) {
                (Some(j), true) => {
                    let mut pids = job_pids(j.0).unwrap_or_default();
                    pids.push(main_pid);
                    Waiting::set(pids);
                    job_helpers(j.0, main_pid, &own, &temp, &system, &mut buf)
                }
                _ => 0,
            };
            let now = Instant::now();
            // El registro y las carpetas se miran como mucho una vez por segundo.
            if checked.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
                gone = (ctx.gone)();
                checked = Some(now);
            }
            if policy.tick(now, gone, Some(Running { main, helpers })).is_some() {
                break;
            }
            if !main {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        if wait_object(&process, 0) { Ok(Some(exit_code(&process)? as i32)) } else { Ok(None) }
    }

    fn open_url(&self, url: &str) -> io::Result<()> {
        let Some(url) = wait::launcher_url(url) else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("dirección no válida: {url}")));
        };
        // Se la pasa el Explorador que ya está abierto (sin permisos de administrador): así el
        // lanzador no arranca como administrador. Este explorer.exe entrega la orden y se cierra.
        let explorer = format!(r"{}\explorer.exe", known_dirs().windows);
        let (process, thread) = create_suspended(&explorer, &format!("\"{explorer}\" \"{url}\""))?;
        resume_thread(&thread)?;
        drop((process, thread));
        Ok(())
    }

    fn stop_and_delete_service(&self, name: &str) -> io::Result<()> {
        let scm = open_scm()?;
        let svc = match open_service(&scm, name, SERVICE_STOP | SERVICE_QUERY_STATUS | windows_sys::Win32::Storage::FileSystem::DELETE) {
            Ok(s) => s,
            Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST) => return Ok(()),
            Err(e) => return Err(e),
        };
        if service_state(&svc) != Some(SERVICE_STOPPED) {
            // Si no se puede detener (ya parado, no acepta control), se intenta borrar igualmente.
            service_stop(&svc);
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                match service_state(&svc) {
                    Some(SERVICE_STOPPED) | None => break,
                    _ => std::thread::sleep(Duration::from_millis(250)),
                }
            }
        }
        match service_delete(&svc) {
            Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_MARKED_FOR_DELETE) => Ok(()),
            other => other,
        }
    }

    fn delete_task(&self, name: &str) -> io::Result<()> {
        check_output(run_hidden(&system_exe("schtasks.exe"), &["/Delete", "/TN", name, "/F"])?, console_text)
    }

    fn create_task_from_xml(&self, name: &str, xml_path: &str) -> io::Result<()> {
        check_output(run_hidden(&system_exe("schtasks.exe"), &["/Create", "/TN", name, "/XML", xml_path, "/F"])?, console_text)
    }

    fn create_restore_point(&self, description: &str) -> io::Result<()> {
        if let Err(e) = shell::create_restore_point(description) {
            match shell::points_missing(&e) {
                Some(why) => return Err(io::Error::new(io::ErrorKind::Unsupported, why)),
                None => powershell_do("Checkpoint-Computer -Description $env:RAIZ_ARG -RestorePointType APPLICATION_UNINSTALL", description)?,
            }
        }
        // A veces dice que sí y no lo crea: se mira en su lista. Si no la da (o tarda), se le cree.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let script = "$ErrorActionPreference='Stop'; ConvertTo-Json -Compress @(Get-ComputerRestorePoint | ForEach-Object { @{ name = $_.Description; age = [long]((Get-Date) - $_.ConvertToDateTime($_.CreationTime)).TotalMinutes } })";
            drop(tx.send(ps_json(script, "")));
        });
        let Ok(Some(serde_json::Value::Array(list))) = rx.recv_timeout(Duration::from_secs(30)) else { return Ok(()) };
        let list: Vec<(String, i64)> = list.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["age"].as_i64()?))).collect();
        point_made(&list, description)
    }

    fn no_restore_points(&self) -> Option<&'static str> {
        shell::no_restore_points()
    }

    fn open_protection(&self) -> io::Result<()> {
        shell::open_protection()
    }

    fn store_apps(&self) -> Vec<StoreApp> {
        // Las apps de quien mira la pantalla, no las de la cuenta que dio los permisos.
        let user = session::foreign().map(|s| s.sid.as_str()).unwrap_or_default();
        let who = if user.is_empty() { "" } else { "-User $env:RAIZ_ARG" };
        // Las dos listas de una vez: abrir PowerShell es lo que más tarda.
        let script = format!(
            "$start = try {{ @(Get-StartApps | Select-Object Name,AppID) }} catch {{ @() }}; \
             ConvertTo-Json -Compress -Depth 3 @{{ start = $start; packages = @(Get-AppxPackage {who} | Select-Object Name,PackageFullName,PackageFamilyName,Publisher,Version,InstallLocation,IsFramework,NonRemovable,SignatureKind) }}"
        );
        let Some(both) = ps_json(&script, user) else { return Vec::new() };
        parse_store_apps(&both["packages"], &both["start"], user.is_empty())
    }

    fn package_text(&self, full_name: &str, resource: &str) -> Option<String> {
        shell::package_text(full_name, resource)
    }

    fn all_store_apps(&self) -> io::Result<Vec<StoreApp>> {
        let pkgs = ps_json(
            "$ErrorActionPreference='Stop'; ConvertTo-Json -Compress @(Get-AppxPackage -AllUsers | Select-Object Name,PackageFullName,PackageFamilyName,Publisher,Version,InstallLocation,IsFramework,NonRemovable,SignatureKind)",
            "",
        );
        match pkgs {
            Some(serde_json::Value::Null) | None => Err(io::Error::other("no se pudieron leer las apps de la Store")),
            Some(v) => Ok(parse_store_apps(&v, &serde_json::Value::Null, false)),
        }
    }

    fn device_drive(&self, device: &str) -> Option<String> {
        shell::device_drive(device)
    }

    fn remove_store_app(&self, full_name: &str, last: bool) -> io::Result<()> {
        let mut script = match session::foreign() {
            // El SID solo lleva letras, cifras y guiones: lo da Windows.
            Some(s) => format!("Remove-AppxPackage -Package $env:RAIZ_ARG -User '{}'", s.sid),
            None => "Remove-AppxPackage -Package $env:RAIZ_ARG".to_string(),
        };
        if last {
            // La primera vez Windows suelta la app y la segunda borra los archivos; si no, los borra
            // cuando le parece. La app ya se ha ido: si esto no sale, no es que haya fallado.
            script += &format!("; foreach ($i in 1..3) {{ try {{ $left = @({SAME_APP}); if (-not $left) {{ break }}; $left | ForEach-Object {{ Remove-AppxPackage -Package $_.PackageFullName -AllUsers }} }} catch {{ }} }}");
        }
        powershell_do(&script, full_name).map_err(|e| io::Error::other(crate::text::store_reason(&e.to_string()).to_string()))
    }

    fn store_app_users(&self, full_name: &str) -> io::Result<Vec<String>> {
        let script = format!("$ErrorActionPreference='Stop'; ConvertTo-Json -Compress @({SAME_APP} | ForEach-Object {{ $_.PackageUserInformation }} | Where-Object {{ [string]$_.InstallState -eq 'Installed' }} | ForEach-Object {{ [string]$_.UserSecurityId.Sid }})");
        ps_json(&script, full_name).and_then(|v| serde_json::from_value(v).ok()).ok_or_else(|| io::Error::other("no se pudieron leer las apps de la Store"))
    }

    fn short_path(&self, path: &str) -> Option<String> {
        let w = to_wide(guard::plain(path));
        let mut buf = vec![0u16; 32768];
        // SAFETY: `w` termina en NUL; `buf` tiene la capacidad indicada.
        let n = unsafe { GetShortPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() { return None }
        let s = from_wide(&buf[..n]);
        Some(s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s))
    }

    fn file_icon(&self, path: &str, size: u32) -> Option<IconImage> {
        if let Some(app) = path.strip_prefix(crate::store::APPS_FOLDER) {
            return shell::app_icon(app, size);
        }
        let (file, index) = split_icon_spec(path);
        if file.is_empty() || size == 0 {
            return None;
        }
        let icon = extract_icon(&file, index, size)?;
        icon_to_rgba(&icon)
    }

    fn pick_window_process(&self, timeout: Duration, cancel: &AtomicBool) -> Option<ProcessInfo> {
        let deadline = Instant::now() + timeout;
        let me = std::process::id();
        // Espera a que se suelte el botón con el que se pidió la selección.
        while lbutton_down() {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        loop {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return None;
            }
            if lbutton_down()
                && let Some(pid) = pid_under_cursor()
                && pid != me {
                return self.processes().into_iter().find(|p| p.pid == pid);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn notify_changes(&self) {
        notify_shell();
        broadcast_setting_change();
    }

    fn is_elevated(&self) -> bool {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: seudo-handle del proceso actual; `token` recibe un handle que cierra el guard.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return false;
        }
        let Some(token) = Handle::new(token) else { return false };
        // SAFETY: TOKEN_ELEVATION es POD de salida con el tamaño indicado.
        unsafe {
            let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut ret = 0u32;
            let ok = GetTokenInformation(
                token.0,
                TokenElevation,
                (&mut elev as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret,
            );
            ok != 0 && elev.TokenIsElevated != 0
        }
    }

    fn user_language(&self) -> String {
        let mut buf = [0u16; 85];
        // SAFETY: LOCALE_NAME_MAX_LENGTH (85) elementos escribibles.
        let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 { "en-US".to_string() } else { from_wide(&buf) }
    }

    fn user_sid(&self) -> Option<String> {
        session::user_sid()
    }

    fn file_info(&self, path: &str) -> Option<FileInfo> {
        shell::file_info(path)
    }

    fn disk_space(&self, path: &str) -> Option<DiskSpace> {
        shell::disk_space(path)
    }

    fn set_task_enabled(&self, name: &str, enabled: bool) -> io::Result<()> {
        shell::set_task_enabled(name, enabled)
    }

    fn open_web(&self, url: &str) -> io::Result<()> {
        shell::open_web(url)
    }

    fn show_in_explorer(&self, path: &str) -> io::Result<()> {
        shell::show_in_explorer(path)
    }

    fn https_get(&self, host: &str, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
        shell::https_get(host, path, max_bytes)
    }

    fn recycle_bin(&self) -> Option<RecycleBin> {
        shell::recycle_bin()
    }

    fn empty_recycle_bin(&self) -> io::Result<()> {
        shell::empty_recycle_bin()
    }

    fn show_uninstaller_window(&self) -> bool {
        let pids = WAITING.lock().unwrap_or_else(|e| e.into_inner()).clone();
        !pids.is_empty() && shell::bring_to_front(&pids)
    }

    fn volume_serial(&self, drive: &str) -> Option<u32> {
        let root = to_wide(format!(r"{}\", drive.trim_end_matches('\\')));
        let mut serial = 0u32;
        // SAFETY: `root` termina en NUL; solo se pide el número de serie.
        let ok = unsafe {
            GetVolumeInformationW(root.as_ptr(), std::ptr::null_mut(), 0, &mut serial, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0)
        };
        (ok != 0 && serial != 0).then_some(serial)
    }

    fn files_in_use(&self, files: &[String]) -> Option<bool> {
        shell::files_in_use(files)
    }

    fn decode_ansi(&self, bytes: &[u8]) -> Option<String> {
        shell::decode_ansi(bytes)
    }

    fn resolve_shortcut(&self, path: &str) -> Option<String> {
        shell::resolve_shortcut(path)
    }

    fn computer_name(&self) -> Option<String> {
        shell::computer_name()
    }
}

/// Procesos del desinstalador que se está esperando, para poder enseñar su ventana.
static WAITING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Olvida los procesos al terminar de esperar, pase lo que pase.
struct Waiting;

impl Waiting {
    fn set(pids: Vec<u32>) {
        *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = pids;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        Self::set(Vec::new());
    }
}

// ---------------------------------------------------------------- Carpetas conocidas

fn known_folder(id: &GUID) -> Option<String> {
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: `out` recibe una cadena asignada por el sistema que se libera con CoTaskMemFree.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, session::foreign().map_or(std::ptr::null_mut(), |s| s.token()), &mut out);
        if hr < 0 || out.is_null() {
            if !out.is_null() {
                CoTaskMemFree(out.cast());
            }
            return None;
        }
        let mut len = 0usize;
        while *out.add(len) != 0 {
            len += 1;
        }
        let s = from_wide(std::slice::from_raw_parts(out, len));
        CoTaskMemFree(out.cast());
        Some(s)
    }
}

fn trim_dir(s: String) -> String {
    let t = s.trim_end_matches('\\');
    if t.is_empty() { s } else { t.to_string() }
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty()).map(trim_dir)
}

/// Variables que cambian con la cuenta.
const USER_VARS: &[&str] = &["userprofile", "appdata", "localappdata", "temp", "tmp", "username", "homepath", "homedrive", "onedrive", "onedriveconsumer", "onedrivecommercial"];

/// Carpeta temporal de quien mira la pantalla.
fn user_temp(local_app_data: &str, user_profile: &str) -> String {
    if session::foreign().is_none() {
        return trim_dir(std::env::temp_dir().to_string_lossy().into_owned());
    }
    let own = WinRegistry.string(Hive::CurrentUser, "Environment", "TEMP").unwrap_or_default();
    let env = HashMap::from([("userprofile".to_string(), user_profile.to_string()), ("localappdata".to_string(), local_app_data.to_string())]);
    let own = trim_dir(crate::platform::expand_env(&own, &env));
    if own.as_bytes().get(1) == Some(&b':') && !own.contains('%') { own } else { format!(r"{local_app_data}\Temp") }
}

fn known_dirs() -> KnownDirs {
    let get = |id: &GUID, fallback: &dyn Fn() -> String| trim_dir(known_folder(id).unwrap_or_else(fallback));

    let system_drive = format!(r"{}\", env_var("SystemDrive").unwrap_or_else(|| "C:".into()));
    let drive = system_drive.trim_end_matches('\\').to_string();
    let windows = get(&FOLDERID_Windows, &|| {
        env_var("SystemRoot").or_else(|| env_var("windir")).unwrap_or_else(|| format!(r"{drive}\Windows"))
    });
    let system32 = get(&FOLDERID_System, &|| format!(r"{windows}\System32"));
    let program_files = get(&FOLDERID_ProgramFiles, &|| {
        env_var("ProgramFiles").unwrap_or_else(|| format!(r"{drive}\Program Files"))
    });
    let program_files_x86 = get(&FOLDERID_ProgramFilesX86, &|| {
        env_var("ProgramFiles(x86)").unwrap_or_else(|| format!(r"{drive}\Program Files (x86)"))
    });
    let common_files = get(&FOLDERID_ProgramFilesCommon, &|| {
        env_var("CommonProgramFiles").unwrap_or_else(|| format!(r"{program_files}\Common Files"))
    });
    let common_files_x86 = get(&FOLDERID_ProgramFilesCommonX86, &|| {
        env_var("CommonProgramFiles(x86)").unwrap_or_else(|| format!(r"{program_files_x86}\Common Files"))
    });
    let program_data = get(&FOLDERID_ProgramData, &|| {
        env_var("ProgramData").unwrap_or_else(|| format!(r"{drive}\ProgramData"))
    });
    let users = get(&FOLDERID_UserProfiles, &|| format!(r"{drive}\Users"));
    let public = get(&FOLDERID_Public, &|| env_var("PUBLIC").unwrap_or_else(|| format!(r"{users}\Public")));
    let user_profile = get(&FOLDERID_Profile, &|| {
        env_var("USERPROFILE").unwrap_or_else(|| {
            let user = env_var("USERNAME").unwrap_or_else(|| "user".into());
            format!(r"{users}\{user}")
        })
    });
    let app_data = get(&FOLDERID_RoamingAppData, &|| {
        env_var("APPDATA").unwrap_or_else(|| format!(r"{user_profile}\AppData\Roaming"))
    });
    let local_app_data = get(&FOLDERID_LocalAppData, &|| {
        env_var("LOCALAPPDATA").unwrap_or_else(|| format!(r"{user_profile}\AppData\Local"))
    });
    let local_low = get(&FOLDERID_LocalAppDataLow, &|| format!(r"{user_profile}\AppData\LocalLow"));
    let documents = get(&FOLDERID_Documents, &|| format!(r"{user_profile}\Documents"));
    let downloads = get(&FOLDERID_Downloads, &|| format!(r"{user_profile}\Downloads"));
    let desktop = get(&FOLDERID_Desktop, &|| format!(r"{user_profile}\Desktop"));
    let public_desktop = get(&FOLDERID_PublicDesktop, &|| format!(r"{public}\Desktop"));
    let pictures = get(&FOLDERID_Pictures, &|| format!(r"{user_profile}\Pictures"));
    let music = get(&FOLDERID_Music, &|| format!(r"{user_profile}\Music"));
    let videos = get(&FOLDERID_Videos, &|| format!(r"{user_profile}\Videos"));
    let start_menu = get(&FOLDERID_Programs, &|| format!(r"{app_data}\Microsoft\Windows\Start Menu\Programs"));
    let common_start_menu = get(&windows_sys::Win32::UI::Shell::FOLDERID_CommonPrograms, &|| {
        format!(r"{program_data}\Microsoft\Windows\Start Menu\Programs")
    });
    // Windows guarda a veces esta ruta con nombres cortos (C:\Users\FRANCI~1\...).
    let temp = long_form(user_temp(&local_app_data, &user_profile));

    KnownDirs {
        quarantine: format!(r"{program_data}\Raiz\quarantine"),
        settings: format!(r"{app_data}\Raiz"),
        system_drive,
        windows,
        system32,
        program_files,
        program_files_x86,
        common_files,
        common_files_x86,
        program_data,
        users,
        public,
        user_profile,
        app_data,
        local_app_data,
        local_low,
        temp,
        documents,
        downloads,
        desktop,
        public_desktop,
        pictures,
        music,
        videos,
        start_menu,
        common_start_menu,
    }
}

/// Plataforma real del equipo.
pub fn platform() -> anyhow::Result<Platform> {
    // Un lector de tarjetas vacío no saca la ventana «No hay ningún disco en la unidad».
    // SAFETY: SetErrorMode no tiene precondiciones.
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetErrorMode(windows_sys::Win32::System::Diagnostics::Debug::SEM_FAILCRITICALERRORS) };
    let dirs = known_dirs();
    let mut env: HashMap<String, String> =
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().to_lowercase(), v.to_string_lossy().into_owned())).collect();
    if session::foreign().is_some() {
        env.retain(|k, _| !USER_VARS.contains(&k.as_str()));
    }
    for (k, v) in dirs.env_map() {
        env.entry(k).or_insert(v);
    }
    Ok(Platform {
        reg: Arc::new(WinRegistry),
        fs: Arc::new(WinFs),
        sys: Arc::new(WinSystem),
        dirs,
        env: Arc::new(env),
        demo: false,
    })
}

// ---------------------------------------------------------------- Pruebas (bajo Wine o Windows)

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::platform::{REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD, REG_SZ};

    const KEY: &str = r"Software\RaizTest";

    #[test]
    fn registry_roundtrip() {
        let reg = WinRegistry;
        let path = format!(r"{KEY}\roundtrip\sub");
        let _ = reg.delete_key_tree(Hive::CurrentUser, KEY);
        assert!(!reg.key_exists(Hive::CurrentUser, &path));
        reg.create_key(Hive::CurrentUser, &path).unwrap();
        assert!(reg.key_exists(Hive::CurrentUser, &path));

        let vals = vec![
            RegValue::sz("s", "héllo ñ"),
            RegValue::expand_sz("e", "%TEMP%\\x"),
            RegValue::dword("d", 0xDEADBEEF),
            RegValue::qword("q", u64::MAX - 5),
            RegValue::binary("b", &[0, 1, 2, 255]),
            RegValue::multi_sz("m", &["uno", "dos"]),
            RegValue::sz("", "predeterminado"),
        ];
        for v in &vals {
            reg.set_value(Hive::CurrentUser, &path, v).unwrap();
        }
        let got = reg.values(Hive::CurrentUser, &path);
        assert_eq!(got.len(), vals.len());
        for v in &vals {
            let g = got.iter().find(|g| g.name == v.name).unwrap_or_else(|| panic!("falta {}", v.name));
            assert_eq!(g, v);
        }
        assert_eq!(reg.value(Hive::CurrentUser, &path, "d").unwrap().kind, REG_DWORD);
        assert_eq!(reg.value(Hive::CurrentUser, &path, "q").unwrap().kind, REG_QWORD);
        assert_eq!(reg.value(Hive::CurrentUser, &path, "b").unwrap().kind, REG_BINARY);
        assert_eq!(reg.value(Hive::CurrentUser, &path, "m").unwrap().kind, REG_MULTI_SZ);
        assert_eq!(reg.value(Hive::CurrentUser, &path, "e").unwrap().kind, REG_EXPAND_SZ);
        assert_eq!(reg.string(Hive::CurrentUser, &path, "").as_deref(), Some("predeterminado"));
        assert_eq!(reg.value(Hive::CurrentUser, &path, "s").unwrap().kind, REG_SZ);

        assert_eq!(reg.subkeys(Hive::CurrentUser, &format!(r"{KEY}\roundtrip")), vec!["sub".to_string()]);
        reg.delete_value(Hive::CurrentUser, &path, "s").unwrap();
        assert!(reg.value(Hive::CurrentUser, &path, "s").is_none());

        reg.delete_key_tree(Hive::CurrentUser, KEY).unwrap();
        assert!(!reg.key_exists(Hive::CurrentUser, KEY));
        // Borrar algo que no existe no falla.
        reg.delete_key_tree(Hive::CurrentUser, KEY).unwrap();
    }

    #[test]
    fn filesystem_ops() {
        let fs = WinFs;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        let sub = format!(r"{root}\Sub");
        fs.create_dir_all(&sub).unwrap();
        fs.write_file(&format!(r"{sub}\File.TXT"), b"hello").unwrap();
        fs.write_file(&format!(r"{root}\b.bin"), &[0u8; 10]).unwrap();

        let mut names: Vec<String> = fs.list_dir(&root).into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, vec!["Sub".to_string(), "b.bin".to_string()]);

        // Mayúsculas reales aunque se pida en minúsculas.
        let st = fs.stat(&format!(r"{}\sub\file.txt", root)).unwrap();
        assert_eq!(st.name, "File.TXT");
        assert_eq!(st.size, 5);
        assert!(!st.is_dir && !st.is_link);
        assert!(st.modified.is_some());
        assert!(fs.stat(&sub).unwrap().is_dir);
        assert!(fs.stat(&format!(r"{root}\nope")).is_none());

        assert_eq!(fs.dir_size(&root), 15);
        assert_eq!(fs.read_file(&format!(r"{sub}\File.TXT"), 3).unwrap(), b"hel");

        fs.rename(&sub, &format!(r"{root}\Moved")).unwrap();
        assert!(!fs.exists(&sub));
        assert!(fs.exists(&format!(r"{root}\Moved\File.TXT")));
        fs.copy_file(&format!(r"{root}\b.bin"), &format!(r"{root}\c.bin")).unwrap();
        fs.remove_file(&format!(r"{root}\c.bin")).unwrap();
        fs.remove_dir_all(&format!(r"{root}\Moved")).unwrap();
        assert!(!fs.exists(&format!(r"{root}\Moved")));
        fs.remove_file(&format!(r"{root}\b.bin")).unwrap();
        fs.remove_dir(&root).unwrap();
        assert!(!fs.exists(&root));
    }

    #[test]
    fn processes_contains_self() {
        let procs = WinSystem.processes();
        let me = std::process::id();
        let p = procs.iter().find(|p| p.pid == me).expect("proceso actual");
        let exe = std::env::current_exe().unwrap();
        let got = p.exe.as_deref().expect("exe del proceso actual");
        assert!(got.to_lowercase().ends_with(&exe.file_name().unwrap().to_string_lossy().to_lowercase()));
        assert!(p.memory > 0);
    }

    #[test]
    fn platform_builds_dirs() {
        let p = platform().unwrap();
        assert!(!p.demo);
        let d = &p.dirs;
        for (n, v) in [
            ("windows", &d.windows),
            ("system32", &d.system32),
            ("program_files", &d.program_files),
            ("program_data", &d.program_data),
            ("user_profile", &d.user_profile),
            ("app_data", &d.app_data),
            ("local_app_data", &d.local_app_data),
            ("temp", &d.temp),
            ("start_menu", &d.start_menu),
            ("quarantine", &d.quarantine),
            ("settings", &d.settings),
        ] {
            assert!(!v.is_empty(), "{n} vacío");
            assert!(!v.ends_with('\\'), "{n} termina en barra: {v}");
        }
        assert_eq!(d.system_drive.len(), 3);
        assert!(p.env.contains_key("appdata") || p.env.contains_key("windir"));
        assert!(p.env.keys().all(|k| *k == k.to_lowercase()));
    }

    #[test]
    fn run_and_wait_exit_code() {
        let cmd = format!(r"{}\cmd.exe", known_dirs().system32);
        let cancel = AtomicBool::new(false);
        let r = WinSystem.run_and_wait(&cmd, &format!("\"{cmd}\" /c exit 3"), &WaitCtx::plain(&cancel)).unwrap();
        assert_eq!(r, Some(3));
    }

    /// Copia cmd.exe en `dir` como `name` y lo deja dando vueltas en segundo plano desde un
    /// «desinstalador» (otro cmd, el de Windows o uno en esa misma carpeta). Devuelve lo que tardó
    /// `run_and_wait` y si la copia seguía viva.
    fn run_with_child(dir: &str, name: &str, loops: u64, beside: bool) -> (io::Result<Option<i32>>, Duration, bool) {
        let mut cmd = format!(r"{}\cmd.exe", known_dirs().system32);
        std::fs::create_dir_all(dir).unwrap();
        for copy in [name, "quita.exe"] {
            std::fs::copy(&cmd, format!(r"{dir}\{copy}")).unwrap();
        }
        // Se abren como los abriría Windows: con la ruta corta, si la carpeta la tiene.
        let shown = WinSystem.short_path(dir).unwrap_or(dir.to_string());
        let child = format!(r"{shown}\{name}");
        if beside {
            cmd = format!(r"{shown}\quita.exe");
        }
        let line = format!(r#""{cmd}" /c start "" /b "{child}" /c "for /l %i in (1,1,{loops}) do @rem""#);
        let cancel = AtomicBool::new(false);
        let t0 = Instant::now();
        let r = WinSystem.run_and_wait(&cmd, &line, &WaitCtx::plain(&cancel));
        let took = t0.elapsed();
        let mut alive = false;
        for (pid, exe) in snapshot_processes() {
            if exe.eq_ignore_ascii_case(name) {
                alive = true;
                if let Some(h) = open_process(PROCESS_TERMINATE, pid) {
                    // SAFETY: handle con permiso PROCESS_TERMINATE.
                    unsafe { TerminateProcess(h.0, 0) };
                }
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(dir);
        (r, took, alive)
    }

    #[test]
    fn does_not_wait_for_foreign_programs() {
        // Como Steam o el navegador: el desinstalador lo deja abierto y no es parte de él.
        let dir = format!(r"{}\RaizPruebaAjeno", known_dirs().system_drive.trim_end_matches('\\'));
        let (r, took, alive) = run_with_child(&dir, "ajeno.exe", 500_000_000, false);
        assert_eq!(r.unwrap(), Some(0));
        assert!(alive, "el programa ajeno debía seguir abierto");
        assert!(took < Duration::from_secs(15), "esperó al programa ajeno: {took:?}");
    }

    #[test]
    fn waits_for_helpers_in_temp() {
        // Como NSIS o Inno: el desinstalador de verdad es una copia en la carpeta temporal.
        let dir = format!(r"{}\RaizPruebaAyudante", known_dirs().temp);
        let (r, took, alive) = run_with_child(&dir, "ayudante.exe", 1_000_000, false);
        assert_eq!(r.unwrap(), Some(0));
        assert!(!alive, "debía esperar a que terminara el ayudante ({took:?})");
        eprintln!("esperó al ayudante {took:?}");
    }

    #[test]
    fn waits_for_helpers_beside_the_uninstaller() {
        // Apuntado con su ruta corta (`C:\RAIZPR~1\quita.exe`), y abre otro de su misma carpeta.
        let dir = format!(r"{}\RaizPruebaVecino", known_dirs().system_drive.trim_end_matches('\\'));
        let (r, took, alive) = run_with_child(&dir, "vecino.exe", 1_000_000, true);
        assert_eq!(r.unwrap(), Some(0));
        assert!(!alive, "debía esperar al que abrió de su misma carpeta ({took:?})");
    }

    #[test]
    fn el_archivo_de_un_proceso_con_su_nombre_largo() {
        // Desde una carpeta de más de ocho letras, abierto con su nombre corto (`RAIZPR~1`).
        let dir = format!(r"{}\RaizPruebaNombreLargo", known_dirs().temp);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = format!(r"{dir}\espera.exe");
        std::fs::copy(system_exe("cmd.exe"), &exe).unwrap();
        let short = WinSystem.short_path(&dir).filter(|s| winpath::has_short_name(s));
        let Some(short) = short else { return eprintln!("esta unidad no da nombres cortos") };
        let (process, _thread) = create_suspended(&format!(r"{short}\espera.exe"), "espera").unwrap();
        let seen = process_exe(&process, &mut vec![0u16; 32_768]);
        // SAFETY: handle propio, recién creado.
        unsafe { TerminateProcess(process.0, 0) };
        wait_object(&process, 5_000);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen.as_deref().is_some_and(|s| winpath::eq(s, &exe)), "{seen:?} no es {exe}");
    }

    #[test]
    fn lo_que_dicen_las_herramientas_de_windows() {
        let run = |line: &str| Command::new(system_exe("cmd.exe")).raw_arg(format!("/c {line}")).creation_flags(CREATE_NO_WINDOW).output().unwrap();
        assert!(check_output(run("exit 0"), console_text).is_ok());
        assert_eq!(check_output(run("exit 7"), console_text).unwrap_err().to_string(), "Windows no dijo por qué: código 7");
        assert_eq!(check_output(run("echo por aqui& exit 1"), console_text).unwrap_err().to_string(), "por aqui");
        assert_eq!(check_output(run("echo por aqui& echo por alli 1>&2& exit 1"), console_text).unwrap_err().to_string(), "por alli", "los errores van primero");
        assert_eq!(console_text(b""), "");
        // Con las letras de MS-DOS, la «á» no es la de siempre: tiene que volver a serlo.
        // SAFETY: GetOEMCP no tiene precondiciones.
        if matches!(unsafe { windows_sys::Win32::Globalization::GetOEMCP() }, 437 | 850) {
            assert_eq!(console_text(b"est\xa0 mal"), "está mal");
        }
    }

    #[test]
    fn un_fallo_de_powershell_se_cuenta_en_una_frase() {
        // Sin PowerShell (Wine) no hay nada que probar.
        if !powershell("exit 0", "").is_ok_and(|o| o.status.success()) {
            return;
        }
        let e = powershell_do("Get-Item -LiteralPath $env:RAIZ_ARG", r"C:\no está «aquí»").unwrap_err().to_string();
        assert!(e.contains("no está «aquí»") && !e.contains('+') && !e.contains("CategoryInfo") && e.lines().count() == 1, "{e:?}");
        assert!(powershell_do("$null = $env:RAIZ_ARG.Length", "algo").is_ok());
        let e = powershell_do("Write-Progress -Activity 'Quitando' -PercentComplete 40; throw 'no se deja'", "").unwrap_err().to_string();
        assert_eq!(e, "no se deja", "sin la barra de progreso delante");
    }

    #[test]
    fn open_url_rejects_non_launcher_addresses() {
        assert_eq!(WinSystem.open_url("https://example.com").unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(WinSystem.open_url(r"C:\Windows\notepad.exe").unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn run_and_wait_cancel() {
        let cmd = format!(r"{}\cmd.exe", known_dirs().system32);
        let cancel = AtomicBool::new(true);
        let err = WinSystem.run_and_wait(&cmd, &format!("\"{cmd}\" /c exit 0"), &WaitCtx::plain(&cancel)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn short_path_and_language() {
        let p = platform().unwrap();
        let s = WinSystem.short_path(&p.dirs.program_files);
        assert!(s.is_some());
        // Ida y vuelta: la forma corta vuelve a la larga.
        let long = WinFs.long_path(s.as_deref().unwrap()).expect("ruta larga");
        assert!(crate::winpath::eq(&long, &p.dirs.program_files), "{long}");
        assert!(!WinSystem.user_language().is_empty());
        let _ = WinSystem.is_elevated();
    }

    #[test]
    fn missing_service_is_ok() {
        // Sin SCM en el entorno (p. ej. Wine mínimo) no hay nada que comprobar.
        if open_scm().is_err() {
            return;
        }
        WinSystem.stop_and_delete_service("RaizServicioInexistente").unwrap();
    }

    #[test]
    fn parses_store_json() {
        let pk: serde_json::Value = serde_json::from_str(
            r#"{"Name":"Foo.App","PackageFullName":"Foo.App_1.0_x64__abc","PackageFamilyName":"Foo.App_abc",
            "Publisher":"CN=\"Foo, Inc.\", O=Foo, C=US","Version":"1.0","InstallLocation":"C:\\x","IsFramework":false,
            "NonRemovable":true,"SignatureKind":3}"#,
        )
        .unwrap();
        let sa: serde_json::Value =
            serde_json::from_str(r#"[{"Name":"Foo Pretty","AppID":"Foo.App_abc!App"}]"#).unwrap();
        let apps = parse_store_apps(&pk, &sa, true);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].display_name.as_deref(), Some("Foo Pretty"));
        assert_eq!((apps[0].app_id.as_deref(), apps[0].in_start, apps[0].opens_several), (Some("Foo.App_abc!App"), Some(true), false));
        let two: serde_json::Value = serde_json::from_str(r#"[{"Name":"Agenda","AppID":"Foo.App_abc!A"},{"Name":"Correo","AppID":"foo.app_abc!B"}]"#).unwrap();
        let app = &parse_store_apps(&pk, &two, true)[0];
        assert_eq!((app.display_name.as_deref(), app.opens_several), (Some("Agenda"), true));
        // Sin menú Inicio, o con el de otra persona, no se sabe si sale.
        let other: serde_json::Value = serde_json::from_str(r#"[{"Name":"Otra","AppID":"Otra_abc!App"}]"#).unwrap();
        let listed = |start: &serde_json::Value, mine| parse_store_apps(&pk, start, mine)[0].in_start;
        assert_eq!((listed(&other, true), listed(&other, false), listed(&serde_json::Value::Null, true)), (Some(false), None, None));
        assert_eq!(apps[0].publisher.as_deref(), Some("Foo, Inc."));
        assert_eq!(apps[0].signature_kind, "Store");
        assert!(apps[0].non_removable && !apps[0].is_framework);
        assert_eq!(publisher_cn("CN=Acme, O=X"), "Acme");
    }

    /// Lo que haya en este Windows: cada una con un nombre que se lee y, si se abre, su icono.
    /// Las órdenes de verdad: PowerShell las entiende y su respuesta se sabe leer.
    #[test]
    fn quien_tiene_una_app_de_la_store() {
        // Sin permisos de administrador, Windows no lo dice.
        let Ok(apps) = WinSystem.all_store_apps() else { return };
        let Some(app) = apps.iter().find(|a| !a.is_framework) else { return };
        let users = WinSystem.store_app_users(&app.full_name).unwrap();
        println!("{} la tienen {users:?}", app.full_name);
        assert!(users.iter().all(|s| s.starts_with("S-1-")), "{users:?}");
        assert_eq!(WinSystem.store_app_users("Raiz.NoExiste_1.0.0.0_x64__8wekyb3d8bbwe").unwrap(), Vec::<String>::new());
    }

    /// El icono de una app, hecho por Windows: no lleva ninguna ruta, pero dice cuál es.
    #[test]
    fn icono_de_una_app_de_la_store() {
        let p = platform().unwrap();
        let path = format!(r"{}\raiz-icono-{}.lnk", p.dirs.temp, std::process::id());
        // La de Configuración está en todos los Windows.
        powershell_do(r"$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:RAIZ_ARG); $s.TargetPath = 'shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel'; $s.Save()", &path).unwrap();
        let link = crate::lnk::read(&p, &path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(link.map(|l| (l.app, l.target)), Some((Some("windows.immersivecontrolpanel_cw5n1h2txyewy".into()), None)));
    }

    #[test]
    fn apps_de_la_store_de_verdad() {
        let p = platform().unwrap();
        for a in crate::inventory::store_programs(&p) {
            assert!(!a.name.trim().is_empty() && !a.name.contains("ms-resource"), "{a:?}");
            let icon = a.display_icon.as_deref().and_then(|i| p.sys.file_icon(i, 48));
            if let Some(i) = &icon {
                assert_eq!(i.rgba.len(), (i.width * i.height * 4) as usize);
                assert!(i.rgba.as_chunks::<4>().0.iter().any(|c| c[3] > 0), "icono vacío: {}", a.name);
            }
            println!("{} | {:?} | pieza={} | {:?} | {:?} bytes | icono={:?}", a.name, a.publisher, a.is_runtime, a.display_icon, crate::store::size(&p, &a), icon.map(|i| (i.width, i.height)));
        }
    }

    #[test]
    fn colores_sin_multiplicar() {
        let mut px = [0, 0, 128, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        unmultiply(&mut px);
        assert_eq!(px, [255, 0, 0, 128, 30, 20, 10, 255, 0, 0, 0, 0]);
        let mut flat = [1, 2, 3, 0];
        unmultiply(&mut flat);
        assert_eq!(flat, [3, 2, 1, 255]);
    }

    #[test]
    fn icon_spec_parsing() {
        assert_eq!(split_icon_spec(r#""C:\a b\x.exe",-12"#), (r"C:\a b\x.exe".to_string(), -12));
        assert_eq!(split_icon_spec(r"C:\x.dll,3"), (r"C:\x.dll".to_string(), 3));
        assert_eq!(split_icon_spec(r"C:\x.ico"), (r"C:\x.ico".to_string(), 0));
    }

    #[test]
    fn file_icon_of_explorer_or_none() {
        // Wine puede no tener iconos en todos los ejecutables: solo se comprueba la coherencia.
        let p = platform().unwrap();
        let exe = format!(r"{}\notepad.exe", p.dirs.windows);
        if let Some(img) = WinSystem.file_icon(&exe, 32) {
            assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
        }
    }
}
