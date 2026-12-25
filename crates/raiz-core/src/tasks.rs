//! Tareas programadas: lectura de los XML de `System32\Tasks`.
use crate::platform::Platform;
use crate::winpath;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskInfo {
    pub name: String,
    pub file: String,
    /// Órdenes, argumentos y carpetas de trabajo, con las variables resueltas.
    pub commands: Vec<String>,
    /// Los programas que ejecuta, como están escritos: (orden, argumentos).
    pub execs: Vec<(String, String)>,
    /// También hace algo que no es ejecutar un programa.
    pub other_actions: bool,
    /// Salta al encender el equipo o cuando entra el usuario del escritorio.
    pub runs_at_logon_or_boot: bool,
    /// Lo que dice `<Enabled>` dentro de `<Settings>`; sin él, activada.
    pub enabled: bool,
    /// Se ejecuta con la cuenta del usuario del escritorio.
    pub mine: bool,
    /// Lleva una contraseña guardada: si se quitara, no se podría devolver.
    pub stored_password: bool,
}

const MAX_TASK_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 8;

pub(crate) fn decode_text(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        return decode_utf16(&bytes[2..]);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    // UTF-16 LE sin BOM: segundo byte nulo en el principio.
    if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 && bytes[0] != 0 {
        return decode_utf16(bytes);
    }
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    String::from_utf8_lossy(b).into_owned()
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let mut done = false;
        for (ent, ch) in [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&apos;", '\'')] {
            if let Some(after) = tail.strip_prefix(ent) {
                out.push(ch);
                rest = after;
                done = true;
                break;
            }
        }
        if !done {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Lo de dentro de cada `<tag>...</tag>` (el tag exacto). Vacío si es `<tag/>`.
fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    elements(xml, tag).into_iter().map(|(_, body)| body).collect()
}

/// Cada `<tag ...>...</tag>`: lo que lleva la etiqueta y lo de dentro.
pub(crate) fn elements<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = xml[pos..].find(&open) {
        let start = pos + i + open.len();
        let Some(c) = xml[start..].chars().next() else { break };
        if c != '>' && !c.is_whitespace() && c != '/' {
            pos = start;
            continue;
        }
        let Some(gt) = xml[start..].find('>') else { break };
        let body_start = start + gt + 1;
        if xml[start..start + gt].ends_with('/') {
            out.push((&xml[start..start + gt - 1], ""));
            pos = body_start;
            continue;
        }
        let Some(end) = xml[body_start..].find(&close) else { break };
        out.push((&xml[start..start + gt], xml[body_start..body_start + end].trim()));
        pos = body_start + end + close.len();
    }
    out
}

/// Texto del primer `<tag>`, si dice algo.
pub(crate) fn text_of(xml: &str, tag: &str) -> Option<String> {
    blocks(xml, tag).first().map(|t| decode_entities(t)).filter(|t| !t.is_empty())
}

/// ¿Está activado? Sin `<Enabled>`, sí.
fn is_enabled(xml: &str) -> bool {
    text_of(xml, "Enabled").is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "false" | "0"))
}

/// Una tarea, sin nada que dependa del equipo.
#[derive(Debug, Default)]
struct Parsed {
    /// (orden, argumentos, carpeta de trabajo)
    execs: Vec<(String, String, String)>,
    other_actions: bool,
    boot: bool,
    /// Cuenta que hace saltar cada disparador de inicio de sesión. Vacía: cualquiera.
    logons: Vec<String>,
    enabled: bool,
    user: Option<String>,
    stored_password: bool,
}

fn parse_xml(xml: &str) -> Parsed {
    let on = |tag: &str| blocks(xml, tag).into_iter().filter(|t| is_enabled(t)).collect::<Vec<_>>();
    let part = |x: &str, tag: &str| text_of(x, tag).unwrap_or_default();
    Parsed {
        execs: blocks(xml, "Exec").iter().map(|x| (part(x, "Command"), part(x, "Arguments"), part(x, "WorkingDirectory"))).filter(|e| !e.0.is_empty()).collect(),
        other_actions: ["ComHandler", "SendEmail", "ShowMessage"].iter().any(|t| !blocks(xml, t).is_empty()),
        boot: !on("BootTrigger").is_empty(),
        logons: on("LogonTrigger").iter().map(|t| part(t, "UserId")).collect(),
        // Los disparadores tienen su propio `<Enabled>`: aquí solo cuenta el de los ajustes.
        enabled: blocks(xml, "Settings").first().is_none_or(|s| is_enabled(s)),
        user: blocks(xml, "Principal").first().and_then(|x| text_of(x, "UserId")),
        stored_password: matches!(text_of(xml, "LogonType").as_deref(), Some("Password" | "InteractiveTokenOrPassword")),
    }
}

