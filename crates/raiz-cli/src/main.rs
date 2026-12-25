//! Raíz: interfaz de línea de comandos.

mod fmt;
mod resolve;

use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use chrono::Utc;
use clap::{Parser, Subcommand};
use raiz_core::engine::{Engine, ExecuteOptions};
use raiz_core::model::*;
use raiz_core::quarantine::{ItemStatus, Record};

use fmt::{human_size, pad, relative_time, truncate};
use resolve::{Resolution, resolve};

#[derive(Parser)]
#[command(name = "raiz-cli", version, about = "Raíz: desinstala programas y quita todos sus restos")]
struct Cli {
    /// Usa datos de demostración (Windows simulado; no toca el equipo)
    #[arg(long, global = true)]
    demo: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lista los programas instalados
    List {
        /// Salida en JSON
        #[arg(long)]
        json: bool,
        /// Incluye runtimes y aplicaciones de Microsoft Store
        #[arg(long)]
        all: bool,
    },
    /// Muestra los restos de un programa sin desinstalar nada
    Scan {
        /// Id o parte del nombre
        programa: String,
        #[arg(long)]
        json: bool,
    },
    /// Desinstala un programa y quita sus restos
    Uninstall {
        /// Id o parte del nombre
        programa: String,
        /// Pide al desinstalador que no haga preguntas
        #[arg(long)]
        silent: bool,
        /// No pregunta (y cierra los procesos que bloqueen)
        #[arg(long, short = 'y')]
        yes: bool,
        /// Solo muestra lo que se haría
        #[arg(long)]
        dry_run: bool,
        /// Borra definitivamente, sin cuarentena
        #[arg(long)]
        permanent: bool,
        /// Marca también los restos de confianza media
        #[arg(long)]
        medium: bool,
    },
    /// Gestiona la cuarentena
    #[command(subcommand)]
    Quarantine(Q),
}

#[derive(Subcommand)]
enum Q {
    /// Lista las entradas
    List,
    /// Restaura una entrada
    Restore { id: String },
    /// Borra definitivamente una entrada
    Delete { id: String },
    /// Borra lo que lleve más de N días
    Purge {
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
}

/// El usuario abortó (código de salida 2).
#[derive(Debug)]
struct Abort;
impl std::fmt::Display for Abort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancelado.")
    }
}
impl std::error::Error for Abort {}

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

fn wait_for_enter() {
    print!("\nPulsa Enter para cerrar esta ventana…");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

fn main() -> ExitCode {
    let double_click = opened_by_double_click();
    if double_click && std::env::args().len() <= 1 {
        println!("Raíz, versión para la línea de comandos.\n");
        println!("Para usar Raíz con ventanas, abre raiz.exe (no raiz-cli.exe).\n");
        println!("Esta versión se usa escribiendo órdenes en una terminal, por ejemplo:");
        println!("  raiz-cli list                 lista los programas instalados");
        println!("  raiz-cli scan firefox         muestra los restos que encontraría");
        println!("  raiz-cli uninstall firefox    desinstala y quita los restos");
        println!("  raiz-cli --help               todas las opciones");
        wait_for_enter();
        return ExitCode::SUCCESS;
    }
    let cli = Cli::parse();
    let code = match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<Abort>().is_some() => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::from(1)
        }
    };
    if double_click {
        wait_for_enter();
    }
    code
}

fn make_engine(demo: bool) -> Result<Engine> {
    if demo {
        return Ok(Engine::demo());
    }
    let engine = match Engine::native() {
        Ok(e) => e,
        Err(e) => bail!("{e:#}\nSugerencia: usa --demo para probar Raíz con datos simulados."),
    };
    if !engine.p.sys.is_elevated() {
        eprintln!("Aviso: no tienes permisos de administrador; algunos restos no se podrán encontrar ni quitar.");
    }
    Ok(engine)
}

