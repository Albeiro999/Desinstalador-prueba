//! «Lo que no es suyo»: equipos simulados con programas reales en los que nada de otro programa,
//! de Windows o del usuario puede quedar marcado solo.

use std::sync::Arc;
use std::time::SystemTime;

use crate::engine::Engine;
use crate::lnk;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::*;
use crate::platform::{KnownDirs, Platform, RegValue};

use Hive::{CurrentUser as HKCU, LocalMachine as HKLM};

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

struct Pc {
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
}

impl Pc {
    fn new() -> Self {
        Self { reg: Arc::new(MemRegistry::new()), fs: Arc::new(MemFs::new()) }
    }

    fn programa(&self, clave: &str, valores: &[(&str, &str)]) -> &Self {
        for (n, v) in valores {
            self.reg.put(HKLM, &format!(r"{UNINSTALL}\{clave}"), RegValue::sz(n, v));
        }
        self
    }

    fn valor(&self, hive: Hive, clave: &str, nombre: &str, dato: &str) -> &Self {
        self.reg.put(hive, clave, RegValue::sz(nombre, dato));
        self
    }

    fn archivos(&self, rutas: &[&str]) -> &Self {
        for f in rutas {
            self.fs.add_file(f, 10, SystemTime::UNIX_EPOCH);
        }
        self
    }

    /// Lo que Raíz marca solo al quitar `nombre` sin su desinstalador.
    fn marcado(&self, nombre: &str) -> Vec<String> {
        let dirs = KnownDirs::standard("Ana");
        let e = Engine::new(Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true });
        let prog = e.programs().into_iter().find(|p| p.name == nombre).expect("instalado");
        let anchors = e.prepare(&prog);
        let r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
        r.items.iter().filter(|i| i.selected).map(|i| i.location().to_lowercase()).collect()
    }
}

#[track_caller]
fn no_marca(marcado: &[String], ajeno: &str) {
    let a = ajeno.to_lowercase();
    let mal: Vec<&String> = marcado.iter().filter(|m| m.contains(&a)).collect();
    assert!(mal.is_empty(), "marca solo algo ajeno ({ajeno}): {mal:#?}");
}

#[track_caller]
fn marca(marcado: &[String], suyo: &str) {
    assert!(marcado.iter().any(|m| m.contains(&suyo.to_lowercase())), "falta lo suyo ({suyo}): {marcado:#?}");
}

