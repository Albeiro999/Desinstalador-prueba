//! Funciones sueltas de Windows que no tocan archivos ni el registro: datos de un programa, el
//! disco, la papelera, tareas programadas, el Explorador, la red...

use std::ffi::c_void;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{SIZE, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, STGM_READ};
use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SLR_NO_UI, SLR_NOSEARCH, SLR_NOUPDATE, ShellLink};
use windows::core::{BSTR, HSTRING, Interface, PCWSTR};
use windows_sys::Win32::Foundation::{ERROR_MOD_NOT_FOUND, ERROR_MORE_DATA, ERROR_SERVICE_DISABLED, ERROR_SUCCESS, HWND, LPARAM};
use windows_sys::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH, WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
    WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetFileVersionInfoSizeW, GetFileVersionInfoW, GetLogicalDrives, QueryDosDeviceW, VerQueryValueW};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::RestartManager::{CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession};
use windows_sys::Win32::System::Restore::{APPLICATION_UNINSTALL, BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, RESTOREPOINTINFOW, STATEMGRSTATUS};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::System::WindowsProgramming::GetComputerNameW;
use windows_sys::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHLoadIndirectString, SHQUERYRBINFO, SHQueryRecycleBinW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
    SetForegroundWindow, ShowWindowAsync,
};
use windows_sys::core::BOOL;
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};

use super::session;
use super::windows::{from_wide, last_error, shell_bitmap_to_rgba, to_wide};
use crate::model::{DiskSpace, FileInfo, IconImage, RecycleBin};
use crate::platform::PROTECTION_OFF;
use crate::store::APPS_FOLDER;

fn bad_input(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_string())
}

fn com_error(what: &str, e: windows::core::Error) -> io::Error {
    io::Error::other(format!("{what}: {e}"))
}

/// Carpeta de Windows (`C:\Windows`), la de verdad del equipo y no la de una variable de entorno.
fn windows_dir() -> Option<String> {
    let mut buf = [0u16; 260];
    // SAFETY: búfer propio con su tamaño en caracteres.
    let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() { None } else { Some(from_wide(&buf[..n])) }
}

/// Programa de Windows con su ruta completa: por el nombre solo, Windows podría tomar otro.
fn windows_exe(name: &str) -> io::Result<String> {
    let dir = windows_dir().ok_or_else(|| io::Error::other("no se encontró la carpeta de Windows"))?;
    Ok(format!(r"{}\{name}", dir.trim_end_matches('\\')))
}

/// Ruta absoluta local con letra de unidad: `C:\...`. Nada de red, `\\?\` ni rutas relativas.
fn is_local_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' && !path.chars().any(|c| c.is_control() || c == '"')
}

// ---------------------------------------------------------------- Datos de un programa

/// Recurso de versión en memoria, alineado y con un margen de ceros detrás: Windows se fía de
/// las longitudes que trae el propio recurso, y si mienten, lee de más.
struct Block {
    buf: Vec<u64>,
    len: usize,
}

// Tres niveles de recurso, cada uno con hasta 64 KiB que se pueden salir de lo anterior.
const SLACK: usize = 0x4_0000;

impl Block {
    fn new(len: usize) -> Block {
        Block { buf: vec![0; (len + SLACK) / 8 + 1], len }
    }

    #[cfg(test)]
    fn from_bytes(b: &[u8]) -> Block {
        let mut k = Block::new(b.len());
        k.bytes_mut()[..b.len()].copy_from_slice(b);
        k
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: u64 se puede ver como bytes; la longitud es la del búfer entero.
        unsafe { std::slice::from_raw_parts_mut(self.buf.as_mut_ptr().cast(), self.buf.len() * 8) }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: igual que arriba, solo lectura y solo los bytes que son del recurso.
        unsafe { std::slice::from_raw_parts(self.buf.as_ptr().cast(), self.len) }
    }

    /// Lo que devuelve Windows (`p`, `n` bytes) solo vale si cae dentro del recurso.
    fn slice_at(&self, p: *const c_void, n: usize) -> Option<&[u8]> {
        let off = (p as usize).checked_sub(self.buf.as_ptr() as usize)?;
        self.bytes().get(off..off.checked_add(n)?)
    }

    fn query(&self, sub: &str) -> Option<(*const c_void, usize)> {
        let name = to_wide(sub);
        let mut p: *mut c_void = std::ptr::null_mut();
        let mut n = 0u32;
        // SAFETY: el bloque es válido, alineado y con margen detrás; `name` termina en NUL.
        let ok = unsafe { VerQueryValueW(self.buf.as_ptr().cast(), name.as_ptr(), &mut p, &mut n) };
        (ok != 0 && !p.is_null()).then_some((p.cast_const(), n as usize))
    }

    fn text(&self, sub: &str) -> Option<String> {
        let (p, n) = self.query(sub)?;
        let bytes = self.slice_at(p, n.checked_mul(2)?)?;
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        let s = String::from_utf16_lossy(&units);
        let s = s.trim_matches(|c: char| c.is_whitespace() || c.is_control());
        (!s.is_empty()).then(|| s.to_string())
    }

    fn info(&self) -> Option<FileInfo> {
        let b = self.bytes();
        let top = usize::from(u16::from_le_bytes([*b.first()?, *b.get(1)?]));
        if top < 6 || top > self.len {
            return None;
        }
        let mut tables: Vec<String> = Vec::new();
        if let Some((p, n)) = self.query(r"\VarFileInfo\Translation")
            && let Some(pairs) = self.slice_at(p, n)
        {
            tables.extend(pairs.as_chunks::<4>().0.iter().take(16).map(|c| format!("{:04X}{:04X}", u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]]))));
        }
        for t in ["040904B0", "040904E4", "000004B0"] {
            if !tables.iter().any(|x| x == t) {
                tables.push(t.to_string());
            }
        }
        let field = |name: &str| tables.iter().find_map(|t| self.text(&format!(r"\StringFileInfo\{t}\{name}")));
        let info = FileInfo { description: field("FileDescription"), company: field("CompanyName"), product: field("ProductName") };
        (info.description.is_some() || info.company.is_some() || info.product.is_some()).then_some(info)
    }
}

pub(super) fn file_info(path: &str) -> Option<FileInfo> {
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    let wide = to_wide(path);
    let mut handle = 0u32;
    // SAFETY: `wide` termina en NUL.
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) } as usize;
    if size == 0 || size > 16 << 20 {
        return None;
    }
    let mut block = Block::new(size);
    // SAFETY: el búfer tiene al menos `size` bytes.
    if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size as u32, block.bytes_mut().as_mut_ptr().cast()) } == 0 {
        return None;
    }
    block.info()
}

// ---------------------------------------------------------------- Disco

/// `C:\` de una ruta que empieza por la unidad (con o sin `\\?\`).
fn drive_root(path: &str) -> Option<String> {
    let p = path.strip_prefix(r"\\?\").unwrap_or(path).as_bytes();
    (p.len() >= 2 && p[0].is_ascii_alphabetic() && p[1] == b':' && (p.len() == 2 || p[2] == b'\\' || p[2] == b'/')).then(|| format!("{}:\\", p[0].to_ascii_uppercase() as char))
}

pub(super) fn disk_space(path: &str) -> Option<DiskSpace> {
    let root = to_wide(drive_root(path)?);
    let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
    // SAFETY: `root` termina en NUL y los tres destinos son variables locales.
    if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, &mut total_free) } == 0 {
        return None;
    }
    Some(DiskSpace { total, free })
}

