//! Que Raíz nunca se cierre en silencio.
//!
//! - Todo lo importante queda en un registro (`%LOCALAPPDATA%\Raiz\raiz.log`).
//! - Un fallo grave se explica en una ventana, con la ruta del registro.
//! - Si el motor gráfico principal (DirectX 12 / Vulkan) falla al arrancar, Raíz se
//!   vuelve a abrir sola con OpenGL.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Motor gráfico.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gfx {
    /// wgpu: DirectX 12, Vulkan u OpenGL, el que funcione (solo en Windows).
    Wgpu,
    /// OpenGL directo (egui_glow): el más compatible con tarjetas gráficas.
    Glow,
    /// DirectX 12 por software (WARP): funciona en cualquier Windows 10/11, aunque no
    /// haya tarjeta gráfica o su controlador falle. Más lento.
    Software,
}

/// Orden de reintento cuando un motor gráfico falla.
const CHAIN: [Gfx; 3] = [Gfx::Wgpu, Gfx::Glow, Gfx::Software];

impl Gfx {
    pub fn name(self) -> &'static str {
        match self {
            Gfx::Wgpu => "wgpu",
            Gfx::Glow => "opengl",
            Gfx::Software => "software",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "wgpu" | "dx12" | "directx" | "vulkan" => Some(Gfx::Wgpu),
            "glow" | "gl" | "opengl" => Some(Gfx::Glow),
            "software" | "warp" | "cpu" => Some(Gfx::Software),
            _ => None,
        }
    }
}

struct Config {
    gfx: Gfx,
    /// Prueba automática: se cierra sola y nunca muestra ventanas de aviso.
    smoke: Option<Duration>,
}

static CONFIG: OnceLock<Config> = OnceLock::new();
/// La interfaz ya dibujó varias veces: el motor gráfico funciona.
static RENDERED: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static SMOKE_DONE: AtomicBool = AtomicBool::new(false);
static STARTED: OnceLock<Instant> = OnceLock::new();

const ISSUES_URL: &str = "https://github.com/Albeiro999/Desinstalador-prueba/issues";

/// Lee las opciones de la línea de órdenes que afectan al arranque.
/// `--renderer=opengl|wgpu`, `--smoke-test[=segundos]`; también `RAIZ_RENDERER`.
pub fn init(args: &[String]) -> Gfx {
    let _ = STARTED.set(Instant::now());
    let mut gfx = None;
    let mut smoke = None;
    for a in args {
        if let Some(v) = a.strip_prefix("--renderer=") {
            gfx = Gfx::parse(v);
        } else if a == "--smoke-test" {
            smoke = Some(Duration::from_secs(20));
        } else if let Some(v) = a.strip_prefix("--smoke-test=") {
            smoke = Some(Duration::from_secs(v.parse().unwrap_or(20).clamp(3, 600)));
        }
    }
    if gfx.is_none() {
        gfx = std::env::var("RAIZ_RENDERER").ok().and_then(|v| Gfx::parse(&v));
    }
    let default = if cfg!(windows) { Gfx::Wgpu } else { Gfx::Glow };
    let gfx = if cfg!(windows) { gfx.unwrap_or(default) } else { Gfx::Glow };
    let _ = CONFIG.set(Config { gfx, smoke });
    install_panic_hook();
    gfx
}

fn config() -> Option<&'static Config> {
    CONFIG.get()
}

pub fn smoke_test() -> Option<Duration> {
    config().and_then(|c| c.smoke)
}

// ================================================================== Registro

/// Archivo de registro: `%LOCALAPPDATA%\Raiz\raiz.log` en Windows.
pub fn log_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("state")))
    };
    Some(base.unwrap_or_else(std::env::temp_dir).join("Raiz").join("raiz.log"))
}

