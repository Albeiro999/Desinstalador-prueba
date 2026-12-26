//! Tipos de datos compartidos por todo el motor, la CLI y la interfaz.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Rama raíz del registro. Raíz solo trabaja con estas dos: HKCR es una vista
/// combinada de `HKLM\SOFTWARE\Classes` y `HKCU\Software\Classes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
}

impl Hive {
    pub fn short(&self) -> &'static str {
        match self {
            Hive::LocalMachine => "HKLM",
            Hive::CurrentUser => "HKCU",
        }
    }
}

/// Referencia a una clave del registro.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegKeyRef {
    pub hive: Hive,
    pub path: String,
}

impl RegKeyRef {
    pub fn new(hive: Hive, path: impl Into<String>) -> Self {
        Self { hive, path: path.into() }
    }
    pub fn display(&self) -> String {
        format!("{}\\{}", self.hive.short(), self.path)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgramSource {
    /// Programa clásico (Win32 / MSI) registrado en una clave `Uninstall`.
    #[default]
    Registry,
    /// Aplicación de Microsoft Store (MSIX / AppX).
    Store,
}

/// Tecnología con la que se creó el instalador. Determina los parámetros silenciosos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InstallerKind {
    Msi,
    Inno,
    Nsis,
    Squirrel,
    InstallShield,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreInfo {
    pub full_name: String,
    pub family_name: String,
}

/// Un programa instalado.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    /// Identificador estable: `reg:HKLM64:<clave>`, `reg:HKLM32:<clave>`, `reg:HKCU:<clave>` o `store:<PackageFullName>`.
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub display_icon: Option<String>,
    pub install_date: Option<NaiveDate>,
    /// Tamaño que declara el instalador (bytes). Suele ser inexacto.
    pub estimated_size: Option<u64>,
    /// Clave `Uninstall\...` de donde se leyó.
    pub registry_key: Option<RegKeyRef>,
    /// Código de producto MSI `{GUID}` en mayúsculas, si es un MSI.
    pub msi_product_code: Option<String>,
    pub installer: InstallerKind,
    pub source: ProgramSource,
    /// Runtime compartido (Visual C++, .NET, DirectX...): otros programas lo necesitan.
    pub is_runtime: bool,
    /// El desinstalador ya no existe: solo se puede quitar con «eliminación forzada».
    pub is_broken: bool,
    pub store: Option<StoreInfo>,
    /// Página del programa o del editor (`URLInfoAbout`, `HelpLink`), solo `http(s)`.
    #[serde(default)]
    pub website: Option<String>,
}

impl Program {
    pub fn is_store(&self) -> bool {
        self.source == ProgramSource::Store
    }

    /// El nombre con el que se buscan sus cosas. Una pieza de la Store puede llamarse como un
    /// programa («Microsoft Edge») sin serlo: vale el nombre técnico, que no lo lleva nadie más.
    pub fn search_name(&self) -> &str {
        match &self.store {
            Some(s) if self.is_runtime => s.full_name.split('_').next().unwrap_or(&self.name),
            _ => &self.name,
        }
    }
}

/// Datos que se calculan en segundo plano para cada programa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProgramStats {
    /// Tamaño real en disco de la carpeta de instalación.
    pub size_bytes: Option<u64>,
    /// Última vez que se usó (aproximado: UserAssist, BAM o procesos activos).
    pub last_used: Option<DateTime<Utc>>,
    /// Procesos del programa abiertos ahora mismo.
    pub running_processes: u32,
    /// RAM que usan ahora mismo esos procesos (bytes).
    pub ram_bytes: u64,
    /// Arranca solo con Windows (entrada Run, servicio automático o tarea al iniciar sesión).
    pub autostart: bool,
}

/// Qué tan seguros estamos de que un resto pertenece al programa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Categoría de un resto, para agrupar y mostrar iconos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LeftoverKind {
    Folder,
    File,
    Shortcut,
    RegistryKey,
    RegistryValue,
    UninstallEntry,
    InstallerData,
    Startup,
    Service,
    ScheduledTask,
    PathEntry,
    FirewallRule,
    FileAssociation,
    ComObject,
    ShellExtension,
    Trace,
}

