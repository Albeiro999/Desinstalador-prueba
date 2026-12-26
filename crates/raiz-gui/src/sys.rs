//! Lo que la ventana le pregunta directamente a Windows: idioma, animaciones y color del título.

/// Idioma del sistema (código tipo «es-ES»), si se conoce.
pub fn system_language() -> Option<String> {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85];
        // SAFETY: el búfer es válido y su longitud se pasa tal cual.
        let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n > 1 {
            return Some(String::from_utf16_lossy(&buf[..(n as usize - 1)]));
        }
        None
    }
    #[cfg(not(windows))]
    {
        for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
            if let Ok(v) = std::env::var(var)
                && !v.is_empty() && v != "C" && v != "POSIX" {
                return Some(v);
            }
        }
        None
    }
}

/// Lo que se puede tardar entre los dos clics de un doble clic (Configuración → Mouse).
pub fn double_click_secs() -> f64 {
    #[cfg(windows)]
    {
        // SAFETY: no recibe nada; devuelve milisegundos.
        f64::from(unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }) / 1000.0
    }
    #[cfg(not(windows))]
    {
        0.5
    }
}

/// «Mostrar animaciones en Windows» (Configuración → Accesibilidad → Efectos visuales).
pub fn animations_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut on: windows_sys::core::BOOL = 1;
        // SAFETY: Windows escribe un BOOL en la variable local.
        let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
        ok == 0 || on != 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Memoria que usa Raíz (solo suya), en bytes.
pub fn memory() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: estructura POD local con su tamaño; el seudo-handle no se cierra.
        unsafe {
            let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            c.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            (K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut c, c.cb) != 0).then_some(c.PagefileUsage as u64)
        }
    }
    #[cfg(not(windows))]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find_map(|l| l.strip_prefix("RssAnon:"))?;
        line.trim().trim_end_matches("kB").trim().parse::<u64>().ok().map(|kb| kb * 1024)
    }
}

/// La ventana de Raíz: se apunta cuál es, acepta que se le suelten programas encima y se pinta su
/// barra de título con los colores de Raíz (Windows 11; en Windows 10 se queda como está).
pub fn title_bar(frame: &eframe::Frame, back: egui::Color32, text: egui::Color32, dark: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
        let Ok(handle) = frame.window_handle() else { return };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
        crate::instance::window(h.hwnd.get());
        crate::dropfiles::accept(h.hwnd.get());
        let colorref = |c: egui::Color32| u32::from(c.r()) | u32::from(c.g()) << 8 | u32::from(c.b()) << 16;
        for (attr, value) in [(DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark)), (DWMWA_CAPTION_COLOR, colorref(back)), (DWMWA_TEXT_COLOR, colorref(text))] {
            // SAFETY: la ventana es la nuestra y sigue viva; el valor es un u32 local de 4 bytes.
            unsafe { DwmSetWindowAttribute(h.hwnd.get() as _, attr as u32, (&raw const value).cast(), 4) };
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, back, text, dark);
    }
}
