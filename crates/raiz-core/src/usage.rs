//! Última vez usado: UserAssist (HKCU) y BAM (HKLM).
use chrono::{DateTime, Utc};

use crate::model::Hive;
use crate::platform::{Platform, RegValue};
use crate::winpath;

#[derive(Clone, Debug, Default)]
pub struct UsageIndex {
    /// (ruta normalizada con `winpath::norm`, última ejecución)
    pub entries: Vec<(String, DateTime<Utc>)>,
}

impl UsageIndex {
    /// Fecha más reciente de las entradas que están dentro de alguna de las carpetas.
    pub fn last_used_in(&self, dirs: &[String]) -> Option<DateTime<Utc>> {
        let dirs: Vec<String> = dirs.iter().map(|d| winpath::norm(d)).filter(|d| !d.is_empty()).collect();
        self.entries
            .iter()
            .filter(|(path, _)| dirs.iter().any(|d| winpath::within_norm(path, d)))
            .map(|(_, t)| *t)
            .max()
    }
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
        "{3eb685db-65f9-4cf6-a03a-e3ef65729f3d}" => &d.app_data,
        "{a77f5d77-2e2b-44c3-a6a2-aba601054a51}" => &d.start_menu,
        "{0139d44e-6afe-49f2-8690-3dafcae6ffb8}" => &d.common_start_menu,
        "{b4bfcc3a-db2c-424c-b029-7fe99a87c641}" => &d.desktop,
        _ => return None,
    };
    if r.is_empty() { None } else { Some(r.clone()) }
}

/// Sustituye `{GUID}\resto` por la carpeta conocida.
fn resolve_known_folder(p: &Platform, name: &str) -> String {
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

const USERASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
const BAM: &str = r"SYSTEM\CurrentControlSet\Services\bam\State\UserSettings";

fn scan_userassist(p: &Platform, out: &mut Vec<(String, DateTime<Utc>)>) {
    for guid in p.reg.subkeys(Hive::CurrentUser, USERASSIST) {
        let path = format!(r"{USERASSIST}\{guid}\Count");
        for v in p.reg.values(Hive::CurrentUser, &path) {
            let Some(when) = read_u64(&v.data, 60).and_then(filetime_to_utc) else { continue };
            let name = resolve_known_folder(p, &rot13(&v.name));
            if name.is_empty() {
                continue;
            }
            if name.to_ascii_lowercase().ends_with(".lnk") {
                if let Some(target) = lnk_target(p, &name) {
                    out.push((winpath::norm(&target), when));
                }
            }
            out.push((winpath::norm(&name), when));
        }
    }
}

fn lnk_target(p: &Platform, path: &str) -> Option<String> {
    let data = p.fs.read_file(&p.expand_path(path), 1024 * 1024)?;
    let link = crate::lnk::parse(&data)?;
    let t = link.target.or(link.env_target)?;
    let t = p.expand_path(&t);
    if t.is_empty() { None } else { Some(t) }
}

fn bam_path(p: &Platform, v: &RegValue) -> Option<String> {
    let rest = v.name.strip_prefix(r"\Device\HarddiskVolume")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let tail = rest[digits..].strip_prefix('\\')?;
    let drive: String = p.dirs.system_drive.chars().take(2).collect();
    let drive = if drive.is_empty() { "C:".to_string() } else { drive };
    Some(format!(r"{drive}\{tail}"))
}

fn scan_bam(p: &Platform, out: &mut Vec<(String, DateTime<Utc>)>) {
    for sid in p.reg.subkeys(Hive::LocalMachine, BAM) {
        for v in p.reg.values(Hive::LocalMachine, &format!(r"{BAM}\{sid}")) {
            let Some(path) = bam_path(p, &v) else { continue };
            let Some(when) = read_u64(&v.data, 0).and_then(filetime_to_utc) else { continue };
            out.push((winpath::norm(&path), when));
        }
    }
}

pub fn build(p: &Platform) -> UsageIndex {
    let mut entries = Vec::new();
    scan_userassist(p, &mut entries);
    scan_bam(p, &mut entries);
    UsageIndex { entries }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::KnownDirs;
    use chrono::TimeZone;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::SystemTime;

    fn ua_data(ft: u64) -> Vec<u8> {
        let mut d = vec![0u8; 72];
        d[60..68].copy_from_slice(&ft.to_le_bytes());
        d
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
    fn builds_index() {
        let dirs = KnownDirs::standard("Ana");
        let reg = MemRegistry::new();
        let fs = MemFs::new();
        let t1 = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let t2 = Utc.with_ymd_and_hms(2024, 6, 1, 0, 0, 0).unwrap();
        let t3 = Utc.with_ymd_and_hms(2024, 9, 1, 0, 0, 0).unwrap();
        let base = format!(r"{USERASSIST}\{{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}}\Count");
        reg.put(Hive::CurrentUser, &base, RegValue::binary(&rot13(r"{905e63b6-C1BF-494E-B29C-65B732D3D21A}\Foo\foo.exe"), &ua_data(utc_to_filetime(t1))));
        reg.put(Hive::CurrentUser, &base, RegValue::binary(&rot13(r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\x.exe"), &ua_data(0)));
        reg.put(Hive::CurrentUser, &base, RegValue::binary(&rot13(r"{9E3995AB-1F9C-4F13-B827-48B24B6C7174}\corto.exe"), &[1, 2, 3]));
        reg.put(Hive::CurrentUser, &base, RegValue::binary(&rot13(r"{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}\Bar\Bar.lnk"), &ua_data(utc_to_filetime(t2))));
        let lnk = crate::lnk::build(r"C:\Program Files\Bar\bar.exe", None, None, None);
        fs.add_file_bytes(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Bar\Bar.lnk", lnk, SystemTime::UNIX_EPOCH);
        let bam = format!(r"{BAM}\S-1-5-21-1");
        reg.put(Hive::LocalMachine, &bam, RegValue::binary(r"\Device\HarddiskVolume3\Program Files\Baz\baz.exe", &utc_to_filetime(t3).to_le_bytes()));
        reg.put(Hive::LocalMachine, &bam, RegValue::binary("SequenceNumber", &[0; 8]));
        let p = Platform {
            reg: Arc::new(reg),
            fs: Arc::new(fs),
            sys: Arc::new(NullSystem::default()),
            env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
            dirs,
            demo: true,
        };
        let idx = build(&p);
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Foo".into()]), Some(t1));
        assert_eq!(idx.last_used_in(&[r"c:\program files\bar/".into()]), Some(t2));
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Baz".into()]), Some(t3));
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Foo".into(), r"C:\Program Files\Baz".into()]), Some(t3));
        assert_eq!(idx.last_used_in(&[r"C:\Program Files\Fo".into()]), None);
        assert_eq!(idx.last_used_in(&[]), None);
    }
}
