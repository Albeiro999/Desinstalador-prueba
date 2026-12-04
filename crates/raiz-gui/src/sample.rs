//! Datos de ejemplo solo para las capturas (`RAIZ_SCREENSHOT_VIEW`) cuando el motor no devuelve nada.

use std::collections::HashMap;

use chrono::{Duration, NaiveDate, Utc};
use raiz_core::model::*;
use raiz_core::quarantine::{ItemStatus, Record, RecordItem};

#[allow(clippy::too_many_arguments)]
fn prog(name: &str, publisher: &str, version: &str, installer: InstallerKind, date: (i32, u32, u32), store: bool, runtime: bool, broken: bool) -> Program {
    Program {
        id: format!("sample:{name}"),
        name: name.into(),
        publisher: Some(publisher.into()),
        version: Some(version.into()),
        install_location: Some(format!(r"C:\Program Files\{name}")),
        uninstall_string: None,
        quiet_uninstall_string: None,
        display_icon: None,
        install_date: NaiveDate::from_ymd_opt(date.0, date.1, date.2),
        estimated_size: None,
        registry_key: None,
        msi_product_code: None,
        installer,
        source: if store { ProgramSource::Store } else { ProgramSource::Registry },
        is_runtime: runtime,
        is_broken: broken,
        store: store.then(|| StoreInfo { full_name: name.into(), family_name: name.into() }),
    }
}

pub fn programs() -> (Vec<Program>, HashMap<String, ProgramStats>) {
    use InstallerKind::*;
    let list = vec![
        prog("Adobe Photoshop 2024", "Adobe Inc.", "25.4.0", Unknown, (2024, 2, 11), false, false, false),
        prog("Visual Studio Code", "Microsoft Corporation", "1.89.1", Inno, (2024, 5, 3), false, false, false),
        prog("Steam", "Valve Corporation", "3.4.2", Nsis, (2023, 9, 20), false, false, false),
        prog("Mozilla Firefox", "Mozilla", "126.0", Msi, (2024, 4, 18), false, false, false),
        prog("Discord", "Discord Inc.", "1.0.9040", Squirrel, (2023, 12, 1), false, false, false),
        prog("Microsoft Visual C++ 2015-2022 Redistributable (x64)", "Microsoft Corporation", "14.38.33135", Msi, (2023, 6, 14), false, true, false),
        prog("VLC media player", "VideoLAN", "3.0.20", Nsis, (2022, 3, 8), false, false, false),
        prog("Spotify", "Spotify AB", "1.2.31", Unknown, (2024, 1, 29), false, false, false),
        prog("Notepad++", "Don Ho", "8.6.7", Nsis, (2021, 11, 5), false, false, false),
        prog("Antiguo Antivirus Pro", "Soft Corp", "9.1", InstallShield, (2019, 2, 2), false, false, true),
        prog("Microsoft Teams", "Microsoft Corporation", "24060.0", Unknown, (2024, 3, 3), true, false, false),
        prog("WhatsApp", "WhatsApp Inc.", "2.2420.6", Unknown, (2024, 5, 20), true, false, false),
        prog("7-Zip", "Igor Pavlov", "23.01", Msi, (2020, 10, 12), false, false, false),
        prog("Zoom Workplace", "Zoom Video Communications", "6.0.10", Msi, (2022, 8, 9), false, false, false),
        prog("OBS Studio", "OBS Project", "30.1.2", Nsis, (2023, 2, 14), false, false, false),
        prog("Blender 4.1", "Blender Foundation", "4.1.1", Msi, (2024, 4, 2), false, false, false),
    ];
    let gb = 1024u64 * 1024 * 1024;
    let mb = 1024u64 * 1024;
    let sizes: [(u64, i64, u32, u64, bool); 16] = [
        (4 * gb + 600 * mb, 4, 0, 0, false),
        (380 * mb, 0, 6, 1500 * mb / 4, true),
        (2 * gb + 100 * mb, 40, 0, 0, true),
        (310 * mb, 1, 4, 420 * mb, false),
        (410 * mb, 2, 3, 500 * mb, true),
        (28 * mb, 320, 0, 0, false),
        (150 * mb, 230, 0, 0, false),
        (320 * mb, 5, 5, 280 * mb, true),
        (14 * mb, 95, 0, 0, false),
        (120 * mb, 700, 0, 0, false),
        (260 * mb, 3, 2, 280 * mb, false),
        (190 * mb, 0, 3, 210 * mb, false),
        (5 * mb, 400, 0, 0, false),
        (240 * mb, 200, 0, 0, false),
        (650 * mb, 130, 0, 0, false),
        (gb + 200 * mb, 12, 0, 0, false),
    ];
    let mut stats = HashMap::new();
    for (p, (size, days, procs, ram, auto)) in list.iter().zip(sizes) {
        stats.insert(
            p.id.clone(),
            ProgramStats {
                size_bytes: Some(size),
                last_used: if p.is_broken { None } else { Some(Utc::now() - Duration::days(days)) },
                running_processes: procs,
                ram_bytes: ram,
                autostart: auto,
            },
        );
    }
    (list, stats)
}

