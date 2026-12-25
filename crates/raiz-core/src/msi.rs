//! Dónde está un programa de Windows Installer cuando su entrada no lo dice.
//!
//! Muchos MSI (PuTTY, por ejemplo) dejan `InstallLocation` en blanco, y el icono suele ser una copia que
//! guarda Windows. Pero Windows apunta de qué componentes consta cada producto y qué archivo demuestra
//! que cada uno está puesto. De ahí sale la carpeta, sin adivinar nada.

use crate::model::Hive;
use crate::platform::{KnownDirs, Platform};
use crate::{cmdline, winpath};

const USER_DATA: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData";
/// Con estos componentes sobra para saber la carpeta, y los hay con miles.
const MAX_COMPONENTS: usize = 500;
/// Las 85 cifras con las que Windows Installer abrevia los GUID.
const DIGITS: &[u8; 85] = b"!$%&'()*+,-.0123456789=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]^_`abcdefghijklmnopqrstuvwxyz{}~";

/// GUID abreviado (20 cifras en base 85) → GUID empaquetado, como se llaman las claves.
fn unpack(token: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(32);
    for word in token.chunks(5) {
        // La primera cifra es la que menos vale.
        let mut n: u64 = 0;
        for c in word.iter().rev() {
            n = n * 85 + DIGITS.iter().position(|d| d == c)? as u64;
        }
        let n = u32::try_from(n).ok()?;
        out.extend((0..8).map(|i| char::from_digit(n >> (4 * i) & 0xF, 16).unwrap_or('0').to_ascii_uppercase()));
    }
    (out.len() == 32).then_some(out)
}

