//! Tareas programadas: lectura de los XML de `System32\Tasks`.
use crate::platform::Platform;
use crate::winpath;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskInfo {
    pub name: String,
    pub file: String,
    pub commands: Vec<String>,
    pub runs_at_logon_or_boot: bool,
    /// Lo que dice `<Enabled>` dentro de `<Settings>`; sin él, activada.
    pub enabled: bool,
}

const MAX_TASK_BYTES: usize = 1024 * 1024;
const MAX_DEPTH: usize = 8;

fn decode_text(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        return decode_utf16(&bytes[2..]);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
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
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn decode_entities(s: &str) -> String {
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

/// Textos de todas las apariciones de `<tag>...</tag>` (el tag exacto, sin atributos de otros).
fn extract_all(xml: &str, tag: &str) -> Vec<String> {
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
            pos = body_start;
            continue;
        }
        let Some(end) = xml[body_start..].find(&close) else { break };
        out.push(decode_entities(xml[body_start..body_start + end].trim()));
        pos = body_start + end + close.len();
    }
    out
}

/// Comandos, argumentos y directorios de trabajo de una tarea, y si arranca con Windows o al iniciar sesión.
pub fn parse_task_xml(bytes: &[u8]) -> (Vec<String>, bool) {
    let (cmds, logon, _) = parse_xml(&decode_text(bytes));
    (cmds, logon)
}

/// Como [`parse_task_xml`], más si la tarea está activada. Los disparadores tienen su propio
/// `<Enabled>`; solo cuenta el de `<Settings>`.
fn parse_xml(xml: &str) -> (Vec<String>, bool, bool) {
    let mut cmds = Vec::new();
    for tag in ["Command", "Arguments", "WorkingDirectory"] {
        for v in extract_all(xml, tag) {
            if !v.is_empty() {
                cmds.push(v);
            }
        }
    }
    let logon = xml.contains("<LogonTrigger") || xml.contains("<BootTrigger");
    let enabled = extract_all(xml, "Settings")
        .first()
        .and_then(|s| extract_all(s, "Enabled").into_iter().next())
        .is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "false" | "0"));
    (cmds, logon, enabled)
}

/// Tareas programadas de terceros (se omite `Microsoft`).
pub fn list_tasks(p: &Platform) -> Vec<TaskInfo> {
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
            let (cmds, logon, enabled) = parse_xml(&decode_text(&data));
            let rel = winpath::clean(&e.path);
            let rel = if winpath::norm(&rel).starts_with(&format!("{}\\", winpath::norm(&root))) {
                rel[root.len()..].to_string()
            } else {
                format!("\\{}", e.name)
            };
            out.push(TaskInfo {
                name: rel,
                file: e.path.clone(),
                commands: cmds.iter().map(|c| p.expand(c)).collect(),
                runs_at_logon_or_boot: logon,
                enabled,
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

    #[test]
    fn parses_utf16_and_entities() {
        let b = build_task_xml(r"C:\Program Files\A&B\x.exe", "--a \"b\" <c>", true);
        let (c, logon) = parse_task_xml(&b);
        assert!(logon);
        assert_eq!(c, vec![r"C:\Program Files\A&B\x.exe".to_string(), "--a \"b\" <c>".to_string()]);
        let (_, l2) = parse_task_xml(&build_task_xml("x", "", false));
        assert!(!l2);
    }

    #[test]
    fn parses_utf8_and_no_bom() {
        let xml = "<Task><Triggers><BootTrigger/></Triggers><Exec><Command>%windir%\\a.exe</Command><WorkingDirectory>C:\\w</WorkingDirectory></Exec></Task>";
        let (c, l) = parse_task_xml(xml.as_bytes());
        assert!(l);
        assert_eq!(c.len(), 2);
        let raw: Vec<u8> = xml.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(parse_task_xml(&raw).0.len(), 2);
        assert_eq!(parse_task_xml(&[0xFF]).0.len(), 0);
    }

    #[test]
    fn enabled_only_counts_in_settings() {
        let en = |x: &str| parse_xml(x).2;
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
