//! Rastros que Windows 10 y 11 guardan aparte, casi todos identificados por la ruta completa
//! de un ejecutable. Los que solo llevan el nombre del archivo van con confianza media.

use std::collections::HashSet;

use super::*;
use crate::usage::{resolve_known_folder, rot13};

/// Claves de `HKCU` cuyos NOMBRES de valor son rutas (a veces con el GUID de una carpeta conocida).
const PATH_VALUES: &[&str] = &[
    r"Software\Microsoft\DirectX\UserGpuPreferences",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppBadgeUpdated",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppLaunch",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppSwitched",
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\ShowJumpView",
    r"Software\Microsoft\Windows\CurrentVersion\Search\JumpListData",
];
pub(crate) const NOTIFY_ICONS: &str = r"Control Panel\NotifyIconSettings";
pub(crate) const CONSENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
pub(crate) const GAMES: &str = r"System\GameConfigStore\Children";
pub(crate) const EVENT_LOG: &str = r"SYSTEM\CurrentControlSet\Services\EventLog";
pub(crate) const IFEO: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
];
pub(crate) const LOCAL_DUMPS: &str = r"SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps";
pub(crate) const TRACING: [&str; 2] = [r"SOFTWARE\Microsoft\Tracing", r"SOFTWARE\WOW6432Node\Microsoft\Tracing"];
pub(crate) const RADAR: &str = r"SOFTWARE\Microsoft\RADAR\HeapLeakDetection\DiagnosedApplications";
/// Programas que hablan con una extensión del navegador: una clave por programa, y su valor por
/// defecto es la ruta del archivo que lo describe.
const MESSAGING_HOSTS: &[&str] = &[
    r"Software\Google\Chrome\NativeMessagingHosts",
    r"Software\Chromium\NativeMessagingHosts",
    r"Software\Microsoft\Edge\NativeMessagingHosts",
    r"Software\Mozilla\NativeMessagingHosts",
    r"Software\WOW6432Node\Google\Chrome\NativeMessagingHosts",
    r"Software\WOW6432Node\Chromium\NativeMessagingHosts",
    r"Software\WOW6432Node\Microsoft\Edge\NativeMessagingHosts",
    r"Software\WOW6432Node\Mozilla\NativeMessagingHosts",
];
const USER_ASSIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
const TOASTS: &str = r"Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts";

/// Nombres de ejecutable que traen muchos programas: por el nombre no se sabe de quién son.
const COMMON_EXES: &[&str] = &[
    "setup", "install", "installer", "uninstall", "uninstaller", "uninst", "unins000", "unins001", "update", "updater",
    "upgrade", "helper", "launcher", "app", "main", "run", "start", "service", "server", "client", "agent", "host",
    "elevate", "crashpad_handler", "crashreporter", "crashhandler", "notification_helper", "node", "python", "pythonw",
    "java", "javaw", "ffmpeg", "ffprobe", "git", "bash", "sh", "curl", "wget", "ssh", "7z", "7za", "unzip", "gpg",
    "openssl", "powershell", "cmd", "vc_redist.x64", "vc_redist.x86", "dxsetup", "qtwebengineprocess",
];

/// Los `.exe` de estas carpetas, hasta cuatro niveles. `false`: no dio tiempo a verlos todos.
pub(super) fn executables(p: &Platform, dirs: &[String], limit: usize) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut seen = 0;
    let mut stack: Vec<(String, usize)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        for e in p.fs.list_dir(&dir) {
            seen += 1;
            if seen > limit {
                return (out, false);
            }
            if e.is_link {
                continue;
            }
            if e.is_dir {
                if depth < 3 {
                    stack.push((e.path, depth + 1));
                }
            } else if winpath::extension(&e.name).as_deref() == Some("exe") {
                out.push(e.path);
            }
        }
    }
    (out, true)
}

