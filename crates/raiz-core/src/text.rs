//! Textos que comparten la interfaz y la CLI, en español e inglés: tamaños, fechas, nombres
//! de las cosas y pruebas. Cada texto se escribe una sola vez, con sus dos idiomas juntos.

use std::fmt::Display;

use chrono::{DateTime, Datelike, NaiveDate, Utc};

use crate::cleanup::JunkKind;
use crate::history::{EventKind, Fate, HistoryEvent};
use crate::model::*;
use crate::quarantine::{self, ItemStatus};
use crate::startup::StartupSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    /// A partir de la etiqueta de Windows (`es-AR`, `en-US`...): lo que no es español, inglés.
    pub fn from_tag(tag: &str) -> Lang {
        if tag.trim().to_ascii_lowercase().starts_with("es") { Lang::Es } else { Lang::En }
    }

    pub fn pick<T>(self, es: T, en: T) -> T {
        if self == Lang::Es { es } else { en }
    }

    /// Como [`Lang::pick`], y cambia cada `{}` por el siguiente argumento.
    pub fn fill(self, es: &str, en: &str, args: &[&dyn Display]) -> String {
        let mut out = String::new();
        let mut it = args.iter();
        let mut rest = self.pick(es, en);
        while let Some(i) = rest.find("{}") {
            out.push_str(&rest[..i]);
            if let Some(a) = it.next() {
                out.push_str(&a.to_string());
            }
            rest = &rest[i + 2..];
        }
        out.push_str(rest);
        out
    }

    /// «1 programa», «12 programas»: cada idioma da su singular y su plural.
    pub fn count(self, n: usize, es: (&str, &str), en: (&str, &str)) -> String {
        let (one, many) = self.pick(es, en);
        format!("{} {}", self.number(n as u64), if n == 1 { one } else { many })
    }

    /// Número con separador de miles.
    pub fn number(self, n: u64) -> String {
        let digits = n.to_string();
        // En español, los números de cuatro cifras van seguidos.
        if digits.len() < 4 || (self == Lang::Es && digits.len() == 4) {
            return digits;
        }
        let sep = self.pick('.', ',');
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }
}

// ---------------------------------------------------------------- formatos

/// «1,2 GB» en español, «1.2 GB» en inglés.
pub fn fmt_size(lang: Lang, bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let s = if u == 0 || v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    let s = if lang == Lang::Es { s.replace('.', ",") } else { s };
    format!("{s} {}", UNITS[u])
}

pub fn days_since(when: DateTime<Utc>) -> i64 {
    (Utc::now() - when).num_days().max(0)
}

/// «hace 3 días» / «3 days ago».
pub fn fmt_ago(lang: Lang, when: DateTime<Utc>) -> String {
    let days = days_since(when);
    let (es, en) = match days {
        0 => ("hoy".to_string(), "today".to_string()),
        1 => ("ayer".to_string(), "yesterday".to_string()),
        2..=29 => (format!("hace {days} días"), format!("{days} days ago")),
        30..=364 => {
            let m = (days / 30).max(1);
            if m == 1 {
                ("hace 1 mes".to_string(), "1 month ago".to_string())
            } else {
                (format!("hace {m} meses"), format!("{m} months ago"))
            }
        }
        _ => {
            let y = days / 365;
            if y == 1 {
                ("hace 1 año".to_string(), "1 year ago".to_string())
            } else {
                (format!("hace {y} años"), format!("{y} years ago"))
            }
        }
    };
    lang.pick(es, en)
}

pub fn fmt_date(lang: Lang, d: NaiveDate) -> String {
    d.format(lang.pick("%d/%m/%Y", "%-d %b %Y")).to_string()
}

/// La conversión a hora local falla (o entra en pánico) con fechas fuera de lo que admite el
/// sistema: solo se convierte en un rango seguro.
fn local(d: DateTime<Utc>) -> Option<DateTime<chrono::Local>> {
    (1971..=2999).contains(&d.year()).then(|| d.with_timezone(&chrono::Local))
}

pub fn fmt_datetime(lang: Lang, d: DateTime<Utc>) -> String {
    let pat = lang.pick("%d/%m/%Y %H:%M", "%-d %b %Y %H:%M");
    local(d).map_or_else(|| d.format(pat).to_string(), |l| l.format(pat).to_string())
}

