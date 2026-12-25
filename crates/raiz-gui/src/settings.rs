//! Ajustes persistentes (JSON).

use std::path::PathBuf;

use chrono::{DateTime, Utc};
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
    System,
    Light,
    Dark,
}

/// Tamaño de la letra (y de todo lo demás con ella).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    /// El que el usuario haya puesto en Windows.
    #[default]
    Auto,
    Normal,
    Large,
    Larger,
}

/// Animaciones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// Como estén en Windows.
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: LangPref,
    pub theme: ThemePref,
    pub text_size: TextSize,
    pub motion: Motion,
    /// Días que se guarda por si acaso lo que se quita (1–90).
    pub quarantine_days: u32,
    /// Crear punto de restauración por defecto.
    pub restore_point: bool,
    /// Marcar también los restos de confianza media.
    pub select_medium: bool,
    /// Borrar definitivamente, sin guardar nada.
    pub permanent_delete: bool,
    /// Enseñar también los componentes que usan otros programas.
    pub show_components: bool,
    /// Preguntar una vez al día si hay una versión nueva.
    pub check_updates: bool,
    pub last_update_check: Option<DateTime<Utc>>,
}

/// Lo más que se guarda lo que se quita.
pub const MAX_DAYS: u32 = 90;

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: LangPref::Auto,
            theme: ThemePref::System,
            text_size: TextSize::Auto,
            motion: Motion::Auto,
            quarantine_days: 7,
            restore_point: true,
            select_medium: false,
            permanent_delete: false,
            show_components: false,
            check_updates: true,
            last_update_check: None,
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
    /// ¿Toca mirar si hay versión nueva? Como mucho, una vez al día.
    pub fn update_due(&self, now: DateTime<Utc>) -> bool {
        self.check_updates && self.last_update_check.is_none_or(|t| t > now || now - t > chrono::Duration::hours(20))
    }

    /// Lee ajustes de `path`: ausente, ilegible, corrupto o enorme → valores por defecto.
    pub fn load_from(path: Option<PathBuf>) -> Self {
        const MAX_BYTES: u64 = 1 << 20;
        let Some(path) = path.filter(|p| p.exists()) else { return Self::default() };
        let text = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_BYTES).then(|| std::fs::read_to_string(&path).ok()).flatten();
        let mut s = text.and_then(|t| Self::parse(&t)).unwrap_or(Self { quarantine_days: MAX_DAYS, ..Self::default() });
        s.quarantine_days = s.quarantine_days.clamp(1, MAX_DAYS);
        s
    }

    /// Cada ajuste por su cuenta: uno que no se entienda (de una versión más nueva, o cambiado a
    /// mano) no se lleva a los demás.
    fn parse(text: &str) -> Option<Self> {
        let read: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let mut good = serde_json::Map::new();
        // Si no se sabe cuántos días hay que guardar lo que se quita, los que más.
        let mut days_unknown = false;
        for (name, value) in read {
            good.insert(name.clone(), value);
            if serde_json::from_value::<Self>(good.clone().into()).is_err() {
                good.remove(&name);
                days_unknown |= name == "quarantine_days";
            }
        }
        serde_json::from_value::<Self>(good.into()).ok().map(|s| if days_unknown { Self { quarantine_days: MAX_DAYS, ..s } } else { s })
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
        // Sin saber cuántos días se querían, no se vacía nada antes de los que más se pueden pedir.
        let unknown = Settings { quarantine_days: 90, ..Settings::default() };
        for bad in [&b"{"[..], b"", b"\xff\xfe\x00garbage", b"[1,2]", b"null", b"{\"quarantine_days\":\"mucho\"}"] {
            std::fs::write(&f, bad).unwrap();
            assert_eq!(Settings::load_from(Some(f.clone())), unknown);
            // Y siguen siendo esos después de guardar otra cosa y volver a abrir.
            assert!(Settings { last_update_check: Some(Utc::now()), ..Settings::load_from(Some(f.clone())) }.save_to(Some(f.clone())));
            assert_eq!(Settings::load_from(Some(f.clone())).quarantine_days, 90);
        }
        // Un directorio donde se espera el archivo tampoco debe fallar.
        assert_eq!(Settings::load_from(Some(d.clone())), unknown);
        // Un ajuste que no se entiende no se lleva a los demás.
        std::fs::write(&f, r#"{"theme":"neon","quarantine_days":30,"language":"en","de_otra_version":[1]}"#).unwrap();
        assert_eq!(Settings::load_from(Some(f.clone())), Settings { quarantine_days: 30, language: LangPref::En, ..Settings::default() });
        std::fs::write(&f, r#"{"quarantine_days": 0}"#).unwrap();
        assert_eq!(Settings::load_from(Some(f.clone())).quarantine_days, 1);
        std::fs::write(&f, r#"{"quarantine_days": 4000000000}"#).unwrap();
        assert_eq!(Settings::load_from(Some(f.clone())).quarantine_days, 90);
        std::fs::write(&f, "\u{feff}{\"theme\":\"light\"}").unwrap();
        assert_eq!(Settings::load_from(Some(f)).theme, ThemePref::Light);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn aviso_de_version_una_vez_al_dia() {
        let now = Utc::now();
        let at = |h: i64| Settings { last_update_check: Some(now - chrono::Duration::hours(h)), ..Settings::default() };
        assert!(Settings::default().update_due(now) && at(21).update_due(now) && at(-5).update_due(now));
        assert!(!at(3).update_due(now) && !Settings { check_updates: false, ..at(99) }.update_due(now));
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
