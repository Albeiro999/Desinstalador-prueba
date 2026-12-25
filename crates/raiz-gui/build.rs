// Incrusta icono, manifiesto y datos de versión en los .exe de Windows.
// raiz-cli/build.rs incluye este mismo archivo: lo que cambia sale del nombre del paquete.

use std::path::Path;

fn main() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let assets = Path::new(&var("CARGO_MANIFEST_DIR")).join("../raiz-gui/assets");
    for file in ["raiz.rc", "raiz.manifest", "raiz.ico", "../build.rs"] {
        println!("cargo:rerun-if-changed={}", assets.join(file).display());
    }
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    // raiz-cli no pide administrador: la consola desde la que se llama se quedaría sin su salida.
    let (name, assembly, description, level) = if var("CARGO_PKG_NAME") == "raiz-cli" {
        ("raiz-cli", "Raiz.Cli", "Raíz — Desinstalador (consola)", "asInvoker")
    } else {
        ("raiz", "Raiz.Uninstaller", "Raíz — Desinstalador", "requireAdministrator")
    };
    let out = var("OUT_DIR");
    let out = Path::new(&out);
    let (major, minor, patch) = (var("CARGO_PKG_VERSION_MAJOR"), var("CARGO_PKG_VERSION_MINOR"), var("CARGO_PKG_VERSION_PATCH"));
    // En una cadena de .rc la barra invertida se escribe doble.
    let rc_path = |path: &Path| path.display().to_string().replace('\\', r"\\");
    let fill = |template: &str| {
        std::fs::read_to_string(assets.join(template)).map(|text| {
            text.replace("@NAME@", name)
                .replace("@ASSEMBLY@", assembly)
                .replace("@DESCRIPTION@", description)
                .replace("@LEVEL@", level)
                .replace("@VERSION@", &var("CARGO_PKG_VERSION"))
                .replace("@VERSION4@", &format!("{major}.{minor}.{patch}.0"))
                .replace("@VERSION_RC@", &format!("{major},{minor},{patch},0"))
                .replace("@ICON@", &rc_path(&assets.join("raiz.ico")))
                .replace("@MANIFEST@", &rc_path(&out.join("raiz.manifest")))
        })
    };
    for file in ["raiz.manifest", "raiz.rc"] {
        fill(file).and_then(|text| std::fs::write(out.join(file), text)).expect("no se pudo generar el recurso de Windows");
    }
    embed_resource::compile(out.join("raiz.rc"), embed_resource::NONE).manifest_required().expect("no se pudo incrustar raiz.rc");
}
