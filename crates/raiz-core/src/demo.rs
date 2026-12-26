//! Plataforma de demostración: un Windows falso en memoria, con datos muy realistas.
//!
//! Sirve para la interfaz (capturas, probar con `--demo` sin riesgo) y para las pruebas de
//! extremo a extremo del buscador de restos. Contiene:
//!
//! * ruido del sistema que nunca se debe tocar (Windows, Microsoft, documentos del usuario...),
//! * 18 programas instalados con sus restos típicos (carpetas, registro, servicios, tareas,
//!   accesos directos, extensiones de shell, PATH...),
//! * rastros de uso (UserAssist), procesos en ejecución y aplicaciones de Microsoft Store.
//!
//! [`DemoSystem`] simula al desinstalador oficial: quita la carpeta de instalación y la clave
//! `Uninstall` y deja el resto, que es justo lo que Raíz tiene que encontrar.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, TimeZone, Utc};

use crate::mem::{MemFs, MemRegistry};
use crate::model::{DiskSpace, FileInfo, Hive, IconImage, ProcessInfo, RecycleBin, StoreApp};
use crate::platform::{FileSystem, KnownDirs, Platform, REG_NONE, RegValue, Registry, System};
use crate::winpath;

mod history;
mod junk;
mod orphans;
mod startup;

const KB: u64 = 1024;
const MB: u64 = 1024 * KB;
const GB: u64 = 1024 * MB;

const LM: Hive = Hive::LocalMachine;
const CU: Hive = Hive::CurrentUser;

const UNINSTALL: &str = r"Microsoft\Windows\CurrentVersion\Uninstall";
const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved";
const INSTALLER_UD: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData\S-1-5-18\Products";
const USER_ASSIST: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";

// ---------------------------------------------------------------- Utilidades puras

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> SystemTime {
    let dt: DateTime<Utc> = Utc.with_ymd_and_hms(y, mo, d, h, mi, s).single().expect("fecha válida");
    dt.into()
}

fn after(t: SystemTime, secs: u64) -> SystemTime {
    t + Duration::from_secs(secs)
}

/// FILETIME: intervalos de 100 ns desde 1601-01-01 UTC.
fn filetime(dt: DateTime<Utc>) -> u64 {
    let secs = dt.timestamp().max(0) as u64 + 11_644_473_600;
    secs * 10_000_000 + u64::from(dt.timestamp_subsec_nanos()) / 100
}

fn filetime_of(t: SystemTime) -> u64 {
    filetime(DateTime::<Utc>::from(t))
}

/// ROT13 solo sobre letras ASCII (así guarda Windows los nombres de UserAssist).
fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// GUID de Windows Installer empaquetado: `{AC76BA86-1033-1033-7760-BC15014EA700}` pasa a
/// `68AB67CA330133017706CB5110E47A00`.
fn pack_guid(guid: &str) -> String {
    let g = guid.trim_matches(|c| c == '{' || c == '}').to_uppercase();
    let parts: Vec<&str> = g.split('-').collect();
    let rev = |s: &str| s.chars().rev().collect::<String>();
    let swap = |s: &str| {
        s.as_bytes().chunks(2).map(|c| format!("{}{}", c[1] as char, c[0] as char)).collect::<String>()
    };
    format!("{}{}{}{}{}", rev(parts[0]), rev(parts[1]), rev(parts[2]), swap(parts[3]), swap(parts[4]))
}

fn utf16_nul(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect()
}

fn string_data(s: &str, out: &mut Vec<u8>) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&(units.len() as u16).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
}

/// Genera un `.lnk` mínimo (MS-SHLLINK): sin IDList, con LinkInfo (ruta local ANSI y Unicode)
/// y StringData en UTF-16.
fn build_lnk(target: &str, args: &str, workdir: &str, icon: &str, when: SystemTime) -> Vec<u8> {
    const HAS_LINK_INFO: u32 = 0x2;
    const HAS_WORKING_DIR: u32 = 0x10;
    const HAS_ARGUMENTS: u32 = 0x20;
    const HAS_ICON_LOCATION: u32 = 0x40;
    const IS_UNICODE: u32 = 0x80;

    let ft = filetime_of(when).to_le_bytes();
    let mut b = Vec::new();
    b.extend_from_slice(&0x4Cu32.to_le_bytes());
    b.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
    ]);
    let flags = HAS_LINK_INFO | HAS_WORKING_DIR | HAS_ARGUMENTS | HAS_ICON_LOCATION | IS_UNICODE;
    b.extend_from_slice(&flags.to_le_bytes());
    b.extend_from_slice(&0x20u32.to_le_bytes()); // FILE_ATTRIBUTE_ARCHIVE
    for _ in 0..3 {
        b.extend_from_slice(&ft); // creación, acceso, escritura
    }
    b.extend_from_slice(&0u32.to_le_bytes()); // tamaño del destino
    b.extend_from_slice(&0i32.to_le_bytes()); // índice de icono
    b.extend_from_slice(&1u32.to_le_bytes()); // SW_SHOWNORMAL
    b.extend_from_slice(&0u16.to_le_bytes()); // tecla rápida
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    debug_assert_eq!(b.len(), 0x4C);

    // LinkInfo
    let mut base_ansi: Vec<u8> = target.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect();
    base_ansi.push(0);
    let base_uni = utf16_nul(target);
    let mut vol = Vec::new();
    vol.extend_from_slice(&17u32.to_le_bytes()); // VolumeIDSize
    vol.extend_from_slice(&3u32.to_le_bytes()); // DRIVE_FIXED
    vol.extend_from_slice(&0x5E3A_91C7u32.to_le_bytes()); // número de serie
    vol.extend_from_slice(&0x10u32.to_le_bytes()); // desplazamiento de la etiqueta
    vol.push(0); // etiqueta vacía
    let header = 0x24usize;
    let vol_off = header;
    let base_off = vol_off + vol.len();
    let suffix_off = base_off + base_ansi.len();
    let base_u_off = suffix_off + 1;
    let suffix_u_off = base_u_off + base_uni.len();
    let total = suffix_u_off + 2;
    for v in [
        total as u32,
        header as u32,
        1, // VolumeIDAndLocalBasePath
        vol_off as u32,
        base_off as u32,
        0,
        suffix_off as u32,
        base_u_off as u32,
        suffix_u_off as u32,
    ] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&vol);
    b.extend_from_slice(&base_ansi);
    b.push(0);
    b.extend_from_slice(&base_uni);
    b.extend_from_slice(&[0, 0]);

    // StringData: carpeta de trabajo, argumentos, icono.
    string_data(workdir, &mut b);
    string_data(args, &mut b);
    string_data(icon, &mut b);
    b
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// XML de una tarea programada, en UTF-16 LE con BOM como los que guarda Windows.
fn build_task_xml(author: &str, uri: &str, command: &str, args: &str, logon: bool) -> Vec<u8> {
    let trigger = if logon {
        "<LogonTrigger><Enabled>true</Enabled></LogonTrigger>"
    } else {
        "<CalendarTrigger><StartBoundary>2025-01-01T09:00:00</StartBoundary><ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger>"
    };
    let args_xml = if args.is_empty() { String::new() } else { format!("<Arguments>{}</Arguments>", xml_escape(args)) };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
         <RegistrationInfo><Author>{}</Author><URI>{}</URI></RegistrationInfo>\r\n\
         <Triggers>{}</Triggers>\r\n\
         <Settings><Enabled>true</Enabled></Settings>\r\n\
         <Actions Context=\"Author\"><Exec><Command>{}</Command>{}</Exec></Actions>\r\n\
         </Task>\r\n",
        xml_escape(author),
        xml_escape(uri),
        trigger,
        xml_escape(command),
        args_xml
    );
    let mut out = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// Bytes sueltos que imitan la firma de cada tecnología de instalador.
fn marker_bytes(marker: &str) -> Vec<u8> {
    let mut v = b"MZ\x90\x00\x03\x00\x00\x00".to_vec();
    v.extend_from_slice(marker.as_bytes());
    v.resize(2048, 0);
    v
}

fn nsis_bytes() -> Vec<u8> {
    marker_bytes("Nullsoft Install System v3.08")
}

fn inno_bytes() -> Vec<u8> {
    marker_bytes("Inno Setup Setup Data (6.2.2)")
}

fn squirrel_bytes() -> Vec<u8> {
    marker_bytes("Squirrel.Windows Update.exe")
}

// ---------------------------------------------------------------- Constructor de datos

#[derive(Clone, Copy)]
enum Branch {
    Hklm64,
    Hklm32,
    Hkcu,
}

struct Entry<'a> {
    branch: Branch,
    key: &'a str,
    name: &'a str,
    publisher: &'a str,
    version: &'a str,
    location: &'a str,
    uninstall: &'a str,
    icon: &'a str,
    when: SystemTime,
    size_kb: u32,
    msi: bool,
}

/// Lo que sabe hacer el «desinstalador oficial» de cada programa.
#[derive(Clone, Default)]
struct Official {
    /// Ejecutables de desinstalación (rutas completas).
    uninstallers: Vec<String>,
    /// Fragmentos (en minúsculas) de la línea de comandos que identifican al programa.
    markers: Vec<String>,
    /// Carpetas que borra.
    dirs: Vec<String>,
    /// Subcarpetas directas de `dirs` que respeta (en minúsculas).
    keep: Vec<String>,
    /// Claves del registro que borra (Uninstall, App Paths, Installer...).
    keys: Vec<(Hive, String)>,
}

struct Ctx {
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
    d: KnownDirs,
}

impl Ctx {
    fn sz(&self, h: Hive, p: &str, n: &str, v: &str) {
        self.reg.put(h, p, RegValue::sz(n, v));
    }
    fn exp(&self, h: Hive, p: &str, n: &str, v: &str) {
        self.reg.put(h, p, RegValue::expand_sz(n, v));
    }
    fn dw(&self, h: Hive, p: &str, n: &str, v: u32) {
        self.reg.put(h, p, RegValue::dword(n, v));
    }
    fn none(&self, h: Hive, p: &str, n: &str) {
        self.reg.put(h, p, RegValue { name: n.into(), kind: REG_NONE, data: Vec::new() });
    }
    fn key(&self, h: Hive, p: &str) {
        self.reg.key(h, p);
    }

    fn dir(&self, p: &str, t: SystemTime) {
        self.fs.add_dir(p, t);
    }
    fn file(&self, p: &str, size: u64, t: SystemTime) {
        self.fs.add_file(p, size, t);
    }
    fn bytes(&self, p: &str, data: Vec<u8>, t: SystemTime) {
        self.fs.add_file_bytes(p, data, t);
    }
    fn text(&self, p: &str, s: &str, t: SystemTime) {
        self.fs.add_file_bytes(p, s.as_bytes().to_vec(), t);
    }

    /// Reparte `total` bytes entre los archivos según su peso relativo.
    fn bulk(&self, dir: &str, files: &[(&str, u32)], total: u64, t: SystemTime) {
        let weight: u64 = files.iter().map(|f| u64::from(f.1)).sum::<u64>().max(1);
        let mut left = total;
        for (i, (name, w)) in files.iter().enumerate() {
            let size = if i + 1 == files.len() { left } else { total * u64::from(*w) / weight };
            left = left.saturating_sub(size);
            self.file(&winpath::join(dir, name), size, t);
        }
    }

    fn lnk(&self, path: &str, target: &str, args: &str, workdir: &str, t: SystemTime) {
        self.bytes(path, build_lnk(target, args, workdir, target, t), t);
    }

    fn service(&self, name: &str, display: &str, image: &str, start: u32) {
        let p = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
        self.sz(LM, &p, "DisplayName", display);
        self.exp(LM, &p, "ImagePath", image);
        self.dw(LM, &p, "Start", start);
        self.dw(LM, &p, "Type", 16);
        self.sz(LM, &p, "ObjectName", "LocalSystem");
    }

    fn task(&self, name: &str, author: &str, command: &str, args: &str, logon: bool, t: SystemTime) {
        let path = format!(r"{}\Tasks{}", self.d.system32, name);
        self.bytes(&path, build_task_xml(author, name, command, args, logon), t);
    }

