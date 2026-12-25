//! Última vez usado: UserAssist (HKCU), BAM (HKLM) y Prefetch.
use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::model::Hive;
use crate::platform::Platform;
use crate::winpath;

/// Sin seguimiento de Windows, solo se cree lo de los últimos días.
const FRESH_DAYS: i64 = 30;
/// Un reloj desajustado un día no invalida una fecha; más, sí.
const FUTURE_SLACK_DAYS: i64 = 1;
/// Windows recorta a 29 caracteres el nombre del ejecutable en un archivo de Prefetch.
const PREFETCH_NAME_MAX: usize = 29;

#[derive(Clone, Debug, Default)]
pub struct UsageIndex {
    /// (ruta normalizada con `winpath::norm`, última ejecución)
    pub entries: Vec<(String, DateTime<Utc>)>,
    /// (familia de la app de la Store en minúsculas, última ejecución)
    pub store: Vec<(String, DateTime<Utc>)>,
    /// (nombre del ejecutable en mayúsculas y recortado, última ejecución): Prefetch no dice la carpeta
    pub prefetch: Vec<(String, DateTime<Utc>)>,
    /// ¿Windows apunta lo que se abre? Si no, «sin datos» no significa «sin usar».
    pub tracking: bool,
}

impl UsageIndex {
    /// La fecha solo vale si no es del futuro y, sin seguimiento, es reciente: algo usado hace
    /// poco es verdad venga de donde venga.
    fn usable(&self, t: DateTime<Utc>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if t - now > Duration::days(FUTURE_SLACK_DAYS) || (!self.tracking && now - t > Duration::days(FRESH_DAYS)) {
            return None;
        }
        Some(t.min(now))
    }

    fn newest<'a>(&self, dates: impl Iterator<Item = &'a DateTime<Utc>>) -> Option<DateTime<Utc>> {
        let now = Utc::now();
        dates.filter_map(|t| self.usable(*t, now)).max()
    }

    /// Fecha más reciente de las entradas que están dentro de alguna de las carpetas.
    pub fn last_used_in(&self, dirs: &[String]) -> Option<DateTime<Utc>> {
        let dirs: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).filter(|d| !d.is_empty()).collect();
        self.last_used(&|path| dirs.iter().any(|d| winpath::within_norm(path, d)), &[])
    }

    /// Última vez que se abrió algo del programa: lo que `is_mine` reconoce por su ruta
    /// (normalizada) y, por el nombre, sus ejecutables en Prefetch.
    pub fn last_used(&self, is_mine: &dyn Fn(&str) -> bool, exes: &[String]) -> Option<DateTime<Utc>> {
        let names: Vec<String> = exes.iter().map(|e| prefetch_key(e)).filter(|e| !e.is_empty()).collect();
        let pf = self.newest(self.prefetch.iter().filter(|(n, _)| names.contains(n)).map(|(_, t)| t));
        self.newest(self.entries.iter().filter(|(path, _)| is_mine(path)).map(|(_, t)| t)).max(pf)
    }

    /// Última vez que se usó una app de la Store, por su familia.
    pub fn last_used_store(&self, family: &str) -> Option<DateTime<Utc>> {
        self.newest(self.store.iter().filter(|(f, _)| f.eq_ignore_ascii_case(family)).map(|(_, t)| t))
    }
}

pub fn prefetch_key(name: &str) -> String {
    name.to_uppercase().chars().take(PREFETCH_NAME_MAX).collect()
}

const FILETIME_UNIX_DIFF_SECS: i64 = 11_644_473_600;

/// FILETIME (100 ns desde 1601-01-01) → fecha. `None` para 0 o fuera de rango.
pub fn filetime_to_utc(ft: u64) -> Option<DateTime<Utc>> {
    if ft == 0 {
        return None;
    }
    let secs = (ft / 10_000_000) as i64 - FILETIME_UNIX_DIFF_SECS;
    let nanos = ((ft % 10_000_000) * 100) as u32;
    DateTime::from_timestamp(secs, nanos)
}

/// Fecha → FILETIME (0 si es anterior a 1601).
pub fn utc_to_filetime(t: DateTime<Utc>) -> u64 {
    let secs = t.timestamp().saturating_add(FILETIME_UNIX_DIFF_SECS);
    if secs < 0 {
        return 0;
    }
    (secs as u64).saturating_mul(10_000_000).saturating_add(u64::from(t.timestamp_subsec_nanos()) / 100)
}

