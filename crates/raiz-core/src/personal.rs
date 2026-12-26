//! Reconoce lo que es del usuario y no del programa.
//!
//! Un programa se vuelve a instalar; doscientas horas de partidas, no. Lo que se reconoce
//! aquí nunca se marca solo, la interfaz dice qué es y la cuarentena no lo vacía por su
//! cuenta. Ante la duda se dice que sí: el coste es una casilla sin marcar.

use std::collections::VecDeque;

use crate::model::Personal;
use crate::platform::Platform;
use crate::winpath;

/// Hasta dónde se mira dentro de una carpeta.
const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 6_000;

/// Carpetas que guardan partidas. «Saved» a secas no vale: Unreal guarda ahí registros.
const SAVE_DIRS: &[&str] = &["save", "saves", "savegame", "savegames", "saved games", "save games", "savedata", "save data", "savedgames"];
const SAVE_EXTENSIONS: &[&str] = &["sav", "save", "savegame", "ess", "fos", "rpgsave", "rmmzsave", "rvdata2"];
/// Una carpeta «save» con código dentro es una biblioteca, no partidas.
const CODE_EXTENSIONS: &[&str] = &["js", "mjs", "cjs", "ts", "tsx", "jsx", "map", "css", "html", "md", "py", "rb", "go", "rs", "c", "h", "cpp", "dll", "exe", "svg", "ico", "woff", "woff2"];

/// Aquí dentro nunca hay nada del usuario.
const SKIP_DIRS: &[&str] = &["node_modules", "cache", "cache2", "code cache", "gpucache", "logs", "crashpad"];

const MAIL_FILES: &[&str] = &["global-messages-db.sqlite", "abook.sqlite"];
const MAIL_EXTENSIONS: &[&str] = &["pst", "mbox", "msf", "eml"];
const PASSWORD_EXTENSIONS: &[&str] = &["kdbx", "kdb", "opvault"];
const WALLET_FILES: &[&str] = &["wallet.dat", "seed.seco", "passphrase.json", "default_wallet"];

/// Lo que hay del usuario en `path` (archivo o carpeta), si hay algo.
pub fn inspect(p: &Platform, path: &str) -> Option<Personal> {
    let n = winpath::norm(path);
    let d = &p.dirs;
    let saved_games = if d.user_profile.is_empty() { String::new() } else { winpath::join(&d.user_profile, "Saved Games") };
    if !saved_games.is_empty() && winpath::is_within(path, &saved_games) {
        return Some(Personal::SavedGames);
    }
    let mut found = scan(p, path);
    let folders = [&d.documents, &d.pictures, &d.music, &d.videos, &d.desktop, &d.downloads];
    // Un acceso directo del escritorio es del programa, no un documento.
    let shortcut = matches!(winpath::extension(&n).as_deref(), Some("lnk" | "url"));
    if found.is_none() && !shortcut && folders.iter().any(|r| !r.is_empty() && winpath::within_norm(&n, &winpath::norm(r))) {
        found = Some(Personal::Documents);
    }
    found
}

