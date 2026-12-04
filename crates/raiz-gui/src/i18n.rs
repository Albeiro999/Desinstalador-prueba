//! Textos en español e inglés y funciones de formato (tamaños, fechas, pruebas...).

use std::fmt::Display;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use raiz_core::model::*;
use raiz_core::quarantine::ItemStatus;

use crate::settings::LangPref;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    /// Resuelve la preferencia; en automático usa el idioma del sistema.
    pub fn resolve(pref: LangPref) -> Lang {
        match pref {
            LangPref::Es => Lang::Es,
            LangPref::En => Lang::En,
            LangPref::Auto => match crate::sys::system_language() {
                Some(l) if l.trim().to_ascii_lowercase().starts_with("es") => Lang::Es,
                _ => Lang::En,
            },
        }
    }
}

macro_rules! keys {
    ($($k:ident => $es:expr, $en:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Key { $($k),* }
        pub fn t(lang: Lang, key: Key) -> &'static str {
            match (lang, key) {
                $( (Lang::Es, Key::$k) => $es, (Lang::En, Key::$k) => $en, )*
            }
        }
    };
}

keys! {
    // ---- general
    WindowTitle => "Raíz — Desinstalador", "Raíz — Uninstaller";
    Subtitle => "Desinstala de raíz, sin miedo", "Uninstall from the root, fearlessly";
    TabPrograms => "Programas", "Programs";
    TabQuarantine => "Cuarentena", "Quarantine";
    TabSettings => "Ajustes", "Settings";
    DemoBadge => "MODO DEMO", "DEMO MODE";
    DemoTip => "Datos de ejemplo: no se toca nada de este equipo.", "Sample data: nothing on this computer is touched.";
    NoAdmin => "Sin permisos de administrador", "Not running as administrator";
    NoAdminTip => "Algunos restos no se podrán quitar. Cierra Raíz y ábrelo como administrador.", "Some leftovers can't be removed. Close Raíz and run it as administrator.";
    Cancel => "Cancelar", "Cancel";
    Yes => "Sí", "Yes";
    No => "No", "No";
    // ---- programas
    SearchHint => "Buscar por nombre o editor…", "Search by name or publisher…";
    FilterAll => "Todos", "All";
    FilterPrograms => "Programas", "Programs";
    FilterStore => "Microsoft Store", "Microsoft Store";
    FilterAutostart => "Arrancan con Windows", "Start with Windows";
    FilterUnused => "Sin usar en 6 meses", "Unused for 6 months";
    FilterBroken => "Rotos", "Broken";
    SortLabel => "Ordenar", "Sort";
    SortSize => "Tamaño", "Size";
    SortName => "Nombre", "Name";
    SortLastUsed => "Último uso", "Last used";
    SortInstalled => "Fecha de instalación", "Install date";
    Hunter => "Cazador", "Hunter";
    HunterTip => "Haz clic en la ventana de un programa para encontrarlo en la lista.", "Click a program's window to find it in the list.";
    HunterPrompt => "Haz clic en la ventana del programa que quieres encontrar", "Click the window of the program you want to find";
    HunterCancel => "Cancelar", "Cancel";
    HunterNone => "No se encontró ningún programa para esa ventana.", "No program was found for that window.";
    Summary => "{} programas · {}", "{} programs · {}";
    SummaryOne => "1 programa · {}", "1 program · {}";
    Loading => "Cargando programas…", "Loading programs…";
    LoadingStore => "Buscando apps de la Microsoft Store…", "Looking for Microsoft Store apps…";
    NoResults => "Ningún programa coincide con la búsqueda.", "No programs match your search.";
    ColProgram => "Programa", "Program";
    ColSize => "Tamaño", "Size";
    ColLastUsed => "Último uso", "Last used";
    ColInstalled => "Instalado", "Installed";
    BadgeAutostart => "Arranca con Windows", "Starts with Windows";
    BadgeRunning => "Abierto · {} RAM", "Running · {} RAM";
    BadgeStore => "Store", "Store";
    BadgeRuntime => "Runtime compartido", "Shared runtime";
    BadgeBroken => "Roto", "Broken";
    DetVersion => "Versión", "Version";
    DetFolder => "Carpeta", "Folder";
    DetSize => "Tamaño", "Size";
    DetInstalled => "Instalado", "Installed";
    DetLastUsed => "Último uso", "Last used";
    DetProcesses => "Procesos", "Processes";
    DetAutostart => "Arranque automático", "Auto-start";
    DetInstaller => "Instalador", "Installer";
    NotRunning => "Cerrado", "Not running";
    ProcessesFmt => "{} abiertos · {}", "{} running · {}";
    Calculating => "Calculando…", "Calculating…";
    Uninstall => "Desinstalar", "Uninstall";
    ForceRemove => "Forzar eliminación", "Force removal";
    OpenFolder => "Abrir carpeta", "Open folder";
    SelectProgram => "Selecciona un programa para ver sus datos y desinstalarlo.", "Select a program to see its details and uninstall it.";
    SelectProgramHint => "También puedes arrastrar aquí un acceso directo o un .exe.", "You can also drop a shortcut or an .exe here.";
    RuntimeWarn => "Es un runtime compartido: otros programas pueden necesitarlo. Quítalo solo si estás seguro.", "This is a shared runtime: other programs may need it. Remove it only if you are sure.";
    BrokenHint => "Su desinstalador ya no existe. Usa «Forzar eliminación» para buscar sus restos.", "Its uninstaller is gone. Use “Force removal” to look for its leftovers.";
    ForceTip => "No ejecuta el desinstalador: va directo a buscar restos.", "Doesn't run the uninstaller: goes straight to finding leftovers.";
    BatchUninstall => "Desinstalar {} seleccionados", "Uninstall {} selected";
    BatchClear => "Quitar selección", "Clear selection";
    DropHere => "Suelta aquí un acceso directo o un .exe", "Drop a shortcut or an .exe here";
    DropNotFound => "No se reconoce ningún programa para ese archivo.", "No program matches that file.";
    InstallerMsi => "Windows Installer (MSI)", "Windows Installer (MSI)";
    InstallerInno => "Inno Setup", "Inno Setup";
    InstallerNsis => "NSIS", "NSIS";
    InstallerSquirrel => "Squirrel", "Squirrel";
    InstallerShield => "InstallShield", "InstallShield";
    InstallerStore => "Microsoft Store", "Microsoft Store";
    InstallerOther => "Propio del programa", "Program's own";
    // ---- asistente
    StepPrepare => "Preparar", "Prepare";
    StepUninstall => "Desinstalar", "Uninstall";
    StepScan => "Buscar restos", "Find leftovers";
    StepReview => "Revisar", "Review";
    StepDone => "Listo", "Done";
    PrepTitle => "Desinstalar {}", "Uninstall {}";
    PrepIntro => "Revisa estas opciones antes de empezar.", "Review these options before starting.";
    Analyzing => "Analizando el programa…", "Analyzing the program…";
    ProcsTitle => "Procesos abiertos", "Open processes";
    ProcsNone => "No hay procesos de este programa abiertos.", "No processes of this program are open.";
    ProcsHint => "Ciérralos antes de seguir para evitar errores.", "Close them before continuing to avoid errors.";
    CloseAll => "Cerrar todos", "Close all";
    CheckRestore => "Crear punto de restauración", "Create a restore point";
    CheckRestoreHint => "Permite volver atrás desde Windows si algo sale mal.", "Lets you roll back from Windows if something goes wrong.";
    CheckSilent => "Modo silencioso", "Silent mode";
    CheckSilentHint => "El desinstalador no hará preguntas.", "The uninstaller won't ask questions.";
    RestorePointFailed => "No se pudo crear el punto de restauración: {}", "Couldn't create the restore point: {}";
    Waiting => "Esperando a que termine el desinstalador de {}…", "Waiting for the {} uninstaller to finish…";
    WaitingSub => "Puede abrir su propia ventana: sigue sus pasos.", "It may open its own window: follow its steps.";
    LauncherHint => "Lo desinstala {}: confirma en su ventana (puede estar detrás de esta). Raíz sigue sola cuando termine.", "{} handles this uninstall: confirm in its window (it may be behind this one). Raíz continues on its own when it's done.";
    AlreadyDone => "Ya terminó, seguir", "It's done, continue";
    NoUninstallerNote => "Este programa no tiene desinstalador: buscamos sus restos directamente.", "This program has no uninstaller: we look for its leftovers directly.";
    UninstallFailedNote => "El desinstalador falló: {}", "The uninstaller failed: {}";
    ForcedNote => "Limpieza forzada: no se ejecutó el desinstalador.", "Forced cleanup: the uninstaller was not run.";
    Scanning => "Buscando restos de {}…", "Looking for leftovers of {}…";
    ScanningSub => "Revisamos archivos, registro, servicios y tareas.", "We check files, registry, services and tasks.";
    StageFiles => "Archivos y carpetas", "Files and folders";
    StageShortcuts => "Accesos directos", "Shortcuts";
    StageRegistry => "Registro", "Registry";
    StageClasses => "Tipos de archivo y componentes", "File types and components";
    StageServices => "Servicios", "Services";
    StageTasks => "Tareas programadas", "Scheduled tasks";
    StageFinishing => "Terminando…", "Finishing…";
    StillInstalled => "El programa parece seguir instalado. Puede que el desinstalador se cancelara o fallara.", "The program seems to still be installed. The uninstaller may have been cancelled or failed.";
    ForceAnyway => "Forzar limpieza igualmente", "Force cleanup anyway";
    FoundFmt => "Encontramos {} restos · {}", "We found {} leftovers · {}";
    FoundOne => "Encontramos 1 resto · {}", "We found 1 leftover · {}";
    FoundNone => "No encontramos restos. Todo limpio.", "No leftovers found. All clean.";
    ReviewHint => "Marca lo que quieres quitar. Lo recomendado ya está marcado.", "Tick what you want to remove. The recommended items are already ticked.";
    ShowDoubtful => "Mostrar coincidencias dudosas ({})", "Show doubtful matches ({})";
    HideDoubtful => "Ocultar coincidencias dudosas ({})", "Hide doubtful matches ({})";
    SelectRecommended => "Seleccionar recomendados", "Select recommended";
    SelectNone => "Ninguno", "None";
    ProtectedTitle => "Protegido, no se toca ({})", "Protected, left untouched ({})";
    UserData => "Tus datos", "Your data";
    UserDataTip => "Puede contener tus perfiles, partidas guardadas o configuración.", "May contain your profiles, saved games or settings.";
    IfEmpty => "Si queda vacía", "If empty";
    IfEmptyTip => "Solo se quita si, al acabar, no le queda nada de otros programas.", "Only removed if nothing from other programs is left in it.";
    Why => "¿Por qué?", "Why?";
    WhyTitle => "Por qué creemos que es de este programa", "Why we think it belongs to this program";
    PermanentDelete => "Borrar definitivamente (sin cuarentena)", "Delete permanently (no quarantine)";
    PermanentWarn => "No se podrá deshacer.", "This can't be undone.";
    RemoveBtn => "Quitar {} restos ({})", "Remove {} leftovers ({})";
    RemoveOne => "Quitar 1 resto ({})", "Remove 1 leftover ({})";
    RemoveNothing => "No quitar nada", "Remove nothing";
    Removing => "Quitando restos…", "Removing leftovers…";
    CatFiles => "Carpetas y archivos", "Folders and files";
    CatShortcuts => "Accesos directos", "Shortcuts";
    CatRegistry => "Registro", "Registry";
    CatStartup => "Inicio automático", "Auto-start";
    CatServices => "Servicios", "Services";
    CatTasks => "Tareas programadas", "Scheduled tasks";
    CatTypes => "Tipos de archivo y menús", "File types and menus";
    CatTraces => "Rastros", "Traces";
    ConfHigh => "Alta", "High";
    ConfMedium => "Media", "Medium";
    ConfLow => "Baja", "Low";
    ConfLabel => "Confianza {}", "Confidence {}";
    DoneTitle => "{} desinstalado", "{} uninstalled";
    DoneFreed => "Espacio liberado", "Space freed";
    DoneMoved => "Restos quitados", "Leftovers removed";
    DoneQuarantine => "Están en la cuarentena {} días; el espacio se libera al vaciarla.", "They stay in quarantine for {} days; the space is freed when it is emptied.";
    DonePermanent => "Los restos se borraron definitivamente.", "The leftovers were deleted permanently.";
    DoneNothing => "No se quitó ningún resto.", "No leftovers were removed.";
    Undo => "Deshacer", "Undo";
    EmptyNow => "Vaciar ahora", "Empty now";
    DoneRestored => "Restaurado: {} elementos.", "Restored: {} items.";
    DoneEmptied => "Cuarentena vaciada: {} liberados.", "Quarantine emptied: {} freed.";
    NeedsReboot => "Algunos elementos necesitan reiniciar Windows.", "Some items need Windows to restart.";
    FailedItems => "No se pudieron quitar", "Couldn't be removed";
    RebootItems => "Se quitarán al reiniciar", "Will be removed on restart";
    BackToList => "Volver a la lista", "Back to the list";
    StatusDone => "Quitado", "Removed";
    StatusPending => "Pendiente de reinicio", "Pending restart";
    StatusFailed => "Falló", "Failed";
    StatusRestored => "Restaurado", "Restored";
    StatusRestoreFailed => "No se pudo restaurar", "Couldn't restore";
    // ---- lote
    BatchConfirmTitle => "Desinstalar {} programas", "Uninstall {} programs";
    BatchConfirmBody => "Se usará el modo silencioso siempre que se pueda. Solo se quitarán automáticamente los restos de confianza alta, y irán a la cuarentena, donde podrás deshacerlo.", "Silent mode will be used whenever possible. Only high-confidence leftovers will be removed automatically, and they go to quarantine, where you can undo it.";
    BatchStart => "Desinstalar", "Uninstall";
    BatchTitle => "Desinstalación en lote", "Batch uninstall";
    BatchPending => "En espera", "Waiting";
    BatchUninstalling => "Desinstalando…", "Uninstalling…";
    BatchLauncher => "Confirma en la ventana de {}…", "Confirm in the {} window…";
    BatchScanning => "Buscando restos…", "Looking for leftovers…";
    BatchRemoving => "Quitando restos…", "Removing leftovers…";
    BatchDone => "Listo · {} restos · {}", "Done · {} leftovers · {}";
    BatchNoUninstaller => "Sin desinstalador: usa «Forzar eliminación»", "No uninstaller: use “Force removal”";
    BatchCancelled => "Cancelado", "Cancelled";
    BatchStillInstalled => "Sigue instalado: no se quitó nada", "Still installed: nothing was removed";
    BatchFailed => "Falló: {}", "Failed: {}";
    BatchStop => "Detener", "Stop";
    BatchStopping => "Deteniendo…", "Stopping…";
    BatchSummary => "Terminado: {} correctos, {} con problemas · {} quitados", "Finished: {} succeeded, {} with problems · {} removed";
    BatchNote => "Los restos están en la cuarentena: puedes deshacerlo desde esa pestaña.", "The leftovers are in quarantine: you can undo it from that tab.";
    // ---- cuarentena
    QTitle => "Cuarentena", "Quarantine";
    QTotal => "{} en cuarentena", "{} in quarantine";
    QAuto => "Se vacía sola a los {} días.", "Emptied automatically after {} days.";
    QEmptyAll => "Vaciar todo", "Empty all";
    QEmpty => "La cuarentena está vacía. Aquí aparecerán los restos que quites, por si quieres deshacerlo.", "The quarantine is empty. Leftovers you remove will show up here in case you want to undo it.";
    QRestore => "Restaurar", "Restore";
    QDelete => "Vaciar", "Empty";
    QItems => "{} elementos", "{} items";
    QItemOne => "1 elemento", "1 item";
    QConfirmAllTitle => "¿Vaciar toda la cuarentena?", "Empty the whole quarantine?";
    QConfirmAllBody => "Se borrarán para siempre todos los restos guardados. No se podrá deshacer.", "All stored leftovers will be deleted forever. This can't be undone.";
    QConfirmOneTitle => "¿Vaciar «{}»?", "Empty “{}”?";
    QConfirmOneBody => "Se borrarán para siempre estos restos. No se podrá deshacer.", "These leftovers will be deleted forever. This can't be undone.";
    QStateStored => "En cuarentena", "In quarantine";
    QStateRestored => "Restaurado", "Restored";
    QStatePermanent => "Borrado", "Deleted";
    QDetails => "Detalles", "Details";
    QToastRestored => "Restaurado «{}»", "Restored “{}”";
    QToastEmptied => "Vaciado «{}» ({})", "Emptied “{}” ({})";
    QToastAllEmptied => "Cuarentena vaciada ({})", "Quarantine emptied ({})";
    // ---- ajustes
    SGeneral => "General", "General";
    SSafety => "Seguridad", "Safety";
    SLanguage => "Idioma", "Language";
    LangAuto => "Automático", "Automatic";
    LangEs => "Español", "Español";
    LangEn => "English", "English";
    STheme => "Tema", "Theme";
    ThemeDark => "Oscuro", "Dark";
    ThemeLight => "Claro", "Light";
    ThemeSystem => "Sistema", "System";
    SQDays => "Días en cuarentena", "Days in quarantine";
    SQDaysHint => "Los restos quitados se vacían solos pasado este tiempo.", "Removed leftovers are emptied automatically after this time.";
    SDays => "{} días", "{} days";
    SRestorePoint => "Crear punto de restauración por defecto", "Create a restore point by default";
    SSelectMedium => "Marcar también los restos de confianza media", "Also tick medium-confidence leftovers";
    SSelectMediumHint => "Por defecto solo se marcan los de confianza alta.", "By default only high-confidence leftovers are ticked.";
    SPermanent => "Borrar definitivamente, sin cuarentena", "Delete permanently, skipping quarantine";
    SPermanentWarn => "Peligroso: no se podrá deshacer nada.", "Dangerous: nothing can be undone.";
    About => "Acerca de", "About";
    AboutText => "Raíz quita los programas de raíz: restos en disco y registro, con cuarentena y deshacer.", "Raíz removes programs from the root: leftovers on disk and in the registry, with quarantine and undo.";
    VersionFmt => "Versión {}", "Version {}";
    LicenseMit => "Licencia MIT", "MIT License";
    Repository => "Repositorio", "Repository";
}

