//! Normalización y comparación de nombres de programas, fabricantes y carpetas.
//!
//! Regla de oro: un nombre por sí solo es una prueba débil. Solo cuenta como prueba
//! fuerte si es distintivo (no genérico, suficientemente largo) y coincide exactamente.

/// Palabras que nunca identifican a un programa por sí solas.
const GENERIC: &[&str] = &[
    "app", "apps", "application", "applications", "bin", "cache", "caches", "client", "common",
    "commonfiles", "config", "crashpad", "crashreports", "crashdumps", "data", "default", "desktop",
    "documents", "downloads", "driver", "drivers", "files", "framework", "game", "games", "helper",
    "install", "installer", "launcher", "lib", "local", "locallow", "log", "logs", "microsoft",
    "music", "net", "packages", "pictures", "plugins", "program", "programs", "programdata",
    "roaming", "runtime", "runtimes", "sdk", "service", "services", "settings", "setup", "shared",
    "system", "system32", "temp", "tmp", "tools", "uninstall", "update", "updater", "updates",
    "user", "userdata", "users", "videos", "windows", "x64", "x86", "default user", "public",
    "free", "my", "new", "pro", "open", "home", "media", "player", "studio", "suite", "manager",
];

/// Palabras corrientes que quedan al quitar el fabricante («Amazon Photos», «Google Drive»): fuera
/// de la carpeta del fabricante no prueban nada.
const COMMON_WORDS: &[&str] = &[
    "assistant", "backup", "browser", "calendar", "camera", "chat", "cloud", "connect", "desktop", "drive",
    "editor", "hub", "link", "live", "mail", "maps", "meet", "mobile", "music", "notes", "office", "one", "paint",
    "photo", "photos", "play", "reader", "remote", "search", "security", "support", "sync", "video", "videos",
    "viewer", "web",
];

/// ¿Dice ser una beta o una versión de prueba? Es otra instalación que la normal.
pub(crate) fn is_preview(name: &str) -> bool {
    normalize(name).split(' ').any(|t| t == "beta" || t == "trial")
}

/// Números de versión sueltos de un nombre (`Python 3.12` → `3.12`); 32 y 64 son la arquitectura.
fn versions(name: &str) -> Vec<String> {
    apart(name)
        .split_whitespace()
        .map(|t| t.trim_matches(['(', ')', '[', ']']))
        .filter(|t| is_version_token(t))
        .map(|t| t.trim_start_matches('v').trim_matches('.').to_string())
        .filter(|t| !t.is_empty() && t != "32" && t != "64")
        .collect()
}

/// Sufijos societarios que se quitan del nombre del fabricante.
const COMPANY_SUFFIXES: &[&str] = &[
    "inc", "incorporated", "llc", "ltd", "limited", "corp", "corporation", "co", "company", "gmbh",
    "ag", "sa", "sas", "srl", "sro", "bv", "nv", "oy", "ab", "as", "pty", "plc", "kk", "spa", "sl",
    "lp", "llp", "the",
];

/// Palabras que se quitan del nombre de un programa: arquitectura, idioma, ediciones de versión.
const NAME_NOISE: &[&str] = &["x64", "x86", "amd64", "arm64", "64bit", "32bit", "64", "32", "bit", "version", "release", "v", "trial", "beta"];

/// Pasa a minúsculas, quita el contenido entre paréntesis/corchetes y deja solo letras,
/// dígitos, `+` y `#`; el resto se convierte en espacios.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            c if c.is_alphanumeric() || c == '+' || c == '#' => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_version_token(t: &str) -> bool {
    let t = t.strip_prefix('v').unwrap_or(t);
    // `2.10.38-1` también; `2015-2022` son los años del nombre.
    let dashed = t.starts_with(|c: char| c.is_ascii_digit()) && t.contains('.');
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || (dashed && c == '-'))
}

/// `Filmora 14(Build 14.0)` → `Filmora 14 (Build 14.0)`.
fn apart(name: &str) -> String {
    name.replace('(', " (").replace('[', " [")
}

/// Lo que algunos añaden a su nombre en su carpeta: `canva-updater`, `DBeaverData`.
fn without_tail(folder: &str) -> &str {
    let bare = ["updater", "data", "cache"].iter().find_map(|t| folder.strip_suffix(t));
    bare.filter(|b| b.chars().count() >= 4 && is_distinctive(b)).unwrap_or(folder)
}

/// Nombre de programa limpio: sin versión, arquitectura ni idioma. `Mozilla Firefox (x64 es-ES) 128.0` → `mozilla firefox`.
pub fn program_key(name: &str) -> String {
    // Los números de versión con puntos se pierden al normalizar, así que se filtran antes.
    let name = apart(name);
    let filtered: Vec<&str> = name.split_whitespace().filter(|t| !is_version_token(t)).collect();
    let norm = normalize(&filtered.join(" "));
    let tokens: Vec<&str> = norm
        .split(' ')
        .filter(|t| !t.is_empty() && !NAME_NOISE.contains(t))
        .collect();
    // «Microsoft Visual C++ 2015-2022 Redistributable» conserva los años: son parte del nombre.
    tokens.join(" ")
}