fn run(cli: Cli) -> Result<()> {
    let engine = make_engine(cli.demo)?;
    if cli.demo {
        eprintln!("[modo demostración: nada se toca en tu equipo]");
    }
    match cli.cmd {
        Cmd::List { json, all } => cmd_list(&engine, json, all),
        Cmd::Scan { programa, json } => cmd_scan(&engine, &programa, json),
        Cmd::Uninstall { programa, silent, yes, dry_run, permanent, medium } => {
            cmd_uninstall(&engine, &programa, silent, yes, dry_run, permanent, medium)
        }
        Cmd::Quarantine(q) => cmd_quarantine(&engine, q),
    }
}

// ---------------------------------------------------------------- utilidades

fn confirm(question: &str) -> Result<bool> {
    eprint!("{question} [s/N] ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "s" | "si" | "sí" | "y" | "yes"))
}

/// Busca el programa. Si no hay coincidencias entre los clásicos, prueba con Microsoft Store.
fn find_program(engine: &Engine, query: &str) -> Result<Program> {
    let mut progs = engine.programs();
    let mut res = resolve(&progs, query);
    if matches!(res, Resolution::None(_)) {
        let store = engine.store_programs();
        if !store.is_empty() {
            progs.extend(store);
            res = resolve(&progs, query);
        }
    }
    match res {
        Resolution::One(i) => Ok(progs.swap_remove(i)),
        Resolution::None(s) => {
            let mut msg = format!("No hay ningún programa que coincida con «{query}».");
            if !s.is_empty() {
                msg.push_str("\n¿Quisiste decir?");
                for i in s {
                    msg.push_str(&format!("\n  - {}", progs[i].name));
                }
            }
            bail!(msg)
        }
        Resolution::Many(v) => {
            let mut msg = format!("«{query}» coincide con varios programas; usa el id exacto:");
            for i in v {
                msg.push_str(&format!("\n  {}  ({})", progs[i].id, progs[i].name));
            }
            bail!(msg)
        }
    }
}

fn kind_label(k: LeftoverKind) -> &'static str {
    match k {
        LeftoverKind::Folder => "Carpetas",
        LeftoverKind::File => "Archivos",
        LeftoverKind::Shortcut => "Accesos directos",
        LeftoverKind::RegistryKey => "Claves del registro",
        LeftoverKind::RegistryValue => "Valores del registro",
        LeftoverKind::UninstallEntry => "Entradas de desinstalación",
        LeftoverKind::InstallerData => "Datos del instalador",
        LeftoverKind::Startup => "Arranque con Windows",
        LeftoverKind::Service => "Servicios",
        LeftoverKind::ScheduledTask => "Tareas programadas",
        LeftoverKind::PathEntry => "Entradas del PATH",
        LeftoverKind::FileAssociation => "Asociaciones de archivos",
        LeftoverKind::ComObject => "Componentes COM",
        LeftoverKind::ShellExtension => "Extensiones del explorador",
        LeftoverKind::Trace => "Rastros de uso",
    }
}

fn conf_label(c: Confidence) -> &'static str {
    match c {
        Confidence::High => "alta",
        Confidence::Medium => "media",
        Confidence::Low => "baja",
    }
}

fn evidence_text(e: &Evidence) -> String {
    match e {
        Evidence::UninstallEntry => "entrada en «Agregar o quitar programas»".into(),
        Evidence::IsInstallDir => "carpeta de instalación".into(),
        Evidence::InsideInstallDir { dir } => format!("dentro de {dir}"),
        Evidence::ReferencesInstallDir { .. } => "apunta a la carpeta de instalación".into(),
        Evidence::ShortcutTarget { target } => format!("acceso directo a {target}"),
        Evidence::ServiceBinary { image } => format!("el servicio ejecuta {image}"),
        Evidence::TaskCommand { command } => format!("la tarea ejecuta {command}"),
        Evidence::ExactName { name } => format!("el nombre coincide: {name}"),
        Evidence::VendorAndProduct { vendor, product } => format!("fabricante y producto: {vendor}\\{product}"),
        Evidence::CreatedWithInstall { .. } => "creado a la vez que la instalación".into(),
        Evidence::PartialName { name } => format!("nombre parecido: {name}"),
        Evidence::EmptyAfterCleanup => "quedará vacío".into(),
        Evidence::MsiProductCode { code } => format!("registro de Windows Installer {code}"),
        Evidence::ProgIdOfProgram { progid } => format!("tipo de archivo {progid}"),
        Evidence::ClsidOfProgram { clsid } => format!("componente COM {clsid}"),
        Evidence::StoreFamily { family } => format!("aplicación de Store {family}"),
        Evidence::UsageTrace { .. } => "rastro de uso de Windows".into(),
        Evidence::MissingTarget { path } => format!("apunta a algo que ya no existe: {path}"),
        Evidence::GhostProgram { name, exe } => format!("Windows recuerda «{name}» en {exe} y ya no está"),
        Evidence::Untouched { days } => format!("sin cambios desde hace {days} días"),
    }
}

