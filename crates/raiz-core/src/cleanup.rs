//! Archivos temporales: una lista cerrada de sitios que Windows y los programas vuelven a
//! crear solos. Se borran para siempre, sin cuarentena.

use std::sync::atomic::AtomicBool;

use chrono::{DateTime, Utc};

use crate::platform::Platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JunkKind {
    /// `%TEMP%` del usuario.
    UserTemp,
    /// `Windows\Temp`.
    WindowsTemp,
    /// Documentos y cosas del usuario que han acabado en `%TEMP%`: sin marcar, y si se eligen
    /// se guardan por si acaso en vez de borrarse.
    TempDocuments,
    /// Volcados de memoria e informes de errores.
    CrashReports,
    /// Carpetas `C:\NVIDIA`, `C:\AMD`... con instaladores de controladores ya usados.
    DriverSetups,
    /// Caché de navegadores.
    BrowserCache,
    /// Caché de otros programas conocidos (Discord, Spotify, Teams...).
    AppCache,
    /// Sombreadores compilados de la tarjeta gráfica.
    GpuCache,
    /// Papelera de reciclaje.
    RecycleBin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JunkItem {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Lo más reciente que hay dentro.
    pub modified: Option<DateTime<Utc>>,
}

/// Una casilla de la pantalla «Limpieza».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JunkGroup {
    pub kind: JunkKind,
    /// Programa del grupo («Chrome»), si el tipo tiene varios.
    pub app: Option<String>,
    pub items: Vec<JunkItem>,
    pub bytes: u64,
    /// Marcado de serie.
    pub selected: bool,
    /// Programa abierto que impide limpiarlo ahora.
    pub busy: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanOutcome {
    pub freed: u64,
    pub removed: usize,
    /// En uso o sin permiso: se quedan donde estaban.
    pub skipped: usize,
    /// Bytes guardados por si acaso (lo que podía ser del usuario).
    pub kept: u64,
}

/// Busca qué se puede limpiar. `progress` recibe cada tipo al empezarlo.
pub fn find(_p: &Platform, _progress: &dyn Fn(JunkKind)) -> Vec<JunkGroup> {
    Vec::new()
}

/// Borra los grupos marcados, salvo [`JunkKind::TempDocuments`] (los guarda el motor).
/// `progress` recibe los bytes liberados hasta el momento.
pub fn clean(_p: &Platform, _groups: &[JunkGroup], _cancel: &AtomicBool, _progress: &dyn Fn(u64)) -> CleanOutcome {
    CleanOutcome::default()
}
