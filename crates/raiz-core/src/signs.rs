//! Con qué nombres guarda lo suyo un programa cuando no es el que enseña: el de su carpeta (`LGHUB`,
//! de «Logitech G HUB»), el de su ejecutable (`Code`, de «Visual Studio Code») o uno que hay que saberse.

use crate::model::{Evidence, Hive, Program};
use crate::names;
use crate::platform::Platform;
use crate::winpath;

/// Dónde guardan lo suyo los que no se adivinan. A la izquierda, el nombre como lo deja
/// [`names::program_key`] (con `*`, que empiece así). A la derecha, los sitios:
///
/// - `R:` AppData\Roaming, `L:` AppData\Local, `D:` ProgramData, `U:` la carpeta de la cuenta,
///   `C:` HKCU\Software, `S:` HKLM\SOFTWARE (también la de 32 bits).
/// - `*` al final: con su versión detrás (`PyCharmCE2024.3`).
/// - `?` delante: también lo usan otros programas, así que no se marca solo (con versión detrás, solo
///   la suya). `!`: se llama igual, pero es de otro.
const KNOWN: &str = r"
4k video downloader|L:4kdownload.com\4K Video Downloader;C:4kdownload.com\4K Video Downloader
4k video downloader+|L:4kdownload.com\4K Video Downloader+;C:4kdownload.com\4K Video Downloader+
anaconda3|U:.conda;U:.anaconda;U:.continuum;R:.anaconda;L:conda;L:pip;?U:.ipython;?U:.jupyter;?R:jupyter
android studio|R:Google\AndroidStudio*;L:Google\AndroidStudio*;?L:Android;?U:.android;?U:.gradle
anki|R:Anki2;L:AnkiProgramFiles
arduino|L:Arduino15
arduino ide|L:Arduino15;U:.arduinoIDE
blender|S:BlenderFoundation
calibre|L:calibre-cache;L:calibre-ebook.com;?U:Calibre Library
cisco webex meetings|L:WebEx
claude|L:AnthropicClaude;!U:.claude
clion|R:JetBrains\CLion*;L:JetBrains\CLion*
corsair icue software|R:Corsair\CUE5;L:Corsair\CUE5;D:Corsair\CUE5;R:Corsair\CUE4;L:Corsair\CUE4;D:Corsair\CUE4
curseforge|?U:curseforge
datagrip|R:JetBrains\DataGrip*;L:JetBrains\DataGrip*
docker desktop|R:Docker;L:Docker;D:Docker;D:DockerDesktop;U:.docker;S:Docker Inc.
ea app|L:Electronic Arts\EA Desktop;D:EA Desktop;S:Electronic Arts\EA Desktop
f lux|C:Michael Herf\flux;L:FluxSoftware
filezilla|S:FileZilla Client
filezilla client|R:FileZilla;L:FileZilla;S:FileZilla Client
foobar2000|R:foobar2000;R:foobar2000-v2
fortnite|L:FortniteGame
git|S:GitForWindows
gog galaxy|L:GOG.com\Galaxy;D:GOG.com\Galaxy;C:GOG.com\Galaxy;S:GOG.com\GalaxyClient
goland|R:JetBrains\GoLand*;L:JetBrains\GoLand*
google drive|L:Google\DriveFS;C:Google\DriveFS;S:Google\DriveFS
gpt4all|L:nomic.ai;R:nomic.ai
grammarly for windows|L:Grammarly;R:Grammarly;R:com.grammarly.ProjectLlama
intellij idea|R:JetBrains\IntelliJIdea*;L:JetBrains\IntelliJIdea*
intellij idea community edition|R:JetBrains\IdeaIC*;L:JetBrains\IdeaIC*
internet download manager|R:IDM;R:DMCache;C:DownloadManager
itunes|R:Apple Computer\iTunes;L:Apple Computer\iTunes;C:Apple Computer, Inc.\iTunes;S:Apple Computer, Inc.\iTunes;?R:Apple Computer\MobileSync;?U:Apple\MobileSync
jetbrains rider|R:JetBrains\Rider*;L:JetBrains\Rider*
logitech g hub|R:lghub;R:G HUB;L:LGHUB;D:LGHUB;S:Logitech\LGHUB
lunar client|U:.lunarclient;?R:.minecraft
memu|U:.MemuHyperv
microsoft onedrive|L:Microsoft\OneDrive
microsoft teams|R:Microsoft\Teams;L:Microsoft\Teams
microsoft teams classic|R:Microsoft\Teams;L:Microsoft\Teams
microsoft visual studio code|R:Code;U:.vscode;L:Microsoft\vscode-cpptools
microsoft visual studio code insiders|R:Code - Insiders;U:.vscode-insiders
minecraft launcher|R:.minecraft;S:Mojang
miniconda3|U:.conda;L:conda;L:pip
miniforge3|U:.conda;L:conda;L:pip
node js|?R:npm;R:npm-cache;L:npm-cache
noxplayer|L:Nox;R:Nox;U:.BigNox;L:NoxSrv;L:MultiPlayerManager
nvm for windows|?R:npm;R:npm-cache;L:npm-cache
phpstorm|R:JetBrains\PhpStorm*;L:JetBrains\PhpStorm*
pycharm|R:JetBrains\PyCharm*;L:JetBrains\PyCharm*
pycharm community edition|R:JetBrains\PyCharmCE*;L:JetBrains\PyCharmCE*
pycharm professional edition|R:JetBrains\PyCharm*;L:JetBrains\PyCharm*
python|?C:Python\PythonCore\*;?S:Python\PythonCore\*;L:pip
roblox player for*|L:Roblox;C:Roblox;C:ROBLOX Corporation
roblox studio for*|L:Roblox;C:Roblox;C:ROBLOX Corporation
rubymine|R:JetBrains\RubyMine*;L:JetBrains\RubyMine*
rustrover|R:JetBrains\RustRover*;L:JetBrains\RustRover*
skype|R:Microsoft\Skype for Desktop
steelseries gg|R:steelseries-gg-client;R:steelseries-engine-3-client;D:SteelSeries\GG;D:SteelSeries\SteelSeries Engine 3
streamlabs desktop|R:slobs-client;R:slobs-plugins
teamspeak client|R:TS3Client
tlauncher|R:.tlauncher;?R:.minecraft
ubisoft connect|L:Ubisoft Game Launcher;S:Ubisoft\Launcher
vmware player|R:VMware;L:VMware;D:VMware;C:VMware, Inc.;S:VMware, Inc.
vmware workstation|R:VMware;L:VMware;D:VMware;C:VMware, Inc.;S:VMware, Inc.
vscodium|U:.vscode-oss
webex|L:CiscoSpark;L:CiscoSparkLauncher;?L:WebEx
webstorm|R:JetBrains\WebStorm*;L:JetBrains\WebStorm*
windsurf|U:.windsurf;?U:.codeium
winscp|C:Martin Prikryl\WinSCP 2;S:Martin Prikryl\WinSCP 2
winzip|C:Nico Mak Computing\WinZip;S:Nico Mak Computing\WinZip
wps office|R:Kingsoft;L:Kingsoft;D:Kingsoft;C:Kingsoft;S:Kingsoft
zotero|?U:Zotero
µtorrent|R:uTorrent;L:uTorrent;C:BitTorrent\uTorrent
";