fn lo(id: u32, kind: LeftoverKind, target: Target, conf: Confidence, ev: Vec<Evidence>, size: u64, user_data: bool) -> Leftover {
    Leftover { id, kind, target, confidence: conf, evidence: ev, size, user_data, selected: conf == Confidence::High }
}

pub fn report(name: &str) -> ScanReport {
    use Confidence::*;
    use LeftoverKind::*;
    let mb = 1024u64 * 1024;
    let path = |p: &str, d: bool| Target::Path { path: p.into(), is_dir: d };
    let dir = r"C:\Program Files\Mozilla Firefox";
    let items = vec![
        lo(1, Folder, path(dir, true), High, vec![Evidence::IsInstallDir, Evidence::ExactName { name: name.into() }], 212 * mb, false),
        lo(2, Folder, path(r"C:\Users\Ana\AppData\Roaming\Mozilla\Firefox\Profiles", true), High, vec![Evidence::VendorAndProduct { vendor: "Mozilla".into(), product: "Firefox".into() }], 180 * mb, true),
        lo(3, Folder, path(r"C:\Users\Ana\AppData\Local\Mozilla\Firefox\Cache", true), High, vec![Evidence::VendorAndProduct { vendor: "Mozilla".into(), product: "Firefox".into() }, Evidence::CreatedWithInstall { delta_secs: 4 }], 940 * mb, false),
        lo(4, Folder, path(r"C:\ProgramData\Mozilla-1de4eec8-1241-4177-a864-346f9d4cd3b4", true), Medium, vec![Evidence::PartialName { name: "Mozilla".into() }], 3 * mb, false),
        lo(5, Shortcut, path(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Mozilla Firefox.lnk", false), High, vec![Evidence::ShortcutTarget { target: format!(r"{dir}\firefox.exe") }], 0, false),
        lo(6, Shortcut, path(r"C:\Users\Public\Desktop\Mozilla Firefox.lnk", false), High, vec![Evidence::ShortcutTarget { target: format!(r"{dir}\firefox.exe") }], 0, false),
        lo(7, RegistryKey, Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Mozilla\Mozilla Firefox 126.0".into() }, High, vec![Evidence::VendorAndProduct { vendor: "Mozilla".into(), product: "Firefox".into() }], 0, false),
        lo(8, UninstallEntry, Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Mozilla Firefox 126.0 (x64 es-ES)".into() }, High, vec![Evidence::UninstallEntry], 0, false),
        lo(9, RegistryValue, Target::RegValue { hive: Hive::CurrentUser, path: r"Software\Microsoft\Windows\CurrentVersion\Run".into(), name: "Firefox Update".into() }, High, vec![Evidence::ReferencesInstallDir { data: format!(r"{dir}\updater.exe") }], 0, false),
        lo(10, Startup, Target::RegValue { hive: Hive::CurrentUser, path: r"Software\Microsoft\Windows\CurrentVersion\Run".into(), name: "Mozilla Sync".into() }, High, vec![Evidence::ReferencesInstallDir { data: format!(r"{dir}\sync.exe") }], 0, false),
        lo(11, Service, Target::Service { name: "MozillaMaintenance".into() }, High, vec![Evidence::ServiceBinary { image: format!(r"{dir}\maintenanceservice.exe") }], 0, false),
        lo(12, ScheduledTask, Target::Task { name: r"\Mozilla\Firefox Background Update".into() }, High, vec![Evidence::TaskCommand { command: format!(r"{dir}\firefox.exe -backgroundtask") }], 0, false),
        lo(13, FileAssociation, Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Classes\FirefoxHTML-308046B0AF4A39CB".into() }, High, vec![Evidence::ProgIdOfProgram { progid: "FirefoxHTML-308046B0AF4A39CB".into() }], 0, false),
        lo(14, Trace, Target::RegValue { hive: Hive::CurrentUser, path: r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store".into(), name: format!(r"{dir}\firefox.exe") }, Medium, vec![Evidence::UsageTrace { data: format!(r"{dir}\firefox.exe") }], 0, false),
        lo(15, Folder, path(r"C:\Users\Ana\Documents\Firefox Backups", true), Low, vec![Evidence::PartialName { name: "Firefox".into() }], 12 * mb, true),
        lo(16, Folder, path(r"C:\Users\Ana\Downloads\firefox-old", true), Low, vec![Evidence::PartialName { name: "firefox".into() }], 55 * mb, false),
    ];
    ScanReport {
        program_id: "sample".into(),
        program_name: name.into(),
        items,
        excluded: vec![
            Excluded { location: r"C:\Windows\System32\mozglue.dll".into(), reason: ExcludeReason::Protected },
            Excluded { location: r"C:\Program Files\Common Files\Microsoft Shared\VC".into(), reason: ExcludeReason::SharedWith { program: "Visual C++ Redistributable".into() } },
            Excluded { location: r"C:\Windows\System32\msvcp140.dll".into(), reason: ExcludeReason::SharedDll },
        ],
        still_installed: false,
        duration_ms: 1800,
    }
}

pub fn records() -> Vec<Record> {
    let mb = 1024u64 * 1024;
    let item = |kind, loc: &str, size, status| RecordItem { kind, location: loc.into(), size, status };
    vec![
        Record {
            id: "r1".into(),
            program_name: "Mozilla Firefox".into(),
            created: Utc::now() - Duration::days(2),
            permanent: false,
            items: vec![
                item(LeftoverKind::Folder, r"C:\Program Files\Mozilla Firefox", 212 * mb, ItemStatus::Done),
                item(LeftoverKind::Folder, r"C:\Users\Ana\AppData\Local\Mozilla\Firefox\Cache", 940 * mb, ItemStatus::Done),
                item(LeftoverKind::RegistryKey, r"HKLM\SOFTWARE\Mozilla\Mozilla Firefox 126.0", 0, ItemStatus::Done),
                item(LeftoverKind::Service, "Servicio: MozillaMaintenance", 0, ItemStatus::PendingReboot),
                item(LeftoverKind::Shortcut, r"C:\Users\Public\Desktop\Mozilla Firefox.lnk", 0, ItemStatus::Failed("Acceso denegado".into())),
            ],
            bytes: 1152 * mb,
            restored: false,
        },
        Record {
            id: "r2".into(),
            program_name: "Notepad++".into(),
            created: Utc::now() - Duration::days(5),
            permanent: false,
            items: vec![item(LeftoverKind::Folder, r"C:\Program Files\Notepad++", 14 * mb, ItemStatus::Done)],
            bytes: 14 * mb,
            restored: false,
        },
    ]
}
