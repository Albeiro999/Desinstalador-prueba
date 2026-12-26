//! Una sola ventana de Raíz. Si ya hay una abierta, la nueva le pasa el recado (qué programa
//! enseñar), la trae al frente y se cierra.
//!
//! Un recado solo elige un programa de la lista: nunca quita nada. La marca `RaizEnMarcha` también
//! le dice al instalador que Raíz está abierta.

use std::ffi::OsString;
use std::sync::Mutex;

use raiz_core::winpath;

use crate::worker::{Msg, Tx};

/// Lo más largo que puede ser un recado.
const MAX: usize = 4096;

/// Lo que piden otras ventanas mientras esta aún se está abriendo.
struct Inbox {
    tx: Option<Tx>,
    waiting: Option<String>,
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox { tx: None, waiting: None });

/// Un programa o un acceso directo de un disco de este equipo. Las rutas de red no valen: mirarlas
/// haría que Windows se identificara ante el otro equipo.
fn valid(path: &str) -> bool {
    let b = path.as_bytes();
    (5..=MAX).contains(&b.len())
        && b[0].is_ascii_alphabetic()
        && &b[1..3] == br":\"
        && !path.contains(char::is_control)
        && winpath::extension(path).is_some_and(|e| e == "exe" || e == "lnk")
}

/// El programa que se pide enseñar: `--target "C:\…\x.lnk"`, o el archivo soltado sobre el icono
/// de Raíz.
pub fn target(args: &[OsString]) -> Option<String> {
    let mut args = args.iter().filter_map(|a| a.to_str());
    while let Some(a) = args.next() {
        let path = if a == "--target" { args.next()? } else { a.strip_prefix("--target=").unwrap_or(a) };
        if valid(path) {
            return Some(path.to_string());
        }
    }
    None
}