/// Sustituye cada `{}` por el siguiente argumento.
pub fn tf(lang: Lang, key: Key, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut it = args.iter();
    let mut rest = t(lang, key);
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
    let s = if u == 0 || (u == 1 && v >= 100.0) {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    let s = if lang == Lang::Es { s.replace('.', ",") } else { s };
    format!("{s} {}", UNITS[u])
}

/// «hace 3 días» / «3 days ago».
pub fn fmt_ago(lang: Lang, when: DateTime<Utc>) -> String {
    let days = (Utc::now() - when).num_days().max(0);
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
    if lang == Lang::Es { es } else { en }
}

pub fn fmt_date(lang: Lang, d: NaiveDate) -> String {
    match lang {
        Lang::Es => d.format("%d/%m/%Y").to_string(),
        Lang::En => d.format("%Y-%m-%d").to_string(),
    }
}

pub fn fmt_datetime(lang: Lang, d: DateTime<Utc>) -> String {
    let pat = match lang {
        Lang::Es => "%d/%m/%Y %H:%M",
        Lang::En => "%Y-%m-%d %H:%M",
    };
    // La conversión a hora local falla (o entra en pánico) con fechas fuera de lo que
    // admite el sistema: solo se convierte en un rango seguro.
    if (1971..=2999).contains(&d.year()) {
        d.with_timezone(&chrono::Local).format(pat).to_string()
    } else {
        d.format(pat).to_string()
    }
}

pub fn installer_label(lang: Lang, p: &Program) -> &'static str {
    if p.is_store() {
        return t(lang, Key::InstallerStore);
    }
    t(
        lang,
        match p.installer {
            InstallerKind::Msi => Key::InstallerMsi,
            InstallerKind::Inno => Key::InstallerInno,
            InstallerKind::Nsis => Key::InstallerNsis,
            InstallerKind::Squirrel => Key::InstallerSquirrel,
            InstallerKind::InstallShield => Key::InstallerShield,
            InstallerKind::Unknown => Key::InstallerOther,
        },
    )
}

