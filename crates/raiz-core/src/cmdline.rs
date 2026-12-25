//! Comandos de desinstalación: separar ejecutable y argumentos, detectar el instalador y
//! construir la línea de comandos (silenciosa si es posible).
use crate::model::{InstallerKind, Program, UninstallCommand};
use crate::wait;
use crate::platform::{Platform, RegValue};
use crate::winpath;

const NSIS_SCAN_BYTES: usize = 4 * 1024 * 1024;

/// ¿Es un archivo? Para [`split_command`]: como Windows, una carpeta (`C:\Acme\Foo`) no corta la
/// ruta sin comillas de `C:\Acme\Foo Beta\x.exe`.
pub fn is_file(p: &Platform, path: &str) -> bool {
    p.fs.stat(path).is_some_and(|e| !e.is_dir)
}

/// Separa ejecutable y argumentos de un comando, resolviendo rutas sin comillas con espacios.
pub fn split_command(cmd: &str, exists: &dyn Fn(&str) -> bool) -> Option<(String, String)> {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return None;
    }
    if let Some(rest) = cmd.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => {
                let exe = rest[..end].trim().to_string();
                if exe.is_empty() {
                    return None;
                }
                Some((exe, rest[end + 1..].trim().to_string()))
            }
            None => Some((rest.trim().to_string(), String::new())),
        };
    }
    // Prefijos cada vez más largos, cortando en espacios.
    for (i, c) in cmd.char_indices() {
        if c == ' ' {
            let cand = cmd[..i].trim_end();
            if !cand.is_empty() && exists(cand) {
                return Some((cand.to_string(), cmd[i..].trim().to_string()));
            }
        }
    }
    if exists(cmd) {
        return Some((cmd.to_string(), String::new()));
    }
    // Sin coincidencias: primer token que acabe en .exe.
    let mut pos = 0;
    for tok in cmd.split(' ') {
        let end = pos + tok.len();
        if tok.to_ascii_lowercase().ends_with(".exe") {
            return Some((cmd[..end].to_string(), cmd[end..].trim().to_string()));
        }
        pos = end + 1;
    }
    match cmd.find(' ') {
        Some(i) => Some((cmd[..i].to_string(), cmd[i..].trim().to_string())),
        None => Some((cmd.to_string(), String::new())),
    }
}

fn parse_guid(code: &str) -> Option<String> {
    let t = code.trim().trim_start_matches('{').trim_end_matches('}');
    let b = t.as_bytes();
    if b.len() != 36 {
        return None;
    }
    for (i, &c) in b.iter().enumerate() {
        let ok = if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() };
        if !ok {
            return None;
        }
    }
    Some(t.to_ascii_uppercase())
}

/// `{12345678-ABCD-...}` → GUID empaquetado de Windows Installer.
pub fn pack_guid(code: &str) -> Option<String> {
    let g = parse_guid(code)?;
    let parts: Vec<&str> = g.split('-').collect();
    let mut out = String::with_capacity(32);
    for p in &parts[..3] {
        out.extend(p.chars().rev());
    }
    for p in &parts[3..] {
        let c: Vec<char> = p.chars().collect();
        for pair in c.chunks(2) {
            out.push(pair[1]);
            out.push(pair[0]);
        }
    }
    Some(out)
}

/// Extrae el `{GUID}` de `MsiExec.exe /I{...}` o `/X{...}`, en mayúsculas y con llaves.
pub fn msi_code_from(uninstall_string: &str) -> Option<String> {
    if !uninstall_string.to_ascii_lowercase().contains("msiexec") {
        return None;
    }
    let mut from = 0;
    while let Some(i) = uninstall_string[from..].find('{') {
        let start = from + i;
        let rest = &uninstall_string[start..];
        if let Some(end) = rest.find('}')
            && let Some(g) = parse_guid(&rest[..=end]) {
            return Some(format!("{{{g}}}"));
        }
        from = start + 1;
    }
    None
}