/// Fabricante limpio: `Zoom Video Communications, Inc.` → `zoom video communications`.
pub fn publisher_key(publisher: &str) -> String {
    let norm = normalize(publisher);
    let mut tokens: Vec<&str> = norm.split(' ').filter(|t| !t.is_empty()).collect();
    while tokens.len() > 1 && tokens.last().is_some_and(|t| COMPANY_SUFFIXES.contains(t)) {
        tokens.pop();
    }
    tokens.join(" ")
}

/// Sin espacios: para comparar `Visual Studio Code` con `VisualStudioCode`.
pub fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// ¿El nombre (ya normalizado o compacto) es lo bastante distintivo para identificar algo?
pub fn is_distinctive(key: &str) -> bool {
    let c = compact(key);
    c.chars().count() >= 3
        && !c.chars().all(|ch| ch.is_ascii_digit())
        && !GENERIC.contains(&key)
        && !GENERIC.contains(&c.as_str())
}

/// Claves de nombre de un programa para comparar con carpetas y claves del registro.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameKeys {
    /// Nombre completo compacto: `mozillafirefox`.
    pub full: String,
    /// Nombre sin el fabricante delante, compacto: `firefox`. Vacío si no aplica.
    pub core: String,
    /// Fabricante compacto completo: `zoomvideocommunications`.
    pub vendor: String,
    /// Primera palabra del fabricante (marca), si es distintiva: `zoom`.
    pub vendor_brand: String,
    /// El núcleo del nombre es también la marca del fabricante (Spotify de Spotify AB).
    pub name_is_brand: bool,
    /// Primera palabra del nombre, si es distintiva y no es el fabricante: `vlc` de «VLC media player».
    pub first_word: String,
    /// Números de versión del nombre.
    pub versions: Vec<String>,
    /// El nombre dice que es una beta o de prueba (sus carpetas a veces no: «OldGame Trial»).
    pub preview: bool,
}

impl NameKeys {
    pub fn new(name: &str, publisher: Option<&str>) -> Self {
        let pk = program_key(name);
        let vk = publisher.map(publisher_key).unwrap_or_default();
        let full = compact(&pk);
        let vendor = compact(&vk);
        let vendor_first = vk.split(' ').next().unwrap_or("").to_string();
        let vendor_brand = if is_distinctive(&vendor_first) { vendor_first.clone() } else { String::new() };

        // Núcleo: quita el fabricante (completo o su primera palabra) del principio del nombre.
        let mut core = String::new();
        for prefix in [vk.as_str(), vendor_first.as_str()] {
            if !prefix.is_empty()
                && let Some(rest) = pk.strip_prefix(prefix) {
                let rest = rest.trim();
                if !rest.is_empty() {
                    core = compact(rest);
                    break;
                }
            }
        }
        let first_word = pk.split(' ').next().unwrap_or("");
        let name_is_brand = !vendor_brand.is_empty()
            && (full == vendor_brand || first_word == vendor_brand || full == vendor);
        let first_word = if first_word != full
            && first_word != vendor_brand
            && compact(first_word) != vendor
            && is_distinctive(first_word)
        {
            first_word.to_string()
        } else {
            String::new()
        };
        Self { full, core, vendor, vendor_brand, name_is_brand, first_word, versions: versions(name), preview: is_preview(name) }
    }

    /// Claves de producto distintivas (completo y núcleo).
    fn product_keys(&self) -> impl Iterator<Item = &str> {
        [self.full.as_str(), self.core.as_str()].into_iter().filter(|k| !k.is_empty() && is_distinctive(k))
    }

    /// ¿Una carpeta/clave con este nombre ES el producto? Devuelve la fuerza de la coincidencia.
    pub fn product_match(&self, folder_name: &str) -> NameMatch {
        let f = compact(&program_key(folder_name));
        if f.is_empty() || !is_distinctive(&f) || (self.vendor_match(folder_name) && f != self.full) {
            return NameMatch::None;
        }
        // «Adobe Photoshop 2023» no es la carpeta de Photoshop 2024, ni «Foo Beta» la de Foo.
        let theirs = versions(folder_name);
        let same = |a: &String, b: &String| a == b || a.starts_with(&format!("{b}.")) || b.starts_with(&format!("{a}."));
        let other_version = (is_preview(folder_name) && !self.preview)
            || (!theirs.is_empty() && !self.versions.is_empty() && !theirs.iter().any(|t| self.versions.iter().any(|v| same(t, v))));
        for k in self.product_keys() {
            let same = f == k || without_tail(&f) == k;
            if same && other_version {
                return NameMatch::Partial;
            }
            if same {
                // Fuerte si el nombre es largo, de varias palabras o es la marca del fabricante.
                let common = k != self.full && COMMON_WORDS.contains(&k);
                let strong = !common && (k.chars().count() >= 4 || self.name_is_brand);
                return if strong { NameMatch::Exact } else { NameMatch::ExactShort };
            }
        }
        if !self.first_word.is_empty() && f == self.first_word {
            return NameMatch::ExactShort;
        }
        for k in self.product_keys() {
            if k.chars().count() >= 5 && f.chars().count() >= 5 && (f.contains(k) || k.contains(&f)) {
                return NameMatch::Partial;
            }
        }
        NameMatch::None
    }