/// El día en que cae `d` aquí, unos `days` días después.
pub fn fmt_day(lang: Lang, d: DateTime<Utc>, days: u32) -> String {
    let d = d.checked_add_signed(chrono::Duration::days(i64::from(days))).unwrap_or(d);
    fmt_date(lang, local(d).map_or_else(|| d.date_naive(), |l| l.date_naive()))
}

/// «marzo de 2025» / «March 2025».
pub fn fmt_month(lang: Lang, d: DateTime<Utc>) -> String {
    const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let m = d.month0() as usize;
    lang.pick(format!("{} de {}", ES[m], d.year()), format!("{} {}", EN[m], d.year()))
}

// ---------------------------------------------------------------- nombres de las cosas

pub fn installer_label(lang: Lang, p: &Program) -> &'static str {
    if p.is_store() {
        return "Microsoft Store";
    }
    match p.installer {
        InstallerKind::Msi => "Windows Installer (MSI)",
        InstallerKind::Inno => "Inno Setup",
        InstallerKind::Nsis => "NSIS",
        InstallerKind::Squirrel => "Squirrel",
        InstallerKind::InstallShield => "InstallShield",
        InstallerKind::Unknown => lang.pick("Propio del programa", "The program's own"),
    }
}

/// Qué tan seguro es que algo sea del programa, dicho para cualquiera.
pub fn confidence_label(lang: Lang, c: Confidence) -> &'static str {
    match c {
        Confidence::High => lang.pick("Es suyo", "Belongs to it"),
        Confidence::Medium => lang.pick("Parece suyo", "Looks like it"),
        Confidence::Low => lang.pick("No es seguro", "Not sure"),
    }
}

pub fn stage_label(lang: Lang, s: ScanStage) -> &'static str {
    match s {
        ScanStage::Files => lang.pick("Carpetas y archivos", "Folders and files"),
        ScanStage::Shortcuts => lang.pick("Accesos directos", "Shortcuts"),
        ScanStage::Registry => lang.pick("Registro de Windows", "Windows registry"),
        ScanStage::Classes => lang.pick("Tipos de archivo y menús", "File types and menus"),
        ScanStage::Services => lang.pick("Servicios", "Services"),
        ScanStage::Tasks => lang.pick("Tareas programadas", "Scheduled tasks"),
        ScanStage::Finishing => lang.pick("Comprobando que nada sea de otro programa", "Checking nothing belongs to another program"),
    }
}

/// Nombre de un tipo de resto.
pub fn kind_label(lang: Lang, k: LeftoverKind) -> &'static str {
    use LeftoverKind::*;
    let (es, en) = match k {
        Folder => ("Carpeta", "Folder"),
        File => ("Archivo", "File"),
        Shortcut => ("Acceso directo", "Shortcut"),
        RegistryKey => ("Ajustes en el registro", "Registry settings"),
        RegistryValue => ("Dato en el registro", "Registry value"),
        UninstallEntry => ("Entrada en la lista de programas", "Entry in the list of programs"),
        InstallerData => ("Datos de su instalador", "Installer data"),
        Startup => ("Arranca con Windows", "Starts with Windows"),
        Service => ("Servicio", "Service"),
        ScheduledTask => ("Tarea programada", "Scheduled task"),
        PathEntry => ("Entrada de la variable PATH", "PATH entry"),
        FirewallRule => ("Regla del cortafuegos", "Firewall rule"),
        FileAssociation => ("Tipo de archivo", "File type"),
        ComObject => ("Componente para otros programas", "Component for other programs"),
        ShellExtension => ("Opción del menú del botón derecho", "Right-click menu item"),
        Trace => ("Rastro de uso", "Usage trace"),
    };
    lang.pick(es, en)
}

/// Lo que hay del usuario en un resto.
pub fn personal_label(lang: Lang, k: Personal) -> &'static str {
    match k {
        Personal::Creations => lang.pick("Cosas hechas por ti", "Things you made"),
        Personal::Servers => lang.pick("Servidores guardados", "Saved servers"),
        Personal::Documents => lang.pick("Documentos tuyos", "Your documents"),
        Personal::SavedGames => lang.pick("Partidas guardadas", "Saved games"),
        Personal::BrowserProfile => lang.pick("Marcadores y contraseñas", "Bookmarks and passwords"),
        Personal::Mail => lang.pick("Correo", "Email"),
        Personal::Messages => lang.pick("Mensajes", "Messages"),
        Personal::Passwords => lang.pick("Contraseñas", "Passwords"),
        Personal::Wallet => lang.pick("Cartera de criptomonedas", "Crypto wallet"),
    }
}

