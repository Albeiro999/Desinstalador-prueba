//! Cuándo dar por terminado un desinstalador.
//!
//! Esperar a que se cierren todos los procesos que lanza el desinstalador no basta:
//! - Los juegos de Steam (y Epic, Ubisoft...) se desinstalan con una orden al lanzador
//!   (`steam://uninstall/730`). El lanzador se queda abierto para siempre.
//! - Algunos desinstaladores abren el navegador («¿por qué te vas?») o reinician el
//!   Explorador, y esos procesos quedan dentro del grupo que se vigila.
//!
//! Por eso se combinan dos señales: los procesos que de verdad son del desinstalador
//! ([`is_helper`]) y si el programa ya no deja rastro ([`Gone`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::model::Program;
use crate::winpath;

/// ¿Queda rastro del programa?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// Su entrada de desinstalación sigue ahí (o no se sabe).
    No,
    /// La entrada ya no está, pero su carpeta aún tiene archivos.
    Entry,
    /// Ni entrada ni carpeta.
    All,
}

/// Qué se está esperando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitKind {
    /// Un desinstalador normal (un proceso y sus hijos).
    Process,
    /// Una orden a un lanzador (Steam...): no hay proceso propio al que esperar.
    Launcher,
}

/// Procesos del desinstalador que siguen abiertos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    /// El proceso que se lanzó.
    pub main: bool,
    /// Procesos hijos que son parte de la desinstalación (ver [`is_helper`]).
    pub helpers: u32,
}

/// Por qué se dejó de esperar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// El desinstalador y sus ayudantes terminaron.
    Finished,
    /// El programa ya no deja rastro (puede quedar abierta la ventana final del desinstalador).
    Gone,
    /// La entrada desapareció hace rato y la carpeta no termina de vaciarse.
    EntryGone,
    /// El lanzador no llegó a desinstalar (p. ej. se canceló en su ventana).
    TimedOut,
}

/// Sin rastro del programa durante este tiempo: terminado.
pub const SETTLE: Duration = Duration::from_secs(5);
/// Sin procesos suyos durante este tiempo, aunque el programa siga ahí: terminado. Algunos se
/// relevan, y entre que se cierra uno y se abre el siguiente no hay ninguno.
pub const QUIET: Duration = Duration::from_secs(2);
/// Sin entrada de desinstalación durante este tiempo, aunque quede la carpeta: terminado.
pub const ENTRY_GRACE: Duration = Duration::from_secs(120);
/// Lo más que se espera a que el usuario confirme en el lanzador.
pub const LAUNCHER_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Estado de una espera. Se llama a [`UninstallWait::tick`] cada poco.
#[derive(Debug)]
pub struct UninstallWait {
    kind: WaitKind,
    start: Instant,
    entry_since: Option<Instant>,
    all_since: Option<Instant>,
    idle_since: Option<Instant>,
}

impl UninstallWait {
    pub fn new(kind: WaitKind, now: Instant) -> Self {
        Self { kind, start: now, entry_since: None, all_since: None, idle_since: None }
    }

    /// Devuelve `Some` cuando hay que dejar de esperar. `running` es `None` si no hay
    /// procesos propios que vigilar (lanzadores).
    pub fn tick(&mut self, now: Instant, gone: Gone, running: Option<Running>) -> Option<Why> {
        match gone {
            Gone::No => {
                self.entry_since = None;
                self.all_since = None;
            }
            Gone::Entry => {
                self.entry_since.get_or_insert(now);
                self.all_since = None;
            }
            Gone::All => {
                self.entry_since.get_or_insert(now);
                self.all_since.get_or_insert(now);
            }
        }
        let held = |since: Option<Instant>, d: Duration| since.is_some_and(|s| now.saturating_duration_since(s) >= d);
        if self.kind == WaitKind::Process && running.is_some_and(|r| !r.main && r.helpers == 0) {
            self.idle_since.get_or_insert(now);
            if gone != Gone::No || held(self.idle_since, QUIET) {
                return Some(Why::Finished);
            }
        } else {
            self.idle_since = None;
        }
        if held(self.all_since, SETTLE) {
            return Some(Why::Gone);
        }
        if held(self.entry_since, ENTRY_GRACE) {
            return Some(Why::EntryGone);
        }
        if self.kind == WaitKind::Launcher && now.saturating_duration_since(self.start) >= LAUNCHER_TIMEOUT {
            return Some(Why::TimedOut);
        }
        None
    }
}

