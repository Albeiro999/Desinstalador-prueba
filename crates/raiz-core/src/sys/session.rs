//! Quién está delante de la pantalla.
//!
//! Raíz pide permisos de administrador. Si los da otra cuenta (se escribe la contraseña de
//! otra persona, o Windows 11 usa su «Protección del administrador»), el proceso es de esa
//! cuenta: su registro, su AppData y su escritorio no son los de quien mira la pantalla. El
//! dueño de verdad es el del Explorador que tiene abierto el escritorio.

use std::io;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, PSID, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY, TOKEN_USER, TokenPrimary, TokenUser,
};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessWithTokenW, GetCurrentProcess, OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    STARTUPINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

use super::windows::{Handle, from_wide, last_error, open_process, to_wide};

pub(super) struct Session {
    /// Identificador de la cuenta del escritorio.
    pub(super) sid: String,
    token: Handle,
    /// Raíz se ejecuta con otra cuenta.
    pub(super) foreign: bool,
}

// SAFETY: un token es un handle del núcleo: se puede usar desde cualquier hilo.
unsafe impl Send for Session {}
// SAFETY: igual que arriba; nunca se cambia después de crearlo.
unsafe impl Sync for Session {}

/// Texto de un identificador de cuenta (`S-1-5-21-...`).
pub(super) fn sid_text(sid: PSID) -> Option<String> {
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` es válido; `out` recibe una cadena terminada en NUL que se libera aquí.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut out) == 0 || out.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *out.add(len) != 0 {
            len += 1;
        }
        let s = from_wide(std::slice::from_raw_parts(out, len));
        LocalFree(out.cast());
        Some(s)
    }
}

fn token_sid(token: HANDLE) -> Option<String> {
    let mut buf = [0u64; 32];
    let mut len = 0u32;
    // SAFETY: `buf` está alineado y basta para TOKEN_USER con el identificador más largo.
    unsafe {
        if GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, &mut len) == 0 {
            return None;
        }
        sid_text((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn process_token(process: HANDLE, access: u32) -> Option<Handle> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: handle de proceso válido; `token` recibe un handle que cierra el guard.
    if unsafe { OpenProcessToken(process, access, &mut token) } == 0 { None } else { Handle::new(token) }
}

fn read() -> Option<Session> {
    let mut pid = 0u32;
    // SAFETY: ambas funciones aceptan cualquier ventana, también nula.
    unsafe {
        let shell = GetShellWindow();
        if shell.is_null() {
            return None;
        }
        GetWindowThreadProcessId(shell, &mut pid);
    }
    let explorer = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let token = process_token(explorer.0, TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE)?;
    let sid = token_sid(token.0)?;
    // SAFETY: seudo-handle del proceso actual.
    let own = process_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).and_then(|t| token_sid(t.0))?;
    Some(Session { foreign: !own.eq_ignore_ascii_case(&sid), sid, token })
}

/// La sesión del escritorio. `None` si no hay ninguna (el Explorador está cerrado o Raíz se
/// ejecuta sin pantalla): entonces la única cuenta es la del proceso.
pub(super) fn session() -> Option<&'static Session> {
    static SESSION: OnceLock<Option<Session>> = OnceLock::new();
    SESSION.get_or_init(read).as_ref()
}

/// La cuenta del escritorio, solo si no es la del proceso.
pub(super) fn foreign() -> Option<&'static Session> {
    session().filter(|s| s.foreign)
}

/// SID de quien mira la pantalla.
pub(super) fn user_sid() -> Option<String> {
    if let Some(s) = session() {
        return Some(s.sid.clone());
    }
    // SAFETY: seudo-handle del proceso actual.
    process_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).and_then(|t| token_sid(t.0))
}

impl Session {
    pub(super) fn token(&self) -> HANDLE {
        self.token.0
    }

    /// Lanza un proceso suspendido como el usuario del escritorio, sin permisos de
    /// administrador. Devuelve (proceso, hilo principal).
    pub(super) fn spawn_suspended(&self, exe: &str, command_line: &str) -> io::Result<(Handle, Handle)> {
        let mut primary: HANDLE = std::ptr::null_mut();
        let access = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
        // SAFETY: token válido; `primary` recibe un handle que cierra el guard.
        if unsafe { DuplicateTokenEx(self.token.0, access, std::ptr::null(), SecurityImpersonation, TokenPrimary, &mut primary) } == 0 {
            return Err(last_error());
        }
        let primary = Handle::new(primary).ok_or_else(last_error)?;
        let exe_w = to_wide(exe);
        let mut cmd_w = to_wide(command_line);
        // SAFETY: estructuras de entrada y salida con su tamaño; textos terminados en NUL y el
        // de la línea de comandos modificable, como pide Windows. El entorno es el del usuario
        // (con el de Raíz, `%APPDATA%` podría ser el de otra cuenta) y se libera al terminar.
        unsafe {
            let mut env: *mut core::ffi::c_void = std::ptr::null_mut();
            if CreateEnvironmentBlock(&mut env, primary.0, 0) == 0 {
                return Err(last_error());
            }
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT;
            let ok = CreateProcessWithTokenW(primary.0, 0, exe_w.as_ptr(), cmd_w.as_mut_ptr(), flags, env, std::ptr::null(), &si, &mut pi);
            let error = last_error();
            DestroyEnvironmentBlock(env);
            if ok == 0 {
                return Err(error);
            }
            match (Handle::new(pi.hProcess), Handle::new(pi.hThread)) {
                (Some(p), Some(t)) => Ok((p, t)),
                _ => Err(io::Error::other("Windows no devolvió el proceso")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sabe_quien_es() {
        let sid = user_sid().expect("cuenta");
        assert!(sid.starts_with("S-1-"), "{sid}");
        if let Some(s) = session() {
            assert!(!s.token().is_null());
            assert_eq!(s.sid, sid);
        }
    }
}