/// Lo mismo, dentro de una frase.
pub fn personal_things(lang: Lang, k: Personal) -> &'static str {
    match k {
        Personal::Creations => lang.pick("perfiles, listas o plantillas que hiciste", "profiles, lists or templates you made"),
        Personal::Servers => lang.pick("servidores guardados", "saved servers"),
        Personal::Documents => lang.pick("documentos o notas", "documents or notes"),
        Personal::SavedGames => lang.pick("partidas guardadas", "saved games"),
        Personal::BrowserProfile => lang.pick("marcadores y contraseñas", "bookmarks and passwords"),
        Personal::Mail => lang.pick("correo", "email"),
        Personal::Messages => lang.pick("mensajes", "messages"),
        Personal::Passwords => lang.pick("contraseñas", "passwords"),
        Personal::Wallet => lang.pick("una cartera de criptomonedas", "a crypto wallet"),
    }
}

/// Con el programa se irían cosas del usuario. `store`: las borra Windows, seguro.
pub fn yours_warning(lang: Lang, k: Personal, store: bool) -> String {
    let what = [&personal_things(lang, k) as &dyn std::fmt::Display];
    if store {
        lang.fill("Dentro hay cosas tuyas: {}. Windows las borra al quitarla y no se pueden recuperar. Si las quieres, cópialas antes.", "It has things of yours inside: {}. Windows deletes them along with it and they cannot be recovered. If you want them, copy them first.", &what)
    } else {
        lang.fill("En su carpeta hay cosas tuyas: {}. Su desinstalador puede llevárselas. Si las quieres, cópialas antes.", "There are things of yours in its folder: {}. Its uninstaller may take them. If you want them, copy them first.", &what)
    }
}

pub fn exclude_reason(lang: Lang, r: &ExcludeReason) -> String {
    match r {
        ExcludeReason::Protected => lang.pick("Es de Windows: nunca se toca", "Part of Windows: never touched").into(),
        ExcludeReason::SharedWith { program } => lang.fill("También lo usa «{}»", "“{}” uses it too", &[program]),
        ExcludeReason::SharedDll => lang.pick("Lo comparten varios programas", "Shared by several programs").into(),
        ExcludeReason::OtherAccount => lang.pick("Puede usarlo otra cuenta de este equipo", "Another account on this computer may use it").into(),
    }
}

/// Dónde está un resto, con los textos en el idioma de la interfaz.
pub fn location(lang: Lang, t: &Target) -> String {
    match t {
        Target::RegValue { hive, path, name } if name.is_empty() => format!("{}\\{path} → {}", hive.short(), lang.pick("(Predeterminado)", "(Default)")),
        Target::Service { name } => lang.fill("Servicio {}", "Service {}", &[name]),
        Target::Task { name } => lang.fill("Tarea {}", "Task {}", &[name]),
        _ => t.location(),
    }
}

