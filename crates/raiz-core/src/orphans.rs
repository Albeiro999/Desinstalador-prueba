//! Sobras de programas que ya no están.

use crate::model::*;
use crate::platform::Platform;

/// Busca referencias muertas y rastros de programas que ya no están. `installed`: todos los
/// programas, incluidas las apps de la Store.
pub fn find(_p: &Platform, _installed: &[Program], _progress: &dyn Fn(ScanEvent)) -> ScanReport {
    ScanReport::default()
}