    /// ¿Es el nombre entero del producto (con o sin fabricante), no una parte?
    pub fn whole_match(&self, folder_name: &str) -> bool {
        let f = compact(&program_key(folder_name));
        (self.preview || !is_preview(folder_name)) && self.product_keys().any(|k| f == k || without_tail(&f) == k)
    }

    /// ¿Es la carpeta/clave del fabricante (`Mozilla`, `Adobe`)?
    pub fn vendor_match(&self, folder_name: &str) -> bool {
        let f = compact(&publisher_key(folder_name));
        if f.is_empty() || !is_distinctive(&f) {
            return false;
        }
        (!self.vendor.is_empty() && f == self.vendor) || (!self.vendor_brand.is_empty() && f == self.vendor_brand)
    }
}

/// Fuerza de una coincidencia de nombre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameMatch {
    None,
    /// Contiene o está contenido en el nombre.
    Partial,
    /// Igual a un nombre corto o solo a la primera palabra (riesgo de coincidir con otro programa).
    ExactShort,
    /// Igual y distintivo.
    Exact,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(program_key("Mozilla Firefox (x64 es-ES) 128.0"), "mozilla firefox");
        assert_eq!(program_key("7-Zip 24.08 (x64)"), "7 zip");
        assert_eq!(program_key("Python 3.12.1 (64-bit)"), "python");
        assert_eq!(program_key("PuTTY release 0.81 (64-bit)"), "putty");
        assert_eq!(program_key("GIMP 2.10.38-1"), "gimp");
        assert_eq!(program_key("Wondershare Filmora 14(Build 14.0.12)"), "wondershare filmora");
        assert_eq!(program_key("Microsoft Visual C++ 2015-2022 Redistributable (x64)"), "microsoft visual c++ 2015 2022 redistributable");
        assert_eq!(publisher_key("Zoom Video Communications, Inc."), "zoom video communications");
        assert_eq!(publisher_key("Spotify AB"), "spotify");
    }

    #[test]
    fn firefox() {
        let k = NameKeys::new("Mozilla Firefox (x64 es-ES)", Some("Mozilla"));
        assert_eq!(k.full, "mozillafirefox");
        assert_eq!(k.core, "firefox");
        assert_eq!(k.product_match("Mozilla Firefox"), NameMatch::Exact);
        assert_eq!(k.product_match("Firefox"), NameMatch::Exact);
        assert!(k.vendor_match("Mozilla"));
        assert_eq!(k.product_match("Mozilla"), NameMatch::None);
        assert_eq!(k.product_match("Extensions"), NameMatch::None);
    }

    #[test]
    fn brands_and_short_names() {
        let z = NameKeys::new("Zoom Workplace", Some("Zoom Video Communications, Inc."));
        assert!(z.name_is_brand);
        assert!(z.vendor_match("Zoom"));
        let s = NameKeys::new("Spotify", Some("Spotify AB"));
        assert_eq!(s.product_match("Spotify"), NameMatch::Exact);
        let v = NameKeys::new("VLC media player", Some("VideoLAN"));
        assert_eq!(v.product_match("vlc"), NameMatch::ExactShort, "solo la primera palabra: prueba débil");
        assert!(v.vendor_match("VideoLAN"));
        let g = NameKeys::new("Update", None);
        assert_eq!(g.product_match("Update"), NameMatch::None, "genérico");
    }

    #[test]
    fn lo_que_se_anade_al_nombre() {
        let k = NameKeys::new("DBeaver 24.3.0", Some("DBeaver Corp"));
        assert_eq!(k.product_match("DBeaverData"), NameMatch::Exact);
        assert_eq!(k.product_match("dbeaver-updater"), NameMatch::Exact);
        assert_eq!(k.product_match("DBeaver Toolkit"), NameMatch::Partial);
        // Quitarlo no puede dejar una palabra cualquiera.
        assert_eq!(NameKeys::new("User", None).product_match("UserData"), NameMatch::None);
        assert_eq!(NameKeys::new("npm", None).product_match("npm-cache"), NameMatch::None);
    }

    #[test]
    fn partials_are_weak() {
        let k = NameKeys::new("Visual Studio Code", Some("Microsoft Corporation"));
        assert_eq!(k.product_match("Microsoft Visual Studio"), NameMatch::None);
        assert_eq!(k.product_match("Visual Studio Code Insiders"), NameMatch::Partial);
        assert_eq!(k.product_match("VisualStudioCode"), NameMatch::Exact);
    }
}