    /// Escribe la clave `Uninstall` y devuelve dónde quedó.
    fn uninstall(&self, e: &Entry) -> (Hive, String) {
        let (hive, base) = match e.branch {
            Branch::Hklm64 => (LM, format!(r"SOFTWARE\{UNINSTALL}")),
            Branch::Hklm32 => (LM, format!(r"SOFTWARE\WOW6432Node\{UNINSTALL}")),
            Branch::Hkcu => (CU, format!(r"Software\{UNINSTALL}")),
        };
        let p = format!(r"{base}\{}", e.key);
        self.sz(hive, &p, "DisplayName", e.name);
        self.sz(hive, &p, "Publisher", e.publisher);
        if !e.version.is_empty() {
            self.sz(hive, &p, "DisplayVersion", e.version);
        }
        if !e.location.is_empty() {
            self.sz(hive, &p, "InstallLocation", e.location);
        }
        self.sz(hive, &p, "UninstallString", e.uninstall);
        if !e.icon.is_empty() {
            self.sz(hive, &p, "DisplayIcon", e.icon);
        }
        self.sz(hive, &p, "InstallDate", &DateTime::<Utc>::from(e.when).format("%Y%m%d").to_string());
        if e.size_kb > 0 {
            self.dw(hive, &p, "EstimatedSize", e.size_kb);
        }
        if e.msi {
            self.dw(hive, &p, "WindowsInstaller", 1);
        }
        (hive, p)
    }

    /// `App Paths\<exe>` con la ruta del ejecutable.
    fn app_path(&self, exe_name: &str, exe: &str, dir: &str) -> (Hive, String) {
        let p = format!(r"{APP_PATHS}\{exe_name}");
        self.sz(LM, &p, "", exe);
        self.sz(LM, &p, "Path", dir);
        (LM, p)
    }

    /// Regla del cortafuegos que deja entrar conexiones (6 = TCP, 17 = UDP).
    fn firewall(&self, id: &str, name: &str, exe: &str, protocol: u8) {
        let data = format!("v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol={protocol}|Profile=Private|App={exe}|Name={name}|");
        self.sz(LM, crate::scan::FIREWALL, &format!("{{{id}}}"), &data);
    }

    /// Claves de Windows Installer de un producto MSI. Devuelve las que borra el desinstalador.
    fn msi_keys(&self, code: &str, name: &str, version: &str, location: &str, uninstall: &str) -> Vec<(Hive, String)> {
        let packed = pack_guid(code);
        let prod = format!(r"SOFTWARE\Classes\Installer\Products\{packed}");
        self.sz(LM, &prod, "ProductName", name);
        self.sz(LM, &prod, "PackageCode", &packed);
        self.dw(LM, &prod, "Language", 1033);
        self.dw(LM, &prod, "Version", 0x1400_0000);
        self.key(LM, &format!(r"{prod}\SourceList"));
        let ud = format!(r"{INSTALLER_UD}\{packed}");
        let props = format!(r"{ud}\InstallProperties");
        self.sz(LM, &props, "DisplayName", name);
        self.sz(LM, &props, "DisplayVersion", version);
        self.sz(LM, &props, "InstallLocation", location);
        self.sz(LM, &props, "UninstallString", uninstall);
        self.sz(LM, &props, "ProductID", code);
        vec![(LM, prod), (LM, ud)]
    }
}

fn off(_name: &str, uninstallers: &[&str], dirs: &[&str], keys: Vec<(Hive, String)>) -> Official {
    Official {
        uninstallers: uninstallers.iter().map(|s| s.to_string()).collect(),
        dirs: dirs.iter().map(|s| s.to_string()).collect(),
        keys,
        ..Default::default()
    }
}

// ---------------------------------------------------------------- Ruido del sistema

