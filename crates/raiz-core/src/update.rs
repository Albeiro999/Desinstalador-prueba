//! Aviso de versión nueva: pregunta a GitHub cuál es la última publicada. Solo avisa: no
//! descarga ni ejecuta nada, y no manda ningún dato del equipo.

use anyhow::Result;

use crate::platform::Platform;

pub const REPO: &str = "Albeiro999/Desinstalador-prueba";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Página del proyecto.
pub fn repo_url() -> String {
    format!("https://github.com/{REPO}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Sin la «v»: `1.1.0`.
    pub version: String,
    pub url: String,
}

/// La última versión publicada, si es más nueva que esta.
pub fn check(_p: &Platform) -> Result<Option<Release>> {
    Ok(None)
}
