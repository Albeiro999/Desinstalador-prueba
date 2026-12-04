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
        let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
        Some(PathBuf::from(appdata).join("Raiz").join("settings.json"))
    } else {
        let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?).join(".config"),
        };
        Some(base.join("raiz").join("settings.json"))
    }
}

impl Settings {
    /// Lee ajustes de `path`: ausente, ilegible, corrupto o enorme → valores por defecto.
    pub fn load_from(path: Option<PathBuf>) -> Self {
        const MAX_BYTES: u64 = 1 << 20;
        let mut s: Settings = path
            .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_BYTES))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        s.quarantine_days = s.quarantine_days.clamp(1, 90);
        s
    }

    pub fn load() -> Self {
        Self::load_from(settings_path())
    }

    /// Guarda en `path` (escribe un temporal y lo renombra). Devuelve si se pudo.
    pub fn save_to(&self, path: Option<PathBuf>) -> bool {
        let Some(path) = path else { return false };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(text) = serde_json::to_string_pretty(self) else { return false };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&tmp);
        // Último recurso: escribir directamente.
        std::fs::write(path, text).is_ok()
    }

    pub fn save(&self) {
        let _ = self.save_to(settings_path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("raiz-settings-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn missing_or_none_path_gives_defaults() {
        assert_eq!(Settings::load_from(None), Settings::default());
        assert_eq!(Settings::load_from(Some(tmp("missing").join("x.json"))), Settings::default());
    }

    #[test]
    fn corrupt_files_give_defaults() {
        let d = tmp("corrupt");
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("settings.json");
        for bad in [&b"{"[..], b"", b"\xff\xfe\x00garbage", b"[1,2]", b"{\"theme\":\"neon\"}", b"null"] {
            std::fs::write(&f, bad).unwrap();
            assert_eq!(Settings::load_from(Some(f.clone())), Settings::default());
        }
        // Un directorio donde se espera el archivo tampoco debe fallar.
        assert_eq!(Settings::load_from(Some(d.clone())), Settings::default());
        std::fs::write(&f, r#"{"quarantine_days": 0}"#).unwrap();
        assert_eq!(Settings::load_from(Some(f.clone())).quarantine_days, 1);
        std::fs::write(&f, r#"{"quarantine_days": 4000000000}"#).unwrap();
        assert_eq!(Settings::load_from(Some(f.clone())).quarantine_days, 90);
        std::fs::write(&f, "\u{feff}{\"theme\":\"light\"}").unwrap();
        assert_eq!(Settings::load_from(Some(f)).theme, ThemePref::Light);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn save_roundtrip_and_failures() {
        let d = tmp("save");
        let f = d.join("sub").join("settings.json");
        let s = Settings { language: LangPref::En, quarantine_days: 30, ..Settings::default() };
        assert!(s.save_to(Some(f.clone())));
        assert_eq!(Settings::load_from(Some(f.clone())), s);
        assert!(s.save_to(Some(f)));
        // Sin ruta (APPDATA sin definir) o con ruta imposible: no entra en pánico.
        assert!(!s.save_to(None));
        let blocker = d.join("file");
        std::fs::write(&blocker, "x").unwrap();
        assert!(!s.save_to(Some(blocker.join("settings.json"))));
        let _ = std::fs::remove_dir_all(d);
    }
}
