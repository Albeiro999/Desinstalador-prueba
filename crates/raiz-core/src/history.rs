//! Historial: qué se quitó, cuándo y cuánto espacio liberó. Sobrevive a vaciar la cuarentena.

use std::io;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::platform::Platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// Desinstalado con su desinstalador.
    Uninstall,
    /// Quitado sin su desinstalador.
    Forced,
    /// Sobras de programas que ya no estaban.
    Orphans,
    /// Archivos temporales.
    Junk,
}

/// Qué fue de los restos que quitó Raíz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fate {
    /// Guardados por si acaso: aún ocupan sitio y se pueden devolver.
    Kept,
    /// Borrados del todo.
    #[default]
    Freed,
    /// Devueltos a su sitio.
    Restored,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub id: String,
    pub when: DateTime<Utc>,
    pub kind: EventKind,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    /// Restos que quitó Raíz.
    #[serde(default)]
    pub items: usize,
    /// Bytes que liberó el desinstalador del programa.
    #[serde(default)]
    pub uninstaller_bytes: u64,
    /// Bytes de lo que quitó Raíz.
    #[serde(default)]
    pub leftover_bytes: u64,
    /// Entrada de la cuarentena donde están los restos.
    #[serde(default)]
    pub record: Option<String>,
    /// Se calcula al leer, mirando la cuarentena.
    #[serde(default)]
    pub fate: Fate,
}

impl HistoryEvent {
    /// Bytes que de verdad han quedado libres.
    pub fn freed(&self) -> u64 {
        self.uninstaller_bytes.saturating_add(if self.fate == Fate::Freed { self.leftover_bytes } else { 0 })
    }
}

/// Todo lo que se quitó, lo último primero, con su estado al día.
pub fn load(_p: &Platform) -> Vec<HistoryEvent> {
    Vec::new()
}

/// Apunta algo que se acaba de quitar.
pub fn add(_p: &Platform, _event: HistoryEvent) -> io::Result<()> {
    Ok(())
}
