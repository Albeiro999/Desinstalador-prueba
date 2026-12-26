//! Abstracción del sistema operativo. El motor solo habla con Windows a través de
//! estos traits: en Windows se usan las implementaciones reales (`sys::windows`) y
//! en pruebas o en modo demo, las de memoria (`mem`, `demo`).

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::model::{DiskSpace, FileInfo, Hive, IconImage, ProcessInfo, RecycleBin, StoreApp};
use crate::winpath;

// ---------------------------------------------------------------- Registro

pub const REG_NONE: u32 = 0;
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_QWORD: u32 = 11;

/// Valor del registro guardado en bruto (tipo + bytes) para poder restaurarlo sin pérdidas.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegValue {
    /// Nombre del valor. Vacío = valor predeterminado.
    pub name: String,
    /// Tipo `REG_*`.
    pub kind: u32,
    #[serde(with = "hex_bytes")]
    pub data: Vec<u8>,
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect()
}

fn decode_utf16(data: &[u8]) -> String {
    let units: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

impl RegValue {
    pub fn sz(name: &str, value: &str) -> Self {
        Self { name: name.into(), kind: REG_SZ, data: utf16_bytes(value) }
    }
    pub fn expand_sz(name: &str, value: &str) -> Self {
        Self { name: name.into(), kind: REG_EXPAND_SZ, data: utf16_bytes(value) }
    }
    pub fn dword(name: &str, value: u32) -> Self {
        Self { name: name.into(), kind: REG_DWORD, data: value.to_le_bytes().to_vec() }
    }
    pub fn qword(name: &str, value: u64) -> Self {
        Self { name: name.into(), kind: REG_QWORD, data: value.to_le_bytes().to_vec() }
    }
    pub fn binary(name: &str, value: &[u8]) -> Self {
        Self { name: name.into(), kind: REG_BINARY, data: value.to_vec() }
    }
    pub fn multi_sz(name: &str, values: &[&str]) -> Self {
        let mut data = Vec::new();
        for v in values {
            for u in v.encode_utf16() {
                data.extend_from_slice(&u.to_le_bytes());
            }
            data.extend_from_slice(&[0, 0]);
        }
        data.extend_from_slice(&[0, 0]);
        Self { name: name.into(), kind: REG_MULTI_SZ, data }
    }

    /// Texto del valor: cadenas tal cual, números en decimal, multicadena unida con `\n`.
    pub fn as_string(&self) -> Option<String> {
        match self.kind {
            REG_SZ | REG_EXPAND_SZ => Some(decode_utf16(&self.data)),
            REG_MULTI_SZ => Some(self.as_multi().join("\n")),
            REG_DWORD => self.as_u32().map(|v| v.to_string()),
            REG_QWORD => self.as_u64().map(|v| v.to_string()),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self.kind {
            REG_DWORD if self.data.len() >= 4 => {
                Some(u32::from_le_bytes([self.data[0], self.data[1], self.data[2], self.data[3]]))
            }
            REG_SZ | REG_EXPAND_SZ => decode_utf16(&self.data).trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self.kind {
            REG_QWORD if self.data.len() >= 8 => {
                let mut b = [0u8; 8];
                b.copy_from_slice(&self.data[..8]);
                Some(u64::from_le_bytes(b))
            }
            _ => self.as_u32().map(u64::from),
        }
    }

    pub fn as_multi(&self) -> Vec<String> {
        if self.kind != REG_MULTI_SZ {
            return self.as_string().into_iter().collect();
        }
        let units: Vec<u16> =
            self.data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        units
            .split(|&u| u == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        s.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() % 2 != 0 {
            return Err(serde::de::Error::custom("hex de longitud impar"));
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(serde::de::Error::custom))
            .collect()
    }
}

/// Acceso al registro. Las rutas no llevan la rama: `SOFTWARE\Foo`.
/// Siempre se usa la vista de 64 bits; la de 32 bits se lee con rutas `WOW6432Node` explícitas.
pub trait Registry: Send + Sync {
    /// Nombres de las subclaves directas. Vacío si la clave no existe.
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String>;
    /// Valores de la clave. Vacío si no existe.
    fn values(&self, hive: Hive, path: &str) -> Vec<RegValue>;
    fn key_exists(&self, hive: Hive, path: &str) -> bool;
    /// Crea la clave (y sus padres).
    fn create_key(&self, hive: Hive, path: &str) -> io::Result<()>;
    /// Escribe un valor (crea la clave si falta).
    fn set_value(&self, hive: Hive, path: &str, value: &RegValue) -> io::Result<()>;
    fn delete_value(&self, hive: Hive, path: &str, name: &str) -> io::Result<()>;
    /// Borra la clave y todo lo que contiene.
    fn delete_key_tree(&self, hive: Hive, path: &str) -> io::Result<()>;

    /// Como [`Registry::subkeys`], pero avisa si no se pudo leer todo (para copias de
    /// seguridad: una copia incompleta no vale).
    fn try_subkeys(&self, hive: Hive, path: &str) -> io::Result<Vec<String>> {
        Ok(self.subkeys(hive, path))
    }

    /// Como [`Registry::values`], pero avisa si no se pudo leer todo.
    fn try_values(&self, hive: Hive, path: &str) -> io::Result<Vec<RegValue>> {
        Ok(self.values(hive, path))
    }

    /// Un valor por nombre (sin distinguir mayúsculas). `""` = predeterminado.
    fn value(&self, hive: Hive, path: &str, name: &str) -> Option<RegValue> {
        self.values(hive, path).into_iter().find(|v| v.name.eq_ignore_ascii_case(name))
    }
    /// Texto de un valor.
    fn string(&self, hive: Hive, path: &str, name: &str) -> Option<String> {
        self.value(hive, path, name).and_then(|v| v.as_string())
    }
}

// ---------------------------------------------------------------- Archivos

/// Entrada de un directorio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    /// Ruta completa con sus mayúsculas originales.
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    /// Punto de reanálisis (enlace simbólico o unión). Nunca se recorre por dentro.
    pub is_link: bool,
    pub size: u64,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
}

/// Acceso al sistema de archivos con rutas de Windows en forma de texto.
pub trait FileSystem: Send + Sync {
    fn stat(&self, path: &str) -> Option<FsEntry>;
    /// Contenido directo de una carpeta. Vacío si no existe o no se puede leer.
    fn list_dir(&self, path: &str) -> Vec<FsEntry>;
    /// Como [`FileSystem::list_dir`], pero avisa si no se pudo leer todo (para copias de
    /// seguridad: una copia incompleta no vale).
    fn try_list_dir(&self, path: &str) -> io::Result<Vec<FsEntry>> {
        Ok(self.list_dir(path))
    }
    /// Lee como mucho `max_bytes` del principio del archivo.
    fn read_file(&self, path: &str, max_bytes: usize) -> Option<Vec<u8>>;
    fn create_dir_all(&self, path: &str) -> io::Result<()>;
    /// Crea una carpeta nueva. Falla si ya existe (así dos copias de Raíz nunca comparten una).
    fn create_dir(&self, path: &str) -> io::Result<()>;
    fn write_file(&self, path: &str, data: &[u8]) -> io::Result<()>;
    /// Mueve un archivo o carpeta dentro de la misma unidad. La carpeta de destino debe existir.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    /// Al volver, la copia ya está en el disco: si se va la luz justo después, sigue ahí.
    fn copy_file(&self, from: &str, to: &str) -> io::Result<()>;
    /// Le da al archivo un segundo nombre en otra carpeta de su unidad: no se copia ni ocupa más.
    /// Borrar uno de los dos nombres no toca el otro.
    fn link_file(&self, _from: &str, _to: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn remove_file(&self, path: &str) -> io::Result<()>;
    /// Borra una carpeta vacía.
    fn remove_dir(&self, path: &str) -> io::Result<()>;
    /// Borra una carpeta con todo su contenido, sin seguir enlaces.
    fn remove_dir_all(&self, path: &str) -> io::Result<()>;
    /// Programa el borrado para el próximo reinicio (archivos bloqueados).
    fn delete_on_reboot(&self, path: &str) -> io::Result<()>;

    /// Ruta larga de una ruta con nombres cortos (`PROGRA~1` → `Program Files`). Solo para
    /// rutas que existen; `None` si no se puede saber.
    fn long_path(&self, _path: &str) -> Option<String> {
        None
    }

    /// Carpeta a la que lleva un enlace.
    fn real_path(&self, _path: &str) -> Option<String> {
        None
    }

    fn exists(&self, path: &str) -> bool {
        self.stat(path).is_some()
    }

    /// `true` solo si el sistema responde que la ruta NO existe. Un permiso denegado, una
    /// unidad desconectada, un error de red o un enlace a algo que no está dan `false`: no se
    /// sabe.
    fn missing(&self, path: &str) -> bool {
        !self.exists(path)
    }

    /// Escribe el archivo entero o nada: si se va la luz queda el de antes o el nuevo, nunca
    /// uno a medias.
    fn write_atomic(&self, path: &str, data: &[u8]) -> io::Result<()> {
        self.write_file(path, data)
    }

    /// Crea (o recupera) una carpeta en la que solo pueden leer y escribir los administradores.
    /// Si ya existía y la puso otro, la aparta y crea una nueva.
    fn create_private_dir(&self, path: &str) -> io::Result<()> {
        self.create_dir_all(path)
    }

    /// ¿La puso un administrador o Windows? Lo que haya dejado un usuario sin permisos en la
    /// carpeta de Raíz no se cree.
    fn is_trusted(&self, _path: &str) -> bool {
        true
    }

    /// Abre un archivo solo para Raíz mientras viva lo que devuelve. Falla si otra copia de
    /// Raíz lo tiene abierto.
    fn lock(&self, _path: &str) -> io::Result<Box<dyn Send>> {
        Ok(Box::new(()))
    }

    /// Lo más reciente que le ha pasado al elemento o a algo de dentro: creado, modificado o
    /// movido. Copiar o descomprimir conserva la fecha de modificación, así que esa sola no
    /// dice si algo es viejo. `None` si algo no se pudo leer: no se sabe.
    fn last_touched(&self, path: &str) -> Option<SystemTime> {
        let root = self.stat(path)?;
        let mut newest = root.created.max(root.modified);
        let mut stack = if root.is_dir && !root.is_link { vec![(root.path, 0usize)] } else { Vec::new() };
        while let Some((dir, depth)) = stack.pop() {
            if depth > 64 {
                return None;
            }
            for e in self.list_dir(&dir) {
                newest = newest.max(e.created).max(e.modified);
                if e.is_dir && !e.is_link {
                    stack.push((e.path, depth + 1));
                }
            }
        }
        newest
    }

    /// Tamaño total de una carpeta (o de un archivo). No sigue enlaces.
    fn dir_size(&self, path: &str) -> u64 {
        let Some(root) = self.stat(path) else { return 0 };
        if !root.is_dir {
            return root.size;
        }
        let mut total = 0u64;
        let mut stack = vec![(root.path, 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 64 {
                continue;
            }
            for e in self.list_dir(&dir) {
                if e.is_link {
                    continue;
                }
                if e.is_dir {
                    stack.push((e.path, depth + 1));
                } else {
                    total += e.size;
                }
            }
        }
        total
    }
}

// ---------------------------------------------------------------- Sistema

/// Por qué no hay puntos de restauración, cuando basta con encender la protección del sistema.
pub const PROTECTION_OFF: &str = "la protección del sistema está apagada en Windows";
/// Windows hace uno al día como mucho, y no dice que se salta los demás.
pub const POINT_RECENT: &str = "Windows ya tiene uno de hace menos de un día";
pub const POINT_LOST: &str = "Windows no lo ha guardado";

/// ¿Está el punto que se acaba de pedir? `list`: nombre y minutos que tiene cada uno.
#[cfg(any(windows, test))]
pub(crate) fn point_made(list: &[(String, i64)], description: &str) -> io::Result<()> {
    // Windows corta los nombres muy largos.
    if list.iter().any(|(name, age)| !name.is_empty() && description.starts_with(name.as_str()) && *age < 60) {
        return Ok(());
    }
    Err(if list.iter().any(|(_, age)| *age < 24 * 60) { io::Error::new(io::ErrorKind::AlreadyExists, POINT_RECENT) } else { io::Error::other(POINT_LOST) })
}

/// Operaciones del sistema que no son ni registro ni archivos.
pub trait System: Send + Sync {
    fn processes(&self) -> Vec<ProcessInfo>;
    fn kill_process(&self, pid: u32) -> io::Result<()>;
    /// Ejecuta un desinstalador y espera a que termine (reglas en [`crate::wait`]): a él y a
    /// los procesos que lance que sean parte de la desinstalación, o a que el programa ya no
    /// deje rastro. Devuelve el código de salida del proceso principal (`None` si sigue
    /// abierto). Si `ctx.cancel` se activa, deja de esperar (no mata nada) y devuelve
    /// `Err(ErrorKind::Interrupted)`.
    fn run_and_wait(&self, exe: &str, command_line: &str, ctx: &crate::wait::WaitCtx) -> io::Result<Option<i32>>;
    /// Abre una dirección (`steam://uninstall/730`) con su programa, como el usuario normal
    /// aunque Raíz tenga permisos de administrador. No espera.
    fn open_url(&self, url: &str) -> io::Result<()>;
    /// Detiene y elimina un servicio.
    fn stop_and_delete_service(&self, name: &str) -> io::Result<()>;
    /// Elimina una tarea programada (`\Carpeta\Nombre`).
    fn delete_task(&self, name: &str) -> io::Result<()>;
    /// Crea una tarea a partir de un XML guardado en disco.
    fn create_task_from_xml(&self, name: &str, xml_path: &str) -> io::Result<()>;
    /// Crea un punto de restauración del sistema.
    fn create_restore_point(&self, description: &str) -> io::Result<()>;
    /// Por qué en este equipo no hay puntos de restauración, si no los hay. Se sabe sin pedir ninguno.
    fn no_restore_points(&self) -> Option<&'static str> {
        None
    }
    /// Abre la ventana de Windows donde se enciende la protección del sistema.
    fn open_protection(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Aplicaciones de Microsoft Store del usuario actual.
    fn store_apps(&self) -> Vec<StoreApp>;
    /// Quita la app de la cuenta de quien mira la pantalla. Con `last`, nadie más la usa: se va
    /// también la copia que Windows guarda en el disco para otras cuentas.
    fn remove_store_app(&self, full_name: &str, last: bool) -> io::Result<()>;
    /// Forma corta 8.3 de una ruta que existe (`C:\PROGRA~1\Foo`).
    fn short_path(&self, path: &str) -> Option<String>;
    /// Icono de un ejecutable, `.ico` o `archivo.dll,índice`.
    fn file_icon(&self, path: &str, size: u32) -> Option<IconImage>;
    /// Espera a que el usuario haga clic en una ventana y devuelve su proceso.
    fn pick_window_process(&self, timeout: Duration, cancel: &AtomicBool) -> Option<ProcessInfo>;
    /// Avisa al Explorador y a los programas de cambios (iconos, asociaciones, PATH).
    fn notify_changes(&self);
    fn is_elevated(&self) -> bool;
    /// Idioma de la interfaz del usuario (`es-ES`, `en-US`...).
    fn user_language(&self) -> String;

    /// Descripción, empresa y producto de un `.exe` o `.dll`.
    fn file_info(&self, _path: &str) -> Option<FileInfo> {
        None
    }
    /// Espacio de la unidad donde está `path`.
    fn disk_space(&self, _path: &str) -> Option<DiskSpace> {
        None
    }
    /// Activa o desactiva una tarea programada sin borrarla.
    fn set_task_enabled(&self, _name: &str, _enabled: bool) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Abre una página (`https://...`) en el navegador del usuario, sin permisos de administrador.
    fn open_web(&self, _url: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Enseña un archivo o carpeta en el Explorador.
    fn show_in_explorer(&self, _path: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Petición GET por HTTPS. Lee como mucho `max_bytes` y no manda nada del usuario.
    fn https_get(&self, _host: &str, _path: &str, _max_bytes: usize) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn recycle_bin(&self) -> Option<RecycleBin> {
        None
    }
    fn empty_recycle_bin(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Trae al frente la ventana del desinstalador que Raíz está esperando. `false` si no hay.
    fn show_uninstaller_window(&self) -> bool {
        false
    }
    /// SID de las cuentas que tienen la app, sea cual sea la versión. Salen también las cuentas que
    /// ya se borraron del equipo.
    fn store_app_users(&self, _full_name: &str) -> io::Result<Vec<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Apps de la Store de todos los usuarios del equipo. Error si no se pudieron leer.
    fn all_store_apps(&self) -> io::Result<Vec<StoreApp>> {
        Ok(self.store_apps())
    }
    /// Lo que pone en los textos de una app de la Store (`ms-resource:Nombre`), en el idioma de Windows.
    fn package_text(&self, _full_name: &str, _resource: &str) -> Option<String> {
        None
    }
    /// Unidad (`C:`) de un volumen (`\Device\HarddiskVolume3`). `None` si no se sabe.
    fn device_drive(&self, _device: &str) -> Option<String> {
        None
    }
    /// Número de serie del disco de una unidad (`D:`).
    fn volume_serial(&self, _drive: &str) -> Option<u32> {
        None
    }
    /// ¿Algún programa tiene abierto alguno de estos archivos? `None` si no se pudo mirar.
    fn files_in_use(&self, _files: &[String]) -> Option<bool> {
        Some(false)
    }
    /// Texto guardado con la página de códigos de este Windows (accesos directos antiguos).
    /// `None` si no se puede leer con seguridad.
    fn decode_ansi(&self, bytes: &[u8]) -> Option<String> {
        bytes.is_ascii().then(|| bytes.iter().map(|&b| b as char).collect())
    }
    /// A dónde lleva hoy un acceso directo, preguntándoselo a Windows: sabe seguir a un archivo
    /// que se movió dentro del disco. `None` si tampoco lo encuentra.
    fn resolve_shortcut(&self, _path: &str) -> Option<String> {
        None
    }
    /// Nombre de este equipo, como lo guardan los accesos directos.
    fn computer_name(&self) -> Option<String> {
        None
    }
    /// Identificador (SID) del usuario del escritorio: el dueño de lo que Raíz enseña.
    fn user_sid(&self) -> Option<String> {
        None
    }
}

// ---------------------------------------------------------------- Carpetas conocidas

/// Carpetas del sistema y del usuario. Todas con sus mayúsculas originales y sin barra final.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDirs {
    pub system_drive: String,
    pub windows: String,
    pub system32: String,
    pub program_files: String,
    pub program_files_x86: String,
    pub common_files: String,
    pub common_files_x86: String,
    pub program_data: String,
    pub users: String,
    pub public: String,
    pub user_profile: String,
    pub app_data: String,
    pub local_app_data: String,
    pub local_low: String,
    pub temp: String,
    pub documents: String,
    pub downloads: String,
    pub desktop: String,
    pub public_desktop: String,
    pub pictures: String,
    pub music: String,
    pub videos: String,
    /// `...\Start Menu\Programs` del usuario.
    pub start_menu: String,
    /// `ProgramData\Microsoft\Windows\Start Menu\Programs`.
    pub common_start_menu: String,
    /// Carpeta de la cuarentena de Raíz (`ProgramData\Raiz\quarantine`).
    pub quarantine: String,
    /// Ajustes de Raíz (`AppData\Roaming\Raiz`).
    pub settings: String,
}

impl KnownDirs {
    /// Estructura típica de Windows con el usuario dado. Útil en pruebas y en la demo.
    pub fn standard(user: &str) -> Self {
        let profile = format!(r"C:\Users\{user}");
        Self {
            system_drive: r"C:\".into(),
            windows: r"C:\Windows".into(),
            system32: r"C:\Windows\System32".into(),
            program_files: r"C:\Program Files".into(),
            program_files_x86: r"C:\Program Files (x86)".into(),
            common_files: r"C:\Program Files\Common Files".into(),
            common_files_x86: r"C:\Program Files (x86)\Common Files".into(),
            program_data: r"C:\ProgramData".into(),
            users: r"C:\Users".into(),
            public: r"C:\Users\Public".into(),
            app_data: format!(r"{profile}\AppData\Roaming"),
            local_app_data: format!(r"{profile}\AppData\Local"),
            local_low: format!(r"{profile}\AppData\LocalLow"),
            temp: format!(r"{profile}\AppData\Local\Temp"),
            documents: format!(r"{profile}\Documents"),
            downloads: format!(r"{profile}\Downloads"),
            desktop: format!(r"{profile}\Desktop"),
            public_desktop: r"C:\Users\Public\Desktop".into(),
            pictures: format!(r"{profile}\Pictures"),
            music: format!(r"{profile}\Music"),
            videos: format!(r"{profile}\Videos"),
            start_menu: format!(r"{profile}\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"),
            common_start_menu: r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs".into(),
            quarantine: r"C:\ProgramData\Raiz\quarantine".into(),
            settings: format!(r"{profile}\AppData\Roaming\Raiz"),
            user_profile: profile,
        }
    }

    /// Variables de entorno equivalentes (claves en minúsculas), para expandir `%VAR%`.
    pub fn env_map(&self) -> HashMap<String, String> {
        let mut m = HashMap::new();
        let mut put = |k: &str, v: &str| {
            if !v.is_empty() {
                m.insert(k.to_string(), v.to_string());
            }
        };
        put("systemdrive", self.system_drive.trim_end_matches('\\'));
        put("systemroot", &self.windows);
        put("windir", &self.windows);
        put("programfiles", &self.program_files);
        put("programw6432", &self.program_files);
        put("programfiles(x86)", &self.program_files_x86);
        put("commonprogramfiles", &self.common_files);
        put("commonprogramw6432", &self.common_files);
        put("commonprogramfiles(x86)", &self.common_files_x86);
        put("programdata", &self.program_data);
        put("allusersprofile", &self.program_data);
        put("public", &self.public);
        put("userprofile", &self.user_profile);
        put("appdata", &self.app_data);
        put("localappdata", &self.local_app_data);
        put("temp", &self.temp);
        put("tmp", &self.temp);
        m
    }
}

// ---------------------------------------------------------------- Plataforma

/// Todo lo que el motor necesita del sistema, listo para compartir entre hilos.
#[derive(Clone)]
pub struct Platform {
    pub reg: Arc<dyn Registry>,
    pub fs: Arc<dyn FileSystem>,
    pub sys: Arc<dyn System>,
    pub dirs: KnownDirs,
    /// Variables de entorno (claves en minúsculas).
    pub env: Arc<HashMap<String, String>>,
    /// Datos de demostración: nada de lo que se haga toca el equipo real.
    pub demo: bool,
}

impl Platform {
    /// Expande `%VAR%` (sin distinguir mayúsculas). Las variables desconocidas se dejan tal cual.
    pub fn expand(&self, s: &str) -> String {
        expand_env(s, &self.env)
    }

    /// Expande y limpia una ruta.
    pub fn expand_path(&self, s: &str) -> String {
        winpath::clean(&self.expand(s))
    }
}

/// Expande `%VAR%` usando un mapa con claves en minúsculas.
pub fn expand_env(s: &str, env: &HashMap<String, String>) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match env.get(&name.to_lowercase()) {
                    Some(v) if !name.is_empty() => out.push_str(v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_punto_de_restauracion_esta_de_verdad() {
        let made = |list: &[(&str, i64)]| point_made(&list.iter().map(|(n, m)| (n.to_string(), *m)).collect::<Vec<_>>(), "Raíz: antes de desinstalar Acme").map_err(|e| e.to_string());
        assert_eq!(made(&[("Python 3.13", 5000), ("Raíz: antes de desinstalar Acme", 0)]), Ok(()));
        assert_eq!(made(&[("Raíz: antes de desinstalar Ac", 1)]), Ok(()), "Windows corta los nombres largos");
        // Windows no hace dos el mismo día. El de ayer con el mismo nombre no es este.
        assert_eq!(made(&[("Python 3.13", 90)]), Err(POINT_RECENT.into()));
        assert_eq!(made(&[("Raíz: antes de desinstalar Acme", 600)]), Err(POINT_RECENT.into()));
        assert_eq!(made(&[("Raíz: antes de desinstalar Acme", 3000)]), Err(POINT_LOST.into()));
        assert_eq!(made(&[("", 3000)]), Err(POINT_LOST.into()));
        assert_eq!(made(&[]), Err(POINT_LOST.into()));
    }

    #[test]
    fn regvalue_roundtrip() {
        let v = RegValue::sz("DisplayName", "Mozilla Firefox");
        assert_eq!(v.as_string().as_deref(), Some("Mozilla Firefox"));
        let d = RegValue::dword("x", 42);
        assert_eq!(d.as_u32(), Some(42));
        let m = RegValue::multi_sz("m", &["a", "bc"]);
        assert_eq!(m.as_multi(), vec!["a".to_string(), "bc".to_string()]);
        let json = serde_json::to_string(&v).unwrap();
        let back: RegValue = serde_json::from_str(&json).unwrap();
        assert_eq!(back, v);
    }

    #[test]
    fn expands_env() {
        let dirs = KnownDirs::standard("ana");
        let env = dirs.env_map();
        assert_eq!(expand_env(r"%ProgramFiles%\Foo", &env), r"C:\Program Files\Foo");
        assert_eq!(expand_env(r"%LocalAppData%\x;%nope%", &env), r"C:\Users\ana\AppData\Local\x;%nope%");
        assert_eq!(expand_env("100%", &env), "100%");
    }
}
