//! «Desinstalar con Raíz» al pulsar con el botón derecho sobre un programa o su acceso directo.
//!
//! Es la misma entrada que crea el instalador (`installer/raiz.iss`), para la versión portátil y para
//! quien cambie de idea. Si Raíz está en `Program Files` se escribe para todo el equipo y la quita su
//! desinstalador; si no, solo para quien la usa.

use std::io;

use crate::model::Hive;
use crate::platform::{Platform, RegValue};
use crate::{cmdline, winpath};

const KINDS: [&str; 2] = ["exefile", "lnkfile"];
const HIVES: [Hive; 2] = [Hive::CurrentUser, Hive::LocalMachine];

fn key(kind: &str) -> String {
    format!(r"SOFTWARE\Classes\{kind}\shell\Raiz")
}

/// El programa que abre la entrada, si está puesta.
fn opens(p: &Platform, hive: Hive, kind: &str) -> Option<String> {
    let cmd = p.reg.string(hive, &format!(r"{}\command", key(kind)), "")?;
    cmdline::split_command(&cmd, &|f| p.fs.stat(f).is_some()).map(|(exe, _)| exe)
}

/// ¿Está en el menú, tanto en programas como en accesos directos?
pub fn is_on(p: &Platform) -> bool {
    KINDS.iter().all(|k| HIVES.iter().any(|&h| opens(p, h, k).is_some()))
}

/// La pone (con ese texto y abriendo `exe`) o la quita.
pub fn set(p: &Platform, exe: &str, text: &str, on: bool) -> io::Result<()> {
    for kind in KINDS {
        for hive in HIVES {
            if p.reg.key_exists(hive, &key(kind)) {
                p.reg.delete_key_tree(hive, &key(kind))?;
            }
        }
    }
    if on {
        let exe = winpath::clean(exe);
        let installed = [&p.dirs.program_files, &p.dirs.program_files_x86].iter().any(|d| !d.is_empty() && winpath::is_strictly_within(&exe, d));
        let hive = if installed { Hive::LocalMachine } else { Hive::CurrentUser };
        for kind in KINDS {
            let key = key(kind);
            p.reg.set_value(hive, &key, &RegValue::sz("", text))?;
            p.reg.set_value(hive, &key, &RegValue::sz("Icon", &format!("\"{exe}\",0")))?;
            p.reg.set_value(hive, &key, &RegValue::sz("MultiSelectModel", "Single"))?;
            p.reg.set_value(hive, &format!(r"{key}\command"), &RegValue::sz("", &format!("\"{exe}\" --target \"%1\"")))?;
        }
    }
    p.sys.notify_changes();
    Ok(())
}

/// Si la Raíz portátil cambió de sitio, la entrada vuelve a encontrarla.
pub fn repair(p: &Platform, exe: &str, text: &str) -> io::Result<()> {
    let lost = KINDS.iter().any(|k| opens(p, Hive::CurrentUser, k).is_some_and(|old| !winpath::eq(&old, exe) && p.fs.stat(&old).is_none()));
    if lost { set(p, exe, text, true) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_platform;

    const INSTALLED: &str = r"C:\Program Files\Raiz\raiz.exe";
    const PORTABLE: &str = r"C:\Users\Ana\Downloads\Raíz 1.0\raiz.exe";

    #[test]
    fn se_pone_y_se_quita_sin_tocar_lo_demas() {
        let p = demo_platform();
        let before = p.reg.subkeys(Hive::LocalMachine, r"SOFTWARE\Classes\exefile\shell");
        assert!(!is_on(&p));
        for (exe, hive, other) in [(INSTALLED, Hive::LocalMachine, Hive::CurrentUser), (PORTABLE, Hive::CurrentUser, Hive::LocalMachine)] {
            set(&p, exe, "Desinstalar con Raíz", true).unwrap();
            assert!(is_on(&p));
            for kind in KINDS {
                assert_eq!(p.reg.string(hive, &key(kind), "").as_deref(), Some("Desinstalar con Raíz"));
                assert_eq!(p.reg.string(hive, &format!(r"{}\command", key(kind)), ""), Some(format!("\"{exe}\" --target \"%1\"")));
                assert!(!p.reg.key_exists(other, &key(kind)), "solo en un sitio");
            }
        }
        set(&p, PORTABLE, "", false).unwrap();
        assert!(!is_on(&p));
        assert_eq!(p.reg.subkeys(Hive::LocalMachine, r"SOFTWARE\Classes\exefile\shell"), before);
    }

    #[test]
    fn una_portatil_que_cambio_de_sitio_se_vuelve_a_encontrar() {
        let p = demo_platform();
        let command = || p.reg.string(Hive::CurrentUser, &format!(r"{}\command", key("lnkfile")), "").unwrap_or_default();
        repair(&p, PORTABLE, "x").unwrap();
        assert!(!is_on(&p), "si no estaba, no se pone");

        // Apunta a una Raíz que ya no está ahí.
        set(&p, r"C:\Users\Ana\Desktop\raiz.exe", "Desinstalar con Raíz", true).unwrap();
        repair(&p, PORTABLE, "Desinstalar con Raíz").unwrap();
        assert!(command().contains(PORTABLE));

        // Apunta a otra que sí existe: se deja.
        let other = r"C:\Program Files\Mozilla Firefox\firefox.exe";
        for kind in KINDS {
            p.reg.set_value(Hive::CurrentUser, &format!(r"{}\command", key(kind)), &RegValue::sz("", &format!("\"{other}\" --target \"%1\""))).unwrap();
        }
        repair(&p, PORTABLE, "Desinstalar con Raíz").unwrap();
        assert!(command().contains(other));
    }
}
