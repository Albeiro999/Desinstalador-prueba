//! Cuarentena. (Stub: lo escribe el orquestador.)
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use crate::model::*;
use crate::platform::Platform;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ItemStatus { Done, PendingReboot, Failed(String), Restored, RestoreFailed(String) }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordItem { pub kind: LeftoverKind, pub location: String, pub size: u64, pub status: ItemStatus }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub program_name: String,
    pub created: DateTime<Utc>,
    pub permanent: bool,
    pub items: Vec<RecordItem>,
    pub bytes: u64,
    pub restored: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RestoreReport { pub restored: usize, pub failed: Vec<(String, String)>, pub needs_reboot: bool }

pub fn execute(_p: &Platform, name: &str, _items: &[Leftover], _others: &[Program], permanent: bool) -> Result<Record> {
    Ok(Record { id: "stub".into(), program_name: name.into(), created: Utc::now(), permanent, items: vec![], bytes: 0, restored: false })
}
pub fn list(_p: &Platform) -> Vec<Record> { Vec::new() }
pub fn restore(_p: &Platform, _id: &str) -> Result<RestoreReport> { Ok(RestoreReport::default()) }
pub fn delete(_p: &Platform, _id: &str) -> Result<u64> { Ok(0) }
pub fn purge_older_than(_p: &Platform, _days: u32) -> Result<u64> { Ok(0) }