fn is_msiexec(exe: &str) -> bool {
    let n = winpath::file_name(exe).to_ascii_lowercase();
    n == "msiexec.exe" || n == "msiexec"
}

/// Detecta con qué se creó el instalador. `uninstall_exe` es el ejecutable del desinstalador.
pub fn detect_installer(p: &Platform, key_name: &str, values: &[RegValue], uninstall_exe: Option<&str>) -> InstallerKind {
    let find = |n: &str| values.iter().find(|v| v.name.eq_ignore_ascii_case(n));
    let command = find("UninstallString").and_then(|v| v.as_string()).unwrap_or_default();
    let command_l = command.to_ascii_lowercase();
    let exe_l = uninstall_exe.unwrap_or("").to_ascii_lowercase();
    let exe_name = uninstall_exe.map(winpath::file_name).unwrap_or_default().to_ascii_lowercase();

    if find("WindowsInstaller").and_then(|v| v.as_u32()) == Some(1)
        || command_l.contains("msiexec")
        || exe_l.contains("msiexec")
    {
        return InstallerKind::Msi;
    }
    if key_name.to_ascii_lowercase().ends_with("_is1") || find("Inno Setup: App Path").is_some() {
        return InstallerKind::Inno;
    }
    if exe_name == "update.exe" && command_l.contains("--uninstall") {
        return InstallerKind::Squirrel;
    }
    if values.iter().any(|v| v.name.to_ascii_lowercase().starts_with("installshield_"))
        || command_l.contains("-runfromtemp")
        || command_l.contains("installshield")
        || exe_l.contains("installshield")
    {
        return InstallerKind::InstallShield;
    }
    if let Some(exe) = uninstall_exe
        && let Some(data) = p.fs.read_file(exe, NSIS_SCAN_BYTES)
        && (contains_bytes(&data, b"Nullsoft") || contains_bytes(&data, b"NSIS")) {
        return InstallerKind::Nsis;
    }
    InstallerKind::Unknown
}

