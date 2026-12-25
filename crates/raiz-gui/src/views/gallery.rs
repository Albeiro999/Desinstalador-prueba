//! Muestrario de plantas y letra (solo en compilaciones de desarrollo).

use egui::epaint::Mesh;
use egui::{Align2, Pos2, Shape, Ui, pos2, vec2};

use crate::garden::{Ground, Plant, Roots, Vigor};
use crate::theme::{self, Palette, Soil};

pub fn ui(ui: &mut Ui) {
    let r = ui.max_rect();
    let (p, s) = (Palette::of(ui), Soil::of(ui));
    let f = 1.0 / ui.ctx().pixels_per_point();
    let painter = ui.painter();
    painter.rect_filled(r, 0, p.bg);
    let names = ["Steam", "Firefox", "VLC", "Zoom", "Discord", "Spotify", "Hollow Grove", "7-Zip", "OBS", "Blender", "GIMP", "WinRAR"];
    let vigor = [Some(1), Some(30), Some(70), Some(110), Some(150), Some(400)];
    let col = r.width() / names.len() as f32;
    let surface = r.top() + 440.0;
    let x = |i: usize| r.left() + col * (i as f32 + 0.5);
    let ground = Ground { rect: r, surface, bounds: vec![surface + 90.0, surface + 180.0, surface + 270.0], mounds: (0..names.len()).map(x).collect(), seed: 7 };
    let mut m = Mesh::default();
    ground.paint(&mut m, &s, f);
    for (row, v) in vigor.iter().enumerate().take(4) {
        for (i, _) in names.iter().enumerate() {
            let foot: Pos2 = pos2(x(i), r.top() + 90.0 + row as f32 * 95.0);
            Plant { seed: i as u64 * 1000 + 17 + find(i as u64), vigor: Vigor::Days(*v), height: 70.0 }.paint(&mut m, foot, 0.0, 1.0, &s, f);
        }
    }
    for (i, n) in names.iter().enumerate() {
        let foot = pos2(x(i), ground.top(x(i)) + 2.0);
        let v = if i == 11 { Vigor::Stump } else { Vigor::Days(vigor[5 - i % 2]) };
        Plant { seed: i as u64 * 1000 + 17 + find(i as u64), vigor: v, height: 70.0 }.paint(&mut m, foot, 0.0, 1.0, &s, f);
        let depth = 60.0 + 20.0 * i as f32;
        Roots::new(theme::hash(n), depth, col * 0.42).paint(&mut m, foot + vec2(0.0, 34.0), 1.0, s.root, s.tip, 1.0, f);
    }
    ground.grass(&mut m, &s, f);
    painter.add(Shape::mesh(m));
    for (i, n) in names.iter().enumerate() {
        let c = pos2(x(i), ground.top(x(i)) + 20.0);
        painter.rect_filled(egui::Rect::from_center_size(c, vec2(32.0, 32.0)), 9, theme::seed_color(n, p.dark));
        painter.text(c, Align2::CENTER_CENTER, &n[..1], theme::display(17.0), egui::Color32::WHITE);
        painter.text(pos2(x(i), r.bottom() - 20.0), Align2::CENTER_CENTER, n, theme::strong(13.0), s.text);
    }
}

/// Primera semilla a partir de `i * 1000 + 17` que da la especie `i % 8`.
fn find(i: u64) -> u64 {
    (0..200).find(|d| crate::garden::Rng::new((i * 1000 + 17 + d) ^ 0xF01A).pick(8) == (i % 8) as usize).unwrap_or(0)
}
