//! Programas de los que se instalan de verdad, con las carpetas y claves que deja cada uno.
//! Raíz tiene que encontrar lo de cada cual y no llevarse nada de los demás.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::engine::Engine;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::*;
use crate::platform::{KnownDirs, Platform, RegValue};

/// nombre | fabricante | carpeta | ejecutable | carpetas que deja | claves que deja
const POPULARES: &str = r"
Google Chrome|Google LLC|%PF%\Google\Chrome\Application|chrome.exe|%L%\Google\Chrome|HKCU\Software\Google\Chrome
Mozilla Firefox (x64 es-ES)|Mozilla|%PF%\Mozilla Firefox|firefox.exe|%R%\Mozilla\Firefox;%L%\Mozilla\Firefox|HKCU\Software\Mozilla\Mozilla Firefox;HKLM\SOFTWARE\Mozilla\Mozilla Firefox 133.0
Mozilla Thunderbird (x64 es-ES)|Mozilla|%PF%\Mozilla Thunderbird|thunderbird.exe|%R%\Thunderbird;%L%\Thunderbird|HKLM\SOFTWARE\Mozilla\Mozilla Thunderbird
Opera Stable 115.0.5322.77|Opera Software|%L%\Programs\Opera|opera.exe|%R%\Opera Software\Opera Stable;%L%\Opera Software\Opera Stable|
Opera GX Stable 114.0.5282.154|Opera Software|%L%\Programs\Opera GX|opera.exe|%R%\Opera Software\Opera GX Stable;%L%\Opera Software\Opera GX Stable|
Brave|Brave Software Inc|%PF%\BraveSoftware\Brave-Browser\Application|brave.exe|%L%\BraveSoftware\Brave-Browser|HKCU\Software\BraveSoftware\Brave-Browser
Vivaldi|Vivaldi Technologies AS.|%L%\Vivaldi\Application|vivaldi.exe|%L%\Vivaldi|HKCU\Software\Vivaldi
Discord|Discord Inc.|%L%\Discord|Discord.exe|%R%\discord|HKCU\Software\Discord
Telegram Desktop|Telegram FZ-LLC|%R%\Telegram Desktop|Telegram.exe||
Signal 7.30.0|Signal Messenger, LLC|%L%\Programs\signal-desktop|Signal.exe|%R%\Signal|
Slack|Slack Technologies Inc.|%L%\slack|slack.exe|%R%\Slack|
Zoom Workplace|Zoom Communications, Inc.|%R%\Zoom\bin|Zoom.exe|%R%\Zoom|HKCU\Software\Zoom
Skype version 8.134|Skype Technologies S.A.|%PF86%\Microsoft\Skype for Desktop|Skype.exe|%R%\Microsoft\Skype for Desktop|
TeamViewer|TeamViewer|%PF%\TeamViewer|TeamViewer.exe|%R%\TeamViewer;%L%\TeamViewer|HKCU\Software\TeamViewer;HKLM\SOFTWARE\TeamViewer
AnyDesk|AnyDesk Software GmbH|%PF86%\AnyDesk|AnyDesk.exe|%R%\AnyDesk;%PD%\AnyDesk|
Spotify|Spotify AB|%R%\Spotify|Spotify.exe|%L%\Spotify|HKCU\Software\Spotify
iTunes|Apple Inc.|%PF%\iTunes|iTunes.exe|%R%\Apple Computer\iTunes;%L%\Apple Computer\iTunes|HKLM\SOFTWARE\Apple Computer, Inc.\iTunes
VLC media player|VideoLAN|%PF%\VideoLAN\VLC|vlc.exe|%R%\vlc|HKLM\SOFTWARE\VideoLAN\VLC
AIMP|Artem Izmaylov|%PF%\AIMP|AIMP.exe|%R%\AIMP|HKLM\SOFTWARE\AIMP
foobar2000 v2.1.6 (x64)|Peter Pawlowski|%PF%\foobar2000|foobar2000.exe|%R%\foobar2000-v2|HKLM\SOFTWARE\foobar2000
MusicBee 3.5|Steven Mayall|%PF86%\MusicBee|MusicBee.exe|%R%\MusicBee;%L%\MusicBee|
PotPlayer-64 bit|Kakao Corp.|%PF%\DAUM\PotPlayer|PotPlayerMini64.exe|%R%\PotPlayerMini64|HKCU\Software\DAUM\PotPlayerMini64
Kodi|Team Kodi|%PF%\Kodi|kodi.exe|%R%\Kodi|HKCU\Software\Kodi
Plex Media Server|Plex, Inc.|%PF%\Plex\Plex Media Server|Plex Media Server.exe|%L%\Plex Media Server|HKCU\Software\Plex, Inc.\Plex Media Server
OBS Studio|OBS Project|%PF%\obs-studio|obs64.exe|%R%\obs-studio|HKLM\SOFTWARE\OBS Studio
HandBrake 1.8.2|HandBrake Team|%PF%\HandBrake|HandBrake.exe|%R%\HandBrake|HKLM\SOFTWARE\HandBrake
Audacity 3.7.1|Audacity Team|%PF%\Audacity|Audacity.exe|%R%\audacity;%L%\Audacity|
CapCut|Bytedance Pte. Ltd.|%L%\CapCut\Apps|CapCut.exe|%L%\CapCut|HKCU\Software\Bytedance\CapCut
Wondershare Filmora 14(Build 14.0.12)|Wondershare Software|%PF%\Wondershare\Wondershare Filmora|Wondershare Filmora.exe|%PD%\Wondershare Filmora;%L%\Wondershare\Wondershare Filmora|HKLM\SOFTWARE\Wondershare\Wondershare Filmora
GIMP 2.10.38-1|The GIMP Team|%PF%\GIMP 2|gimp-2.10.exe|%R%\GIMP;%L%\GIMP|
Inkscape|Inkscape|%PF%\Inkscape|inkscape.exe|%R%\inkscape|HKLM\SOFTWARE\Inkscape
Krita (x64) 5.2.6|Krita Foundation|%PF%\Krita (x64)|krita.exe|%R%\krita;%L%\krita|HKLM\SOFTWARE\Krita
Blender|Blender Foundation|%PF%\Blender Foundation\Blender 4.2|blender.exe|%R%\Blender Foundation\Blender|HKLM\SOFTWARE\BlenderFoundation
paint.net|dotPDN LLC|%PF%\paint.net|paintdotnet.exe|%L%\paint.net|HKCU\Software\paint.net
IrfanView 4.67 (64-bit)|Irfan Skiljan|%PF%\IrfanView|i_view64.exe|%R%\IrfanView|HKCU\Software\IrfanView
XnViewMP 1.8.4|Gougelet Pierre-e|%PF%\XnViewMP|xnviewmp.exe|%R%\XnViewMP|
Figma|Figma, Inc.|%L%\Figma|Figma.exe|%R%\Figma|
Canva 1.97.0|Canva Pty Ltd|%L%\Programs\Canva|Canva.exe|%R%\Canva;%L%\canva-updater|
ShareX|ShareX Team|%PF%\ShareX|ShareX.exe||HKCU\Software\ShareX
Greenshot 1.3.274|Greenshot|%PF%\Greenshot|Greenshot.exe|%R%\Greenshot;%L%\Greenshot|HKCU\Software\Greenshot
Steam|Valve Corporation|%PF86%\Steam|steam.exe|%L%\Steam|HKCU\Software\Valve\Steam;HKLM\SOFTWARE\WOW6432Node\Valve\Steam
Epic Games Launcher|Epic Games, Inc.|%PF86%\Epic Games\Launcher|EpicGamesLauncher.exe|%L%\EpicGamesLauncher;%PD%\Epic\EpicGamesLauncher|HKLM\SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher
Battle.net|Blizzard Entertainment|%PF86%\Battle.net|Battle.net Launcher.exe|%R%\Battle.net;%L%\Battle.net;%PD%\Battle.net|HKCU\Software\Blizzard Entertainment\Battle.net
Ubisoft Connect|Ubisoft|%PF86%\Ubisoft\Ubisoft Game Launcher|UbisoftConnect.exe|%L%\Ubisoft Game Launcher|HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher
EA app|Electronic Arts|%PF%\Electronic Arts\EA Desktop\EA Desktop|EADesktop.exe|%L%\Electronic Arts\EA Desktop;%PD%\EA Desktop|HKLM\SOFTWARE\Electronic Arts\EA Desktop
GOG GALAXY|GOG.com|%PF86%\GOG Galaxy|GalaxyClient.exe|%L%\GOG.com\Galaxy;%PD%\GOG.com\Galaxy|HKLM\SOFTWARE\WOW6432Node\GOG.com\GalaxyClient
Rockstar Games Launcher|Rockstar Games|%PF%\Rockstar Games\Launcher|Launcher.exe|%L%\Rockstar Games\Launcher;%PD%\Rockstar Games\Launcher|HKLM\SOFTWARE\WOW6432Node\Rockstar Games\Launcher
Roblox Player for Ana|Roblox Corporation|%L%\Roblox\Versions\version-1a2b|RobloxPlayerBeta.exe|%L%\Roblox|HKCU\Software\ROBLOX Corporation
Minecraft Launcher|Mojang|%PF86%\Minecraft Launcher|MinecraftLauncher.exe|%R%\.minecraft|HKLM\SOFTWARE\WOW6432Node\Mojang
Overwolf|Overwolf Ltd.|%PF86%\Overwolf|OverwolfLauncher.exe|%L%\Overwolf;%R%\Overwolf;%PD%\Overwolf|HKCU\Software\Overwolf
League of Legends|Riot Games, Inc.|C:\Riot Games\League of Legends|LeagueClient.exe||HKCU\Software\Riot Games, Inc\League of Legends
WinRAR 7.01 (64-bit)|win.rar GmbH|%PF%\WinRAR|WinRAR.exe|%R%\WinRAR|HKCU\Software\WinRAR;HKLM\SOFTWARE\WinRAR
7-Zip 24.08 (x64)|Igor Pavlov|%PF%\7-Zip|7zFM.exe||HKCU\Software\7-Zip;HKLM\SOFTWARE\7-Zip
Notepad++ (64-bit x64)|Notepad++ Team|%PF%\Notepad++|notepad++.exe|%R%\Notepad++|HKLM\SOFTWARE\Notepad++
Sublime Text|Sublime HQ Pty Ltd|%PF%\Sublime Text|sublime_text.exe|%R%\Sublime Text;%L%\Sublime Text|
Microsoft Visual Studio Code (User)|Microsoft Corporation|%L%\Programs\Microsoft VS Code|Code.exe|%R%\Code;%U%\.vscode;%L%\Microsoft\vscode-cpptools|
Cursor (User)|Anysphere|%L%\Programs\cursor|Cursor.exe|%R%\Cursor;%U%\.cursor|
Obsidian|Obsidian|%L%\Programs\obsidian|Obsidian.exe|%R%\obsidian;%L%\obsidian-updater|
Notion 3.16.0|Notion Labs, Inc|%L%\Programs\Notion|Notion.exe|%R%\Notion;%L%\notion-updater|
Bitwarden 2024.12.1|Bitwarden Inc.|%L%\Programs\Bitwarden|Bitwarden.exe|%R%\Bitwarden;%L%\bitwarden-updater|
KeePass Password Safe 2.57.1|Dominik Reichl|%PF%\KeePass Password Safe 2|KeePass.exe|%R%\KeePass;%L%\KeePass|
LibreOffice 24.8.3.2|The Document Foundation|%PF%\LibreOffice|soffice.exe|%R%\LibreOffice|HKLM\SOFTWARE\LibreOffice
Adobe Acrobat (64-bit)|Adobe|%PF%\Adobe\Acrobat DC|Acrobat.exe|%R%\Adobe\Acrobat;%L%\Adobe\Acrobat;%LL%\Adobe\Acrobat|HKCU\Software\Adobe\Adobe Acrobat;HKLM\SOFTWARE\Adobe\Adobe Acrobat
Foxit PDF Reader|Foxit Software Inc.|%PF86%\Foxit Software\Foxit PDF Reader|FoxitPDFReader.exe|%R%\Foxit Software\Foxit PDF Reader|HKCU\Software\Foxit Software\Foxit PDF Reader
SumatraPDF|Krzysztof Kowalczyk|%PF%\SumatraPDF|SumatraPDF.exe|%L%\SumatraPDF|HKLM\SOFTWARE\SumatraPDF
Dropbox|Dropbox, Inc.|%PF86%\Dropbox\Client|Dropbox.exe|%R%\Dropbox;%L%\Dropbox|HKCU\Software\Dropbox;HKLM\SOFTWARE\WOW6432Node\Dropbox
Google Drive|Google LLC|%PF%\Google\Drive File Stream|GoogleDriveFS.exe|%L%\Google\DriveFS|HKCU\Software\Google\DriveFS;HKLM\SOFTWARE\Google\DriveFS
qBittorrent|The qBittorrent project|%PF%\qBittorrent|qbittorrent.exe|%R%\qBittorrent;%L%\qBittorrent|
µTorrent|BitTorrent Limited|%R%\uTorrent|uTorrent.exe|%L%\uTorrent|HKCU\Software\BitTorrent\uTorrent
JDownloader 2|AppWork GmbH|%L%\JDownloader 2.0|JDownloader2.exe||
Internet Download Manager|Tonec Inc.|%PF86%\Internet Download Manager|IDMan.exe|%R%\IDM|HKCU\Software\DownloadManager
4K Video Downloader+|InterPromo GMBH|%PF%\4KDownload\4kvideodownloaderplus|4kvideodownloaderplus.exe|%L%\4kdownload.com\4K Video Downloader+|HKCU\Software\4kdownload.com\4K Video Downloader+
Everything 1.4.1.1026 (x64)|voidtools|%PF%\Everything|Everything.exe|%R%\Everything;%L%\Everything|
CCleaner|Piriform Software Ltd|%PF%\CCleaner|CCleaner64.exe||HKCU\Software\Piriform\CCleaner;HKLM\SOFTWARE\Piriform\CCleaner
Malwarebytes version 5.2.2.156|Malwarebytes|%PF%\Malwarebytes\Anti-Malware|Malwarebytes.exe|%PD%\Malwarebytes|HKLM\SOFTWARE\Malwarebytes
Avast Free Antivirus|Avast Software|%PF%\Avast Software\Avast|AvastUI.exe|%PD%\Avast Software\Avast;%R%\AVAST Software\Avast|HKLM\SOFTWARE\Avast Software\Avast
MSI Afterburner 4.6.5|MSI Co., LTD|%PF86%\MSI Afterburner|MSIAfterburner.exe||HKLM\SOFTWARE\WOW6432Node\MSI\Afterburner
Logitech G HUB|Logitech|%PF%\LGHUB|lghub.exe|%L%\LGHUB;%R%\lghub;%PD%\LGHUB|HKLM\SOFTWARE\Logitech\LGHUB
Razer Synapse|Razer Inc.|%PF86%\Razer\Synapse3|Razer Synapse 3.exe|%PD%\Razer\Synapse3;%L%\Razer\Synapse3|HKLM\SOFTWARE\WOW6432Node\Razer\Synapse3
Rainmeter|Rainmeter|%PF%\Rainmeter|Rainmeter.exe|%R%\Rainmeter|HKLM\SOFTWARE\Rainmeter
f.lux|f.lux Software LLC|%L%\FluxSoftware\Flux|flux.exe||HKCU\Software\Michael Herf\flux
DAEMON Tools Lite|Disc Soft Ltd|%PF%\DAEMON Tools Lite|DTLauncher.exe|%R%\DAEMON Tools Lite;%PD%\DAEMON Tools Lite|HKCU\Software\Disc Soft\DAEMON Tools Lite
Git|The Git Development Community|%PF%\Git|git-bash.exe||HKLM\SOFTWARE\GitForWindows
GitHub Desktop|GitHub, Inc.|%L%\GitHubDesktop|GitHubDesktop.exe|%R%\GitHub Desktop|
Node.js|Node.js Foundation|%PF%\nodejs|node.exe||HKLM\SOFTWARE\Node.js
Python 3.12.4 (64-bit)|Python Software Foundation|%L%\Programs\Python\Python312|python.exe||HKCU\Software\Python\PythonCore\3.12
Docker Desktop|Docker Inc.|%PF%\Docker\Docker|Docker Desktop.exe|%R%\Docker Desktop;%R%\Docker;%L%\Docker;%PD%\DockerDesktop;%U%\.docker|HKLM\SOFTWARE\Docker Inc.
Postman 11.23.3|Postman|%L%\Postman|Postman.exe|%R%\Postman|
Android Studio|Google LLC|%PF%\Android\Android Studio|studio64.exe|%R%\Google\AndroidStudio2024.2;%L%\Google\AndroidStudio2024.2|HKLM\SOFTWARE\Android Studio
IntelliJ IDEA Community Edition 2024.3|JetBrains s.r.o.|%PF%\JetBrains\IntelliJ IDEA Community Edition 2024.3|idea64.exe|%R%\JetBrains\IdeaIC2024.3;%L%\JetBrains\IdeaIC2024.3|HKCU\Software\JetBrains\IntelliJ IDEA Community Edition
PyCharm Community Edition 2024.3|JetBrains s.r.o.|%PF%\JetBrains\PyCharm Community Edition 2024.3|pycharm64.exe|%R%\JetBrains\PyCharmCE2024.3;%L%\JetBrains\PyCharmCE2024.3|HKCU\Software\JetBrains\PyCharm Community Edition
DBeaver 24.3.0|DBeaver Corp|%PF%\DBeaver|dbeaver.exe|%R%\DBeaverData|
FileZilla 3.68.1|Tim Kosse|%PF%\FileZilla FTP Client|filezilla.exe|%R%\FileZilla;%L%\FileZilla|HKLM\SOFTWARE\WOW6432Node\FileZilla Client
WinSCP 6.3.5|Martin Prikryl|%PF86%\WinSCP|WinSCP.exe||HKCU\Software\Martin Prikryl\WinSCP 2
PuTTY release 0.81 (64-bit)|Simon Tatham|%PF%\PuTTY|putty.exe|%L%\PuTTY|HKCU\Software\SimonTatham\PuTTY
Wireshark 4.4.2 x64|The Wireshark developer community, https://www.wireshark.org|%PF%\Wireshark|Wireshark.exe|%R%\Wireshark|HKLM\SOFTWARE\Wireshark
Oracle VirtualBox 7.1.4|Oracle and/or its affiliates|%PF%\Oracle\VirtualBox|VirtualBox.exe|%U%\.VirtualBox|HKLM\SOFTWARE\Oracle\VirtualBox
VMware Workstation|VMware, Inc.|%PF86%\VMware\VMware Workstation|vmware.exe|%R%\VMware;%L%\VMware;%PD%\VMware|HKCU\Software\VMware, Inc.
Unity Hub 3.10.0|Unity Technologies Inc.|%PF%\Unity Hub|Unity Hub.exe|%R%\UnityHub;%L%\unityhub-updater|HKCU\Software\Unity Technologies\Hub
Arduino IDE 2.3.4|Arduino SA|%L%\Programs\Arduino IDE|Arduino IDE.exe|%R%\arduino-ide;%U%\.arduinoIDE;%L%\Arduino15|
CORSAIR iCUE 5 Software|Corsair|%PF%\Corsair\Corsair iCUE5 Software|iCUE.exe|%R%\Corsair\CUE5;%L%\Corsair\CUE5;%PD%\Corsair\CUE5|
SteelSeries GG 75.0.0|SteelSeries ApS|%PF%\SteelSeries\GG|SteelSeriesGG.exe|%R%\steelseries-gg-client;%PD%\SteelSeries\GG|
Streamlabs Desktop 1.17.0|General Workings, Inc.|%PF%\Streamlabs Desktop|Streamlabs Desktop.exe|%R%\slobs-client;%R%\slobs-plugins|
TeamSpeak 3 Client|TeamSpeak Systems GmbH|%PF%\TeamSpeak 3 Client|ts3client_win64.exe|%R%\TS3Client|
Webex|Cisco Systems, Inc|%L%\Programs\Cisco Spark|CiscoCollabHost.exe|%L%\CiscoSpark;%L%\CiscoSparkLauncher|
WPS Office (12.2.0.19307)|Kingsoft Corp.|%L%\Kingsoft\WPS Office|ksolaunch.exe|%R%\Kingsoft;%L%\Kingsoft|HKCU\Software\Kingsoft
Anki|Ankitects Pty Ltd|%L%\Programs\Anki|anki.exe|%R%\Anki2|
calibre 64bit|Kovid Goyal|%PF%\Calibre2|calibre.exe|%R%\calibre;%L%\calibre-cache|
Claude|Anthropic, PBC|%L%\AnthropicClaude|claude.exe|%R%\Claude|
Anaconda3 2024.10-1 (Python 3.12.7 64-bit)|Anaconda, Inc.|%U%\anaconda3|Uninstall-Anaconda3.exe|%U%\.conda;%U%\.anaconda;%L%\conda|
BlueStacks App Player|now.gg, Inc.|%PF%\BlueStacks_nxt|HD-Player.exe|%PD%\BlueStacks_nxt|HKLM\SOFTWARE\BlueStacks_nxt
NoxPlayer|Duodian Technology Co. Ltd.|%PF86%\Nox\bin|Nox.exe|%L%\Nox;%U%\.BigNox|
Fortnite|Epic Games, Inc.|%PF%\Epic Games\Fortnite|FortniteLauncher.exe|%L%\FortniteGame|
VALORANT|Riot Games, Inc|C:\Riot Games\VALORANT|VALORANT.exe|%L%\VALORANT|
NVIDIA GeForce NOW 2.0.68|NVIDIA Corporation|%L%\NVIDIA Corporation\GeForceNOW\CEF|GeForceNOW.exe|%L%\NVIDIA Corporation\GeForceNOW|
Microsoft OneDrive|Microsoft Corporation|%L%\Microsoft\OneDrive\24.226|OneDriveSetup.exe|%L%\Microsoft\OneDrive|
Microsoft Teams classic|Microsoft Corporation|%L%\Microsoft\Teams\current|Teams.exe|%R%\Microsoft\Teams;%L%\Microsoft\Teams|
WinZip 28.0|Corel Corporation|%PF%\WinZip|WINZIP64.EXE|%L%\WinZip|HKCU\Software\Nico Mak Computing\WinZip
Ollama version 0.5.1|Ollama|%L%\Programs\Ollama|ollama app.exe|%L%\Ollama;%U%\.ollama|
LM Studio 0.3.5|LM Studio|%L%\Programs\LM Studio|LM Studio.exe|%R%\LM Studio;%U%\.lmstudio;%L%\lm-studio-updater|
";