/// IzPack: el desinstalador es un `.jar` que abre Java. La carpeta de Java no es del programa.
#[test]
fn un_desinstalador_en_java_no_se_lleva_java() {
    let pc = Pc::new();
    pc.programa("Mapeador", &[("DisplayName", "Mapeador"), ("InstallLocation", r"C:\Program Files\Mapeador"), ("UninstallString", r#""C:\Program Files\Java\jre-1.8\bin\javaw.exe" -jar "C:\Program Files\Mapeador\Uninstaller\uninstaller.jar""#)])
        .archivos(&[r"C:\Program Files\Java\jre-1.8\bin\javaw.exe", r"C:\Program Files\Mapeador\Uninstaller\uninstaller.jar"]);
    let m = pc.marcado("Mapeador");
    marca(&m, r"c:\program files\mapeador");
    no_marca(&m, r"\java\");
}

/// Python no dice dónde está (su entrada es el paquete de Package Cache): tampoco se borra.
#[test]
fn un_desinstalador_en_python_no_se_lleva_python() {
    let pc = Pc::new();
    let py = r"C:\Users\Ana\AppData\Local\Programs\Python\Python312";
    pc.programa("Cosa", &[("DisplayName", "Cosa"), ("UninstallString", &format!(r#""{py}\python.exe" "C:\Users\Ana\AppData\Roaming\Cosa\quitar.py""#))])
        .archivos(&[&format!(r"{py}\python.exe"), r"C:\Users\Ana\AppData\Roaming\Cosa\quitar.py"]);
    no_marca(&pc.marcado("Cosa"), r"\python312");
}

/// Sin comillas, una carpeta que existe (`...\Acme\Foo`) no es el ejecutable de `...\Acme\Foo Beta\x.exe`.
#[test]
fn una_orden_sin_comillas_no_se_corta_en_una_carpeta() {
    let pc = Pc::new();
    pc.programa("FooBeta", &[("DisplayName", "Foo Beta"), ("UninstallString", r"C:\Program Files\Acme\Foo Beta\unins000.exe /S")])
        .archivos(&[r"C:\Program Files\Acme\Foo Beta\unins000.exe", r"C:\Program Files\Acme\Foo\foo.exe", r"C:\Program Files\Acme\Otro\otro.exe"]);
    let m = pc.marcado("Foo Beta");
    marca(&m, r"c:\program files\acme\foo beta");
    no_marca(&m, r"\acme\otro");
    assert!(!m.iter().any(|x| x == r"c:\program files\acme" || x == r"c:\program files\acme\foo"), "{m:#?}");
}

/// Creative Cloud: todas sus aplicaciones se quitan con el mismo `Uninstaller.exe` de Adobe.
#[test]
fn el_desinstalador_comun_de_adobe_no_es_de_photoshop() {
    let pc = Pc::new();
    let hd = r"C:\Program Files (x86)\Common Files\Adobe\Adobe Desktop Common\HDBox";
    pc.programa("PHSP_25_0", &[("DisplayName", "Adobe Photoshop 2024"), ("Publisher", "Adobe Inc."), ("InstallLocation", r"C:\Program Files\Adobe"), ("UninstallString", &format!(r#""{hd}\Uninstaller.exe" --uninstall=1 --sapCode=PHSP"#))])
        .archivos(&[&format!(r"{hd}\Uninstaller.exe"), r"C:\Program Files\Adobe\Adobe Photoshop 2024\Photoshop.exe", r"C:\Program Files\Adobe\Adobe Photoshop 2023\Plug-ins\mio.8bf"]);
    let m = pc.marcado("Adobe Photoshop 2024");
    marca(&m, r"c:\program files\adobe\adobe photoshop 2024");
    no_marca(&m, r"\hdbox");
    no_marca(&m, "photoshop 2023");
    assert!(!m.iter().any(|x| x == r"c:\program files\adobe"), "la carpeta entera de Adobe: {m:#?}");
}

/// Autodesk quita con su instalador común (`AdODIS`).
#[test]
fn el_instalador_comun_de_autodesk_no_es_de_autocad() {
    let pc = Pc::new();
    pc.programa("ACAD", &[("DisplayName", "AutoCAD 2024 - English"), ("Publisher", "Autodesk"), ("InstallLocation", r"C:\Program Files\Autodesk\AutoCAD 2024\"), ("UninstallString", r#""C:\Program Files\Autodesk\AdODIS\V1\Installer.exe" -q -i uninstall -m "C:\ProgramData\Autodesk\ODIS\metadata\x\bundleManifest.xml""#)])
        .archivos(&[r"C:\Program Files\Autodesk\AdODIS\V1\Installer.exe", r"C:\Program Files\Autodesk\AutoCAD 2024\acad.exe"]);
    let m = pc.marcado("AutoCAD 2024 - English");
    marca(&m, "autocad 2024");
    no_marca(&m, "adodis");
}

/// Un visor añade «Editar con…» al tipo JPEG de Windows: se quita su verbo, no el tipo.
#[test]
fn un_verbo_anadido_no_se_lleva_el_tipo_de_archivo() {
    let pc = Pc::new();
    let (jpg, py) = (r"SOFTWARE\Classes\jpegfile", r"SOFTWARE\Classes\Python.File");
    pc.programa("Visor", &[("DisplayName", "Visor"), ("InstallLocation", r"C:\Program Files\Visor")])
        .archivos(&[r"C:\Program Files\Visor\visor.exe"])
        .valor(HKLM, &format!(r"{jpg}\shell\open\command"), "", r#"%SystemRoot%\System32\rundll32.exe "C:\Program Files\Windows Photo Viewer\PhotoViewer.dll", ImageView_Fullscreen %1"#)
        .valor(HKLM, &format!(r"{jpg}\shell\EditarConVisor\command"), "", r#""C:\Program Files\Visor\visor.exe" "%1""#)
        .valor(HKLM, &format!(r"{py}\shell\open\command"), "", r#""C:\Windows\py.exe" "%L""#)
        .valor(HKLM, &format!(r"{py}\shell\visor\command"), "", r#""C:\Program Files\Visor\visor.exe" "%1""#)
        .valor(HKLM, r"SOFTWARE\Classes\Visor.Doc\shell\open\command", "", r#""C:\Program Files\Visor\visor.exe" "%1""#);
    let m = pc.marcado("Visor");
    marca(&m, r"classes\jpegfile\shell\editarconvisor");
    marca(&m, r"classes\python.file\shell\visor");
    marca(&m, r"classes\visor.doc");
    for tipo in ["jpegfile", "python.file"] {
        assert!(!m.iter().any(|x| x.ends_with(&format!(r"classes\{tipo}"))), "se lleva el tipo {tipo}: {m:#?}");
    }
}

/// Un complemento instalado en la carpeta de complementos de OBS no es dueño de los demás.
#[test]
fn un_complemento_no_se_lleva_la_carpeta_de_complementos() {
    let pc = Pc::new();
    let plugins = r"C:\Program Files\obs-studio\obs-plugins\64bit";
    pc.programa("OBS", &[("DisplayName", "OBS Studio"), ("InstallLocation", r"C:\Program Files\obs-studio")])
        .programa("Fondo", &[("DisplayName", "Fondo Virtual"), ("InstallLocation", plugins), ("UninstallString", &format!(r#""{plugins}\quitar-fondo.exe""#))])
        .archivos(&[r"C:\Program Files\obs-studio\bin\64bit\obs64.exe", &format!(r"{plugins}\quitar-fondo.exe"), &format!(r"{plugins}\obs-websocket.dll")]);
    no_marca(&pc.marcado("Fondo Virtual"), r"obs-plugins");
}

/// `RegisteredApplications`: `Software\Acme\Foo` es el principio de `Software\Acme\Foo Beta`.
#[test]
fn el_registro_de_aplicaciones_de_la_beta_no_se_toca() {
    let pc = Pc::new();
    let reg = r"SOFTWARE\RegisteredApplications";
    pc.programa("Foo", &[("DisplayName", "Foo"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Foo")])
        .programa("FooBeta", &[("DisplayName", "Foo Beta"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Foo Beta")])
        .archivos(&[r"C:\Program Files\Foo\foo.exe", r"C:\Program Files\Foo Beta\foo.exe"])
        .valor(HKLM, r"SOFTWARE\Acme\Foo\Capabilities", "ApplicationName", "Foo")
        .valor(HKLM, r"SOFTWARE\Acme\Foo Beta\Capabilities", "ApplicationName", "Foo Beta")
        .valor(HKLM, reg, "Foo", r"SOFTWARE\Acme\Foo\Capabilities")
        .valor(HKLM, reg, "Foo Beta", r"SOFTWARE\Acme\Foo Beta\Capabilities");
    let m = pc.marcado("Foo");
    marca(&m, "registeredapplications → foo");
    no_marca(&m, "foo beta");
}

/// Un acceso del usuario a otro programa, con la carpeta del que se quita como carpeta de trabajo.
#[test]
fn un_acceso_a_otra_cosa_no_es_suyo_por_la_carpeta_de_trabajo() {
    let pc = Pc::new();
    pc.programa("Juego", &[("DisplayName", "Juego"), ("InstallLocation", r"C:\Program Files\Juego")])
        .archivos(&[r"C:\Program Files\Juego\juego.exe", r"C:\Program Files\Editor\editor.exe"]);
    let lnk = lnk::build(r"C:\Program Files\Editor\editor.exe", Some(r"C:\Program Files\Juego"), None, None);
    pc.fs.add_file_bytes(r"C:\Users\Ana\Desktop\Editar mapas.lnk", lnk, SystemTime::UNIX_EPOCH);
    let propio = lnk::build(r"C:\Program Files\Juego\juego.exe", None, None, None);
    pc.fs.add_file_bytes(r"C:\Users\Ana\Desktop\Juego.lnk", propio, SystemTime::UNIX_EPOCH);
    let m = pc.marcado("Juego");
    marca(&m, r"desktop\juego.lnk");
    no_marca(&m, "editar mapas");
}

/// Coincidir solo con la primera palabra no es prueba, tampoco dentro de la carpeta del fabricante.
#[test]
fn la_primera_palabra_no_basta_para_marcar() {
    let pc = Pc::new();
    pc.programa("CRD", &[("DisplayName", "Chrome Remote Desktop Host"), ("Publisher", "Google LLC"), ("InstallLocation", r"C:\Program Files (x86)\Google\Chrome Remote Desktop")])
        .archivos(&[r"C:\Program Files (x86)\Google\Chrome Remote Desktop\host.exe", r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Local State"])
        .valor(HKCU, r"Software\Google\Chrome\BLBeacon", "version", "1");
    let m = pc.marcado("Chrome Remote Desktop Host");
    no_marca(&m, r"\google\chrome\");
    assert!(!m.iter().any(|x| x.ends_with(r"\google\chrome")), "{m:#?}");
}

/// Sin el fabricante, «Amazon Photos» se queda en «Photos»: una carpeta suelta así no es prueba.
#[test]
fn una_palabra_corriente_no_basta_para_marcar() {
    let pc = Pc::new();
    pc.programa("Fotos", &[("DisplayName", "Amazon Photos"), ("Publisher", "Amazon.com, Inc."), ("InstallLocation", r"C:\Users\Ana\AppData\Local\Amazon Drive\Fotos")])
        .archivos(&[r"C:\Users\Ana\AppData\Roaming\Photos\catalogo.db", r"C:\Users\Ana\AppData\Local\Amazon\Photos\c.db"])
        .valor(HKCU, r"Software\Photos", "x", "1");
    let m = pc.marcado("Amazon Photos");
    marca(&m, r"local\amazon\photos");
    no_marca(&m, r"roaming\photos");
    no_marca(&m, r"software\photos");
}

/// Una `InstallLocation` relativa no es una carpeta: nada se le parece.
#[test]
fn una_carpeta_relativa_no_senala_nada() {
    let pc = Pc::new();
    pc.programa("Portal", &[("DisplayName", "Portal"), ("InstallLocation", "Portal")])
        .valor(HKCU, RUN, "Otro", r#""D:\Cosas\Portal\otro.exe""#);
    no_marca(&pc.marcado("Portal"), "otro");
}