fn exclude_text(r: &ExcludeReason) -> String {
    match r {
        ExcludeReason::Protected => "protegido del sistema".into(),
        ExcludeReason::SharedWith { program } => format!("lo usa también {program}"),
        ExcludeReason::SharedDll => "archivo compartido (SharedDLLs)".into(),
    }
}

fn print_report(report: &ScanReport) {
    if report.items.is_empty() {
        println!("No se encontraron restos.");
    }
    let mut kinds: Vec<LeftoverKind> = report.items.iter().map(|i| i.kind).collect();
    kinds.sort();
    kinds.dedup();
    for k in kinds {
        let items: Vec<&Leftover> = report.items.iter().filter(|i| i.kind == k).collect();
        println!("\n{} ({})", kind_label(k), items.len());
        for it in items {
            let mark = if it.selected { "[x]" } else { "[ ]" };
            let size = if it.size > 0 { format!(", {}", human_size(it.size)) } else { String::new() };
            let ud = if it.user_data { "  ** DATOS DE USUARIO **" } else { "" };
            println!("  {mark} {} (confianza {}{size}){ud}", it.location(), conf_label(it.confidence));
            if let Some(e) = it.evidence.first() {
                println!("        motivo: {}", evidence_text(e));
            }
        }
    }
    if !report.excluded.is_empty() {
        println!("\nExcluidos, no se tocarán ({})", report.excluded.len());
        for x in &report.excluded {
            println!("  [-] {}  ({})", x.location, exclude_text(&x.reason));
        }
    }
    println!(
        "\nSeleccionados: {} de {} elementos, {}.",
        report.selected_count(),
        report.items.len(),
        human_size(report.selected_bytes())
    );
}

fn progress_fn(quiet: bool) -> impl Fn(ScanEvent) {
    move |ev| {
        let ScanEvent::Stage(s) = ev else { return };
        if quiet {
            return;
        }
        let t = match s {
            ScanStage::Files => "archivos",
            ScanStage::Shortcuts => "accesos directos",
            ScanStage::Registry => "registro",
            ScanStage::Classes => "tipos de archivo y componentes",
            ScanStage::Services => "servicios",
            ScanStage::Tasks => "tareas programadas",
            ScanStage::Finishing => "últimos detalles",
        };
        eprintln!("  buscando: {t}…");
    }
}

// ---------------------------------------------------------------- list