// ---------------------------------------------------------------- COM en un hilo propio

/// Ejecuta `f` en un hilo nuevo con COM iniciado a su manera (no depende de cómo lo tenga quien
/// llama) y espera como mucho `limit`. Si el hilo se cuelga, se queda atrás sin molestar.
fn com_thread<T: Send + 'static>(apartment: COINIT, limit: Duration, f: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        // SAFETY: se empareja con CoUninitialize más abajo; `f` suelta sus objetos COM al terminar.
        let hr = unsafe { CoInitializeEx(None, apartment) };
        let r = if hr.is_ok() {
            let r = f();
            // SAFETY: CoInitializeEx fue bien en este mismo hilo.
            unsafe { CoUninitialize() };
            r
        } else {
            Err(io::Error::other(format!("COM no arrancó ({:#010x})", hr.0)))
        };
        let _ = tx.send(r);
    });
    match rx.recv_timeout(limit) {
        Ok(r) => {
            let _ = thread.join();
            r
        }
        Err(RecvTimeoutError::Timeout) => Err(io::Error::new(io::ErrorKind::TimedOut, "Windows no contestó a tiempo")),
        Err(RecvTimeoutError::Disconnected) => Err(io::Error::other("el hilo de COM se cortó")),
    }
}

// ---------------------------------------------------------------- Apps de la Store

/// Letras, números y lo poco más que lleva el nombre de un paquete o de una app.
fn is_app_id(s: &str) -> bool {
    !s.is_empty() && s.len() < 256 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-!~".contains(c))
}

/// Icono de una app (`familia!App`) como lo enseña el menú Inicio.
pub(super) fn app_icon(app: &str, size: u32) -> Option<IconImage> {
    if !is_app_id(app) || !(8..=256).contains(&size) {
        return None;
    }
    let name = HSTRING::from(format!("{APPS_FOLDER}{app}"));
    let none = |_| io::Error::from(io::ErrorKind::NotFound);
    com_thread(COINIT_APARTMENTTHREADED, Duration::from_secs(5), move || {
        // SAFETY: `name` vive durante la llamada; los objetos COM se crean y se sueltan en este hilo.
        let bmp = unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None).map_err(none)?;
            item.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_ICONONLY).map_err(none)?
        };
        shell_bitmap_to_rgba(bmp.0).ok_or_else(|| io::ErrorKind::InvalidData.into())
    })
    .ok()
}

/// Las formas en que puede estar escrita la referencia a un texto de la app.
fn resource_forms(full_name: &str, resource: &str) -> Vec<String> {
    let key = resource.get("ms-resource:".len()..).unwrap_or_default();
    // Sale de un archivo de la app: solo se le pide a Windows lo que parece uno de sus textos.
    if !is_app_id(full_name) || key.is_empty() || key.len() > 512 || key.chars().any(|c| c.is_control() || "{}?@,\\".contains(c)) {
        return Vec::new();
    }
    let keys = if key.starts_with("//") {
        vec![key.to_string()]
    } else if key.starts_with('/') {
        vec![format!("//{key}")]
    } else {
        vec![format!("///Resources/{key}"), format!("///{key}")]
    };
    keys.into_iter().map(|k| format!("@{{{full_name}?ms-resource:{k}}}")).collect()
}

/// Lo que pone en un texto de una app, en el idioma de Windows.
pub(super) fn package_text(full_name: &str, resource: &str) -> Option<String> {
    resource_forms(full_name, resource).iter().find_map(|form| {
        let w = to_wide(form);
        let mut buf = [0u16; 512];
        // SAFETY: `w` termina en NUL; `buf` va con su tamaño; el último parámetro se deja en nulo.
        let hr = unsafe { SHLoadIndirectString(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, std::ptr::null()) };
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        (hr >= 0).then(|| String::from_utf16_lossy(&buf[..end])).filter(|t| !t.trim().is_empty() && !t.starts_with('@'))
    })
}

// ---------------------------------------------------------------- Tareas programadas

fn read_enabled(svc: &ITaskService, name: &BSTR) -> io::Result<bool> {
    // SAFETY: objetos COM vivos en este hilo.
    unsafe {
        let folder = svc.GetFolder(&BSTR::from("\\")).map_err(|e| com_error("carpeta de tareas", e))?;
        let task = folder.GetTask(name).map_err(|e| com_error("tarea", e))?;
        Ok(task.Enabled().map_err(|e| com_error("estado de la tarea", e))?.0 != 0)
    }
}

fn task_set_enabled(name: &str, on: bool) -> io::Result<()> {
    let bname = BSTR::from(name);
    // SAFETY: objetos COM creados y usados en este hilo, que ya tiene COM iniciado.
    let svc: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }.map_err(|e| com_error("servicio de tareas", e))?;
    let none = VARIANT::default();
    // SAFETY: cuatro VARIANT vacíos = este equipo y esta cuenta.
    unsafe { svc.Connect(&none, &none, &none, &none) }.map_err(|e| com_error("conectar con las tareas", e))?;
    // SAFETY: objetos COM vivos en este hilo.
    unsafe {
        let folder = svc.GetFolder(&BSTR::from("\\")).map_err(|e| com_error("carpeta de tareas", e))?;
        let task = folder.GetTask(&bname).map_err(|e| com_error("tarea", e))?;
        task.SetEnabled(if on { VARIANT_TRUE } else { VARIANT_FALSE }).map_err(|e| com_error("cambiar la tarea", e))?;
    }
    // Se vuelve a leer de cero: lo que cuenta es lo que quedó, no lo que Windows dijo.
    if read_enabled(&svc, &bname)? == on { Ok(()) } else { Err(io::Error::other("la tarea no quedó como se pidió")) }
}

pub(super) fn set_task_enabled(name: &str, enabled: bool) -> io::Result<()> {
    if name.is_empty() || name.len() > 260 || name.chars().any(char::is_control) {
        return Err(bad_input("nombre de tarea no válido"));
    }
    let name = name.to_string();
    com_thread(COINIT_MULTITHREADED, Duration::from_secs(15), move || task_set_enabled(&name, enabled))
}

// ---------------------------------------------------------------- Explorador

/// Solo `https://` sin espacios, comillas ni caracteres de control, y corta.
fn check_url(url: &str) -> io::Result<()> {
    let rest = url.strip_prefix("https://").unwrap_or("");
    if rest.is_empty() || url.len() >= 2000 || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"') {
        return Err(bad_input("dirección no válida"));
    }
    Ok(())
}

