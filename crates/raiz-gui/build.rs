//! Incrusta icono, manifiesto (administrador, DPI) y datos de versión en el .exe de Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/raiz.rc");
    println!("cargo:rerun-if-changed=assets/raiz.manifest");
    println!("cargo:rerun-if-changed=assets/raiz.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/raiz.rc", embed_resource::NONE)
            .manifest_required()
            .expect("no se pudo incrustar assets/raiz.rc");
    }
}