fn cmd_list(engine: &Engine, json: bool, all: bool) -> Result<()> {
    let mut progs = engine.programs();
    if all {
        progs.extend(engine.store_programs());
    }
    let procs = engine.processes();
    let usage = engine.usage_index();
    let mut visible: Vec<&Program> = progs.iter().filter(|p| all || !p.is_runtime).collect();
    visible.sort_by_key(|p| p.name.to_lowercase());
    let rows: Vec<(&Program, ProgramStats)> =
        visible.into_iter().map(|p| (p, engine.stats(p, &progs, &procs, &usage))).collect();

    if json {
        let v: Vec<_> = rows.iter().map(|(p, s)| serde_json::json!({ "program": p, "stats": s })).collect();
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let now = Utc::now();
    println!(
        "{} {} {} {} {} Estado",
        pad("Nombre", 34),
        pad("Versión", 12),
        pad("Editor", 24),
        pad("Tamaño", 9),
        pad("Último uso", 16)
    );
    for (p, s) in &rows {
        let mut flags = Vec::new();
        if s.running_processes > 0 {
            flags.push("en ejecución");
        }
        if s.autostart {
            flags.push("arranca con Windows");
        }
        if p.is_broken {
            flags.push("roto");
        }
        let size = s.size_bytes.map(human_size).unwrap_or_else(|| "-".into());
        println!(
            "{} {} {} {} {} {}",
            pad(&truncate(&p.name, 34), 34),
            pad(&truncate(p.version.as_deref().unwrap_or("-"), 12), 12),
            pad(&truncate(p.publisher.as_deref().unwrap_or("-"), 24), 24),
            pad(&size, 9),
            pad(&relative_time(s.last_used, now), 16),
            flags.join(", ")
        );
    }
    println!("\n{} programas.", rows.len());
    Ok(())
}

// ---------------------------------------------------------------- scan

fn cmd_scan(engine: &Engine, query: &str, json: bool) -> Result<()> {
    let prog = find_program(engine, query)?;
    let anchors = engine.prepare(&prog);
    let report = engine.scan(&prog, &anchors, ScanMode::Forced, &progress_fn(json));
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("Restos de {}:", prog.name);
        print_report(&report);
    }
    Ok(())
}

// ---------------------------------------------------------------- uninstall

fn cmd_uninstall(
    engine: &Engine,
    query: &str,
    silent: bool,
    yes: bool,
    dry_run: bool,
    permanent: bool,
    medium: bool,
) -> Result<()> {
    let prog = find_program(engine, query)?;
    println!("Programa: {} {}", prog.name, prog.version.as_deref().unwrap_or(""));
    let anchors = engine.prepare(&prog);

    let blocking = engine.blocking_processes(&anchors);
    if !blocking.is_empty() {
        println!("Procesos abiertos que bloquean la desinstalación:");
        for pr in &blocking {
            println!("  - {} (pid {}, {})", pr.name, pr.pid, human_size(pr.memory));
        }
        if !dry_run {
            if !yes {
                eprintln!("Ciérralos o ejecuta de nuevo con --yes para que Raíz los cierre.");
                return Err(Abort.into());
            }
            for pr in &blocking {
                match engine.kill(pr.pid) {
                    Ok(()) => println!("  cerrado: {}", pr.name),
                    Err(e) => eprintln!("  no se pudo cerrar {}: {e:#}", pr.name),
                }
            }
        }
    }

    let mode = if dry_run {
        println!("(simulación) no se ejecuta el desinstalador.");
        ScanMode::Forced
    } else {
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let _ = ctrlc::set_handler(move || c.store(true, Ordering::SeqCst));
        match engine.launcher_of(&prog, silent) {
            Some(l) => println!("Lo desinstala {l}: confirma en su ventana. Raíz sigue sola cuando termine (Ctrl+C para dejar de esperar)."),
            None => println!("Ejecutando el desinstalador oficial…"),
        }
        match engine.run_uninstaller(&prog, silent, &cancel)? {
            UninstallOutcome::Finished { exit_code } => {
                match exit_code {
                    Some(0) | None => println!("El desinstalador terminó."),
                    Some(c) => println!("El desinstalador terminó con código {c}."),
                }
                ScanMode::AfterUninstall
            }
            UninstallOutcome::Cancelled => {
                eprintln!("Desinstalación cancelada.");
                return Err(Abort.into());
            }
            UninstallOutcome::NoUninstaller => {
                println!("No hay desinstalador: se hará una limpieza forzada.");
                ScanMode::Forced
            }
        }
    };

    println!("Buscando restos…");
    let mut report = engine.scan(&prog, &anchors, mode, &progress_fn(false));
    if report.still_installed {
        println!("Aviso: el programa sigue instalado (el desinstalador falló o se canceló).");
    }
    if medium {
        for it in report.items.iter_mut().filter(|i| i.confidence >= Confidence::Medium) {
            it.selected = true;
        }
    }
    print_report(&report);

    let n = report.selected_count();
    if n == 0 {
        println!("\nNo hay nada que quitar.");
        return Ok(());
    }
    if dry_run {
        println!("\n(simulación) no se ha quitado nada.");
        return Ok(());
    }
    if !yes {
        let q = format!("\n¿Quitar {n} elementos ({})?", human_size(report.selected_bytes()));
        if !confirm(&q)? {
            return Err(Abort.into());
        }
    }
    let record = engine.execute(&prog, &report, &ExecuteOptions { permanent, forced: mode == ScanMode::Forced })?;
    print_record(&record);
    Ok(())
}