/// La ruta que demuestra que un componente está. Los que son claves del registro empiezan por `02:\`.
fn file(data: &str) -> Option<String> {
    let mut path = data.to_string();
    // `C?\...`: el archivo también está apuntado como compartido.
    if path.as_bytes().get(1) == Some(&b'?') {
        path.replace_range(1..2, ":");
    }
    let b = path.as_bytes();
    // Si acaba en `\` es una carpeta vacía o recién creada, no un archivo.
    (b.len() > 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\" && b[b.len() - 1] != b'\\').then(|| winpath::clean(&path))
}

/// Archivos que son solo de este producto.
fn files(p: &Platform, product: &str) -> Vec<String> {
    let mut out = Vec::new();
    for sid in p.reg.subkeys(Hive::LocalMachine, USER_DATA) {
        let base = format!(r"{USER_DATA}\{sid}");
        for feature in p.reg.values(Hive::LocalMachine, &format!(r"{base}\Products\{product}\Features")) {
            // Tras los componentes puede venir `\x02` y la característica de la que cuelga.
            let text = feature.as_string().unwrap_or_default();
            let tokens = text.split('\u{2}').next().unwrap_or_default().as_bytes();
            for component in tokens.chunks_exact(20).filter_map(unpack) {
                if out.len() >= MAX_COMPONENTS {
                    return out;
                }
                let owners = p.reg.values(Hive::LocalMachine, &format!(r"{base}\Components\{component}"));
                // Lo que comparten varios productos no dice dónde está este.
                if let [only] = &owners[..] {
                    if only.name.eq_ignore_ascii_case(product) {
                        out.extend(only.as_string().and_then(|s| file(&s)));
                    }
                }
            }
        }
    }
    out
}

/// Sitios donde un programa deja archivos sueltos, pero no vive.
fn is_elsewhere(d: &KnownDirs, path: &str) -> bool {
    [&d.windows, &d.common_files, &d.common_files_x86, &d.start_menu, &d.common_start_menu, &d.desktop, &d.public_desktop, &d.documents, &d.temp]
        .into_iter()
        .any(|r| !r.is_empty() && winpath::is_within(path, r))
}

/// Carpeta donde Windows Installer puso el programa `{GUID}`. Hay que validarla como cualquier otra.
pub fn install_dir(p: &Platform, code: &str) -> Option<String> {
    let product = cmdline::pack_guid(code)?;
    let files: Vec<String> = files(p, &product).into_iter().filter(|f| !is_elsewhere(&p.dirs, f)).collect();
    let mut dirs: Vec<String> = files.iter().filter_map(|f| winpath::parent(f)).filter(|d| winpath::depth(d) >= 1).collect();
    dirs.sort_by_key(|d| (d.len(), d.to_lowercase()));
    // Solo las de más afuera; si hay varias, la que tiene más programas y, luego, más archivos.
    let mut outer: Vec<String> = Vec::new();
    for d in dirs {
        if !outer.iter().any(|o| winpath::is_within(&d, o)) {
            outer.push(d);
        }
    }
    let weight = |d: &String| {
        let inside = files.iter().filter(|f| winpath::is_within(f, d));
        let programs = inside.clone().filter(|f| winpath::extension(f).as_deref() == Some("exe")).count();
        (programs, inside.count())
    };
    outer.into_iter().rev().max_by_key(weight)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_platform;
    use crate::platform::RegValue;

    const CODE: &str = "{AC76BA86-1033-1033-7760-BC15014EA700}";

    /// Lo contrario de [`unpack`], para montar un registro como el de Windows.
    fn pack(guid: &str) -> String {
        let mut out = String::new();
        for word in guid.as_bytes().chunks(8) {
            let mut n = word.iter().rev().fold(0u32, |n, c| n << 4 | (*c as char).to_digit(16).unwrap());
            for _ in 0..5 {
                out.push(DIGITS[(n % 85) as usize] as char);
                n /= 85;
            }
        }
        out
    }

    fn installed(paths: &[(&str, &[&str])]) -> Platform {
        let p = demo_platform();
        let (lm, product, base) = (Hive::LocalMachine, cmdline::pack_guid(CODE).unwrap(), format!(r"{USER_DATA}\S-1-5-18"));
        let mut tokens = String::new();
        for (i, (path, others)) in paths.iter().enumerate() {
            let component = format!("{:032X}", 0xF00D_0000_1234_5678_u128 << 40 | i as u128);
            tokens += &pack(&component);
            for owner in others.iter().copied().chain([product.as_str()]) {
                p.reg.set_value(lm, &format!(r"{base}\Components\{component}"), &RegValue::sz(owner, path)).unwrap();
            }
        }
        p.reg.set_value(lm, &format!(r"{base}\Products\{product}\Features"), &RegValue::sz("Main", &(tokens + "\u{2}Padre"))).unwrap();
        p
    }

    #[test]
    fn el_guid_abreviado_va_y_vuelve() {
        for g in ["00000000000000000000000000000000", "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "68AB67CA330133017706CB5110E47A00"] {
            assert_eq!(unpack(pack(g).as_bytes()).as_deref(), Some(g));
        }
        // Cifras que no existen, de más o de menos.
        for bad in ["", "abc", "\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"\"", "~~~~~~~~~~~~~~~~~~~~"] {
            assert_eq!(unpack(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn la_carpeta_sale_de_sus_archivos() {
        let p = installed(&[
            (r"02:\SOFTWARE\SimonTatham\PuTTY64\", &[]),
            (r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\PuTTY\PuTTY.lnk", &[]),
            (r"C:\Program Files\PuTTY\LICENCE", &[]),
            (r"C?\Program Files\PuTTY\putty.exe", &[]),
            (r"C:\Program Files\PuTTY\ayuda\putty.chm", &[]),
            (r"C:\Windows\System32\algo.dll", &[]),
        ]);
        assert_eq!(install_dir(&p, CODE).as_deref(), Some(r"C:\Program Files\PuTTY"));
        assert_eq!(install_dir(&p, "{00000000-1033-1033-7760-BC15014EA700}"), None);
        assert_eq!(install_dir(&p, "nada"), None);
    }

    #[test]
    fn ni_lo_compartido_ni_la_carpeta_del_fabricante() {
        // Dos carpetas del mismo fabricante: gana la que tiene el programa, no la de las dos.
        let p = installed(&[
            (r"C:\Program Files\Acme\Comun\a.dll", &[]),
            (r"C:\Program Files\Acme\Comun\b.dll", &[]),
            (r"C:\Program Files\Acme\Editor\editor.exe", &[]),
            (r"C:\Program Files\Acme\Otro\otro.exe", &["0123456789ABCDEF0123456789ABCDEF"]),
            (r"C:\Program Files\Acme\Otro\ayuda.exe", &["0123456789ABCDEF0123456789ABCDEF"]),
        ]);
        assert_eq!(install_dir(&p, CODE).as_deref(), Some(r"C:\Program Files\Acme\Editor"));
        // Solo carpetas, o solo archivos en sitios de todos: no se sabe.
        let p = installed(&[(r"C:\Program Files\Acme\", &[]), (r"C:\Windows\acme.exe", &[]), (r"C:\acme.exe", &[])]);
        assert_eq!(install_dir(&p, CODE), None);
    }

    /// En un Windows de verdad, los componentes que salen de aquí existen.
    #[cfg(windows)]
    #[test]
    fn los_componentes_de_este_windows_existen() {
        let p = crate::sys::native_platform().unwrap();
        let base = format!(r"{USER_DATA}\S-1-5-18");
        let (mut found, mut total) = (0, 0);
        for product in p.reg.subkeys(Hive::LocalMachine, &format!(r"{base}\Products")).into_iter().take(60) {
            for f in p.reg.values(Hive::LocalMachine, &format!(r"{base}\Products\{product}\Features")) {
                let text = f.as_string().unwrap_or_default();
                for c in text.split('\u{2}').next().unwrap_or_default().as_bytes().chunks_exact(20).take(20) {
                    total += 1;
                    found += usize::from(unpack(c).is_some_and(|c| p.reg.key_exists(Hive::LocalMachine, &format!(r"{base}\Components\{c}"))));
                }
            }
        }
        println!("{found} de {total} componentes");
        assert!(total == 0 || found * 10 >= total * 9, "{found} de {total}");
    }
}
