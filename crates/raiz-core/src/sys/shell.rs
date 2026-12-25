//! Funciones sueltas de Windows que no tocan archivos ni el registro: datos de un programa, el
//! disco, la papelera, tareas programadas, el Explorador, la red...

use std::io;

use crate::model::{DiskSpace, FileInfo, RecycleBin};

fn todo() -> io::Error {
    io::ErrorKind::Unsupported.into()
}

pub(super) fn file_info(_path: &str) -> Option<FileInfo> {
    None
}

pub(super) fn disk_space(_path: &str) -> Option<DiskSpace> {
    None
}

pub(super) fn set_task_enabled(_name: &str, _enabled: bool) -> io::Result<()> {
    Err(todo())
}

pub(super) fn open_web(_url: &str) -> io::Result<()> {
    Err(todo())
}

pub(super) fn show_in_explorer(_path: &str) -> io::Result<()> {
    Err(todo())
}

pub(super) fn https_get(_host: &str, _path: &str, _max_bytes: usize) -> io::Result<Vec<u8>> {
    Err(todo())
}

pub(super) fn recycle_bin() -> Option<RecycleBin> {
    None
}

pub(super) fn empty_recycle_bin() -> io::Result<()> {
    Err(todo())
}

/// Trae al frente la ventana visible de alguno de estos procesos.
pub(super) fn bring_to_front(_pids: &[u32]) -> bool {
    false
}

pub(super) fn files_in_use(_files: &[String]) -> Option<bool> {
    None
}

pub(super) fn decode_ansi(_bytes: &[u8]) -> Option<String> {
    None
}

pub(super) fn resolve_shortcut(_path: &str) -> Option<String> {
    None
}

pub(super) fn computer_name() -> Option<String> {
    None
}

pub(super) fn create_restore_point(_description: &str) -> io::Result<()> {
    Err(todo())
}

/// Unidad (`C:`) de un volumen (`\Device\HarddiskVolume3`).
pub(super) fn device_drive(_device: &str) -> Option<String> {
    None
}