pub fn confidence_label(lang: Lang, c: Confidence) -> &'static str {
    t(
        lang,
        match c {
            Confidence::High => Key::ConfHigh,
            Confidence::Medium => Key::ConfMedium,
            Confidence::Low => Key::ConfLow,
        },
    )
}

pub fn stage_label(lang: Lang, s: ScanStage) -> &'static str {
    t(
        lang,
        match s {
            ScanStage::Files => Key::StageFiles,
            ScanStage::Shortcuts => Key::StageShortcuts,
            ScanStage::Registry => Key::StageRegistry,
            ScanStage::Classes => Key::StageClasses,
            ScanStage::Services => Key::StageServices,
            ScanStage::Tasks => Key::StageTasks,
            ScanStage::Finishing => Key::StageFinishing,
        },
    )
}

/// Etiqueta de un tipo de resto (para accesibilidad y detalles).
pub fn kind_label(lang: Lang, k: LeftoverKind) -> &'static str {
    use LeftoverKind::*;
    let (es, en) = match k {
        Folder => ("Carpeta", "Folder"),
        File => ("Archivo", "File"),
        Shortcut => ("Acceso directo", "Shortcut"),
        RegistryKey => ("Clave del registro", "Registry key"),
        RegistryValue => ("Valor del registro", "Registry value"),
        UninstallEntry => ("Entrada de desinstalación", "Uninstall entry"),
        InstallerData => ("Datos del instalador", "Installer data"),
        Startup => ("Inicio automático", "Auto-start"),
        Service => ("Servicio", "Service"),
        ScheduledTask => ("Tarea programada", "Scheduled task"),
        PathEntry => ("Entrada del PATH", "PATH entry"),
        FileAssociation => ("Tipo de archivo", "File type"),
        ComObject => ("Componente COM", "COM component"),
        ShellExtension => ("Menú contextual", "Context menu"),
        Trace => ("Rastro", "Trace"),
    };
    if lang == Lang::Es { es } else { en }
}