/// Qué hay que quitar exactamente.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    /// Archivo o carpeta completa.
    Path { path: String, is_dir: bool },
    /// Carpeta que solo se borra si queda vacía (ignorando `desktop.ini` y `Thumbs.db`).
    DirIfEmpty { path: String },
    /// Clave del registro con todo su contenido.
    RegKey { hive: Hive, path: String },
    /// Clave que solo se borra si queda vacía (sin valores ni subclaves).
    KeyIfEmpty { hive: Hive, path: String },
    /// Un valor concreto. `name` vacío = valor predeterminado.
    RegValue { hive: Hive, path: String, name: String },
    /// Una entrada dentro de una lista separada por `;` (por ejemplo la variable PATH).
    PathEntry { hive: Hive, path: String, name: String, entry: String },
    /// Servicio de Windows (se detiene y se elimina).
    Service { name: String },
    /// Tarea programada, con su ruta completa: `\Carpeta\Nombre`.
    Task { name: String },
}

impl Target {
    /// Rama del registro donde está, si es del registro.
    pub fn hive(&self) -> Option<Hive> {
        match self {
            Target::RegKey { hive, .. } | Target::KeyIfEmpty { hive, .. } | Target::RegValue { hive, .. } | Target::PathEntry { hive, .. } => Some(*hive),
            _ => None,
        }
    }

    /// Texto legible de la ubicación.
    pub fn location(&self) -> String {
        match self {
            Target::Path { path, .. } | Target::DirIfEmpty { path } => path.clone(),
            Target::RegKey { hive, path } | Target::KeyIfEmpty { hive, path } => {
                format!("{}\\{}", hive.short(), path)
            }
            Target::RegValue { hive, path, name } => {
                let n = if name.is_empty() { "(Predeterminado)" } else { name };
                format!("{}\\{} → {}", hive.short(), path, n)
            }
            Target::PathEntry { hive, path, name, entry } => {
                format!("{}\\{} → {} → {}", hive.short(), path, name, entry)
            }
            Target::Service { name } => format!("Servicio: {name}"),
            Target::Task { name } => format!("Tarea programada: {name}"),
        }
    }
}

/// Prueba de por qué un resto pertenece al programa. La interfaz la traduce.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Evidence {
    /// Es la entrada del programa en «Agregar o quitar programas».
    UninstallEntry,
    /// Es la carpeta donde se instaló.
    IsInstallDir,
    /// Está dentro de la carpeta de instalación.
    InsideInstallDir { dir: String },
    /// Un valor del registro o un comando apunta a la carpeta de instalación.
    ReferencesInstallDir { data: String },
    /// Acceso directo que apunta al programa.
    ShortcutTarget { target: String },
    /// El ejecutable del servicio está en la carpeta del programa.
    ServiceBinary { image: String },
    /// La tarea ejecuta un archivo del programa.
    TaskCommand { command: String },
    /// El nombre coincide exactamente con el del programa.
    ExactName { name: String },
    /// Carpeta/clave del fabricante + nombre del producto (`Mozilla\Firefox`).
    VendorAndProduct { vendor: String, product: String },
    /// Se creó a la vez que la carpeta del programa (diferencia en segundos).
    CreatedWithInstall { delta_secs: i64 },
    /// El nombre se parece al del programa, sin más pruebas.
    PartialName { name: String },
    /// Quedará vacía al quitar el resto.
    EmptyAfterCleanup,
    /// Registro de Windows Installer del producto.
    MsiProductCode { code: String },
    /// Pertenece a un tipo de archivo (ProgID) del programa.
    ProgIdOfProgram { progid: String },
    /// Pertenece a un componente COM (CLSID) del programa.
    ClsidOfProgram { clsid: String },
    /// Datos de la aplicación de Microsoft Store.
    StoreFamily { family: String },
    /// Regla del cortafuegos de Windows para un archivo del programa.
    FirewallRule { rule: String, app: String },
    /// Rastro de uso de Windows (MuiCache, compatibilidad...) que nombra al programa.
    UsageTrace { data: String },
    /// Solo lleva el nombre de uno de sus ejecutables.
    ExeName { exe: String },
    /// Apunta a un archivo o carpeta que ya no existe.
    MissingTarget { path: String },
    /// Windows recuerda un programa que se ejecutó desde aquí y que ya no está.
    GhostProgram { name: String, exe: String },
    /// Nada ha cambiado dentro desde hace estos días.
    Untouched { days: i64 },
    /// Se vuelve a hacer solo, y está junto a cosas del usuario que se quedan.
    Cache,
    /// Se llama como la carpeta en la que se instaló (`LGHUB`, de «Logitech G HUB»).
    SameAsFolder { dir: String },
    /// Se sabe de antemano que guarda lo suyo ahí. `shared`: y puede que otros también.
    KnownPlace { shared: bool },
    /// Su desinstalador lo borró sin preguntar y Raíz lo ha devuelto a su sitio.
    PutBack,
}