/// Error de Windows cuando un programa pide permisos de administrador (`ERROR_ELEVATION_REQUIRED`).
pub const ELEVATION_REQUIRED: i32 = 740;

pub fn needs_admin(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(ELEVATION_REQUIRED)
}

/// Lo que necesita [`crate::platform::System::run_and_wait`] para decidir cuándo parar.
pub struct WaitCtx<'a> {
    /// Dejar de esperar (no mata nada).
    pub cancel: &'a AtomicBool,
    /// ¿Queda rastro del programa?
    pub gone: &'a dyn Fn() -> Gone,
    /// Carpetas del programa: sus procesos cuentan como parte de la desinstalación.
    pub own_dirs: &'a [String],
    /// Lanzarlo sin permisos de administrador: la orden la pudo escribir cualquier programa.
    pub as_user: bool,
}

fn never_gone() -> Gone {
    Gone::No
}

impl<'a> WaitCtx<'a> {
    /// Sin datos del programa: solo se espera a sus procesos.
    pub fn plain(cancel: &'a AtomicBool) -> Self {
        Self { cancel, gone: &never_gone, own_dirs: &[], as_user: false }
    }
}

/// Espera a que un lanzador (Steam...) desinstale el programa. `Err(Interrupted)` si se cancela.
pub fn wait_for_launcher(cancel: &AtomicBool, gone: &dyn Fn() -> Gone) -> std::io::Result<Why> {
    let mut w = UninstallWait::new(WaitKind::Launcher, Instant::now());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
        }
        if let Some(why) = w.tick(Instant::now(), gone(), None) {
            return Ok(why);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// ¿Un proceso que sigue en el grupo del desinstalador es parte de la desinstalación?
///
/// Sí: los que corren desde carpetas temporales (NSIS e Inno se copian ahí), desde las
/// carpetas del propio programa o desde las del sistema (msiexec, cmd, rundll32...).
/// No: todo lo demás (navegador, lanzadores, el Explorador), porque puede quedarse
/// abierto para siempre y no forma parte de la desinstalación.
pub fn is_helper(exe: &str, own_dirs: &[String], temp_dirs: &[String], system_dirs: &[String]) -> bool {
    if winpath::file_name(exe).eq_ignore_ascii_case("explorer.exe") {
        return false;
    }
    let within = |dirs: &[String]| dirs.iter().any(|d| !d.is_empty() && winpath::is_within(exe, d));
    within(temp_dirs) || within(own_dirs) || within(system_dirs)
}

/// Lanzador que entiende una dirección como `steam://uninstall/730`, para avisar al usuario.
pub fn launcher_name(url: &str, exe: &str) -> String {
    let scheme = url.split("://").next().unwrap_or_default().to_ascii_lowercase();
    let known = match scheme.as_str() {
        "steam" => Some("Steam"),
        "com.epicgames.launcher" => Some("Epic Games"),
        "uplay" | "ubisoft" => Some("Ubisoft Connect"),
        "origin" | "origin2" | "link2ea" | "eadm" => Some("EA app"),
        "battlenet" | "blizzard" => Some("Battle.net"),
        "goggalaxy" => Some("GOG Galaxy"),
        "itch" => Some("itch"),
        _ => None,
    };
    if let Some(k) = known {
        return k.to_string();
    }
    let stem = winpath::file_name(exe);
    let stem = stem.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(stem);
    if stem.is_empty() { scheme } else { stem }
}

/// Si `token` es una dirección de un lanzador (`esquema://...`), la devuelve limpia.
/// No cuentan `http`, `https`, `file` ni `ftp`: no son lanzadores de juegos.
pub fn launcher_url(token: &str) -> Option<String> {
    let t = token.trim().trim_matches('"').trim();
    let (scheme, rest) = t.split_once("://")?;
    let valid_scheme = (2..=40).contains(&scheme.len())
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    let blocked = matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "file" | "ftp");
    let valid_rest = !rest.is_empty() && !rest.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"');
    (valid_scheme && !blocked && valid_rest).then(|| t.to_string())
}