/// El Explorador no espera a que termine nada. Los argumentos van tal cual: ya vienen
/// validados y entre comillas, y Rust no debe escapar nada más.
fn run_explorer(args: &str) -> io::Result<()> {
    Command::new(windows_exe("explorer.exe")?).raw_arg(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

pub(super) fn open_web(url: &str) -> io::Result<()> {
    check_url(url)?;
    run_explorer(&format!("\"{url}\""))
}

/// Lo que se le pasa al Explorador: una carpeta se abre, un archivo se selecciona (nunca se ejecuta).
fn explorer_args(path: &str) -> io::Result<String> {
    if !is_local_absolute(path) {
        return Err(bad_input("ruta no válida"));
    }
    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        // Una barra final pegada a la comilla se leería mal; la raíz de la unidad la necesita
        // (y `C:` a secas sería «la carpeta actual de C:»).
        let dir = path.trim_end_matches('\\');
        Ok(if dir.len() > 2 { format!("\"{dir}\"") } else { format!("\"{dir}\\\"") })
    } else {
        Ok(format!("/select,\"{path}\""))
    }
}

pub(super) fn show_in_explorer(path: &str) -> io::Result<()> {
    run_explorer(&explorer_args(path)?)
}

// ---------------------------------------------------------------- Red

/// Handle de WinHTTP que se cierra al salir de ámbito.
struct Http(*mut c_void);

impl Http {
    fn new(h: *mut c_void) -> io::Result<Http> {
        if h.is_null() { Err(last_error()) } else { Ok(Http(h)) }
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        // SAFETY: el handle es válido y propiedad de este guard.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn http_option(h: &Http, option: u32, value: u32) -> bool {
    // SAFETY: handle válido; el valor es un u32 local de 4 bytes.
    unsafe { WinHttpSetOption(h.0, option, (&raw const value).cast(), 4) != 0 }
}

fn check_request(host: &str, path: &str) -> io::Result<()> {
    let host_ok = !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let path_ok = path.starts_with('/') && path.len() < 2000 && path.bytes().all(|b| b.is_ascii_graphic() && b != b'"');
    if host_ok && path_ok { Ok(()) } else { Err(bad_input("petición no válida")) }
}

pub(super) fn https_get(host: &str, path: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
    check_request(host, path)?;
    let (host_w, path_w, agent) = (to_wide(host), to_wide(path), to_wide("Raiz"));
    // SAFETY: textos terminados en NUL; sin proxy explícito (se usa el automático de Windows).
    let session = Http::new(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0) })?;
    // SAFETY: handle válido; milisegundos de resolución, conexión, envío y lectura.
    if unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000) } == 0 {
        return Err(last_error());
    }
    // Solo TLS 1.2 y 1.3; si este Windows no conoce el 1.3, solo el 1.2.
    let _ = http_option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3)
        || http_option(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2);
    // SAFETY: handle y texto válidos.
    let connect = Http::new(unsafe { WinHttpConnect(session.0, host_w.as_ptr(), 443, 0) })?;
    let verb = to_wide("GET");
    // SAFETY: textos terminados en NUL; sin versión, referente ni tipos por defecto.
    let request = Http::new(unsafe {
        WinHttpOpenRequest(connect.0, verb.as_ptr(), path_w.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
    })?;
    // Nada de «sin avisar»: ni redirecciones a http, ni cookies, ni credenciales de Windows.
    let _ = http_option(&request, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP);
    let _ = http_option(&request, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES);
    let _ = http_option(&request, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH);
    let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n".encode_utf16().collect();
    // SAFETY: cabeceras con su longitud en caracteres; sin cuerpo.
    if unsafe { WinHttpSendRequest(request.0, headers.as_ptr(), headers.len() as u32, std::ptr::null(), 0, 0, 0) } == 0 {
        return Err(last_error());
    }
    // SAFETY: petición ya enviada.
    if unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) } == 0 {
        return Err(last_error());
    }
    let mut status = 0u32;
    let mut size = 4u32;
    // SAFETY: con FLAG_NUMBER Windows escribe un u32 en `status`.
    let ok = unsafe { WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), (&raw mut status).cast(), &mut size, std::ptr::null_mut()) };
    if ok == 0 {
        return Err(last_error());
    }
    if status != 200 {
        return Err(io::Error::other(format!("el servidor respondió {status}")));
    }
    // Cada lectura tiene su límite de 10 s; este es el de la respuesta entera.
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let want = max_bytes.saturating_sub(out.len()).saturating_add(1).min(buf.len());
        let mut got = 0u32;
        // SAFETY: `want` no pasa del tamaño del búfer.
        if unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), want as u32, &mut got) } == 0 {
            return Err(last_error());
        }
        if got == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..(got as usize).min(want)]);
        if out.len() > max_bytes {
            return Err(io::Error::other("la respuesta es más grande de lo esperado"));
        }
        if Instant::now() > deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "la respuesta tarda demasiado"));
        }
    }
}

// ---------------------------------------------------------------- Papelera

pub(super) fn recycle_bin() -> Option<RecycleBin> {
    // La papelera es la de la cuenta que mira la pantalla; si Raíz corre con otra, no es esa.
    if session::foreign().is_some() {
        return None;
    }
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: estructura con su tamaño; sin ruta = todas las unidades.
    if unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) } < 0 {
        return None;
    }
    Some(RecycleBin { items: u64::try_from(info.i64NumItems).ok()?, bytes: u64::try_from(info.i64Size).ok()? })
}

/// Vaciar una papelera vacía devuelve un código de error que no lo es: se mira cómo quedó.
fn empty_result(hr: i32, now: impl FnOnce() -> Option<RecycleBin>) -> io::Result<()> {
    if hr >= 0 || now().is_some_and(|b| b.items == 0) {
        return Ok(());
    }
    Err(io::Error::other(format!("Windows no pudo vaciar la papelera ({:#010x})", hr as u32)))
}

pub(super) fn empty_recycle_bin() -> io::Result<()> {
    if session::foreign().is_some() {
        return Err(io::Error::other("Raíz se ejecuta con otra cuenta de Windows: la papelera que vería no es la de quien mira la pantalla"));
    }
    // SAFETY: sin ventana ni ruta (todas las unidades) y sin diálogos.
    let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    empty_result(hr, recycle_bin)
}

// ---------------------------------------------------------------- Ventanas