/// Qué hay del usuario dentro de un resto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Personal {
    /// Escenas, perfiles, listas, pinceles, plantillas.
    Creations,
    /// Servidores y conexiones apuntados a mano, con o sin contraseña.
    Servers,
    /// Está en Documentos, Imágenes, Escritorio...
    Documents,
    SavedGames,
    /// Marcadores, historial y contraseñas de un navegador.
    BrowserProfile,
    Mail,
    /// Mensajes que solo existen en este equipo.
    Messages,
    /// Bóveda de contraseñas.
    Passwords,
    /// Cartera de criptomonedas.
    Wallet,
}

/// Un resto encontrado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leftover {
    pub id: u32,
    pub kind: LeftoverKind,
    pub target: Target,
    pub confidence: Confidence,
    pub evidence: Vec<Evidence>,
    /// Bytes que ocupa (0 para registro).
    pub size: u64,
    /// Contiene ajustes o datos del programa para este usuario (AppData).
    pub user_data: bool,
    /// Tiene cosas del usuario que no se pueden volver a instalar (partidas, contraseñas,
    /// documentos). Nunca se marca solo y la cuarentena no lo vacía por su cuenta.
    #[serde(default)]
    pub personal: Option<Personal>,
    /// Marcado para quitar. Por defecto solo los de confianza alta que no son personales.
    pub selected: bool,
    /// Programa que lo dejó, cuando se buscan sobras de programas que ya no están.
    #[serde(default)]
    pub owner: Option<String>,
}

impl Leftover {
    pub fn location(&self) -> String {
        self.target.location()
    }
}

/// Algo que se encontró pero NO se va a tocar, y por qué. Se muestra por transparencia.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    pub location: String,
    pub reason: ExcludeReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExcludeReason {
    /// Carpeta o clave de Windows o del sistema: nunca se toca.
    Protected,
    /// Otro programa instalado la usa.
    SharedWith { program: String },
    /// Archivo compartido registrado en SharedDLLs por varios programas.
    SharedDll,
    /// Es de todo el equipo, y otra cuenta puede tener la misma app de la Store.
    OtherAccount,
}

/// Cómo se busca: tras el desinstalador oficial, o sin él (programa roto o forzado).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanMode {
    AfterUninstall,
    Forced,
}

/// Fases de la búsqueda, para la barra de progreso.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanStage {
    Files,
    Shortcuts,
    Registry,
    Classes,
    Services,
    Tasks,
    Finishing,
}

/// Avisos de la búsqueda mientras trabaja.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanEvent<'a> {
    Stage(ScanStage),
    /// Acaba de aparecer algo. Es provisional: las reglas de seguridad pueden descartarlo.
    Found { kind: LeftoverKind, location: &'a str },
}

/// Resultado de la búsqueda de restos.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanReport {
    pub program_id: String,
    pub program_name: String,
    pub items: Vec<Leftover>,
    pub excluded: Vec<Excluded>,
    /// Tras el desinstalador, el programa sigue ahí (se canceló o falló).
    pub still_installed: bool,
    pub duration_ms: u64,
    /// Bytes que ya liberó el desinstalador oficial.
    #[serde(default)]
    pub uninstaller_bytes: u64,
    /// Bytes de una app de la Store que siguen en el disco: Windows aún los guarda.
    #[serde(default)]
    pub left_bytes: u64,
    /// La usa otra cuenta del equipo. Solo se mira si se ha quedado algo.
    #[serde(default)]
    pub shared: bool,
}

/// Qué se queda de una app de la Store que ya se ha quitado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    Nothing,
    /// Sus archivos: Windows todavía los guarda.
    Files,
    /// Sus archivos: la usa otra cuenta.
    OtherAccount,
    /// Solo cosas de todo el equipo, que puede usar otra cuenta.
    Common,
}

impl ScanReport {
    /// Lo del usuario que borró su desinstalador y Raíz ha devuelto a su sitio.
    pub fn put_back(&self) -> impl Iterator<Item = &Leftover> {
        self.items.iter().filter(|i| i.evidence.first() == Some(&Evidence::PutBack))
    }

    pub fn stays(&self) -> Stays {
        match (self.left_bytes, self.shared) {
            (1.., true) => Stays::OtherAccount,
            (1.., false) => Stays::Files,
            _ if self.excluded.iter().any(|x| x.reason == ExcludeReason::OtherAccount) => Stays::Common,
            _ => Stays::Nothing,
        }
    }
    pub fn selected_bytes(&self) -> u64 {
        self.items.iter().filter(|i| i.selected).map(|i| i.size).sum()
    }
    pub fn selected_count(&self) -> usize {
        self.items.iter().filter(|i| i.selected).count()
    }
}

