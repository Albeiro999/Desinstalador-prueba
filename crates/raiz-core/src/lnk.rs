//! Lector de accesos directos `.lnk` (MS-SHLLINK) y `.url`. Nunca entra en pánico con datos
//! corruptos.

use crate::platform::Platform;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellLink {
    pub target: Option<String>,
    pub working_dir: Option<String>,
    pub arguments: Option<String>,
    pub icon_location: Option<String>,
    pub relative_path: Option<String>,
    pub env_target: Option<String>,
    /// Nombre del equipo donde se hizo. OneDrive copia accesos directos entre equipos.
    pub machine: Option<String>,
    /// Número de serie del disco donde estaba el destino.
    pub volume_serial: Option<u32>,
    /// De Windows Installer: se repara solo y su destino no es una ruta normal.
    pub advertised: bool,
    /// Abre una app de la Store, que no tiene ruta: su familia (`Nombre_firma`).
    pub app: Option<String>,
    /// El destino solo está escrito con la página de códigos de Windows y tiene letras que no
    /// son ASCII: hasta traducirlo ([`read`]), `target` puede estar mal.
    pub raw_target: Option<Vec<u8>>,
}

const HEADER_SIZE: u32 = 0x4C;
const CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

const MAX_BYTES: usize = 1 << 20;
const HAS_DARWIN_ID: u32 = 0x1000;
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

/// Bytes hasta el primer cero a partir de `off`.
fn bytes_z(b: &[u8], off: usize) -> &[u8] {
    let s = b.get(off..).unwrap_or_default();
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// Cadena UTF-16 terminada en cero que empieza en `off`.
fn utf16_z(b: &[u8], off: usize) -> Option<String> {
    let s = b.get(off..)?;
    let mut units = Vec::new();
    for c in s.as_chunks::<2>().0 {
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
        let units: Vec<u16> = s.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some((String::from_utf16_lossy(&units), end))
    } else {
        let end = start.checked_add(n)?;
        let s = b.get(start..end)?;
        Some((s.iter().map(|&c| c as char).collect(), end))
    }
}

/// Destino y disco. Prefiere el texto Unicode; el otro depende del idioma de Windows.
/// La familia de la app de la Store que se nombre en `b`, donde va como `Nombre_firma!App` en
/// UTF-16. La firma son siempre 13 letras minúsculas o cifras, y el nombre no pasa de 50.
fn store_family(b: &[u8]) -> Option<String> {
    let at = |i: usize| b.get(i..i + 2).filter(|u| u[1] == 0).map(|u| u[0]);
    (0..b.len()).filter(|&i| at(i) == Some(b'!')).find_map(|end| {
        let back: Vec<u8> = (1..=64).map_while(|n| at(end.checked_sub(2 * n)?).filter(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))).collect();
        let family = String::from_utf8(back.into_iter().rev().collect()).ok()?;
        let (name, sign) = family.rsplit_once('_')?;
        let ours = !name.is_empty() && sign.len() == 13 && sign.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        ours.then_some(family)
    })
}

fn parse_link_info(b: &[u8], base: usize, link: &mut ShellLink) -> Option<()> {
    let size = u32_at(b, base)? as usize;
    let info = b.get(base..base.checked_add(size)?)?;
    let header = u32_at(info, 4)? as usize;
    if u32_at(info, 8)? & 1 == 0 {
        return None;
    }
    let volume = u32_at(info, 12)? as usize;
    link.volume_serial = if volume == 0 { None } else { volume.checked_add(8).and_then(|o| u32_at(info, o)).filter(|&s| s != 0) };
    let unicode = |field: usize| if header >= 0x24 { u32_at(info, field).filter(|&o| o != 0).and_then(|o| utf16_z(info, o as usize)) } else { None };
    let base_ansi = bytes_z(info, u32_at(info, 16)? as usize);
    let suffix_ansi = bytes_z(info, u32_at(info, 24)? as usize);
    let latin = |b: &[u8]| b.iter().map(|&c| c as char).collect::<String>();
    let (base_uni, suffix_uni) = (unicode(28), unicode(32));
    if base_uni.is_none() {
        let raw = [base_ansi, suffix_ansi].concat();
        link.raw_target = (!raw.is_ascii()).then_some(raw);
    }
    link.target = non_empty(base_uni.unwrap_or_else(|| latin(base_ansi)) + &suffix_uni.unwrap_or_else(|| latin(suffix_ansi)));
    Some(())
}

/// Lee un acceso directo, con su destino en el idioma de este Windows.
pub fn read(p: &Platform, path: &str) -> Option<ShellLink> {
    let mut link = parse(&p.fs.read_file(path, MAX_BYTES)?)?;
    if let Some(t) = link.raw_target.as_deref().and_then(|b| p.sys.decode_ansi(b)) {
        link.target = non_empty(t);
        link.raw_target = None;
    }
    Some(link)
}

