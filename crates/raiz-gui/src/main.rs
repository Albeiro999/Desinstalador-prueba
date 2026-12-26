#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Raíz: interfaz gráfica del desinstalador.

#[cfg(test)]
mod a11y;
mod app;
mod crash;
mod diary;
#[cfg(windows)]
mod dropfiles;
mod garden;
mod i18n;
mod icons;
mod instance;
mod kit;
mod rootmap;
mod settings;
mod sys;
mod theme;
mod views;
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

/// DirectX 12 y nada más: no se cargan otros controladores, ni DLL que Windows no traiga, ni lo que
/// digan las variables de entorno. `software` usa WARP, que siempre está en Windows 10/11.
#[cfg(windows)]
fn use_directx(setup: &mut eframe::egui_wgpu::WgpuSetup, software: bool) {
    let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = setup else { return };
    c.instance_descriptor.backends = wgpu::Backends::DX12;
    c.instance_descriptor.flags = wgpu::InstanceFlags::from_build_config();
    c.instance_descriptor.backend_options = wgpu::BackendOptions {
        dx12: wgpu::Dx12BackendOptions { shader_compiler: wgpu::Dx12Compiler::Fxc, ..Default::default() },
        ..Default::default()
    };
    // La tarjeta en la que está la pantalla: despertar otra más potente solo gasta.
    c.power_preference = wgpu::PowerPreference::None;
    // Reservar memoria a medida que hace falta: de serie se apartan casi 200 MB para una ventana.
    let base = c.device_descriptor.clone();
    c.device_descriptor = std::sync::Arc::new(move |a| wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..base(a) });
    if software {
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
    raiz_core::sys::harden();
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args: Vec<String> = raw.iter().map(|a| a.to_string_lossy().into_owned()).collect();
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
    let target = instance::target(&raw);
    if !demo && crash::smoke_test().is_none() && !instance::start(target.as_deref()) {
        crash::log("Ya había una Raíz abierta: se encarga ella.");
        return std::process::ExitCode::SUCCESS;
    }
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

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Raíz")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([900.0, 620.0])
            .with_icon(window_icon()),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        options.renderer = match gfx {
            crash::Gfx::Wgpu | crash::Gfx::Software => eframe::Renderer::Wgpu,
            crash::Gfx::Glow => eframe::Renderer::Glow,
        };
        use_directx(&mut options.wgpu_options.wgpu_setup, gfx == crash::Gfx::Software);
    }

    let result = eframe::run_native("raiz", options, Box::new(move |cc| Ok(Box::new(app::RaizApp::new(cc, engine, target)))));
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