/// ROT13 sobre letras ASCII (UserAssist guarda así los nombres).
pub fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

fn read_u64(data: &[u8], off: usize) -> Option<u64> {
    let s = data.get(off..off.checked_add(8)?)?;
    let mut b = [0u8; 8];
    b.copy_from_slice(s);
    Some(u64::from_le_bytes(b))
}

fn known_folder(p: &Platform, guid: &str) -> Option<String> {
    let d = &p.dirs;
    let g = guid.to_ascii_lowercase();
    let r = match g.as_str() {
        "{6d809377-6af0-444b-8957-a3773f02200e}" | "{905e63b6-c1bf-494e-b29c-65b732d3d21a}" => &d.program_files,
        "{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}" => &d.program_files_x86,
        "{f38bf404-1d43-42f2-9305-67de0b28fc23}" => &d.windows,
        "{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}" => &d.system32,
        "{f1b32785-6fba-4fcf-9d55-7b8e7f157091}" => &d.local_app_data,
        "{62ab5d82-fdc1-4dc3-a9dd-070d1d495d97}" => &d.program_data,
        "{3eb685db-65f9-4cf6-a03a-e3ef65729f3d}" => &d.app_data,
        "{a77f5d77-2e2b-44c3-a6a2-aba601054a51}" => &d.start_menu,
        "{0139d44e-6afe-49f2-8690-3dafcae6ffb8}" => &d.common_start_menu,
        "{b4bfcc3a-db2c-424c-b029-7fe99a87c641}" => &d.desktop,
        // Anclados a la barra de tareas e Inicio.
        "{9e3995ab-1f9c-4f13-b827-48b24b6c7174}" if !d.app_data.is_empty() => {
            return Some(winpath::join(&d.app_data, r"Microsoft\Internet Explorer\Quick Launch\User Pinned"));
        }
        _ => return None,
    };
    if r.is_empty() { None } else { Some(r.clone()) }
}

/// Sustituye `{GUID}\resto` por la carpeta conocida.
pub(crate) fn resolve_known_folder(p: &Platform, name: &str) -> String {
    if name.starts_with('{') {
        if let Some(end) = name.find('}') {
            if let Some(dir) = known_folder(p, &name[..=end]) {
                let rest = name[end + 1..].trim_start_matches('\\');
                return if rest.is_empty() { dir } else { winpath::join(&dir, rest) };
            }
        }
    }
    name.to_string()
}

const USERASSIST_LEN: usize = 72;
const USERASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
/// Windows 10 y 11 guardan BAM en `State`; las versiones antiguas, sin él.
const BAM: [&str; 2] = [r"SYSTEM\CurrentControlSet\Services\bam\State\UserSettings", r"SYSTEM\CurrentControlSet\Services\bam\UserSettings"];

/// `Familia!App` (las apps de la Store no guardan una ruta): la familia.
fn store_family(name: &str) -> Option<&str> {
    let (family, app) = name.split_once('!')?;
    (!family.is_empty() && !app.is_empty() && !name.contains(['\\', '/', ':'])).then_some(family)
}

/// Devuelve la fecha más reciente que no es del futuro: con ella se sabe si Windows sigue apuntando.
fn scan_userassist(p: &Platform, idx: &mut UsageIndex, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let mut newest: Option<DateTime<Utc>> = None;
    for guid in p.reg.subkeys(Hive::CurrentUser, USERASSIST) {
        let path = format!(r"{USERASSIST}\{guid}\Count");
        for v in p.reg.values(Hive::CurrentUser, &path) {
            // 72 bytes es el formato de Windows 7 en adelante; otra longitud (XP, UEME_CTLSESSION) no lleva la fecha ahí.
            if v.data.len() != USERASSIST_LEN {
                continue;
            }
            let Some(when) = read_u64(&v.data, 60).and_then(filetime_to_utc) else { continue };
            if when - now <= Duration::days(FUTURE_SLACK_DAYS) {
                newest = newest.max(Some(when));
            }
            let name = resolve_known_folder(p, &rot13(&v.name));
            if name.is_empty() {
                continue;
            }
            if let Some(family) = store_family(&name) {
                idx.store.push((family.to_lowercase(), when));
                continue;
            }
            if name.to_ascii_lowercase().ends_with(".lnk") {
                if let Some(target) = lnk_target(p, &name) {
                    idx.entries.push((winpath::norm(&target), when));
                }
            }
            idx.entries.push((winpath::norm(&name), when));
        }
    }
    newest
}

