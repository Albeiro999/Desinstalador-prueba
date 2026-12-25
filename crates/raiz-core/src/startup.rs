//! Lo que arranca con Windows, con un interruptor que se puede deshacer.

use std::io;

use crate::model::{Hive, Program};
use crate::platform::Platform;

/// Dónde está apuntado que algo arranque con Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupSource {
    /// Valor `value` de la clave Run `key`. `approved`: clave donde Windows guarda si está activado.
    Run { hive: Hive, key: String, value: String, approved: String },
    /// Acceso directo de la carpeta Inicio.
    Folder { file: String, common: bool },
    /// Tarea programada que salta al iniciar sesión o al encender.
    Task { name: String },
    /// App de Microsoft Store: `key` tiene un valor `State`.
    Store { key: String },
    /// Servicio automático. Solo se enseña: desde aquí no se cambia.
    Service { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub id: String,
    /// Nombre para la gente: la descripción del ejecutable, o el del programa.
    pub name: String,
    pub publisher: Option<String>,
    /// Orden completa, tal como la guarda Windows.
    pub command: String,
    pub exe: Option<String>,
    /// Programa instalado al que pertenece (su `id`).
    pub program: Option<String>,
    pub enabled: bool,
    /// Lo que tendría que arrancar ya no existe.
    pub missing: bool,
    /// Seguridad, controladores o parte de Windows: mejor dejarlo como está.
    pub keep: bool,
    pub source: StartupSource,
}

/// Todo lo que arranca con Windows y no es del propio Windows.
pub fn entries(_p: &Platform, _programs: &[Program]) -> Vec<StartupEntry> {
    Vec::new()
}

/// Activa o desactiva una entrada sin borrarla.
pub fn set_enabled(_p: &Platform, _entry: &StartupEntry, _enabled: bool) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
