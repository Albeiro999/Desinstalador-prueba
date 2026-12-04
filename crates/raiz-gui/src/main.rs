#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Raíz: interfaz gráfica del desinstalador.

mod app;
mod i18n;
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

fn main() -> eframe::Result {
    let demo = std::env::args().skip(1).any(|a| a == "--demo");
    let engine = if demo { Engine::demo() } else { Engine::native().unwrap_or_else(|_| Engine::demo()) };

    let lang = i18n::Lang::resolve(settings::Settings::load().language);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(i18n::t(lang, i18n::Key::WindowTitle))
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native("raiz", options, Box::new(move |cc| Ok(Box::new(app::RaizApp::new(cc, engine)))))
}
