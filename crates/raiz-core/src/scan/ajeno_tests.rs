//! «Lo que no es suyo»: equipos simulados con programas reales en los que nada de otro programa,
//! de Windows o del usuario puede quedar marcado solo.

use std::sync::Arc;
use std::time::SystemTime;

use crate::engine::Engine;
use crate::lnk;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::*;
use crate::platform::{FileSystem, KnownDirs, Platform, RegValue, Registry};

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

    fn motor(&self) -> Engine {
        let dirs = KnownDirs::standard("Ana");
        Engine::new(Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true })
    }

    /// Lo que Raíz encuentra al quitar `nombre` sin su desinstalador.
    fn informe(&self, nombre: &str) -> ScanReport {
        let e = self.motor();
        let prog = e.programs().into_iter().find(|p| p.name == nombre).expect("instalado");
        let anchors = e.prepare(&prog);
        e.scan(&prog, &anchors, ScanMode::Forced, &|_| {})
    }

    /// Lo que Raíz marca solo.
    fn marcado(&self, nombre: &str) -> Vec<String> {
        let r = self.informe(nombre);
        // Las «si queda vacía» no se llevan nada de nadie.
        let takes = |i: &&Leftover| i.selected && !matches!(i.target, Target::DirIfEmpty { .. } | Target::KeyIfEmpty { .. });
        r.items.iter().filter(takes).map(|i| i.location().to_lowercase()).collect()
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

/// Los iconos de los juegos son `.url`. Cada uno se va con el suyo, y las webs del usuario se quedan.
#[test]
fn el_icono_de_un_juego_se_va_con_su_juego() {
    let pc = Pc::new();
    let steam = r"C:\Program Files (x86)\Steam";
    let juego = |id: &str, nombre: &str| {
        pc.programa(&format!("Steam App {id}"), &[("DisplayName", nombre), ("InstallLocation", &format!(r"{steam}\steamapps\common\{nombre}")), ("UninstallString", &format!(r#""{steam}\steam.exe" steam://uninstall/{id}"#))])
            .archivos(&[&format!(r"{steam}\steamapps\common\{nombre}\juego.exe")]);
    };
    juego("730", "Disparos");
    juego("440", "Sombreros");
    pc.programa("Steam", &[("DisplayName", "Steam"), ("DisplayIcon", &format!(r"{steam}\uninstall.exe")), ("UninstallString", &format!(r"{steam}\uninstall.exe"))]).archivos(&[&format!(r"{steam}\steam.exe"), &format!(r"{steam}\uninstall.exe")]);
    let icono = |nombre: &str, url: &str, dibujo: &str| {
        pc.fs.add_file_bytes(&format!(r"C:\Users\Ana\Desktop\{nombre}.url"), format!("[InternetShortcut]\r\nURL={url}\r\nIconFile={dibujo}\r\n").into_bytes(), SystemTime::UNIX_EPOCH);
    };
    let dibujo = format!(r"{steam}\steam\games\a.ico");
    icono("Disparos", "steam://rungameid/730", &dibujo);
    icono("Sombreros", "steam://rungameid/440", &dibujo);
    icono("Viejo", "steam://rungameid/99", &dibujo);
    icono("Guía", "https://example.com/guia", &format!(r"{steam}\steamapps\common\Disparos\juego.exe"));
    icono("Épico", "com.epicgames.launcher://apps/x?action=launch", &format!(r"{steam}\steamapps\common\Sombreros\juego.exe"));
    let m = pc.marcado("Disparos");
    marca(&m, r"\desktop\disparos.url");
    for ajeno in ["sombreros.url", "viejo.url", "guía.url", "épico.url"] {
        no_marca(&m, ajeno);
    }
    // Se quita de verdad, y vuelve si se devuelve.
    let e = pc.motor();
    let prog = e.programs().into_iter().find(|p| p.name == "Disparos").unwrap();
    let suyo = r"C:\Users\Ana\Desktop\Disparos.url";
    let rec = e.execute(&prog, &pc.informe("Disparos"), &crate::engine::ExecuteOptions { permanent: false, forced: true }).unwrap();
    assert!(!pc.fs.exists(suyo) && pc.fs.exists(r"C:\Users\Ana\Desktop\Viejo.url"));
    e.restore(&rec.id).unwrap();
    assert!(pc.fs.exists(suyo));
    let m = pc.marcado("Sombreros");
    marca(&m, r"\desktop\sombreros.url");
    marca(&m, r"\desktop\épico.url");
    no_marca(&m, "disparos.url");
    // Sin Steam no se abre ninguno, pero los de los juegos que siguen en la lista son suyos.
    let m = pc.marcado("Steam");
    for ajeno in ["disparos.url", "sombreros.url", "guía.url"] {
        no_marca(&m, ajeno);
    }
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

/// El desinstalador que usan varios programas se queda mientras lo use alguno, aunque el que se
/// quita no diga dónde está instalado o se llame como su carpeta.
#[test]
fn el_desinstalador_que_usan_otros_se_queda() {
    let odis = r#""C:\Program Files\Autodesk\AdODIS\V1\Installer.exe" -q -i uninstall -m "C:\ProgramData\Autodesk\ODIS\metadata\"#;
    let pc = Pc::new();
    pc.programa("ACAD", &[("DisplayName", "AutoCAD 2024 - English"), ("Publisher", "Autodesk"), ("InstallLocation", r"C:\Program Files\Autodesk\AutoCAD 2024\"), ("UninstallString", &format!(r#"{odis}x\bundleManifest.xml""#))])
        .programa("LIC", &[("DisplayName", "Autodesk Identity Manager"), ("Publisher", "Autodesk"), ("UninstallString", &format!(r#"{odis}y\bundleManifest.xml""#))])
        .archivos(&[r"C:\Program Files\Autodesk\AdODIS\V1\Installer.exe", r"C:\Program Files\Autodesk\AutoCAD 2024\acad.exe"]);
    no_marca(&pc.marcado("Autodesk Identity Manager"), "adodis");

    let blizzard = |uid: &str| format!(r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --lang=esES --uid={uid}"#);
    let solo = Pc::new();
    solo.programa("Battle.net", &[("DisplayName", "Battle.net"), ("Publisher", "Blizzard Entertainment"), ("InstallLocation", r"C:\Program Files (x86)\Battle.net"), ("UninstallString", &blizzard("battle.net"))])
        .archivos(&[r"C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe", r"C:\Program Files (x86)\Battle.net\Battle.net.exe", r"C:\Program Files (x86)\World of Warcraft\Wow.exe"]);
    marca(&solo.marcado("Battle.net"), r"c:\programdata\battle.net");
    solo.programa("WoW", &[("DisplayName", "World of Warcraft"), ("Publisher", "Blizzard Entertainment"), ("InstallLocation", r"C:\Program Files (x86)\World of Warcraft"), ("UninstallString", &blizzard("wow"))]);
    let m = solo.marcado("Battle.net");
    marca(&m, r"c:\program files (x86)\battle.net");
    no_marca(&m, r"programdata\battle.net");
    no_marca(&solo.marcado("World of Warcraft"), r"programdata\battle.net");
}

/// VALORANT se desinstala con lo que hay en la carpeta de Riot Client: esa carpeta se queda, y lo
/// que se queda no se ha liberado.
#[test]
fn lo_que_se_queda_no_cuenta_como_liberado() {
    let (pc, riot) = (Pc::new(), r"C:\Riot Games\Riot Client");
    pc.programa("Riot", &[("DisplayName", "Riot Client"), ("InstallLocation", riot), ("UninstallString", &format!(r#""{riot}\quitar.exe""#))])
        .programa("VALORANT", &[("DisplayName", "VALORANT"), ("InstallLocation", r"C:\Riot Games\VALORANT\live"), ("UninstallString", &format!(r#""{riot}\RiotClientServices.exe" --uninstall-product=valorant"#))])
        .archivos(&[r"C:\Riot Games\Riot Client\quitar.exe", r"C:\Riot Games\Riot Client\RiotClientServices.exe", r"C:\Riot Games\Riot Client\datos.bin", r"C:\Riot Games\VALORANT\live\VALORANT.exe"]);
    let e = pc.motor();
    let prog = e.programs().into_iter().find(|p| p.name == "Riot Client").unwrap();
    let before = e.prepare(&prog);
    pc.reg.delete_key_tree(HKLM, &format!(r"{UNINSTALL}\Riot")).unwrap();
    let freed = || e.scan(&prog, &before, ScanMode::AfterUninstall, &|_| {}).uninstaller_bytes;
    assert_eq!((before.size_before, freed()), (30, 0));
    pc.fs.remove_file(r"C:\Riot Games\Riot Client\datos.bin").unwrap();
    assert_eq!(freed(), 10);
}

/// La consola de sonido de la Store no es dueña de la carpeta del controlador, que viene de fábrica
/// y no sale en la lista de programas.
#[test]
fn una_app_de_la_store_no_se_lleva_lo_de_su_fabricante() {
    let pc = Pc::new();
    pc.valor(HKLM, r"SOFTWARE\Dolby\DAX", "Ruta", r"C:\Program Files\Dolby\DAX.exe")
        .archivos(&[r"C:\Program Files\Realtek\Audio\RtkAudUService64.exe", r"C:\Program Files\Dolby\DAX.exe", r"C:\Users\Ana\AppData\Roaming\Realtek Audio Console\ajustes.ini"]);
    let app = |name: &str, publisher: Option<&str>| Program {
        id: format!("store:{name}"),
        name: name.into(),
        publisher: publisher.map(Into::into),
        source: ProgramSource::Store,
        store: Some(StoreInfo { full_name: format!("{name}_1.0_x64__abc"), family_name: format!("{name}_abc") }),
        ..Default::default()
    };
    let e = pc.motor();
    let found = |prog: &Program| {
        let r = e.scan(prog, &e.prepare(prog), ScanMode::Forced, &|_| {});
        r.items.iter().filter(|i| i.confidence >= Confidence::Medium && !matches!(i.target, Target::DirIfEmpty { .. } | Target::KeyIfEmpty { .. })).map(|i| i.location().to_lowercase()).collect::<Vec<_>>()
    };
    for who in [Some("Realtek Semiconductor Corp."), None] {
        assert_eq!(found(&app("Realtek Audio Console", who)), [r"c:\users\ana\appdata\roaming\realtek audio console"], "{who:?}");
        assert!(found(&app("Dolby Access", who.map(|_| "Dolby Laboratories"))).is_empty(), "{who:?}");
    }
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

/// `RegisteredApplications`: `Software\Acme\Foo` es el principio de `Software\Acme\Foo Beta` (aquí
/// una beta portátil, sin entrada de desinstalación).
#[test]
fn el_registro_de_aplicaciones_de_la_beta_no_se_toca() {
    let pc = Pc::new();
    let reg = r"SOFTWARE\RegisteredApplications";
    pc.programa("Foo", &[("DisplayName", "Foo"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Foo")])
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

/// Muchos VST dicen que están en la carpeta común de VST: dentro están los de todos.
#[test]
fn un_vst_no_se_lleva_la_carpeta_de_vst() {
    let pc = Pc::new();
    let vst = r"C:\Program Files\Common Files\VST3";
    pc.programa("Eco", &[("DisplayName", "Eco Delay"), ("InstallLocation", vst)])
        .archivos(&[&format!(r"{vst}\eco.vst3"), &format!(r"{vst}\otro-sinte.vst3")]);
    no_marca(&pc.marcado("Eco Delay"), "vst3");
}

/// Java 8 y 17 registran la misma biblioteca de tipos, una versión cada uno.
#[test]
fn una_biblioteca_de_tipos_compartida_no_se_borra_entera() {
    let pc = Pc::new();
    let tlb = r"SOFTWARE\Classes\TypeLib\{5852F5E0-8BF4-11D4-A245-0080C6F74284}";
    pc.programa("J8", &[("DisplayName", "Java 8 Update 401"), ("InstallLocation", r"C:\Program Files\Java\jre-1.8")])
        .programa("J17", &[("DisplayName", "Java(TM) SE Development Kit 17.0.10"), ("InstallLocation", r"C:\Program Files\Java\jdk-17")])
        .archivos(&[r"C:\Program Files\Java\jre-1.8\bin\wsdetect.dll", r"C:\Program Files\Java\jdk-17\bin\wsdetect.dll"])
        .valor(HKLM, &format!(r"{tlb}\1.0\0\win64"), "", r"C:\Program Files\Java\jre-1.8\bin\wsdetect.dll")
        .valor(HKLM, &format!(r"{tlb}\2.0\0\win64"), "", r"C:\Program Files\Java\jdk-17\bin\wsdetect.dll");
    no_marca(&pc.marcado("Java 8 Update 401"), "typelib");
}

/// El `Path` de la entrada `App Paths` de otro programa pasa por la carpeta del que se quita.
#[test]
fn el_app_paths_de_otro_no_se_borra_por_su_variable_path() {
    let pc = Pc::new();
    let app = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\editor.exe";
    pc.programa("Git", &[("DisplayName", "Git"), ("InstallLocation", r"C:\Program Files\Git")])
        .archivos(&[r"C:\Program Files\Git\cmd\git.exe", r"C:\Program Files\Editor\editor.exe"])
        .valor(HKLM, app, "", r"C:\Program Files\Editor\editor.exe")
        .valor(HKLM, app, "Path", r"C:\Program Files\Editor;C:\Program Files\Git\cmd");
    no_marca(&pc.marcado("Git"), "editor.exe");
}

/// Una clave común del fabricante que apunta a dos de sus programas no es de ninguno.
#[test]
fn una_clave_comun_del_fabricante_no_es_de_un_producto() {
    let pc = Pc::new();
    pc.programa("Editor", &[("DisplayName", "Acme Editor"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Acme\Editor")])
        .programa("Visor", &[("DisplayName", "Acme Visor"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Acme\Visor")])
        .archivos(&[r"C:\Program Files\Acme\Editor\e.exe", r"C:\Program Files\Acme\Visor\v.exe"])
        .valor(HKLM, r"SOFTWARE\Acme\Comun", "Editor", r"C:\Program Files\Acme\Editor")
        .valor(HKLM, r"SOFTWARE\Acme\Comun", "Visor", r"C:\Program Files\Acme\Visor");
    no_marca(&pc.marcado("Acme Editor"), r"acme\comun");
}

/// Los restos de una versión anterior que ya no está no son de la de ahora.
#[test]
fn la_carpeta_de_otra_version_no_se_marca() {
    let pc = Pc::new();
    pc.programa("Blender", &[("DisplayName", "Blender 4.1"), ("InstallLocation", r"C:\Program Files\Blender Foundation\Blender 4.1")])
        .archivos(&[r"C:\Program Files\Blender Foundation\Blender 4.1\blender.exe", r"C:\ProgramData\Blender 3.6\mio.blend1"]);
    no_marca(&pc.marcado("Blender 4.1"), "3.6");
}

/// 32 y 64 bits con el mismo nombre y versión pero en carpetas distintas son dos instalaciones:
/// si la de 32 desaparece de la lista, sus carpetas parecen restos de la otra.
#[test]
fn dos_arquitecturas_con_el_mismo_nombre_salen_las_dos() {
    let pc = Pc::new();
    let wow = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Codec32";
    pc.programa("Codec64", &[("DisplayName", "Codec"), ("DisplayVersion", "1.0"), ("InstallLocation", r"C:\Program Files\Codec")])
        .valor(HKLM, wow, "DisplayName", "Codec")
        .valor(HKLM, wow, "DisplayVersion", "1.0")
        .valor(HKLM, wow, "InstallLocation", r"C:\Program Files (x86)\Codec")
        .archivos(&[r"C:\Program Files\Codec\c.dll", r"C:\Program Files (x86)\Codec\c.dll"]);
    // Se quita una de las dos: las carpetas de la otra no van con ella.
    let m = pc.marcado("Codec");
    assert!(m.contains(&r"c:\program files\codec".to_string()) != m.contains(&r"c:\program files (x86)\codec".to_string()), "{m:#?}");
}

/// Con la beta instalada al lado, lo de la normal se quita entero; y si la beta no tiene nada con su
/// nombre, puede que sean la misma carpeta: se queda.
#[test]
fn con_la_beta_instalada_se_quita_lo_de_la_normal_y_nada_de_la_beta() {
    let roaming = r"C:\Users\Ana\AppData\Roaming\Acme";
    let pc = |con_lo_suyo: bool| {
        let pc = Pc::new();
        pc.programa("Navegador", &[("DisplayName", "Acme Navegador"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Acme\Navegador")])
            .programa("NavegadorBeta", &[("DisplayName", "Acme Navegador Beta"), ("Publisher", "Acme"), ("InstallLocation", r"C:\Program Files\Acme\Navegador Beta")])
            .valor(HKCU, r"Software\Acme\Navegador", "Tema", "oscuro")
            .archivos(&[r"C:\Program Files\Acme\Navegador\n.exe", r"C:\Program Files\Acme\Navegador Beta\n.exe", &format!(r"{roaming}\Navegador\perfil.db")]);
        if con_lo_suyo {
            pc.valor(HKCU, r"Software\Acme\Navegador Beta", "Tema", "claro").archivos(&[&format!(r"{roaming}\Navegador Beta\perfil.db")]);
        }
        pc
    };
    let m = pc(true).marcado("Acme Navegador");
    marca(&m, r"roaming\acme\navegador");
    marca(&m, r"hkcu\software\acme\navegador");
    no_marca(&m, "beta");
    let m = pc(true).marcado("Acme Navegador Beta");
    marca(&m, r"roaming\acme\navegador beta");
    assert!(m.iter().all(|x| !x.contains(r"acme\navegador") || x.contains("beta")), "{m:#?}");
    // Sin nada con su nombre, la beta usa la misma carpeta (o no se sabe).
    let m = pc(false).marcado("Acme Navegador");
    no_marca(&m, r"roaming\acme");
    no_marca(&m, r"hkcu\software\acme");
}

/// Crearse a la misma hora es poca prueba: a los 9 minutos lo pudo crear cualquiera, y lo de Windows ni se enseña.
#[test]
fn coincidir_en_la_hora_es_poca_prueba() {
    let pc = Pc::new();
    let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    pc.programa("Cosa", &[("DisplayName", "Cosa Fina"), ("InstallLocation", r"C:\Program Files\Cosa Fina")]);
    for (dir, after) in [(r"C:\Program Files\Cosa Fina", 0), (r"C:\ProgramData\Lumbrera", 40), (r"C:\ProgramData\Gestoria", 540), (r"C:\Users\Ana\AppData\Local\D3DSCache", 5), (r"C:\ProgramData\Tardona", 700)] {
        pc.fs.add_dir(dir, t + std::time::Duration::from_secs(after));
    }
    let r = pc.informe("Cosa Fina");
    let conf = |name: &str| r.items.iter().find(|i| i.location().ends_with(name)).map(|i| (i.confidence, i.selected));
    assert_eq!(conf("Lumbrera"), Some((Confidence::Medium, false)));
    assert_eq!(conf("Gestoria"), Some((Confidence::Low, false)));
    assert_eq!(conf("D3DSCache"), None);
    assert_eq!(conf("Tardona"), None);
}

/// Un editor de vídeo deja junto a tus proyectos una caché que pueden ser gigas: lo tuyo se queda y
/// la caché se va aparte. La que no vale la pena no añade una línea más.
#[test]
fn lo_tuyo_se_queda_y_su_cache_se_va() {
    let pc = Pc::new();
    let data = r"C:\Users\Ana\AppData\Local\CapCut";
    pc.programa("CapCut", &[("DisplayName", "CapCut"), ("Publisher", "Bytedance Pte. Ltd."), ("InstallLocation", r"C:\Program Files\CapCut")]);
    for (file, mb) in [(r"User Data\Projects\com.lveditor.draft\Boda\draft_content.json", 2), (r"User Data\Cache\effect\uno.bin", 900), (r"User Data\Log\Cache\dos.bin", 1)] {
        pc.fs.add_file(&format!(r"{data}\{file}"), mb << 20, SystemTime::UNIX_EPOCH);
    }
    pc.archivos(&[r"C:\Program Files\CapCut\CapCut.exe"]);
    let r = pc.informe("CapCut");
    let seen: Vec<(String, u64, Option<Personal>, bool)> = r.items.iter().filter(|i| i.location().starts_with(data)).map(|i| (i.location(), i.size >> 20, i.personal, i.selected)).collect();
    assert_eq!(seen, [(data.to_string(), 3, Some(Personal::Documents), false), (format!(r"{data}\User Data\Cache"), 900, None, true)]);
    // En la carpeta que se queda no falta nada más.
    let e = pc.motor();
    let prog = e.programs().remove(0);
    e.execute(&prog, &r, &crate::engine::ExecuteOptions { permanent: false, forced: true }).unwrap();
    let left = |f: &str| pc.fs.stat(&format!(r"{data}\{f}")).is_some();
    assert!(left(r"User Data\Projects\com.lveditor.draft\Boda\draft_content.json") && left(r"User Data\Log\Cache\dos.bin") && !left(r"User Data\Cache"));
}
