//! Reconoce lo que es del usuario y no del programa.
//!
//! Un programa se vuelve a instalar; doscientas horas de partidas, no. Lo que se reconoce
//! aquí nunca se marca solo, la interfaz dice qué es y la cuarentena no lo vacía por su
//! cuenta. Ante la duda se dice que sí: el coste es una casilla sin marcar.

use std::collections::{HashSet, VecDeque};
use std::sync::LazyLock;

use crate::model::{Hive, Personal};
use crate::platform::{FsEntry, Platform, RegValue};
use crate::winpath;

/// Hasta dónde se mira dentro de una carpeta.
const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 6_000;
/// Archivos de una carpeta que se llegan a apuntar.
const MAX_FILES: usize = 100_000;

/// Dónde guarda cada programa lo que no se recupera, en minúsculas:
///
/// - `carpeta\`: todo lo que tenga dentro.
/// - `carpeta\archivo`: ese archivo, justo ahí. Sin carpeta, en cualquier sitio.
/// - `...` en medio: con las carpetas que haya. `*` en el nombre del archivo: lo que sea.
const YOURS: &[(Personal, &str)] = &[
    (Personal::Wallet, r"
        atomic\local storage\
        guarda\local storage\
        com.liberty.jaxx\indexeddb\
        .chia_keys\
        zecwallet-light-wallet.dat
    "),
    (Personal::Passwords, r"
        private-keys-v1.d\
        wireguard\data\configurations\
        .ssh\
        .purple\accounts.xml
        trillian\...\accounts.dat
        tox\*.tox
        roboform\profiles\...\*.rfp
    "),
    // Conversaciones, también con una inteligencia artificial en el propio equipo.
    (Personal::Messages, r"
        .purple\logs\
        hexchat\logs\
        mirc\logs\
        signal\sql\db.sqlite
        session\sql\db.sqlite
        viber.db
        skype\...\main.db
        element\indexeddb\
        wire\...\indexeddb\
        kakaotalk\users\...\chatlogs_*.edb
        line\data\db\*.edb
        zalopc\...\zalo_messages.db
        miranda ng\...\*.dat
        simplex_v1_chat.db
        deltachat\accounts\...\dc.db
        gajim\logs.db
        ts3client\chats\
        ollama\db.sqlite
        .lmstudio\conversations\
        jan\data\threads\
        nomic.ai\...\*.chat
        anythingllm-desktop\storage\anythingllm.db
        cherrystudio\indexeddb\
        xyz.chatboxapp.app\config.json
        xyz.chatboxapp.app\indexeddb\
        open-webui\...\webui.db
    "),
    (Personal::Mail, r"
        mailbird\...\store.db
        account.rec0
    "),
    (Personal::SavedGames, r"
        sdmc\nintendo 3ds\
        osu!\scores.db
        osu!\collection.db
        osu!\replays\
        osu\client.realm
        ccgamemanager.dat
        cclocallevels.dat
        citizenfx\kvs\
        retroarch\states\
        retroarch-win64\states\
        dolphin emulator\gc\...\*.gci
        dolphin emulator\gc\memorycard*.raw
        dolphin emulator\wii\title\00010000\
        dolphin emulator\wii\title\00010004\
        dolphin emulator\statesaves\
        desmume\battery\
        saveram\
        vmu_save_*.bin
        xbox_hdd.qcow2
    "),
    // Copias del iPhone, webs de un servidor propio, notas y lo que no se llegó a guardar.
    (Personal::Documents, r"
        mobilesync\backup\
        htdocs\
        wamp\www\
        wamp64\www\
        laragon\www\
        local sites\
        notepad++\backup\
        scratches\
        consoles\db\
        dbeaverdata\...\scripts\...\*.sql
        heidisql\backups\
        mysql\workbench\sql_workspaces\
        rstudio\sources\...\*-contents
        influxd.bolt
        multipass\...\*.vhdx
        davinci resolve\...\project.db
        joplin-desktop\...\database.sqlite
        trilium-data\document.db
        stickies\stickies.db
        stickies\stickies.ini
        notezilla\notes*.db
        standard notes\indexeddb\
        localstate\tabstate\
        typora\draftsrecover\
        xmind\...\file-cache\
        affine\workspaces\
        logseq\graphs\
        heynote\notes\
        heynote\buffer.txt
        .rednotebook\data\
        boostnote\...\*.cson
        .rainlendar2\*.ics
        everdo\db
        mnemosyne\*.db
        grampsdb\
        alldata.gdb
    "),
    // Filezilla, mRemoteNG, WinSCP...: servidores apuntados uno a uno, casi siempre con su contraseña.
    (Personal::Servers, r"
        sitemanager.xml
        confcons.xml
        winscp.ini
        openvpn\config\...\*.ovpn
        openvpn\config-auto\...\*.ovpn
        openvpn connect\profiles\*.ovpn
        mobaxterm\mobaxterm.ini
        termius\indexeddb\
        tabby\config.yaml
        vandyke\config\sessions\...\*.ini
        cyberduck\bookmarks\*.duck
        remotedesktopmanager\connections.db
        solar-putty\data.dat
        realvnc\...\*.vnc
        smartftp\...\favorites\...\*.xml
        electerm.bookmarks.nedb
        .wind\...\user.sessions
        flashfxp\...\sites.dat
        ws_ftp\sites\
        ts3client\settings.db
        teamspeak\...\settings.db
        mysql\workbench\connections.xml
        .dbeaver\credentials-config.json
        .dbeaver\data-sources.json
        pgadmin\pgadmin4.db
        mongodb compass\connections\
        sql developer\...\connections.json
        beekeeper-studio\app.db
        sqlyog\sqlyog.ini
        .3t\...\robo3t.json
        redisinsight.db
        com.tinyapp.tableplus\data\connections.plist
        .minecraft\servers.dat
    "),
    // Escenas, perfiles, listas, pinceles, plantillas, planos: horas de trabajo que nadie repite. Las
    // de `roaming\` también vienen de fábrica en la carpeta del programa, y esas no son de nadie.
    (Personal::Creations, r"
        obs-studio\basic\scenes\*.json
        slobs-client\scenecollections\*.json
        streamdeck\profilesv2\
        streamdeck\profilesv3\
        user\snippets\*.json
        user\snippets\*.code-snippets
        insomnia.request.db
        .n8n\database.sqlite
        .node-red\flows*.json
        comfyui\user\...\workflows\...\*.json
        actions palette.psp
        roaming\adobe\cameraraw\settings\...\*.xmp
        captureone\...\*.costyle
        darktable\library.db
        roaming\gimp\...\brushes\*
        roaming\krita\paintoppresets\*.kpp
        celsysuserdata\...\*.todb
        .affinity\...\*.propcol
        roaming\sketchup\...\*.skp
        roaming\blender foundation\...\startup.blend
        roaming\cura\...\quality_changes\*.inst.cfg
        bambustudio\user\...\*.json
        orcaslicer\user\...\*.json
        prusaslicer\filament\*.ini
        prusaslicer\print\*.ini
        prusaslicer\printer\*.ini
        rekordbox\master.db
        virtualdj\database.xml
        roaming\reaper\reaper-kb.ini
        roaming\reaper\projecttemplates\
        roaming\reaper\tracktemplates\
        roaming\steinberg\...\*.cpr
        winamp\...\playlists.xml
        *.fpl
        *.fplite
        kodi\userdata\database\myvideos*.db
        com.plexapp.plugins.library.db
        jellyfin\...\jellyfin.db
        projects\myprojects\
        playnite\library\games.db
        launchbox\data\platforms\*.xml
        modorganizer\...\modlist.txt
        vortex\state.v2\
        beamng.drive\...\*.pc
        spaceengineers\blueprints\
        factorio\blueprint-storage*.dat
        .minecraft\schematics\
        .minecraft\screenshots\
        ditto.db
        copyq_tab_*.dat
        espanso\match\
        *.pexdb
        combolist.json
        manictime\manictime*.db
        activitywatch\...\*.db
        superproductivity\backups\
        superproductivity\indexeddb\
    "),
];

struct Rule {
    kind: Personal,
    /// Trozos de la ruta, en orden, con sus barras.
    path: Vec<String>,
    /// `None`: todo lo de dentro.
    file: Option<&'static str>,
    /// El archivo puede estar más adentro.
    deep: bool,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rows = |list: &'static str| list.lines().map(str::trim).filter(|l| !l.is_empty());
    YOURS.iter().flat_map(|(kind, list)| rows(list).map(|row| Rule::new(*kind, row))).collect()
});

/// Las carpetas que llevan a alguno de esos sitios se miran primero: hay programas con miles de archivos.
static WAY: LazyLock<HashSet<&'static str>> = LazyLock::new(|| YOURS.iter().flat_map(|(_, list)| list.lines()).flat_map(|l| l.trim().rsplit_once('\\').map_or("", |(d, _)| d).split('\\')).collect());

impl Rule {
    fn new(kind: Personal, row: &'static str) -> Self {
        let (dir, file) = row.rsplit_once('\\').unwrap_or(("", row));
        let (dir, deep) = dir.strip_suffix(r"\...").map_or((dir, false), |d| (d, true));
        let path = dir.split(r"\...\").filter(|part| !part.is_empty()).map(|part| format!(r"\{part}\")).collect();
        Self { kind, path, file: (!file.is_empty()).then_some(file), deep: deep || file.is_empty() }
    }

    /// ¿Vale para lo que hay en la carpeta `place`?
    fn at(&self, place: &str) -> bool {
        let mut rest = place;
        for (i, part) in self.path.iter().enumerate() {
            if !self.deep && i + 1 == self.path.len() {
                return rest.ends_with(part.as_str());
            }
            let Some(at) = rest.find(part.as_str()) else { return false };
            // La barra del final es también la primera del trozo siguiente.
            rest = &rest[at + part.len() - 1..];
        }
        true
    }

    fn names(&self, file: &str) -> bool {
        self.file.is_some_and(|f| match f.split_once('*') {
            Some((start, end)) => file.len() >= start.len() + end.len() && file.starts_with(start) && file.ends_with(end),
            None => file == f,
        })
    }
}

/// Lo mismo en el registro: servidores apuntados a mano y claves. En minúsculas y sin la rama.
const YOUR_KEYS: &[(&str, Personal)] = &[
    (r"\martin prikryl\winscp 2\sessions\", Personal::Servers),
    (r"\simontatham\putty\sessions\", Personal::Servers),
    (r"\9bis.com\kitty\sessions\", Personal::Servers),
    (r"\heidisql\servers\", Personal::Servers),
    (r"\premiumsoft\navicat\servers\", Personal::Servers),
    (r"\premiumsoft\navicatpg\servers\", Personal::Servers),
    (r"\premiumsoft\navicatmssql\servers\", Personal::Servers),
    (r"\premiumsoft\navicatora\servers\", Personal::Servers),
    (r"\premiumsoft\navicatmariadb\servers\", Personal::Servers),
    (r"\premiumsoft\navicatsqlite\servers\", Personal::Servers),
    (r"\premiumsoft\navicatmongodb\servers\", Personal::Servers),
    (r"\ftpware\coreftp\sites\", Personal::Servers),
    (r"\mobatek\mobaxterm\p\", Personal::Passwords),
    (r"\bitvise\keypairs\", Personal::Passwords),
];
/// Los juegos pequeños de Unity guardan en el registro lo que llevas jugado: `SaveGame0_h1867918426`.
const PROGRESS_WORDS: &[&str] = &["save", "progress", "level", "score", "unlock", "coin", "money", "stage", "chapter", "checkpoint", "wins", "achiev", "complet", "mission", "quest", "record", "inventory"];
/// De calidad, de volumen o de brillo también hay «nivel».
const NOT_PROGRESS: &[&str] = &["quality", "volume", "music", "detail", "zoom", "bright", "log"];
const MAX_KEYS: usize = 400;

/// Carpetas que guardan partidas. «Saved» a secas no vale: Unreal guarda ahí registros.
const SAVE_DIRS: &[&str] = &[
    "save", "saves", "savegame", "savegames", "saved games", "save games", "savedata", "save data", "savedgames", "save_games", "saved_games", "save_data", "savefiles",
    "save files", "gamesaves", "game saves", "savestates", "sstates", "memcards", "minecraftworlds", "worlds_local", "characters_local",
];
const SAVE_EXTENSIONS: &[&str] = &["sav", "save", "savegame", "ess", "fos", "rpgsave", "rmmzsave", "sl2", "es3", "srm", "dsv", "lsv", "jkr", "fch"];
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
    "cache", "cache2", "caches", "thumbnails", "code cache", "gpucache", "shadercache", "grshadercache", "graphitedawncache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "crashpad", "crashdumps", "persistentdownloaddir",
];

/// Lo que un editor apartó por si se cerraba sin guardar.
const RECOVERY_DIRS: &[&str] = &["autorecover", "autosave", "autosaves", "unsavedfiles"];
const WORK_EXTENSIONS: &[&str] = &["doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "wps", "psd", "psb", "xcf", "kra", "sql"];
/// Notas, vídeos a medio montar, bases de datos, máquinas virtuales, tarjetas de estudio, catálogos de fotos.
const DOCUMENT_FILES: &[&str] = &["plum.sqlite", "zotero.sqlite", "draft_content.json", "draft_info.json", "ext4.vhdx", "docker_data.vhdx", "ibdata1", "pg_version", "wiredtiger.wt", "dump.rdb"];
const DOCUMENT_EXTENSIONS: &[&str] = &["anki2", "anki21", "vbox", "vmx", "mdf", "lrcat", "aup3", "aup3unsaved", "exb", "one", "epim", "sublime_session"];
/// Las que trae SQL Server, tenga o no algo dentro.
const OWN_DATABASES: &[&str] = &["master", "model", "msdb", "tempdb", "mssqlsystem"];

const MAIL_FILES: &[&str] = &["global-messages-db.sqlite", "abook.sqlite", "mail_data.dat"];
const MAIL_EXTENSIONS: &[&str] = &["pst", "mbox", "msf", "eml", "tbb"];
/// Claves y códigos de verificación.
const PASSWORD_FILES: &[&str] = &["winauth.xml", "secring.gpg"];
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

/// Lo que hay del usuario en una clave del registro.
pub fn inspect_key(p: &Platform, hive: Hive, path: &str) -> Option<Personal> {
    // Lo demás es de todo el equipo, o de Windows.
    let lower = path.to_lowercase();
    if hive != Hive::CurrentUser || !lower.starts_with(r"software\") || [r"software\classes", r"software\microsoft"].iter().any(|w| lower.starts_with(w)) {
        return None;
    }
    let mut best = None;
    let mut stack = vec![path.to_string()];
    let mut seen = 0usize;
    while let Some(key) = stack.pop() {
        seen += 1;
        if seen > MAX_KEYS {
            break;
        }
        best = best.max(of_key(&key, &p.reg.values(hive, &key)));
        stack.extend(p.reg.subkeys(hive, &key).into_iter().map(|k| format!(r"{key}\{k}")));
    }
    best
}

/// Lo que hay del usuario en los valores de una sola clave.
pub(crate) fn of_key(path: &str, values: &[RegValue]) -> Option<Personal> {
    let place = format!(r"\{}\", path.to_lowercase());
    // La de serie no la ha apuntado nadie.
    let named = !place.ends_with(r"\default%20settings\");
    let listed = YOUR_KEYS.iter().filter(|(at, _)| named && place.contains(at) && (!values.is_empty() || !place.ends_with(at))).map(|(_, kind)| *kind).max();
    let played = values.iter().any(|v| is_progress(&v.name)).then_some(Personal::SavedGames);
    listed.max(played)
}

/// `SaveGame0_h1867918426`: Unity añade a cada nombre un número suyo.
fn is_progress(value: &str) -> bool {
    let Some((word, number)) = value.rsplit_once("_h") else { return false };
    let word = word.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| word.contains(w));
    number.len() >= 5 && number.chars().all(|c| c.is_ascii_digit()) && has(PROGRESS_WORDS) && !has(NOT_PROGRESS) && !has(GAME_NOISE_NAMES)
}

fn look(p: &Platform, path: &str, game: bool) -> Option<Personal> {
    match placed(p, path) {
        Some(Personal::SavedGames) => Some(Personal::SavedGames),
        place => scan(p, path, game).or(place),
    }
}

/// Lo que dice el sitio: lo que hay en las carpetas del usuario es suyo, sea lo que sea.
fn placed(p: &Platform, path: &str) -> Option<Personal> {
    let n = winpath::norm(path);
    let d = &p.dirs;
    if !d.user_profile.is_empty() && winpath::is_within(path, &winpath::join(&d.user_profile, "Saved Games")) {
        return Some(Personal::SavedGames);
    }
    let folders = [&d.documents, &d.pictures, &d.music, &d.videos, &d.desktop, &d.downloads];
    // Un acceso directo del escritorio es del programa, no un documento.
    let shortcut = matches!(winpath::extension(&n).as_deref(), Some("lnk" | "url"));
    (!shortcut && folders.iter().any(|r| !r.is_empty() && winpath::within_norm(&n, &winpath::norm(r)))).then_some(Personal::Documents)
}

/// Los archivos de una carpeta (o uno suelto) y si cada uno es de lo del usuario. Sin las cachés ni
/// los programas que haya dentro: eso se vuelve a hacer o a instalar.
pub(crate) fn files(p: &Platform, root: &str, game: bool) -> Vec<(FsEntry, bool)> {
    let Some(e) = p.fs.stat(root).filter(|e| !e.is_link) else { return Vec::new() };
    if !e.is_dir {
        return vec![(e, true)];
    }
    let all = placed(p, root).is_some();
    let skip: HashSet<String> = caches(p, root).iter().map(|c| winpath::norm(c)).collect();
    let mut out = Vec::new();
    let mut stack = vec![(e.path, game)];
    while let Some((dir, game)) = stack.pop() {
        let list = p.fs.list_dir(&dir);
        let spot = Spot::new(p, &dir, &list, game);
        for e in list.into_iter().filter(|e| !e.is_link && !skip.contains(&winpath::norm(&e.path))) {
            if e.is_dir {
                stack.push((e.path, spot.game));
                continue;
            }
            let yours = all || spot.file(&e).is_some();
            if yours || !matches!(winpath::extension(&e.name).as_deref(), Some("exe" | "dll" | "sys" | "msi")) {
                out.push((e, yours));
            }
            if out.len() >= MAX_FILES {
                return out;
            }
        }
    }
    out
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
                    let next = (e.path, depth + 1, spot.game);
                    if WAY.contains(name.as_str()) || SAVE_DIRS.contains(&name.as_str()) { queue.push_front(next) } else { queue.push_back(next) }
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
        // Los modelos de inteligencia artificial se descargan otra vez, y son lo que de verdad ocupa.
        // Los que trajo el usuario puede que no: LM Studio los pone aparte.
        let brought = spot.place.contains(r"\imported-models\");
        out.extend(list.iter().filter(|e| !brought && !e.is_dir && !e.is_link && winpath::extension(&e.name).as_deref() == Some("gguf")).map(|e| e.path.clone()));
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

/// Lo que dice una carpeta de los archivos que tiene.
struct Spot {
    /// En minúsculas, acabada en barra y sin la carpeta de la cuenta: hay quien se llama «Save».
    place: String,
    /// Todo lo de dentro es del usuario.
    known: Option<Personal>,
    /// Las que valen para sus archivos.
    rules: Vec<&'static Rule>,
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
        let (whole, rules): (Vec<&Rule>, Vec<&Rule>) = RULES.iter().filter(|r| r.at(&place)).partition(|r| r.file.is_none());
        Self { known: whole.iter().map(|r| r.kind).max(), rules, saves, game, place }
    }

    /// ¿La carpeta `name`, de aquí dentro, es uno de los sitios que lo dicen todo?
    fn leads(&self, name: &str) -> bool {
        let place = format!(r"{}{name}\", self.place);
        RULES.iter().any(|r| r.file.is_none() && r.at(&place))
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
        if let Some(kind) = self.rules.iter().filter(|r| r.names(name)).map(|r| r.kind).max() {
            return Some(kind);
        }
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
        if MAIL_FILES.contains(&name) || MAIL_EXTENSIONS.contains(&ext) {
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
        // «Calibre Library», «Biblioteca de calibre».
        let books = name == "metadata.db" && parent.contains("calibre");
        if copy || base || books || DOCUMENT_FILES.contains(&name) || (!piece && RECOVERY_DIRS.contains(&parent)) {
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
            (r"FileZilla\sitemanager.xml", Personal::Servers),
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
            (r"JetBrains\DataGrip2026.1\consoles\db\3f2a9c1e\console.sql", Personal::Documents),
            (r"DBeaverData\workspace6\General\Scripts\Script-1.sql", Personal::Documents),
            (r"stickies\stickies.db", Personal::Documents),
            (r"Biblioteca de calibre\metadata.db", Personal::Documents),
            (r"Microsoft\OneNote\16.0\Backup\Mis notas\Ideas.one", Personal::Documents),
            // Servidores apuntados a mano, y lo hecho con el programa.
            (r"DBeaverData\workspace6\General\.dbeaver\data-sources.json", Personal::Servers),
            (r"MobaXterm\MobaXterm.ini", Personal::Servers),
            (r"TS3Client\settings.db", Personal::Servers),
            (r"obs-studio\basic\scenes\Directo.json", Personal::Creations),
            (r"Elgato\StreamDeck\ProfilesV2\3F2A.sdProfile\manifest.json", Personal::Creations),
            (r"Code\User\snippets\python.json", Personal::Creations),
            (r"Insomnia\insomnia.Request.db", Personal::Creations),
            (r"foobar2000-v2\playlists-v2.0\playlist-A1B2.fplite", Personal::Creations),
            (r"cura\5.8\quality_changes\petg.inst.cfg", Personal::Creations),
            // Conversaciones con una inteligencia artificial del propio equipo.
            (r"nomic.ai\GPT4All\gpt4all-1b4e.chat", Personal::Messages),
            (r"Jan\data\threads\jan_1718\messages.jsonl", Personal::Messages),
            (r"TS3Client\chats\casa\server.txt", Personal::Messages),
            (r"Element\IndexedDB\vector_vector_0.indexeddb.leveldb\000003.log", Personal::Messages),
            // Juegos que guardan a su manera.
            (r"osu!\scores.db", Personal::SavedGames),
            (r"GeometryDash\CCGameManager.dat", Personal::SavedGames),
            (r"Dolphin Emulator\GC\EUR\Card A\01-GZLE-zelda.gci", Personal::SavedGames),
            (r"RetroArch\states\Snes9x\metroid.state", Personal::SavedGames),
            (r"Guarda\Local Storage\leveldb\000003.log", Personal::Wallet),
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
            // Lo que tienen todos sin haber hecho nada.
            (&format!(r"{ROAMING}\Slack\IndexedDB\https_app.slack.com_0.indexeddb.leveldb\000003.log"), 900),
            (&format!(r"{ROAMING}\discord\Local Storage\leveldb\000005.ldb"), 900),
            (&format!(r"{ROAMING}\Code\User\settings.json"), 900),
            (&format!(r"{ROAMING}\obs-studio\global.ini"), 900),
            (&format!(r"{ROAMING}\Dolphin Emulator\GC\SRAM.raw"), 900),
            (&format!(r"{ROAMING}\Dolphin Emulator\Wii\title\00000001\00000002\data\setting.txt"), 900),
            (&format!(r"{ROAMING}\OpenVPN\sample-config\client.ovpn"), 900),
            // De fábrica, en la carpeta del programa.
            (r"C:\Program Files\SketchUp\SketchUp 2025\SketchUp\resources\es\Templates\Interior.skp", 900),
            (r"C:\Program Files\GIMP 3\share\gimp\3.0\brushes\Pimiento.gpb", 900),
            (r"C:\Program Files\Krita (x64)\share\krita\paintoppresets\tinta.kpp", 900),
            (r"C:\Program Files\Blender Foundation\Blender 4.2\4.2\scripts\startup\bl_app_templates_system\Sculpting\startup.blend", 900),
        ]);
        for d in ["SketchUp", "GIMP 3", "Krita (x64)", "Blender Foundation"] {
            assert_eq!(inspect(&p, &format!(r"C:\Program Files\{d}")), None, "{d}");
        }
        for d in ["App", "Juego", "Vacio", "Musica", "Chat", "Editor", "Dibujo", "Base", "CapCut", "Slack", "discord", "Code", "obs-studio", "Dolphin Emulator", "OpenVPN"] {
            assert_eq!(inspect(&p, &format!(r"{ROAMING}\{d}")), None, "{d}");
        }
    }

    /// Cada fila de la tabla se cumple con una ruta como la que describe.
    #[test]
    fn la_tabla_esta_bien_escrita() {
        let mut seen = std::collections::HashSet::new();
        for (kind, list) in YOURS {
            for row in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
                assert!(seen.insert(row), "repetida: {row}");
                assert!(row == row.to_lowercase() && !row.starts_with('\\') && !row.contains(r"\\") && row.matches('*').count() < 2, "{row}");
                let file = row.replace(r"...\", r"uno\").replace('*', "x") + if row.ends_with('\\') { r"uno\x.bin" } else { "" };
                let full = format!(r"{ROAMING}\Marca\{file}");
                assert!(inspect(&plat(&[(&full, 10)]), &format!(r"{ROAMING}\Marca")) >= Some(*kind), "{row}: {file}");
                // Vacío no hay nada que perder.
                assert_eq!(inspect(&plat(&[(&full, 0)]), &format!(r"{ROAMING}\Marca")), None, "{row}");
            }
        }
        assert!(YOUR_KEYS.iter().all(|(at, _)| *at == at.to_lowercase() && at.starts_with('\\') && at.ends_with('\\')));
    }

    /// En el registro también hay cosas del usuario: servidores y, en juegos pequeños, lo jugado.
    #[test]
    fn lo_tuyo_del_registro() {
        let p = plat(&[]);
        let put = |key: &str, name: &str| p.reg.set_value(Hive::CurrentUser, key, &crate::platform::RegValue::sz(name, "x")).unwrap();
        put(r"Software\Martin Prikryl\WinSCP 2\Configuration", "Idioma");
        put(r"Software\Martin Prikryl\WinSCP 2\Sessions\Default%20Settings", "PortNumber");
        let see = |key: &str| inspect_key(&p, Hive::CurrentUser, key);
        assert_eq!(see(r"Software\Martin Prikryl"), None, "la sesión de serie no la ha hecho nadie");
        put(r"Software\Martin Prikryl\WinSCP 2\Sessions\ana@casa", "HostName");
        for key in [r"Software\Martin Prikryl", r"Software\Martin Prikryl\WinSCP 2", r"Software\Martin Prikryl\WinSCP 2\Sessions\ana@casa"] {
            assert_eq!(see(key), Some(Personal::Servers), "{key}");
        }
        put(r"Software\Mobatek\MobaXterm\P", "ana@casa");
        assert_eq!(see(r"Software\Mobatek\MobaXterm"), Some(Personal::Passwords));
        put(r"Software\Bennett Foddy\Getting Over It", "SaveGame0_h1867918426");
        assert_eq!(see(r"Software\Bennett Foddy"), Some(Personal::SavedGames));
        // Lo que Unity y casi todos los juegos apuntan sin haber jugado.
        for name in ["Screenmanager Resolution Width_h182942802", "unity.player_sessionid_h1351336811", "UnityGraphicsQuality_h1669003810", "QualityLevel_h193410979", "MusicVolumeLevel_h193410979", "SaveGame", "SaveGame_hola"] {
            put(r"Software\Estudio\Juego", name);
        }
        assert_eq!(see(r"Software\Estudio"), None);
        assert_eq!(inspect_key(&p, Hive::LocalMachine, r"SOFTWARE\Martin Prikryl"), None);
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
        // Los modelos ocupan gigas y se descargan otra vez; las conversaciones, no.
        let ai = plat(&[(&format!(r"{local}\nomic.ai\GPT4All\gpt4all-1.chat"), 500), (&format!(r"{local}\nomic.ai\GPT4All\Llama.Q4_0.gguf"), 500)]);
        assert_eq!(caches(&ai, &format!(r"{local}\nomic.ai")), [format!(r"{local}\nomic.ai\GPT4All\Llama.Q4_0.gguf")]);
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