pub fn evidence_text(lang: Lang, e: &Evidence) -> String {
    use Evidence::*;
    match e {
        UninstallEntry => lang.pick("Es su entrada en la lista de programas de Windows.", "It is its entry in the Windows list of programs.").into(),
        IsInstallDir => lang.pick("Es la carpeta donde se instaló.", "It is the folder where it was installed.").into(),
        InsideInstallDir { dir } => lang.fill("Está dentro de su carpeta: {}", "It is inside its folder: {}", &[dir]),
        ReferencesInstallDir { data } => lang.fill("Apunta a su carpeta: {}", "It points to its folder: {}", &[data]),
        ShortcutTarget { target } => lang.fill("Abre {}", "It opens {}", &[target]),
        ServiceBinary { image } => lang.fill("Ejecuta un archivo suyo: {}", "It runs one of its files: {}", &[image]),
        TaskCommand { command } => lang.fill("Ejecuta un archivo suyo: {}", "It runs one of its files: {}", &[command]),
        ExactName { name } => lang.fill("Se llama exactamente igual: «{}»", "It has exactly the same name: “{}”", &[name]),
        VendorAndProduct { vendor, product } => lang.fill("Coinciden el fabricante y el programa: {}\\{}", "The maker and the program match: {}\\{}", &[vendor, product]),
        CreatedWithInstall { delta_secs } => {
            let s = delta_secs.abs();
            let apart = if s < 90 { format!("{s} s") } else { format!("{} min", (s + 30) / 60) };
            lang.fill("Se creó a la vez que el programa ({} de diferencia).", "It was created together with the program ({} apart).", &[&apart])
        }
        PartialName { name } => lang.fill("El nombre se parece («{}»), pero no hay más pruebas.", "The name looks similar (“{}”), but there is no other proof.", &[name]),
        EmptyAfterCleanup => lang.pick("Quedará vacía al quitar lo demás. Si le queda algo, no se toca.", "It will be empty once the rest is gone. If anything is left in it, it stays.").into(),
        MsiProductCode { code } => lang.fill("Lo apuntó Windows al instalarlo ({}).", "Windows wrote it when installing it ({}).", &[code]),
        ProgIdOfProgram { progid } => lang.fill("Es un tipo de archivo suyo ({}).", "It is one of its file types ({}).", &[progid]),
        ClsidOfProgram { clsid } => lang.fill("Es un componente suyo ({}).", "It is one of its components ({}).", &[clsid]),
        StoreFamily { family } => lang.fill("Son los datos de la app de la Store ({}).", "It is the Store app's data ({}).", &[family]),
        FirewallRule { rule, app } => lang.fill("Es la regla «{}», para un archivo suyo: {}", "It is the rule “{}”, for one of its files: {}", &[rule, app]),
        UsageTrace { data } => lang.fill("Windows apuntó que se usó: {}", "Windows noted it was used: {}", &[data]),
        ExeName { exe } => lang.fill("Lleva el nombre de un archivo suyo: {}", "It carries the name of one of its files: {}", &[exe]),
        MissingTarget { path } => lang.fill("Apunta a algo que ya no existe: {}", "It points to something that is gone: {}", &[path]),
        GhostProgram { name, exe } => lang.fill("Windows recuerda «{}» en {}, y ya no está.", "Windows remembers “{}” at {}, and it is gone.", &[name, exe]),
        Untouched { days } => lang.fill("Nada ha cambiado dentro desde hace {} días.", "Nothing inside has changed for {} days.", &[days]),
        SameAsFolder { dir } => lang.fill("Se llama como su carpeta: {}", "It has the same name as its folder: {}", &[dir]),
        KnownPlace { shared: false } => lang.pick("Es donde este programa guarda lo suyo.", "It is where this program keeps its things.").into(),
        KnownPlace { shared: true } => lang.pick("Este programa guarda cosas ahí, pero puede que otros también.", "This program keeps things there, but others may too.").into(),
        PutBack => lang.pick("Su desinstalador lo borró sin preguntar. Raíz lo había guardado y lo ha devuelto a su sitio.", "Its uninstaller deleted it without asking. Raíz had saved it and put it back.").into(),
        Cache => lang.pick("Se vuelve a hacer o a descargar solo. Lo tuyo, que está al lado, se queda.", "It gets made or downloaded again by itself. What is yours, next to it, stays.").into(),
    }
}