/// Deja pasar a la interfaz los recados de otras ventanas.
pub fn connect(tx: &Tx) {
    let mut inbox = INBOX.lock().unwrap_or_else(|e| e.into_inner());
    inbox.tx = Some(tx.clone());
    if let Some(path) = inbox.waiting.take() {
        tx.send(Msg::Show(Some(path)));
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn deliver(path: Option<String>) {
    let mut inbox = INBOX.lock().unwrap_or_else(|e| e.into_inner());
    match &inbox.tx {
        Some(tx) => tx.send(Msg::Show(path)),
        None => inbox.waiting = path.or(inbox.waiting.take()),
    }
}

/// Lo que se suelta encima de la ventana.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn dropped(path: Option<String>) {
    match path.filter(|p| valid(p)) {
        Some(p) => deliver(Some(p)),
        None => {
            if let Some(tx) = &INBOX.lock().unwrap_or_else(|e| e.into_inner()).tx {
                tx.send(Msg::Dropped(None));
            }
        }
    }
}

/// Lo que espera a que la interfaz esté lista.
#[cfg(all(test, windows))]
pub fn waiting() -> Option<String> {
    INBOX.lock().unwrap_or_else(|e| e.into_inner()).waiting.take()
}

#[cfg(not(windows))]
pub fn start(_target: Option<&str>) -> bool {
    true
}

#[cfg(not(windows))]
pub fn release() {}

#[cfg(windows)]
pub use win::{release, start, window};

#[cfg(windows)]
mod win {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, IsHungAppWindow, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync};

    use super::{MAX, deliver, valid};
    use crate::crash;

    /// Lo que se espera a que conteste la otra ventana.
    const PATIENCE: Duration = Duration::from_secs(4);
    /// Lo que puede tardar en abrirse una ventana antes de darla por perdida.
    const OPENING: Duration = Duration::from_secs(60);

    /// Marcas abiertas (`HANDLE`), para poder soltarlas.
    static MARKS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    /// La ventana de Raíz (`HWND`), en cuanto existe.
    static WINDOW: AtomicIsize = AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// Pone una marca con nombre. `true` si ya la había puesto otra Raíz.
    fn mark(name: &str) -> bool {
        // SAFETY: el nombre termina en NUL y vive durante la llamada; sin atributos de seguridad.
        let (h, existed) = unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr());
            (h, GetLastError() == ERROR_ALREADY_EXISTS)
        };
        if h.is_null() {
            // Es de otra cuenta: con esa no se habla.
            return false;
        }
        MARKS.lock().unwrap_or_else(|e| e.into_inner()).push(h as isize);
        existed
    }

    /// Suelta las marcas: lo que se abra a continuación no debe creer que Raíz sigue abierta.
    pub fn release() {
        for h in MARKS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            // SAFETY: lo creó `mark` y solo se cierra aquí, una vez.
            unsafe { CloseHandle(h as HANDLE) };
        }
    }

    /// `false` si ya había otra ventana y se ha encargado ella.
    pub fn start(target: Option<&str>) -> bool {
        // La segunda es para los instaladores que abra otra cuenta.
        let other = mark("RaizEnMarcha");
        mark(r"Global\RaizEnMarcha");
        let pipe = pipe_name();
        if other {
            if hand_over(&pipe, target) {
                return false;
            }
            crash::log("Hay otra Raíz abierta que no contesta: se abre otra ventana.");
        }
        let started = Instant::now();
        let alive = move || match WINDOW.load(Ordering::SeqCst) {
            0 => started.elapsed() < OPENING,
            // SAFETY: solo pregunta por el estado de la ventana; una que ya no existe da 0.
            h => unsafe { IsHungAppWindow(h as _) == 0 },
        };
        let _ = thread::Builder::new().name("recados".into()).spawn(move || {
            serve(&pipe, alive, |path| {
                crash::log(&format!("Otra Raíz pide enseñar: {}", path.as_deref().unwrap_or("la ventana")));
                show();
                deliver(path);
            });
        });
        true
    }

    /// Apunta cuál es la ventana.
    pub fn window(hwnd: isize) {
        WINDOW.store(hwnd, Ordering::SeqCst);
    }

    /// Trae la ventana al frente, aunque esté minimizada.
    fn show() {
        let h = WINDOW.load(Ordering::SeqCst);
        if h == 0 {
            return;
        }
        // SAFETY: es nuestra ventana; si ya se cerró, las llamadas fallan sin más.
        unsafe {
            if IsIconic(h as _) != 0 {
                ShowWindowAsync(h as _, SW_RESTORE);
            }
            SetForegroundWindow(h as _);
        }
    }

    /// Un buzón por sesión: el de otra persona que use el equipo a la vez es otro.
    fn pipe_name() -> String {
        let mut session = 0;
        // SAFETY: Windows escribe un u32 en la variable local.
        unsafe { ProcessIdToSessionId(std::process::id(), &raw mut session) };
        format!(r"\\.\pipe\Raiz-{session}")
    }

    /// Atiende el buzón: contesta si la ventana responde y, en ese caso, entrega el recado.
    /// Sin permisos especiales, solo pueden escribir en él la misma cuenta y los administradores.
    fn serve(pipe: &str, alive: impl Fn() -> bool, take: impl Fn(Option<String>)) {
        let name = wide(pipe);
        let mut failures = 0;
        while failures < 50 {
            // SAFETY: el nombre termina en NUL y vive más que la llamada.
            let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, MAX as u32, MAX as u32, 0, std::ptr::null()) };
            if h == INVALID_HANDLE_VALUE {
                // Lo tiene aún la Raíz anterior, que se está cerrando.
                failures += 1;
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            // SAFETY: `h` es válido y nuestro; `File` lo cierra al salir de cada vuelta.
            let (mut file, ready) = unsafe { (File::from_raw_handle(h), ConnectNamedPipe(h, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED) };
            if !ready {
                failures += 1;
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            failures = 0;
            let Some(path) = read_line(&mut file) else { continue };
            let ok = alive();
            // `sync_all` espera a que la otra lea la respuesta antes de cerrar.
            let _ = file.write_all(&[u8::from(ok)]).and_then(|()| file.sync_all());
            if ok {
                take(Some(path).filter(|p| valid(p)));
            }
        }
    }

    /// El recado acaba en un salto de línea, que no puede estar en una ruta.
    fn read_line(file: &mut File) -> Option<String> {
        let (mut line, mut chunk) = (Vec::new(), [0; 512]);
        while line.len() <= MAX {
            match file.read(&mut chunk) {
                Ok(n) if n > 0 => line.extend_from_slice(&chunk[..n]),
                _ => return None,
            }
            if let Some(end) = line.iter().position(|b| *b == b'\n') {
                line.truncate(end);
                return String::from_utf8(line).ok();
            }
        }
        None
    }

    /// Pasa el recado a la otra ventana. `false` si no contesta a tiempo.
    fn hand_over(pipe: &str, target: Option<&str>) -> bool {
        let (tx, rx) = mpsc::channel();
        let (pipe, line) = (pipe.to_string(), format!("{}\n", target.unwrap_or_default()));
        thread::spawn(move || tx.send(ask(&pipe, &line)));
        rx.recv_timeout(PATIENCE).unwrap_or(false)
    }

    fn ask(pipe: &str, line: &str) -> bool {
        let until = Instant::now() + PATIENCE;
        let mut file = loop {
            // Quien tenga el buzón solo puede saber quiénes somos, no actuar en nuestro nombre.
            match OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe) {
                Ok(f) => break f,
                Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(60)),
                Err(_) => return false,
            }
        };
        // SAFETY: sin punteros. Deja que la otra ventana se ponga delante de esta.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let mut reply = [0];
        file.write_all(line.as_bytes()).is_ok() && file.read_exact(&mut reply).is_ok() && reply == [1]
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn el_recado_llega_entero_y_se_contesta() {
            let pipe = format!(r"\\.\pipe\Raiz-prueba-{}", std::process::id());
            let (tx, rx) = mpsc::channel();
            let name = pipe.clone();
            let awake = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            let state = awake.clone();
            thread::spawn(move || serve(&name, || state.load(Ordering::SeqCst), |p| tx.send(p).unwrap()));
            let wait = Duration::from_secs(5);
            let path = r"C:\Program Files\Ñandú 测试 🎮\a b.exe";
            assert!(hand_over(&pipe, Some(path)));
            assert_eq!(rx.recv_timeout(wait).unwrap().as_deref(), Some(path));
            // Sin programa: solo traer la ventana al frente.
            assert!(hand_over(&pipe, None));
            assert_eq!(rx.recv_timeout(wait).unwrap(), None);
            // Lo que no vale se queda en «enséñate».
            assert!(hand_over(&pipe, Some(r"\\servidor\a.exe")));
            assert_eq!(rx.recv_timeout(wait).unwrap(), None);
            // Una ventana colgada no se hace cargo.
            awake.store(false, Ordering::SeqCst);
            assert!(!hand_over(&pipe, Some(path)));
            assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
            // Varias a la vez: ninguna se queda sin respuesta.
            awake.store(true, Ordering::SeqCst);
            let all: Vec<_> = (0..4).map(|_| thread::spawn({ let pipe = pipe.clone(); move || hand_over(&pipe, None) })).collect();
            assert!(all.into_iter().all(|t| t.join().unwrap()));
        }

        #[test]
        fn nadie_al_otro_lado() {
            let t = Instant::now();
            assert!(!hand_over(r"\\.\pipe\Raiz-no-existe", None));
            assert!(t.elapsed() < PATIENCE + Duration::from_secs(2));
        }

        #[test]
        fn la_marca_se_ve_y_se_suelta() {
            let name = format!("RaizPrueba{}", std::process::id());
            assert!(!mark(&name));
            assert!(mark(&name));
            release();
            assert!(!mark(&name));
            release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Option<String> {
        target(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn que_programa_se_pide() {
        let exe = r"C:\Program Files\Ñandú\a b.EXE";
        assert_eq!(of(&["--target", exe]).as_deref(), Some(exe));
        assert_eq!(of(&["--renderer=opengl", &format!("--target={exe}")]).as_deref(), Some(exe));
        assert_eq!(of(&[r"d:\x.lnk"]).as_deref(), Some(r"d:\x.lnk"));
        assert_eq!(of(&["--target", "", exe]).as_deref(), Some(exe));
        for bad in [r"\\servidor\x.exe", r"\\?\C:\x.exe", "x.exe", r"C:x.exe", "C:/x.exe", r"C:\x.txt", r"C:\x", "--demo", "", "C:\\a\nb.exe", r"C:\.exe"] {
            assert_eq!(of(&["--target", bad]), None, "{bad:?}");
        }
        assert_eq!(of(&["--target"]), None);
        assert_eq!(of(&[]), None);
        assert_eq!(of(&["--target", &format!(r"C:\{}.exe", "a".repeat(MAX))]), None);
    }
}