fn status_text(s: &ItemStatus) -> String {
    match s {
        ItemStatus::Done => "hecho".into(),
        ItemStatus::PendingReboot => "pendiente de reinicio".into(),
        ItemStatus::Failed(e) => format!("falló: {e}"),
        ItemStatus::Restored => "restaurado".into(),
        ItemStatus::RestoreFailed(e) => format!("no se pudo restaurar: {e}"),
    }
}

fn print_record(r: &Record) {
    let done = r.items.iter().filter(|i| i.status == ItemStatus::Done).count();
    let reboot = r.items.iter().filter(|i| i.status == ItemStatus::PendingReboot).count();
    let failed: Vec<_> = r.items.iter().filter(|i| matches!(i.status, ItemStatus::Failed(_))).collect();
    println!("\nResumen: {done} quitados, {reboot} pendientes de reinicio, {} con error; {}.", failed.len(), human_size(r.bytes));
    for i in r.items.iter().filter(|i| i.status != ItemStatus::Done) {
        println!("  {} → {}", i.location, status_text(&i.status));
    }
    if r.permanent {
        println!("Borrado definitivo: no se puede deshacer.");
    } else {
        println!("Los restos quedan 7 días en la cuarentena. Para deshacerlo: raiz-cli quarantine restore {}", r.id);
    }
}

// ---------------------------------------------------------------- quarantine

fn cmd_quarantine(engine: &Engine, q: Q) -> Result<()> {
    match q {
        Q::List => {
            let mut records = engine.records();
            records.sort_by_key(|r| std::cmp::Reverse(r.created));
            if records.is_empty() {
                println!("La cuarentena está vacía.");
                return Ok(());
            }
            let now = Utc::now();
            println!("{} {} {} {} Estado", pad("Id", 18), pad("Programa", 30), pad("Elementos", 9), pad("Tamaño", 9));
            for r in &records {
                let state = if r.restored {
                    "restaurado"
                } else if r.permanent {
                    "borrado definitivo"
                } else {
                    "en cuarentena"
                };
                println!(
                    "{} {} {} {} {state} ({})",
                    pad(&r.id, 18),
                    pad(&truncate(&r.program_name, 30), 30),
                    pad(&r.items.len().to_string(), 9),
                    pad(&human_size(r.bytes), 9),
                    relative_time(Some(r.created), now)
                );
            }
            println!("\nOcupa {} en total.", human_size(engine.quarantine_bytes()));
        }
        Q::Restore { id } => {
            let r = engine.restore(&id)?;
            println!("Restaurados: {}.", r.restored);
            for (loc, err) in &r.failed {
                println!("  no se pudo restaurar {loc}: {err}");
            }
            if r.needs_reboot {
                println!("Hace falta reiniciar Windows para terminar.");
            }
            if !r.failed.is_empty() {
                bail!("{} elementos no se pudieron restaurar", r.failed.len());
            }
        }
        Q::Delete { id } => {
            let freed = engine.delete_record(&id)?;
            println!("Entrada borrada; liberados {}.", human_size(freed));
        }
        Q::Purge { days } => {
            let freed = engine.purge_older_than(days)?;
            println!("Vaciado lo que tenía más de {days} días; liberados {}.", human_size(freed));
        }
    }
    Ok(())
}
