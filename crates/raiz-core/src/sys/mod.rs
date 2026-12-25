//! Implementaciones reales del sistema.

#[cfg(windows)]
mod guard;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
pub mod windows;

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