/// Texto de `Report.wer`: UTF-16 con marca de orden, o de 8 bits.
fn wer_app_path(data: &[u8]) -> Option<String> {
    let text = match data.strip_prefix(&[0xFF, 0xFE]) {
        Some(rest) => String::from_utf16_lossy(&rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
        None => String::from_utf8_lossy(data).into_owned(),
    };
    text.lines().find_map(|l| l.strip_prefix("AppPath=")).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

impl Ctx<'_> {
    pub(super) fn scan_traces(&mut self) {
        if !self.dir_norms.is_empty() {
            self.path_named_values();
            self.user_assist();
            self.notify_icons();
            self.consent_store();
            self.game_config();
            self.event_sources();
            self.debuggers_and_dumps();
            self.autoplay();
            self.messaging_hosts();
            self.error_reports();
        }
        self.associations();
        self.name_only_keys();
    }

    fn trace_value(&mut self, hive: Hive, path: String, name: String, data: String) {
        let t = Target::RegValue { hive, path, name };
        self.add(LeftoverKind::Trace, t, Confidence::High, Evidence::UsageTrace { data });
    }

    fn trace_key(&mut self, hive: Hive, path: String, data: String) {
        self.add(LeftoverKind::Trace, Target::RegKey { hive, path }, Confidence::High, Evidence::UsageTrace { data });
    }

    /// Gráficos preferidos, uso de la barra de tareas y listas de saltos.
    fn path_named_values(&mut self) {
        for path in PATH_VALUES {
            for v in self.p.reg.values(HKCU, path) {
                let file = resolve_known_folder(self.p, &v.name);
                if self.in_anchor(&file) {
                    self.trace_value(HKCU, path.to_string(), v.name, file);
                }
            }
        }
    }

    /// Lo abierto desde el menú Inicio y el escritorio: como lo anterior, pero con el nombre en ROT13.
    fn user_assist(&mut self) {
        for guid in self.p.reg.subkeys(HKCU, USER_ASSIST) {
            let path = format!(r"{USER_ASSIST}\{guid}\Count");
            for v in self.p.reg.values(HKCU, &path) {
                let file = resolve_known_folder(self.p, &rot13(&v.name));
                if self.in_anchor(&file) {
                    self.trace_value(HKCU, path.clone(), v.name, file);
                }
            }
        }
    }

    /// Iconos de la bandeja que Windows 11 recuerda.
    fn notify_icons(&mut self) {
        for id in self.p.reg.subkeys(HKCU, NOTIFY_ICONS) {
            let path = format!(r"{NOTIFY_ICONS}\{id}");
            let Some(exe) = self.p.reg.string(HKCU, &path, "ExecutablePath") else { continue };
            let exe = resolve_known_folder(self.p, &exe);
            if self.in_anchor(&exe) {
                self.trace_key(HKCU, path, exe);
            }
        }
    }

    /// Permisos de micrófono, cámara... La clave es la ruta con `#` en lugar de `\`.
    fn consent_store(&mut self) {
        let encode = |d: &str| format!("{}#", d.replace('\\', "#"));
        let ours: Vec<String> = self.dir_norms.iter().map(|d| encode(d)).collect();
        // Una carpeta ajena con `#` en el nombre (`Foo#Beta`) se escribe igual que algo de `Foo`.
        let theirs: Vec<String> = self.other_dirs.iter().filter(|(d, _)| d.contains('#')).map(|(d, _)| encode(d)).collect();
        for hive in [HKCU, HKLM] {
            for capability in self.p.reg.subkeys(hive, CONSENT) {
                let base = format!(r"{CONSENT}\{capability}\NonPackaged");
                for leaf in self.p.reg.subkeys(hive, &base) {
                    let l = leaf.to_lowercase();
                    if ours.iter().any(|d| l.starts_with(d)) && !theirs.iter().any(|d| l.starts_with(d)) {
                        self.trace_key(hive, format!(r"{base}\{leaf}"), leaf.replace('#', "\\"));
                    }
                }
            }
        }
    }

    /// Ajustes de la barra de juegos.
    fn game_config(&mut self) {
        for id in self.p.reg.subkeys(HKCU, GAMES) {
            let path = format!(r"{GAMES}\{id}");
            let Some(exe) = self.p.reg.string(HKCU, &path, "MatchedExeFullPath") else { continue };
            if self.in_anchor(&exe) {
                self.trace_key(HKCU, path, exe);
            }
        }
    }

    /// Orígenes del Visor de eventos cuyos textos están en el programa.
    fn event_sources(&mut self) {
        for log in self.p.reg.subkeys(HKLM, EVENT_LOG) {
            let lp = format!(r"{EVENT_LOG}\{log}");
            for source in self.p.reg.subkeys(HKLM, &lp) {
                let path = format!(r"{lp}\{source}");
                let Some(files) = self.p.reg.string(HKLM, &path, "EventMessageFile") else { continue };
                let mut parts = files.split(';').map(str::trim).filter(|s| !s.is_empty()).peekable();
                if parts.peek().is_some() && parts.all(|f| self.in_anchor(f)) {
                    let t = Target::RegKey { hive: HKLM, path };
                    self.add(LeftoverKind::RegistryKey, t, Confidence::High, Evidence::ReferencesInstallDir { data: files });
                }
            }
        }
    }

    /// Un «depurador» que es del programa (dejaría sin abrirse al que sustituye) y los volcados
    /// de errores que se guardan en su carpeta.
    fn debuggers_and_dumps(&mut self) {
        for base in IFEO {
            for exe in self.p.reg.subkeys(HKLM, base) {
                let path = format!(r"{base}\{exe}");
                let Some(cmd) = self.p.reg.string(HKLM, &path, "Debugger") else { continue };
                if self.refs(&cmd) {
                    let t = Target::RegValue { hive: HKLM, path, name: "Debugger".into() };
                    self.add(LeftoverKind::RegistryValue, t, Confidence::High, Evidence::ReferencesInstallDir { data: cmd });
                }
            }
        }
        for exe in self.p.reg.subkeys(HKLM, LOCAL_DUMPS) {
            let path = format!(r"{LOCAL_DUMPS}\{exe}");
            let Some(folder) = self.p.reg.string(HKLM, &path, "DumpFolder") else { continue };
            if self.in_anchor(&folder) {
                let t = Target::RegKey { hive: HKLM, path };
                self.add(LeftoverKind::RegistryKey, t, Confidence::High, Evidence::ReferencesInstallDir { data: folder });
            }
        }
    }

    /// Lo que se ofrece al meter un disco o una memoria.
    fn autoplay(&mut self) {
        for hive in [HKCU, HKLM] {
            let base = format!(r"{EXPLORER}\AutoplayHandlers");
            let mut ours = HashSet::new();
            for name in self.p.reg.subkeys(hive, &format!(r"{base}\Handlers")) {
                let path = format!(r"{base}\Handlers\{name}");
                let Some(icon) = self.p.reg.string(hive, &path, "DefaultIcon") else { continue };
                if self.refs(&icon) {
                    ours.insert(name.to_lowercase());
                    let t = Target::RegKey { hive, path };
                    self.add(LeftoverKind::FileAssociation, t, Confidence::High, Evidence::ReferencesInstallDir { data: icon });
                }
            }
            if ours.is_empty() {
                continue;
            }
            for event in self.p.reg.subkeys(hive, &format!(r"{base}\EventHandlers")) {
                let path = format!(r"{base}\EventHandlers\{event}");
                for v in self.p.reg.values(hive, &path) {
                    if ours.contains(&v.name.to_lowercase()) {
                        let t = Target::RegValue { hive, path: path.clone(), name: v.name.clone() };
                        self.add(LeftoverKind::FileAssociation, t, Confidence::High, Evidence::ReferencesInstallDir { data: v.name });
                    }
                }
            }
        }
    }

    /// Los que atienden a una extensión del navegador y cuyo archivo descriptivo es del programa.
    fn messaging_hosts(&mut self) {
        for hive in [HKCU, HKLM] {
            for base in MESSAGING_HOSTS {
                for name in self.p.reg.subkeys(hive, base) {
                    let path = format!(r"{base}\{name}");
                    let Some(manifest) = self.p.reg.string(hive, &path, "") else { continue };
                    if self.in_anchor(&manifest) {
                        let t = Target::RegKey { hive, path };
                        self.add(LeftoverKind::RegistryKey, t, Confidence::High, Evidence::ReferencesInstallDir { data: manifest });
                    }
                }
            }
        }
    }

    /// Informes de cuelgues de sus programas. Solo si el informe dice la ruta completa.
    fn error_reports(&mut self) {
        let d = self.p.dirs.clone();
        for base in [&d.program_data, &d.local_app_data] {
            if base.is_empty() {
                continue;
            }
            for queue in ["ReportArchive", "ReportQueue"] {
                for e in self.p.fs.list_dir(&winpath::join(base, &format!(r"Microsoft\Windows\WER\{queue}"))) {
                    let name = e.name.to_lowercase();
                    if !e.is_dir || e.is_link || !(name.starts_with("appcrash_") || name.starts_with("apphang_")) {
                        continue;
                    }
                    let Some(app) = self.p.fs.read_file(&winpath::join(&e.path, "Report.wer"), 1 << 20).and_then(|b| wer_app_path(&b)) else { continue };
                    if self.in_anchor(&app) {
                        let t = Target::Path { path: e.path, is_dir: true };
                        self.add(LeftoverKind::Trace, t, Confidence::High, Evidence::UsageTrace { data: app });
                    }
                }
            }
        }
    }

    /// «Abrir con» y el aviso de «tienes una aplicación nueva», y los iconos del Explorador.
    /// La elección del usuario (`UserChoice`) no se toca.
    fn associations(&mut self) {
        if !self.progids.is_empty() {
            let base = format!(r"{EXPLORER}\FileExts");
            for ext in self.p.reg.subkeys(HKCU, &base) {
                let path = format!(r"{base}\{ext}\OpenWithProgids");
                for v in self.p.reg.values(HKCU, &path) {
                    if self.progids.contains(&v.name.to_lowercase()) {
                        let t = Target::RegValue { hive: HKCU, path: path.clone(), name: v.name.clone() };
                        self.add(LeftoverKind::FileAssociation, t, Confidence::High, Evidence::ProgIdOfProgram { progid: v.name });
                    }
                }
            }
            for v in self.p.reg.values(HKCU, TOASTS) {
                let Some((progid, _)) = v.name.rsplit_once("_.") else { continue };
                if self.progids.contains(&progid.to_lowercase()) {
                    let ev = Evidence::ProgIdOfProgram { progid: progid.to_string() };
                    let t = Target::RegValue { hive: HKCU, path: TOASTS.into(), name: v.name };
                    self.add(LeftoverKind::FileAssociation, t, Confidence::High, ev);
                }
            }
        }
        if self.clsids.is_empty() {
            return;
        }
        for hive in [HKCU, HKLM] {
            for place in ["Desktop", "MyComputer"] {
                let base = format!(r"{EXPLORER}\{place}\NameSpace");
                for g in self.p.reg.subkeys(hive, &base) {
                    if self.clsids.contains(&g.to_lowercase()) {
                        let t = Target::RegKey { hive, path: format!(r"{base}\{g}") };
                        self.add(LeftoverKind::ShellExtension, t, Confidence::High, Evidence::ClsidOfProgram { clsid: g });
                    }
                }
            }
        }
    }

    /// Claves que solo llevan el nombre del ejecutable: confianza media, y solo si el nombre no
    /// es de Windows, ni corriente, ni de un archivo de otro programa instalado.
    fn name_only_keys(&mut self) {
        let mut files = self.anchors.exes.clone();
        files.extend(executables(self.p, &self.dirs, 5_000).0);
        let mut exes: HashSet<String> = files.iter().filter(|f| self.in_anchor(f)).map(|f| winpath::file_name(f).to_lowercase()).collect();
        let d = self.p.dirs.clone();
        exes.retain(|exe| {
            let stem = exe.strip_suffix(".exe").unwrap_or(exe);
            !COMMON_EXES.contains(&stem) && ![&d.windows, &d.system32].iter().any(|w| self.p.fs.exists(&winpath::join(w, exe)))
        });
        if exes.is_empty() {
            return;
        }
        // (clave, ejecutable que nombra)
        let mut found: Vec<(String, String)> = Vec::new();
        for base in TRACING {
            for key in self.p.reg.subkeys(HKLM, base) {
                let lower = key.to_lowercase();
                let Some(stem) = lower.strip_suffix("_rasapi32").or_else(|| lower.strip_suffix("_rasmancs")) else { continue };
                let exe = format!("{stem}.exe");
                if exes.contains(&exe) {
                    found.push((format!(r"{base}\{key}"), exe));
                }
            }
        }
        for key in self.p.reg.subkeys(HKLM, RADAR) {
            if exes.contains(&key.to_lowercase()) {
                found.push((format!(r"{RADAR}\{key}"), key.to_lowercase()));
            }
        }
        if found.is_empty() {
            return;
        }
        // Mirar los ejecutables de los demás cuesta: solo cuando hay algo que proponer. Si no se
        // pueden ver todos, no se sabe.
        // Cada carpeta una sola vez: varios programas pueden compartirla, y contarla dos veces
        // agotaría el límite sin haber mirado más.
        let mut all: Vec<&String> = self.other_dirs.iter().map(|(d, _)| d).collect();
        all.sort_by_key(|d| d.len());
        let windows = winpath::norm(&d.windows);
        let mut other_dirs: Vec<String> = Vec::new();
        for dir in all {
            if !winpath::within_norm(dir, &windows) && !other_dirs.iter().any(|o| winpath::within_norm(dir, o)) {
                other_dirs.push(dir.clone());
            }
        }
        let (mut theirs, complete) = executables(self.p, &other_dirs, 60_000);
        if !complete {
            return;
        }
        theirs.extend(self.others.iter().filter(|o| o.id != self.prog.id).filter_map(|o| o.display_icon.as_deref().map(strip_icon_index)));
        theirs.retain(|f| !self.in_anchor(f));
        let theirs: HashSet<String> = theirs.iter().map(|f| winpath::file_name(f).to_lowercase()).collect();
        for (path, exe) in found {
            if !theirs.contains(&exe) {
                self.add(LeftoverKind::Trace, Target::RegKey { hive: HKLM, path }, Confidence::Medium, Evidence::ExeName { exe });
            }
        }
    }
}