/// Al final de una carpeta de instalación, no dicen de quién es: `Google\Chrome\Application`.
const LEAVES: &[&str] = &["application", "app", "apps", "bin", "x64", "x86", "win64", "win32", "current", "program", "versions", "release"];
/// Ejecutables que llevan dentro muchos programas distintos.
const COMMON_EXES: &[&str] = &["electron", "java", "javaw", "python", "pythonw", "node", "start", "main", "index", "host", "agent", "tray", "monitor", "control", "server", "engine"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum At {
    Folder(String),
    Key(Hive, String),
}

/// Un sitio que se sabe de antemano.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub at: At,
    /// Con una versión detrás.
    pub versioned: bool,
    /// También lo usan otros.
    pub shared: bool,
}

/// Lo que se sabe de cómo guarda lo suyo un programa.
#[derive(Clone, Debug, Default)]
pub(crate) struct Signs {
    /// Fabricante y programa, como en su carpeta: `Rockstar Games\Launcher`.
    pairs: Vec<(String, String)>,
    names: Vec<(String, Evidence)>,
    pub places: Vec<Place>,
    /// Se llaman como él y son de otro.
    not_its: Vec<String>,
}

fn plain(name: &str) -> String {
    names::compact(&names::normalize(name))
}

impl Signs {
    /// `dirs`: sus carpetas. `inside`: ¿está dentro de la de otro programa (un juego, en la de Steam)?
    pub fn new(p: &Platform, prog: &Program, dirs: &[String], inside: &dyn Fn(&str) -> bool) -> Self {
        let mut s = Self::default();
        s.known(p, &names::program_key(prog.search_name()));
        if !prog.is_store() && !crate::scan::is_browser_app(prog) {
            for d in dirs {
                s.folder(p, d, inside(d));
            }
            s.exe(p, prog, dirs);
        }
        s
    }