/// El juego del que habla la dirección de un lanzador: `steam://rungameid/730` lo abre y
/// `steam://uninstall/730` lo quita.
pub fn launcher_game(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let mut parts = rest.split(['/', '?']);
    let (verb, id) = (parts.next()?.to_ascii_lowercase(), parts.next()?);
    let known = match scheme.as_str() {
        "steam" => matches!(verb.as_str(), "run" | "rungameid" | "launch" | "uninstall"),
        "uplay" => matches!(verb.as_str(), "launch" | "uninstall"),
        _ => false,
    };
    // Lo que se añade a mano a Steam lleva un número larguísimo y no sale en la lista de Windows.
    (known && (1..=10).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())).then(|| (scheme, id.to_string()))
}

/// El juego que es un programa de la lista, si lo quita su lanzador.
pub fn game_of(prog: &Program) -> Option<(String, String)> {
    prog.uninstall_string.as_deref()?.split_whitespace().find_map(|t| launcher_game(t.trim_matches('"')))
}

/// ¿Es un juego? Lo dice quien lo instaló: Steam, Ubisoft, GOG, EA, Battle.net, Rockstar...
pub fn is_game(prog: &Program) -> bool {
    let how = prog.uninstall_string.as_deref().unwrap_or_default().to_lowercase();
    let gog = prog.publisher.as_deref().is_some_and(|p| p.to_lowercase().contains("gog.com")) && !prog.name.to_lowercase().contains("galaxy");
    gog || how.split_whitespace().any(|t| launcher_url(t).is_some())
        || ["uninstall_game", "blizzard uninstaller", r"rockstar games\launcher\launcher.exe", r"riot client\riotclientservices.exe"].iter().any(|w| how.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    const MAIN: Option<Running> = Some(Running { main: true, helpers: 0 });
    const HELPER: Option<Running> = Some(Running { main: false, helpers: 1 });
    const NONE: Option<Running> = Some(Running { main: false, helpers: 0 });

    #[test]
    fn normal_uninstaller_ends_when_its_processes_end() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 1), Gone::No, MAIN), None);
        assert_eq!(w.tick(at(t0, 2), Gone::No, HELPER), None);
        assert_eq!(w.tick(at(t0, 3), Gone::Entry, NONE), Some(Why::Finished));
        // Si se canceló, el programa sigue ahí: se tarda un poco más en darlo por terminado.
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 3), Gone::No, NONE), None);
        assert_eq!(w.tick(at(t0, 4), Gone::No, NONE), None);
        assert_eq!(w.tick(at(t0, 5), Gone::No, NONE), Some(Why::Finished));
    }

    #[test]
    fn helpers_that_take_over_from_each_other() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 1), Gone::No, NONE), None);
        assert_eq!(w.tick(at(t0, 2), Gone::No, HELPER), None, "el siguiente ya está abierto");
        assert_eq!(w.tick(at(t0, 60), Gone::No, HELPER), None);
        assert_eq!(w.tick(at(t0, 61), Gone::No, NONE), None, "la cuenta empieza de nuevo");
        assert_eq!(w.tick(at(t0, 62), Gone::Entry, NONE), Some(Why::Finished));
    }

    #[test]
    fn user_can_take_as_long_as_needed_in_the_uninstaller() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        // Una hora con la ventana del desinstalador abierta y el programa aún instalado.
        assert_eq!(w.tick(at(t0, 3600), Gone::No, MAIN), None);
    }

    #[test]
    fn lingering_window_after_everything_is_gone() {
        // NSIS: la página final («Completado») sigue abierta, pero ya no queda nada.
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 10), Gone::All, HELPER), None);
        assert_eq!(w.tick(at(t0, 14), Gone::All, HELPER), None);
        assert_eq!(w.tick(at(t0, 15), Gone::All, HELPER), Some(Why::Gone));
    }

    #[test]
    fn entry_gone_but_files_still_being_deleted() {
        // Inno quita la entrada al principio y luego borra archivos: hay que darle tiempo.
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 1), Gone::Entry, HELPER), None);
        assert_eq!(w.tick(at(t0, 100), Gone::Entry, HELPER), None);
        assert_eq!(w.tick(at(t0, 121), Gone::Entry, HELPER), Some(Why::EntryGone));
    }

    #[test]
    fn reappearing_entry_resets_the_clock() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 1), Gone::All, MAIN), None);
        assert_eq!(w.tick(at(t0, 4), Gone::No, MAIN), None);
        assert_eq!(w.tick(at(t0, 8), Gone::All, MAIN), None);
        assert_eq!(w.tick(at(t0, 13), Gone::All, MAIN), Some(Why::Gone));
    }

    #[test]
    fn launcher_waits_for_the_game_to_disappear() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Launcher, t0);
        // Sin procesos propios: no termina por eso.
        assert_eq!(w.tick(at(t0, 1), Gone::No, None), None);
        assert_eq!(w.tick(at(t0, 300), Gone::No, None), None);
        assert_eq!(w.tick(at(t0, 301), Gone::All, None), None);
        assert_eq!(w.tick(at(t0, 306), Gone::All, None), Some(Why::Gone));
    }

    #[test]
    fn launcher_gives_up_if_never_confirmed() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Launcher, t0);
        assert_eq!(w.tick(at(t0, 899), Gone::No, None), None);
        assert_eq!(w.tick(at(t0, 900), Gone::No, None), Some(Why::TimedOut));
    }

    #[test]
    fn process_kind_has_no_timeout() {
        let t0 = Instant::now();
        let mut w = UninstallWait::new(WaitKind::Process, t0);
        assert_eq!(w.tick(at(t0, 10_000), Gone::No, HELPER), None);
    }

    #[test]
    fn launcher_wait_can_be_cancelled() {
        let cancel = AtomicBool::new(true);
        let err = wait_for_launcher(&cancel, &|| Gone::No).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    }

    #[test]
    fn helpers_and_foreign_processes() {
        let own = vec![r"C:\Program Files\Foo".to_string()];
        let temp = vec![r"C:\Users\Ana\AppData\Local\Temp".to_string(), r"C:\Windows\Temp".to_string()];
        let sys = vec![r"C:\Windows\System32".to_string(), r"C:\Windows\SysWOW64".to_string()];
        let h = |e: &str| is_helper(e, &own, &temp, &sys);
        assert!(h(r"C:\Users\Ana\AppData\Local\Temp\~nsu.tmp\Au_.exe"));
        assert!(h(r"C:\Users\Ana\AppData\Local\Temp\is-ABC.tmp\_iu14D2N.tmp"));
        assert!(h(r"C:\Windows\System32\msiexec.exe"));
        assert!(h(r"C:\Windows\SysWOW64\rundll32.exe"));
        assert!(h(r"C:\Program Files\Foo\helper.exe"));
        // Ajenos: se pueden quedar abiertos para siempre.
        assert!(!h(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(!h(r"C:\Program Files (x86)\Steam\steam.exe"));
        assert!(!h(r"C:\Windows\explorer.exe"));
        assert!(!h(r"C:\Program Files\Foobar\x.exe"));
    }

    #[test]
    fn recognizes_launcher_urls() {
        assert_eq!(launcher_url("steam://uninstall/730").as_deref(), Some("steam://uninstall/730"));
        assert_eq!(launcher_url("\"steam://uninstall/730\"").as_deref(), Some("steam://uninstall/730"));
        assert!(launcher_url("com.epicgames.launcher://apps/Fortnite?action=uninstall").is_some());
        assert!(launcher_url("uplay://uninstall/635").is_some());
        assert!(launcher_url("/S").is_none());
        assert!(launcher_url("https://example.com/bye").is_none());
        assert!(launcher_url("file://C:/x").is_none());
        assert!(launcher_url("steam://").is_none());
        assert!(launcher_url("1://x").is_none());
    }

    #[test]
    fn juegos_de_un_lanzador() {
        let game = |scheme: &str, id: &str| Some((scheme.to_string(), id.to_string()));
        for url in ["steam://rungameid/730", "STEAM://run/730//-novid", "steam://launch/730/dialog", "steam://uninstall/730", " steam://run/730?x "] {
            assert_eq!(launcher_game(url), game("steam", "730"), "{url}");
        }
        assert_eq!(launcher_game("uplay://launch/635/0"), game("uplay", "635"));
        for url in ["steam://store/730", "steam://rungameid/13835058055282163712", "steam://rungameid/", "steam://730", "steam://run/7x", "https://run/730", "com.epicgames.launcher://apps/730", ""] {
            assert_eq!(launcher_game(url), None, "{url}");
        }
        let of = |cmd: &str| game_of(&Program { uninstall_string: Some(cmd.into()), ..Default::default() });
        assert_eq!(of(r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/730"#), game("steam", "730"));
        assert_eq!(of(r#""steam://uninstall/730""#), game("steam", "730"));
        assert_eq!((of(r"C:\Program Files (x86)\Steam\uninstall.exe"), game_of(&Program::default())), (None, None));
    }

    #[test]
    fn que_programas_son_juegos() {
        let game = |name: &str, publisher: &str, cmd: &str| is_game(&Program { name: name.into(), publisher: Some(publisher.into()), uninstall_string: Some(cmd.into()), ..Default::default() });
        for (name, publisher, cmd) in [
            ("Hollow Knight", "Team Cherry", r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/367520"#),
            ("Assassin's Creed", "Ubisoft", r#""C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe" uplay://uninstall/635"#),
            ("The Witcher 3", "GOG.com", r#""C:\GOG Games\The Witcher 3\unins000.exe""#),
            ("FIFA 23", "Electronic Arts", r#""C:\Program Files\Common Files\EAInstaller\FIFA 23\Cleanup.exe" uninstall_game -autologging"#),
            ("Overwatch", "Blizzard Entertainment", r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --lang=esES --uid=pro"#),
            ("VALORANT", "Riot Games, Inc", r#""C:\Riot Games\Riot Client\RiotClientServices.exe" --uninstall-product=valorant"#),
        ] {
            assert!(game(name, publisher, cmd), "{name}");
        }
        for (name, publisher, cmd) in [
            ("Steam", "Valve Corporation", r"C:\Program Files (x86)\Steam\uninstall.exe"),
            ("GOG GALAXY", "GOG.com", r#""C:\Program Files (x86)\GOG Galaxy\unins000.exe""#),
            ("7-Zip", "Igor Pavlov", r#""C:\Program Files\7-Zip\Uninstall.exe""#),
            ("Foo", "Foo", "https://example.com/quitar"),
        ] {
            assert!(!game(name, publisher, cmd), "{name}");
        }
    }

    #[test]
    fn names_launchers() {
        assert_eq!(launcher_name("steam://uninstall/730", r"C:\Program Files (x86)\Steam\steam.exe"), "Steam");
        assert_eq!(launcher_name("com.epicgames.launcher://apps/x", ""), "Epic Games");
        assert_eq!(launcher_name("riotclient://uninstall", r"C:\Riot Games\RiotClientServices.exe"), "RiotClientServices");
        assert_eq!(launcher_name("foo://x", ""), "foo");
    }
}
