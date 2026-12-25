//! Demo: lo que ya se quitó en meses anteriores.

use super::*;
use crate::history::{self, EventKind, HistoryEvent};

pub(super) fn add(c: &Ctx) {
    let gb = |v: f64| (v * 1_073_741_824.0) as u64;
    // (hace cuántos días, qué, nombre, versión, restos, lo que liberó su desinstalador, los restos)
    let list = [
        (301, EventKind::Uninstall, "Skype", "8.98", 14, gb(0.31), gb(0.12)),
        (296, EventKind::Junk, "", "", 0, 0, gb(2.4)),
        (263, EventKind::Uninstall, "WinZip", "27.0", 21, gb(0.18), gb(0.02)),
        (229, EventKind::Uninstall, "Blender", "3.6", 9, gb(0.74), gb(0.39)),
        (227, EventKind::Uninstall, "Unity Hub", "3.4", 26, gb(3.9), gb(1.6)),
        (190, EventKind::Orphans, "3 programas que ya no están", "", 17, 0, gb(0.48)),
        (158, EventKind::Uninstall, "iTunes", "12.13", 33, gb(0.42), gb(0.21)),
        (131, EventKind::Junk, "", "", 0, 0, gb(3.3)),
        (97, EventKind::Forced, "TeamViewer", "15.4", 19, 0, gb(0.13)),
        (66, EventKind::Uninstall, "Valle de Sombras", "1.9", 7, gb(11.2), gb(0.9)),
        (38, EventKind::Uninstall, "GIMP", "2.10", 11, gb(1.1), gb(0.04)),
        (34, EventKind::Junk, "", "", 0, 0, gb(1.2)),
    ];
    let now = Utc::now();
    let events: Vec<HistoryEvent> = list
        .into_iter()
        .enumerate()
        .map(|(i, (ago, kind, name, version, items, uninstaller_bytes, leftover_bytes))| HistoryEvent {
            id: format!("demo-{i}"),
            when: now - chrono::Duration::days(ago),
            kind,
            name: name.into(),
            version: Some(version.to_string()).filter(|v| !v.is_empty()),
            items,
            uninstaller_bytes,
            leftover_bytes,
            record: None,
            fate: history::Fate::Freed,
        })
        .collect();
    if let (Some(dir), Ok(data)) = (winpath::parent(&c.d.quarantine), serde_json::to_vec(&events)) {
        let _ = c.fs.create_dir_all(&dir);
        let _ = c.fs.write_atomic(&winpath::join(&dir, history::FILE), &data);
    }
}