    fn folder(&mut self, p: &Platform, dir: &str, inside: bool) {
        let ev = || Evidence::SameAsFolder { dir: dir.to_string() };
        let mut name = |n: &str| {
            let k = plain(n);
            if k.chars().count() >= 3 && names::is_distinctive(&k) && !LEAVES.contains(&k.as_str()) {
                self.names.push((k, ev()));
            }
        };
        // La carpeta de un juego de Steam la pone quien lo hizo, esté en el disco que esté.
        let lower = winpath::clean(dir).to_lowercase();
        if let Some(i) = lower.find(r"\steamapps\common\") {
            return name(lower[i + r"\steamapps\common\".len()..].split('\\').next().unwrap_or(""));
        }
        let d = &p.dirs;
        let programs = winpath::join(&d.local_app_data, "Programs");
        let roots = [&programs, &d.program_files, &d.program_files_x86, &d.local_app_data, &d.app_data, &d.program_data];
        let norm = winpath::norm(dir);
        let below = roots.iter().filter(|r| !r.is_empty()).find_map(|r| norm.strip_prefix(&winpath::norm(r)).filter(|b| b.starts_with('\\')).map(str::to_string));
        let Some(below) = below else { return };
        let mut parts: Vec<&str> = below.split('\\').filter(|c| !c.is_empty()).collect();
        while parts.len() > 1 && parts.last().is_some_and(|l| LEAVES.contains(l) || l.starts_with("version-") || l.starts_with("app-")) {
            parts.pop();
        }
        match parts.as_slice() {
            [] | ["common files" | "windowsapps", ..] => {}
            [.., last] if inside => name(last),
            [one] => name(one),
            [vendor, product, ..] => {
                name(product);
                if !LEAVES.contains(product) {
                    self.pairs.push((plain(vendor), plain(product)));
                }
            }
        }
    }

    fn exe(&mut self, p: &Platform, prog: &Program, dirs: &[String]) {
        let Some(icon) = prog.display_icon.as_deref() else { return };
        let path = winpath::clean(&crate::scan::strip_icon_index(&p.expand(icon)));
        let file = winpath::file_name(&path);
        let Some((stem, _)) = file.rsplit_once('.').filter(|(_, ext)| ext.eq_ignore_ascii_case("exe")) else { return };
        if !dirs.iter().any(|d| winpath::is_within(&path, d)) {
            return;
        }
        let k = plain(stem);
        let setup = ["unins", "setup", "install"].iter().any(|w| k.starts_with(w));
        if k.chars().count() >= 4 && names::is_distinctive(&k) && !setup && !COMMON_EXES.contains(&k.as_str()) {
            self.names.push((k, Evidence::ExeName { exe: file }));
        }
    }

    fn known(&mut self, p: &Platform, key: &str) {
        let fits = |row: &str| match row.strip_suffix('*') {
            Some(start) => key.starts_with(start),
            None => key == row,
        };
        let Some((_, list)) = KNOWN.lines().filter_map(|l| l.split_once('|')).find(|(row, _)| fits(row)) else { return };
        let d = &p.dirs;
        for item in list.split(';') {
            let (shared, not_its) = (item.starts_with('?'), item.starts_with('!'));
            let Some((root, path)) = item.trim_start_matches(['?', '!']).split_once(':') else { continue };
            let versioned = path.ends_with('*');
            let path = path.trim_end_matches('*');
            let folder = |r: &String| if r.is_empty() { Vec::new() } else { vec![At::Folder(format!(r"{}\{path}", winpath::clean(r)))] };
            let found = match root {
                "R" => folder(&d.app_data),
                "L" => folder(&d.local_app_data),
                "D" => folder(&d.program_data),
                "U" => folder(&d.user_profile),
                "C" => vec![At::Key(Hive::CurrentUser, format!(r"Software\{path}"))],
                _ => vec![At::Key(Hive::LocalMachine, format!(r"SOFTWARE\{path}")), At::Key(Hive::LocalMachine, format!(r"SOFTWARE\WOW6432Node\{path}"))],
            };
            for at in found {
                match at {
                    At::Folder(f) if not_its => self.not_its.push(winpath::norm(&f)),
                    at => self.places.push(Place { at, versioned, shared }),
                }
            }
        }
    }

    /// ¿Se llama como su carpeta o su ejecutable?
    pub fn own(&self, name: &str) -> Option<&Evidence> {
        let k = plain(name);
        self.names.iter().find(|(n, _)| *n == k).map(|(_, ev)| ev)
    }

    /// ¿Es el fabricante en alguna de sus carpetas?
    pub fn vendor(&self, name: &str) -> bool {
        let k = plain(name);
        self.pairs.iter().any(|(v, _)| *v == k)
    }

    pub fn pair(&self, vendor: &str, name: &str) -> bool {
        let (v, n) = (plain(vendor), plain(name));
        self.pairs.iter().any(|(a, b)| *a == v && *b == n)
    }

    /// ¿Se sabe que guarda lo suyo justo en esa carpeta? `Some(true)`: y puede que otros también.
    pub fn keeps(&self, path: &str) -> Option<bool> {
        self.places.iter().find(|x| matches!(&x.at, At::Folder(f) if !x.versioned && winpath::eq(f, path))).map(|x| x.shared)
    }

    /// Se llama igual, pero es de otro programa.
    pub fn is_not_its(&self, path: &str) -> bool {
        !self.not_its.is_empty() && self.not_its.contains(&winpath::norm(path))
    }
}

/// `2024.3`, para «PyCharmCE2024.3» y `PyCharmCE`. `None` si detrás hay algo más que una versión.
pub(crate) fn version_after<'a>(name: &'a str, stem: &str) -> Option<&'a str> {
    let rest = name.get(..stem.len()).filter(|s| s.eq_ignore_ascii_case(stem)).map(|_| &name[stem.len()..])?;
    (rest.starts_with(|c: char| c.is_ascii_digit()) && rest.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::KnownDirs;
    use std::sync::Arc;

    fn plat() -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(MemFs::new()), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true }
    }

    fn signs(name: &str, dir: &str, icon: &str, inside: bool) -> Signs {
        let prog = Program { name: name.into(), display_icon: (!icon.is_empty()).then(|| icon.into()), ..Default::default() };
        Signs::new(&plat(), &prog, &[dir.to_string()], &|_| inside)
    }

    fn all(s: &Signs) -> (Vec<&str>, Vec<(&str, &str)>) {
        (s.names.iter().map(|(n, _)| n.as_str()).collect(), s.pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect())
    }

    #[test]
    fn los_nombres_de_su_carpeta() {
        for (dir, names, pairs) in [
            (r"C:\Program Files\LGHUB", vec!["lghub"], vec![]),
            (r"C:\Program Files\BraveSoftware\Brave-Browser\Application", vec!["bravebrowser"], vec![("bravesoftware", "bravebrowser")]),
            (r"C:\Program Files\Rockstar Games\Launcher\", vec![], vec![("rockstargames", "launcher")]),
            (r"C:\Users\Ana\AppData\Local\Roblox\Versions\version-1a2b", vec!["roblox"], vec![]),
            (r"C:\Users\Ana\AppData\Local\Programs\Microsoft VS Code", vec!["microsoftvscode"], vec![]),
            (r"C:\Users\Ana\AppData\Local\Discord\app-1.0.9", vec!["discord"], vec![]),
            (r"C:\Program Files\Common Files\Apple", vec![], vec![]),
            // Donde la puso el usuario, el nombre es suyo.
            (r"D:\Cosas\Editor", vec![], vec![]),
            (r"D:\SteamLibrary\steamapps\common\Hollow Knight\bin", vec!["hollowknight"], vec![]),
        ] {
            assert_eq!(all(&signs("X", dir, "", false)), (names, pairs), "{dir}");
        }
        // Dentro de la carpeta de otro programa, solo el nombre de la suya.
        assert_eq!(all(&signs("X", r"C:\Program Files (x86)\GOG Galaxy\Games\Cyberpunk 2077", "", true)), (vec!["cyberpunk2077"], vec![]));
    }

    #[test]
    fn el_nombre_de_su_ejecutable() {
        let dir = r"C:\Program Files\Foo Editor";
        for (icon, want) in [
            (r"C:\Program Files\Foo Editor\Code.exe,0", Some("code")),
            (r#""C:\Program Files\Foo Editor\Code.exe""#, Some("code")),
            (r"C:\Program Files\Foo Editor\unins000.exe", None),
            (r"C:\Program Files\Foo Editor\jre\bin\javaw.exe", None),
            (r"C:\Program Files\Foo Editor\foo.ico", None),
            // Es de otro sitio: no dice nada suyo.
            (r"C:\Windows\System32\msiexec.exe", None),
        ] {
            let s = signs("X", dir, icon, false);
            assert_eq!(s.names.iter().map(|(n, _)| n.as_str()).find(|n| *n != "fooeditor"), want, "{icon}");
        }
    }

    #[test]
    fn la_lista_esta_bien_escrita() {
        let mut last = "";
        for l in KNOWN.lines().filter(|l| !l.is_empty()) {
            let (key, list) = l.split_once('|').expect(l);
            assert!(last < key, "por orden: {key}");
            last = key;
            assert_eq!(names::program_key(key.trim_end_matches('*')), key.trim_end_matches('*'), "así lo deja `program_key`");
            for item in list.split(';') {
                let (root, path) = item.trim_start_matches(['?', '!']).split_once(':').expect(l);
                assert!(["R", "L", "D", "U", "C", "S"].contains(&root) && !path.is_empty() && !path.starts_with('\\') && !path.ends_with('\\') , "{l}");
            }
        }
    }

    #[test]
    fn versiones_detras() {
        assert_eq!(version_after("PyCharmCE2024.3", "PyCharmCE"), Some("2024.3"));
        assert_eq!(version_after("PyCharmCE2024.3", "PyCharm"), None);
        assert_eq!(version_after("PyCharmCE", "PyCharmCE"), None);
        assert_eq!(version_after("Ñandú1", "PyCharm"), None);
        assert_eq!(version_after("3.12", ""), Some("3.12"));
    }
}