fn contains_bytes(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn quote_line(exe: &str, args: &str) -> String {
    if args.is_empty() { format!("\"{exe}\"") } else { format!("\"{exe}\" {args}") }
}

fn has_flag(args: &str, flag: &str) -> bool {
    args.split_whitespace().any(|t| t.eq_ignore_ascii_case(flag))
}

/// `RunDll32` o `MsiExec.exe` sin ruta: Windows los busca en System32 y en Windows.
pub fn resolve_bare_exe(p: &Platform, exe: &str) -> String {
    if exe.contains('\\') || exe.contains('/') || p.fs.exists(exe) {
        return exe.to_string();
    }
    let names = if winpath::extension(exe).is_some() { vec![exe.to_string()] } else { vec![format!("{exe}.exe"), exe.to_string()] };
    for dir in [&p.dirs.system32, &p.dirs.windows] {
        if dir.is_empty() {
            continue;
        }
        for n in &names {
            let cand = winpath::join(dir, n);
            if p.fs.exists(&cand) {
                return cand;
            }
        }
    }
    exe.to_string()
}

pub fn build_uninstall_command(p: &Platform, prog: &Program, silent: bool) -> Option<UninstallCommand> {
    let us = prog.uninstall_string.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let quiet = prog.quiet_uninstall_string.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if us.is_none() && quiet.is_none() {
        return None;
    }
    if let Some(code) = prog.msi_product_code.as_deref().and_then(parse_guid) {
        let exe = winpath::clean(&format!("{}\\msiexec.exe", p.dirs.system32));
        let mut args = format!("/x {{{code}}}");
        if silent {
            args.push_str(" /qn /norestart");
        }
        return Some(UninstallCommand { command_line: quote_line(&exe, &args), exe, silent, url: None, launcher: None });
    }
    let use_quiet = silent && quiet.is_some();
    let raw = if use_quiet { quiet? } else { us.or(quiet)? };
    let expanded = p.expand(raw);
    // Solo una dirección («steam://uninstall/730»): la abre su lanzador.
    if let Some(url) = wait::launcher_url(&expanded) {
        let launcher = Some(wait::launcher_name(&url, ""));
        return Some(UninstallCommand { exe: String::new(), command_line: url.clone(), silent: false, url: Some(url), launcher });
    }
    let (exe_raw, mut args) = split_command(&expanded, &|s| is_file(p, s))?;
    let exe = resolve_bare_exe(p, &winpath::clean(&exe_raw));
    if !is_msiexec(&exe) && !p.fs.exists(&exe) {
        return None;
    }
    // «steam.exe steam://uninstall/730»: el lanzador se queda abierto para siempre, así que no
    // se espera a su proceso; se le pasa la dirección y se espera a que el juego desaparezca.
    if let Some(url) = args.split_whitespace().next().and_then(wait::launcher_url) {
        let launcher = Some(wait::launcher_name(&url, &exe));
        return Some(UninstallCommand { command_line: quote_line(&exe, &args), exe, silent: false, url: Some(url), launcher });
    }
    let mut is_silent = use_quiet;
    if silent && !use_quiet {
        let extra: Option<&str> = match prog.installer {
            InstallerKind::Inno if !has_flag(&args, "/VERYSILENT") => Some("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"),
            InstallerKind::Nsis if !has_flag(&args, "/S") => Some("/S"),
            InstallerKind::Squirrel if !has_flag(&args, "-s") => Some("-s"),
            _ => None,
        };
        let capable = matches!(prog.installer, InstallerKind::Inno | InstallerKind::Nsis | InstallerKind::Squirrel);
        if let Some(e) = extra {
            if !args.is_empty() {
                args.push(' ');
            }
            args.push_str(e);
        }
        is_silent = capable;
    }
    Some(UninstallCommand { command_line: quote_line(&exe, &args), exe, silent: is_silent, url: None, launcher: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::model::{ProgramSource, Hive, RegKeyRef};
    use crate::platform::KnownDirs;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::SystemTime;

    fn plat(fs: MemFs) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform {
            reg: Arc::new(MemRegistry::new()),
            fs: Arc::new(fs),
            sys: Arc::new(NullSystem::default()),
            env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
            dirs,
            demo: true,
        }
    }

    fn prog(us: Option<&str>, kind: InstallerKind) -> Program {
        Program {
            id: "reg:HKLM64:x".into(),
            name: "X".into(),
            publisher: None,
            version: None,
            install_location: None,
            uninstall_string: us.map(String::from),
            quiet_uninstall_string: None,
            display_icon: None,
            install_date: None,
            estimated_size: None,
            registry_key: Some(RegKeyRef::new(Hive::LocalMachine, "x")),
            msi_product_code: None,
            installer: kind,
            source: ProgramSource::Registry,
            is_runtime: false,
            is_broken: false,
            store: None,
            website: None,
        }
    }

    #[test]
    fn splits() {
        let ex = |s: &str| s == r"C:\Program Files\Foo\unins.exe";
        assert_eq!(
            split_command(r#""C:\a b\x.exe" /S /y"#, &ex),
            Some((r"C:\a b\x.exe".into(), "/S /y".into()))
        );
        assert_eq!(
            split_command(r"C:\Program Files\Foo\unins.exe /x", &ex),
            Some((r"C:\Program Files\Foo\unins.exe".into(), "/x".into()))
        );
        let none = |_: &str| false;
        assert_eq!(
            split_command(r"C:\Program Files\Foo\Un.EXE /x /y", &none),
            Some((r"C:\Program Files\Foo\Un.EXE".into(), "/x /y".into()))
        );
        assert_eq!(split_command("foo bar baz", &none), Some(("foo".into(), "bar baz".into())));
        assert_eq!(split_command("solo", &none), Some(("solo".into(), String::new())));
        assert_eq!(split_command("   ", &none), None);
    }

    #[test]
    fn guids() {
        assert_eq!(
            pack_guid("{AC76BA86-1033-1033-7760-BC15014EA700}").as_deref(),
            Some("68AB67CA330133017706CB5110E47A00")
        );
        assert_eq!(
            pack_guid("ac76ba86-1033-1033-7760-bc15014ea700").as_deref(),
            Some("68AB67CA330133017706CB5110E47A00")
        );
        // Vector real de Adobe Reader (la clave en HKCR\Installer\Products).
        assert_eq!(
            pack_guid("{AC76BA86-7AD7-1033-7B44-A90000000001}").as_deref(),
            Some("68AB67CA7DA73301B7449A0000000010")
        );
        assert_eq!(pack_guid("nope"), None);
        assert_eq!(
            msi_code_from("MsiExec.exe /X{ac76ba86-1033-1033-7760-bc15014ea700}").as_deref(),
            Some("{AC76BA86-1033-1033-7760-BC15014EA700}")
        );
        assert_eq!(msi_code_from("MsiExec.exe /I{zzz}"), None);
        assert_eq!(msi_code_from("foo.exe {AC76BA86-1033-1033-7760-BC15014EA700}"), None);
    }

    #[test]
    fn detects() {
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        let mut nsis = vec![0u8; 100];
        nsis.extend_from_slice(b"Nullsoft Install System");
        fs.add_file_bytes(r"C:\N\uninst.exe", nsis, t);
        fs.add_file_bytes(r"C:\P\uninst.exe", vec![1, 2, 3], t);
        let p = plat(fs);
        assert_eq!(detect_installer(&p, "x", &[RegValue::dword("WindowsInstaller", 1)], None), InstallerKind::Msi);
        assert_eq!(detect_installer(&p, "App_is1", &[], None), InstallerKind::Inno);
        assert_eq!(detect_installer(&p, "x", &[RegValue::sz("Inno Setup: App Path", "C:\\a")], None), InstallerKind::Inno);
        assert_eq!(
            detect_installer(&p, "x", &[RegValue::sz("UninstallString", r"C:\u\Update.exe --uninstall")], Some(r"C:\u\Update.exe")),
            InstallerKind::Squirrel
        );
        assert_eq!(
            detect_installer(&p, "x", &[RegValue::sz("InstallShield_Setup", "1")], None),
            InstallerKind::InstallShield
        );
        assert_eq!(detect_installer(&p, "x", &[], Some(r"C:\N\uninst.exe")), InstallerKind::Nsis);
        assert_eq!(detect_installer(&p, "x", &[], Some(r"C:\P\uninst.exe")), InstallerKind::Unknown);
    }

    #[test]
    fn builds() {
        let fs = MemFs::new();
        fs.add_file(r"C:\Program Files\Foo\unins000.exe", 10, SystemTime::UNIX_EPOCH);
        let p = plat(fs);
        // Ruta sin comillas con espacios + Inno silencioso
        let pr = prog(Some(r"C:\Program Files\Foo\unins000.exe /SILENT"), InstallerKind::Inno);
        let c = build_uninstall_command(&p, &pr, true).unwrap();
        assert_eq!(c.exe, r"C:\Program Files\Foo\unins000.exe");
        assert_eq!(
            c.command_line,
            r#""C:\Program Files\Foo\unins000.exe" /SILENT /VERYSILENT /SUPPRESSMSGBOXES /NORESTART"#
        );
        assert!(c.silent);
        // %VAR%
        let pr = prog(Some(r#""%ProgramFiles%\Foo\unins000.exe""#), InstallerKind::Nsis);
        let c = build_uninstall_command(&p, &pr, true).unwrap();
        assert_eq!(c.command_line, r#""C:\Program Files\Foo\unins000.exe" /S"#);
        // no silencioso
        let c = build_uninstall_command(&p, &pr, false).unwrap();
        assert!(!c.silent);
        assert_eq!(c.command_line, r#""C:\Program Files\Foo\unins000.exe""#);
        // InstallShield: sin modo silencioso
        let pr = prog(Some(r#""C:\Program Files\Foo\unins000.exe" -runfromtemp"#), InstallerKind::InstallShield);
        let c = build_uninstall_command(&p, &pr, true).unwrap();
        assert!(!c.silent);
        // Squirrel
        let pr = prog(Some(r#""C:\Program Files\Foo\unins000.exe" --uninstall"#), InstallerKind::Squirrel);
        assert!(build_uninstall_command(&p, &pr, true).unwrap().command_line.ends_with("--uninstall -s"));
        // Quiet
        let mut pr = prog(Some(r"C:\nope.exe"), InstallerKind::Unknown);
        pr.quiet_uninstall_string = Some(r#""C:\Program Files\Foo\unins000.exe" /quiet"#.into());
        let c = build_uninstall_command(&p, &pr, true).unwrap();
        assert!(c.silent);
        assert!(c.command_line.ends_with("/quiet"));
        // Desinstalador ausente
        let pr = prog(Some(r"C:\nope\u.exe /x"), InstallerKind::Unknown);
        assert!(build_uninstall_command(&p, &pr, false).is_none());
        // Sin cadenas
        assert!(build_uninstall_command(&p, &prog(None, InstallerKind::Unknown), false).is_none());
        // MSI
        let mut pr = prog(Some("MsiExec.exe /I{AC76BA86-1033-1033-7760-BC15014EA700}"), InstallerKind::Msi);
        pr.msi_product_code = Some("{AC76BA86-1033-1033-7760-BC15014EA700}".into());
        let c = build_uninstall_command(&p, &pr, true).unwrap();
        assert_eq!(
            c.command_line,
            r#""C:\Windows\System32\msiexec.exe" /x {AC76BA86-1033-1033-7760-BC15014EA700} /qn /norestart"#
        );
        assert!(c.silent);
        let c = build_uninstall_command(&p, &pr, false).unwrap();
        assert!(!c.silent && !c.command_line.contains("/qn"));
    }
    #[test]
    fn steam_games_go_through_the_launcher() {
        let steam = r"C:\Program Files (x86)\Steam\steam.exe";
        let fs = MemFs::new();
        fs.add_file(steam, 10, std::time::SystemTime::UNIX_EPOCH);
        let p = plat(fs);
        let pr = prog(Some(&format!(r#""{steam}" steam://uninstall/730"#)), InstallerKind::Unknown);
        for silent in [false, true] {
            let c = build_uninstall_command(&p, &pr, silent).unwrap();
            assert_eq!(c.url.as_deref(), Some("steam://uninstall/730"));
            assert_eq!(c.launcher.as_deref(), Some("Steam"));
            assert!(!c.silent, "el lanzador siempre pide confirmación");
        }
        // Solo la dirección, sin ejecutable delante.
        let c = build_uninstall_command(&p, &prog(Some("steam://uninstall/730"), InstallerKind::Unknown), false).unwrap();
        assert_eq!(c.url.as_deref(), Some("steam://uninstall/730"));
        // Un desinstalador normal no es un lanzador.
        let unins = r"C:\Program Files (x86)\Steam\uninstall.exe";
        let fs = MemFs::new();
        fs.add_file(unins, 10, std::time::SystemTime::UNIX_EPOCH);
        let c = build_uninstall_command(&plat(fs), &prog(Some(unins), InstallerKind::Nsis), false).unwrap();
        assert!(c.url.is_none() && c.launcher.is_none());
    }

    #[test]
    fn launcher_missing_means_no_uninstaller() {
        // Si Steam ya no está, nadie puede atender la orden.
        let pr = prog(Some(r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/730"#), InstallerKind::Unknown);
        assert!(build_uninstall_command(&plat(MemFs::new()), &pr, false).is_none());
    }
}