/// Fallos de fuera de la cuarentena que puede ver el usuario. Los que acaban en espacio llevan detrás el detalle.
const REASONS: &[(&str, &str)] = &[
    ("Raíz ya está trabajando en otra ventana. Espera a que termine.", "Raíz is already working in another window. Wait for it to finish."),
    ("podría llevarse cosas tuyas y no se han podido poner a salvo. Quítalo con sus ventanas", "it could take things of yours and they could not be saved. Remove it with its own windows"),
    ("Windows no contestó a tiempo", "Windows did not answer in time"),
    ("Windows no ha guardado el cambio", "Windows did not save the change"),
    ("Windows no devolvió el proceso", "Windows did not return the process"),
    ("Windows no pudo vaciar la papelera ", "Windows could not empty the Recycle Bin "),
    ("Raíz se ejecuta con otra cuenta de Windows: la papelera que vería no es la de quien mira la pantalla", "Raíz runs with another Windows account: the Recycle Bin it would see is not the one of whoever is looking at the screen"),
    ("ya no está: quizá lo quitó el propio programa", "it is gone: the program itself may have removed it"),
    ("la protección del sistema está apagada en Windows", "System Protection is turned off in Windows"),
    ("este Windows no tiene puntos de restauración", "this Windows has no restore points"),
    ("Windows ya tiene uno de hace menos de un día", "Windows already has one less than a day old"),
    ("Windows no lo ha guardado", "Windows did not keep it"),
    ("Windows no dijo por qué", "Windows did not say why"),
    ("código ", "code "),
    ("lo decide quien administra este equipo", "whoever manages this PC decides it"),
    ("los servicios solo se enseñan", "services are only shown"),
    ("clave de arranque desconocida", "unknown startup key"),
    ("archivo de la carpeta Inicio no válido", "not a valid file of the Startup folder"),
    ("tarea no válida", "not a valid task"),
    ("app de la Store no válida", "not a valid Store app"),
    ("estado desconocido", "unknown state"),
    ("la tarea no quedó como se pidió", "the task did not end up as asked"),
    ("carpeta de tareas: ", "task folder: "),
    ("servicio de tareas: ", "task service: "),
    ("conectar con las tareas: ", "connecting to the task service: "),
    ("estado de la tarea: ", "task state: "),
    ("cambiar la tarea: ", "changing the task: "),
    ("tarea: ", "task: "),
    ("COM no arrancó ", "COM did not start "),
    ("el hilo de COM se cortó", "the COM thread stopped"),
    ("no se encontró la carpeta de Windows", "the Windows folder was not found"),
    ("no se pudieron leer las apps de la Store", "the Store apps could not be read"),
    ("CreateProcessW devolvió handles inválidos", "CreateProcessW returned invalid handles"),
    ("dirección no válida: ", "not a valid address: "),
    ("tipo de valor no soportado: ", "unsupported value type: "),
    ("no se pudo leer el historial", "the history could not be read"),
    ("el historial es una carpeta", "the history is a folder"),
    ("no se pudo consultar la última versión", "could not ask for the latest version"),
    ("GitHub respondió algo que no se entiende", "GitHub answered something unexpected"),
    ("GitHub no dio ninguna versión", "GitHub gave no version"),
    ("el servidor respondió ", "the server answered "),
    ("la respuesta es más grande de lo esperado", "the answer is bigger than expected"),
    ("la respuesta tarda demasiado", "the answer takes too long"),
];

/// Lo más que se enseña de un motivo: detrás de los de Windows viene a veces un informe entero.
const MAX_REASON: usize = 500;

/// En una línea y con `max` letras como mucho.
pub fn brief(msg: &str, max: usize) -> String {
    let mut out = if msg.contains(['\n', '\r']) { msg.split_whitespace().collect::<Vec<_>>().join(" ") } else { msg.to_string() };
    if let Some((cut, _)) = out.char_indices().nth(max) {
        // Por una palabra entera, si hay alguna cerca.
        let end = out[..cut].rfind(' ').filter(|i| cut - i < 60).unwrap_or(cut);
        out.truncate(end);
        out.truncate(out.trim_end_matches([' ', ',', ';', ':', '.']).len());
        out.push('…');
    }
    out
}

/// La causa de un fallo al quitar una app de la Store. Windows la da en la segunda línea: antes va
/// el código general y después, cómo encontrarlo en el registro de sucesos.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn store_reason(msg: &str) -> &str {
    let mut lines = msg.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("ActivityI"));
    let first = lines.next().unwrap_or(msg);
    lines.next().unwrap_or(first)
}

/// Motivo de un fallo del motor en el idioma de la interfaz. Los de Windows ya vienen en el
/// idioma del equipo y se dejan como están.
pub fn reason(lang: Lang, msg: &str) -> String {
    let msg = &*brief(msg, MAX_REASON);
    if lang == Lang::En {
        for (es, en) in REASONS.iter().chain(quarantine::REASONS) {
            let Some(rest) = msg.strip_prefix(es) else { continue };
            if rest.is_empty() || es.ends_with(' ') {
                return format!("{en}{rest}");
            }
            // `qué se hacía: por qué falló`
            if let Some(cause) = rest.strip_prefix(": ") {
                return format!("{en}: {}", reason(lang, cause));
            }
        }
    }
    msg.to_string()
}