fn lnk_target(p: &Platform, path: &str) -> Option<String> {
    let data = p.fs.read_file(&p.expand_path(path), 1024 * 1024)?;
    let link = crate::lnk::parse(&data)?;
    let t = link.target.or(link.env_target)?;
    let t = p.expand_path(&t);
    if t.is_empty() { None } else { Some(t) }
}

/// `\Device\HarddiskVolume3\x` → `C:\x`. `volumes` recuerda la unidad de cada volumen.
fn bam_path(p: &Platform, volumes: &mut HashMap<String, Option<String>>, name: &str) -> Option<String> {
    const PREFIX: &str = r"\Device\HarddiskVolume";
    if !name.get(..PREFIX.len())?.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let rest = &name[PREFIX.len()..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let tail = rest[digits..].strip_prefix('\\').filter(|t| !t.is_empty())?;
    let device = &name[..PREFIX.len() + digits];
    let drive = volumes.entry(device.to_ascii_lowercase()).or_insert_with(|| p.sys.device_drive(device)).as_deref()?;
    let drive = drive.trim_end_matches('\\');
    if drive.is_empty() {
        return None;
    }
    Some(format!(r"{drive}\{tail}"))
}

fn scan_bam(p: &Platform, out: &mut Vec<(String, DateTime<Utc>)>) {
    // Con varias cuentas en el equipo, solo cuenta la de quien mira la pantalla.
    let me = p.sys.user_sid();
    let mut volumes = HashMap::new();
    for base in BAM {
        for sid in p.reg.subkeys(Hive::LocalMachine, base) {
            if me.as_deref().is_some_and(|m| !m.eq_ignore_ascii_case(&sid)) {
                continue;
            }
            for v in p.reg.values(Hive::LocalMachine, &format!(r"{base}\{sid}")) {
                let Some(path) = bam_path(p, &mut volumes, &v.name) else { continue };
                let Some(when) = read_u64(&v.data, 0).and_then(filetime_to_utc) else { continue };
                out.push((winpath::norm(&path), when));
            }
        }
    }
}

/// `NOMBRE.EXE-1A2B3C4D.pf` → `NOMBRE.EXE`.
fn prefetch_name(file: &str) -> Option<String> {
    let i = file.len().checked_sub(3)?;
    if !file.get(i..)?.eq_ignore_ascii_case(".pf") {
        return None;
    }
    let (name, hash) = file[..i].rsplit_once('-')?;
    (!name.is_empty() && hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| prefetch_key(name))
}

fn scan_prefetch(p: &Platform, out: &mut Vec<(String, DateTime<Utc>)>) {
    if p.dirs.windows.is_empty() {
        return;
    }
    for e in p.fs.list_dir(&winpath::join(&p.dirs.windows, "Prefetch")) {
        if e.is_dir || e.is_link {
            continue;
        }
        if let (Some(name), Some(m)) = (prefetch_name(&e.name), e.modified) {
            out.push((name, m.into()));
        }
    }
}

pub fn build(p: &Platform) -> UsageIndex {
    let now = Utc::now();
    let mut idx = UsageIndex::default();
    let newest = scan_userassist(p, &mut idx, now);
    scan_bam(p, &mut idx.entries);
    scan_prefetch(p, &mut idx.prefetch);
    let off = p.reg.value(Hive::CurrentUser, ADVANCED, "Start_TrackProgs").and_then(|v| v.as_u32()) == Some(0);
    idx.tracking = !off && newest.is_some_and(|t| now - t <= Duration::days(FRESH_DAYS));
    idx
}

/// Nombres que llevan muchos programas: no dicen de quién es lo que se ejecutó.
fn is_generic_exe(name: &str) -> bool {
    let stem = name.to_ascii_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
    ["setup", "install", "installer", "update", "updater", "launcher", "helper", "crashpad_handler", "crashreporter", "dxsetup", "elevate"].contains(&stem)
        || ["unins", "uninst", "vcredist", "vc_redist"].iter().any(|g| stem.starts_with(g))
}

/// Cuántas subcarpetas y ejecutables se miran como mucho: un programa con miles no se recorre entero.
const EXES_MAX_SUBDIRS: usize = 40;
const EXES_MAX: usize = 200;

/// Ejecutables de las carpetas del programa y de sus subcarpetas directas, sin los genéricos.
/// En minúsculas, sin repetir. `guests`: carpetas (normalizadas) de otros programas que viven
/// dentro y que no se miran.
pub fn program_exes(p: &Platform, dirs: &[String], guests: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |entries: Vec<crate::platform::FsEntry>, subdirs: &mut Vec<String>| {
        for e in entries {
            if e.is_link {
                continue;
            }
            if e.is_dir {
                let n = winpath::norm(&e.path);
                if !guests.iter().any(|g| winpath::within_norm(g, &n)) {
                    subdirs.push(e.path);
                }
            } else if winpath::extension(&e.name).as_deref() == Some("exe") && !is_generic_exe(&e.name) && out.len() < EXES_MAX {
                let n = e.name.to_lowercase();
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
    };
    for d in dirs {
        let mut subdirs = Vec::new();
        add(p.fs.list_dir(d), &mut subdirs);
        for sub in subdirs.into_iter().take(EXES_MAX_SUBDIRS) {
            add(p.fs.list_dir(&sub), &mut Vec::new());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{KnownDirs, RegValue};
    use chrono::TimeZone;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::SystemTime;

    const UA_EXE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";

    fn ua_data(ft: u64) -> Vec<u8> {
        let mut d = vec![0u8; 72];
        d[60..68].copy_from_slice(&ft.to_le_bytes());
        d
    }

    fn ago(days: i64) -> DateTime<Utc> {
        Utc::now() - Duration::days(days)
    }

    fn ua(reg: &MemRegistry, name: &str, when: DateTime<Utc>) {
        reg.put(Hive::CurrentUser, UA_EXE, RegValue::binary(&rot13(name), &ua_data(utc_to_filetime(when))));
    }

    fn bam(reg: &MemRegistry, key: &str, sid: &str, path: &str, when: DateTime<Utc>) {
        reg.put(Hive::LocalMachine, &format!(r"{key}\{sid}"), RegValue::binary(path, &utc_to_filetime(when).to_le_bytes()));
    }

    fn plat(reg: MemRegistry, fs: MemFs, sid: Option<&str>) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        let sys = NullSystem::default();
        *sys.sid.lock().unwrap() = sid.map(String::from);
        Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: Arc::new(sys), env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()), dirs, demo: true }
    }

    fn foo() -> Vec<String> {
        vec![r"C:\Program Files\Foo".into()]
    }

    #[test]
    fn filetime_roundtrip() {
        let t = Utc.with_ymd_and_hms(2024, 5, 17, 10, 30, 15).unwrap();
        assert_eq!(filetime_to_utc(utc_to_filetime(t)), Some(t));
        assert_eq!(filetime_to_utc(0), None);
        assert_eq!(rot13(&rot13("Hello {6D8}\\x")), "Hello {6D8}\\x");
        assert_eq!(rot13("Pnyy"), "Call");
    }

    #[test]
    fn con_seguimiento_se_cree_cualquier_fecha() {
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        let (t1, t2, t3) = (ago(400), ago(2), ago(100));
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe", t1);
        ua(&reg, r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\x.exe", t1);
        reg.put(Hive::CurrentUser, UA_EXE, RegValue::binary(&rot13(r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\corto.exe"), &[1, 2, 3]));
        reg.put(Hive::CurrentUser, UA_EXE, RegValue::binary(&rot13(r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\cero.exe"), &ua_data(0)));
        ua(&reg, r"{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}\Bar\Bar.lnk", t2);
        fs.add_file_bytes(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Bar\Bar.lnk", crate::lnk::build(r"C:\Program Files\Bar\bar.exe", None, None, None), SystemTime::UNIX_EPOCH);
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Baz\baz.exe", t3);
        reg.put(Hive::LocalMachine, &format!(r"{}\S-1-5-21-1", BAM[0]), RegValue::binary("SequenceNumber", &[0; 8]));
        let idx = build(&plat(reg, fs, None));
        assert!(idx.tracking);
        let near = |a: Option<DateTime<Utc>>, b: DateTime<Utc>| a.is_some_and(|a| (a - b).num_seconds().abs() < 5);
        assert!(near(idx.last_used_in(&foo()), t1));
        assert!(near(idx.last_used_in(&[r"c:\program files\bar/".into()]), t2));
        assert!(near(idx.last_used_in(&[r"C:\Program Files\Bar\bar.exe".into()]), t2), "el acceso directo se resuelve a su destino");
        assert!(near(idx.last_used_in(&[r"C:\Program Files\Baz".into()]), t3));
        assert!(near(idx.last_used_in(&[foo()[0].clone(), r"C:\Program Files\Baz".into()]), t3));
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Fo".into()]), None);
        assert_eq!(idx.last_used_in(&[]), None);
    }

    #[test]
    fn start_trackprogs_a_cero_deja_solo_lo_reciente() {
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe", ago(5));
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Old\old.exe", ago(100));
        reg.put(Hive::CurrentUser, ADVANCED, RegValue::dword("Start_TrackProgs", 0));
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(!idx.tracking);
        assert!(idx.last_used_in(&foo()).is_some(), "lo de hace 5 días es verdad aunque Windows no apunte");
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Old".into()]), None, "sin datos no es sin usar");
    }

    #[test]
    fn userassist_viejo_o_vacio_es_sin_seguimiento() {
        // Lo más nuevo de UserAssist tiene 40 días.
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe", ago(40));
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Baz\baz.exe", ago(3));
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Qux\qux.exe", ago(90));
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(!idx.tracking);
        assert_eq!(idx.last_used_in(&foo()), None);
        assert!(idx.last_used_in(&[r"C:\Program Files\Baz".into()]).is_some());
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Qux".into()]), None);
        // Sin ninguna entrada de UserAssist con fecha.
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe", Utc.timestamp_opt(0, 0).unwrap());
        reg.put(Hive::CurrentUser, UA_EXE, RegValue::binary("x", &[0; 10]));
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Foo\foo.exe", ago(200));
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(!idx.tracking);
        assert_eq!(idx.last_used_in(&foo()), None);
        assert!(!build(&plat(MemRegistry::new(), MemFs::new(), None)).tracking);
    }

    #[test]
    fn userassist_solo_vale_con_72_bytes() {
        // XP guarda 16 bytes y UEME_CTLSESSION mucho más: la fecha no está en el byte 60.
        let reg = MemRegistry::new();
        let ft = utc_to_filetime(ago(1));
        for (name, len) in [("a.exe", 16), ("b.exe", 71), ("c.exe", 73), ("UEME_CTLSESSION", 1612)] {
            let mut d = vec![0u8; len];
            if len >= 68 {
                d[60..68].copy_from_slice(&ft.to_le_bytes());
            }
            reg.put(Hive::CurrentUser, UA_EXE, RegValue::binary(&rot13(&format!(r"C:\Program Files\Foo\{name}")), &d));
        }
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(!idx.tracking);
        assert!(idx.entries.is_empty());
    }

    #[test]
    fn las_fechas_del_futuro_no_cuentan() {
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe", ago(3));
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\raro.exe", ago(-10));
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Bar\bar.exe", ago(-10));
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Baz\baz.exe", ago(0) + Duration::hours(5));
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(idx.tracking);
        let t = idx.last_used_in(&foo()).unwrap();
        assert!((t - ago(3)).num_seconds().abs() < 5, "gana lo válido, no lo del futuro");
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Bar".into()]), None);
        assert!(idx.last_used_in(&[r"C:\Program Files\Baz".into()]).is_some_and(|t| t <= Utc::now()), "un reloj adelantado unas horas no invalida");
        // Con solo fechas del futuro, tampoco hay seguimiento.
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Bar\bar.exe", ago(-10));
        assert!(!build(&plat(reg, MemFs::new(), None)).tracking);
    }

    #[test]
    fn bam_traduce_cada_volumen_y_solo_cuenta_al_usuario() {
        let reg = MemRegistry::new();
        let w = ago(1);
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Foo\foo.exe", w);
        // Volumen que no se conoce: antes se suponía C: y era falso.
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume9\Program Files\Bar\bar.exe", w);
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume\Program Files\Bar\bar.exe", w);
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Device\HarddiskVolume3", w);
        bam(&reg, BAM[0], "S-1-5-21-1", r"\Dévice\HarddiskVolumé3\x.exe", w);
        // Clave antigua, sin State, y otra cuenta.
        bam(&reg, BAM[1], "S-1-5-21-1", r"\Device\HarddiskVolume3\Program Files\Old\old.exe", w);
        bam(&reg, BAM[0], "S-1-5-21-2", r"\Device\HarddiskVolume3\Program Files\Otro\otro.exe", w);
        let used = |idx: &UsageIndex, d: &str| idx.last_used_in(&[format!(r"C:\Program Files\{d}")]).is_some();
        let solo_ana = build(&plat(reg, MemFs::new(), Some("s-1-5-21-1")));
        assert!(used(&solo_ana, "Foo") && used(&solo_ana, "Old"));
        assert!(!used(&solo_ana, "Bar"), "volumen desconocido");
        assert!(!used(&solo_ana, "Otro"), "es de otra cuenta");
        assert!(solo_ana.entries.iter().all(|(p, _)| !p.contains("device")));
    }

    #[test]
    fn bam_sin_saber_el_usuario_cuenta_todas() {
        let reg = MemRegistry::new();
        bam(&reg, BAM[0], "S-1-5-21-2", r"\Device\HarddiskVolume3\Program Files\Otro\otro.exe", ago(1));
        let idx = build(&plat(reg, MemFs::new(), None));
        assert!(idx.last_used_in(&[r"C:\Program Files\Otro".into()]).is_some());
    }

    #[test]
    fn anclados_y_apps_de_la_store() {
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        let pin = r"C:\Users\Ana\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Foo.lnk";
        fs.add_file_bytes(pin, crate::lnk::build(r"C:\Program Files\Foo\foo.exe", None, None, None), SystemTime::UNIX_EPOCH);
        ua(&reg, r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\TaskBar\Foo.lnk", ago(2));
        ua(&reg, "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", ago(4));
        ua(&reg, "Microsoft.Windows.Explorer", ago(0));
        ua(&reg, r"C:\raro!\x.exe", ago(0));
        let idx = build(&plat(reg, fs, None));
        assert!(idx.last_used_in(&foo()).is_some(), "el .lnk de anclados se resuelve a su destino");
        assert!(idx.last_used_store("MICROSOFT.WindowsCalculator_8wekyb3d8bbwe").is_some());
        assert_eq!(idx.last_used_store("Microsoft.WindowsCalculator"), None, "es por familia completa");
        assert_eq!(idx.store.len(), 1, "ni un nombre sin ! ni una ruta con ! son de la Store");
        // Las de la Store tampoco escapan a la regla de los 30 días.
        let mut viejo = idx.clone();
        viejo.tracking = false;
        viejo.store[0].1 = ago(60);
        assert_eq!(viejo.last_used_store("microsoft.windowscalculator_8wekyb3d8bbwe"), None);
    }

    #[test]
    fn prefetch_por_nombre_recortado_a_29() {
        let fs = MemFs::new();
        let t = |d: i64| SystemTime::from(ago(d));
        let largo = "UNNOMBREDEPROGRAMAMUYMUYLARGO.EXE";
        assert!(largo.len() > 29);
        fs.add_file(r"C:\Windows\Prefetch\FOO.EXE-1A2B3C4D.pf", 1, t(3));
        fs.add_file(r"C:\Windows\Prefetch\FOO.EXE-FFFFFFFF.pf", 1, t(1));
        fs.add_file(r"C:\Windows\Prefetch\OLD.EXE-1A2B3C4D.pf", 1, t(90));
        fs.add_file(&format!(r"C:\Windows\Prefetch\{}-1A2B3C4D.pf", &largo[..29]), 1, t(2));
        fs.add_file(r"C:\Windows\Prefetch\MALO.EXE-1A2B3C.pf", 1, t(0));
        fs.add_file(r"C:\Windows\Prefetch\SINHASH.pf", 1, t(0));
        fs.add_file(r"C:\Windows\Prefetch\Layout.ini", 1, t(0));
        fs.add_file(r"C:\Windows\Prefetch\ÑAND.EXE-ZZ.pf", 1, t(0));
        fs.add_file(r"C:\Windows\Prefetch\é.pf", 1, t(0));
        fs.add_file(r"C:\Windows\Prefetch\a", 1, t(0));
        let reg = MemRegistry::new();
        ua(&reg, r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\X\x.exe", ago(0));
        let idx = build(&plat(reg, fs, None));
        assert!(idx.tracking);
        assert_eq!(idx.prefetch.len(), 4);
        let days = |t: Option<DateTime<Utc>>| t.map(|t| (Utc::now() - t).num_days());
        assert_eq!(days(idx.last_used(&|_| false, &["foo.exe".into()])), Some(1), "gana la más reciente");
        assert_eq!(days(idx.last_used(&|_| false, &[largo.to_lowercase()])), Some(2), "el nombre largo se recorta como lo hace Windows");
        assert_eq!(days(idx.last_used(&|_| false, &["old.exe".into()])), Some(90));
        assert_eq!(idx.last_used(&|_| false, &["malo.exe".into(), "nada.exe".into(), String::new()]), None);
        assert_eq!(days(idx.last_used(&|p| p.contains("nada"), &["foo.exe".into()])), Some(1));
        // Sin seguimiento, un Prefetch de hace 90 días no dice nada.
        let mut sin = idx.clone();
        sin.tracking = false;
        assert_eq!(sin.last_used(&|_| false, &["old.exe".into()]), None);
        assert_eq!(days(sin.last_used(&|_| false, &["foo.exe".into()])), Some(1));
    }

    #[test]
    fn ejecutables_del_programa_sin_los_genericos() {
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        for f in ["Foo.exe", "SETUP.EXE", "unins000.exe", "unins001.exe", "Updater.exe", "crashpad_handler.exe", "vcredist_x64.exe", "VC_redist.x64.exe", "Launcher.exe", "foo.dll", "notas.txt", "Foo.exe.bak", "bin\\foobar.exe", "bin\\helper.exe", "bin\\Foo.exe", "bin\\hondo\\profundo.exe"] {
            fs.add_file(&format!(r"C:\Program Files\Foo\{f}"), 1, t);
        }
        fs.add_link(r"C:\Program Files\Foo\enlace", t);
        fs.add_file(r"C:\Program Files\Foo\enlace\fuera.exe", 1, t);
        let p = plat(MemRegistry::new(), fs, None);
        let mut exes = program_exes(&p, &foo(), &[]);
        exes.sort();
        assert_eq!(exes, vec!["foo.exe", "foobar.exe"]);
        assert!(program_exes(&p, &[r"C:\No existe".into()], &[]).is_empty());
    }

    #[test]
    fn ejecutables_con_limite() {
        let fs = MemFs::new();
        for i in 0..500 {
            fs.add_file(&format!(r"C:\Program Files\Foo\app{i}.exe"), 1, SystemTime::UNIX_EPOCH);
        }
        for i in 0..100 {
            fs.add_file(&format!(r"C:\Program Files\Foo\d{i}\x{i}.exe"), 1, SystemTime::UNIX_EPOCH);
        }
        let n = program_exes(&plat(MemRegistry::new(), fs, None), &foo(), &[]).len();
        assert_eq!(n, EXES_MAX);
    }

    #[test]
    fn nombres_rotos_no_hacen_panico() {
        for n in ["", ".pf", "é", "ñ.pf", "-.pf", "a-1234567.pf", "\u{1F600}\u{1F600}.PF", "x-ABCDEFGH.pf"] {
            let _ = prefetch_name(n);
        }
        let _ = store_family("!");
        let _ = store_family("a!");
        assert_eq!(store_family("fam_x!App"), Some("fam_x"));
        let p = plat(MemRegistry::new(), MemFs::new(), None);
        let mut v = HashMap::new();
        for n in ["", r"\Device\HarddiskVolume", r"\Device\HarddiskVolume3", r"\Device\HarddiskVolume3\", "\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}"] {
            assert_eq!(bam_path(&p, &mut v, n), None, "{n}");
        }
        assert_eq!(bam_path(&p, &mut v, r"\device\harddiskvolume3\a\b.exe").as_deref(), Some(r"C:\a\b.exe"));
    }
}
