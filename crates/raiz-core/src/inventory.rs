//! Inventario de programas instalados. (Stub: lo implementa el agente de parsers.)
use crate::model::Program;
use crate::platform::Platform;

/// Programas clásicos de las claves Uninstall (HKLM 64, HKLM 32, HKCU).
pub fn registry_programs(_p: &Platform) -> Vec<Program> { Vec::new() }
/// Aplicaciones de Microsoft Store desinstalables.
pub fn store_programs(_p: &Platform) -> Vec<Program> { Vec::new() }