pub fn item_status(lang: Lang, s: &ItemStatus) -> String {
    match s {
        ItemStatus::Done => lang.pick("Quitado", "Removed").into(),
        ItemStatus::PendingReboot => lang.pick("Se quitará al reiniciar", "Will be removed on restart").into(),
        ItemStatus::Failed(e) => lang.fill("No se pudo: {}", "Couldn't: {}", &[&reason(lang, e)]),
        ItemStatus::Restored => lang.pick("Devuelto a su sitio", "Put back").into(),
        ItemStatus::RestoreFailed(e) => lang.fill("No se pudo devolver: {}", "Couldn't put it back: {}", &[&reason(lang, e)]),
    }
}

/// Qué se limpia en la pantalla «Limpieza».
pub fn junk_label(lang: Lang, k: JunkKind) -> &'static str {
    let (es, en) = match k {
        JunkKind::UserTemp => ("Temporales del usuario", "Your temporary files"),
        JunkKind::WindowsTemp => ("Temporales de Windows", "Windows temporary files"),
        JunkKind::TempDocuments => ("Documentos olvidados entre los temporales", "Documents left among temporary files"),
        JunkKind::CrashReports => ("Volcados e informes de errores", "Crash dumps and error reports"),
        JunkKind::DriverSetups => ("Instaladores de controladores ya usados", "Used driver installers"),
        JunkKind::BrowserCache => ("Caché de navegadores", "Browser cache"),
        JunkKind::AppCache => ("Caché de otros programas", "Other programs' cache"),
        JunkKind::GpuCache => ("Sombreadores de la tarjeta gráfica", "Graphics card shader cache"),
        JunkKind::RecycleBin => ("Papelera", "Recycle Bin"),
    };
    lang.pick(es, en)
}

/// De dónde arranca algo con Windows.
pub fn startup_source_label(lang: Lang, s: &StartupSource) -> &'static str {
    let (es, en) = match s {
        StartupSource::Run { .. } => ("Orden de arranque", "Startup entry"),
        StartupSource::Folder { .. } => ("Carpeta Inicio", "Startup folder"),
        StartupSource::Task { .. } => ("Tarea programada", "Scheduled task"),
        StartupSource::Store { .. } => ("App de la Store", "Store app"),
        StartupSource::Service { .. } => ("Servicio (solo se enseña)", "Service (view only)"),
    };
    lang.pick(es, en)
}

/// Qué clase de cosa quitó Raíz, para el historial.
pub fn event_label(lang: Lang, k: EventKind) -> &'static str {
    let (es, en) = match k {
        EventKind::Uninstall => ("Desinstalado", "Uninstalled"),
        EventKind::Forced => ("Quitado sin su desinstalador", "Removed without its uninstaller"),
        EventKind::Orphans => ("Sobras quitadas", "Leftovers removed"),
        EventKind::Junk => ("Archivos temporales", "Temporary files"),
    };
    lang.pick(es, en)
}

/// Qué fue de lo que se quitó.
pub fn fate_label(lang: Lang, f: Fate) -> &'static str {
    match f {
        Fate::Kept => lang.pick("Guardado por si acaso", "Kept just in case"),
        Fate::Freed => lang.pick("Liberado", "Freed"),
        Fate::Restored => lang.pick("Devuelto a su sitio", "Put back"),
    }
}