/// Categoría (sección plegable) de un resto. El orden es el de aparición.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Files,
    Shortcuts,
    Registry,
    Startup,
    Services,
    Tasks,
    Types,
    Traces,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Files,
        Category::Shortcuts,
        Category::Registry,
        Category::Startup,
        Category::Services,
        Category::Tasks,
        Category::Types,
        Category::Traces,
    ];

    pub fn of(kind: LeftoverKind) -> Category {
        use LeftoverKind::*;
        match kind {
            Folder | File => Category::Files,
            Shortcut => Category::Shortcuts,
            RegistryKey | RegistryValue | UninstallEntry | InstallerData | PathEntry => Category::Registry,
            Startup => Category::Startup,
            Service => Category::Services,
            ScheduledTask => Category::Tasks,
            FileAssociation | ComObject | ShellExtension => Category::Types,
            Trace => Category::Traces,
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        t(
            lang,
            match self {
                Category::Files => Key::CatFiles,
                Category::Shortcuts => Key::CatShortcuts,
                Category::Registry => Key::CatRegistry,
                Category::Startup => Key::CatStartup,
                Category::Services => Key::CatServices,
                Category::Tasks => Key::CatTasks,
                Category::Types => Key::CatTypes,
                Category::Traces => Key::CatTraces,
            },
        )
    }
}