struct Popular {
    name: &'static str,
    publisher: &'static str,
    dir: String,
    exe: &'static str,
    folders: Vec<String>,
    keys: Vec<(Hive, String)>,
}

fn all() -> Vec<Popular> {
    let full = |s: &str| {
        [("%PF86%", r"C:\Program Files (x86)"), ("%PF%", r"C:\Program Files"), ("%PD%", r"C:\ProgramData"), ("%LL%", r"C:\Users\Ana\AppData\LocalLow"), ("%L%", r"C:\Users\Ana\AppData\Local"), ("%R%", r"C:\Users\Ana\AppData\Roaming"), ("%U%", r"C:\Users\Ana")]
            .iter()
            .fold(s.to_string(), |s, (a, b)| s.replace(a, b))
    };
    let list = |s: &'static str| s.split(';').filter(|x| !x.is_empty());
    POPULARES
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let c: Vec<&'static str> = l.split('|').collect();
            assert_eq!(c.len(), 6, "{l}");
            let key = |k: &str| match k.split_once('\\').expect(l) {
                ("HKCU", rest) => (Hive::CurrentUser, rest.to_string()),
                ("HKLM", rest) => (Hive::LocalMachine, rest.to_string()),
                _ => panic!("{l}"),
            };
            Popular { name: c[0], publisher: c[1], dir: full(c[2]), exe: c[3], folders: list(c[4]).map(full).collect(), keys: list(c[5]).map(key).collect() }
        })
        .collect()
}

