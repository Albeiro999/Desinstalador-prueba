//! Comandos de desinstalación. (Stub: lo implementa el agente de parsers.)
use crate::model::{Program, UninstallCommand};
use crate::platform::Platform;

pub fn build_uninstall_command(_p: &Platform, _prog: &Program, _silent: bool) -> Option<UninstallCommand> { None }
/// Separa ejecutable y argumentos de un comando, resolviendo rutas sin comillas con espacios.
pub fn split_command(_cmd: &str, _exists: &dyn Fn(&str) -> bool) -> Option<(String, String)> { None }
/// `{12345678-ABCD-...}` → GUID empaquetado de Windows Installer.
pub fn pack_guid(_code: &str) -> Option<String> { None }