fn noise(c: &Ctx) {
    let d = &c.d;
    let t0 = at(2023, 9, 12, 8, 0, 0);
    let t1 = at(2024, 1, 20, 18, 30, 0);

    // Windows
    for (f, sz) in [
        ("notepad.exe", 201_216u64),
        ("kernel32.dll", 790_000),
        ("ntdll.dll", 2_100_000),
        ("cmd.exe", 289_792),
        ("svchost.exe", 55_320),
        ("spoolsv.exe", 807_000),
        ("msiexec.exe", 69_632),
        ("rundll32.exe", 71_168),
        ("SecurityHealthSystray.exe", 90_000),
    ] {
        c.file(&winpath::join(&d.system32, f), sz, t0);
    }
    c.file(&format!(r"{}\drivers\ntfs.sys", d.system32), 3_900_000, t0);
    c.file(&format!(r"{}\drivers\disk.sys", d.system32), 110_000, t0);
    c.text(&format!(r"{}\drivers\etc\hosts", d.system32), "# Copyright (c) Microsoft Corp.\r\n127.0.0.1 localhost\r\n", t0);
    c.file(&format!(r"{}\explorer.exe", d.windows), 4_800_000, t0);
    c.file(r"C:\Windows\SysWOW64\rundll32.exe", 61_000, t0);
    c.dir(r"C:\Windows\Installer", t0);
    c.dir(r"C:\Windows\Fonts", t0);
    c.dir(&format!(r"{}\Tasks\Microsoft\Windows", d.system32), t0);
    c.task(r"\Microsoft\Windows\UpdateOrchestrator\Schedule Scan", "Microsoft Corporation", r"%systemroot%\system32\usoclient.exe", "StartScan", false, t0);
    c.task(r"\Microsoft\Windows\Defrag\ScheduledDefrag", "Microsoft Corporation", r"%windir%\system32\defrag.exe", "-c -h -o -$", false, t0);
    c.task(r"\Microsoft\Windows\Windows Defender\Windows Defender Scheduled Scan", "Microsoft Corporation", r"%ProgramFiles%\Windows Defender\MpCmdRun.exe", "Scan -ScheduleJob", false, t0);

    // Archivos de programa de Microsoft
    c.file(&format!(r"{}\microsoft shared\ink\tipresx.dll", d.common_files), 120_000, t0);
    c.file(&format!(r"{}\microsoft shared\VC\msdia140.dll", d.common_files), 1_400_000, t0);
    c.file(&format!(r"{}\microsoft shared\ClickToRun\readme.txt", d.common_files), 2_000, t0);
    c.file(&format!(r"{}\Windows Defender\MpClient.dll", d.program_files), 1_100_000, t0);
    c.file(&format!(r"{}\Windows NT\Accessories\wordpad.exe", d.program_files), 5_600_000, t0);
    c.file(&format!(r"{}\Microsoft\Windows Defender\Platform\4.18.24090.11-0\MsMpEng.exe", d.program_data), 140_000, t0);
    c.file(&format!(r"{}\Internet Explorer\iexplore.exe", d.program_files), 810_000, t0);
    c.file(&format!(r"{}\Microsoft\Edge\Application\msedge.exe", d.program_files_x86), 4_700_000, t0);
    c.dir(&format!(r"{}\WindowsApps", d.program_files), t0);

    // Menú Inicio común
    let cs = &d.common_start_menu;
    c.dir(&format!(r"{cs}\Startup"), t0);
    c.dir(&format!(r"{cs}\Administrative Tools"), t0);
    c.text(&format!(r"{cs}\Administrative Tools\desktop.ini"), "[.ShellClassInfo]\r\nLocalizedResourceName=@shell32.dll,-21762\r\n", t0);
    c.lnk(&format!(r"{cs}\Accessories\Paint.lnk"), r"C:\Windows\System32\mspaint.exe", "", r"C:\Windows\System32", t0);
    c.text(&format!(r"{cs}\Accessories\desktop.ini"), "[.ShellClassInfo]\r\nLocalizedResourceName=@shell32.dll,-21761\r\n", t0);
    c.dir(&format!(r"{}\Microsoft\Windows\Start Menu", d.program_data), t0);
    c.dir(&format!(r"{}\Microsoft\Windows\Templates", d.program_data), t0);

    // Perfil del usuario
    let sm = &d.start_menu;
    c.dir(&format!(r"{sm}\Startup"), t1);
    c.lnk(&format!(r"{sm}\Windows PowerShell\Windows PowerShell.lnk"), r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "", &d.user_profile, t1);
    c.dir(&format!(r"{}\Microsoft\Windows\Recent", d.app_data), t1);
    c.dir(&format!(r"{}\Microsoft\Credentials", d.app_data), t1);
    c.file(&format!(r"{}\Microsoft\Windows\INetCache\index.dat", d.local_app_data), 32_768, t1);
    c.file(&format!(r"{}\Microsoft\OneDrive\OneDrive.exe", d.local_app_data), 2_900_000, t1);
    c.file(&format!(r"{}\Microsoft\Windows\Explorer\iconcache_256.db", d.local_app_data), 6_000_000, t1);
    c.file(&format!(r"{}\Microsoft\Edge\User Data\Default\History", d.local_app_data), 1_800_000, t1);
    c.file(&format!(r"{}\~DF4A3B2C.tmp", d.temp), 4_096, t1);
    c.fs.add_link(&format!(r"{}\Application Data", d.local_app_data), t1);

    // Documentos y escritorio
    c.file(&format!(r"{}\Facturas 2024.xlsx", d.documents), 48_230, at(2024, 12, 20, 11, 0, 0));
    c.file(&format!(r"{}\Contrato alquiler.pdf", d.documents), 412_000, at(2024, 3, 2, 9, 40, 0));
    c.file(&format!(r"{}\My Games\Age of Empires II\Savegame\partida1.aoe2record", d.documents), 2_300_000, at(2024, 8, 15, 22, 5, 0));
    c.file(&format!(r"{}\Foto vacaciones.jpg", d.desktop), 3_400_000, at(2025, 8, 20, 19, 0, 0));
    c.file(&format!(r"{}\Pictures\IMG_2041.jpg", d.user_profile), 4_100_000, at(2025, 8, 20, 19, 0, 0));
    c.dir(&d.downloads, t1);
    c.dir(&d.music, t1);
    c.dir(&d.videos, t1);

    // Registro: ejecución automática, servicios, clases, entorno
    c.exp(LM, RUN_KEY, "SecurityHealth", r"%windir%\system32\SecurityHealthSystray.exe");
    c.sz(
        CU,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        "OneDrive",
        &format!(r#""{}\Microsoft\OneDrive\OneDrive.exe" /background"#, d.local_app_data),
    );
    c.service("wuauserv", "Windows Update", r"%systemroot%\system32\svchost.exe -k netsvcs -p", 3);
    c.service("Spooler", "Cola de impresión", r"%SystemRoot%\System32\spoolsv.exe", 2);
    c.service("WinDefend", "Servicio antivirus de Microsoft Defender", r#""C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.24090.11-0\MsMpEng.exe""#, 2);

    let cl = r"SOFTWARE\Classes";
    c.sz(LM, &format!(r"{cl}\.txt"), "", "txtfile");
    c.sz(LM, &format!(r"{cl}\txtfile"), "", "Documento de texto");
    c.exp(LM, &format!(r"{cl}\txtfile\shell\open\command"), "", r"%SystemRoot%\system32\NOTEPAD.EXE %1");
    c.sz(LM, &format!(r"{cl}\.exe"), "", "exefile");
    c.sz(LM, &format!(r"{cl}\exefile"), "", "Aplicación");
    c.sz(LM, &format!(r"{cl}\exefile\shell\open\command"), "", r#""%1" %*"#);
    c.sz(LM, &format!(r"{cl}\.html"), "", "htmlfile");
    c.sz(LM, &format!(r"{cl}\.mp4"), "", "WMP11.AssocFile.MP4");
    c.sz(LM, &format!(r"{cl}\CLSID\{{00021401-0000-0000-C000-000000000046}}"), "", "Shell Link");
    c.exp(LM, &format!(r"{cl}\CLSID\{{00021401-0000-0000-C000-000000000046}}\InprocServer32"), "", r"%SystemRoot%\system32\windows.storage.dll");
    c.sz(LM, &format!(r"{cl}\CLSID\{{20D04FE0-3AEA-1069-A2D8-08002B30309D}}"), "", "Este equipo");
    c.sz(LM, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName", "Windows 11 Home");
    c.key(LM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall");
    c.key(LM, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall");
    c.key(CU, r"Software\Microsoft\Windows\CurrentVersion\Uninstall");
    c.key(CU, r"Software\Microsoft\Office");

    c.exp(
        LM,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        "Path",
        r"%SystemRoot%\system32;%SystemRoot%;%SystemRoot%\System32\Wbem;%SYSTEMROOT%\System32\WindowsPowerShell\v1.0\;C:\Program Files\nodejs\",
    );
    c.exp(CU, "Environment", "TEMP", r"%USERPROFILE%\AppData\Local\Temp");
    c.exp(CU, "Environment", "TMP", r"%USERPROFILE%\AppData\Local\Temp");
}

// ---------------------------------------------------------------- Programas

fn firefox(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 6, 11, 9, 14, 32);
    let t2 = after(t, 240);
    let d = &c.d;
    let dir = format!(r"{}\Mozilla Firefox", d.program_files);
    let exe = format!(r"{dir}\firefox.exe");
    let helper = format!(r"{dir}\uninstall\helper.exe");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[
            ("firefox.exe", 3),
            ("xul.dll", 160),
            ("mozglue.dll", 3),
            ("omni.ja", 40),
            ("browser\\omni.ja", 20),
            ("gmp-clearkey\\0.1\\clearkey.dll", 2),
            ("crashreporter.exe", 2),
            ("updater.exe", 2),
            ("default-browser-agent.exe", 2),
            ("nssckbi.dll", 3),
            ("freebl3.dll", 2),
            ("application.ini", 1),
            ("platform.ini", 1),
        ],
        250 * MB,
        t,
    );
    c.bytes(&helper, nsis_bytes(), t);
    c.text(&format!(r"{dir}\uninstall\shortcuts_log.ini"), "[STARTMENU]\r\nFirefox.lnk\r\n", t);

    // Perfil
    let prof_r = format!(r"{}\Mozilla\Firefox\Profiles\x1y2z3.default-release", d.app_data);
    c.text(&format!(r"{}\Mozilla\Firefox\profiles.ini", d.app_data), "[Profile0]\r\nName=default-release\r\nIsRelative=1\r\nPath=Profiles/x1y2z3.default-release\r\nDefault=1\r\n", t2);
    c.file(&format!(r"{prof_r}\places.sqlite"), 10 * MB, t2);
    c.file(&format!(r"{prof_r}\key4.db"), 288 * KB, t2);
    c.text(&format!(r"{prof_r}\prefs.js"), "// Mozilla User Preferences\r\nuser_pref(\"browser.startup.homepage\", \"https://www.mozilla.org/es-ES/\");\r\n", t2);
    c.dir(&format!(r"{}\Mozilla\Extensions", d.app_data), t2);
    let cache = format!(r"{}\Mozilla\Firefox\Profiles\x1y2z3.default-release\cache2", d.local_app_data);
    c.bulk(&format!(r"{cache}\entries"), &[("A1B2C3D4E5F60718", 1), ("0F9E8D7C6B5A4321", 1), ("5C4B3A29181706F5", 1)], 300 * MB, t2);

    // Registro
    c.dw(CU, r"Software\Mozilla\Firefox", "LauncherProcessState", 0);
    c.dw(CU, r"Software\Mozilla\Firefox\Launcher", &format!("{exe}|Browser"), 1);
    c.sz(CU, r"Software\Mozilla\Firefox\TaskBarIDs", &dir, "308046B0AF4A39CB");
    for (id, protocol) in [("7D3E1C5A-20B4-4F6C-9A57-1E8C5B2F6D90", 6), ("C41F9B27-6E83-4D0A-8B16-93A7D5E0F24B", 17)] {
        c.firewall(id, "Firefox", &format!(r"{dir}\firefox.exe"), protocol);
    }
    let main = r"SOFTWARE\Mozilla\Mozilla Firefox\128.0 (x64 es-ES)\Main";
    c.sz(LM, main, "Install Directory", &dir);
    c.sz(LM, main, "PathToExe", &exe);
    c.sz(LM, r"SOFTWARE\Mozilla\Mozilla Firefox\128.0 (x64 es-ES)\Uninstall", "Description", "Mozilla Firefox (x64 es-ES)");
    c.sz(LM, r"SOFTWARE\Mozilla\Mozilla Firefox", "CurrentVersion", "128.0 (x64 es-ES)");
    let smi = r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB";
    c.sz(LM, smi, "", "Firefox");
    c.sz(LM, &format!(r"{smi}\DefaultIcon"), "", &format!(r#""{exe}",0"#));
    c.sz(LM, &format!(r"{smi}\shell\open\command"), "", &format!(r#""{exe}""#));
    c.sz(LM, &format!(r"{smi}\Capabilities"), "ApplicationName", "Firefox");
    let html = r"SOFTWARE\Classes\FirefoxHTML-308046B0AF4A39CB";
    c.sz(LM, html, "", "Firefox HTML Document");
    c.sz(LM, &format!(r"{html}\DefaultIcon"), "", &format!(r#""{exe}",1"#));
    c.sz(LM, &format!(r"{html}\shell\open\command"), "", &format!(r#""{exe}" -osint -url "%1""#));
    let url = r"SOFTWARE\Classes\FirefoxURL-308046B0AF4A39CB";
    c.sz(LM, url, "", "Firefox URL");
    c.sz(LM, &format!(r"{url}\shell\open\command"), "", &format!(r#""{exe}" -osint -url "%1""#));
    c.none(LM, r"SOFTWARE\Classes\.html\OpenWithProgids", "FirefoxHTML-308046B0AF4A39CB");
    let ap = c.app_path("firefox.exe", &exe, &dir);

    // Accesos directos y tarea
    c.lnk(&format!(r"{}\Firefox.lnk", d.common_start_menu), &exe, "", &dir, t2);
    c.lnk(&format!(r"{}\Firefox.lnk", d.public_desktop), &exe, "", &dir, t2);
    c.task(
        r"\Mozilla\Firefox Default Browser Agent 308046B0AF4A39CB",
        "Mozilla",
        &format!(r"{dir}\default-browser-agent.exe"),
        "do-task \"308046B0AF4A39CB\"",
        false,
        t2,
    );

    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "Mozilla Firefox 128.0 (x64 es-ES)",
        name: "Mozilla Firefox (x64 es-ES)",
        publisher: "Mozilla",
        version: "128.0",
        location: &dir,
        uninstall: &format!(r#""{helper}""#),
        icon: &format!("{exe},0"),
        when: t,
        size_kb: 256_000,
        msi: false,
    });
    out.push(off("Mozilla Firefox", &[&helper], &[&dir], vec![un, ap]));
}

fn maintenance_service(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 6, 11, 9, 14, 35);
    let dir = format!(r"{}\Mozilla Maintenance Service", c.d.program_files_x86);
    let exe = format!(r"{dir}\maintenanceservice.exe");
    let uninst = format!(r"{dir}\uninstall.exe");
    c.dir(&dir, t);
    c.bulk(&dir, &[("maintenanceservice.exe", 5), ("maintenanceservice_installer.exe", 3), ("logs\\maintenanceservice.log", 1)], 700 * KB, t);
    c.bytes(&uninst, nsis_bytes(), t);
    c.service("MozillaMaintenance", "Mozilla Maintenance Service", &format!(r#""{exe}""#), 3);
    c.dw(LM, r"SOFTWARE\Mozilla\MaintenanceService\308046B0AF4A39CB", "Attempted", 1);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: "MozillaMaintenanceService",
        name: "Mozilla Maintenance Service",
        publisher: "Mozilla",
        version: "128.0",
        location: &dir,
        uninstall: &format!(r#""{uninst}""#),
        icon: &exe,
        when: t,
        size_kb: 330,
        msi: false,
    });
    out.push(off("Mozilla Maintenance Service", &[&uninst], &[&dir], vec![un]));
}

fn vscode(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 2, 3, 18, 42, 10);
    let t2 = after(t, 360);
    let d = &c.d;
    let dir = format!(r"{}\Programs\Microsoft VS Code", d.local_app_data);
    let exe = format!(r"{dir}\Code.exe");
    let uninst = format!(r"{dir}\unins000.exe");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[
            ("Code.exe", 160),
            ("ffmpeg.dll", 3),
            ("libEGL.dll", 1),
            ("resources\\app\\node_modules.asar", 90),
            ("resources\\app\\out\\main.js", 6),
            ("resources\\app\\package.json", 1),
            ("locales\\es.pak", 2),
            ("bin\\code.cmd", 1),
            ("bin\\code", 1),
            ("unins000.dat", 1),
        ],
        350 * MB,
        t,
    );
    c.bytes(&uninst, inno_bytes(), t);

    c.text(&format!(r"{}\Code\User\settings.json", d.app_data), "{\r\n    \"editor.fontSize\": 14,\r\n    \"workbench.colorTheme\": \"Default Dark Modern\"\r\n}\r\n", t2);
    c.bulk(&format!(r"{}\Code\Cache\Cache_Data", d.app_data), &[("data_0", 1), ("data_1", 4), ("data_2", 12), ("data_3", 20)], 120 * MB, t2);
    let ext = format!(r"{}\.vscode\extensions", d.user_profile);
    c.text(&format!(r"{ext}\extensions.json"), "[]", t2);
    c.bulk(&format!(r"{ext}\ms-python.python-2024.12.3-win32-x64"), &[("package.json", 1), ("out\\extension.js", 40), ("python-env-tools\\bin\\pet.exe", 20)], 140 * MB, t2);
    c.bulk(&format!(r"{ext}\ms-vscode.cpptools-1.22.11-win32-x64"), &[("package.json", 1), ("bin\\cpptools.exe", 60)], 180 * MB, t2);
    c.bulk(&format!(r"{ext}\rust-lang.rust-analyzer-0.3.2180-win32-x64"), &[("package.json", 1), ("server\\rust-analyzer.exe", 30)], 80 * MB, t2);

    let cl = r"Software\Classes";
    let json = format!(r"{cl}\VSCode.json");
    c.sz(CU, &json, "", "JSON Source File");
    c.sz(CU, &format!(r"{json}\DefaultIcon"), "", &format!("{exe},0"));
    c.sz(CU, &format!(r"{json}\shell\open\command"), "", &format!(r#""{exe}" "%1""#));
    c.none(CU, &format!(r"{cl}\.json\OpenWithProgids"), "VSCode.json");
    let star = format!(r"{cl}\*\shell\VSCode");
    c.sz(CU, &star, "", "Open w&ith Code");
    c.sz(CU, &star, "Icon", &exe);
    c.sz(CU, &format!(r"{star}\command"), "", &format!(r#""{exe}" "%1""#));
    let dr = format!(r"{cl}\Directory\shell\VSCode");
    c.sz(CU, &dr, "", "Open w&ith Code");
    c.sz(CU, &format!(r"{dr}\command"), "", &format!(r#""{exe}" "%V""#));
    let bg = format!(r"{cl}\Directory\Background\shell\VSCode");
    c.sz(CU, &bg, "", "Open w&ith Code");
    c.sz(CU, &format!(r"{bg}\command"), "", &format!(r#""{exe}" "%V""#));
    c.exp(
        CU,
        "Environment",
        "Path",
        &format!(r"%USERPROFILE%\AppData\Local\Microsoft\WindowsApps;{dir}\bin;{}\npm", d.app_data),
    );

    c.lnk(&format!(r"{}\Visual Studio Code\Visual Studio Code.lnk", d.start_menu), &exe, "", &dir, t2);

    let un = c.uninstall(&Entry {
        branch: Branch::Hkcu,
        key: "{771FD6B0-FA20-440A-A002-3B3BAC16DC50}_is1",
        name: "Microsoft Visual Studio Code (User)",
        publisher: "Microsoft Corporation",
        version: "1.95.3",
        location: &dir,
        uninstall: &format!(r#""{uninst}""#),
        icon: &exe,
        when: t,
        size_kb: 358_400,
        msi: false,
    });
    out.push(off("Visual Studio Code", &[&uninst], &[&dir], vec![un]));
}

fn steam(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 11, 20, 20, 5, 44);
    let t2 = after(t, 420);
    let d = &c.d;
    let dir = format!(r"{}\Steam", d.program_files_x86);
    let exe = format!(r"{dir}\steam.exe");
    let uninst = format!(r"{dir}\uninstall.exe");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[
            ("steam.exe", 4),
            ("steamclient.dll", 20),
            ("steamclient64.dll", 25),
            ("bin\\cef\\cef.win7x64\\libcef.dll", 150),
            ("package\\steam_client_win32.zip", 100),
            ("config\\config.vdf", 1),
            ("logs\\bootstrap_log.txt", 1),
        ],
        410 * MB,
        t,
    );
    c.bytes(&uninst, nsis_bytes(), t);
    c.dir(&format!(r"{dir}\steamapps\common"), t);

    let svc_dir = format!(r"{}\Steam", d.common_files_x86);
    c.bulk(&svc_dir, &[("steamservice.exe", 3), ("SteamService.dll", 2)], 5 * MB, t2);
    c.service("Steam Client Service", "Steam Client Service", &format!(r#""{svc_dir}\steamservice.exe" /RunAsService"#), 3);

    c.sz(CU, r"Software\Valve\Steam", "SteamPath", "c:/program files (x86)/steam");
    c.sz(CU, r"Software\Valve\Steam", "SteamExe", "c:/program files (x86)/steam/steam.exe");
    c.sz(CU, r"Software\Valve\Steam", "AutoLoginUser", "ana_gamer");
    c.sz(LM, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath", &dir);
    c.sz(CU, r"Software\Microsoft\Windows\CurrentVersion\Run", "Steam", &format!(r#""{exe}" -silent"#));
    let sc = r"SOFTWARE\Classes\steam";
    c.sz(LM, sc, "", "URL:steam protocol");
    c.sz(LM, sc, "URL Protocol", "");
    c.sz(LM, &format!(r"{sc}\DefaultIcon"), "", &exe);
    c.sz(LM, &format!(r"{sc}\Shell\Open\Command"), "", &format!(r#""{exe}" -- "%1""#));
    c.bulk(&format!(r"{}\Steam\htmlcache", d.local_app_data), &[("Cache\\Cache_Data\\data_1", 1), ("Cache\\Cache_Data\\data_2", 1)], 85 * MB, t2);
    c.lnk(&format!(r"{}\Steam\Steam.lnk", d.common_start_menu), &exe, "", &dir, t2);

    let un = c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: "Steam",
        name: "Steam",
        publisher: "Valve Corporation",
        version: "",
        location: "",
        uninstall: &format!(r#""{uninst}""#),
        icon: &exe,
        when: t,
        size_kb: 0,
        msi: false,
    });
    let mut o = off("Steam", &[&uninst], &[&dir], vec![un]);
    o.keep.push("steamapps".into());
    out.push(o);
}

fn hollow_grove(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 1, 8, 21, 31, 9);
    let t2 = after(t, 600);
    let d = &c.d;
    let steam = format!(r"{}\Steam", d.program_files_x86);
    let dir = format!(r"{steam}\steamapps\common\Hollow Grove");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[
            ("HollowGrove.exe", 40),
            ("UnityPlayer.dll", 30),
            ("HollowGrove_Data\\data.pak", 5_000),
            ("HollowGrove_Data\\sharedassets0.assets", 700),
            ("HollowGrove_Data\\globalgamemanagers", 4),
        ],
        6 * GB,
        t,
    );
    let ico = format!(r"{steam}\steam\games\e1f4c0b8a3d27690.ico");
    c.file(&ico, 17_000, t);
    let saves = format!(r"{}\Moonfern Studio\Hollow Grove\saves", d.local_low);
    c.file(&format!(r"{saves}\slot1.sav"), 1_800_000, t2);
    c.file(&format!(r"{saves}\slot2.sav"), 1_900_000, after(t2, 86_400));
    c.text(&format!(r"{}\Moonfern Studio\Hollow Grove\Player.log", d.local_low), "Initialize engine version: 2022.3.12f1\r\n", t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "Steam App 1234560",
        name: "Hollow Grove",
        publisher: "Moonfern Studio",
        version: "",
        location: &dir,
        uninstall: &format!(r#""{steam}\steam.exe" steam://uninstall/1234560"#),
        icon: &ico,
        when: t,
        size_kb: 0,
        msi: false,
    });
    let mut o = off("Hollow Grove", &[], &[&dir], vec![un]);
    o.markers.push("steam://uninstall/1234560".into());
    out.push(o);
}

fn seven_zip(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 9, 14, 11, 2, 50);
    let d = &c.d;
    let dir = format!(r"{}\7-Zip", d.program_files);
    let uninst = format!(r"{dir}\Uninstall.exe");
    let dll = format!(r"{dir}\7-zip.dll");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[("7z.exe", 5), ("7zFM.exe", 8), ("7zG.exe", 6), ("7z.dll", 16), ("7-zip.dll", 10), ("Lang\\es.txt", 1), ("7-zip.chm", 3)],
        5 * MB,
        t,
    );
    c.bytes(&uninst, nsis_bytes(), t);
    let clsid = "{23170F69-40C1-278A-1000-000100020000}";
    let ck = format!(r"SOFTWARE\Classes\CLSID\{clsid}");
    c.sz(LM, &ck, "", "7-Zip Shell Extension");
    c.sz(LM, &format!(r"{ck}\InprocServer32"), "", &dll);
    c.sz(LM, &format!(r"{ck}\InprocServer32"), "ThreadingModel", "Apartment");
    c.sz(LM, r"SOFTWARE\Classes\*\shellex\ContextMenuHandlers\7-Zip", "", clsid);
    c.sz(LM, r"SOFTWARE\Classes\Directory\shellex\ContextMenuHandlers\7-Zip", "", clsid);
    c.sz(LM, APPROVED, clsid, "7-Zip Shell Extension");
    c.sz(LM, r"SOFTWARE\Classes\.7z", "", "7-Zip.7z");
    c.sz(LM, r"SOFTWARE\Classes\7-Zip.7z\DefaultIcon", "", &format!(r"{dir}\7z.dll,0"));
    c.sz(LM, r"SOFTWARE\7-Zip", "Path64", &dir);
    c.sz(CU, r"Software\7-Zip", "Lang", "es");
    c.dw(CU, r"Software\7-Zip\Options", "ContextMenu", 0x0000_0100);
    let ap = c.app_path("7zFM.exe", &format!(r"{dir}\7zFM.exe"), &dir);
    c.lnk(&format!(r"{}\7-Zip\7-Zip File Manager.lnk", d.common_start_menu), &format!(r"{dir}\7zFM.exe"), "", &dir, after(t, 20));
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "7-Zip",
        name: "7-Zip 24.08 (x64)",
        publisher: "Igor Pavlov",
        version: "24.08",
        location: &format!(r"{dir}\"),
        uninstall: &format!(r#""{uninst}""#),
        icon: &format!(r"{dir}\7zFM.exe"),
        when: t,
        size_kb: 5_400,
        msi: false,
    });
    out.push(off("7-Zip", &[&uninst], &[&dir], vec![un, ap]));
}

fn vlc(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 9, 14, 11, 20, 15);
    let t2 = after(t, 300);
    let d = &c.d;
    let dir = format!(r"{}\VideoLAN\VLC", d.program_files);
    let exe = format!(r"{dir}\vlc.exe");
    let uninst = format!(r"{dir}\uninstall.exe");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[
            ("vlc.exe", 2),
            ("libvlc.dll", 3),
            ("libvlccore.dll", 20),
            ("plugins\\codec\\libavcodec_plugin.dll", 40),
            ("plugins\\video_output\\libdirect3d11_plugin.dll", 4),
            ("lua\\playlist\\youtube.luac", 1),
            ("locale\\es\\LC_MESSAGES\\vlc.mo", 1),
        ],
        110 * MB,
        t,
    );
    c.bytes(&uninst, nsis_bytes(), t);
    c.text(&format!(r"{}\vlc\vlcrc", d.app_data), "[core]\r\nintf=qt\r\n", t2);
    c.text(&format!(r"{}\vlc\vlc-qt-interface.ini", d.app_data), "[General]\r\nrecentplay=true\r\n", t2);
    for (ext, prog) in [("mp4", "VLC.mp4"), ("mkv", "VLC.mkv")] {
        let pk = format!(r"SOFTWARE\Classes\{prog}");
        c.sz(LM, &pk, "", &format!("Archivo VLC (.{ext})"));
        c.sz(LM, &format!(r"{pk}\DefaultIcon"), "", &format!(r"{dir}\vlc.exe,0"));
        c.sz(LM, &format!(r"{pk}\shell\Open\command"), "", &format!(r#""{exe}" --started-from-file "%1""#));
        c.none(LM, &format!(r"SOFTWARE\Classes\.{ext}\OpenWithProgids"), prog);
    }
    c.sz(LM, r"SOFTWARE\VideoLAN\VLC", "InstallDir", &dir);
    c.sz(LM, r"SOFTWARE\VideoLAN\VLC", "Version", "3.0.21");
    let ap = c.app_path("vlc.exe", &exe, &dir);
    // Lo que Windows apunta aparte y el desinstalador no toca.
    c.sz(CU, r"Software\Microsoft\DirectX\UserGpuPreferences", &exe, "GpuPreference=2;");
    c.sz(CU, r"Control Panel\NotifyIconSettings\1372646215931423401", "ExecutablePath", r"{6D809377-6AF0-444B-8957-A3773F02200E}\VideoLAN\VLC\vlc.exe");
    let crash = format!(r"{}\Microsoft\Windows\WER\ReportArchive\AppCrash_vlc.exe_5d0c1a7e", d.program_data);
    c.text(&format!(r"{crash}\Report.wer"), &format!("Version=1\r\nEventType=APPCRASH\r\nAppPath={exe}\r\n"), t2);
    c.lnk(&format!(r"{}\VideoLAN\VLC media player.lnk", d.common_start_menu), &exe, "", &dir, t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "VLC media player",
        name: "VLC media player",
        publisher: "VideoLAN",
        version: "3.0.21",
        location: &dir,
        uninstall: &format!(r#""{uninst}""#),
        icon: &exe,
        when: t,
        size_kb: 112_640,
        msi: false,
    });
    out.push(off("VLC media player", &[&uninst], &[&dir], vec![un, ap]));
}

fn spotify(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 4, 22, 19, 11, 3);
    let t2 = after(t, 480);
    let d = &c.d;
    let dir = format!(r"{}\Spotify", d.app_data);
    let exe = format!(r"{dir}\Spotify.exe");
    c.dir(&dir, t);
    c.bulk(&dir, &[("Spotify.exe", 90), ("libcef.dll", 120), ("Apps\\xpui.spa", 20), ("locales\\es.pak", 2), ("Spotify.dll", 40)], 280 * MB, t);
    let storage = format!(r"{}\Spotify\Storage", d.local_app_data);
    let files: Vec<(String, u32)> = (0..12).map(|i| (format!("{:02x}\\spotify-{i:02}.file", i * 7), 1)).collect();
    let refs: Vec<(&str, u32)> = files.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    c.bulk(&storage, &refs, 1200 * MB, t2);
    c.text(&format!(r"{}\Spotify\Data\prefs", d.local_app_data), "audio.volume=0.8\r\n", t2);
    c.sz(CU, r"Software\Microsoft\Windows\CurrentVersion\Run", "Spotify", &format!(r#""{exe}" --autostart --minimized"#));
    let sp = r"Software\Classes\spotify";
    c.sz(CU, sp, "", "URL:spotify");
    c.sz(CU, sp, "URL Protocol", "");
    c.sz(CU, &format!(r"{sp}\shell\open\command"), "", &format!(r#""{exe}" --protocol-uri="%1""#));
    c.lnk(&format!(r"{}\Spotify.lnk", d.start_menu), &exe, "", &dir, t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hkcu,
        key: "Spotify",
        name: "Spotify",
        publisher: "Spotify AB",
        version: "1.2.52.442",
        location: &dir,
        uninstall: &format!(r#""{exe}" /uninstall"#),
        icon: &format!("{exe},0"),
        when: t,
        size_kb: 286_720,
        msi: false,
    });
    out.push(off("Spotify", &[&exe], &[&dir], vec![un]));
}

fn discord(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 3, 2, 17, 25, 41);
    let t2 = after(t, 300);
    let d = &c.d;
    let dir = format!(r"{}\Discord", d.local_app_data);
    let update = format!(r"{dir}\Update.exe");
    let app = format!(r"{dir}\app-1.0.9163");
    c.dir(&dir, t);
    c.bytes(&update, squirrel_bytes(), t);
    c.file(&format!(r"{dir}\app.ico"), 100_000, t);
    c.bulk(
        &app,
        &[("Discord.exe", 160), ("resources\\app.asar", 40), ("ffmpeg.dll", 3), ("libGLESv2.dll", 8), ("locales\\es.pak", 2), ("modules\\discord_desktop_core-1\\index.js", 1)],
        380 * MB,
        t,
    );
    c.file(&format!(r"{dir}\packages\discord-1.0.9163-full.nupkg"), 100 * MB, t);
    c.text(&format!(r"{dir}\packages\RELEASES"), "ABCDEF0123456789 discord-1.0.9163-full.nupkg 104857600\r\n", t);
    c.bulk(&format!(r"{}\discord\Cache\Cache_Data", d.app_data), &[("data_0", 1), ("data_1", 5), ("data_2", 20), ("data_3", 40)], 500 * MB, t2);
    c.text(&format!(r"{}\discord\settings.json", d.app_data), "{\"IS_MAXIMIZED\":false,\"SKIP_HOST_UPDATE\":true}", t2);
    c.dir(&format!(r"{}\discord\Local Storage\leveldb", d.app_data), t2);
    let cmd = format!(r"{update} --processStart Discord.exe");
    c.sz(CU, r"Software\Microsoft\Windows\CurrentVersion\Run", "Discord", &cmd);
    let dc = r"Software\Classes\Discord";
    c.sz(CU, dc, "", "URL:Discord Protocol");
    c.sz(CU, dc, "URL Protocol", "");
    c.sz(CU, &format!(r"{dc}\shell\open\command"), "", &format!(r#""{update}" --processStart Discord.exe --process-start-args "--url -- \"%1\"""#));
    c.lnk(&format!(r"{}\Discord Inc\Discord.lnk", d.start_menu), &update, "--processStart Discord.exe", &dir, t2);
    c.lnk(&format!(r"{}\Discord.lnk", d.desktop), &update, "--processStart Discord.exe", &dir, t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hkcu,
        key: "Discord",
        name: "Discord",
        publisher: "Discord Inc.",
        version: "1.0.9163",
        location: &dir,
        uninstall: &format!(r#""{update}" --uninstall"#),
        icon: &format!(r"{dir}\app.ico"),
        when: t,
        size_kb: 389_120,
        msi: false,
    });
    out.push(off("Discord", &[&update], &[&dir], vec![un]));
}

fn zoom(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 10, 18, 10, 3, 27);
    let t2 = after(t, 240);
    let d = &c.d;
    let root = format!(r"{}\Zoom", d.app_data);
    let bin = format!(r"{root}\bin");
    let un_dir = format!(r"{root}\uninstall");
    let installer = format!(r"{un_dir}\Installer.exe");
    c.dir(&bin, t);
    c.bulk(&bin, &[("Zoom.exe", 30), ("zCrashReport64.exe", 4), ("zWebview2Agent.exe", 6), ("Qt6Core.dll", 60), ("aomhost64.exe", 8)], 140 * MB, t);
    c.bytes(&installer, marker_bytes("Zoom Installer"), t);
    c.text(&format!(r"{root}\data\zoomus.enc.db"), "SQLite format 3", t2);
    c.file(&format!(r"{root}\data\Cache\img.dat"), 22 * MB, t2);
    c.sz(CU, r"Software\Zoom\ZoomMeetings\General", "KeepSignedIn", "1");
    c.sz(CU, r"Software\Zoom", "InstallPath", &bin);
    c.lnk(&format!(r"{}\Zoom\Zoom Workplace.lnk", d.start_menu), &format!(r"{bin}\Zoom.exe"), "", &bin, t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hkcu,
        key: "ZoomUMX",
        name: "Zoom Workplace",
        publisher: "Zoom Video Communications, Inc.",
        version: "6.1.11.41000",
        location: &bin,
        uninstall: &format!(r#""{installer}" /uninstall"#),
        icon: &format!(r"{bin}\Zoom.exe"),
        when: t,
        size_kb: 143_360,
        msi: false,
    });
    out.push(off("Zoom Workplace", &[&installer], &[&bin, &un_dir], vec![un]));
}

fn nvidia(c: &Ctx, out: &mut Vec<Official>) {
    let d = &c.d;
    let vendor = format!(r"{}\NVIDIA Corporation", d.program_files);
    let t_drv = at(2024, 12, 5, 14, 2, 31);
    let t_gfe = at(2024, 12, 5, 14, 10, 0);
    let nvi2 = format!(r"{vendor}\Installer2\InstallerCore\NVI2.DLL");
    c.file(&nvi2, 3_000_000, t_drv);

    // Controlador
    let drv = format!(r"{vendor}\Display.Driver");
    c.bulk(&drv, &[("nvlddmkm.sys", 80), ("nvapi64.dll", 40), ("nvcuda.dll", 60), ("nvoglv64.dll", 70), ("NvTelemetry.dll", 2)], 600 * MB, t_drv);
    let nvc = format!(r"{vendor}\NvContainer");
    c.bulk(&nvc, &[("nvcontainer.exe", 5), ("plugins\\LocalSystem\\DisplayDriverRAS\\DisplayDriverRAS.dll", 2)], 8 * MB, t_drv);
    c.service(
        "NvContainerLocalSystem",
        "NVIDIA LocalSystem Container",
        &format!(r#""{nvc}\nvcontainer.exe" -s NvContainerLocalSystem -f "C:\ProgramData\NVIDIA\NvContainerLocalSystem.log" -d "{nvc}\plugins\LocalSystem" -r -l 3 -p 30000 -c"#),
        2,
    );
    c.file(&format!(r"{}\NVIDIA Corporation\Drs\nvdrsdb0.bin", d.program_data), 600_000, t_drv);
    c.dw(LM, r"SOFTWARE\NVIDIA Corporation\Global\NVTweak", "NvCplPhysxAuto", 1);
    let un_drv = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}_Display.Driver",
        name: "NVIDIA Graphics Driver 560.94",
        publisher: "NVIDIA Corporation",
        version: "560.94",
        location: &drv,
        uninstall: &format!(r#"RunDll32 "{nvi2}",UninstallPackage Display.Driver"#),
        icon: "",
        when: t_drv,
        size_kb: 614_400,
        msi: false,
    });
    let mut o = off("NVIDIA Graphics Driver", &[], &[&drv], vec![un_drv]);
    o.markers.push("uninstallpackage display.driver".into());
    out.push(o);

    // GeForce Experience
    let gfe = format!(r"{vendor}\NVIDIA GeForce Experience");
    c.bulk(&gfe, &[("NVIDIA GeForce Experience.exe", 30), ("libcef.dll", 120), ("resources\\app.asar", 80), ("locales\\es.pak", 2)], 310 * MB, t_gfe);
    let t2 = after(t_gfe, 400);
    c.bulk(&format!(r"{}\NVIDIA Corporation\NVIDIA GeForce Experience\CefCache", d.local_app_data), &[("Cache\\data_1", 1), ("Cache\\data_2", 3)], 40 * MB, t2);
    c.dw(LM, r"SOFTWARE\NVIDIA Corporation\Global\GFExperience", "FirstRun", 0);
    c.dw(CU, r"Software\NVIDIA Corporation\Global\GFExperience", "NotificationsEnabled", 1);
    let un_gfe = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "NVIDIA GeForce Experience 3.28.0.417",
        name: "NVIDIA GeForce Experience 3.28",
        publisher: "NVIDIA Corporation",
        version: "3.28.0.417",
        location: &gfe,
        uninstall: &format!(r#"RunDll32 "{nvi2}",UninstallPackage NvApp"#),
        icon: "",
        when: t_gfe,
        size_kb: 317_440,
        msi: false,
    });
    let mut o = off("NVIDIA GeForce Experience", &[], &[&gfe], vec![un_gfe]);
    o.markers.push("uninstallpackage nvapp".into());
    out.push(o);
}

fn vc_redist(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 12, 5, 14, 0, 5);
    let guid = "{5af95fd8-a22e-458f-acee-c61bd787178e}";
    let dir = format!(r"{}\Package Cache\{guid}", c.d.program_data);
    let exe = format!(r"{dir}\VC_redist.x64.exe");
    c.file(&exe, 25 * MB, t);
    c.sz(LM, r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64", "Version", "v14.40.33810.00");
    c.dw(LM, r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64", "Installed", 1);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: guid,
        name: "Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810",
        publisher: "Microsoft Corporation",
        version: "14.40.33810.0",
        location: "",
        uninstall: &format!(r#""{exe}" /uninstall"#),
        icon: "",
        when: t,
        size_kb: 20_480,
        msi: false,
    });
    c.sz(un.0, &un.1, "BundleCachePath", &exe);
    out.push(off("Visual C++ Redistributable", &[&exe], &[&dir], vec![un]));
}

fn acrobat(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 5, 19, 8, 45, 21);
    let t2 = after(t, 420);
    let d = &c.d;
    let code = "{AC76BA86-1033-1033-7760-BC15014EA700}";
    let dir = format!(r"{}\Adobe\Acrobat DC", d.program_files);
    let exe = format!(r"{dir}\Acrobat\Acrobat.exe");
    c.dir(&dir, t);
    c.bulk(
        &dir,
        &[("Acrobat\\Acrobat.exe", 8), ("Acrobat\\acrodist.exe", 6), ("Acrobat\\Acrobat.dll", 300), ("Acrobat\\AcroCEF\\libcef.dll", 160), ("Esl\\AGM.dll", 20), ("Resource\\ENUtxt.pdf", 5)],
        720 * MB,
        t,
    );
    let arm = format!(r"{}\Adobe\ARM\1.0", d.common_files_x86);
    c.bulk(&arm, &[("armsvc.exe", 3), ("AdobeARM.exe", 5)], 4 * MB, t);
    c.service("AdobeARMservice", "Adobe Acrobat Update Service", &format!(r#""{arm}\armsvc.exe""#), 2);
    c.task(r"\Adobe Acrobat Update Task", "Adobe Systems Incorporated", &format!(r"{arm}\AdobeARM.exe"), "", false, t2);
    c.sz(LM, r"SOFTWARE\Adobe\Adobe Acrobat\DC\InstallPath", "", &dir);
    c.sz(LM, r"SOFTWARE\Adobe\Adobe Acrobat\DC\Installer", "ENU_GUID", code);
    c.text(&format!(r"{}\Adobe\Acrobat\DC\Security\addressbook.acrodata", d.app_data), "acro", t2);
    c.dir(&format!(r"{}\Adobe\Acrobat\DC\JSCache", d.app_data), t2);
    c.text(&format!(r"{}\Adobe\Acrobat\DC\ReaderMessages", d.local_low), "{}", t2);
    let ap = c.app_path("Acrobat.exe", &exe, &format!(r"{dir}\Acrobat"));
    let uninstall = format!("MsiExec.exe /I{code}");
    let mut keys = c.msi_keys(code, "Adobe Acrobat (64-bit)", "24.005.20320", &format!(r"{dir}\"), &uninstall);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: code,
        name: "Adobe Acrobat (64-bit)",
        publisher: "Adobe",
        version: "24.005.20320",
        location: &format!(r"{dir}\"),
        uninstall: &uninstall,
        icon: &exe,
        when: t,
        size_kb: 737_280,
        msi: true,
    });
    keys.push(un);
    keys.push(ap);
    let mut o = off("Adobe Acrobat", &[], &[&dir], keys);
    o.markers.push(code.to_lowercase());
    out.push(o);
}

fn oldgame(c: &Ctx, _out: &mut Vec<Official>) {
    // Programa roto: ni su carpeta ni su desinstalador existen.
    let t = at(2023, 11, 30, 22, 17, 8);
    let t2 = after(t, 600);
    let d = &c.d;
    let root = format!(r"{}\OldGame", d.app_data);
    c.bulk(&root, &[("savegame.dat", 3), ("settings.cfg", 1), ("log.txt", 1)], 2 * MB, t2);
    c.dw(CU, r"Software\Pixel Forge\OldGame\Settings", "Fullscreen", 1);
    c.lnk(&format!(r"{}\OldGame\OldGame.lnk", d.common_start_menu), r"C:\Games\OldGame\OldGame.exe", "", r"C:\Games\OldGame", t2);
    c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: "OldGame_is1",
        name: "OldGame Trial",
        publisher: "Pixel Forge",
        version: "1.0.4",
        location: r"C:\Games\OldGame",
        uninstall: r#""C:\Games\OldGame\unins000.exe""#,
        icon: r"C:\Games\OldGame\OldGame.exe",
        when: t,
        size_kb: 48_000,
        msi: false,
    });
}

fn nodejs(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 8, 12, 10, 21, 44);
    let t2 = after(t, 300);
    let d = &c.d;
    let code = "{B6D0A2C4-5E1F-4A83-9C27-3D8F1B6E4A90}";
    let dir = format!(r"{}\nodejs", d.program_files);
    c.dir(&dir, t);
    c.bulk(&dir, &[("node.exe", 85), ("npm.cmd", 1), ("npx.cmd", 1), ("node_modules\\npm\\package.json", 1), ("node_modules\\npm\\lib\\cli.js", 40), ("node_modules\\corepack\\dist\\lib\\corepack.cjs", 8)], 130 * MB, t);
    c.sz(LM, r"SOFTWARE\Node.js", "InstallPath", &format!(r"{dir}\"));
    c.sz(LM, r"SOFTWARE\Node.js", "Version", "20.11.0");
    let npm = format!(r"{}\npm", d.app_data);
    c.bulk(&npm, &[("npm.cmd", 1), ("npx.cmd", 1), ("node_modules\\.package-lock.json", 1)], 120 * KB, t2);
    let files: Vec<(String, u32)> = (0..8).map(|i| (format!("_cacache\\content-v2\\sha512\\{:02x}\\blob{i}", i * 31), 1)).collect();
    let refs: Vec<(&str, u32)> = files.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    c.bulk(&format!(r"{}\npm-cache", d.local_app_data), &refs, 800 * MB, t2);
    let uninstall = format!("MsiExec.exe /X{code}");
    let mut keys = c.msi_keys(code, "Node.js", "20.11.0", &format!(r"{dir}\"), &uninstall);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: code,
        name: "Node.js",
        publisher: "OpenJS Foundation",
        version: "20.11.0",
        location: &format!(r"{dir}\"),
        uninstall: &uninstall,
        icon: &format!(r"{dir}\node.exe"),
        when: t,
        size_kb: 133_120,
        msi: true,
    });
    keys.push(un);
    let mut o = off("Node.js", &[], &[&dir], keys);
    o.markers.push(code.to_lowercase());
    out.push(o);
}

fn free_pdf(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2024, 6, 18, 16, 20, 0);
    let ta = at(2024, 6, 18, 16, 20, 25);
    let d = &c.d;
    let dir = format!(r"{}\Free PDF Converter", d.program_files_x86);
    let exe = format!(r"{dir}\FreePDFConverter.exe");
    let uninst = format!(r"{dir}\unins000.exe");
    c.dir(&dir, t);
    c.bulk(&dir, &[("FreePDFConverter.exe", 12), ("pdfengine.dll", 14), ("Help\\help.chm", 2)], 28 * MB, t);
    c.bytes(&uninst, inno_bytes(), t);
    c.text(&format!(r"{}\FreePDFConverter\settings.ini", d.app_data), "[General]\r\nCheckUpdates=1\r\n", after(t, 40));
    c.sz(CU, r"Software\Freeware Labs\Free PDF Converter", "InstallDir", &dir);
    // Adware sin registrar
    let ad = format!(r"{}\SearchBoost", d.program_data);
    c.dir(&ad, ta);
    c.bulk(&ad, &[("sbupdate.exe", 6), ("sbhelper.dll", 8), ("config.dat", 1)], 2 * MB, ta);
    c.sz(LM, RUN_KEY, "SearchBoost Updater", &format!(r#""{ad}\sbupdate.exe" /silent"#));
    c.lnk(&format!(r"{}\Free PDF Converter\Free PDF Converter.lnk", d.common_start_menu), &exe, "", &dir, after(t, 20));
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: "FreePDFConverter_is1",
        name: "Free PDF Converter 3.2",
        publisher: "Freeware Labs",
        version: "3.2",
        location: &format!(r"{dir}\"),
        uninstall: &format!(r#""{uninst}""#),
        icon: &exe,
        when: t,
        size_kb: 28_672,
        msi: false,
    });
    out.push(off("Free PDF Converter", &[&uninst], &[&dir], vec![un]));
}

fn winrar(c: &Ctx, out: &mut Vec<Official>) {
    let t = at(2025, 1, 27, 12, 8, 19);
    let t2 = after(t, 180);
    let d = &c.d;
    let dir = format!(r"{}\WinRAR", d.program_files);
    let uninst = format!(r"{dir}\uninstall.exe");
    let dll = format!(r"{dir}\rarext.dll");
    c.dir(&dir, t);
    c.bulk(&dir, &[("WinRAR.exe", 25), ("Rar.exe", 12), ("UnRAR.exe", 10), ("rarext.dll", 6), ("Default.SFX", 3), ("Order.htm", 1)], 9 * MB, t);
    c.bytes(&uninst, nsis_bytes(), t);
    let clsid = "{B41DB860-64E4-11D2-9906-E49FADC173CA}";
    let ck = format!(r"SOFTWARE\Classes\CLSID\{clsid}");
    c.sz(LM, &ck, "", "WinRAR shell extension");
    c.sz(LM, &format!(r"{ck}\InprocServer32"), "", &dll);
    c.sz(LM, &format!(r"{ck}\InprocServer32"), "ThreadingModel", "Apartment");
    c.sz(LM, r"SOFTWARE\Classes\*\shellex\ContextMenuHandlers\WinRAR", "", clsid);
    c.sz(LM, r"SOFTWARE\Classes\Directory\shellex\ContextMenuHandlers\WinRAR", "", clsid);
    c.sz(LM, APPROVED, clsid, "WinRAR shell extension");
    c.sz(LM, r"SOFTWARE\WinRAR", "exe64", &format!(r"{dir}\WinRAR.exe"));
    c.dw(CU, r"Software\WinRAR\Interface", "ShowThumbnails", 1);
    c.text(&format!(r"{}\WinRAR\Rar.ini", d.app_data), "[General]\r\n", t2);
    let ap = c.app_path("WinRAR.exe", &format!(r"{dir}\WinRAR.exe"), &dir);
    c.lnk(&format!(r"{}\WinRAR\WinRAR.lnk", d.common_start_menu), &format!(r"{dir}\WinRAR.exe"), "", &dir, t2);
    let un = c.uninstall(&Entry {
        branch: Branch::Hklm64,
        key: "WinRAR archiver",
        name: "WinRAR 7.01 (64-bit)",
        publisher: "win.rar GmbH",
        version: "7.01.0",
        location: &dir,
        uninstall: &format!(r#""{uninst}""#),
        icon: &format!(r"{dir}\WinRAR.exe"),
        when: t,
        size_kb: 9_216,
        msi: false,
    });
    out.push(off("WinRAR", &[&uninst], &[&dir], vec![un, ap]));
}

// ---------------------------------------------------------------- Uso, procesos y Store

fn user_assist(c: &Ctx, items: &[(String, u32, i64)]) {
    let now = Utc::now();
    for (exe, runs, days) in items {
        let when = now - chrono::Duration::days(*days) - chrono::Duration::minutes(137);
        let mut data = vec![0u8; 72];
        data[4..8].copy_from_slice(&runs.to_le_bytes());
        data[8..12].copy_from_slice(&runs.to_le_bytes());
        data[12..16].copy_from_slice(&(runs * 90_000).to_le_bytes());
        data[60..68].copy_from_slice(&filetime(when).to_le_bytes());
        c.reg.put(CU, USER_ASSIST, RegValue::binary(&rot13(exe), &data));
    }
}

fn store_apps_list(c: &Ctx) -> Vec<StoreApp> {
    let t = at(2024, 9, 12, 8, 30, 0);
    let wa = format!(r"{}\WindowsApps", c.d.program_files);
    let mk = |name: &str, display: &str, publisher: &str, mb: u64, ver: &str, arch: &str, hash: &str, framework: bool, nonrem: bool, sig: &str| {
        let full = format!("{name}_{ver}_{arch}__{hash}");
        let family = format!("{name}_{hash}");
        let loc = format!(r"{wa}\{full}");
        c.file(&format!(r"{loc}\resources.pri"), mb * MB, t);
        c.dir(&format!(r"{}\Packages\{family}", c.d.local_app_data), t);
        c.file(&format!(r"{}\Packages\{family}\Settings\settings.dat", c.d.local_app_data), 8_192, t);
        StoreApp {
            name: name.into(),
            display_name: Some(display.into()),
            opens_several: false,
            app_id: None,
            in_start: None,
            publisher: Some(publisher.into()),
            version: Some(ver.into()),
            full_name: full,
            family_name: family,
            install_location: Some(loc),
            is_framework: framework,
            non_removable: nonrem,
            signature_kind: sig.into(),
        }
    };
    let ms = "Microsoft Corporation";
    vec![
        mk("Microsoft.MicrosoftSolitaireCollection", "Microsoft Solitaire Collection", ms, 164, "4.20.8100.0", "x64", "8wekyb3d8bbwe", false, false, "Store"),
        mk("Clipchamp.Clipchamp", "Clipchamp", ms, 412, "3.1.8470.0", "neutral", "yxz26nhyzhsrt", false, false, "Store"),
        mk("Microsoft.GamingApp", "Xbox", ms, 287, "2407.1001.14.0", "x64", "8wekyb3d8bbwe", false, false, "Store"),
        mk("Microsoft.VCLibs.140.00", "Microsoft Visual C++ 2015 UWP Desktop Runtime Package", ms, 6, "14.0.33519.0", "x64", "8wekyb3d8bbwe", true, false, "Store"),
        mk("Microsoft.WindowsStore", "Microsoft Store", ms, 121, "22409.1401.5.0", "x64", "8wekyb3d8bbwe", false, true, "System"),
    ]
}

fn initial_processes(c: &Ctx) -> Vec<ProcessInfo> {
    let d = &c.d;
    let p = |pid: u32, name: &str, exe: String, mb: u64| ProcessInfo { pid, name: name.into(), exe: Some(exe), memory: mb * MB };
    vec![
        p(4120, "explorer.exe", format!(r"{}\explorer.exe", d.windows), 210),
        p(9344, "Spotify.exe", format!(r"{}\Spotify\Spotify.exe", d.app_data), 280),
        p(11204, "Discord.exe", format!(r"{}\Discord\app-1.0.9163\Discord.exe", d.local_app_data), 150),
        p(11260, "Discord.exe", format!(r"{}\Discord\app-1.0.9163\Discord.exe", d.local_app_data), 150),
        p(11388, "Discord.exe", format!(r"{}\Discord\app-1.0.9163\Discord.exe", d.local_app_data), 150),
        p(7788, "steam.exe", format!(r"{}\Steam\steam.exe", d.program_files_x86), 90),
        p(6012, "Code.exe", format!(r"{}\Programs\Microsoft VS Code\Code.exe", d.local_app_data), 400),
    ]
}

// ---------------------------------------------------------------- Sistema

/// El sistema falso de la demo: procesos, servicios, tareas, apps de la Store y un
/// «desinstalador oficial» que actúa sobre el registro y los archivos en memoria.
pub struct DemoSystem {
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
    dirs: KnownDirs,
    procs: Mutex<Vec<ProcessInfo>>,
    store: Mutex<Vec<StoreApp>>,
    officials: Vec<Official>,
    bin: Mutex<RecycleBin>,
    /// Lo que ocupaba todo al empezar: lo que falte después es espacio que se ha liberado.
    used: u64,
}

impl DemoSystem {
    fn identify(&self, exe: &str, cmd: &str) -> Option<&Official> {
        let lc = cmd.to_lowercase();
        if let Some(o) = self.officials.iter().find(|o| o.markers.iter().any(|m| lc.contains(m.as_str()))) {
            return Some(o);
        }
        let n = winpath::norm(exe);
        self.officials.iter().find(|o| o.uninstallers.iter().any(|u| winpath::norm(u) == n))
    }

    fn apply(&self, o: &Official) {
        for dir in &o.dirs {
            if o.keep.is_empty() {
                let _ = self.fs.remove_dir_all(dir);
            } else {
                for e in self.fs.list_dir(dir) {
                    if !o.keep.iter().any(|k| k.eq_ignore_ascii_case(&e.name)) {
                        let _ = if e.is_dir { self.fs.remove_dir_all(&e.path) } else { self.fs.remove_file(&e.path) };
                    }
                }
            }
        }
        for (h, p) in &o.keys {
            let _ = self.reg.delete_key_tree(*h, p);
        }
        self.procs.lock().unwrap().retain(|p| match &p.exe {
            Some(e) => !o.dirs.iter().any(|d| winpath::is_within(e, d)),
            None => true,
        });
    }

    fn wait(&self, cancel: &AtomicBool, total_ms: u64) -> bool {
        for _ in 0..(total_ms / 100) {
            if cancel.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }
}

impl System for DemoSystem {
    fn processes(&self) -> Vec<ProcessInfo> {
        self.procs.lock().unwrap().clone()
    }

    fn kill_process(&self, pid: u32) -> io::Result<()> {
        self.procs.lock().unwrap().retain(|p| p.pid != pid);
        Ok(())
    }

    fn run_and_wait(&self, exe: &str, command_line: &str, ctx: &crate::wait::WaitCtx) -> io::Result<Option<i32>> {
        let Some(official) = self.identify(exe, command_line) else {
            return Ok(Some(1));
        };
        if !self.wait(ctx.cancel, 1500) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelado"));
        }
        self.apply(official);
        Ok(Some(0))
    }

    fn open_url(&self, url: &str) -> io::Result<()> {
        // El «lanzador» simulado desinstala en cuanto el usuario confirma (aquí, al momento).
        if let Some(official) = self.identify("", url) {
            self.apply(official);
        }
        Ok(())
    }

    fn stop_and_delete_service(&self, name: &str) -> io::Result<()> {
        self.reg.delete_key_tree(LM, &format!(r"SYSTEM\CurrentControlSet\Services\{name}"))
    }

    fn delete_task(&self, name: &str) -> io::Result<()> {
        self.fs.remove_file(&format!(r"{}\Tasks{}", self.dirs.system32, name))
    }

    fn create_task_from_xml(&self, name: &str, xml_path: &str) -> io::Result<()> {
        let dest = format!(r"{}\Tasks{}", self.dirs.system32, name);
        if let Some(parent) = winpath::parent(&dest) {
            self.fs.create_dir_all(&parent)?;
        }
        self.fs.copy_file(xml_path, &dest)
    }

    fn device_drive(&self, device: &str) -> Option<String> {
        device.eq_ignore_ascii_case(r"\Device\HarddiskVolume3").then(|| self.dirs.system_drive.clone())
    }

    fn set_task_enabled(&self, name: &str, enabled: bool) -> io::Result<()> {
        let dir = format!(r"{}\Tasks", self.dirs.system32);
        let path = winpath::join(&dir, name);
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
        if !winpath::is_strictly_within(&path, &dir) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "tarea fuera de Tasks"));
        }
        let bytes = self.fs.read_file(&path, 1 << 20).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no existe: {name}")))?;
        let units: Vec<u16> = bytes.strip_prefix(&[0xFF, 0xFE]).ok_or_else(|| bad("no es UTF-16"))?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let xml = String::from_utf16_lossy(&units);
        // Solo el <Enabled> de <Settings>: los disparadores tienen el suyo.
        let settings = xml.find("<Settings>").ok_or_else(|| bad("sin <Settings>"))?;
        let end = xml[settings..].find("</Settings>").ok_or_else(|| bad("sin </Settings>"))? + settings;
        let from = xml[settings..end].find("<Enabled>").ok_or_else(|| bad("sin <Enabled>"))? + settings + "<Enabled>".len();
        let to = xml[from..end].find("</Enabled>").ok_or_else(|| bad("sin </Enabled>"))? + from;
        let new = format!("{}{enabled}{}", &xml[..from], &xml[to..]);
        let mut out = vec![0xFF, 0xFE];
        out.extend(new.encode_utf16().flat_map(u16::to_le_bytes));
        self.fs.write_file(&path, &out)
    }

    fn create_restore_point(&self, _description: &str) -> io::Result<()> {
        std::thread::sleep(Duration::from_millis(500));
        Ok(())
    }

    fn store_apps(&self) -> Vec<StoreApp> {
        self.store.lock().unwrap().clone()
    }

    fn remove_store_app(&self, full_name: &str, _: bool) -> io::Result<()> {
        let mut apps = self.store.lock().unwrap();
        let Some(i) = apps.iter().position(|a| a.full_name == full_name) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("no existe: {full_name}")));
        };
        let app = apps.remove(i);
        for dir in [Some(format!(r"{}\Packages\{}", self.dirs.local_app_data, app.family_name)), app.install_location].into_iter().flatten() {
            let _ = self.fs.remove_dir_all(&dir);
        }
        Ok(())
    }

    fn store_app_users(&self, _: &str) -> io::Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn short_path(&self, _path: &str) -> Option<String> {
        None
    }

    fn file_icon(&self, _path: &str, _size: u32) -> Option<IconImage> {
        None
    }

    fn pick_window_process(&self, _timeout: Duration, cancel: &AtomicBool) -> Option<ProcessInfo> {
        if !self.wait(cancel, 1500) {
            return None;
        }
        self.procs.lock().unwrap().iter().find(|p| p.name.eq_ignore_ascii_case("Spotify.exe")).cloned()
    }

    fn notify_changes(&self) {}

    fn is_elevated(&self) -> bool {
        true
    }

    fn user_language(&self) -> String {
        "es-ES".into()
    }

    fn file_info(&self, path: &str) -> Option<FileInfo> {
        startup::file_info(path)
    }

    fn disk_space(&self, _path: &str) -> Option<DiskSpace> {
        let freed = self.used.saturating_sub(self.fs.dir_size(&self.dirs.system_drive));
        Some(DiskSpace { total: 476 * GB, free: 61 * GB + 400 * MB + freed })
    }

    fn open_web(&self, _url: &str) -> io::Result<()> {
        Ok(())
    }

    fn show_in_explorer(&self, _path: &str) -> io::Result<()> {
        Ok(())
    }

    fn open_protection(&self) -> io::Result<()> {
        Ok(())
    }

    fn recycle_bin(&self) -> Option<RecycleBin> {
        Some(*self.bin.lock().unwrap())
    }

    fn empty_recycle_bin(&self) -> io::Result<()> {
        *self.bin.lock().unwrap() = RecycleBin::default();
        Ok(())
    }

    fn show_uninstaller_window(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------- Plataforma

/// Windows de demostración para el usuario «Ana». Nada de lo que se haga toca el equipo real.
pub fn demo_platform() -> Platform {
    let dirs = KnownDirs::standard("Ana");
    let reg = Arc::new(MemRegistry::new());
    let fs = Arc::new(MemFs::new());
    let c = Ctx { reg: reg.clone(), fs: fs.clone(), d: dirs.clone() };

    noise(&c);
    let mut officials = Vec::new();
    firefox(&c, &mut officials);
    maintenance_service(&c, &mut officials);
    vscode(&c, &mut officials);
    steam(&c, &mut officials);
    hollow_grove(&c, &mut officials);
    seven_zip(&c, &mut officials);
    vlc(&c, &mut officials);
    spotify(&c, &mut officials);
    discord(&c, &mut officials);
    zoom(&c, &mut officials);
    nvidia(&c, &mut officials);
    vc_redist(&c, &mut officials);
    acrobat(&c, &mut officials);
    oldgame(&c, &mut officials);
    nodejs(&c, &mut officials);
    free_pdf(&c, &mut officials);
    winrar(&c, &mut officials);
    startup::add(&c);
    junk::add(&c);
    orphans::add(&c);
    history::add(&c);

    let d = &dirs;
    user_assist(
        &c,
        &[
            (format!(r"{}\Mozilla Firefox\firefox.exe", d.program_files), 412, 1),
            (format!(r"{}\Programs\Microsoft VS Code\Code.exe", d.local_app_data), 187, 2),
            (format!(r"{}\Spotify\Spotify.exe", d.app_data), 230, 0),
            (format!(r"{}\Discord\app-1.0.9163\Discord.exe", d.local_app_data), 150, 3),
            (format!(r"{}\Steam\steam.exe", d.program_files_x86), 64, 5),
            (format!(r"{}\VideoLAN\VLC\vlc.exe", d.program_files), 14, 200),
            (format!(r"{}\Zoom\bin\Zoom.exe", d.app_data), 9, 400),
            (format!(r"{}\Free PDF Converter\FreePDFConverter.exe", d.program_files_x86), 3, 700),
            (format!(r"{}\7-Zip\7zFM.exe", d.program_files), 21, 35),
            (format!(r"{}\WinRAR\WinRAR.exe", d.program_files), 6, 90),
            (format!(r"{}\Adobe\Acrobat DC\Acrobat\Acrobat.exe", d.program_files), 11, 60),
            // Los que más pesan y llevan meses sin abrirse.
            (format!(r"{}\Steam\steamapps\common\Hollow Grove\HollowGrove.exe", d.program_files_x86), 28, 240),
            (format!(r"{}\NVIDIA Corporation\NVIDIA GeForce Experience\NVIDIA GeForce Experience.exe", d.program_files), 8, 220),
            (format!(r"{}\nodejs\node.exe", d.program_files), 17, 190),
            (r"C:\Windows\System32\notepad.exe".to_string(), 33, 4),
        ],
    );

    let store = store_apps_list(&c);
    let procs = initial_processes(&c);
    let sys = DemoSystem {
        reg: reg.clone(),
        fs: fs.clone(),
        dirs: dirs.clone(),
        procs: Mutex::new(procs),
        store: Mutex::new(store),
        officials,
        bin: Mutex::new(RecycleBin { items: 23, bytes: 1_640 * MB }),
        used: fs.dir_size(&dirs.system_drive),
    };

    Platform {
        reg,
        fs,
        sys: Arc::new(sys),
        env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
        dirs,
        demo: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FF_DIR: &str = r"C:\Program Files\Mozilla Firefox";

    fn uninstall_count(p: &Platform) -> usize {
        p.reg.subkeys(LM, &format!(r"SOFTWARE\{UNINSTALL}")).len()
            + p.reg.subkeys(LM, &format!(r"SOFTWARE\WOW6432Node\{UNINSTALL}")).len()
            + p.reg.subkeys(CU, &format!(r"Software\{UNINSTALL}")).len()
    }

    #[test]
    fn creates_all_uninstall_keys() {
        let p = demo_platform();
        assert!(p.demo);
        // 17 elementos de la lista; el 11 son dos entradas (GeForce Experience y el controlador).
        assert_eq!(uninstall_count(&p), 18);
        assert_eq!(p.reg.subkeys(CU, &format!(r"Software\{UNINSTALL}")).len(), 4);
        assert_eq!(p.reg.subkeys(LM, &format!(r"SOFTWARE\WOW6432Node\{UNINSTALL}")).len(), 5);
    }

    #[test]
    fn key_leftovers_exist() {
        let p = demo_platform();
        let fs = &p.fs;
        let reg = &p.reg;
        assert!(fs.exists(r"C:\Windows\System32\notepad.exe"));
        assert!(fs.exists(r"C:\Users\Ana\Documents\Facturas 2024.xlsx"));
        assert!(fs.stat(r"C:\Users\Ana\AppData\Local\Application Data").unwrap().is_link);
        assert!(fs.exists(r"C:\Users\Ana\AppData\Roaming\Mozilla\Firefox\Profiles\x1y2z3.default-release\places.sqlite"));
        assert!(fs.exists(r"C:\Users\Ana\AppData\Roaming\Mozilla\Extensions"));
        assert!(fs.dir_size(r"C:\Users\Ana\AppData\Local\Mozilla\Firefox\Profiles\x1y2z3.default-release\cache2") >= 300 * MB);
        assert!(fs.dir_size(FF_DIR) >= 250 * MB);
        assert!(fs.dir_size(r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove") >= 6 * GB);
        assert!(fs.exists(r"C:\Users\Public\Desktop\Firefox.lnk"));
        assert!(fs.exists(r"C:\Windows\System32\Tasks\Mozilla\Firefox Default Browser Agent 308046B0AF4A39CB"));
        assert!(fs.exists(r"C:\ProgramData\SearchBoost\sbupdate.exe"));
        assert!(!fs.exists(r"C:\Games\OldGame"));
        assert!(fs.exists(r"C:\Users\Ana\AppData\Roaming\OldGame"));
        assert!(fs.exists(r"C:\Program Files (x86)\Common Files\Steam\steamservice.exe"));

        let helper = fs.read_file(&format!(r"{FF_DIR}\uninstall\helper.exe"), 4096).unwrap();
        assert!(helper.windows(8).any(|w| w == b"Nullsoft"));

        let ff_install = reg
            .string(LM, r"SOFTWARE\Mozilla\Mozilla Firefox\128.0 (x64 es-ES)\Main", "Install Directory")
            .unwrap();
        assert_eq!(ff_install, FF_DIR);
        assert!(reg.key_exists(LM, r"SOFTWARE\Classes\FirefoxHTML-308046B0AF4A39CB\shell\open\command"));
        assert!(reg.value(LM, r"SOFTWARE\Classes\.html\OpenWithProgids", "FirefoxHTML-308046B0AF4A39CB").is_some());
        assert!(reg.key_exists(LM, r"SYSTEM\CurrentControlSet\Services\MozillaMaintenance"));
        assert!(reg.key_exists(LM, r"SYSTEM\CurrentControlSet\Services\Steam Client Service"));
        assert!(reg.key_exists(LM, r"SYSTEM\CurrentControlSet\Services\NvContainerLocalSystem"));
        assert!(reg.key_exists(LM, r"SYSTEM\CurrentControlSet\Services\AdobeARMservice"));
        assert_eq!(
            reg.string(CU, r"Software\Microsoft\Windows\CurrentVersion\Run", "Steam").unwrap(),
            r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#
        );
        assert!(reg.value(LM, RUN_KEY, "SearchBoost Updater").is_some());
        assert!(reg.value(LM, RUN_KEY, "SecurityHealth").is_some());
        assert!(reg.key_exists(LM, r"SOFTWARE\Classes\Installer\Products\68AB67CA330133017706CB5110E47A00"));
        assert!(reg.key_exists(LM, &format!(r"{INSTALLER_UD}\68AB67CA330133017706CB5110E47A00")));
        assert!(reg.value(LM, APPROVED, "{23170F69-40C1-278A-1000-000100020000}").is_some());
        let path = reg.value(CU, "Environment", "Path").unwrap();
        assert_eq!(path.kind, crate::platform::REG_EXPAND_SZ);
        assert!(path.as_string().unwrap().contains(r"C:\Users\Ana\AppData\Local\Programs\Microsoft VS Code\bin"));
        let hklm_path = reg.string(LM, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment", "Path").unwrap();
        assert!(hklm_path.contains(r"C:\Program Files\nodejs\"));
    }

    #[test]
    fn firefox_uninstaller_leaves_leftovers() {
        let p = demo_platform();
        let cancel = AtomicBool::new(false);
        let helper = format!(r"{FF_DIR}\uninstall\helper.exe");
        let code = p.sys.run_and_wait(&helper, &format!(r#""{helper}" /S"#), &crate::wait::WaitCtx::plain(&cancel)).unwrap();
        assert_eq!(code, Some(0));
        assert!(!p.fs.exists(FF_DIR));
        assert!(!p.reg.key_exists(LM, &format!(r"SOFTWARE\{UNINSTALL}\Mozilla Firefox 128.0 (x64 es-ES)")));
        assert!(!p.reg.key_exists(LM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\firefox.exe"));
        assert!(p.fs.exists(r"C:\Users\Ana\AppData\Roaming\Mozilla\Firefox"));
        assert!(p.reg.key_exists(LM, r"SOFTWARE\Mozilla\Mozilla Firefox\128.0 (x64 es-ES)\Main"));
        assert!(p.fs.exists(r"C:\Program Files (x86)\Mozilla Maintenance Service\maintenanceservice.exe"));
        assert_eq!(uninstall_count(&p), 17);
    }

    #[test]
    fn msi_steam_and_unknown() {
        let p = demo_platform();
        let cancel = AtomicBool::new(false);
        let code = "{AC76BA86-1033-1033-7760-BC15014EA700}";
        p.sys.run_and_wait("MsiExec.exe", &format!("MsiExec.exe /I{code}"), &crate::wait::WaitCtx::plain(&cancel)).unwrap();
        assert!(!p.reg.key_exists(LM, &format!(r"SOFTWARE\{UNINSTALL}\{code}")));
        assert!(!p.reg.key_exists(LM, r"SOFTWARE\Classes\Installer\Products\68AB67CA330133017706CB5110E47A00"));
        assert!(p.reg.key_exists(LM, r"SOFTWARE\Adobe\Adobe Acrobat\DC"));

        let steam = r"C:\Program Files (x86)\Steam\steam.exe";
        let r = p.sys.run_and_wait(steam, &format!(r#""{steam}" steam://uninstall/1234560"#), &crate::wait::WaitCtx::plain(&cancel)).unwrap();
        assert_eq!(r, Some(0));
        assert!(!p.fs.exists(r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove"));
        assert!(p.fs.exists(r"C:\Program Files (x86)\Steam\steam.exe"));

        let before = uninstall_count(&p);
        assert_eq!(p.sys.run_and_wait(r"C:\Games\OldGame\unins000.exe", "", &crate::wait::WaitCtx::plain(&cancel)).unwrap(), Some(1));
        assert_eq!(uninstall_count(&p), before);
    }

    #[test]
    fn cancel_interrupts_and_changes_nothing() {
        let p = demo_platform();
        let cancel = AtomicBool::new(true);
        let helper = format!(r"{FF_DIR}\uninstall\helper.exe");
        let err = p.sys.run_and_wait(&helper, "/S", &crate::wait::WaitCtx::plain(&cancel)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(p.fs.exists(FF_DIR));
    }

    #[test]
    fn processes_services_store() {
        let p = demo_platform();
        assert_eq!(p.sys.processes().iter().filter(|x| x.name == "Discord.exe").count(), 3);
        let cancel = AtomicBool::new(false);
        let spotify = r"C:\Users\Ana\AppData\Roaming\Spotify\Spotify.exe";
        p.sys.run_and_wait(spotify, &format!(r#""{spotify}" /uninstall"#), &crate::wait::WaitCtx::plain(&cancel)).unwrap();
        assert!(p.sys.processes().iter().all(|x| x.name != "Spotify.exe"));
        let pid = p.sys.processes().iter().find(|x| x.name == "Code.exe").unwrap().pid;
        p.sys.kill_process(pid).unwrap();
        assert!(p.sys.processes().iter().all(|x| x.name != "Code.exe"));

        p.sys.stop_and_delete_service("MozillaMaintenance").unwrap();
        assert!(!p.reg.key_exists(LM, r"SYSTEM\CurrentControlSet\Services\MozillaMaintenance"));
        let task = r"\Mozilla\Firefox Default Browser Agent 308046B0AF4A39CB";
        p.sys.delete_task(task).unwrap();
        assert!(!p.fs.exists(&format!(r"C:\Windows\System32\Tasks{task}")));

        let apps = p.sys.store_apps();
        assert_eq!(apps.len(), 5);
        assert!(apps.iter().any(|a| a.is_framework));
        assert!(apps.iter().any(|a| a.signature_kind == "System"));
        let sol = apps.iter().find(|a| a.name.contains("Solitaire")).unwrap().clone();
        let pk = format!(r"C:\Users\Ana\AppData\Local\Packages\{}", sol.family_name);
        assert!(p.fs.exists(&pk));
        p.sys.remove_store_app(&sol.full_name, false).unwrap();
        assert!(!p.fs.exists(&pk) && !p.fs.exists(sol.install_location.as_deref().unwrap()));
        assert_eq!(p.sys.store_apps().len(), 4);
    }

    #[test]
    fn user_assist_entries() {
        let p = demo_platform();
        let exe = r"C:\Program Files\VideoLAN\VLC\vlc.exe";
        let v = p.reg.value(CU, USER_ASSIST, &rot13(exe)).expect("entrada de VLC");
        assert_eq!(v.data.len(), 72);
        let ft = u64::from_le_bytes(v.data[60..68].try_into().unwrap());
        let secs = ft / 10_000_000 - 11_644_473_600;
        let days = (Utc::now().timestamp() as u64 - secs) / 86_400;
        assert_eq!(days, 200);
        assert_eq!(u32::from_le_bytes(v.data[4..8].try_into().unwrap()), 14);
    }

    #[test]
    fn el_uso_de_la_demo_esta_repartido() {
        let e = crate::engine::Engine::demo();
        let usage = e.usage_index();
        assert!(usage.tracking);
        let all = e.programs();
        let procs = e.processes();
        let days: Vec<Option<i64>> = all.iter().map(|p| e.stats(p, &all, &procs, &usage).last_used.map(|t| (Utc::now() - t).num_days())).collect();
        let n = |f: &dyn Fn(i64) -> bool| days.iter().flatten().filter(|d| f(**d)).count();
        assert!(n(&|d| d <= 7) >= 4, "{days:?}");
        assert!(n(&|d| (30..=100).contains(&d)) >= 2, "{days:?}");
        assert!(n(&|d| d > 180) >= 5, "{days:?}");
        // Sin datos: runtimes, servicios, el controlador y Steam (su carpeta contiene a un juego, no es solo suya).
        assert!((1..=5).contains(&days.iter().filter(|d| d.is_none()).count()), "{:?}", all.iter().zip(&days).map(|(p, d)| (&p.name, d)).collect::<Vec<_>>());
        // Lo que más pesa y lleva meses sin abrirse se nota.
        let hollow = all.iter().position(|p| p.name.starts_with("Hollow Grove")).unwrap();
        assert!(days[hollow].is_some_and(|d| d > 180));
    }

    #[test]
    fn vlc_deja_rastros_que_raiz_encuentra() {
        let e = crate::engine::Engine::demo();
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("VLC")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap();
        let r = e.scan(&prog, &anchors, crate::model::ScanMode::AfterUninstall, &|_| {});
        let found: Vec<String> = r.items.iter().map(|i| i.location()).collect();
        for part in ["UserGpuPreferences", "NotifyIconSettings", "AppCrash_vlc.exe"] {
            assert!(found.iter().any(|l| l.contains(part)), "{part}: {found:?}");
        }
    }

    #[test]
    fn helpers() {
        assert_eq!(rot13("C:\\Abc"), "P:\\Nop");
        assert_eq!(pack_guid("{AC76BA86-1033-1033-7760-BC15014EA700}"), "68AB67CA330133017706CB5110E47A00");
    }

    #[test]
    fn lnk_has_valid_header() {
        let t = at(2025, 1, 1, 0, 0, 0);
        let b = build_lnk(r"C:\Program Files\Mozilla Firefox\firefox.exe", "-safe-mode", r"C:\Program Files\Mozilla Firefox", "x", t);
        assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), 0x4C);
        assert_eq!(
            &b[4..20],
            &[0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]
        );
        let flags = u32::from_le_bytes(b[20..24].try_into().unwrap());
        assert_eq!(flags, 0x2 | 0x10 | 0x20 | 0x40 | 0x80);
        // LinkInfo: el tamaño declarado cuadra y la ruta ANSI está donde dice.
        let li = 0x4C;
        let size = u32::from_le_bytes(b[li..li + 4].try_into().unwrap()) as usize;
        let base_off = u32::from_le_bytes(b[li + 16..li + 20].try_into().unwrap()) as usize;
        let start = li + base_off;
        assert_eq!(&b[start..start + 6], b"C:\\Pro");
        // Tras el LinkInfo vienen las tres cadenas (carpeta, argumentos, icono) en UTF-16.
        let sd = li + size;
        let n = u16::from_le_bytes(b[sd..sd + 2].try_into().unwrap()) as usize;
        assert_eq!(n, r"C:\Program Files\Mozilla Firefox".len());
    }

    #[test]
    fn task_xml_is_utf16_with_bom() {
        let b = build_task_xml("Mozilla", r"\Mozilla\X", r"C:\a.exe", "do-task", true);
        assert_eq!(&b[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = b[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let s = String::from_utf16(&units).unwrap();
        assert!(s.contains("<Command>C:\\a.exe</Command>"));
        assert!(s.contains("<Arguments>do-task</Arguments>"));
        assert!(s.contains("<LogonTrigger>"));
    }
}
