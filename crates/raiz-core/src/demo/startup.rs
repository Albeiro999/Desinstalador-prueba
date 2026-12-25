//! Demo: lo que arranca con Windows además de lo que ya ponen los programas.

use super::*;

pub(super) fn add(_c: &Ctx) {}

/// Lo que dicen de sí mismos los ejecutables de la demo.
pub(super) fn file_info(_path: &str) -> Option<FileInfo> {
    None
}
