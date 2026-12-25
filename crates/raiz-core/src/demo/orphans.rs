//! Demo: lo que dejaron tres programas que se quitaron hace tiempo.

use super::*;

fn ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * 86_400)
}

/// Windows recuerda el nombre y la empresa de lo que se abrió.
fn remembered(c: &Ctx, exe: &str, name: &str, company: &str) {
    let key = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    c.sz(CU, key, &format!("{exe}.FriendlyAppName"), name);
    c.sz(CU, key, &format!("{exe}.ApplicationCompany"), company);
}

pub(super) fn add(c: &Ctx) {
    let d = &c.d;

    // Un editor de imágenes: accesos directos, arranque, una tarea y casi 2 GB de pinceles y caché.
    let name = "Pixel Forge Studio";
    let dir = format!(r"{}\{name}", d.program_files);
    let exe = format!(r"{dir}\PixelForge.exe");
    remembered(c, &exe, name, "Pixel Forge Ltd.");
    c.lnk(&format!(r"{}\{name}.lnk", d.public_desktop), &exe, "", &dir, ago(700));
    c.lnk(&format!(r"{}\{name}\{name}.lnk", d.common_start_menu), &exe, "", &dir, ago(700));
    c.lnk(&format!(r"{}\{name}\Manual.lnk", d.common_start_menu), &format!(r"{dir}\docs\manual.pdf"), "", &dir, ago(700));
    c.sz(CU, r"Software\Microsoft\Windows\CurrentVersion\Run", "PixelForge Tray", &format!(r#""{dir}\PixelForgeTray.exe" --hidden"#));
    c.task(r"\PixelForge\Buscar actualizaciones", "Pixel Forge", &format!(r"{dir}\PixelForgeUpdate.exe"), "/silent", false, ago(700));
    c.bulk(&format!(r"{}\{name}", d.program_data), &[("Brushes\\oleo.pfb", 5), ("Brushes\\acuarela.pfb", 4), ("Fonts\\pack1.dat", 3)], 1_230 * MB, ago(690));
    c.bulk(&format!(r"{}\{name}", d.local_app_data), &[("Cache\\tiles.bin", 7), ("Cache\\index.db", 1)], 640 * MB, ago(410));
    c.dw(CU, &format!(r"Software\{name}\Workspace"), "LastTool", 4);

    // Un programa de copias de seguridad: servicio, entrada del PATH y registros.
    let name = "Nimbus Backup";
    let dir = format!(r"{}\{name}", d.program_files_x86);
    remembered(c, &format!(r"{dir}\NimbusBackup.exe"), name, "Nimbus Software");
    c.service("NimbusBackupSvc", "Nimbus Backup Service", &format!(r#""{dir}\NimbusService.exe""#), 2);
    c.firewall("E5A80D13-47C2-4B9E-A6F1-0C7B3D92E861", name, &format!(r"{dir}\NimbusService.exe"), 6);
    c.app_path("NimbusBackup.exe", &format!(r"{dir}\NimbusBackup.exe"), &dir);
    c.bulk(&format!(r"{}\{name}\Logs", d.program_data), &[("2023.log", 3), ("2024.log", 2)], 86 * MB, ago(520));
    c.dw(LM, &format!(r"SOFTWARE\WOW6432Node\{name}"), "Version", 7);
    let env = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let path = c.reg.string(LM, env, "Path").unwrap_or_default();
    c.exp(LM, env, "Path", &format!(r"{path};{dir}\bin"));

    // Un juego: se quitó, pero las partidas siguen ahí. Son del usuario: nunca se marcan solas.
    let name = "Starfall Odyssey";
    let exe = format!(r"{}\{name}\Starfall.exe", d.program_files_x86);
    remembered(c, &exe, name, "Lumen Games");
    c.lnk(&format!(r"{}\{name}.lnk", d.desktop), &exe, "", "", ago(800));
    c.bulk(&format!(r"{}\Lumen Games\{name}", d.local_low), &[("Saves\\capitulo7.sav", 2), ("Saves\\capitulo8.sav", 2), ("Player.log", 1)], 34 * MB, ago(610));
}
