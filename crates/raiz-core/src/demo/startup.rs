//! Demo: lo que arranca con Windows además de lo que ya ponen los programas.

use super::*;

const RUN_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER_CU: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

/// Valor de StartupApproved: `02` activado, `03` desactivado en `when` (FILETIME en los bytes 4..12).
fn approved(c: &Ctx, key: &str, name: &str, enabled: bool, when: Option<SystemTime>) {
    let mut data = [0u8; 12];
    data[0] = if enabled { 0x02 } else { 0x03 };
    if let Some(w) = when {
        data[4..12].copy_from_slice(&filetime(DateTime::<Utc>::from(w)).to_le_bytes());
    }
    c.reg.put(CU, key, RegValue::binary(name, &data));
}

pub(super) fn add(c: &Ctx) {
    let d = &c.d;
    let t = at(2024, 3, 14, 10, 20, 0);

    // Controlador de audio, de Windows y de Realtek: mejor dejarlo.
    let rtk = format!(r"{}\RtkAudUService64.exe", d.system32);
    c.file(&rtk, 1_540_000, t);
    c.sz(LM, RUN_KEY, "RtkAudUService", &format!(r#""{rtk}" -background"#));

    // Actualizador de un programa que se quitó: el ejecutable ya no existe.
    c.sz(CU, RUN_CU, "QuickNotes Updater", r#""C:\Program Files (x86)\QuickNotes\qnupdate.exe" --check"#);

    // Tarea al iniciar sesión.
    let logi = format!(r"{}\Logitech\LogiOptionsPlus", d.program_files);
    c.file(&format!(r"{logi}\logioptionsplus_agent.exe"), 14 * MB, t);
    c.task(r"\Logi Options+ Agent", "Logitech", &format!(r"{logi}\logioptionsplus_agent.exe"), "/runasuser", true, t);

    // Acceso directo en la carpeta Inicio del usuario.
    let ev = format!(r"{}\Everything", d.program_files);
    c.file(&format!(r"{ev}\Everything.exe"), 2_300_000, t);
    c.lnk(&format!(r"{}\Startup\Everything.lnk", d.start_menu), &format!(r"{ev}\Everything.exe"), "-startup", &ev, t);

    // App de la Store (State 2 = activada).
    let key = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\Microsoft.GamingApp_8wekyb3d8bbwe\GamingAppStartupTask";
    c.dw(CU, key, "State", 2);

    // Lo que el usuario ya tiene decidido en Configuración > Aplicaciones > Inicio.
    approved(c, APPROVED_RUN_CU, "Steam", false, Some(at(2025, 6, 2, 19, 40, 12)));
    approved(c, APPROVED_RUN_CU, "OneDrive", true, None);
    approved(c, APPROVED_FOLDER_CU, "Everything.lnk", false, Some(at(2025, 8, 21, 8, 5, 30)));
}

/// Lo que dicen de sí mismos los ejecutables de la demo.
pub(super) fn file_info(path: &str) -> Option<FileInfo> {
    let (description, company) = match winpath::file_name(path).to_lowercase().as_str() {
        "spotify.exe" => ("Spotify", "Spotify AB"),
        "update.exe" if path.to_lowercase().contains(r"\discord\") => ("Discord", "Discord Inc."),
        "steam.exe" => ("Steam Client Bootstrapper", "Valve Corporation"),
        "sbupdate.exe" => ("SearchBoost Update Service", "SearchBoost Ltd."),
        "onedrive.exe" => ("Microsoft OneDrive", "Microsoft Corporation"),
        "securityhealthsystray.exe" => ("Windows Security notification icon", "Microsoft Corporation"),
        "msmpeng.exe" => ("Antimalware Service Executable", "Microsoft Corporation"),
        "rtkauduservice64.exe" => ("Realtek HD Audio Universal Service", "Realtek Semiconductor"),
        "logioptionsplus_agent.exe" => ("Logi Options+ Agent", "Logitech"),
        "everything.exe" => ("Everything", "voidtools"),
        "nvcontainer.exe" => ("NVIDIA Container", "NVIDIA Corporation"),
        "armsvc.exe" => ("Adobe Acrobat Update Service", "Adobe Inc."),
        _ => return None,
    };
    Some(FileInfo { description: Some(description.into()), company: Some(company.into()), product: None })
}