/// Mira los nombres de dentro. Gana lo más difícil de recuperar (el orden de [`Personal`]).
fn scan(p: &Platform, path: &str) -> Option<Personal> {
    let root = p.fs.stat(path)?;
    if root.is_link {
        return None;
    }
    if !root.is_dir {
        return by_file(&root.name, root.size, &winpath::norm(&winpath::parent(path).unwrap_or_default()));
    }
    let mut best: Option<Personal> = None;
    let mut seen = 0usize;
    let mut queue = VecDeque::from([(root.path, 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let norm = winpath::norm(&dir);
        for e in p.fs.list_dir(&dir) {
            seen += 1;
            if seen > MAX_ENTRIES {
                return best;
            }
            if e.is_link {
                continue;
            }
            if e.is_dir {
                if depth < MAX_DEPTH && !SKIP_DIRS.contains(&e.name.to_lowercase().as_str()) {
                    queue.push_back((e.path, depth + 1));
                }
                continue;
            }
            best = best.max(by_file(&e.name, e.size, &norm));
        }
    }
    best
}

/// Qué delata un archivo. `dir` es su carpeta, normalizada.
fn by_file(name: &str, size: u64, dir: &str) -> Option<Personal> {
    if size == 0 {
        return None;
    }
    let name = name.to_lowercase();
    let name = name.as_str();
    let ext = winpath::extension(name).unwrap_or_default();
    let ext = ext.as_str();
    let parent = dir.rsplit('\\').next().unwrap_or("");
    if WALLET_FILES.contains(&name) || parent == "wallets" || (parent == "keystore" && name.starts_with("utc--")) {
        return Some(Personal::Wallet);
    }
    if PASSWORD_EXTENSIONS.contains(&ext) {
        return Some(Personal::Passwords);
    }
    if (name == "db.sqlite" && dir.ends_with(r"signal\sql")) || name == "viber.db" {
        return Some(Personal::Messages);
    }
    if MAIL_FILES.contains(&name) || MAIL_EXTENSIONS.contains(&ext) {
        return Some(Personal::Mail);
    }
    // Las apps hechas con Chromium también tienen un «Login Data» vacío: solo cuenta el de un
    // navegador de verdad, que vive en «User Data» (u «Opera Stable»).
    let browser = dir.contains(r"\user data\") || dir.contains(r"\opera software\");
    if matches!(name, "places.sqlite" | "logins.json" | "key4.db") || (browser && matches!(name, "login data" | "bookmarks")) {
        return Some(Personal::BrowserProfile);
    }
    if (SAVE_DIRS.contains(&parent) && !CODE_EXTENSIONS.contains(&ext)) || SAVE_EXTENSIONS.contains(&ext) || in_save_subdir(dir, ext) {
        return Some(Personal::SavedGames);
    }
    if name == "plum.sqlite" || (name == "database.sqlite" && dir.contains("joplin")) {
        return Some(Personal::Documents);
    }
    None
}

/// `saves\Mundo\level.dat`: las partidas suelen tener su propia carpeta dentro.
fn in_save_subdir(dir: &str, ext: &str) -> bool {
    let mut parts = dir.rsplit('\\');
    parts.next();
    parts.next().is_some_and(|up| SAVE_DIRS.contains(&up)) && !CODE_EXTENSIONS.contains(&ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::KnownDirs;
    use std::sync::Arc;
    use std::time::SystemTime;

    fn plat(files: &[(&str, u64)]) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        let fs = MemFs::new();
        for (f, size) in files {
            fs.add_file(f, *size, SystemTime::UNIX_EPOCH);
        }
        Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true }
    }

    const ROAMING: &str = r"C:\Users\Ana\AppData\Roaming";

    #[test]
    fn reconoce_cada_cosa() {
        for (file, want) in [
            (r"Juego\Saves\partida1.dat", Personal::SavedGames),
            (r"Juego\Saved\SaveGames\slot0.sav", Personal::SavedGames),
            (r".minecraft\saves\Mundo\level.dat", Personal::SavedGames),
            (r"Mozilla\Firefox\Profiles\x.default\places.sqlite", Personal::BrowserProfile),
            (r"Chromium\User Data\Default\Login Data", Personal::BrowserProfile),
            (r"Thunderbird\Profiles\x\global-messages-db.sqlite", Personal::Mail),
            (r"Signal\sql\db.sqlite", Personal::Messages),
            (r"KeePass\mia.kdbx", Personal::Passwords),
            (r"Electrum\wallets\default_wallet", Personal::Wallet),
            (r"Bitcoin\wallet.dat", Personal::Wallet),
        ] {
            let full = format!(r"{ROAMING}\{file}");
            let top = format!(r"{ROAMING}\{}", file.split('\\').next().unwrap());
            assert_eq!(inspect(&plat(&[(&full, 10)]), &top), Some(want), "{file}");
        }
    }

    #[test]
    fn ajustes_y_registros_no_son_personales() {
        let p = plat(&[
            (&format!(r"{ROAMING}\App\config.json"), 200),
            (&format!(r"{ROAMING}\App\Cache\data_1"), 9000),
            (&format!(r"{ROAMING}\Juego\Saved\Logs\juego.log"), 9000),
            (&format!(r"{ROAMING}\Vacio\Saves\hueco.sav"), 0),
            (&format!(r"{ROAMING}\Musica\Browser\Default\Login Data"), 40_960),
            (&format!(r"{ROAMING}\Chat\db.sqlite"), 40_960),
            (&format!(r"{ROAMING}\Editor\node_modules\save\index.js"), 900),
        ]);
        for d in ["App", "Juego", "Vacio", "Musica", "Chat", "Editor"] {
            assert_eq!(inspect(&p, &format!(r"{ROAMING}\{d}")), None, "{d}");
        }
    }

    #[test]
    fn carpetas_del_usuario() {
        let p = plat(&[
            (r"C:\Users\Ana\Documents\Editor\proyecto.txt", 10),
            (r"C:\Users\Ana\Documents\My Games\RPG\a.ess", 10),
            (r"C:\Users\Ana\Saved Games\Carreras\x.bin", 10),
            (r"C:\Users\Ana\Desktop\Editor.lnk", 10),
        ]);
        assert_eq!(inspect(&p, r"C:\Users\Ana\Documents\Editor"), Some(Personal::Documents));
        assert_eq!(inspect(&p, r"C:\Users\Ana\Documents\My Games\RPG"), Some(Personal::SavedGames));
        assert_eq!(inspect(&p, r"C:\Users\Ana\Saved Games\Carreras"), Some(Personal::SavedGames));
        assert_eq!(inspect(&p, r"C:\Users\Ana\Desktop\Editor.lnk"), None);
        assert_eq!(inspect(&p, r"C:\Users\Ana\AppData\Roaming\Nada"), None);
    }

    #[test]
    fn gana_lo_mas_dificil_de_recuperar() {
        let p = plat(&[(&format!(r"{ROAMING}\Mixto\saves\a.sav"), 5), (&format!(r"{ROAMING}\Mixto\wallet.dat"), 5)]);
        assert_eq!(inspect(&p, &format!(r"{ROAMING}\Mixto")), Some(Personal::Wallet));
    }
}