/// Lo que se sabe del programa ANTES de desinstalarlo (después la carpeta ya no existe).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Anchors {
    /// Carpetas del programa (instalación, desinstalador...).
    pub dirs: Vec<String>,
    /// Formas cortas 8.3 de esas carpetas: (forma larga, forma corta).
    #[serde(default)]
    pub aliases: Vec<(String, String)>,
    /// Fecha de creación de la carpeta de instalación principal.
    pub dir_created: Option<DateTime<Utc>>,
    /// Carpeta de la que se tomó `dir_created`. Solo vale si esa carpeta es válida.
    #[serde(default)]
    pub dir_created_for: Option<String>,
    pub msi_product_code: Option<String>,
    pub uninstall_key: Option<RegKeyRef>,
    pub store_family: Option<String>,
    /// Bytes que ocupaba antes de empezar.
    #[serde(default)]
    pub size_before: u64,
    /// Dónde se midió: al acabar se mira lo que queda en esas mismas carpetas.
    #[serde(default)]
    pub measured: Vec<String>,
    /// Si no se sabe dónde está: el sitio libre que había en el disco y lo que declara ocupar.
    #[serde(default)]
    pub unseen: Option<(u64, u64)>,
    /// Otros programas instalados dentro de sus carpetas (los juegos de Steam): (carpeta, nombre).
    /// Su desinstalador puede llevárselos por delante.
    #[serde(default)]
    pub guests: Vec<(String, String)>,
    /// Carpeta con cosas del usuario que se irían con él, sin vuelta atrás, y qué son.
    #[serde(default)]
    pub yours: Option<(String, Personal)>,
    /// Lo que arrancaba con Windows: rama, clave donde se guarda si está activado, y nombre.
    /// Los desinstaladores quitan la orden y se dejan esto.
    #[serde(default)]
    pub startup: Vec<(Hive, String, String)>,
    /// Ejecutables que había en `dirs`: algunos rastros solo llevan su nombre.
    #[serde(default)]
    pub exes: Vec<String>,
}

/// Un proceso en ejecución.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub exe: Option<String>,
    /// Memoria en uso (working set), bytes.
    pub memory: u64,
}

/// Aplicación de Microsoft Store tal como la devuelve el sistema.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreApp {
    pub name: String,
    /// Como sale en el menú Inicio.
    pub display_name: Option<String>,
    /// Pone varias cosas en el menú Inicio (Word, Excel…): `display_name` es solo la primera.
    pub opens_several: bool,
    /// Con qué la abre el menú Inicio (`familia!App`).
    pub app_id: Option<String>,
    /// ¿Sale en el menú Inicio? `None`: no se pudo mirar.
    pub in_start: Option<bool>,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub full_name: String,
    pub family_name: String,
    pub install_location: Option<String>,
    pub is_framework: bool,
    pub non_removable: bool,
    /// `Store`, `Developer`, `System`, `Enterprise`, `None`.
    pub signature_kind: String,
}

/// Imagen RGBA de un icono.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Comando de desinstalación ya resuelto.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallCommand {
    /// Ruta del ejecutable.
    pub exe: String,
    /// Línea de comandos completa (incluye el ejecutable entre comillas).
    pub command_line: String,
    /// Se añadieron parámetros silenciosos.
    pub silent: bool,
    /// Desinstalación mediante un lanzador (`steam://uninstall/730`): no hay desinstalador
    /// propio, se le pide al lanzador y el usuario confirma en su ventana.
    #[serde(default)]
    pub url: Option<String>,
    /// Nombre del lanzador para avisar al usuario («Steam»).
    #[serde(default)]
    pub launcher: Option<String>,
}

/// Resultado de ejecutar el desinstalador oficial.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UninstallOutcome {
    /// El desinstalador pide permisos de administrador y está en una carpeta donde escribe
    /// cualquier programa: quien usa Raíz decide si se fía.
    NeedsAdmin { exe: String },
    Finished { exit_code: Option<i32> },
    Cancelled,
    /// No hay desinstalador: se pasa directamente a la limpieza forzada.
    NoUninstaller,
}

/// Lo que dice de sí mismo un ejecutable (recurso de versión).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    /// «Spotify», «Realtek HD Audio Universal Service».
    pub description: Option<String>,
    pub company: Option<String>,
    pub product: Option<String>,
}

/// Espacio de una unidad, en bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub free: u64,
}

/// Contenido de la papelera de reciclaje.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecycleBin {
    pub items: u64,
    pub bytes: u64,
}
