//! Lector de accesos directos `.lnk` (MS-SHLLINK). Nunca entra en pánico con datos corruptos.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellLink {
    pub target: Option<String>,
    pub working_dir: Option<String>,
    pub arguments: Option<String>,
    pub icon_location: Option<String>,
    pub relative_path: Option<String>,
    pub env_target: Option<String>,
}

const HEADER_SIZE: u32 = 0x4C;
const CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON_LOCATION: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;

fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Cadena ANSI terminada en cero que empieza en `off`.
fn ansi_z(b: &[u8], off: usize) -> Option<String> {
    let s = b.get(off..)?;
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    Some(s[..end].iter().map(|&c| c as char).collect())
}

/// Cadena UTF-16 terminada en cero que empieza en `off`.
fn utf16_z(b: &[u8], off: usize) -> Option<String> {
    let s = b.get(off..)?;
    let mut units = Vec::new();
    for c in s.chunks_exact(2) {
        let u = u16::from_le_bytes([c[0], c[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    Some(String::from_utf16_lossy(&units))
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

/// Lee una StringData (u16 de caracteres + contenido). Devuelve texto y nuevo offset.
fn string_data(b: &[u8], off: usize, unicode: bool) -> Option<(String, usize)> {
    let n = u16_at(b, off)? as usize;
    let start = off + 2;
    if unicode {
        let end = start.checked_add(n.checked_mul(2)?)?;
        let s = b.get(start..end)?;
        let units: Vec<u16> = s.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((String::from_utf16_lossy(&units), end))
    } else {
        let end = start.checked_add(n)?;
        let s = b.get(start..end)?;
        Some((s.iter().map(|&c| c as char).collect(), end))
    }
}

fn parse_link_info(b: &[u8], base: usize) -> Option<Option<String>> {
    let size = u32_at(b, base)? as usize;
    let info = b.get(base..base.checked_add(size)?)?;
    let header = u32_at(info, 4)? as usize;
    let flags = u32_at(info, 8)?;
    if flags & 1 == 0 {
        return Some(None);
    }
    let base_off = u32_at(info, 16)? as usize;
    let suffix_off = u32_at(info, 24)? as usize;
    let mut base_path = ansi_z(info, base_off).unwrap_or_default();
    let mut suffix = ansi_z(info, suffix_off).unwrap_or_default();
    if header >= 0x24 {
        if let Some(o) = u32_at(info, 28) {
            if o != 0 {
                if let Some(s) = utf16_z(info, o as usize) {
                    base_path = s;
                }
            }
        }
        if let Some(o) = u32_at(info, 32) {
            if o != 0 {
                if let Some(s) = utf16_z(info, o as usize) {
                    suffix = s;
                }
            }
        }
    }
    let mut target = base_path;
    target.push_str(&suffix);
    Some(non_empty(target))
}

pub fn parse(bytes: &[u8]) -> Option<ShellLink> {
    if u32_at(bytes, 0)? != HEADER_SIZE || bytes.get(4..20)? != CLSID {
        return None;
    }
    let flags = u32_at(bytes, 20)?;
    let mut link = ShellLink::default();
    let mut off = HEADER_SIZE as usize;

    if flags & HAS_ID_LIST != 0 {
        let n = u16_at(bytes, off)? as usize;
        off = off.checked_add(2 + n)?;
    }
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(bytes, off)? as usize;
        if let Some(t) = parse_link_info(bytes, off) {
            link.target = t;
        }
        off = off.checked_add(size)?;
    }
    let unicode = flags & IS_UNICODE != 0;
    let mut data_fields: Vec<(u32, usize)> = vec![
        (HAS_NAME, 0),
        (HAS_RELATIVE_PATH, 1),
        (HAS_WORKING_DIR, 2),
        (HAS_ARGUMENTS, 3),
        (HAS_ICON_LOCATION, 4),
    ];
    data_fields.retain(|(f, _)| flags & f != 0);
    let mut truncated = false;
    for (_, idx) in data_fields {
        match string_data(bytes, off, unicode) {
            Some((s, next)) => {
                off = next;
                let v = non_empty(s);
                match idx {
                    1 => link.relative_path = v,
                    2 => link.working_dir = v,
                    3 => link.arguments = v,
                    4 => link.icon_location = v,
                    _ => {}
                }
            }
            None => {
                truncated = true;
                break;
            }
        }
    }
    if !truncated {
        // ExtraData
        while let Some(size) = u32_at(bytes, off) {
            if size < 4 {
                break;
            }
            let size = size as usize;
            let Some(sig) = u32_at(bytes, off + 4) else { break };
            if sig == 0xA000_0001 && size >= 0x314 {
                if let Some(s) = bytes.get(off + 268..off + 268 + 520) {
                    let units: Vec<u16> = s
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    link.env_target = non_empty(String::from_utf16_lossy(&units));
                }
            }
            match off.checked_add(size) {
                Some(n) => off = n,
                None => break,
            }
        }
    }
    Some(link)
}

impl ShellLink {
    /// Rutas que el acceso directo menciona (destino, entorno, carpeta de trabajo, icono, relativa).
    pub fn paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        let icon = self.icon_location.as_deref().map(|i| match i.rfind(',') {
            Some(idx) if i[idx + 1..].trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => {
                i[..idx].to_string()
            }
            _ => i.to_string(),
        });
        for s in [
            self.target.clone(),
            self.env_target.clone(),
            self.working_dir.clone(),
            icon,
            self.relative_path.clone(),
        ]
        .into_iter()
        .flatten()
        {
            if !s.is_empty() {
                out.push(s);
            }
        }
        out
    }
}

fn ansi_bytes(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 && c != '\0' { c as u8 } else { b'?' }).collect();
    v.push(0);
    v
}

fn utf16_z_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect()
}

/// Genera un `.lnk` mínimo válido (sin IDList).
pub fn build(target: &str, working_dir: Option<&str>, arguments: Option<&str>, icon: Option<&str>) -> Vec<u8> {
    let mut flags = HAS_LINK_INFO | IS_UNICODE;
    if working_dir.is_some() {
        flags |= HAS_WORKING_DIR;
    }
    if arguments.is_some() {
        flags |= HAS_ARGUMENTS;
    }
    if icon.is_some() {
        flags |= HAS_ICON_LOCATION;
    }
    let mut out = Vec::new();
    out.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&CLSID);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x20u32.to_le_bytes()); // FileAttributes
    out.extend_from_slice(&[0u8; 24]); // tiempos
    out.extend_from_slice(&0u32.to_le_bytes()); // FileSize
    out.extend_from_slice(&0u32.to_le_bytes()); // IconIndex
    out.extend_from_slice(&1u32.to_le_bytes()); // ShowCommand
    out.extend_from_slice(&[0u8; 2]); // HotKey
    out.extend_from_slice(&[0u8; 10]); // reservado
    debug_assert_eq!(out.len(), HEADER_SIZE as usize);

    // LinkInfo
    let ansi = ansi_bytes(target);
    let uni = utf16_z_bytes(target);
    let header = 0x24usize;
    let volume_id = 0x11usize;
    let base_off = header + volume_id;
    let suffix_off = base_off + ansi.len();
    let base_uni_off = suffix_off + 1;
    let suffix_uni_off = base_uni_off + uni.len();
    let total = suffix_uni_off + 2;
    let mut info = Vec::new();
    for v in [
        total as u32,
        header as u32,
        1,
        header as u32,
        base_off as u32,
        0,
        suffix_off as u32,
        base_uni_off as u32,
        suffix_uni_off as u32,
    ] {
        info.extend_from_slice(&v.to_le_bytes());
    }
    // VolumeID
    for v in [volume_id as u32, 3, 0, 0x10] {
        info.extend_from_slice(&v.to_le_bytes());
    }
    info.push(0);
    info.extend_from_slice(&ansi);
    info.push(0);
    info.extend_from_slice(&uni);
    info.extend_from_slice(&[0, 0]);
    debug_assert_eq!(info.len(), total);
    out.extend_from_slice(&info);

    for s in [working_dir, arguments, icon].into_iter().flatten() {
        let units: Vec<u16> = s.encode_utf16().take(u16::MAX as usize).collect();
        out.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // TerminalBlock
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let b = build(r"C:\Program Files\Foo\foo.exe", Some(r"C:\Program Files\Foo"), Some("--x"), Some(r"C:\Program Files\Foo\foo.exe,0"));
        let l = parse(&b).expect("parse");
        assert_eq!(l.target.as_deref(), Some(r"C:\Program Files\Foo\foo.exe"));
        assert_eq!(l.working_dir.as_deref(), Some(r"C:\Program Files\Foo"));
        assert_eq!(l.arguments.as_deref(), Some("--x"));
        let p = l.paths();
        assert!(p.contains(&r"C:\Program Files\Foo\foo.exe".to_string()));
        assert!(p.iter().all(|s| !s.ends_with(",0")));
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn unicode_target() {
        let b = build(r"C:\Pröga\ñandú.exe", None, None, None);
        assert_eq!(parse(&b).unwrap().target.as_deref(), Some(r"C:\Pröga\ñandú.exe"));
    }

    #[test]
    fn invalid_header() {
        assert!(parse(&[]).is_none());
        assert!(parse(&[0u8; 100]).is_none());
        let mut b = build("C:\\a.exe", None, None, None);
        b[4] ^= 0xFF;
        assert!(parse(&b).is_none());
    }

    #[test]
    fn corrupt_never_panics() {
        let b = build(r"C:\Program Files\Foo\foo.exe", Some(r"C:\Foo"), Some("a"), Some("i"));
        for n in 0..b.len() {
            let _ = parse(&b[..n]);
        }
        let mut seed = 0x1234_5678u32;
        for _ in 0..2000 {
            let mut c = b.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let i = (seed >> 8) as usize % c.len();
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                c[i] = (seed >> 16) as u8;
            }
            let _ = parse(&c);
        }
        // Cabecera válida con basura detrás.
        let mut c = b[..HEADER_SIZE as usize].to_vec();
        c.extend_from_slice(&[0xFF; 64]);
        let _ = parse(&c);
    }

    #[test]
    fn env_block() {
        let mut b = build("C:\\a.exe", None, None, None);
        b.truncate(b.len() - 4);
        b.extend_from_slice(&0x314u32.to_le_bytes());
        b.extend_from_slice(&0xA000_0001u32.to_le_bytes());
        b.extend_from_slice(&[0u8; 260]);
        let mut u = utf16_z_bytes(r"%ProgramFiles%\Foo\foo.exe");
        u.resize(520, 0);
        b.extend_from_slice(&u);
        b.extend_from_slice(&0u32.to_le_bytes());
        let l = parse(&b).unwrap();
        assert_eq!(l.env_target.as_deref(), Some(r"%ProgramFiles%\Foo\foo.exe"));
    }
}
