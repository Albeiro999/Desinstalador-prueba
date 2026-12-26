//! Reconoce lo que es del usuario y no del programa.
//!
//! Un programa se vuelve a instalar; doscientas horas de partidas, no. Lo que se reconoce
//! aquí nunca se marca solo, la interfaz dice qué es y la cuarentena no lo vacía por su
//! cuenta. Ante la duda se dice que sí: el coste es una casilla sin marcar.

use std::collections::VecDeque;

use crate::model::Personal;
use crate::platform::{FsEntry, Platform};
use crate::winpath;

/// Hasta dónde se mira dentro de una carpeta.
const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 6_000;

/// Sitios que lo dicen todo: lo que hay dentro es del usuario.
const PLACES: &[(&str, Personal)] = &[
    (r"\atomic\local storage\", Personal::Wallet),
    // Claves de GnuPG y de WireGuard.
    (r"\private-keys-v1.d\", Personal::Passwords),
    (r"\wireguard\data\configurations\", Personal::Passwords),
    // Conversaciones guardadas en archivos.
    (r"\.purple\logs\", Personal::Messages),
    (r"\hexchat\logs\", Personal::Messages),
    (r"\mirc\logs\", Personal::Messages),
    (r"\sdmc\nintendo 3ds\", Personal::SavedGames),
    // Copias del iPhone, webs de un servidor propio y lo que un editor no llegó a guardar.
    (r"\mobilesync\backup\", Personal::Documents),
    (r"\htdocs\", Personal::Documents),
    (r"\wamp\www\", Personal::Documents),
    (r"\wamp64\www\", Personal::Documents),
    (r"\laragon\www\", Personal::Documents),
    (r"\notepad++\backup\", Personal::Documents),
    (r"\scratches\", Personal::Documents),
];

/// Carpetas que guardan partidas. «Saved» a secas no vale: Unreal guarda ahí registros.
const SAVE_DIRS: &[&str] = &[
    "save", "saves", "savegame", "savegames", "saved games", "save games", "savedata", "save data", "savedgames", "save_games", "saved_games", "save_data", "savefiles",
    "save files", "gamesaves", "game saves", "savestates", "sstates", "memcards", "minecraftworlds", "worlds_local", "characters_local",
];
const SAVE_EXTENSIONS: &[&str] = &["sav", "save", "savegame", "ess", "fos", "rpgsave", "rmmzsave", "sl2", "es3", "srm", "lsv", "jkr", "fch"];
/// Lo dice el nombre: `savegame.dat`, `LCSaveFile1`.
const SAVE_NAMES: &[&str] = &["savegame", "savefile", "savedata", "saveslot", "gamesave", "playersave", "quicksave"];
/// Una carpeta «save» con código dentro es una biblioteca, no partidas.
const CODE_EXTENSIONS: &[&str] = &["js", "mjs", "cjs", "ts", "tsx", "jsx", "map", "css", "html", "md", "py", "rb", "go", "rs", "c", "h", "cpp", "dll", "exe", "svg", "ico", "woff", "woff2"];
/// Piezas de un programa: el dibujo del botón de guardar se llama `save.png`.
const ASSET_EXTENSIONS: &[&str] = &["png", "gif", "jpg", "jpeg", "bmp", "webp", "cur", "wav", "mp3", "ogg", "ttf", "otf", "resx", "lng", "qm", "mo", "po", "xaml", "theme", "scss", "less", "lnk", "url", "log"];

/// Unity escribe este registro en la carpeta donde el juego guarda lo que llevas jugado.
const UNITY_LOGS: &[&str] = &["player.log", "output_log.txt"];
/// Lo que un juego deja en tus carpetas y no son partidas: carpetas, extensiones y nombres.
const GAME_NOISE_DIRS: &[&str] = &[
    "unity", "analytics", "archivedevents", "crashes", "crash", "crashreportclient", "config", "shadercache", "shader_cache", "vulkan", "ebwebview", "cef", "com.unity.addressables", "temp", "tmp",
    "network", "blob_storage", "session storage", "dictionaries", "dawncache", "screenshots", "persistentdownloaddir",
];
const GAME_NOISE_EXTENSIONS: &[&str] = &[
    "ini", "cfg", "config", "conf", "toml", "yaml", "yml", "vdf", "dmp", "mdmp", "wer", "tmp", "lock", "pma", "upipelinecache", "ushaderprecache", "ushadercache", "cache", "pdb", "bundle", "manifest", "mp4", "webm",
    "pem", "crt",
];
const GAME_NOISE_NAMES: &[&str] = &[
    "setting", "config", "option", "prefer", "prefs", "graphic", "audio", "video", "sound", "input", "control", "keybind", "keymap", "binding", "hotkey", "lang", "locali", "version", "analytic", "telemetry",
    "crash", "cache", "boot", "resolution", "display", "window", "unity", "eula", "cookie", "readme", "licen", "changelog", "credits",
];

/// Aquí dentro nunca hay nada del usuario.
const SKIP_DIRS: &[&str] = &["node_modules", "cache", "cache2", "code cache", "gpucache", "logs", "crashpad"];
/// Lo que un programa vuelve a hacer o a descargar solo. «Logs» no: algunos guardan ahí las conversaciones.
const CACHE_DIRS: &[&str] = &[
    "cache", "cache2", "caches", "code cache", "gpucache", "shadercache", "grshadercache", "graphitedawncache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "crashpad", "crashdumps", "persistentdownloaddir",
];

/// Lo que un editor apartó por si se cerraba sin guardar.
const RECOVERY_DIRS: &[&str] = &["autorecover", "autosave", "autosaves", "unsavedfiles"];
const WORK_EXTENSIONS: &[&str] = &["doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "wps", "psd", "psb", "xcf", "kra", "sql"];
/// Notas, vídeos a medio montar, bases de datos, máquinas virtuales, tarjetas de estudio, catálogos de fotos.
const DOCUMENT_FILES: &[&str] = &["plum.sqlite", "zotero.sqlite", "draft_content.json", "draft_info.json", "ext4.vhdx", "docker_data.vhdx", "ibdata1", "pg_version", "wiredtiger.wt", "dump.rdb"];
const DOCUMENT_EXTENSIONS: &[&str] = &["anki2", "anki21", "vbox", "vmx", "mdf", "lrcat", "aup3", "aup3unsaved", "exb", "sublime_session"];
/// Las que trae SQL Server, tenga o no algo dentro.
const OWN_DATABASES: &[&str] = &["master", "model", "msdb", "tempdb", "mssqlsystem"];

const MAIL_FILES: &[&str] = &["global-messages-db.sqlite", "abook.sqlite", "mail_data.dat"];
const MAIL_EXTENSIONS: &[&str] = &["pst", "mbox", "msf", "eml", "tbb"];
/// Contraseñas de servidores (FileZilla, mRemoteNG), claves y códigos de verificación.
const PASSWORD_FILES: &[&str] = &["sitemanager.xml", "confcons.xml", "winauth.xml", "secring.gpg"];
const PASSWORD_EXTENSIONS: &[&str] = &["kdbx", "kdb", "opvault", "mafile"];
const WALLET_FILES: &[&str] = &["wallet.dat", "seed.seco", "passphrase.json", "default_wallet"];

/// Lo que hay del usuario en `path` (archivo o carpeta), si hay algo.
pub fn inspect(p: &Platform, path: &str) -> Option<Personal> {
    look(p, path, false)
}

/// Como [`inspect`], para lo que un juego dejó en las carpetas del usuario: si no son ajustes ni
/// registros, es lo que lleva jugado, se llame como se llame.
pub fn inspect_game(p: &Platform, path: &str) -> Option<Personal> {
    look(p, path, true)
}

fn look(p: &Platform, path: &str, game: bool) -> Option<Personal> {
    let n = winpath::norm(path);
    let d = &p.dirs;
    let saved_games = if d.user_profile.is_empty() { String::new() } else { winpath::join(&d.user_profile, "Saved Games") };
    if !saved_games.is_empty() && winpath::is_within(path, &saved_games) {
        return Some(Personal::SavedGames);
    }
    let mut found = scan(p, path, game);
    let folders = [&d.documents, &d.pictures, &d.music, &d.videos, &d.desktop, &d.downloads];
    // Un acceso directo del escritorio es del programa, no un documento.
    let shortcut = matches!(winpath::extension(&n).as_deref(), Some("lnk" | "url"));
    if found.is_none() && !shortcut && folders.iter().any(|r| !r.is_empty() && winpath::within_norm(&n, &winpath::norm(r))) {
        found = Some(Personal::Documents);
    }
    found
}

/// Mira los nombres de dentro. Gana lo más difícil de recuperar (el orden de [`Personal`]).
fn scan(p: &Platform, path: &str, game: bool) -> Option<Personal> {
    let root = p.fs.stat(path)?;
    if root.is_link {
        return None;
    }
    if !root.is_dir {
        return Spot::new(p, &winpath::parent(path).unwrap_or_default(), &[], game).file(&root);
    }
    let mut best: Option<Personal> = None;
    let mut seen = 0usize;
    let mut queue = VecDeque::from([(root.path, 0usize, game)]);
    while let Some((dir, depth, game)) = queue.pop_front() {
        let list = p.fs.list_dir(&dir);
        let spot = Spot::new(p, &dir, &list, game);
        for e in list {
            seen += 1;
            if seen > MAX_ENTRIES {
                return best;
            }
            if e.is_link {
                continue;
            }
            if e.is_dir {
                let name = e.name.to_lowercase();
                let noise = SKIP_DIRS.contains(&name.as_str()) || (spot.game && (GAME_NOISE_DIRS.contains(&name.as_str()) || name.starts_with("webcache")));
                let sure = spot.known.is_some() || spot.leads(&name);
                if sure && depth < 2 * MAX_DEPTH || !noise && depth < MAX_DEPTH {
                    queue.push_back((e.path, depth + 1, spot.game));
                }
                continue;
            }
            best = best.max(spot.file(&e));
        }
    }
    best
}

/// Las cachés de una carpeta con cosas del usuario: lo suyo se queda, pero esto se vuelve a hacer
/// solo y pueden ser gigas.
pub(crate) fn caches(p: &Platform, root: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = 0usize;
    let mut queue = VecDeque::from([(root.to_string(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let list = p.fs.list_dir(&dir);
        seen += list.len();
        if seen > MAX_ENTRIES {
            break;
        }
        let spot = Spot::new(p, &dir, &list, false);
        // Junto a lo suyo no se toca nada: puede ser parte de ello. Menos en un navegador, que lo guarda todo junto.
        if list.iter().any(|e| !e.is_dir && !e.is_link && spot.file(e).is_some_and(|k| k != Personal::BrowserProfile)) {
            continue;
        }
        for e in list.into_iter().filter(|e| e.is_dir && !e.is_link) {
            let name = e.name.to_lowercase();
            if SAVE_DIRS.contains(&name.as_str()) || spot.leads(&name) {
                continue;
            }
            // Minecraft se descarga estas dos otra vez.
            let cache = CACHE_DIRS.contains(&name.as_str()) || (spot.place.ends_with(r"\.minecraft\") && matches!(name.as_str(), "assets" | "libraries"));
            if !cache {
                if depth < MAX_DEPTH {
                    queue.push_back((e.path, depth + 1));
                }
            } else if scan(p, &e.path, false).is_none() {
                out.push(e.path);
            }
        }
    }
    out
}

fn known(place: &str) -> Option<Personal> {
    PLACES.iter().find(|(at, _)| place.contains(at)).map(|(_, kind)| *kind)
}

/// Lo que dice una carpeta de los archivos que tiene.
struct Spot {
    /// En minúsculas, acabada en barra y sin la carpeta de la cuenta: hay quien se llama «Save».
    place: String,
    known: Option<Personal>,
    saves: bool,
    /// Es de lo que un juego deja en las carpetas del usuario.
    game: bool,
}

impl Spot {
    fn new(p: &Platform, dir: &str, list: &[FsEntry], game: bool) -> Self {
        let norm = winpath::norm(dir);
        let home = winpath::norm(&p.dirs.user_profile);
        let below = if home.is_empty() { None } else { norm.strip_prefix(&home).filter(|r| r.is_empty() || r.starts_with('\\')) };
        let place = format!(r"{}\", below.unwrap_or(&norm));
        let unity = || place.contains(r"\appdata\locallow\") && list.iter().any(|e| !e.is_dir && UNITY_LOGS.iter().any(|l| e.name.eq_ignore_ascii_case(l)));
        let game = (game || unity()) && !place.contains(r"\temp\");
        // `saves\Mundo\region\r.0.0.mca`: las partidas suelen tener sus propias carpetas dentro.
        let saves = place.split('\\').rev().take(MAX_DEPTH + 1).any(|d| SAVE_DIRS.contains(&d));
        Self { known: known(&place), saves, game, place }
    }

    /// ¿La carpeta `name`, de aquí dentro, es uno de los sitios que lo dicen todo?
    fn leads(&self, name: &str) -> bool {
        known(&format!(r"{}{name}\", self.place)).is_some()
    }

    /// Qué delata un archivo de esta carpeta.
    fn file(&self, e: &FsEntry) -> Option<Personal> {
        if e.size == 0 {
            return None;
        }
        if self.known.is_some() {
            return self.known;
        }
        let name = e.name.to_lowercase();
        let name = name.as_str();
        let ext = winpath::extension(name).unwrap_or_default();
        let ext = ext.as_str();
        let place = self.place.as_str();
        let parent = place.trim_end_matches('\\').rsplit('\\').next().unwrap_or("");
        if WALLET_FILES.contains(&name) || ext == "wallet" || parent == "wallets" || (parent == "keystore" && name.starts_with("utc--")) {
            return Some(Personal::Wallet);
        }
        if PASSWORD_FILES.contains(&name) || PASSWORD_EXTENSIONS.contains(&ext) {
            return Some(Personal::Passwords);
        }
        let chat = name == "db.sqlite" && [r"\signal\sql\", r"\session\sql\"].iter().any(|d| place.ends_with(d));
        if chat || name == "viber.db" || (name == "main.db" && place.contains(r"\skype\")) {
            return Some(Personal::Messages);
        }
        if MAIL_FILES.contains(&name) || MAIL_EXTENSIONS.contains(&ext) || (name == "store.db" && place.contains(r"\mailbird\")) {
            return Some(Personal::Mail);
        }
        // Las apps hechas con Chromium también tienen un «Login Data» vacío: solo cuenta el de un
        // navegador de verdad, que vive en «User Data» (u «Opera Stable»).
        let browser = place.contains(r"\user data\") || place.contains(r"\opera software\");
        if matches!(name, "places.sqlite" | "logins.json" | "key4.db") || (browser && matches!(name, "login data" | "bookmarks")) {
            return Some(Personal::BrowserProfile);
        }
        let code = CODE_EXTENSIONS.contains(&ext);
        let piece = code || ASSET_EXTENSIONS.contains(&ext);
        // Steam guarda aquí las de sus juegos: `userdata\7656\730\remote`.
        let saves = (self.saves && !code) || (place.contains(r"\steam\userdata\") && place.contains(r"\remote\"));
        let played = self.game && !piece && !GAME_NOISE_EXTENSIONS.contains(&ext) && !GAME_NOISE_NAMES.iter().any(|w| name.contains(w));
        if saves || played || SAVE_EXTENSIONS.contains(&ext) || (!piece && named_save(name)) {
            return Some(Personal::SavedGames);
        }
        let copy = (matches!(parent, "backup" | "backups") && WORK_EXTENSIONS.contains(&ext)) || (place.contains(r"\backups\") && matches!(parent, "untitled" | "file"));
        let base = DOCUMENT_EXTENSIONS.contains(&ext) && !(ext == "mdf" && OWN_DATABASES.iter().any(|w| name.starts_with(w)));
        let project = (name == "database.sqlite" && place.contains("joplin"))
            || (name == "document.db" && place.contains("trilium"))
            || (name == "project.db" && place.contains(r"\davinci resolve\"))
            || (name == "metadata.db" && parent.starts_with("calibre"));
        if copy || base || project || DOCUMENT_FILES.contains(&name) || (!piece && RECOVERY_DIRS.contains(&parent)) {
            return Some(Personal::Documents);
        }
        None
    }
}

/// `savegame.dat`, `mf_save2.hg`, `Save01.lsd`.
fn named_save(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let words: Vec<&str> = stem.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let joined = words.concat();
    matches!(words.last(), Some(&("save" | "saves"))) || SAVE_NAMES.iter().any(|w| joined.ends_with(w))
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
            (r"atomic\Local Storage\leveldb\000005.ldb", Personal::Wallet),
            (r"FileZilla\sitemanager.xml", Personal::Passwords),
            (r"eM Client\a\b\mail_data.dat", Personal::Mail),
            (r"Skype\ana\main.db", Personal::Messages),
            // Partidas que se reconocen por el nombre, la extensión o una carpeta de más arriba.
            (r"OldGame\savegame.dat", Personal::SavedGames),
            (r"Balatro\1\save.jkr", Personal::SavedGames),
            (r"HelloGames\NMS\st_7656\mf_save2.hg", Personal::SavedGames),
            (r"EldenRing\7656\ER0000.sl2", Personal::SavedGames),
            (r"RPG\Save01.lsd", Personal::SavedGames),
            (r"Indie\SaveFile.es3", Personal::SavedGames),
            (r"The Creative Assembly\Warhammer3\save_games\campaign\Karl.4711", Personal::SavedGames),
            (r"Larian Studios\Baldur's Gate 3\PlayerProfiles\Public\Savegames\Story\Ana__1\thumb.webp", Personal::SavedGames),
            (r"yuzu\nand\user\save\0000\ana\0100\slot", Personal::SavedGames),
            (r"PCSX2\memcards\Mcd001.ps2", Personal::SavedGames),
            (r"Citra\sdmc\Nintendo 3DS\0\0\title\0004\data\0001\main", Personal::SavedGames),
            // Claves y conversaciones que solo están aquí.
            (r"gnupg\private-keys-v1.d\A1B2.key", Personal::Passwords),
            (r"WinAuth\winauth.xml", Personal::Passwords),
            (r"SDA\maFiles\7656.maFile", Personal::Passwords),
            (r"Session\sql\db.sqlite", Personal::Messages),
            (r"HexChat\logs\libera\#rust.log", Personal::Messages),
            // Lo que no se vuelve a descargar.
            (r"CapCut\User Data\Projects\com.lveditor.draft\0101\draft_content.json", Personal::Documents),
            (r"Blackmagic Design\DaVinci Resolve\Support\Resolve Project Library\Boda\Project.db", Personal::Documents),
            (r"Code\Backups\1a2b\untitled\-7f9c", Personal::Documents),
            (r"JetBrains\PyCharm2026.1\scratches\scratch_1.py", Personal::Documents),
            (r"kingsoft\office6\backup\informe.docx", Personal::Documents),
            (r"Ubuntu\LocalState\ext4.vhdx", Personal::Documents),
            (r"Microsoft SQL Server\DATA\Ventas.mdf", Personal::Documents),
            (r"laragon\www\tienda\index.html", Personal::Documents),
            (r"Notepad++\backup\new 1@2026-12-01_101010", Personal::Documents),
            (r"Adobe\Adobe Photoshop 2026\AutoRecover\_cartel.psb", Personal::Documents),
            (r"Apple Computer\MobileSync\Backup\0000-udid\Manifest.db", Personal::Documents),
            (r"Anki2\Ana\collection.anki2", Personal::Documents),
            (r"VirtualBox VMs\Linux\Linux.vbox", Personal::Documents),
            (r"MySQL\Data\ibdata1", Personal::Documents),
            (r"xampp\htdocs\mi-web\index.php", Personal::Documents),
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
            (&format!(r"{ROAMING}\Dibujo\iconos\save.png"), 900),
            (&format!(r"{ROAMING}\Dibujo\idiomas\SaveFileDialog.txt"), 900),
            (&format!(r"{ROAMING}\Dibujo\autosave\hueco.asd"), 0),
            (&format!(r"{ROAMING}\Base\DATA\master.mdf"), 900),
            (&format!(r"{ROAMING}\Base\backup\ajustes.json"), 900),
            (&format!(r"{ROAMING}\CapCut\User Data\Projects\com.lveditor.draft\root_meta_info.json"), 900),
        ]);
        for d in ["App", "Juego", "Vacio", "Musica", "Chat", "Editor", "Dibujo", "Base", "CapCut"] {
            assert_eq!(inspect(&p, &format!(r"{ROAMING}\{d}")), None, "{d}");
        }
    }

    /// Muchos juegos guardan con nombres que no dicen nada (`user1.dat`, `file0`).
    #[test]
    fn lo_que_guarda_un_juego_son_partidas() {
        let low = r"C:\Users\Ana\AppData\LocalLow";
        let p = plat(&[
            // Unity deja su registro al lado: basta con eso.
            (&format!(r"{low}\Team Cherry\Hollow Knight\Player.log"), 500),
            (&format!(r"{low}\Team Cherry\Hollow Knight\user1.dat"), 500),
            (&format!(r"{low}\IronGate\Valheim\Player.log"), 500),
            (&format!(r"{low}\IronGate\Valheim\worlds_local\Casa.db"), 500),
            // Abierto y cerrado sin jugar.
            (&format!(r"{low}\Nada\Probado\Player.log"), 500),
            (&format!(r"{low}\Nada\Probado\Player-prev.log"), 500),
            (&format!(r"{low}\Nada\Probado\settings.json"), 500),
            (&format!(r"{low}\Nada\Probado\Unity\a1b2\Analytics\values"), 500),
            // Sin nada que lo diga: solo se sabe si es de un juego.
            (&format!(r"{ROAMING}\UNDERTALE\file0"), 500),
            (&format!(r"{ROAMING}\UNDERTALE\undertale.ini"), 500),
            (&format!(r"{ROAMING}\Carreras\Saved\Config\Windows\Engine.dat"), 500),
            (&format!(r"{ROAMING}\Carreras\Saved\D3D12.upipelinecache"), 500),
            (&format!(r"{ROAMING}\Carreras\steam_autocloud.vdf"), 500),
            (&format!(r"{ROAMING}\Carreras\GraphicsOptions.bin"), 500),
            (&format!(r"{ROAMING}\Carreras\README.txt"), 500),
            // Un reproductor también puede tener un `player.log`.
            (&format!(r"{ROAMING}\Reproductor\player.log"), 500),
            (&format!(r"{ROAMING}\Reproductor\lista.dat"), 500),
        ]);
        let saved = Some(Personal::SavedGames);
        assert_eq!(inspect(&p, &format!(r"{low}\Team Cherry")), saved);
        assert_eq!(inspect(&p, &format!(r"{low}\IronGate\Valheim")), saved);
        assert_eq!(inspect(&p, &format!(r"{low}\Nada")), None);
        assert_eq!(inspect_game(&p, &format!(r"{low}\Nada")), None);
        assert_eq!((inspect(&p, &format!(r"{ROAMING}\UNDERTALE")), inspect_game(&p, &format!(r"{ROAMING}\UNDERTALE"))), (None, saved));
        assert_eq!(inspect_game(&p, &format!(r"{ROAMING}\UNDERTALE\file0")), saved);
        assert_eq!(inspect_game(&p, &format!(r"{ROAMING}\Carreras")), None, "solo ajustes, registros y cachés");
        assert_eq!(inspect(&p, &format!(r"{ROAMING}\Reproductor")), None);
    }

    /// El nombre de la cuenta no dice nada de lo que hay dentro.
    #[test]
    fn una_cuenta_que_se_llama_como_una_carpeta() {
        let mut p = plat(&[(r"C:\Users\Save\AppData\Roaming\App\datos.bin", 500), (r"C:\Users\Save\AppData\Roaming\App\saves\1.bin", 500), (r"C:\Users\Save\AppData\Local\Otra\datos.bin", 500)]);
        p.dirs = KnownDirs::standard("Save");
        assert_eq!(inspect(&p, r"C:\Users\Save\AppData\Local\Otra"), None);
        assert_eq!(inspect(&p, r"C:\Users\Save\AppData\Roaming\App"), Some(Personal::SavedGames));
    }

    #[test]
    fn que_es_cache_y_que_no() {
        let local = r"C:\Users\Ana\AppData\Local";
        let p = plat(&[
            (&format!(r"{local}\CapCut\User Data\Cache\a.mp4"), 500),
            (&format!(r"{local}\CapCut\User Data\Projects\com.lveditor.draft\0101\draft_content.json"), 500),
            (&format!(r"{local}\CapCut\User Data\Projects\com.lveditor.draft\0101\cache\toma.mp4"), 500),
            (&format!(r"{local}\Navegador\User Data\Default\Bookmarks"), 500),
            (&format!(r"{local}\Navegador\User Data\Default\Cache\Cache_Data\f_1"), 500),
            (&format!(r"{local}\Navegador\User Data\Default\Service Worker\CacheStorage\x"), 500),
            (&format!(r"{local}\Raro\cache\mia.kdbx"), 500),
            (&format!(r"{local}\Raro\saves\cache\1"), 500),
            (&format!(r"{ROAMING}\.minecraft\assets\objects\aa\aa11"), 500),
            (&format!(r"{ROAMING}\.minecraft\libraries\x.jar"), 500),
            (&format!(r"{ROAMING}\.minecraft\saves\Mundo\level.dat"), 500),
        ]);
        assert_eq!(caches(&p, &format!(r"{local}\CapCut")), [format!(r"{local}\CapCut\User Data\Cache")]);
        assert_eq!(caches(&p, &format!(r"{local}\Navegador")), [format!(r"{local}\Navegador\User Data\Default\Cache")]);
        assert!(caches(&p, &format!(r"{local}\Raro")).is_empty());
        assert_eq!(caches(&p, &format!(r"{ROAMING}\.minecraft")), [format!(r"{ROAMING}\.minecraft\assets"), format!(r"{ROAMING}\.minecraft\libraries")]);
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