/// Qué fue de lo que quitó Raíz esa vez. Si el programa lo quitó su desinstalador, lo que vuelve
/// son sus restos.
pub fn event_fate(lang: Lang, e: &HistoryEvent) -> &'static str {
    if e.fate == Fate::Restored && e.stays() { lang.pick("Restos devueltos", "Leftovers put back") } else { fate_label(lang, e.fate) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn sizes_extremes() {
        assert_eq!(fmt_size(Lang::En, 0), "0 B");
        assert_eq!(fmt_size(Lang::Es, 1536), "1,5 KB");
        assert_eq!(fmt_size(Lang::En, 1023), "1023 B");
        assert_eq!(fmt_size(Lang::Es, 640 * 1024 * 1024), "640 MB");
        for lang in [Lang::Es, Lang::En] {
            let s = fmt_size(lang, u64::MAX);
            assert!(s.ends_with(" TB") && !s.contains("inf") && !s.contains("NaN"), "{s}");
        }
        assert_eq!(fmt_size(Lang::En, 3 * 1024u64.pow(4)), "3.0 TB");
    }

    #[test]
    fn dates_extremes() {
        let now = Utc::now();
        for d in [DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC, now + Duration::days(100_000), now - Duration::days(200_000), DateTime::UNIX_EPOCH] {
            for lang in [Lang::Es, Lang::En] {
                assert!(!fmt_datetime(lang, d).is_empty());
                assert!(!fmt_day(lang, d, u32::MAX).is_empty());
                assert!(!fmt_ago(lang, d).is_empty());
                assert!(!fmt_month(lang, d).is_empty());
            }
        }
        assert_eq!(fmt_ago(Lang::En, now + Duration::days(5)), "today");
        assert!(!fmt_date(Lang::Es, NaiveDate::MIN).is_empty());
        assert!(!fmt_date(Lang::En, NaiveDate::MAX).is_empty());
        assert_eq!(fmt_date(Lang::Es, NaiveDate::from_ymd_opt(2024, 3, 9).unwrap()), "09/03/2024");
        assert_eq!(fmt_date(Lang::En, NaiveDate::from_ymd_opt(2024, 3, 9).unwrap()), "9 Mar 2024");
    }

    #[test]
    fn numeros_y_plurales() {
        assert_eq!(Lang::Es.number(0), "0");
        assert_eq!(Lang::Es.number(4210), "4210");
        assert_eq!(Lang::Es.number(12_345_678), "12.345.678");
        assert_eq!(Lang::En.number(4210), "4,210");
        assert_eq!(Lang::Es.count(1, ("programa", "programas"), ("program", "programs")), "1 programa");
        assert_eq!(Lang::En.count(0, ("programa", "programas"), ("program", "programs")), "0 programs");
    }

    #[test]
    fn idioma_del_sistema() {
        assert_eq!(Lang::from_tag("es-AR"), Lang::Es);
        assert_eq!(Lang::from_tag(" ES "), Lang::Es);
        assert_eq!(Lang::from_tag("pt-BR"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }

    #[test]
    fn motivos_en_los_dos_idiomas() {
        let of = |s: &str| (item_status(Lang::Es, &ItemStatus::Failed(s.into())), item_status(Lang::En, &ItemStatus::Failed(s.into())));
        assert_eq!(of("lo tiene abierto otro programa"), ("No se pudo: lo tiene abierto otro programa".into(), "Couldn't: another program has it open".into()));
        assert_eq!(of("contiene un programa instalado: Git").1, "Couldn't: it contains an installed program: Git");
        assert_eq!(of("Acceso denegado. (os error 5)").1, "Couldn't: Acceso denegado. (os error 5)");
        assert_eq!(reason(Lang::En, "Windows no contestó a tiempo: tarea no válida"), "Windows did not answer in time: not a valid task");
        assert_eq!(reason(Lang::En, "Windows no dijo por qué: código 7"), "Windows did not say why: code 7");
        for (es, en) in REASONS.iter().chain(quarantine::REASONS) {
            assert_eq!(es.ends_with(' '), en.ends_with(' '), "{es}");
        }
    }

    #[test]
    fn un_motivo_larguisimo_no_llena_la_pantalla() {
        let ps = "Checkpoint-Computer : No se puede ejecutar.\r\nEn línea: 1 Carácter: 32\r\n+ ... nce='Stop'; Checkpoint-Computer\r\n+   ~~~~\r\n";
        for lang in [Lang::Es, Lang::En] {
            assert_eq!(reason(lang, ps), "Checkpoint-Computer : No se puede ejecutar. En línea: 1 Carácter: 32 + ... nce='Stop'; Checkpoint-Computer + ~~~~");
            let long = reason(lang, &"Acción denegada por el sistema. ".repeat(40));
            assert!(long.ends_with("sistema…") || long.ends_with("el…") || long.ends_with("por…"), "{long}");
            assert!(long.chars().count() <= MAX_REASON + 1 && !long.contains('\n'));
            assert_eq!(reason(lang, &"ñ".repeat(900)).chars().count(), MAX_REASON + 1, "sin espacios por los que cortar");
            // Lo corto se queda como está, espacios incluidos.
            assert_eq!(reason(lang, "Acceso denegado. (os error 5) "), "Acceso denegado. (os error 5) ");
        }
    }

    #[test]
    fn la_causa_de_un_fallo_de_la_store() {
        let general = "Deployment failed with HRESULT: 0x80073CFA, Removal failed. Please contact your software vendor. (Exception from HRESULT: 0x80073CFA)";
        let cause = r"error 0x80070032: AppX Deployment Remove operation on package Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe from: C:\Program Files\WindowsApps\Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe failed. An administrator has to remove it.";
        let more = "NOTE: For additional information, look for [ActivityId] 2f4f2b25 in the Event Log or use the command line Get-AppPackageLog -ActivityID 2f4f2b25";
        assert_eq!(store_reason(&format!("{general}\r\n{cause}\r\n{more}")), cause);
        assert_eq!(store_reason(&format!("{general}\r\n\r\n{more}\r\n")), general, "sin causa, el general");
        assert_eq!(store_reason("Acceso denegado."), "Acceso denegado.");
        assert_eq!(store_reason(""), "");
        assert!(reason(Lang::Es, cause).ends_with("An administrator has to remove it."), "cabe entera");
    }

    /// Un fallo escrito solo en español saldría así en la interfaz inglesa.
    #[test]
    fn todo_fallo_tiene_su_pareja_en_ingles() {
        let files = [
            include_str!("engine.rs"),
            include_str!("history.rs"),
            include_str!("quarantine.rs"),
            include_str!("startup.rs"),
            include_str!("update.rs"),
            include_str!("sys/session.rs"),
            include_str!("sys/shell.rs"),
            include_str!("sys/windows.rs"),
        ];
        let marks = ["bail!(", "anyhow!(", ".context(", "with_context(|| format!(", "Error::other(", "Error::other(format!(", "Err(", "Failed(", "invalid(", "com_error(", "NotFound, ", "InvalidInput, ", "InvalidInput, format!(", "InvalidData, ", "TimedOut, ", "Unsupported, ", "PermissionDenied, "];
        // Lo que nunca llega a la pantalla.
        let inner = ["no se puede borrar la raíz de una rama", "acceso directo", "leer el acceso directo", "resolver el acceso directo", "destino del acceso directo"];
        let (mut seen, mut bad) = (0, Vec::new());
        for code in files {
            let code = code.split("\nmod tests").next().unwrap_or(code);
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for (at, _) in line.match_indices('"') {
                    if !marks.iter().any(|m| line[..at].ends_with(m)) {
                        continue;
                    }
                    let text = line[at + 1..].split('"').next().unwrap_or("");
                    let fixed = text.split('{').next().unwrap_or("");
                    if fixed.is_empty() || inner.contains(&fixed) {
                        continue;
                    }
                    seen += 1;
                    let shown = if line[..at].ends_with("com_error(") { format!("{fixed}: ") } else { fixed.to_string() };
                    if reason(Lang::En, &shown) == shown {
                        bad.push(text.to_string());
                    }
                }
            }
        }
        assert!(seen > 25, "solo {seen}");
        assert!(bad.is_empty(), "sin pareja en inglés: {bad:#?}");
    }

    #[test]
    fn huecos_con_cualquier_texto() {
        let name = "Configuración 测试程序 🎮 {} {}";
        for lang in [Lang::Es, Lang::En] {
            assert!(lang.fill("Quitar {}", "Remove {}", &[&name]).contains("测试程序"));
            // Menos o más argumentos que huecos no debe fallar.
            assert_eq!(lang.fill("{} y {}", "{} y {}", &[]), " y ");
            assert_eq!(lang.fill("solo", "solo", &[&1, &2]), "solo");
        }
    }

    #[test]
    fn palabras_del_diseno_en_los_nombres_nuevos() {
        use crate::cleanup::JunkKind::*;
        for k in [UserTemp, WindowsTemp, TempDocuments, CrashReports, DriverSetups, BrowserCache, AppCache, GpuCache, RecycleBin] {
            assert_ne!(junk_label(Lang::Es, k), junk_label(Lang::En, k));
        }
        for f in [Fate::Kept, Fate::Freed, Fate::Restored] {
            assert!(!fate_label(Lang::Es, f).to_lowercase().contains("cuarentena"));
        }
        assert_eq!(fate_label(Lang::Es, Fate::Kept), "Guardado por si acaso");
        assert_eq!(event_label(Lang::En, EventKind::Orphans), "Leftovers removed");
        assert_eq!(startup_source_label(Lang::En, &StartupSource::Task { name: "x".into() }), "Scheduled task");
    }
}