/// Un equipo con estos programas instalados.
fn pc(list: &[&Popular]) -> Engine {
    let (reg, fs) = (Arc::new(MemRegistry::new()), Arc::new(MemFs::new()));
    // Las carpetas de datos se crean al usarlo, no al instalarlo: la fecha no puede dar pistas.
    let day = std::cell::Cell::new(0u64);
    let when = || {
        day.set(day.get() + 1);
        SystemTime::UNIX_EPOCH + Duration::from_secs(day.get() * 86_400)
    };
    for x in list {
        let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}", x.name);
        for (n, v) in [("DisplayName", x.name.to_string()), ("Publisher", x.publisher.to_string()), ("InstallLocation", x.dir.clone()), ("DisplayIcon", format!(r"{}\{}", x.dir, x.exe)), ("UninstallString", format!(r#""{}\uninstall.exe""#, x.dir))] {
            reg.put(Hive::LocalMachine, &key, RegValue::sz(n, &v));
        }
        for f in [x.exe, "uninstall.exe"] {
            fs.add_file(&format!(r"{}\{f}", x.dir), 1 << 20, when());
        }
        for f in &x.folders {
            fs.add_file(&format!(r"{f}\ajustes.bin"), 1 << 20, when());
        }
        for (hive, k) in &x.keys {
            reg.put(*hive, k, RegValue::sz("Idioma", "es"));
        }
    }
    let dirs = KnownDirs::standard("Ana");
    Engine::new(Platform { reg, fs, sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true })
}

fn scan(e: &Engine, name: &str) -> ScanReport {
    let prog = e.programs().into_iter().find(|p| p.name == name).expect(name);
    e.scan(&prog, &e.prepare(&prog), ScanMode::Forced, &|_| {})
}

/// ¿Con qué confianza sale `place`, él solo o dentro de algo mayor?
fn found(r: &ScanReport, place: &Target) -> Option<Confidence> {
    r.items.iter().filter(|i| i.target == *place || super::covers(&i.target, place) || i.location().eq_ignore_ascii_case(&place.location())).map(|i| i.confidence).max()
}

fn places(x: &Popular) -> Vec<Target> {
    let folders = x.folders.iter().map(|f| Target::Path { path: f.clone(), is_dir: true });
    folders.chain(x.keys.iter().map(|(hive, path)| Target::RegKey { hive: *hive, path: path.clone() })).collect()
}

/// Los fallos de `check` en todos los programas, repartidos entre varios hilos.
fn each(all: &[Popular], check: &(dyn Fn(&Popular) -> Vec<String> + Sync)) -> Vec<String> {
    std::thread::scope(|s| {
        let parts: Vec<_> = all.chunks(all.len().div_ceil(8)).map(|part| s.spawn(move || part.iter().flat_map(check).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|t| t.join().unwrap()).collect()
    })
}

/// Lo suyo que no saldría marcado.
fn missing(x: &Popular, r: &ScanReport) -> Vec<String> {
    places(x).iter().map(|t| (t, found(r, t))).filter(|(_, c)| *c != Some(Confidence::High)).map(|(t, c)| format!("{}: {c:?} {}", x.name, t.location())).collect()
}

#[test]
fn cada_uno_con_todo_lo_suyo() {
    let all = all();
    let bad = each(&all, &|x| missing(x, &scan(&pc(&[x]), x.name)));
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Con todos instalados a la vez, nadie enseña nada de otro, ni siquiera como dudoso.
#[test]
fn nadie_se_lleva_nada_de_otro() {
    let all = all();
    let e = pc(&all.iter().collect::<Vec<_>>());
    let others = |x: &Popular| {
        let r = scan(&e, x.name);
        let mut bad = missing(x, &r);
        for y in all.iter().filter(|y| y.name != x.name) {
            for t in places(y).into_iter().chain([Target::Path { path: y.dir.clone(), is_dir: true }]) {
                if let Some(i) = r.items.iter().find(|i| i.target == t || super::covers(&i.target, &t)) {
                    bad.push(format!("{} se lleva ({:?}) {}, de {}", x.name, i.confidence, i.location(), y.name));
                }
            }
        }
        bad
    };
    let bad = each(&all, &others);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Dos versiones a la vez: cada una con la suya. Lo que no lleva versión es de las dos.
#[test]
fn dos_versiones_del_mismo() {
    let jet = |v: &'static str, name: &'static str| Popular { name, publisher: "JetBrains s.r.o.", dir: format!(r"C:\Program Files\JetBrains\PyCharm Community Edition {v}"), exe: "pycharm64.exe", folders: vec![format!(r"C:\Users\Ana\AppData\Roaming\JetBrains\PyCharmCE{v}")], keys: Vec::new() };
    let (a, b) = (jet("2024.2", "PyCharm Community Edition 2024.2.1"), jet("2024.3", "PyCharm Community Edition 2024.3"));
    let e = pc(&[&a, &b]);
    for (x, y) in [(&a, &b), (&b, &a)] {
        let r = scan(&e, x.name);
        assert_eq!(missing(x, &r), Vec::<String>::new());
        assert_eq!(found(&r, &places(y)[0]), None, "{}", y.name);
    }
    let py = |name: &'static str, dir: &str, v: &str| Popular { name, publisher: "Python Software Foundation", dir: format!(r"C:\Users\Ana\AppData\Local\Programs\Python\{dir}"), exe: "python.exe", folders: vec![r"C:\Users\Ana\AppData\Local\pip".into()], keys: vec![(Hive::CurrentUser, format!(r"Software\Python\PythonCore\{v}"))] };
    let (a, b) = (py("Python 3.11.9 (64-bit)", "Python311", "3.11"), py("Python 3.12.4 (64-bit)", "Python312", "3.12"));
    let r = scan(&pc(&[&a, &b]), a.name);
    let [pip, own] = &places(&a)[..] else { panic!() };
    assert_eq!((found(&r, pip), found(&r, own), found(&r, &places(&b)[1])), (None, Some(Confidence::High), None));
    assert_eq!(found(&scan(&pc(&[&a]), a.name), pip), Some(Confidence::High));
}

/// Dos programas distintos que guardan en el mismo sitio, o con el mismo nombre.
#[test]
fn lo_que_comparten_dos_programas() {
    let (local, roaming) = (r"C:\Users\Ana\AppData\Local", r"C:\Users\Ana\AppData\Roaming");
    let new = |name: &'static str, publisher: &'static str, dir: &str, folders: &[String], keys: &[&str]| Popular { name, publisher, dir: dir.into(), exe: "app.exe", folders: folders.to_vec(), keys: keys.iter().map(|k| (Hive::CurrentUser, k.to_string())).collect() };
    // El Python de Anaconda no sale en la lista de Windows: su versión no es la que se quita.
    let py = new("Python 3.12.4 (64-bit)", "Python Software Foundation", &format!(r"{local}\Programs\Python\Python312"), &[format!(r"{local}\pip")], &[r"Software\Python\PythonCore\3.12", r"Software\Python\PythonCore\3.11"]);
    let conda = new("Anaconda3 2024.02-1 (Python 3.11.7 64-bit)", "Anaconda, Inc.", r"C:\Users\Ana\anaconda3", &[], &[]);
    let see = |list: &[&Popular]| {
        let r = scan(&pc(list), list[0].name);
        places(list[0]).iter().map(|t| found(&r, t)).collect::<Vec<_>>()
    };
    let (high, medium) = (Some(Confidence::High), Some(Confidence::Medium));
    assert_eq!(see(&[&py]), [high, high, medium]);
    assert_eq!(see(&[&py, &conda]), [None, high, medium], "la caché de pip también es de Anaconda");
    // Y si las dos son la misma versión, lo dice la clave.
    let e = pc(&[&py, &conda]);
    e.p.reg.set_value(Hive::CurrentUser, r"Software\Python\PythonCore\3.12\InstallPath", &RegValue::sz("", r"C:\Users\Ana\anaconda3")).unwrap();
    assert_eq!(found(&scan(&e, py.name), &places(&py)[1]), None, "ahora apunta a la de Anaconda");

    let webex = new("Webex", "Cisco Systems, Inc", &format!(r"{local}\Programs\Cisco Spark"), &[format!(r"{local}\WebEx"), format!(r"{local}\CiscoSpark")], &[]);
    let meetings = new("Cisco Webex Meetings", "Cisco Webex LLC", r"C:\Program Files (x86)\Webex\Webex\Applications", &[], &[]);
    assert_eq!(see(&[&webex]), [medium, high], "por mucho que se llame igual");
    assert_eq!(see(&[&webex, &meetings]), [None, high]);

    // Lo que se instala con npm lo ha puesto el usuario.
    let node = new("Node.js", "Node.js Foundation", r"C:\Program Files\nodejs", &[format!(r"{roaming}\npm"), format!(r"{local}\npm-cache")], &[]);
    let nvm = new("NVM for Windows 1.1.12", "Ecor Ventures LLC", &format!(r"{roaming}\nvm"), &[], &[]);
    assert_eq!(see(&[&node]), [medium, high]);
    assert_eq!(see(&[&node, &nvm]), [None, None]);
}

/// WinSCP trae una carpeta `PuTTY`: con PuTTY instalado en su sitio, sigue siendo una pieza de WinSCP.
#[test]
fn una_pieza_que_se_llama_como_otro_programa() {
    let new = |name: &'static str, publisher: &'static str, dir: &str, exe: &'static str| Popular { name, publisher, dir: dir.into(), exe, folders: Vec::new(), keys: Vec::new() };
    let (scp, putty) = (new("WinSCP 6.3.5", "Martin Prikryl", r"C:\Program Files (x86)\WinSCP", "WinSCP.exe"), new("PuTTY release 0.81 (64-bit)", "Simon Tatham", r"C:\Program Files\PuTTY", "putty.exe"));
    let path = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\WinSCP.exe";
    let points = Target::RegKey { hive: Hive::LocalMachine, path: path.into() };
    let see = |e: &Engine| found(&scan(e, scp.name), &points);
    let e = pc(&[&scp, &putty]);
    e.p.fs.create_dir_all(r"C:\Program Files (x86)\WinSCP\PuTTY").unwrap();
    e.p.fs.write_file(r"C:\Program Files (x86)\WinSCP\PuTTY\putty.exe", b"x").unwrap();
    e.p.reg.set_value(Hive::LocalMachine, path, &RegValue::sz("", r"C:\Program Files (x86)\WinSCP\WinSCP.exe")).unwrap();
    assert_eq!(see(&e), Some(Confidence::High));
    // Si no se sabe dónde vive el otro, puede ser él.
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}", putty.name);
    for v in ["InstallLocation", "DisplayIcon", "UninstallString"] {
        e.p.reg.delete_value(Hive::LocalMachine, &key, v).unwrap();
    }
    e.p.reg.set_value(Hive::LocalMachine, &key, &RegValue::sz("UninstallString", "MsiExec.exe /X{0F2A1D3C-5B6E-4F70-8A9B-C0D1E2F30415}")).unwrap();
    assert_eq!(see(&e), Some(Confidence::High), "está en Archivos de programa");
    // Ni si lo que hay fuera es una carpeta vacía o la de un desinstalador: el de dentro puede ser él.
    e.p.fs.remove_file(r"C:\Program Files\PuTTY\putty.exe").unwrap();
    assert_eq!(see(&e), None, "ahí no hay ningún programa");
    e.p.fs.remove_dir_all(r"C:\Program Files\PuTTY").unwrap();
    assert_eq!(see(&e), None);
    e.p.reg.set_value(Hive::LocalMachine, &key, &RegValue::sz("UninstallString", r"C:\ProgramData\{0F2A1D3C-5B6E-4F70-8A9B-C0D1E2F30415}\setup.exe")).unwrap();
    e.p.fs.create_dir_all(r"C:\ProgramData\{0F2A1D3C-5B6E-4F70-8A9B-C0D1E2F30415}").unwrap();
    e.p.fs.write_file(r"C:\ProgramData\{0F2A1D3C-5B6E-4F70-8A9B-C0D1E2F30415}\setup.exe", b"x").unwrap();
    assert_eq!(see(&e), None, "el desinstalador guardado no es el programa");
}

/// Con dos versiones, una puede vivir en su sitio y la otra ser justo la de dentro.
#[test]
fn de_dos_versiones_una_puede_estar_dentro() {
    let new = |name: &'static str, dir: &str, exe: &'static str| Popular { name, publisher: "Casa", dir: dir.into(), exe, folders: Vec::new(), keys: Vec::new() };
    let x = new("Taller Grande", r"D:\Taller Grande", "taller.exe");
    let programs = r"C:\Users\Ana\AppData\Local\Programs\Python";
    let (old, late) = (new("Python 3.11.9 (64-bit)", &format!(r"{programs}\Python311"), "python.exe"), new("Python 3.12.4 (64-bit)", &format!(r"{programs}\Python312"), "python.exe"));
    let e = pc(&[&x, &old, &late]);
    e.p.fs.create_dir_all(r"D:\Taller Grande\Python").unwrap();
    e.p.fs.write_file(r"D:\Taller Grande\Python\python.exe", b"x").unwrap();
    e.p.fs.create_dir_all(&format!(r"{programs}\Launcher")).unwrap();
    e.p.fs.write_file(&format!(r"{programs}\Launcher\py.exe"), b"x").unwrap();
    // Como en la vida real: Python no dice dónde está.
    for v in [&old, &late] {
        for value in ["InstallLocation", "DisplayIcon", "UninstallString"] {
            e.p.reg.delete_value(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}", v.name), value).unwrap();
        }
        e.p.reg.set_value(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}", v.name), &RegValue::sz("UninstallString", r"C:\Users\Ana\AppData\Local\Package Cache\{1}\python.exe /uninstall")).unwrap();
    }
    let dir = Target::Path { path: x.dir.clone(), is_dir: true };
    assert_eq!(found(&scan(&e, x.name), &dir), Some(Confidence::High), "las dos están en su sitio: la de dentro es una pieza");
    e.p.fs.remove_dir_all(&format!(r"{programs}\Python311")).unwrap();
    assert_eq!(found(&scan(&e, x.name), &dir), None, "la que falta puede ser la de dentro");
}

/// `.claude` es de Claude Code, que no sale en la lista de Windows: no es de la app Claude.
#[test]
fn se_llama_igual_y_es_de_otro() {
    let x = Popular { name: "Claude", publisher: "Anthropic, PBC", dir: r"C:\Users\Ana\AppData\Local\AnthropicClaude".into(), exe: "claude.exe", folders: vec![r"C:\Users\Ana\.claude".into()], keys: Vec::new() };
    assert_eq!(found(&scan(&pc(&[&x]), x.name), &places(&x)[0]), None);
}

/// El SDK de Android lo usa también quien programa con otras cosas: se enseña, sin marcar.
#[test]
fn lo_que_usan_varios_no_se_marca() {
    let x = Popular { name: "Android Studio", publisher: "Google LLC", dir: r"C:\Program Files\Android\Android Studio".into(), exe: "studio64.exe", folders: vec![r"C:\Users\Ana\AppData\Local\Android".into(), r"C:\Users\Ana\.gradle".into()], keys: Vec::new() };
    let r = scan(&pc(&[&x]), x.name);
    for t in places(&x) {
        assert_eq!(found(&r, &t), Some(Confidence::Medium), "{}", t.location());
    }
}

/// Las partidas de un juego, donde casi todos: se enseñan como cosa del usuario.
#[test]
fn las_partidas_de_my_games() {
    let folders: Vec<String> = [r"Documents\My Games\Tierra Lejana", r"Saved Games\Tierra Lejana", r"Documents\My Games\Otro"].iter().map(|f| format!(r"C:\Users\Ana\{f}")).collect();
    let x = Popular { name: "Tierra Lejana", publisher: "Estudio Lejano", dir: r"D:\SteamLibrary\steamapps\common\Tierra Lejana".into(), exe: "juego.exe", folders, keys: Vec::new() };
    let r = scan(&pc(&[&x]), x.name);
    let mine: Vec<(String, Option<Personal>, bool)> = r.items.iter().filter(|i| i.location().contains(" Games")).map(|i| (i.location(), i.personal, i.selected)).collect();
    assert_eq!(mine, [(x.folders[0].clone(), Some(Personal::Documents), false), (x.folders[1].clone(), Some(Personal::SavedGames), false)]);
}
