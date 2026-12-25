//! Implementaciones reales del sistema.

#[cfg(windows)]
mod guard;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
pub mod windows;

/// Lo primero que hace Raíz al arrancar: las DLL que se carguen después también salen de `System32`
/// aunque haya otra con el mismo nombre junto al programa. Raíz trabaja como administrador, y en
/// Descargas cabe cualquier cosa.
pub fn harden() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{ProcessImageLoadPolicy, SetProcessMitigationPolicy};
        // PreferSystem32Images
        let policy: u32 = 1 << 2;
        // SAFETY: la directiva es un campo de bits de 4 bytes, local.
        unsafe { SetProcessMitigationPolicy(ProcessImageLoadPolicy, (&raw const policy).cast(), 4) };
    }
}

/// Plataforma real del equipo. En Windows lee el registro y los archivos de verdad.
#[cfg(windows)]
pub fn native_platform() -> anyhow::Result<crate::platform::Platform> {
    windows::platform()
}

/// Fuera de Windows no hay plataforma real: usa la demo.
#[cfg(not(windows))]
pub fn native_platform() -> anyhow::Result<crate::platform::Platform> {
    anyhow::bail!("Raíz solo funciona en Windows. Usa el modo demo (--demo) para probarlo.")
}