pub fn exclude_reason(lang: Lang, r: &ExcludeReason) -> String {
    match (lang, r) {
        (Lang::Es, ExcludeReason::Protected) => "Carpeta o clave del sistema: nunca se toca".into(),
        (Lang::En, ExcludeReason::Protected) => "System folder or key: never touched".into(),
        (Lang::Es, ExcludeReason::SharedWith { program }) => format!("También lo usa «{program}»"),
        (Lang::En, ExcludeReason::SharedWith { program }) => format!("Also used by “{program}”"),
        (Lang::Es, ExcludeReason::SharedDll) => "Archivo compartido por varios programas".into(),
        (Lang::En, ExcludeReason::SharedDll) => "File shared by several programs".into(),
    }
}

pub fn evidence_text(lang: Lang, e: &Evidence) -> String {
    use Evidence::*;
    let es = lang == Lang::Es;
    match e {
        UninstallEntry => if es { "Es la entrada del programa en «Agregar o quitar programas»".into() } else { "It is the program's entry in “Add or remove programs”".into() },
        IsInstallDir => if es { "Es la carpeta donde se instaló".into() } else { "It is the folder where it was installed".into() },
        InsideInstallDir { dir } => if es { format!("Está dentro de su carpeta de instalación ({dir})") } else { format!("It is inside its install folder ({dir})") },
        ReferencesInstallDir { data } => if es { format!("Apunta a su carpeta de instalación: {data}") } else { format!("It points to its install folder: {data}") },
        ShortcutTarget { target } => if es { format!("Acceso directo que apunta a {target}") } else { format!("Shortcut that points to {target}") },
        ServiceBinary { image } => if es { format!("El ejecutable del servicio está en su carpeta: {image}") } else { format!("The service executable is in its folder: {image}") },
        TaskCommand { command } => if es { format!("La tarea ejecuta un archivo suyo: {command}") } else { format!("The task runs one of its files: {command}") },
        ExactName { name } => if es { format!("El nombre coincide exactamente: «{name}»") } else { format!("The name matches exactly: “{name}”") },
        VendorAndProduct { vendor, product } => if es { format!("Fabricante y producto coinciden: {vendor}\\{product}") } else { format!("Vendor and product match: {vendor}\\{product}") },
        CreatedWithInstall { delta_secs } => if es { format!("Se creó a la vez que la instalación (a {} s)", delta_secs.abs()) } else { format!("Created together with the install ({} s apart)", delta_secs.abs()) },
        PartialName { name } => if es { format!("El nombre se parece: «{name}» (sin más pruebas)") } else { format!("The name looks similar: “{name}” (no further proof)") },
        EmptyAfterCleanup => if es { "Quedará vacía al quitar los demás restos".into() } else { "It will be empty once the other leftovers are removed".into() },
        MsiProductCode { code } => if es { format!("Registro de Windows Installer del producto {code}") } else { format!("Windows Installer record of product {code}") },
        ProgIdOfProgram { progid } => if es { format!("Tipo de archivo del programa ({progid})") } else { format!("File type of the program ({progid})") },
        ClsidOfProgram { clsid } => if es { format!("Componente COM del programa ({clsid})") } else { format!("COM component of the program ({clsid})") },
        StoreFamily { family } => if es { format!("Datos de la app de Microsoft Store ({family})") } else { format!("Microsoft Store app data ({family})") },
        UsageTrace { data } => if es { format!("Rastro de uso de Windows que nombra al programa: {data}") } else { format!("Windows usage trace that names the program: {data}") },
    }
}

