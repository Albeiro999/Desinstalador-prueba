//! Las páginas de la aplicación. Cada una guarda su propio estado.

pub mod batch;
pub mod cleanup;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod history;
pub mod home;
pub mod programs;
pub mod review;
pub mod settings;
pub mod startup;
pub mod wizard;

use egui::{Align2, Sense, Ui, pos2, vec2};

use crate::i18n::{self, Lang};
use crate::theme::{self, Palette};
use crate::{icons, kit};

/// Lo que no se pudo quitar, y por qué.
fn failures(ui: &mut Ui, lang: Lang, failed: &[(&str, &str)]) {
    const SHOWN: usize = 40;
    if failed.is_empty() {
        return;
    }
    let p = Palette::of(ui);
    kit::notice(ui, icons::WARNING, p.warn, &lang.count(failed.len(), ("cosa no se pudo quitar:", "cosas no se pudieron quitar:"), ("thing could not be removed:", "things could not be removed:")));
    for (place, why) in failed.iter().take(SHOWN) {
        let w = ui.available_width() - 12.0;
        let (r, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
        let why = i18n::reason(lang, why);
        kit::read(ui, r, ("fallo", *place), format!("{place}: {why}"));
        kit::paint_path(ui.painter(), pos2(r.left() + 12.0, r.top() + 9.0), Align2::LEFT_CENTER, place, 12.0, p.text, w - 16.0);
        kit::text_fit(ui.painter(), pos2(r.left() + 12.0, r.top() + 28.0), Align2::LEFT_CENTER, &why, theme::body(13.0), p.dim, w - 16.0);
    }
    if failed.len() > SHOWN {
        kit::dim(ui, lang.fill("y {} más", "and {} more", &[&lang.number((failed.len() - SHOWN) as u64)]));
    }
}