struct Search<'a> {
    pids: &'a [u32],
    found: Option<(HWND, u32)>,
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` es el `Search` de `bring_to_front`, que sigue vivo durante EnumWindows.
    let search = unsafe { &mut *(lparam as *mut Search) };
    let mut pid = 0u32;
    // SAFETY: cualquier ventana vale para estas consultas; `pid` es una variable local.
    let wanted = unsafe {
        IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() && GetWindowTextLengthW(hwnd) > 0 && {
            GetWindowThreadProcessId(hwnd, &mut pid);
            search.pids.contains(&pid)
        }
    };
    if wanted {
        search.found = Some((hwnd, pid));
    }
    BOOL::from(!wanted)
}

/// Trae al frente la ventana visible de alguno de estos procesos.
pub(super) fn bring_to_front(pids: &[u32]) -> bool {
    if pids.is_empty() {
        return false;
    }
    let mut search = Search { pids, found: None };
    // SAFETY: `search` vive hasta que EnumWindows termina y `visit` solo la usa ahí.
    unsafe { EnumWindows(Some(visit), (&raw mut search) as LPARAM) };
    let Some((hwnd, pid)) = search.found else { return false };
    // SAFETY: la ventana puede haberse cerrado ya; estas funciones lo aguantan.
    unsafe {
        if IsIconic(hwnd) != 0 {
            // Sin esperar: una ventana colgada dejaría a Raíz colgada con ella.
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        AllowSetForegroundWindow(pid);
        SetForegroundWindow(hwnd);
    }
    true
}

// ---------------------------------------------------------------- Archivos en uso

/// Sesión del Administrador de reinicio: se cierra siempre, también si algo falla.
struct RmSession(u32);

impl Drop for RmSession {
    fn drop(&mut self) {
        // SAFETY: sesión abierta por RmStartSession y propiedad de este guard.
        unsafe {
            RmEndSession(self.0);
        }
    }
}

pub(super) fn files_in_use(files: &[String]) -> Option<bool> {
    if files.is_empty() {
        return Some(false);
    }
    if files.iter().any(|f| f.is_empty() || f.contains('\0')) {
        return None;
    }
    let wide: Vec<Vec<u16>> = files.iter().map(to_wide).collect();
    let mut handle = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: el búfer de la clave tiene el tamaño que pide Windows.
    if unsafe { RmStartSession(&mut handle, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
        return None;
    }
    let session = RmSession(handle);
    for batch in wide.chunks(500) {
        let ptrs: Vec<*const u16> = batch.iter().map(|w| w.as_ptr()).collect();
        // SAFETY: `ptrs` apunta a textos terminados en NUL que viven hasta después de la llamada.
        if unsafe { RmRegisterResources(session.0, ptrs.len() as u32, ptrs.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) } != ERROR_SUCCESS {
            return None;
        }
    }
    let mut list: Vec<RM_PROCESS_INFO> = Vec::new();
    // Si entre una llamada y otra aparece otro programa, el tamaño que pidió ya no basta.
    for _ in 0..5 {
        let (mut needed, mut have, mut reasons) = (0u32, list.len() as u32, 0u32);
        // SAFETY: la lista tiene `have` elementos; con 0 el puntero no se escribe.
        let r = unsafe { RmGetList(session.0, &mut needed, &mut have, list.as_mut_ptr(), &mut reasons) };
        match r {
            ERROR_SUCCESS => return Some(have > 0),
            ERROR_MORE_DATA => {
                // SAFETY: RM_PROCESS_INFO son solo números: todo ceros es un valor válido.
                list.resize(needed.min(4096) as usize, unsafe { std::mem::zeroed() });
            }
            _ => return None,
        }
    }
    None
}

// ---------------------------------------------------------------- Páginas de códigos

/// Página de códigos ANSI de verdad: el manifiesto de Raíz pone UTF-8, así que CP_ACP no sirve.
fn ansi_code_page() -> Option<u32> {
    static ACP: OnceLock<u32> = OnceLock::new();
    if let Some(&cp) = ACP.get() {
        return Some(cp);
    }
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\Nls\CodePage", KEY_READ).ok()?;
    let cp: u32 = key.get_value::<String, _>("ACP").ok()?.trim().parse().ok().filter(|&c| c != 0)?;
    Some(*ACP.get_or_init(|| cp))
}

fn decode_with(cp: u32, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    let n = i32::try_from(bytes.len()).ok()?;
    // SAFETY: sin destino, Windows solo cuenta los caracteres que saldrían.
    let count = unsafe { MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, bytes.as_ptr(), n, std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    let mut wide = vec![0u16; count as usize];
    // SAFETY: el destino tiene exactamente los `count` caracteres que Windows dijo.
    let written = unsafe { MultiByteToWideChar(cp, MB_ERR_INVALID_CHARS, bytes.as_ptr(), n, wide.as_mut_ptr(), count) };
    if written != count {
        return None;
    }
    String::from_utf16(&wide).ok()
}

pub(super) fn decode_ansi(bytes: &[u8]) -> Option<String> {
    decode_with(ansi_code_page()?, bytes)
}

// ---------------------------------------------------------------- Accesos directos

/// Un acceso directo que Windows no abre solo (sin ventanas, sin buscar, sin reescribirse).
fn resolve_in_thread(path: String) -> io::Result<String> {
    let wide = to_wide(&path);
    // SAFETY: objetos COM creados y usados en este hilo, que ya tiene COM iniciado.
    let target = unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| com_error("acceso directo", e))?;
        let file: IPersistFile = link.cast().map_err(|e| com_error("acceso directo", e))?;
        file.Load(PCWSTR(wide.as_ptr()), STGM_READ).map_err(|e| com_error("leer el acceso directo", e))?;
        // Con SLR_NO_UI, los 16 bits de arriba son los milisegundos que Windows puede tardar.
        let flags = (SLR_NO_UI.0 | SLR_NOUPDATE.0 | SLR_NOSEARCH.0) as u32 | (500 << 16);
        link.Resolve(Default::default(), flags).map_err(|e| com_error("resolver el acceso directo", e))?;
        let mut buf = vec![0u16; 32768];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).map_err(|e| com_error("destino del acceso directo", e))?;
        from_wide(&buf)
    };
    let in_bin = |p: &str| p.split(['\\', '/']).any(|c| c.eq_ignore_ascii_case("$Recycle.Bin") || c.eq_ignore_ascii_case("Recycler"));
    // La comprobación va aquí dentro: un destino en una unidad de red caída puede tardar.
    if target.is_empty() || in_bin(&target) || std::fs::metadata(&target).is_err() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    Ok(target)
}

pub(super) fn resolve_shortcut(path: &str) -> Option<String> {
    if !is_local_absolute(path) {
        return None;
    }
    let path = path.to_string();
    com_thread(COINIT_APARTMENTTHREADED, Duration::from_secs(5), move || resolve_in_thread(path)).ok()
}

// ---------------------------------------------------------------- Equipo

pub(super) fn computer_name() -> Option<String> {
    let mut buf = [0u16; 256];
    let mut n = buf.len() as u32;
    // SAFETY: `n` lleva el tamaño del búfer y Windows deja ahí los caracteres escritos.
    if unsafe { GetComputerNameW(buf.as_mut_ptr(), &mut n) } == 0 {
        return None;
    }
    let name = from_wide(buf.get(..n as usize)?);
    (!name.is_empty()).then_some(name)
}

/// Destino de una unidad (`\Device\HarddiskVolume3`).
fn dos_target(letter: u8) -> Option<String> {
    let name = [u16::from(letter), u16::from(b':'), 0];
    let mut buf = [0u16; 2048];
    // SAFETY: `name` termina en NUL y el búfer lleva su tamaño en caracteres.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 { None } else { Some(from_wide(buf.get(..n)?)) }
}

/// Unidad (`C:`) de un volumen (`\Device\HarddiskVolume3`).
pub(super) fn device_drive(device: &str) -> Option<String> {
    if device.is_empty() {
        return None;
    }
    // SAFETY: GetLogicalDrives no tiene precondiciones.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| b'A' + i).find_map(|letter| {
        // Un destino `\??\` es una unidad creada con `subst` (o una carpeta de red): no es el volumen.
        let target = dos_target(letter).filter(|t| !t.starts_with(r"\??\"))?;
        target.eq_ignore_ascii_case(device).then(|| format!("{}:", letter as char))
    })
}

// ---------------------------------------------------------------- Punto de restauración

type SetRestorePoint = unsafe extern "system" fn(*const RESTOREPOINTINFOW, *mut STATEMGRSTATUS) -> BOOL;

/// `SRSetRestorePointW` no existe en todos los Windows (ni en Server Core): se busca en marcha
/// para que Raíz se abra igual. La biblioteca se queda cargada: se usa una vez por sesión.
fn restore_fn() -> io::Result<SetRestorePoint> {
    let dll = to_wide("srclient.dll");
    // SAFETY: nombre terminado en NUL; solo se busca en System32.
    let lib = unsafe { LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if lib.is_null() {
        return Err(last_error());
    }
    // SAFETY: biblioteca cargada y nombre terminado en NUL.
    let f = unsafe { GetProcAddress(lib, c"SRSetRestorePointW".as_ptr().cast()) };
    let f = f.ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))?;
    // SAFETY: SRSetRestorePointW tiene exactamente esta firma, según su documentación.
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, SetRestorePoint>(f) })
}

/// Descripción en el tamaño que admite Windows (255 y el cero), sin partir caracteres.
fn restore_description(s: &str) -> [u16; 256] {
    let mut out = [0u16; 256];
    let mut n = 0;
    for c in s.chars() {
        let mut b = [0u16; 2];
        let units = c.encode_utf16(&mut b);
        if n + units.len() > 255 {
            break;
        }
        out[n..n + units.len()].copy_from_slice(units);
        n += units.len();
    }
    out
}

/// Windows dice cómo fue en dos sitios: lo que devuelve y el estado. Los dos tienen que estar bien.
fn restore_result(ok: BOOL, status: u32, last: u32) -> io::Result<()> {
    if ok != 0 && status == ERROR_SUCCESS {
        return Ok(());
    }
    let code = if status != ERROR_SUCCESS { status } else { last };
    Err(io::Error::from_raw_os_error(code as i32))
}

/// ¿Es que en este equipo no los hay? Entonces da igual por dónde se pida, y se dice por qué.
pub(super) fn points_missing(e: &io::Error) -> Option<&'static str> {
    match e.raw_os_error().map(|c| c as u32) {
        Some(ERROR_SERVICE_DISABLED) => Some(PROTECTION_OFF),
        // Windows Server ni siquiera trae la biblioteca.
        Some(ERROR_MOD_NOT_FOUND) => Some("este Windows no tiene puntos de restauración"),
        None if e.kind() == io::ErrorKind::Unsupported => Some("este Windows no tiene puntos de restauración"),
        _ => None,
    }
}

/// Lo mismo, pero antes de pedir ninguno. Con la protección apagada, Windows la enciende sin
/// preguntar en cuanto alguien le pide un punto, y desde entonces se va quedando con sitio del disco
/// (medido en Windows 11: hasta 10 GB). Encenderla es cosa de cada uno.
pub(super) fn no_restore_points() -> Option<&'static str> {
    match restore_fn() {
        Err(e) => points_missing(&e),
        Ok(_) => protection_off().then_some(PROTECTION_OFF),
    }
}

fn protection_off() -> bool {
    let read = |path: &str| RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\{path}"), KEY_READ);
    let on: io::Result<u32> = read("SystemRestore").and_then(|k| k.get_value("RPSessionInterval"));
    // Las unidades que protege.
    let drives: io::Result<Vec<String>> = read(r"SPP\Clients").and_then(|k| k.get_value("{09F7EDC5-294E-4180-AF6A-FB0E6A0E9513}"));
    on.is_ok_and(|n| n == 0) && drives.unwrap_or_default().iter().all(|d| d.trim().is_empty())
}

/// Esa ventana pide permisos de administrador, y Raíz ya los tiene.
pub(super) fn open_protection() -> io::Result<()> {
    Command::new(windows_exe(r"System32\SystemPropertiesProtection.exe")?).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

pub(super) fn create_restore_point(description: &str) -> io::Result<()> {
    let set = restore_fn()?;
    let mut info = RESTOREPOINTINFOW { dwEventType: BEGIN_SYSTEM_CHANGE, dwRestorePtType: APPLICATION_UNINSTALL, llSequenceNumber: 0, szDescription: restore_description(description) };
    let mut status = STATEMGRSTATUS::default();
    // SAFETY: estructuras completas y vivas durante la llamada.
    let ok = unsafe { set(&info, &mut status) };
    // SAFETY: GetLastError no tiene precondiciones.
    restore_result(ok, status.nStatus, unsafe { windows_sys::Win32::Foundation::GetLastError() })?;
    // El final lleva el mismo número que dio el principio; sin él, el punto queda a medias.
    info = RESTOREPOINTINFOW { dwEventType: END_SYSTEM_CHANGE, dwRestorePtType: APPLICATION_UNINSTALL, llSequenceNumber: status.llSequenceNumber, szDescription: [0; 256] };
    // SAFETY: igual que arriba. El punto ya está creado: si cerrarlo falla, no hay que crear otro.
    unsafe { set(&info, &mut status) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn referencias_a_los_textos_de_una_app() {
        let app = "Acme.Chat_1.0_x64__abc";
        assert_eq!(resource_forms(app, "ms-resource:Nombre"), ["@{Acme.Chat_1.0_x64__abc?ms-resource:///Resources/Nombre}", "@{Acme.Chat_1.0_x64__abc?ms-resource:///Nombre}"]);
        assert_eq!(resource_forms(app, "ms-resource:/Textos/Nombre"), ["@{Acme.Chat_1.0_x64__abc?ms-resource:///Textos/Nombre}"]);
        assert_eq!(resource_forms(app, "ms-resource://Acme.Chat/Resources/Nombre"), ["@{Acme.Chat_1.0_x64__abc?ms-resource://Acme.Chat/Resources/Nombre}"]);
        // Nada que pueda acabar cargando un archivo.
        for bad in ["ms-resource:", "ms", "", r"ms-resource:C:\mala.dll", "ms-resource:x,-1", "ms-resource:x}@{otra?ms-resource:y", "ms-resource:a\nb"] {
            assert!(resource_forms(app, bad).is_empty(), "{bad}");
        }
        assert!(resource_forms(r"C:\mala.dll", "ms-resource:x").is_empty());
        assert!(app_icon(r"..\..\x", 48).is_none() && app_icon("Acme.Chat_abc!App", 0).is_none());
        assert_eq!(package_text(app, "ms-resource:Nombre"), None, "no está instalada");
    }

    /// Wine no implementa todo: lo que no sepa hacer, la prueba lo acepta.
    fn en_wine() -> bool {
        let dll = to_wide("ntdll.dll");
        // SAFETY: nombre terminado en NUL; ntdll siempre está cargada.
        unsafe {
            let m = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(dll.as_ptr());
            !m.is_null() && GetProcAddress(m, c"wine_get_version".as_ptr().cast()).is_some()
        }
    }

    // -- recurso de versión armado a mano

    fn align4(v: &mut Vec<u8>) {
        while !v.len().is_multiple_of(4) {
            v.push(0);
        }
    }

    fn wide_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0, 0];
        v.extend(value_len.to_le_bytes());
        v.extend(u16::from(text).to_le_bytes());
        v.extend(wide_bytes(key));
        align4(&mut v);
        v.extend(value);
        for c in children {
            align4(&mut v);
            v.extend(c);
        }
        let len = v.len() as u16;
        v[..2].copy_from_slice(&len.to_le_bytes());
        v
    }

    fn string(key: &str, text: &str) -> Vec<u8> {
        node(key, &wide_bytes(text), text.encode_utf16().count() as u16 + 1, true, &[])
    }

    fn table(name: &str, desc: &str, company: &str, product: &str) -> Vec<u8> {
        node(name, &[], 0, true, &[string("FileDescription", desc), string("CompanyName", company), string("ProductName", product)])
    }

    fn version(tables: &[Vec<u8>], translation: Option<(u16, u16)>) -> Vec<u8> {
        let mut fixed = vec![0u8; 52];
        fixed[..4].copy_from_slice(&0xFEEF_04BDu32.to_le_bytes());
        fixed[4..8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        let mut kids = vec![node("StringFileInfo", &[], 0, true, tables)];
        if let Some((lang, cp)) = translation {
            let value: Vec<u8> = lang.to_le_bytes().into_iter().chain(cp.to_le_bytes()).collect();
            kids.push(node("VarFileInfo", &[], 0, true, &[node("Translation", &value, 4, false, &[])]));
        }
        node("VS_VERSION_INFO", &fixed, 52, false, &kids)
    }

    fn read(bytes: &[u8]) -> Option<FileInfo> {
        Block::from_bytes(bytes).info()
    }

    #[test]
    fn version_lee_y_recorta() {
        let info = read(&version(&[table("040904B0", "  Mi programa \t", "Acme\r\n", "")], Some((0x0409, 0x04B0)))).unwrap();
        assert_eq!(info.description.as_deref(), Some("Mi programa"));
        assert_eq!(info.company.as_deref(), Some("Acme"));
        assert_eq!(info.product, None, "vacío es None");
    }

    #[test]
    fn version_prefiere_la_traduccion_declarada() {
        let t = [table("040904B0", "Inglés", "A", "P"), table("0C0A04E4", "Español", "B", "Q")];
        let info = read(&version(&t, Some((0x0C0A, 0x04E4)))).unwrap();
        assert_eq!((info.description.as_deref(), info.company.as_deref(), info.product.as_deref()), (Some("Español"), Some("B"), Some("Q")));
        // Sin traducción declarada, gana la primera de la lista fija.
        let info = read(&version(&t, None)).unwrap();
        assert_eq!(info.description.as_deref(), Some("Inglés"));
    }

    #[test]
    fn version_cae_a_las_traducciones_de_siempre() {
        for t in ["040904E4", "000004B0"] {
            let info = read(&version(&[table(t, "Algo", "", "")], None)).unwrap();
            assert_eq!(info.description.as_deref(), Some("Algo"), "{t}");
        }
        // La traducción declarada no tiene tabla: se sigue con las demás, campo a campo.
        let info = read(&version(&[table("040904B0", "Algo", "", "")], Some((0x0407, 0x04B0)))).unwrap();
        assert_eq!(info.description.as_deref(), Some("Algo"));
    }

    #[test]
    fn version_sin_nada_es_none() {
        assert!(read(&version(&[table("040904B0", "   ", "", "\t")], None)).is_none());
        assert!(read(&version(&[table("0000FFFF", "No se busca aquí", "", "")], None)).is_none());
        assert!(read(&[]).is_none());
    }

    #[test]
    fn version_rota_no_hace_dano() {
        let good = version(&[table("040904B0", "Mi programa", "Acme", "Producto")], Some((0x0409, 0x04B0)));
        for n in 0..good.len() {
            let _ = read(&good[..n]);
        }
        // La cabecera dice más de lo que hay.
        let mut lying = good.clone();
        lying[..2].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(read(&lying).is_none());
        // Longitudes inventadas por todas partes.
        let mut seed = 0x9E37_79B9u32;
        for _ in 0..300 {
            let mut bad = good.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed >> 8) as usize % bad.len();
                bad[i] = (seed >> 24) as u8;
            }
            let _ = read(&bad);
        }
    }

    #[test]
    fn file_info_de_archivos_raros() {
        let dir = tempfile::tempdir().unwrap();
        let txt = dir.path().join("a.txt");
        std::fs::write(&txt, "hola").unwrap();
        assert!(file_info(txt.to_str().unwrap()).is_none());
        assert!(file_info(dir.path().join("no_existe.exe").to_str().unwrap()).is_none());
        assert!(file_info("").is_none());
        assert!(file_info("C:\\a\0b.exe").is_none());
        let kernel = format!(r"{}\System32\kernel32.dll", windows_dir().unwrap());
        if let Some(i) = file_info(&kernel) {
            for t in [i.description, i.company, i.product].into_iter().flatten() {
                assert_eq!(t, t.trim());
                assert!(!t.is_empty());
            }
        }
    }

    // -- disco

    #[test]
    fn raiz_de_la_unidad() {
        assert_eq!(drive_root(r"C:\Program Files\x").as_deref(), Some(r"C:\"));
        assert_eq!(drive_root("d:").as_deref(), Some(r"D:\"));
        assert_eq!(drive_root(r"\\?\E:\datos").as_deref(), Some(r"E:\"));
        for no in ["", "C", r"\\servidor\recurso", r"relativa\ruta", "1:\\x", "C:x", r"\\?\UNC\s\r"] {
            assert_eq!(drive_root(no), None, "{no}");
        }
    }

    #[test]
    fn espacio_del_disco_de_windows() {
        let d = disk_space(&windows_dir().unwrap()).unwrap();
        assert!(d.total > 0 && d.free <= d.total, "{d:?}");
        assert_eq!(disk_space("no es una ruta"), None);
        assert_eq!(disk_space(r"\\servidor\recurso\x"), None);
    }

    // -- COM

    #[test]
    fn hilo_com_respeta_el_limite() {
        let t = Instant::now();
        let r = com_thread(COINIT_MULTITHREADED, Duration::from_millis(100), || {
            std::thread::sleep(Duration::from_secs(3));
            Ok(())
        });
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(2), "no debe esperar al hilo");
        assert_eq!(com_thread(COINIT_APARTMENTTHREADED, Duration::from_secs(10), || Ok(7)).unwrap(), 7);
        let caido: io::Result<()> = com_thread(COINIT_MULTITHREADED, Duration::from_secs(10), || panic!("prueba"));
        assert!(caido.is_err());
    }

    #[test]
    fn tarea_que_no_existe_es_error() {
        assert!(set_task_enabled(r"\Raiz\Prueba\NoExiste_9f3a", true).is_err());
        for malo in ["", "a\0b", "a\nb"] {
            assert_eq!(set_task_enabled(malo, false).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
        assert!(set_task_enabled(&"x".repeat(300), false).is_err());
    }

    /// Crea un `.lnk` con el propio Windows.
    fn make_link(lnk: &std::path::Path, target: &std::path::Path) -> Option<()> {
        com_thread(COINIT_APARTMENTTHREADED, Duration::from_secs(10), {
            let (lnk, target) = (to_wide(lnk), to_wide(target));
            move || {
                // SAFETY: objetos COM de este hilo, con COM ya iniciado; textos terminados en NUL.
                unsafe {
                    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| com_error("lnk", e))?;
                    link.SetPath(PCWSTR(target.as_ptr())).map_err(|e| com_error("lnk", e))?;
                    let file: IPersistFile = link.cast().map_err(|e| com_error("lnk", e))?;
                    file.Save(PCWSTR(lnk.as_ptr()), true).map_err(|e| com_error("lnk", e))
                }
            }
        })
        .ok()
    }

    #[test]
    fn acceso_directo_a_lo_que_existe_y_a_lo_que_no() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("programa.exe");
        std::fs::write(&file, "x").unwrap();
        let lnk = dir.path().join("a.lnk");
        if make_link(&lnk, &file).is_none() {
            return; // este Windows (o Wine) no sabe crear accesos directos
        }
        let before = std::fs::read(&lnk).unwrap();
        let got = resolve_shortcut(lnk.to_str().unwrap());
        if let Some(got) = got {
            // El directorio temporal puede venir en nombre corto (`RUNNER~1`) y el destino en largo.
            let (a, b) = (std::fs::canonicalize(&got), std::fs::canonicalize(&file));
            assert!(a.is_ok() && a.ok() == b.ok(), "{got}");
        } else {
            assert!(en_wine(), "en Windows tiene que resolverlo");
        }
        assert_eq!(std::fs::read(&lnk).unwrap(), before, "no toca el .lnk");

        std::fs::remove_file(&file).unwrap();
        assert_eq!(resolve_shortcut(lnk.to_str().unwrap()), None, "el destino ya no existe");

        let bin = dir.path().join("$Recycle.Bin");
        std::fs::create_dir(&bin).unwrap();
        let dead = bin.join("$R1.exe");
        std::fs::write(&dead, "x").unwrap();
        let lnk2 = dir.path().join("b.lnk");
        if make_link(&lnk2, &dead).is_some() {
            assert_eq!(resolve_shortcut(lnk2.to_str().unwrap()), None, "en la papelera no vale");
        }
    }

    #[test]
    fn acceso_directo_que_no_es() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("roto.lnk");
        std::fs::write(&junk, [0xFFu8; 200]).unwrap();
        assert_eq!(resolve_shortcut(junk.to_str().unwrap()), None);
        assert_eq!(resolve_shortcut(dir.path().join("no_hay.lnk").to_str().unwrap()), None);
        assert_eq!(resolve_shortcut("relativo.lnk"), None);
        assert_eq!(resolve_shortcut(""), None);
    }

    // -- Explorador y red

    #[test]
    fn solo_https_sin_trampas() {
        for ok in ["https://github.com/a/b", "https://x", "https://a.b/c?d=e&f=g#h"] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        let largo = format!("https://a/{}", "x".repeat(2000));
        for no in [
            "", "https://", "http://a.com", "HTTPS://a.com", "ftp://a", "steam://x", " https://a.com", "https://a.com ", "https://a b", "https://a\"b", "https://a\nb", "https://a\0b",
            "https://a\u{a0}b", "javascript:alert(1)", "file:///C:/x.exe", largo.as_str(),
        ] {
            assert!(check_url(no).is_err(), "{no:?}");
        }
        assert!(check_url(&format!("https://a/{}", "x".repeat(1900))).is_ok());
    }

    #[test]
    fn el_explorador_abre_carpetas_y_selecciona_archivos() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap().to_string();
        assert_eq!(explorer_args(&d).unwrap(), format!("\"{d}\""));
        assert_eq!(explorer_args(&format!("{d}\\")).unwrap(), format!("\"{d}\""), "sin barra final");
        let f = dir.path().join("a b,c.exe");
        std::fs::write(&f, "x").unwrap();
        let f = f.to_str().unwrap();
        assert_eq!(explorer_args(f).unwrap(), format!("/select,\"{f}\""), "un archivo nunca se abre");
        let raiz = format!("{}\\", &d[..2]);
        assert_eq!(explorer_args(&raiz).unwrap(), format!("\"{raiz}\""));
        let doble = format!("{raiz}\\");
        if std::fs::metadata(&doble).is_ok() {
            assert_eq!(explorer_args(&doble).unwrap(), format!("\"{raiz}\""), "`C:` a secas abriría otra carpeta");
        }
        // Coma, espacios y letras que no son latinas: todo va entre comillas tal cual.
        let raro = dir.path().join("ñandú 日本,x & y");
        if std::fs::create_dir(&raro).is_ok() {
            // (Wine sin configuración regional no admite estos nombres.)
            let raro = raro.to_str().unwrap();
            assert_eq!(explorer_args(raro).unwrap(), format!("\"{raro}\""));
        }
        // Más de 260 caracteres.
        let hondo = (0..6).fold(dir.path().to_path_buf(), |p, _| p.join("d".repeat(60)));
        std::fs::create_dir_all(&hondo).unwrap();
        let hondo = hondo.to_str().unwrap();
        assert!(hondo.len() > 260);
        assert_eq!(explorer_args(hondo).unwrap(), format!("\"{hondo}\""));
    }

    #[test]
    fn el_explorador_rechaza_lo_raro() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_str().unwrap();
        for no in [
            "", "relativa", r"\Windows", r"\\servidor\recurso", r"\\?\C:\Windows", "C:Windows", "C:", &format!("{d}\\no_existe"), &format!("{d}\" /x"), &format!("{d}\n"), &format!("{d}\0"),
            "https://a.com",
        ] {
            assert!(explorer_args(no).is_err(), "{no:?}");
        }
    }

    #[test]
    fn peticion_https_valida() {
        assert!(check_request("api.github.com", "/repos/a/b/releases/latest").is_ok());
        for (h, p) in [
            ("", "/"), ("a b", "/"), ("a.com:80", "/"), ("a.com/x", "/"), ("a.com", ""), ("a.com", "x"), ("a.com", "/a b"), ("a.com", "/a\r\nX: y"), ("a.com", "/\"a"), ("ñ.com", "/"),
            ("a.com", "/ñ"),
        ] {
            assert_eq!(https_get(h, p, 10).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{h:?} {p:?}");
        }
        assert!(check_request(&"a".repeat(254), "/").is_err());
        assert!(check_request("a.com", &format!("/{}", "x".repeat(2000))).is_err());
    }

    // -- Papelera

    #[test]
    fn papelera_se_lee_sin_tocarla() {
        if let Some(b) = recycle_bin() {
            assert!(b.items > 0 || b.bytes == 0, "{b:?}");
        }
    }

    #[test]
    fn vaciar_una_papelera_vacia_no_es_error() {
        let vacia = || Some(RecycleBin { items: 0, bytes: 0 });
        let llena = || Some(RecycleBin { items: 3, bytes: 99 });
        assert!(empty_result(0, || unreachable!()).is_ok());
        assert!(empty_result(1, || unreachable!()).is_ok());
        assert!(empty_result(0x8000_FFFFu32 as i32, vacia).is_ok());
        assert!(empty_result(0x8000_FFFFu32 as i32, llena).is_err());
        assert!(empty_result(0x8000_FFFFu32 as i32, || None).is_err(), "si no se sabe cómo quedó, es un error");
    }

    // -- Ventanas

    #[test]
    fn trae_al_frente_solo_ventanas_de_verdad() {
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP, WS_VISIBLE};
        assert!(!bring_to_front(&[]));
        assert!(!bring_to_front(&[u32::MAX]));
        // SAFETY: sin precondiciones.
        let me = unsafe { GetCurrentProcessId() };
        let class = to_wide("STATIC");
        let make = |title: &str, owner: HWND| {
            let t = to_wide(title);
            // SAFETY: clase del sistema, textos terminados en NUL, sin menú ni parámetros.
            unsafe { CreateWindowExW(0, class.as_ptr(), t.as_ptr(), WS_POPUP | WS_VISIBLE, -32000, -32000, 1, 1, owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) }
        };
        let sin_titulo = make("", std::ptr::null_mut());
        if sin_titulo.is_null() {
            return; // sin escritorio en el que crear ventanas
        }
        assert!(!bring_to_front(&[me]), "sin título no vale");
        let con_titulo = make("raiz prueba", std::ptr::null_mut());
        assert!(bring_to_front(&[me]));
        assert!(bring_to_front(&[1, me, 2]));
        assert!(!bring_to_front(&[me.wrapping_add(1_000_003)]));
        // SAFETY: ventanas creadas arriba y que siguen vivas.
        unsafe {
            DestroyWindow(con_titulo);
        }
        let con_dueno = make("con dueño", sin_titulo);
        assert!(!bring_to_front(&[me]), "una ventana con dueño no vale");
        // SAFETY: ventanas creadas arriba.
        unsafe {
            DestroyWindow(con_dueno);
            DestroyWindow(sin_titulo);
        }
    }

    // -- Archivos en uso

    #[test]
    fn archivos_en_uso() {
        assert_eq!(files_in_use(&[]), Some(false));
        assert_eq!(files_in_use(&["C:\\a\0b".to_string()]), None);
        assert_eq!(files_in_use(&[String::new()]), None);
        let dir = tempfile::tempdir().unwrap();
        let libre = dir.path().join("libre.txt");
        std::fs::write(&libre, "x").unwrap();
        let libre = libre.to_str().unwrap().to_string();
        assert_ne!(files_in_use(std::slice::from_ref(&libre)), Some(true));
        // Más de una tanda de 500.
        let muchos: Vec<String> = (0..1200).map(|i| format!("{}\\no_existe_{i}.dll", dir.path().display())).collect();
        assert_ne!(files_in_use(&muchos), Some(true));
        // El propio programa de la prueba está en uso, vaya en la tanda que vaya.
        let yo = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let mut con_yo = muchos;
        con_yo.insert(900, yo);
        let r = files_in_use(&con_yo);
        if !en_wine() && r.is_some() {
            assert_eq!(r, Some(true));
        }
    }

    // -- Páginas de códigos

    #[test]
    fn texto_ansi() {
        assert_eq!(decode_with(1252, b"").as_deref(), Some(""));
        assert_eq!(decode_with(1252, b"Hola").as_deref(), Some("Hola"));
        assert_eq!(decode_with(1252, b"Ni\xF1o \x80").as_deref(), Some("Niño €"));
        assert_eq!(decode_with(437, b"\x82").as_deref(), Some("é"));
        assert_eq!(decode_with(65001, "ñ".as_bytes()).as_deref(), Some("ñ"));
        assert_eq!(decode_with(65001, b"\xC3"), None, "UTF-8 partido");
        assert_eq!(decode_with(932, b"a\x81"), None, "byte doble cortado");
        assert_eq!(decode_with(999_999, b"a"), None, "página que no existe");
        if let Some(cp) = ansi_code_page() {
            assert_eq!(decode_ansi(b"abc").as_deref(), Some("abc"));
            if cp == 1252 {
                assert_eq!(decode_ansi(b"\xE9").as_deref(), Some("é"));
            }
        }
    }

    // -- Equipo

    #[test]
    fn nombre_del_equipo() {
        let n = computer_name().unwrap();
        assert!(!n.is_empty() && !n.contains('\0') && n.len() <= 63, "{n}");
        if let Ok(env) = std::env::var("COMPUTERNAME") {
            assert!(n.eq_ignore_ascii_case(&env), "{n} {env}");
        }
    }

    #[test]
    fn volumen_a_unidad() {
        assert_eq!(device_drive(""), None);
        assert_eq!(device_drive(r"\Device\NoExiste_9f3a"), None);
        assert_eq!(device_drive(r"\??\C:\"), None);
        let letra = windows_dir().unwrap().as_bytes()[0].to_ascii_uppercase();
        let target = dos_target(letra).unwrap();
        let drive = format!("{}:", letra as char);
        if target.starts_with(r"\??\") {
            assert_eq!(device_drive(&target), None, "subst no cuenta");
        } else {
            assert_eq!(device_drive(&target), Some(drive.clone()));
            assert_eq!(device_drive(&target.to_ascii_uppercase()), Some(drive.clone()));
            assert_eq!(device_drive(&target.to_ascii_lowercase()), Some(drive));
            assert_eq!(device_drive(&format!("{target}\\")), None, "tiene que ser exacto");
        }
    }

    // -- Punto de restauración (nunca se crea uno desde una prueba)

    #[test]
    fn descripcion_del_punto_de_restauracion() {
        let n = |d: &[u16; 256]| d.iter().position(|&u| u == 0).unwrap();
        assert_eq!(n(&restore_description("")), 0);
        assert_eq!(String::from_utf16(&restore_description("Raíz: quitar Foo")[..16]).unwrap(), "Raíz: quitar Foo");
        let largo = restore_description(&"a".repeat(1000));
        assert_eq!((n(&largo), largo[255]), (255, 0));
        // Un carácter de dos unidades en el límite no se parte.
        let s = format!("{}😀", "a".repeat(254));
        let d = restore_description(&s);
        assert_eq!(n(&d), 254);
        let s = format!("{}😀", "a".repeat(253));
        let d = restore_description(&s);
        assert_eq!(n(&d), 255);
        assert!(String::from_utf16(&d[..255]).is_ok());
        assert!(String::from_utf16(&restore_description(&"😀".repeat(300))[..254]).is_ok());
    }

    #[test]
    fn resultado_del_punto_de_restauracion() {
        assert!(restore_result(1, 0, 5).is_ok());
        assert_eq!(restore_result(1, 1058, 0).unwrap_err().raw_os_error(), Some(1058), "el estado manda aunque diga que sí");
        assert_eq!(restore_result(0, 1058, 5).unwrap_err().raw_os_error(), Some(1058));
        assert_eq!(restore_result(0, 0, 5).unwrap_err().raw_os_error(), Some(5));
        // Apagados o sin ellos, no hay nada que reintentar.
        let why = |e: io::Error| points_missing(&e);
        assert_eq!(why(restore_result(0, 1058, 0).unwrap_err()), Some(PROTECTION_OFF));
        assert!(why(io::Error::from_raw_os_error(126)).is_some() && why(io::ErrorKind::Unsupported.into()).is_some());
        assert_eq!(why(io::Error::from_raw_os_error(5)), None, "por el otro camino puede ir bien");
    }

    #[test]
    fn srclient_se_busca_en_marcha() {
        // Solo se carga y se busca la función; llamarla crearía un punto de verdad.
        match restore_fn() {
            Ok(_) => {}
            Err(e) => assert!(!e.to_string().is_empty()),
        }
    }
}
