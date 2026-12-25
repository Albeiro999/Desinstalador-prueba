#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Raíz: interfaz gráfica del desinstalador.

mod app;
mod crash;
mod garden;
mod i18n;
mod icons;
mod kit;
mod sample;
mod settings;
mod sys;
mod theme;
mod views;
mod widgets;
mod worker;

use raiz_core::Engine;

pub const LOGO_PNG: &[u8] = include_bytes!("../assets/raiz.png");

fn window_icon() -> egui::IconData {
    match image::load_from_memory_with_format(LOGO_PNG, image::ImageFormat::Png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

/// DirectX 12 por software (WARP): siempre está en Windows 10/11.
#[cfg(windows)]
fn use_software_adapter(setup: &mut eframe::egui_wgpu::WgpuSetup) {
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = setup {
        c.instance_descriptor.backends = wgpu::Backends::DX12;
        c.native_adapter_selector = Some(std::sync::Arc::new(|adapters: &[wgpu::Adapter], _surface: Option<&wgpu::Surface<'_>>| {
            adapters
                .iter()
                .find(|a| a.get_info().device_type == wgpu::DeviceType::Cpu)
                .cloned()
                .ok_or_else(|| "no hay adaptador de DirectX por software (WARP)".to_string())
        }));
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let gfx = crash::init(&args);
    crash::log(&format!(
        "Raíz {} arranca: {} {}, motor gráfico {}, argumentos {:?}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        gfx.name(),
        args
    ));

    let demo = args.iter().any(|a| a == "--demo");
    let engine = if demo {
        Engine::demo()
    } else {
        match Engine::native() {
            Ok(e) => e,
            Err(e) => {
                // Nunca se pasa al modo demo sin decirlo: se confundiría con el equipo real.
                crash::fatal(&format!("No se pudo leer la información de Windows: {e:#}"));
                return std::process::ExitCode::from(2);
            }
        }
    };
    crash::log(&format!("Motor listo ({}).", if engine.is_demo() { "demo" } else { "equipo real" }));

    let lang = i18n::Lang::resolve(settings::Settings::load().language);
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(i18n::t(lang, i18n::Key::WindowTitle))
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(window_icon()),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        options.renderer = match gfx {
            crash::Gfx::Wgpu | crash::Gfx::Software => eframe::Renderer::Wgpu,
            crash::Gfx::Glow => eframe::Renderer::Glow,
        };
        if gfx == crash::Gfx::Software {
            use_software_adapter(&mut options.wgpu_options.wgpu_setup);
        }
    }

    let result = eframe::run_native("raiz", options, Box::new(move |cc| Ok(Box::new(app::RaizApp::new(cc, engine)))));
    match result {
        Ok(()) => {
            crash::log("Raíz se cerró con normalidad.");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            let what = format!("{e}");
            crash::log(&format!("La ventana no pudo abrirse: {what}"));
            // Si fue el motor gráfico, se reintenta con OpenGL (solo vuelve si no se pudo).
            crash::relaunch_with_next_renderer(&what);
            crash::fatal(&format!(
                "No se pudo abrir la ventana ({what}).\n\nActualiza el controlador de la tarjeta gráfica o prueba a abrir Raíz con:\nraiz.exe --renderer=opengl"
            ));
            std::process::ExitCode::from(3)
        }
    }
}