pub fn item_status(lang: Lang, s: &ItemStatus) -> String {
    match s {
        ItemStatus::Done => t(lang, Key::StatusDone).to_string(),
        ItemStatus::PendingReboot => t(lang, Key::StatusPending).to_string(),
        ItemStatus::Failed(e) => format!("{}: {e}", t(lang, Key::StatusFailed)),
        ItemStatus::Restored => t(lang, Key::StatusRestored).to_string(),
        ItemStatus::RestoreFailed(e) => format!("{}: {e}", t(lang, Key::StatusRestoreFailed)),
    }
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
                assert!(!fmt_ago(lang, d).is_empty());
            }
        }
        assert_eq!(fmt_ago(Lang::En, now + Duration::days(5)), "today");
        assert!(!fmt_date(Lang::Es, NaiveDate::MIN).is_empty());
        assert!(!fmt_date(Lang::En, NaiveDate::MAX).is_empty());
        assert_eq!(fmt_date(Lang::Es, NaiveDate::from_ymd_opt(2024, 3, 9).unwrap()), "09/03/2024");
    }

    #[test]
    fn tf_is_unicode_safe() {
        let name = "Configuración 测试程序 🎮 {} {}";
        for lang in [Lang::Es, Lang::En] {
            assert!(tf(lang, Key::Scanning, &[&name]).contains("测试程序"));
            // Menos o más argumentos que huecos no debe fallar.
            let _ = tf(lang, Key::Summary, &[]);
            let _ = tf(lang, Key::Summary, &[&1, &2, &3]);
        }
    }
}