/// El registro se adjunta en una página pública, y la carpeta de cada persona lleva su nombre.
fn without_names(line: &str) -> String {
    const USERS: &str = r"\users\";
    let mut out = String::with_capacity(line.len());
    // Las barras pueden venir de dos en dos, o del revés.
    let (mut rest, lower) = (line, line.to_ascii_lowercase().replace('/', r"\"));
    while let Some(i) = lower[line.len() - rest.len()..].find(USERS) {
        let name = rest[i + USERS.len()..].trim_start_matches(['\\', '/']);
        let end = name.find(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\n']).unwrap_or(name.len());
        out.push_str(&rest[..rest.len() - name.len()]);
        out.push_str(if matches!(name[..end].to_ascii_lowercase().as_str(), "" | "public" | "default") { &name[..end] } else { "(tú)" });
        rest = &name[end..];
    }
    out + rest
}

/// Añade una línea al registro. Nunca falla: si no se puede escribir, se ignora.
pub fn log(line: &str) {
    let line = &without_names(line);
    if config().is_some_and(|c| c.smoke.is_some()) {
        eprintln!("[raiz] {line}");
    }
    let Some(path) = log_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // Más de 1 MB: se guarda como .old y se empieza de nuevo.
    if fs::metadata(&path).map(|m| m.len() > 1 << 20).unwrap_or(false) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        // De una sola vez: así dos Raíz a la vez no mezclan sus líneas.
        let line = format!("{} [{}] {line}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), std::process::id());
        let _ = f.write_all(line.as_bytes());
    }
}

// ================================================================== Avisos

/// Ventana de aviso del sistema (en la prueba automática solo se registra).
pub fn message_box(title: &str, text: &str) {
    if smoke_test().is_some() {
        eprintln!("[raiz] {title}: {text}");
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (t, b) = (wide(title), wide(text));
        // SAFETY: ambas cadenas terminan en NUL y viven durante la llamada (síncrona).
        unsafe {
            MessageBoxW(std::ptr::null_mut(), b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST);
        }
    }
    #[cfg(not(windows))]
    eprintln!("{title}: {text}");
}

/// Explica un fallo grave (en español e inglés) y dónde está el registro.
pub fn fatal(what: &str) {
    log(&format!("FALLO GRAVE: {what}"));
    let log = log_path().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into());
    let text = format!(
        "Raíz no pudo continuar.\n\n{what}\n\nLos detalles están en:\n{log}\n\nPuedes enviar ese archivo en:\n{ISSUES_URL}\n\n\
         ---\nRaíz could not continue. Details are in the file above."
    );
    message_box("Raíz", &text);
}

// ================================================================== Motor gráfico

/// Vuelve a abrir Raíz con el siguiente motor gráfico (OpenGL y, si no, por software).
/// Solo vuelve si no queda ninguno o no se pudo (entonces hay que avisar).
pub fn relaunch_with_next_renderer(reason: &str) {
    let Some(cfg) = config() else { return };
    if !cfg!(windows) {
        return;
    }
    let Some(next) = CHAIN.iter().skip_while(|g| **g != cfg.gfx).nth(1).copied() else { return };
    log(&format!("El motor gráfico {} falló ({reason}). Se reintenta con {}.", cfg.gfx.name(), next.name()));
    let Ok(exe) = std::env::current_exe() else { return };
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--renderer=")).collect();
    args.push(format!("--renderer={}", next.name()).into());
    // La siguiente no debe creer que esta sigue abierta.
    crate::instance::release();
    let mut cmd = std::process::Command::new(exe);
    cmd.args(&args);
    if cfg.smoke.is_some() {
        // En la prueba automática el resultado es el del reintento.
        match cmd.status() {
            Ok(st) => std::process::exit(st.code().unwrap_or(1)),
            Err(e) => log(&format!("No se pudo reintentar: {e}")),
        }
    } else {
        match cmd.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => log(&format!("No se pudo reintentar: {e}")),
        }
    }
}

/// Llamar en cada fotograma. Marca el motor gráfico como bueno y cierra la prueba automática.
/// Devuelve `true` cuando la prueba automática ha terminado y hay que cerrar.
pub fn on_frame(summary: impl FnOnce() -> String) -> bool {
    let n = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 3 && !RENDERED.swap(true, Ordering::SeqCst) {
        let gfx = config().map(|c| c.gfx.name()).unwrap_or("?");
        log(&format!("Interfaz dibujada con {gfx} en {:.2} s.", STARTED.get().map(|s| s.elapsed()).unwrap_or_default().as_secs_f32()));
    }
    let Some(limit) = smoke_test() else { return false };
    let elapsed = STARTED.get().map(|s| s.elapsed()).unwrap_or_default();
    if elapsed >= limit && !SMOKE_DONE.swap(true, Ordering::SeqCst) {
        let mb = crate::sys::memory().map_or(0, |b| b >> 20);
        log(&format!("Prueba automática superada: {n} fotogramas en {:.1} s, {mb} MB de memoria. {}", elapsed.as_secs_f32(), summary()));
        return true;
    }
    false
}

// ================================================================== Pánicos

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("sin nombre").to_string();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "error desconocido".into());
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture();
        log(&format!("ERROR INTERNO en el hilo «{name}» ({at}): {msg}\n{bt}"));
        if name != "main" {
            // Hilos de trabajo: el trabajador avisa a la interfaz y el programa sigue.
            return;
        }
        if !RENDERED.load(Ordering::SeqCst) {
            relaunch_with_next_renderer(&msg);
        }
        fatal(&format!("Error interno: {msg}\n({at})"));
        std::process::exit(101);
    }));
}

#[cfg(test)]
mod tests {
    use super::without_names;

    #[test]
    fn el_registro_no_lleva_el_nombre_de_nadie() {
        let same = |s: &str| assert_eq!(without_names(s), s);
        assert_eq!(without_names(r"C:\Users\Ana María\AppData\x: acceso denegado"), r"C:\Users\(tú)\AppData\x: acceso denegado");
        assert_eq!(without_names(r#"argumentos ["--target", "c:\\users\\ana\\Desktop\\Ñu.lnk"]"#), r#"argumentos ["--target", "c:\\users\\(tú)\\Desktop\\Ñu.lnk"]"#);
        assert_eq!(without_names("a C:\\Users\\Ana\nb D:\\Users\\Luis: ñ"), "a C:\\Users\\(tú)\nb D:\\Users\\(tú): ñ");
        assert_eq!(without_names("un.exe --dir=C:/Users/Ana/AppData/X"), "un.exe --dir=C:/Users/(tú)/AppData/X");
        same(r"C:\Users\Public\Desktop\Juego.lnk");
        same(r"C:\Program Files\Users Tool\x");
        same("Inventario: 59 programas.");
        same(r"C:\Users\");
    }
}
