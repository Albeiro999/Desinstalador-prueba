//! Tareas programadas. (Stub: lo implementa el agente de parsers.)
use crate::platform::Platform;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskInfo {
    pub name: String,
    pub file: String,
    pub commands: Vec<String>,
    pub runs_at_logon_or_boot: bool,
}
pub fn list_tasks(_p: &Platform) -> Vec<TaskInfo> { Vec::new() }
