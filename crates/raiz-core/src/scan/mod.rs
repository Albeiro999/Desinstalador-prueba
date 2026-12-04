//! Búsqueda de restos. (Stub: lo escribe el orquestador.)
use crate::model::*;
use crate::platform::Platform;

pub fn raw_anchor_dirs(_p: &Platform, _prog: &Program) -> Vec<String> { Vec::new() }
pub fn validate_anchor_dirs(_p: &Platform, _prog: &Program, dirs: &[String], _all: &[Program]) -> Vec<String> { dirs.to_vec() }
pub fn has_autostart(_p: &Platform, _dirs: &[String]) -> bool { false }
pub fn prepare(_p: &Platform, _prog: &Program) -> Anchors { Anchors::default() }
pub fn scan(_p: &Platform, prog: &Program, _a: &Anchors, _others: &[Program], _mode: ScanMode, _progress: &dyn Fn(ScanStage)) -> ScanReport {
    ScanReport { program_id: prog.id.clone(), program_name: prog.name.clone(), items: vec![], excluded: vec![], still_installed: false, duration_ms: 0 }
}