/// Icono que abre una dirección (`.url`): una web, o un juego desde su lanzador.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UrlLink {
    pub url: String,
    pub icon: Option<String>,
}

/// Lee un `.url`, que es un texto como los `.ini`.
pub fn read_url(p: &Platform, path: &str) -> Option<UrlLink> {
    let bytes = p.fs.read_file(path, 64 << 10)?;
    let text = match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(b) => String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
        None => String::from_utf8(bytes).or_else(|e| p.sys.decode_ansi(e.as_bytes()).ok_or(e)).ok()?,
    };
    parse_url(&text)
}

fn parse_url(text: &str) -> Option<UrlLink> {
    let mut link = UrlLink::default();
    let mut ours = false;
    for line in text.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')) {
        if line.starts_with('[') {
            ours = line.eq_ignore_ascii_case("[InternetShortcut]");
        } else if ours && let Some((name, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').to_string();
            match name.trim().to_ascii_lowercase().as_str() {
                "url" if link.url.is_empty() => link.url = value,
                "iconfile" if link.icon.is_none() => link.icon = non_empty(value),
                _ => {}
            }
        }
    }
    (!link.url.is_empty()).then_some(link)
}

pub fn parse(bytes: &[u8]) -> Option<ShellLink> {
    if u32_at(bytes, 0)? != HEADER_SIZE || bytes.get(4..20)? != CLSID {
        return None;
    }
    let flags = u32_at(bytes, 20)?;
    let mut link = ShellLink { advertised: flags & HAS_DARWIN_ID != 0, ..ShellLink::default() };
    let mut off = HEADER_SIZE as usize;

    if flags & HAS_ID_LIST != 0 {
        let n = u16_at(bytes, off)? as usize;
        link.app = bytes.get(off + 2..off + 2 + n).and_then(store_family);
        off = off.checked_add(2 + n)?;
    }
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(bytes, off)? as usize;
        let _ = parse_link_info(bytes, off, &mut link);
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
            if sig == 0xA000_0001 && size >= 0x314
                && let Some(s) = bytes.get(off + 268..off + 268 + 520) {
                let units: Vec<u16> = s
                    .as_chunks::<2>().0.iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&u| u != 0)
                    .collect();
                link.env_target = non_empty(String::from_utf16_lossy(&units));
            }
            if sig == 0xA000_0003 && size >= 0x60 {
                let name = bytes_z(bytes.get(off + 16..off + 32).unwrap_or_default(), 0);
                link.machine = non_empty(name.iter().map(|&c| c as char).collect());
            }
            match off.checked_add(size) {
                Some(n) => off = n,
                None => break,
            }
        }
    }
    // Hay quien los hace a mano: `explorer.exe shell:AppsFolder\Nombre_firma!App`.
    if link.app.is_none()
        && let Some(args) = &link.arguments
        && let Some(i) = args.to_ascii_lowercase().find(r"shell:appsfolder\") {
        link.app = store_family(&args[i..].encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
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

/// Uno como los que hace Windows para una app de la Store: sin ruta, solo con su identificador
/// (`Nombre_firma!App`), que cae en una posición impar.
#[cfg(test)]
pub fn build_app(id: &str) -> Vec<u8> {
    let mut list = vec![0x14, 0, 0x1F, 0x80, 0x9B];
    for text in [id.split('!').next().unwrap_or(id), id] {
        list.extend([0x1F, 0, 0, 0]);
        list.extend((text.encode_utf16().count() as u32 + 1).to_le_bytes());
        list.extend(utf16_z_bytes(text));
    }
    let mut out = HEADER_SIZE.to_le_bytes().to_vec();
    out.extend(CLSID);
    out.extend((HAS_ID_LIST | IS_UNICODE).to_le_bytes());
    out.resize(HEADER_SIZE as usize, 0);
    out.extend((list.len() as u16).to_le_bytes());
    out.extend(list);
    out.extend([0; 4]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iconos_de_apps_de_la_store() {
        let app = |id: &str| parse(&build_app(id)).unwrap().app;
        assert_eq!(app("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App").as_deref(), Some("5319275A.WhatsAppDesktop_cv1g1gvanyjgm"));
        assert_eq!(app("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel").as_deref(), Some("windows.immersivecontrolpanel_cw5n1h2txyewy"));
        for other in ["Fotos de vacaciones!", "_cv1g1gvanyjgm!App", "Foto_CV1G1GVANYJGM!App", "Foto_cv1g1gvanyjg!App", "Foto_cv1g1gvanyjgm", "!"] {
            assert_eq!(app(other), None, "{other}");
        }
        let by_hand = |args: &str| parse(&build(r"C:\Windows\explorer.exe", None, Some(args), None)).unwrap().app;
        assert_eq!(by_hand(r"shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify").as_deref(), Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0"));
        assert_eq!(by_hand(r"C:\Users\Ana"), None);
        assert_eq!(by_hand("--vigila SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), None, "es de otro programa, que la usa");
        // Cortado por cualquier sitio, no falla.
        let b = build_app("Acme.Foo_cv1g1gvanyjgm!App");
        (0..b.len()).for_each(|n| drop(parse(&b[..n])));
    }

    #[test]
    fn iconos_que_abren_una_direccion() {
        let link = |url: &str, icon: Option<&str>| Some(UrlLink { url: url.into(), icon: icon.map(Into::into) });
        let steam = "[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,0\r\n[InternetShortcut]\r\nIDList=\r\nIconIndex=0\r\nURL=steam://rungameid/730\r\nIconFile=C:\\Program Files (x86)\\Steam\\steam\\games\\a.ico\r\n";
        assert_eq!(parse_url(steam), link("steam://rungameid/730", Some(r"C:\Program Files (x86)\Steam\steam\games\a.ico")));
        assert_eq!(parse_url("\u{FEFF}[internetshortcut]\nurl = https://a.b/?c=d \niconfile=\n"), link("https://a.b/?c=d", None));
        for bad in ["", "URL=steam://run/1", "[Otra]\nURL=steam://run/1", "[InternetShortcut]\nURL=\nIconFile=x.ico", "[InternetShortcut]\n=\n"] {
            assert_eq!(parse_url(bad), None, "{bad:?}");
        }
        let (dirs, fs) = (crate::platform::KnownDirs::standard("Ana"), std::sync::Arc::new(crate::mem::MemFs::new()));
        let p = Platform { reg: std::sync::Arc::new(crate::mem::MemRegistry::new()), fs: fs.clone(), sys: std::sync::Arc::new(crate::mem::NullSystem::default()), env: std::sync::Arc::new(dirs.env_map()), dirs, demo: false };
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("[InternetShortcut]\r\nURL=steam://run/1\r\nIconFile=C:\\Ñ.exe".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        fs.add_file_bytes(r"C:\a.url", wide, std::time::SystemTime::now()).add_file_bytes(r"C:\b.url", vec![b'[', 0xFF, 0, 0xFE], std::time::SystemTime::now());
        assert_eq!(read_url(&p, r"C:\a.url"), link("steam://run/1", Some(r"C:\Ñ.exe")));
        assert_eq!((read_url(&p, r"C:\b.url"), read_url(&p, r"C:\no.url")), (None, None));
    }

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

    /// Un acceso directo antiguo: sin destino Unicode, con la letra «ñ» en Windows-1252.
    #[test]
    fn destino_sin_unicode() {
        let mut info: Vec<u8> = Vec::new();
        let target = b"C:\\Espa\xF1a\\a.exe\0";
        for v in [0x1C + 0x11 + target.len() as u32 + 1, 0x1C, 1, 0x1C, 0x1C + 0x11, 0, 0x1C + 0x11 + target.len() as u32, 0x11, 3, 0xCAFE_F00D, 0x10] {
            info.extend_from_slice(&v.to_le_bytes());
        }
        info.push(0);
        info.extend_from_slice(target);
        info.push(0);
        let mut b = Vec::new();
        b.extend_from_slice(&HEADER_SIZE.to_le_bytes());
        b.extend_from_slice(&CLSID);
        b.extend_from_slice(&(HAS_LINK_INFO | HAS_DARWIN_ID).to_le_bytes());
        b.resize(HEADER_SIZE as usize, 0);
        b.extend_from_slice(&info);
        // Equipo donde se hizo.
        for v in [0x60u32, 0xA000_0003, 0x58, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let mut machine = b"portatil-luis".to_vec();
        machine.resize(0x50, 0);
        b.extend_from_slice(&machine);
        b.extend_from_slice(&[0; 4]);
        let l = parse(&b).unwrap();
        assert_eq!(l.raw_target.as_deref(), Some(&b"C:\\Espa\xF1a\\a.exe"[..]));
        assert_eq!(l.target.as_deref(), Some(r"C:\España\a.exe"));
        assert_eq!(l.volume_serial, Some(0xCAFE_F00D));
        assert_eq!(l.machine.as_deref(), Some("portatil-luis"));
        assert!(l.advertised);
        for n in 0..b.len() {
            let _ = parse(&b[..n]);
        }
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
