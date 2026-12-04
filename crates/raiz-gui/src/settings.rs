//! Ajustes persistentes (JSON).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LangPref {
    #[default]
    Auto,
    Es,
    En,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: LangPref,
    pub theme: ThemePref,
    /// Días que los restos permanecen en la cuarentena (1–90).
    pub quarantine_days: u32,
    /// Crear punto de restauración por defecto.
    pub restore_point: bool,
    /// Marcar también los restos de confianza media.
    pub select_medium: bool,
    /// Borrar definitivamente, sin cuarentena.
    pub permanent_delete: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: LangPref::Auto,
            theme: ThemePref::Dark,
            quarantine_days: 7,
            restore_point: true,
            select_medium: false,
            permanent_delete: false,
        }
    }
}

/// Ruta del archivo de ajustes según el sistema.
pub fn settings_path() -> Option<PathBuf> {
    if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("Raiz").join("settings.json"))
    } else {
        let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        };
        Some(base.join("raiz").join("settings.json"))
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = settings_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.quarantine_days = s.quarantine_days.clamp(1, 90);
        s
    }

    pub fn save(&self) {
        let Some(path) = settings_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}
