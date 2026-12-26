//! Raíz: interfaz de línea de comandos.

mod fmt;
mod resolve;

use std::cell::{Cell, RefCell};
use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use raiz_core::cleanup::JunkGroup;
use raiz_core::engine::{Engine, ExecuteOptions, is_self};
use raiz_core::history::Fate;
use raiz_core::model::*;
use raiz_core::quarantine::{ItemStatus, Record};
use raiz_core::startup::{StartupEntry, StartupSource};
use raiz_core::text::{self, Lang};
use serde_json::json;

use fmt::{pad, truncate};
use resolve::{Resolution, resolve};

const ADMIN: (&str, &str) = (
    "Hacen falta permisos de administrador. Abre la consola con «Ejecutar como administrador» y repite la orden.",
    "Administrator rights are needed. Open the console with \"Run as administrator\" and run the command again.",
);

#[derive(Parser)]
#[command(name = "raiz-cli", version, about = "Raíz: desinstala programas y quita todos sus restos · Raíz: uninstall programs and remove all their leftovers")]
struct Cli {
    /// Usa datos de demostración (Windows simulado; no toca el equipo) · Use demo data (simulated Windows; touches nothing)
    #[arg(long, global = true)]
    demo: bool,
    /// Idioma de los mensajes (por defecto, el de Windows) · Language of the messages (default: Windows')
    #[arg(long, global = true, value_enum)]
    lang: Option<LangArg>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum LangArg {
    Es,
    En,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lista los programas instalados · List installed programs
    List {
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
        /// Incluye los que usan otros programas y las apps de la Store · Include programs used by others and Store apps
        #[arg(long)]
        all: bool,
        /// El tamaño que declara cada programa, sin medir sus carpetas · The size each program declares, without measuring its folders
        #[arg(long)]
        fast: bool,
    },
    /// Muestra los restos de un programa sin desinstalar nada · Show a program's leftovers without uninstalling
    Scan {
        /// Id o parte del nombre · Id or part of the name
        programa: String,
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
    },
    /// Desinstala un programa y quita sus restos · Uninstall a program and remove its leftovers
    Uninstall(UninstallArgs),
    /// Lo guardado por si acaso · What is kept just in case
    #[command(subcommand)]
    Quarantine(Q),
    /// Sobras de programas que ya no están · Leftovers from programs that are gone
    Orphans {
        /// Quita las sobras marcadas (sin esto solo las lista) · Remove the marked ones (without it, only lists them)
        #[arg(long)]
        remove: bool,
        /// No pregunta · Don't ask
        #[arg(long, short = 'y')]
        yes: bool,
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
    },
    /// Borra archivos temporales para siempre · Delete temporary files for good
    Clean {
        /// No pregunta · Don't ask
        #[arg(long, short = 'y')]
        yes: bool,
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
    },
    /// Lo que arranca con Windows; «on» y «off» lo activan o desactivan · What starts with Windows; "on" and "off" switch it
    Startup {
        /// Salida en JSON · JSON output
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        action: Option<Switch>,
    },
    /// Todo lo que Raíz quitó y lo que liberó · Everything Raíz removed and what it freed
    History {
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
struct UninstallArgs {
    /// Id o parte del nombre · Id or part of the name
    programa: String,
    /// Pide al desinstalador que no haga preguntas (alguno borra también sus ajustes) · Ask the uninstaller not to ask questions (some also delete their settings)
    #[arg(long)]
    silent: bool,
    /// No pregunta (y cierra lo que esté abierto y bloquee) · Don't ask (and close what is open and blocking)
    #[arg(long, short = 'y')]
    yes: bool,
    /// Si su desinstalador no lo quita, lo quita Raíz · If its uninstaller doesn't remove it, Raíz does
    #[arg(long)]
    force: bool,
    /// Solo muestra lo que se haría · Only show what would be done
    #[arg(long)]
    dry_run: bool,
    /// Borra del todo, sin guardar nada por si acaso · Delete for good, keep nothing just in case
    #[arg(long)]
    permanent: bool,
    /// Marca también lo que «parece suyo» · Also mark what "looks like it"
    #[arg(long)]
    medium: bool,
    /// Salida en JSON · JSON output
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum Q {
    /// Lista lo guardado · List what is kept
    List {
        /// Salida en JSON · JSON output
        #[arg(long)]
        json: bool,
    },
    /// Devuelve todo a su sitio · Put everything back
    Restore { id: String },
    /// Borra del todo una entrada · Delete an entry for good
    Delete { id: String },
    /// Borra del todo lo que lleve más de N días · Delete for good what is older than N days
    Purge {
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
}

#[derive(Subcommand)]
enum Switch {
    /// Activa una entrada de arranque · Turn a startup entry on
    On {
        /// Id (o nombre exacto) · Id (or exact name)
        id: String,
    },
    /// Desactiva una entrada de arranque sin borrarla · Turn a startup entry off without deleting it
    Off {
        /// Id (o nombre exacto) · Id (or exact name)
        id: String,
        /// No pregunta si es mejor dejarla · Don't ask if it is better left alone
        #[arg(long, short = 'y')]
        yes: bool,
    },
}

/// El usuario abortó (código de salida 2).
#[derive(Debug)]
struct Abort(String);
impl std::fmt::Display for Abort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Abort {}

/// Motor, idioma y por dónde se habla con quien usa la orden.
struct Ctx {
    engine: Engine,
    lang: Lang,
    out: RefCell<Box<dyn Write>>,
    input: RefCell<Box<dyn BufRead>>,
    /// Con `--json` solo sale el JSON: lo demás se calla.
    quiet: Cell<bool>,
    cancel: Arc<AtomicBool>,
}

macro_rules! say {
    ($cx:expr, $($a:tt)*) => { $cx.say(&format!($($a)*)) };
}

impl Ctx {
    fn new(engine: Engine, lang: Lang) -> Self {
        Self::with_io(engine, lang, Box::new(std::io::stdout()), Box::new(std::io::stdin().lock()))
    }

    fn with_io(engine: Engine, lang: Lang, out: Box<dyn Write>, input: Box<dyn BufRead>) -> Self {
        Self { engine, lang, out: RefCell::new(out), input: RefCell::new(input), quiet: Cell::new(false), cancel: Arc::default() }
    }

    fn say(&self, s: &str) {
        if !self.quiet.get() {
            self.raw(s);
        }
    }

    fn raw(&self, s: &str) {
        let _ = writeln!(self.out.borrow_mut(), "{s}");
    }

    fn json(&self, v: &serde_json::Value) -> Result<()> {
        self.raw(&serde_json::to_string_pretty(v)?);
        Ok(())
    }

    fn t<T>(&self, es: T, en: T) -> T {
        self.lang.pick(es, en)
    }

    fn size(&self, bytes: u64) -> String {
        text::fmt_size(self.lang, bytes)
    }

    fn cancelled(&self) -> anyhow::Error {
        Abort(self.t("Cancelado.", "Cancelled.").into()).into()
    }

    fn confirm(&self, question: &str) -> Result<bool> {
        eprint!("{question} [{}] ", self.t("s/N", "y/N"));
        std::io::stderr().flush().ok();
        let mut line = String::new();
        self.input.borrow_mut().read_line(&mut line)?;
        Ok(matches!(line.trim().to_lowercase().as_str(), "s" | "si" | "sí" | "y" | "yes"))
    }

    /// Ctrl+C no mata la orden: avisa a quien espera para que pare con orden.
    fn watch_ctrlc(&self) {
        let c = self.cancel.clone();
        let _ = ctrlc::set_handler(move || c.store(true, Ordering::SeqCst));
    }
}

/// ¿Se abrió con doble clic desde el Explorador? Entonces la consola es solo nuestra y se
/// cerraría al terminar sin dejar leer nada.
#[cfg(windows)]
fn opened_by_double_click() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    let mut ids = [0u32; 4];
    // SAFETY: el búfer tiene 4 elementos y así se indica.
    let n = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    n == 1
}

#[cfg(not(windows))]
fn opened_by_double_click() -> bool {
    false
}

fn wait_for_enter(lang: Lang) {
    print!("\n{}", lang.pick("Pulsa Enter para cerrar esta ventana…", "Press Enter to close this window…"));
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

/// Idioma de Windows, para cuando todavía no hay motor.
fn system_lang() -> Lang {
    Engine::native().map(|e| Lang::from_tag(&e.p.sys.user_language())).unwrap_or(Lang::En)
}

fn main() -> ExitCode {
    raiz_core::sys::harden();
    let double_click = opened_by_double_click();
    if double_click && std::env::args().len() <= 1 {
        let l = system_lang();
        println!("{}\n", l.pick("Raíz, versión para la línea de comandos.", "Raíz, command line version."));
        println!("{}\n", l.pick("Para usar Raíz con ventanas, abre raiz.exe (no raiz-cli.exe).", "To use Raíz with windows, open raiz.exe (not raiz-cli.exe)."));
        println!("{}", l.pick("Esta versión se usa escribiendo órdenes en una terminal, por ejemplo:", "This version is used by typing commands in a terminal, for example:"));
        println!("  raiz-cli list                 {}", l.pick("lista los programas instalados", "lists the installed programs"));
        println!("  raiz-cli scan firefox         {}", l.pick("muestra los restos que encontraría", "shows the leftovers it would find"));
        println!("  raiz-cli uninstall firefox    {}", l.pick("desinstala y quita los restos", "uninstalls and removes the leftovers"));
        println!("  raiz-cli --help               {}", l.pick("todas las opciones", "all the options"));
        wait_for_enter(l);
        return ExitCode::SUCCESS;
    }
    let cli = Cli::parse();
    let lang = cli.lang.map(|l| match l {
        LangArg::Es => Lang::Es,
        LangArg::En => Lang::En,
    });
    let (code, lang) = match make_engine(cli.demo, lang) {
        Ok((engine, lang)) => {
            let cx = Ctx::new(engine, lang);
            (finish(&cx, run(&cx, cli.cmd)), lang)
        }
        Err(e) => {
            eprintln!("Error: {e:#}");
            (ExitCode::from(1), lang.unwrap_or(Lang::En))
        }
    };
    if double_click {
        wait_for_enter(lang);
    }
    code
}

fn finish(cx: &Ctx, r: Result<()>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<Abort>().is_some() => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("{}: {e:#}", cx.t("Error", "Error"));
            ExitCode::from(1)
        }
    }
}

/// El motor y el idioma: el pedido con `--lang` o, si no, el de Windows.
fn make_engine(demo: bool, lang: Option<Lang>) -> Result<(Engine, Lang)> {
    if demo {
        let engine = Engine::demo();
        let lang = lang.unwrap_or_else(|| Lang::from_tag(&engine.p.sys.user_language()));
        return Ok((engine, lang));
    }
    let engine = match Engine::native() {
        Ok(e) => e,
        Err(e) => {
            let l = lang.unwrap_or_else(|| Lang::from_tag(&std::env::var("LANG").unwrap_or_default()));
            bail!("{e:#}\n{}", l.pick("Sugerencia: usa --demo para probar Raíz con datos simulados.", "Tip: use --demo to try Raíz with simulated data."));
        }
    };
    let lang = lang.unwrap_or_else(|| Lang::from_tag(&engine.p.sys.user_language()));
    if !engine.p.sys.is_elevated() {
        eprintln!("{}", lang.pick(
            "Aviso: no tienes permisos de administrador; algunos restos no se podrán encontrar ni quitar.",
            "Warning: you are not an administrator; some leftovers can't be found or removed.",
        ));
    }
    Ok((engine, lang))
}

fn run(cx: &Ctx, cmd: Cmd) -> Result<()> {
    if cx.engine.is_demo() {
        eprintln!("{}", cx.t("[modo demostración: nada se toca en tu equipo]", "[demo mode: nothing on your computer is touched]"));
    }
    match cmd {
        Cmd::List { json, all, fast } => cmd_list(cx, json, all, fast),
        Cmd::Scan { programa, json } => cmd_scan(cx, &programa, json),
        Cmd::Uninstall(a) => cmd_uninstall(cx, &a),
        Cmd::Quarantine(q) => cmd_quarantine(cx, q),
        Cmd::Orphans { remove, yes, json } => cmd_orphans(cx, remove, yes, json),
        Cmd::Clean { yes, json } => cmd_clean(cx, yes, json),
        Cmd::Startup { json, action } => cmd_startup(cx, json, action),
        Cmd::History { json } => cmd_history(cx, json),
    }
}

// ---------------------------------------------------------------- utilidades

/// Busca el programa. Si no hay coincidencias entre los clásicos, prueba con Microsoft Store.
fn find_program(cx: &Ctx, query: &str) -> Result<Program> {
    let mut progs = cx.engine.programs();
    let mut res = resolve(&progs, query);
    if matches!(res, Resolution::None(_)) {
        let store = cx.engine.store_programs();
        if !store.is_empty() {
            progs.extend(store);
            res = resolve(&progs, query);
        }
    }
    match res {
        Resolution::One(i) => Ok(progs.swap_remove(i)),
        Resolution::None(s) => {
            let mut msg = cx.t(format!("No hay ningún programa que coincida con «{query}»."), format!("No program matches “{query}”."));
            if !s.is_empty() {
                msg.push_str(cx.t("\n¿Quisiste decir?", "\nDid you mean?"));
                for i in s {
                    msg.push_str(&format!("\n  - {}", progs[i].name));
                }
            }
            bail!(msg)
        }
        Resolution::Many(v) => {
            let mut msg = cx.t(format!("«{query}» coincide con varios programas; usa el id exacto:"), format!("“{query}” matches several programs; use the exact id:"));
            for i in v {
                msg.push_str(&format!("\n  {}  ({})", progs[i].id, progs[i].name));
            }
            bail!(msg)
        }
    }
}

/// Lo del usuario nunca se marca, ni con `--yes` ni con `--medium`.
fn protect_personal(report: &mut ScanReport) {
    for it in report.items.iter_mut().filter(|i| i.personal.is_some()) {
        it.selected = false;
    }
}

fn print_report(cx: &Ctx, report: &ScanReport) {
    let l = cx.lang;
    if report.items.is_empty() {
        say!(cx, "{}", cx.t("No se encontraron restos.", "No leftovers found."));
    }
    let mut kinds: Vec<LeftoverKind> = report.items.iter().map(|i| i.kind).collect();
    kinds.sort();
    kinds.dedup();
    for k in kinds {
        let items: Vec<&Leftover> = report.items.iter().filter(|i| i.kind == k).collect();
        say!(cx, "\n{} ({})", text::kind_label(l, k), items.len());
        for it in items {
            let mark = if it.selected { "[x]" } else { "[ ]" };
            let size = if it.size > 0 { format!(", {}", cx.size(it.size)) } else { String::new() };
            let mine = match it.personal {
                Some(p) => format!("  ** {}: {} **", cx.t("Es tuyo", "Yours"), text::personal_label(l, p)),
                None if it.user_data => format!("  ({})", cx.t("ajustes del programa", "program settings")),
                None => String::new(),
            };
            say!(cx, "  {mark} {} ({}{size}){mine}", text::location(l, &it.target), text::confidence_label(l, it.confidence));
            if let Some(o) = &it.owner {
                say!(cx, "        {}: {o}", cx.t("de", "from"));
            }
            if let Some(e) = it.evidence.first() {
                say!(cx, "        {}", text::evidence_text(l, e));
            }
        }
    }
    if !report.excluded.is_empty() {
        say!(cx, "\n{} ({})", cx.t("No se tocarán", "Won't be touched"), report.excluded.len());
        for x in &report.excluded {
            say!(cx, "  [-] {}  ({})", x.location, text::exclude_reason(l, &x.reason));
        }
    }
    if report.items.iter().any(|i| i.personal.is_some()) {
        say!(cx, "\n{}", cx.t("Lo que es tuyo no se marca nunca: se queda donde está.", "What is yours is never marked: it stays where it is."));
    }
    say!(cx, "\n{}", cx.t(
        format!("Marcados: {} de {}, {}.", report.selected_count(), report.items.len(), cx.size(report.selected_bytes())),
        format!("Marked: {} of {}, {}.", report.selected_count(), report.items.len(), cx.size(report.selected_bytes())),
    ));
}

fn progress_fn(lang: Lang, quiet: bool) -> impl Fn(ScanEvent) {
    move |ev| {
        if let (false, ScanEvent::Stage(s)) = (quiet, ev) {
            eprintln!("  {}: {}…", lang.pick("buscando", "searching"), text::stage_label(lang, s));
        }
    }
}

// ---------------------------------------------------------------- list

fn cmd_list(cx: &Ctx, json: bool, all: bool, fast: bool) -> Result<()> {
    let e = &cx.engine;
    let mut progs = e.programs();
    if all {
        progs.extend(e.store_programs());
    }
    let procs = e.processes();
    let usage = e.usage_index();
    let mut visible: Vec<&Program> = progs.iter().filter(|p| all || !p.is_runtime).collect();
    visible.sort_by_key(|p| p.name.to_lowercase());
    // Medir las carpetas de todos puede llevar un rato: se ve por dónde va.
    let (total, live) = (visible.len(), !json && !fast && std::io::stderr().is_terminal());
    let measure = |(i, p)| {
        if live {
            eprint!("\r{} {}/{total} ", cx.t("Midiendo lo que ocupan…", "Measuring their size…"), i + 1);
        }
        (p, if fast { e.activity(p, &progs, &procs, &usage) } else { e.stats(p, &progs, &procs, &usage) })
    };
    let rows: Vec<(&Program, ProgramStats)> = visible.into_iter().enumerate().map(measure).collect();
    if live {
        eprint!("\r{:40}\r", "");
    }

    if json {
        let v: Vec<_> = rows.iter().map(|(p, s)| json!({ "program": p, "stats": s })).collect();
        return cx.json(&json!(v));
    }
    say!(cx, "{} {} {} {} {} {}", pad(cx.t("Nombre", "Name"), 34), pad(cx.t("Versión", "Version"), 12), pad(cx.t("Editor", "Publisher"), 24), pad(cx.t("Tamaño", "Size"), 9), pad(cx.t("Último uso", "Last used"), 16), cx.t("Estado", "Status"));
    for (p, s) in &rows {
        let mut flags = Vec::new();
        if s.running_processes > 0 {
            flags.push(cx.t("está abierto", "is open"));
        }
        if s.autostart {
            flags.push(cx.t("arranca con Windows", "starts with Windows"));
        }
        if p.is_broken {
            flags.push(cx.t("no se desinstala bien", "can't uninstall properly"));
        }
        if p.is_runtime {
            flags.push(cx.t("lo usan otros programas", "used by other programs"));
        }
        let size = s.size_bytes.map(|b| cx.size(b)).unwrap_or_else(|| "-".into());
        let used = s.last_used.map(|t| text::fmt_ago(cx.lang, t)).unwrap_or_else(|| cx.t("sin datos", "no data").into());
        say!(
            cx,
            "{} {} {} {} {} {}",
            pad(&truncate(&p.name, 34), 34),
            pad(&truncate(p.version.as_deref().unwrap_or("-"), 12), 12),
            pad(&truncate(p.publisher.as_deref().unwrap_or("-"), 24), 24),
            pad(&size, 9),
            pad(&used, 16),
            flags.join(", ")
        );
    }
    say!(cx, "\n{}.", cx.lang.count(rows.len(), ("programa", "programas"), ("program", "programs")));
    Ok(())
}

// ---------------------------------------------------------------- scan

fn cmd_scan(cx: &Ctx, query: &str, json: bool) -> Result<()> {
    cx.quiet.set(json);
    let prog = find_program(cx, query)?;
    let anchors = cx.engine.prepare(&prog);
    let report = cx.engine.scan(&prog, &anchors, ScanMode::Forced, &progress_fn(cx.lang, json));
    if json {
        return cx.json(&json!(report));
    }
    say!(cx, "{}", cx.t(format!("Restos de {}:", prog.name), format!("Leftovers of {}:", prog.name)));
    print_report(cx, &report);
    Ok(())
}

// ---------------------------------------------------------------- uninstall

fn cmd_uninstall(cx: &Ctx, a: &UninstallArgs) -> Result<()> {
    cx.quiet.set(a.json);
    let prog = find_program(cx, &a.programa)?;
    say!(cx, "{} {} {}", cx.t("Programa:", "Program:"), prog.name, prog.version.as_deref().unwrap_or(""));
    if is_self(&prog) && !a.dry_run {
        bail!("{}", cx.t("Raíz no puede quitarse a sí misma. Hazlo en Configuración de Windows > Aplicaciones.", "Raíz cannot remove itself. Do it in Windows Settings > Apps."));
    }
    let anchors = cx.engine.prepare(&prog);

    if !anchors.guests.is_empty() {
        let names = anchors.guests.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ");
        say!(cx, "{}", cx.t(format!("Ojo: dentro de su carpeta viven otros programas, y su desinstalador puede llevárselos: {names}."), format!("Careful: other programs live inside its folder, and its uninstaller may take them too: {names}.")));
    }

    if let Some((dir, kind)) = &anchors.yours {
        let warning = format!("{}\n  {dir}", text::yours_warning(cx.lang, *kind, prog.is_store()));
        // Windows, y un desinstalador sin ventanas, se lo llevan sin preguntar: se pregunta aquí.
        if (prog.is_store() || a.silent) && !a.yes && !a.dry_run {
            eprintln!("{warning}");
            if !cx.confirm(cx.lang.pick("¿Seguir de todas formas?", "Go on anyway?"))? {
                return Err(cx.cancelled());
            }
        } else {
            say!(cx, "{warning}");
        }
    }

    let blocking = cx.engine.blocking_processes(&prog, &anchors);
    if !blocking.is_empty() {
        say!(cx, "{}", cx.t("Hay programas abiertos que bloquean la desinstalación:", "These programs are open and block the uninstall:"));
        for pr in &blocking {
            say!(cx, "  - {}", pr.name);
        }
        if !a.dry_run {
            if !a.yes {
                eprintln!("{}", cx.t("Ciérralos o ejecuta de nuevo con --yes para que Raíz los cierre.", "Close them, or run again with --yes so Raíz closes them."));
                return Err(cx.cancelled());
            }
            for pr in &blocking {
                match cx.engine.kill(pr.pid) {
                    Ok(()) => say!(cx, "  {}: {}", cx.t("cerrado", "closed"), pr.name),
                    Err(e) => eprintln!("  {} {}: {e:#}", cx.t("no se pudo cerrar", "couldn't close"), pr.name),
                }
            }
        }
    }

    let mode = if a.dry_run {
        say!(cx, "{}", cx.t("(simulación) no se ejecuta el desinstalador.", "(dry run) the uninstaller is not run."));
        ScanMode::Forced
    } else {
        cx.watch_ctrlc();
        match cx.engine.launcher_of(&prog, a.silent) {
            Some(l) => say!(cx, "{}", cx.t(
                format!("Lo desinstala {l}: confirma en su ventana. Raíz sigue sola cuando termine (Ctrl+C para dejar de esperar)."),
                format!("{l} uninstalls it: confirm in its window. Raíz carries on when it is done (Ctrl+C to stop waiting)."),
            )),
            None => say!(cx, "{}", cx.t("Ejecutando el desinstalador oficial…", "Running the official uninstaller…")),
        }
        // Con --force, que su desinstalador ni se abra no es motivo para parar.
        let run = |admin: bool| match cx.engine.run_uninstaller(&prog, a.silent, admin, &cx.cancel) {
            Err(e) if a.force => {
                eprintln!("{} {}", cx.t("Su desinstalador no se pudo abrir:", "Its uninstaller could not be opened:"), text::reason(cx.lang, &format!("{e:#}")));
                Ok(None)
            }
            r => r.map(Some),
        };
        let mut outcome = run(false)?;
        if let Some(UninstallOutcome::NeedsAdmin { exe }) = &outcome {
            if !cx.engine.p.sys.is_elevated() {
                bail!("{}", cx.t(ADMIN.0, ADMIN.1));
            }
            // Está en una carpeta donde escribe cualquier programa: decide quien lo usa.
            let q = cx.t(
                format!("El desinstalador pide permisos de administrador:\n  {exe}\n¿Te fías y quieres dárselos?"),
                format!("The uninstaller asks for administrator rights:\n  {exe}\nDo you trust it and want to allow that?"),
            );
            if !a.yes && !cx.confirm(&q)? {
                return Err(cx.cancelled());
            }
            outcome = run(true)?;
        }
        match outcome {
            None => ScanMode::AfterUninstall,
            Some(UninstallOutcome::NeedsAdmin { .. }) => bail!("{}", cx.t(ADMIN.0, ADMIN.1)),
            Some(UninstallOutcome::Finished { exit_code }) => {
                match exit_code {
                    Some(0) | None => say!(cx, "{}", cx.t("El desinstalador terminó.", "The uninstaller finished.")),
                    Some(c) => say!(cx, "{}", cx.t(format!("El desinstalador terminó con código {c}."), format!("The uninstaller finished with code {c}."))),
                }
                ScanMode::AfterUninstall
            }
            Some(UninstallOutcome::Cancelled) => {
                eprintln!("{}", cx.t("Desinstalación cancelada.", "Uninstall cancelled."));
                return Err(cx.cancelled());
            }
            Some(UninstallOutcome::NoUninstaller) => {
                say!(cx, "{}", cx.t("No hay desinstalador: se quitará sin él.", "There is no uninstaller: it will be removed without it."));
                ScanMode::Forced
            }
        }
    };

    say!(cx, "{}", cx.t("Buscando restos…", "Looking for leftovers…"));
    let mut report = cx.engine.scan(&prog, &anchors, mode, &progress_fn(cx.lang, a.json));
    if report.still_installed {
        say!(cx, "{}", cx.t("Aviso: el programa sigue instalado (el desinstalador falló o se canceló).", "Warning: the program is still installed (the uninstaller failed or was cancelled)."));
        // `--yes` dice que sí a desinstalarlo, no a arrancarlo si alguien canceló en su ventana.
        if a.yes && !a.force {
            bail!("{}", cx.t("No se ha quitado nada más. Para quitarlo sin su desinstalador, añade --force.", "Nothing else was removed. To remove it without its uninstaller, add --force."));
        }
    }
    if a.medium {
        for it in report.items.iter_mut().filter(|i| i.confidence >= Confidence::Medium) {
            it.selected = true;
        }
    }
    protect_personal(&mut report);
    print_report(cx, &report);

    let n = report.selected_count();
    if a.dry_run {
        say!(cx, "\n{}", cx.t("(simulación) no se ha quitado nada.", "(dry run) nothing was removed."));
        return if a.json { cx.json(&json!({ "dry_run": true, "report": report })) } else { Ok(()) };
    }
    if n > 0 && !a.yes {
        let q = cx.t(format!("\n¿Quitar {n} elementos ({})?", cx.size(report.selected_bytes())), format!("\nRemove {n} items ({})?", cx.size(report.selected_bytes())));
        if !cx.confirm(&q)? {
            return Err(cx.cancelled());
        }
    }
    // Si el programa sigue ahí, no lo ha quitado su desinstalador.
    let forced = mode == ScanMode::Forced || report.still_installed;
    // Si falló y no hay nada que quitar, no se apunta nada en el historial.
    let record = if n > 0 || !report.still_installed {
        let record = cx.engine.execute(&prog, &report, &ExecuteOptions { permanent: a.permanent, forced })?;
        print_outcome(cx, &report, Some(&record));
        Some(record)
    } else {
        print_outcome(cx, &report, None);
        None
    };
    if a.json {
        let left: Vec<String> = report.items.iter().filter(|i| i.personal.is_some()).map(|i| i.location()).collect();
        let back: Vec<String> = report.put_back().map(|i| i.location()).collect();
        let freed = report.uninstaller_bytes.saturating_add(record.as_ref().filter(|r| r.permanent).map_or(0, |r| r.bytes));
        let kept = record.as_ref().filter(|r| !r.permanent && !r.id.is_empty()).map_or(0, |r| r.bytes);
        cx.json(&json!({ "program": prog.name, "uninstaller_bytes": report.uninstaller_bytes, "freed_bytes": freed, "kept_bytes": kept, "left_bytes": report.left_bytes, "other_account": report.shared, "record": record, "left_untouched": left, "put_back": back }))?;
    }
    Ok(())
}

/// Lo que quedó: lo que liberó el desinstalador, lo guardado por si acaso (con su id) y lo
/// tuyo que se dejó donde estaba.
fn print_outcome(cx: &Ctx, report: &ScanReport, record: Option<&Record>) {
    if let Some(r) = record {
        let done = r.items.iter().filter(|i| i.status == ItemStatus::Done).count();
        let reboot = r.items.iter().filter(|i| i.status == ItemStatus::PendingReboot).count();
        let failed = r.items.iter().filter(|i| matches!(i.status, ItemStatus::Failed(_))).count();
        if !r.items.is_empty() {
            say!(cx, "\n{}", cx.t(
                format!("Resumen: {done} quitados, {reboot} al reiniciar, {failed} con error."),
                format!("Summary: {done} removed, {reboot} on restart, {failed} with errors."),
            ));
        }
        for i in r.items.iter().filter(|i| i.status != ItemStatus::Done) {
            say!(cx, "  {} → {}", i.location, text::item_status(cx.lang, &i.status));
        }
    }
    say!(cx, "");
    if report.uninstaller_bytes > 0 {
        say!(cx, "{}", cx.t(format!("Liberado por el desinstalador: {}.", cx.size(report.uninstaller_bytes)), format!("Freed by the uninstaller: {}.", cx.size(report.uninstaller_bytes))));
    }
    let size = cx.size(report.left_bytes);
    match report.stays() {
        Stays::Nothing => {}
        Stays::OtherAccount => say!(cx, "{}", cx.t(format!("Otra cuenta de este equipo la usa: sus archivos ({size}) siguen en el disco."), format!("Another account on this computer uses it: its files ({size}) stay on the disk."))),
        Stays::Files => say!(cx, "{}", cx.t(format!("Windows todavía guarda sus archivos ({size}) en el disco."), format!("Windows still keeps its files ({size}) on the disk."))),
        Stays::Common => say!(cx, "{}", cx.t("Se queda lo que puede usar otra cuenta de este equipo.", "What another account on this computer may use stays.")),
    }
    // Sin id no hay nada guardado; con él, aunque solo sean claves del registro (0 bytes), se puede devolver.
    if let Some(r) = record.filter(|r| !r.id.is_empty() && r.items.iter().any(|i| matches!(i.status, ItemStatus::Done | ItemStatus::PendingReboot))) {
        if r.permanent {
            say!(cx, "{}", cx.t(format!("Borrado del todo: {}. No se puede deshacer.", cx.size(r.bytes)), format!("Deleted for good: {}. It can't be undone.", cx.size(r.bytes))));
        } else {
            say!(cx, "{}", cx.t(
                format!("Guardado por si acaso: {}. Aún ocupa sitio en el disco. Para vaciarlo ya: raiz-cli quarantine delete {}", cx.size(r.bytes), r.id),
                format!("Kept just in case: {}. It still takes up disk space. To empty it now: raiz-cli quarantine delete {}", cx.size(r.bytes), r.id),
            ));
            say!(cx, "{}", cx.t(
                format!("Para devolverlo: raiz-cli quarantine restore {}  (el programa en sí no vuelve: habría que instalarlo otra vez).", r.id),
                format!("To put it back: raiz-cli quarantine restore {}  (the program itself doesn't come back: you would have to install it again).", r.id),
            ));
        }
    }
    if let Some(kind) = report.put_back().filter_map(|i| i.personal).max() {
        let what = text::personal_things(cx.lang, kind);
        say!(cx, "{}", cx.t(
            format!("Su desinstalador borró sin preguntar cosas tuyas ({what}). Raíz las había guardado antes y las ha devuelto a su sitio."),
            format!("Its uninstaller deleted things of yours without asking ({what}). Raíz had saved them first and put them back."),
        ));
    }
    let mut mine: Vec<&str> = report.items.iter().filter_map(|i| i.personal).map(|p| text::personal_label(cx.lang, p)).collect();
    mine.sort_unstable();
    mine.dedup();
    if !mine.is_empty() {
        say!(cx, "{}", cx.t(format!("Se dejó sin tocar lo tuyo: {}.", mine.join(", ")), format!("What is yours was left untouched: {}.", mine.join(", "))));
    }
}

// ---------------------------------------------------------------- guardado por si acaso

fn cmd_quarantine(cx: &Ctx, q: Q) -> Result<()> {
    match q {
        Q::List { json } => {
            let mut records = cx.engine.records();
            records.sort_by_key(|r| std::cmp::Reverse(r.created));
            if json {
                return cx.json(&json!(records));
            }
            if records.is_empty() {
                // La carpeta solo la pueden abrir los administradores: sin permisos parece vacía.
                if !cx.engine.p.sys.is_elevated() {
                    bail!("{}", cx.t(ADMIN.0, ADMIN.1));
                }
                say!(cx, "{}", cx.t("No hay nada guardado por si acaso.", "Nothing is kept just in case."));
                return Ok(());
            }
            say!(cx, "{} {} {} {} {}", pad("Id", 18), pad(cx.t("Programa", "Program"), 30), pad(cx.t("Elementos", "Items"), 9), pad(cx.t("Tamaño", "Size"), 9), cx.t("Estado", "Status"));
            for r in &records {
                let state = if r.damaged {
                    cx.t("no se puede leer", "can't be read")
                } else if r.restored {
                    text::fate_label(cx.lang, Fate::Restored)
                } else if r.permanent {
                    cx.t("borrado del todo", "deleted for good")
                } else {
                    text::fate_label(cx.lang, Fate::Kept)
                };
                say!(cx, "{} {} {} {} {state} ({})", pad(&r.id, 18), pad(&truncate(&r.program_name, 30), 30), pad(&r.items.len().to_string(), 9), pad(&cx.size(r.bytes), 9), text::fmt_ago(cx.lang, r.created));
            }
            say!(cx, "\n{}", cx.t(format!("Ocupa {} en total.", cx.size(cx.engine.quarantine_bytes())), format!("Takes up {} in total.", cx.size(cx.engine.quarantine_bytes()))));
        }
        Q::Restore { id } => {
            let r = cx.engine.restore(&id)?;
            say!(cx, "{}", cx.t(format!("Devueltos a su sitio: {}.", r.restored), format!("Put back: {}.", r.restored)));
            for (loc, err) in &r.failed {
                say!(cx, "  {} {loc}: {}", cx.t("no se pudo devolver", "couldn't put back"), text::reason(cx.lang, err));
            }
            if r.needs_reboot {
                say!(cx, "{}", cx.t("Hace falta reiniciar Windows para terminar.", "Windows needs to restart to finish."));
            }
            if !r.failed.is_empty() {
                bail!(cx.t(format!("{} elementos no se pudieron devolver", r.failed.len()), format!("{} items couldn't be put back", r.failed.len())));
            }
        }
        Q::Delete { id } => {
            let freed = cx.engine.delete_record(&id)?;
            say!(cx, "{}", cx.t(format!("Borrado del todo; liberados {}.", cx.size(freed)), format!("Deleted for good; freed {}.", cx.size(freed))));
        }
        Q::Purge { days } => {
            let freed = cx.engine.purge_older_than(days)?;
            say!(cx, "{}", cx.t(format!("Borrado lo que llevaba más de {days} días; liberados {}.", cx.size(freed)), format!("Deleted what was older than {days} days; freed {}.", cx.size(freed))));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- sobras

fn cmd_orphans(cx: &Ctx, remove: bool, yes: bool, json: bool) -> Result<()> {
    cx.quiet.set(json);
    let mut report = cx.engine.orphans(&progress_fn(cx.lang, json));
    protect_personal(&mut report);
    if json && !remove {
        return cx.json(&json!(report));
    }
    say!(cx, "{}:", cx.t("Sobras de programas que ya no están", "Leftovers from programs that are gone"));
    print_report(cx, &report);
    if !remove {
        if !report.items.is_empty() {
            say!(cx, "\n{}", cx.t("Para quitar las marcadas: raiz-cli orphans --remove", "To remove the marked ones: raiz-cli orphans --remove"));
        }
        return Ok(());
    }
    let n = report.selected_count();
    if n == 0 {
        say!(cx, "\n{}", cx.t("No hay nada que quitar.", "Nothing to remove."));
        return if json { cx.json(&json!({ "record": null })) } else { Ok(()) };
    }
    if !yes {
        let q = cx.t(format!("\n¿Quitar {n} elementos ({})? Se guardan por si acaso.", cx.size(report.selected_bytes())), format!("\nRemove {n} items ({})? They are kept just in case.", cx.size(report.selected_bytes())));
        if !cx.confirm(&q)? {
            return Err(cx.cancelled());
        }
    }
    let name = cx.t("Sobras de programas que ya no están", "Leftovers from programs that are gone");
    let record = cx.engine.execute_orphans(name, &report, &ExecuteOptions::default())?;
    print_outcome(cx, &report, Some(&record));
    if json {
        cx.json(&json!({ "record": record }))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- temporales

fn group_name(cx: &Ctx, g: &JunkGroup) -> String {
    let base = text::junk_label(cx.lang, g.kind);
    match &g.app {
        Some(a) => format!("{base} ({a})"),
        None => base.to_string(),
    }
}

fn cmd_clean(cx: &Ctx, yes: bool, json: bool) -> Result<()> {
    cx.quiet.set(json);
    let mut groups = cx.engine.junk(&|k| {
        if !json {
            eprintln!("  {}: {}…", cx.t("buscando", "searching"), text::junk_label(cx.lang, k));
        }
    });
    // Lo que tiene un programa abierto encima no se toca ahora.
    for g in groups.iter_mut().filter(|g| g.busy.is_some()) {
        g.selected = false;
    }
    let marked = groups.iter().filter(|g| g.selected).count();
    let bytes: u64 = groups.iter().filter(|g| g.selected).map(|g| g.bytes).sum();
    for g in &groups {
        let mark = if g.selected { "[x]" } else { "[ ]" };
        let busy = g.busy.as_ref().map(|b| cx.t(format!("  — está abierto: {b}"), format!("  — it is open: {b}"))).unwrap_or_default();
        say!(cx, "  {mark} {} — {}, {}{busy}", group_name(cx, g), cx.lang.count(g.items.len(), ("elemento", "elementos"), ("item", "items")), cx.size(g.bytes));
    }
    if marked == 0 {
        say!(cx, "\n{}", cx.t("No hay nada que limpiar.", "Nothing to clean."));
        return if json { cx.json(&clean_json(cx, &groups, None)) } else { Ok(()) };
    }
    say!(cx, "\n{}", cx.t(format!("Marcados: {marked} grupos, {}.", cx.size(bytes)), format!("Marked: {marked} groups, {}.", cx.size(bytes))));
    if !yes {
        let q = cx.t("Se borran para siempre y no se pueden devolver. ¿Seguir?", "They are deleted for good and can't be put back. Continue?");
        if !cx.confirm(q)? {
            return Err(cx.cancelled());
        }
    }
    cx.watch_ctrlc();
    let out = cx.engine.clean_junk(&groups, &cx.cancel, &|_| {})?;
    say!(cx, "{}", cx.t(
        format!("Liberado: {} ({} borrados).", cx.size(out.freed), out.removed),
        format!("Freed: {} ({} deleted).", cx.size(out.freed), out.removed),
    ));
    if out.skipped > 0 {
        say!(cx, "{}", cx.t(format!("Se saltaron {} que estaban en uso o sin permiso.", out.skipped), format!("{} were skipped because they are in use or not allowed.", out.skipped)));
    }
    if json {
        cx.json(&clean_json(cx, &groups, Some(out)))?;
    }
    if cx.cancel.load(Ordering::SeqCst) { Err(cx.cancelled()) } else { Ok(()) }
}

fn clean_json(cx: &Ctx, groups: &[JunkGroup], out: Option<raiz_core::cleanup::CleanOutcome>) -> serde_json::Value {
    let g: Vec<_> = groups
        .iter()
        .map(|g| {
            let items: Vec<_> = g.items.iter().map(|i| json!({ "path": i.path, "is_dir": i.is_dir, "size": i.size })).collect();
            json!({ "kind": format!("{:?}", g.kind), "name": group_name(cx, g), "bytes": g.bytes, "selected": g.selected, "busy": g.busy, "items": items })
        })
        .collect();
    json!({ "groups": g, "outcome": out.map(|o| json!({ "freed": o.freed, "removed": o.removed, "skipped": o.skipped })) })
}

// ---------------------------------------------------------------- arranque

fn source_key(s: &StartupSource) -> &'static str {
    match s {
        StartupSource::Run { .. } => "run",
        StartupSource::Folder { .. } => "folder",
        StartupSource::Task { .. } => "task",
        StartupSource::Store { .. } => "store",
        StartupSource::Service { .. } => "service",
    }
}

/// El id exacto o, si no, un nombre exacto que no se repita.
fn find_entry<'a>(cx: &Ctx, entries: &'a [StartupEntry], query: &str) -> Result<&'a StartupEntry> {
    if let Some(e) = entries.iter().find(|e| e.id == query) {
        return Ok(e);
    }
    let q = query.trim().to_lowercase();
    let same: Vec<&StartupEntry> = entries.iter().filter(|e| e.name.to_lowercase() == q).collect();
    match same.as_slice() {
        [one] => Ok(one),
        [] => bail!(cx.t(format!("No hay nada que arranque con Windows que coincida con «{query}»."), format!("Nothing that starts with Windows matches “{query}”."))),
        many => {
            let mut msg = cx.t(format!("«{query}» coincide con varias entradas; usa el id exacto:"), format!("“{query}” matches several entries; use the exact id:"));
            for e in many {
                msg.push_str(&format!("\n  {}", e.id));
            }
            bail!(msg)
        }
    }
}

fn cmd_startup(cx: &Ctx, json: bool, action: Option<Switch>) -> Result<()> {
    cx.quiet.set(json);
    let mut programs = cx.engine.programs();
    programs.extend(cx.engine.store_programs());
    let entries = cx.engine.startup_entries(&programs);
    let (id, enable, yes) = match action {
        None => return list_startup(cx, &entries, &programs, json),
        Some(Switch::On { id }) => (id, true, true),
        Some(Switch::Off { id, yes }) => (id, false, yes),
    };
    let e = find_entry(cx, &entries, &id)?;
    if matches!(e.source, StartupSource::Service { .. }) {
        bail!(cx.t("Los servicios solo se enseñan: se cambian desde los servicios de Windows.", "Services are view only: change them from Windows services."));
    }
    if e.enabled == enable {
        say!(cx, "{}", cx.t(format!("{} ya estaba así.", e.name), format!("{} was already like that.", e.name)));
        return if json { cx.json(&json!({ "id": e.id, "enabled": enable, "changed": false })) } else { Ok(()) };
    }
    if !enable && e.keep && !yes && !cx.confirm(&cx.t(format!("«{}» es de seguridad, de controladores o de Windows: mejor dejarlo. ¿Desactivarlo igual?", e.name), format!("“{}” is security, a driver or part of Windows: better left alone. Turn it off anyway?", e.name)))? {
        return Err(cx.cancelled());
    }
    cx.engine.set_startup_enabled(e, enable)?;
    if enable {
        say!(cx, "{}", cx.t(format!("Activado: {}.", e.name), format!("Turned on: {}.", e.name)));
    } else {
        say!(cx, "{}", cx.t(
            format!("Desactivado: {}. No se ha borrado; para volver a activarlo: raiz-cli startup on \"{}\"", e.name, e.id),
            format!("Turned off: {}. Nothing was deleted; to turn it back on: raiz-cli startup on \"{}\"", e.name, e.id),
        ));
    }
    if json {
        cx.json(&json!({ "id": e.id, "enabled": enable, "changed": true }))?;
    }
    Ok(())
}

fn list_startup(cx: &Ctx, entries: &[StartupEntry], programs: &[Program], json: bool) -> Result<()> {
    let program_name = |e: &StartupEntry| e.program.as_ref().and_then(|id| programs.iter().find(|p| &p.id == id)).map(|p| p.name.clone());
    if json {
        let v: Vec<_> = entries
            .iter()
            .map(|e| json!({ "id": e.id, "name": e.name, "publisher": e.publisher, "command": e.command, "program": program_name(e), "enabled": e.enabled, "missing": e.missing, "keep": e.keep, "source": source_key(&e.source) }))
            .collect();
        return cx.json(&json!(v));
    }
    if entries.is_empty() {
        say!(cx, "{}", cx.t("No hay nada que arranque con Windows.", "Nothing starts with Windows."));
        return Ok(());
    }
    for e in entries {
        let mut notes = vec![text::startup_source_label(cx.lang, &e.source)];
        if e.missing {
            notes.push(cx.t("ya no existe", "it is gone"));
        }
        if e.keep {
            notes.push(cx.t("mejor dejarlo", "better left alone"));
        }
        let mark = if e.enabled { "[x]" } else { "[ ]" };
        say!(cx, "{mark} {} {}  ({})", pad(&truncate(&e.name, 34), 34), pad(&truncate(&program_name(e).unwrap_or_default(), 24), 24), notes.join(", "));
        say!(cx, "      id: {}", e.id);
    }
    say!(cx, "\n{}", cx.t(
        format!("{} activas de {}. Para cambiar una: raiz-cli startup off|on <id>", entries.iter().filter(|e| e.enabled).count(), entries.len()),
        format!("{} on out of {}. To change one: raiz-cli startup off|on <id>", entries.iter().filter(|e| e.enabled).count(), entries.len()),
    ));
    Ok(())
}

// ---------------------------------------------------------------- historial

fn cmd_history(cx: &Ctx, json: bool) -> Result<()> {
    let events = cx.engine.history();
    if json {
        return cx.json(&json!(events));
    }
    if events.is_empty() {
        say!(cx, "{}", cx.t("Todavía no se ha quitado nada.", "Nothing has been removed yet."));
        return Ok(());
    }
    let l = cx.lang;
    for e in &events {
        let mut parts = Vec::new();
        if e.freed() > 0 {
            parts.push(format!("{} {}", text::fate_label(l, Fate::Freed), cx.size(e.freed())));
        }
        if e.fate == Fate::Kept && e.leftover_bytes > 0 {
            parts.push(format!("{} {}", text::fate_label(l, Fate::Kept), cx.size(e.leftover_bytes)));
        }
        if e.fate == Fate::Restored {
            parts.push(text::event_fate(l, e).into());
        }
        // Los archivos temporales no tienen nombre propio: basta con decirlo una vez.
        let (what, how) = if e.name.is_empty() { (text::event_label(l, e.kind), "") } else { (e.name.as_str(), text::event_label(l, e.kind)) };
        say!(cx, "{} {} {}  {}", pad(&text::fmt_ago(l, e.when), 16), pad(&truncate(what, 34), 34), pad(&truncate(how, 36), 36), if parts.is_empty() { "-".into() } else { parts.join(", ") });
    }
    let freed = events.iter().fold(0u64, |t, e| t.saturating_add(e.freed()));
    let kept = events.iter().filter(|e| e.fate == Fate::Kept).fold(0u64, |t, e| t.saturating_add(e.leftover_bytes));
    say!(cx, "\n{}", cx.t(format!("Liberado en total: {}.", cx.size(freed)), format!("Freed in total: {}.", cx.size(freed))));
    if kept > 0 {
        say!(cx, "{}", cx.t(
            format!("Guardado por si acaso ahora: {}. Para verlo: raiz-cli quarantine list. Para vaciar algo: raiz-cli quarantine delete <id>", cx.size(kept)),
            format!("Kept just in case right now: {}. To see it: raiz-cli quarantine list. To empty something: raiz-cli quarantine delete <id>", cx.size(kept)),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use raiz_core::cleanup::{JunkItem, JunkKind};
    use raiz_core::platform::RegValue;

    use super::*;

    #[derive(Clone, Default)]
    struct Sink(Rc<RefCell<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Sink {
        fn text(&self) -> String {
            String::from_utf8(self.0.borrow().clone()).unwrap()
        }
    }

    fn cx(engine: &Engine, lang: Lang, input: &str) -> (Ctx, Sink) {
        let sink = Sink::default();
        let cx = Ctx::with_io(engine.clone(), lang, Box::new(sink.clone()), Box::new(std::io::Cursor::new(input.as_bytes().to_vec())));
        (cx, sink)
    }

    /// Ejecuta una orden como si se hubiera escrito, y devuelve su resultado y lo que imprimió.
    fn exec(engine: &Engine, lang: Lang, input: &str, args: &[&str]) -> (Result<()>, String) {
        let cli = Cli::try_parse_from(std::iter::once("raiz-cli").chain(args.iter().copied())).unwrap();
        let (cx, out) = cx(engine, lang, input);
        let r = run(&cx, cli.cmd);
        (r, out.text())
    }

    fn ok(engine: &Engine, lang: Lang, args: &[&str]) -> String {
        let (r, out) = exec(engine, lang, "", args);
        r.unwrap();
        out
    }

    /// La demo sin lo que ya trae en su historial.
    fn demo() -> Engine {
        let e = Engine::demo();
        e.p.fs.remove_file(r"C:\ProgramData\Raiz\history.json").unwrap();
        assert!(e.history().is_empty());
        e
    }

    fn profile(e: &Engine) -> String {
        raiz_core::winpath::join(&e.p.dirs.app_data, r"Mozilla\Firefox\Profiles\x1y2z3.default-release\prefs.js")
    }

    #[test]
    fn el_idioma_sale_de_la_orden_y_si_no_de_windows() {
        assert!(Cli::try_parse_from(["raiz-cli", "--lang", "fr", "list"]).is_err());
        assert!(matches!(Cli::try_parse_from(["raiz-cli", "list", "--lang", "en"]).unwrap().lang, Some(LangArg::En)));
        assert_eq!(make_engine(true, None).unwrap().1, Lang::Es);
        assert_eq!(make_engine(true, Some(Lang::En)).unwrap().1, Lang::En);
        let e = demo();
        let es = ok(&e, Lang::Es, &["list"]);
        let en = ok(&e, Lang::En, &["list"]);
        assert!(es.contains("Nombre") && es.contains("sin datos") && es.contains("programas.") && es.contains("5,0 MB"), "{es}");
        assert!(en.contains("Name") && en.contains("no data") && en.contains("programs.") && en.contains("5.0 MB"), "{en}");
        assert_eq!(es.lines().count(), en.lines().count());
        // Sin medir: lo que declara cada uno.
        let fast: serde_json::Value = serde_json::from_str(&ok(&e, Lang::Es, &["list", "--fast", "--json"])).unwrap();
        let rows = fast.as_array().unwrap();
        assert!(rows.len() > 10 && rows.iter().all(|r| r["stats"]["size_bytes"] == r["program"]["estimated_size"]));
        let measured: serde_json::Value = serde_json::from_str(&ok(&e, Lang::Es, &["list", "--json"])).unwrap();
        assert!(measured.as_array().unwrap().iter().zip(rows).any(|(m, f)| m["stats"]["size_bytes"] != f["stats"]["size_bytes"]));
    }

    #[test]
    fn desinstalar_separa_lo_liberado_de_lo_guardado_y_se_puede_devolver() {
        let e = demo();
        let (r, out) = exec(&e, Lang::Es, "", &["uninstall", "firefox", "--yes"]);
        r.unwrap();
        assert!(!out.to_lowercase().contains("cuarentena"), "{out}");
        let freed = out.lines().find(|l| l.starts_with("Liberado por el desinstalador: 250 MB")).expect("liberado");
        assert!(freed.ends_with('.'));
        let kept = out.lines().find(|l| l.starts_with("Guardado por si acaso: 300 MB")).expect("guardado");
        let id = e.history()[0].record.clone().unwrap();
        // `purge` solo vacía lo que lleva días guardado: recién quitado no haría nada.
        assert!(kept.contains("Aún ocupa") && kept.ends_with(&format!("raiz-cli quarantine delete {id}")), "{kept}");
        assert!(out.contains(&format!("raiz-cli quarantine restore {id}")));
        let h = ok(&e, Lang::Es, &["history"]);
        assert!(h.contains("Desinstalado") && h.contains("Liberado 250 MB") && h.contains("Guardado por si acaso 300 MB"), "{h}");
        assert!(h.contains("Liberado en total: 250 MB.") && h.contains("Guardado por si acaso ahora: 300 MB"), "{h}");
        let q = ok(&e, Lang::En, &["quarantine", "list"]);
        assert!(q.contains(&id) && q.contains("Kept just in case"), "{q}");
        // Devolverlo cambia el historial: ya no ocupa y no cuenta como liberado.
        ok(&e, Lang::En, &["quarantine", "restore", &id]);
        let h = ok(&e, Lang::En, &["history"]);
        assert!(h.contains("Leftovers put back") && h.contains("Freed in total: 250 MB.") && !h.contains("right now"), "{h}");
    }

    /// Su desinstalador falla, o alguien cancela en su ventana.
    #[test]
    fn lo_que_sigue_instalado_no_se_arranca_sin_pedirlo() {
        let e = demo();
        let dir = r"C:\Program Files\Mozilla Firefox";
        let broken = RegValue::sz("UninstallString", &format!(r#""{dir}\firefox.exe" /nada"#));
        e.p.reg.set_value(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Mozilla Firefox 128.0 (x64 es-ES)", &broken).unwrap();
        let (r, out) = exec(&e, Lang::Es, "", &["uninstall", "firefox", "--yes"]);
        assert!(out.contains("sigue instalado") && format!("{:#}", r.unwrap_err()).contains("--force"), "{out}");
        assert!(e.p.fs.exists(dir) && e.history().is_empty());
        // Pidiéndolo, sí, y el historial no dice que lo quitó su desinstalador.
        let (r, out) = exec(&e, Lang::Es, "", &["uninstall", "firefox", "--yes", "--force"]);
        r.unwrap();
        assert!(!e.p.fs.exists(dir), "{out}");
        assert!(ok(&e, Lang::Es, &["history"]).contains("Quitado sin su desinstalador"));
        ok(&e, Lang::Es, &["quarantine", "restore", &e.history()[0].record.clone().unwrap()]);
        assert!(e.p.fs.exists(dir) && !e.history()[0].stays() && ok(&e, Lang::Es, &["history"]).contains("Devuelto a su sitio"));
    }

    #[test]
    fn un_desinstalador_que_no_se_abre_no_para_a_force() {
        let mut p = demo().p.clone();
        p.sys = std::sync::Arc::new(raiz_core::mem::NullSystem { broken: true, ..Default::default() });
        let e = Engine::new(p);
        let dir = r"C:\Program Files\Mozilla Firefox";
        let (r, _) = exec(&e, Lang::Es, "", &["uninstall", "firefox", "--yes"]);
        assert!(r.is_err() && e.p.fs.exists(dir) && e.history().is_empty());
        let (r, out) = exec(&e, Lang::Es, "", &["uninstall", "firefox", "--yes", "--force"]);
        r.unwrap();
        assert!(!e.p.fs.exists(dir) && e.history()[0].name.contains("Firefox"), "{out}");
    }

    /// Un desinstalador sin ventanas no pregunta nada: si se llevaría cosas del usuario, pregunta Raíz.
    #[test]
    fn en_silencio_pregunta_antes_de_llevarse_lo_tuyo() {
        let (dir, mine) = (r"C:\Program Files\7-Zip", r"C:\Program Files\7-Zip\saves\partida.sav");
        let start = || {
            let e = demo();
            e.p.fs.create_dir_all(r"C:\Program Files\7-Zip\saves").unwrap();
            e.p.fs.write_file(mine, b"x").unwrap();
            e
        };
        let e = start();
        for args in [&["uninstall", "7-Zip", "--silent"][..], &["uninstall", "7-Zip", "--silent", "--json"]] {
            let (r, out) = exec(&e, Lang::Es, "n\n", args);
            assert!(r.is_err() && e.p.fs.exists(mine) && e.history().is_empty(), "{args:?}: {out}");
        }
        // Con sus ventanas, ya pregunta él; con --yes, está dicho.
        for (args, input) in [(&["uninstall", "7-Zip"][..], "s\n"), (&["uninstall", "7-Zip", "--silent"], "s\ns\n"), (&["uninstall", "7-Zip", "--silent", "--yes"], "")] {
            let e = start();
            let (r, out) = exec(&e, Lang::Es, input, args);
            r.unwrap_or_else(|err| panic!("{args:?}: {err:#}\n{out}"));
            assert!(!e.p.fs.exists(&format!(r"{dir}\7zFM.exe")) && !e.history().is_empty(), "{args:?}: {out}");
        }
    }

    #[test]
    fn lo_del_usuario_no_se_marca_ni_con_yes_ni_con_medium() {
        let e = demo();
        assert!(e.p.fs.exists(&profile(&e)));
        let scan = ok(&e, Lang::En, &["scan", "firefox", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&scan).unwrap();
        let personal: Vec<_> = v["items"].as_array().unwrap().iter().filter(|i| !i["personal"].is_null()).collect();
        assert!(!personal.is_empty() && personal.iter().all(|i| i["selected"] == false));
        let (r, out) = exec(&e, Lang::En, "", &["uninstall", "firefox", "--yes", "--medium"]);
        r.unwrap();
        assert!(e.p.fs.exists(&profile(&e)), "el perfil se quitó");
        assert!(out.contains("** Yours: Bookmarks and passwords **") && out.contains("What is yours was left untouched: Bookmarks and passwords."), "{out}");
        let mut report = ScanReport::default();
        report.items.push(Leftover { personal: Some(Personal::Wallet), selected: true, ..personal_item() });
        protect_personal(&mut report);
        assert_eq!(report.selected_count(), 0);
    }

    fn personal_item() -> Leftover {
        Leftover {
            id: 1,
            kind: LeftoverKind::Folder,
            target: Target::Path { path: r"C:\x".into(), is_dir: true },
            confidence: Confidence::High,
            evidence: vec![],
            size: 0,
            user_data: false,
            personal: None,
            selected: false,
            owner: None,
        }
    }

    #[test]
    fn simular_no_quita_nada_y_json_es_json() {
        let e = demo();
        let out = ok(&e, Lang::Es, &["uninstall", "firefox", "--dry-run", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["dry_run"], true);
        assert!(e.history().is_empty() && e.records().is_empty());
        let out = ok(&e, Lang::Es, &["uninstall", "firefox", "--yes", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(v["uninstaller_bytes"].as_u64().unwrap() > 0);
        assert_eq!(v["freed_bytes"], v["uninstaller_bytes"]);
        assert!(v["kept_bytes"].as_u64().unwrap() > 0 && v["record"]["id"].is_string() && !v["left_untouched"].as_array().unwrap().is_empty());
        for args in [&["list", "--json"][..], &["quarantine", "list", "--json"], &["history", "--json"], &["orphans", "--json"], &["startup", "--json"]] {
            serde_json::from_str::<serde_json::Value>(&ok(&e, Lang::En, args)).unwrap_or_else(|err| panic!("{args:?}: {err}"));
        }
        let h: serde_json::Value = serde_json::from_str(&ok(&e, Lang::En, &["history", "--json"])).unwrap();
        assert_eq!(h[0]["fate"], "Kept");
    }

    #[test]
    fn ordenes_nuevas_sin_datos_en_los_dos_idiomas() {
        let e = demo();
        for (lang, orphans, clean, startup, history) in [
            (Lang::Es, "Pixel Forge Studio", "Temporales del usuario", "Carpeta Inicio", "Todavía no se ha quitado nada."),
            (Lang::En, "Pixel Forge Studio", "Your temporary files", "Startup folder", "Nothing has been removed yet."),
        ] {
            assert!(ok(&e, lang, &["orphans"]).contains(orphans));
            // `--remove` pregunta, y sin un «sí» no quita ni apunta nada.
            let (r, out) = exec(&e, lang, "n\n", &["orphans", "--remove"]);
            assert!(r.is_err() && out.contains(orphans) && e.history().is_empty());
            // Limpiar también: enseña lo que hay y espera un «sí».
            let (r, out) = exec(&e, lang, "", &["clean"]);
            assert!(r.is_err() && out.contains(clean) && out.contains("[x]") && out.contains("[ ]"), "{out}");
            assert!(ok(&e, lang, &["startup"]).contains(startup));
            assert!(ok(&e, lang, &["history"]).contains(history));
        }
        let (r, _) = exec(&e, Lang::En, "", &["startup", "off", "nada"]);
        assert!(r.unwrap_err().to_string().contains("Nothing that starts with Windows matches “nada”"));
        let (r, _) = exec(&e, Lang::Es, "", &["quarantine", "restore", "../x"]);
        assert!(r.is_err());
    }

    #[test]
    fn quitar_las_sobras_de_la_demo() {
        let e = demo();
        let before = e.orphans(&|_| {});
        assert!(before.selected_count() >= 6 && before.items.iter().any(|i| i.personal.is_some() && !i.selected));
        let out = ok(&e, Lang::Es, &["orphans", "--remove", "--yes", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["record"]["items"].as_array().unwrap().len(), before.selected_count());
        assert!(v["record"]["items"].as_array().unwrap().iter().all(|i| i["status"] == "Done"), "{out}");
        assert_eq!(e.orphans(&|_| {}).selected_count(), 0);
        // Y se puede devolver todo.
        assert!(e.restore(v["record"]["id"].as_str().unwrap()).unwrap().failed.is_empty());
        assert_eq!(e.orphans(&|_| {}).selected_count(), before.selected_count());
    }

    #[test]
    fn limpiar_la_demo_borra_lo_marcado_y_nada_mas() {
        let e = demo();
        let out = ok(&e, Lang::En, &["clean", "--yes", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let kinds: Vec<_> = v["groups"].as_array().unwrap().iter().map(|g| g["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"UserTemp") && kinds.contains(&"RecycleBin") && kinds.contains(&"TempDocuments"));
        assert!(v["outcome"]["freed"].as_u64().unwrap() > 1 << 30 && v["outcome"]["removed"].as_u64().unwrap() > 5);
        // Lo de hoy y los documentos siguen ahí; lo viejo no.
        assert!(e.p.fs.exists(r"C:\Users\Ana\AppData\Local\Temp\descarga-de-hoy.tmp"));
        assert!(!e.p.fs.exists(r"C:\Users\Ana\AppData\Local\Temp\nsu8E1C.tmp"));
        // La papelera no va marcada de serie.
        assert!(e.p.sys.recycle_bin().is_some_and(|b| b.bytes > 0));
        assert!(ok(&e, Lang::En, &["history"]).contains("Freed"));
    }

    #[test]
    fn preguntar_acepta_si_y_rechaza_todo_lo_demas() {
        let e = demo();
        for (input, want) in [("s\n", true), ("Sí\n", true), ("y\n", true), ("YES\n", true), ("n\n", false), ("\n", false), ("", false), ("quizá\n", false)] {
            assert_eq!(cx(&e, Lang::Es, input).0.confirm("¿?").unwrap(), want, "{input:?}");
        }
        // Una desinstalación sin --yes que se rechaza no quita ni apunta nada.
        let (r, _) = exec(&e, Lang::Es, "n\n", &["uninstall", "firefox"]);
        assert!(r.unwrap_err().downcast_ref::<Abort>().is_some());
        assert!(e.history().is_empty() && e.records().is_empty());
    }

    fn startup_entry(name: &str, source: StartupSource, enabled: bool, keep: bool) -> StartupEntry {
        StartupEntry {
            id: format!("id:{name}"),
            name: name.into(),
            publisher: None,
            command: r"C:\x.exe".into(),
            exe: None,
            program: None,
            enabled,
            missing: false,
            keep,
            source,
        }
    }

    #[test]
    fn arranque_se_lista_y_se_busca_por_id_o_nombre() {
        let e = demo();
        let run_src = StartupSource::Run { hive: Hive::CurrentUser, key: "k".into(), value: "v".into(), approved: "a".into() };
        let entries = vec![
            startup_entry("Spotify", run_src.clone(), true, false),
            startup_entry("Driver", StartupSource::Service { name: "d".into() }, true, true),
            startup_entry("Twin", run_src.clone(), false, false),
            startup_entry("twin", run_src, false, false),
        ];
        let (c, out) = cx(&e, Lang::En, "");
        list_startup(&c, &entries, &[], false).unwrap();
        let t = out.text();
        assert!(t.contains("[x] Spotify") && t.contains("[ ] Twin") && t.contains("better left alone") && t.contains("Service (view only)"), "{t}");
        assert!(t.contains("id: id:Spotify") && t.contains("2 on out of 4"), "{t}");
        assert_eq!(find_entry(&c, &entries, "id:Twin").unwrap().id, "id:Twin");
        assert_eq!(find_entry(&c, &entries, " SPOTIFY ").unwrap().id, "id:Spotify");
        let err = find_entry(&c, &entries, "TWIN").unwrap_err().to_string();
        assert!(err.contains("id:Twin") && err.contains("id:twin"), "{err}");
        let (c, out) = cx(&e, Lang::Es, "");
        list_startup(&c, &entries, &[], true).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out.text()).unwrap();
        assert_eq!((v[1]["keep"].clone(), v[1]["source"].clone()), (true.into(), "service".into()));
    }

    #[test]
    fn limpieza_nombra_los_grupos_y_el_json_los_lleva() {
        let e = demo();
        let g = JunkGroup {
            kind: JunkKind::BrowserCache,
            app: Some("Chrome".into()),
            items: vec![JunkItem { path: r"C:\c".into(), is_dir: true, size: 7, modified: None }],
            bytes: 7,
            selected: false,
            busy: Some("Chrome".into()),
        };
        let (c, _) = cx(&e, Lang::Es, "");
        assert_eq!(group_name(&c, &g), "Caché de navegadores (Chrome)");
        let v = clean_json(&c, &[g], None);
        assert_eq!((v["groups"][0]["kind"].clone(), v["groups"][0]["busy"].clone(), v["outcome"].clone()), ("BrowserCache".into(), "Chrome".into(), serde_json::Value::Null));
    }

    #[test]
    fn lo_guardado_sin_bytes_tambien_dice_como_devolverlo() {
        let e = demo();
        let item = |status| raiz_core::quarantine::RecordItem { kind: LeftoverKind::RegistryKey, location: "HKCU\\Software\\Ñandú 测试".into(), size: 0, status };
        let record = |id: &str, permanent, status| Record { id: id.into(), program_name: "x".into(), created: chrono::Utc::now(), permanent, items: vec![item(status)], ..Default::default() };
        let (c, out) = cx(&e, Lang::Es, "");
        print_outcome(&c, &ScanReport::default(), Some(&record("20240101-000000-abc", false, ItemStatus::Done)));
        assert!(out.text().contains("quarantine restore 20240101-000000-abc"), "{}", out.text());
        // Si todo falló no hay nada guardado que devolver.
        let (c, out) = cx(&e, Lang::Es, "");
        print_outcome(&c, &ScanReport::default(), Some(&record("20240101-000000-abc", false, ItemStatus::Failed("x".into()))));
        assert!(!out.text().contains("restore"), "{}", out.text());
    }
}
