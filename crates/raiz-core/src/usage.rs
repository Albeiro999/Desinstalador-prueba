//! Última vez usado. (Stub: lo implementa el agente de parsers.)
use chrono::{DateTime, Utc};
use crate::platform::Platform;

#[derive(Clone, Debug, Default)]
pub struct UsageIndex { pub entries: Vec<(String, DateTime<Utc>)> }
impl UsageIndex {
    pub fn last_used_in(&self, _dirs: &[String]) -> Option<DateTime<Utc>> { None }
}
pub fn build(_p: &Platform) -> UsageIndex { UsageIndex::default() }