/// ¿`who` (un SID, `EQUIPO\nombre` o `nombre`) es el usuario del escritorio? `None`: no se sabe.
fn is_me(who: &str, sid: Option<&str>, name: Option<&str>) -> Option<bool> {
    if who.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("S-1-")) {
        return sid.map(|s| s.eq_ignore_ascii_case(who));
    }
    let short = who.rsplit('\\').next().unwrap_or(who).to_lowercase();
    name.map(|n| n.to_lowercase() == short)
}

/// Tareas programadas de terceros (se omite `Microsoft`).
pub fn list_tasks(p: &Platform) -> Vec<TaskInfo> {
    let (sid, name) = (p.sys.user_sid(), p.env.get("username"));
    let me = |who: &str| is_me(who, sid.as_deref(), name.map(String::as_str));
    let root = winpath::clean(&format!("{}\\Tasks", p.dirs.system32));
    let mut out = Vec::new();
    let mut stack = vec![(root.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        for e in p.fs.list_dir(&dir) {
            if e.is_link {
                continue;
            }
            if e.is_dir {
                if depth == 0 && e.name.eq_ignore_ascii_case("Microsoft") {
                    continue;
                }
                if depth + 1 < MAX_DEPTH {
                    stack.push((e.path, depth + 1));
                }
                continue;
            }
            let Some(data) = p.fs.read_file(&e.path, MAX_TASK_BYTES) else { continue };
            let t = parse_xml(&decode_text(&data));
            let rel = winpath::clean(&e.path);
            let rel = if winpath::norm(&rel).starts_with(&format!("{}\\", winpath::norm(&root))) {
                rel[root.len()..].to_string()
            } else {
                format!("\\{}", e.name)
            };
            out.push(TaskInfo {
                name: rel,
                file: e.path.clone(),
                commands: t.execs.iter().flat_map(|(c, a, w)| [c, a, w]).filter(|s| !s.is_empty()).map(|s| p.expand(s)).collect(),
                other_actions: t.other_actions,
                runs_at_logon_or_boot: t.boot || t.logons.iter().any(|u| u.is_empty() || me(u) != Some(false)),
                enabled: t.enabled,
                mine: t.user.is_some_and(|u| me(&u) == Some(true)),
                stored_password: t.stored_password,
                execs: t.execs.into_iter().map(|(c, a, _)| (c, a)).collect(),
            });
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// XML de tarea válido en UTF-16 LE con BOM.
pub fn build_task_xml(command: &str, arguments: &str, logon: bool) -> Vec<u8> {
    let trigger = if logon { "<LogonTrigger><Enabled>true</Enabled></LogonTrigger>" } else { "<TimeTrigger><StartBoundary>2024-01-01T00:00:00</StartBoundary><Enabled>true</Enabled></TimeTrigger>" };
    let args = if arguments.is_empty() { String::new() } else { format!("<Arguments>{}</Arguments>", xml_escape(arguments)) };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n  <Triggers>{trigger}</Triggers>\r\n  <Actions Context=\"Author\">\r\n    <Exec>\r\n      <Command>{}</Command>\r\n      {args}\r\n    </Exec>\r\n  </Actions>\r\n</Task>\r\n",
        xml_escape(command)
    );
    let mut out = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::KnownDirs;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::SystemTime;

    fn parse(bytes: &[u8]) -> Parsed {
        parse_xml(&decode_text(bytes))
    }

    #[test]
    fn parses_utf16_and_entities() {
        let t = parse(&build_task_xml(r"C:\Program Files\A&B\x.exe", "--a \"b\" <c>", true));
        assert_eq!(t.logons, [""]);
        assert_eq!(t.execs, [(r"C:\Program Files\A&B\x.exe".to_string(), "--a \"b\" <c>".to_string(), String::new())]);
        assert!(parse(&build_task_xml("x", "", false)).logons.is_empty());
    }

    #[test]
    fn parses_utf8_and_no_bom() {
        let xml = "<Task><Triggers><BootTrigger/></Triggers><Exec><Command>%windir%\\a.exe</Command><WorkingDirectory>C:\\w</WorkingDirectory></Exec></Task>";
        let t = parse(xml.as_bytes());
        assert!(t.boot);
        assert_eq!(t.execs, [(r"%windir%\a.exe".to_string(), String::new(), r"C:\w".to_string())]);
        let raw: Vec<u8> = xml.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(parse(&raw).execs.len(), 1);
        assert!(parse(&[0xFF]).execs.is_empty());
    }

    /// Quién la hace saltar, con qué cuenta se ejecuta y si lleva contraseña guardada.
    #[test]
    fn de_quien_es() {
        let t = parse_xml(
            "<Task><Triggers><LogonTrigger><UserId>PC\\Luis</UserId></LogonTrigger><LogonTrigger><Enabled>false</Enabled></LogonTrigger><LogonTrigger /></Triggers>\
             <Principals><Principal id=\"Author\"><UserId>S-1-5-21-1-2-3-1001</UserId><LogonType>Password</LogonType></Principal></Principals>\
             <Actions><Exec><Command>a.exe</Command></Exec><ComHandler><ClassId>{1}</ClassId></ComHandler></Actions></Task>",
        );
        assert_eq!(t.logons, [r"PC\Luis", ""]);
        assert_eq!(t.user.as_deref(), Some("S-1-5-21-1-2-3-1001"));
        assert!(t.stored_password && t.other_actions && t.enabled);
        assert_eq!(is_me("S-1-5-21-1-2-3-1001", Some("s-1-5-21-1-2-3-1001"), None), Some(true));
        assert_eq!(is_me("S-1-5-21-1-2-3-1001", None, Some("Ana")), None);
        assert_eq!(is_me(r"PC\ana", None, Some("Ana")), Some(true));
        assert_eq!(is_me("Luis", None, Some("Ana")), Some(false));
        assert_eq!(is_me("Luis", None, None), None);
    }

    #[test]
    fn enabled_only_counts_in_settings() {
        let en = |x: &str| parse_xml(x).enabled;
        assert!(en("<Task><Triggers><LogonTrigger><Enabled>false</Enabled></LogonTrigger></Triggers><Settings><Enabled>true</Enabled></Settings></Task>"));
        assert!(!en("<Task><Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers><Settings><Hidden>false</Hidden><Enabled> False </Enabled></Settings></Task>"));
        assert!(!en("<Task><Settings><Enabled>0</Enabled></Settings></Task>"));
        assert!(en("<Task><Triggers><LogonTrigger><Enabled>false</Enabled></LogonTrigger></Triggers></Task>"));
        assert!(en("<Task><Settings/></Task>"));
        assert!(en("<Task><Settings><Hidden>true</Hidden></Settings></Task>"));
        assert!(en(""));
    }

    #[test]
    fn lists_skipping_microsoft() {
        let dirs = KnownDirs::standard("Ana");
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        fs.add_file_bytes(r"C:\Windows\System32\Tasks\Mozilla\Firefox Agent", build_task_xml(r"%ProgramFiles%\Mozilla\agent.exe", "-x", true), t);
        fs.add_file_bytes(r"C:\Windows\System32\Tasks\Top", build_task_xml(r"C:\t.exe", "", false), t);
        fs.add_file_bytes(r"C:\Windows\System32\Tasks\Microsoft\Windows\X", build_task_xml(r"C:\m.exe", "", true), t);
        fs.add_link(r"C:\Windows\System32\Tasks\Lnk", t);
        let p = Platform {
            reg: Arc::new(MemRegistry::new()),
            fs: Arc::new(fs),
            sys: Arc::new(NullSystem::default()),
            env: Arc::new(dirs.env_map().into_iter().collect::<HashMap<_, _>>()),
            dirs,
            demo: true,
        };
        let tasks = list_tasks(&p);
        assert_eq!(tasks.len(), 2);
        let ff = tasks.iter().find(|t| t.name == r"\Mozilla\Firefox Agent").unwrap();
        assert!(ff.runs_at_logon_or_boot);
        assert_eq!(ff.commands[0], r"C:\Program Files\Mozilla\agent.exe");
        assert!(tasks.iter().any(|t| t.name == r"\Top"));
    }
}
