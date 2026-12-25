//! Las raíces de un programa en el equipo: una raíz por cada grupo de restos y una ramita por
//! cada cosa encontrada. Crecen mientras se busca y salen con la planta cuando se quitan.

use std::collections::HashSet;

use egui::epaint::Mesh;
use egui::{Color32, Pos2, Vec2, lerp, pos2, vec2};

use crate::garden::{Rng, Strand, disc};
use crate::i18n::Category;
use crate::theme::{Palette, Soil};

/// De izquierda a derecha: las carpetas, que son lo que más ocupa, van al centro y más hondas.
const FAN: [Category; 7] = [Category::Traces, Category::Shortcuts, Category::Startup, Category::Files, Category::Registry, Category::Types, Category::Personal];
/// Ramitas que se dibujan por grupo; las demás cuentan, pero no caben.
const MAX_TWIGS: usize = 44;
/// Lo que tarda en crecer una ramita.
const GROW_SECS: f64 = 0.55;

struct Twig {
    key: String,
    cat: usize,
    strand: Option<Strand>,
    born: f64,
}

/// Cómo se pinta una ramita.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TwigLook {
    /// Marcada para quitar.
    On,
    /// Se queda donde está.
    Off,
    /// El ratón o el teclado están encima de su fila.
    Lit,
}

pub struct RootMap {
    seed: u64,
    size: Vec2,
    mains: Vec<Strand>,
    /// Pelillos de cada raíz: solo dan textura.
    hairs: Vec<Vec<Strand>>,
    twigs: Vec<Twig>,
    keys: HashSet<String>,
    counts: [usize; FAN.len()],
}

fn quad(a: Vec2, b: Vec2, c: Vec2, t: f32) -> Vec2 {
    let (p, q) = (a + (b - a) * t, b + (c - b) * t);
    p + (q - p) * t
}

/// Raicillas finas a lo largo de una raíz, de arriba abajo.
fn fuzz(seed: u64, main: &Strand) -> Vec<Strand> {
    let mut rng = Rng::new(seed ^ 0xF0_22);
    let n = (main.len() / 11.0) as usize;
    (0..n)
        .map(|i| {
            let s = main.len() * (0.10 + 0.88 * (i as f32 + rng.unit()) / n as f32);
            let from = main.at(s);
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let mut a = main.angle_at(s) + side * rng.range(0.8, 1.35);
            let len = rng.range(7.0, 30.0) * (1.15 - s / main.len());
            let mut p = from;
            let mut pts = vec![p];
            for _ in 0..5 {
                a = a * 0.92 + rng.range(-0.25, 0.25);
                p += vec2(a.sin(), a.cos()) * (len / 5.0);
                pts.push(p);
            }
            Strand::new(pts, 1.1, 0.5, 0.0, 1.0, 3)
        })
        .collect()
}

impl RootMap {
    pub fn new(seed: u64) -> Self {
        let mut m = Self { seed, size: Vec2::ZERO, mains: Vec::new(), hairs: Vec::new(), twigs: Vec::new(), keys: HashSet::new(), counts: [0; FAN.len()] };
        m.fit(vec2(400.0, 420.0));
        m
    }

    fn slot(cat: Category) -> usize {
        FAN.iter().position(|c| *c == cat).unwrap_or(3)
    }

    /// Ajusta el dibujo al hueco de tierra (ancho y alto bajo la semilla).
    #[allow(clippy::manual_clamp)]
    pub fn fit(&mut self, size: Vec2) {
        // `max` y `min` dejan fuera también lo que no es un número.
        let size = vec2(size.x.max(120.0).min(900.0).round(), size.y.max(90.0).min(1400.0).round());
        if size == self.size {
            return;
        }
        self.size = size;
        self.mains = (0..FAN.len()).map(|i| self.main(i)).collect();
        self.hairs = self.mains.iter().enumerate().map(|(i, m)| fuzz(self.seed ^ (i as u64 + 77), m)).collect();
        let old = std::mem::take(&mut self.twigs);
        self.counts = [0; FAN.len()];
        for t in old {
            self.add_to(t.cat, t.key, t.born);
        }
    }

    fn main(&self, i: usize) -> Strand {
        let mut rng = Rng::new(self.seed ^ (0xA11 + i as u64 * 7919));
        let f = i as f32 / (FAN.len() - 1) as f32 * 2.0 - 1.0;
        let end = vec2(f * self.size.x * 0.41 + rng.range(-6.0, 6.0), self.size.y * (0.88 - 0.42 * f.abs().powf(1.25)) + rng.range(-8.0, 8.0));
        let bend = vec2(end.x * rng.range(0.14, 0.34), end.y * rng.range(0.42, 0.56));
        let n = 34;
        let (a, b) = (rng.range(0.0, 6.0), rng.range(0.0, 6.0));
        let pts = (0..=n)
            .map(|k| {
                let u = k as f32 / n as f32;
                let wiggle = ((u * 9.0 + a).sin() * 3.2 + (u * 17.0 + b).sin() * 1.4) * (u * (1.0 - u) * 4.0).sqrt();
                quad(Vec2::ZERO, bend, end, u) + vec2(wiggle, wiggle * 0.25)
            })
            .collect();
        Strand::new(pts, if i == 3 { 8.0 } else { 5.4 }, 1.2, 0.0, 1.0, 0)
    }

    /// Añade algo encontrado. `now`: segundos de la interfaz, para que crezca desde ahí.
    pub fn add(&mut self, cat: Category, key: &str, now: f64) {
        if self.keys.insert(key.to_string()) {
            self.add_to(Self::slot(cat), key.to_string(), now);
        }
    }

    fn add_to(&mut self, cat: usize, key: String, born: f64) {
        let n = self.counts[cat];
        self.counts[cat] += 1;
        let strand = (n < MAX_TWIGS).then(|| self.twig(cat, n));
        self.twigs.push(Twig { key, cat, strand, born });
    }

    /// La ramita número `n` de un grupo.
    fn twig(&self, cat: usize, n: usize) -> Strand {
        let mut rng = Rng::new(self.seed ^ ((cat as u64 + 1) << 32) ^ (n as u64 * 104_729));
        let main = &self.mains[cat];
        // Reparto de proporción áurea: cada ramita nueva cae en el hueco más grande que queda.
        let u = 0.20 + 0.78 * (0.5 + n as f32 * 0.618_034).fract();
        let s = u * main.len();
        let from = main.at(s);
        let side = if n.is_multiple_of(2) { 1.0 } else { -1.0 };
        let crowd = 1.0 / (1.0 + n as f32 * 0.025);
        let len = self.size.x.min(self.size.y) * rng.range(0.085, 0.165) * crowd;
        let mut ang = main.angle_at(s) + side * rng.range(0.75, 1.25);
        let steps = 8;
        let mut p = from;
        let mut pts = vec![p];
        for _ in 0..steps {
            ang = ang * 0.90 + rng.range(-0.22, 0.22);
            p += vec2(ang.sin(), ang.cos()) * (len / steps as f32);
            p.x = p.x.clamp(-self.size.x * 0.49, self.size.x * 0.49);
            p.y = p.y.clamp(2.0, self.size.y - 4.0);
            pts.push(p);
        }
        Strand::new(pts, lerp(3.4..=1.9, u), 0.9, 0.0, 1.0, 1)
    }

    /// Deja solo lo que cumpla `keep`: lo provisional que las reglas de seguridad descartaron, o
    /// que era de otro grupo, se va.
    pub fn retain(&mut self, keep: impl Fn(&str, Category) -> bool) {
        self.twigs.retain(|t| keep(&t.key, FAN[t.cat]));
        self.keys = self.twigs.iter().map(|t| t.key.clone()).collect();
        for c in 0..FAN.len() {
            self.counts[c] = self.twigs.iter().filter(|t| t.cat == c).count();
        }
    }

    pub fn len(&self) -> usize {
        self.counts.iter().sum()
    }

    /// ¿Queda algo creciendo?
    pub fn growing(&self, now: f64) -> bool {
        self.twigs.iter().any(|t| now - t.born < GROW_SECS)
    }

    fn grown(born: f64, now: f64) -> f32 {
        (((now - born) / GROW_SECS) as f32).clamp(0.0, 1.0)
    }

    /// Dibuja las ramitas para las que `look` da un aspecto, y las raíces de sus grupos.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, mesh: &mut Mesh, origin: Pos2, now: f64, look: &dyn Fn(&str) -> Option<TwigLook>, soil: &Soil, p: &Palette, feather: f32) {
        let looks: Vec<Option<TwigLook>> = self.twigs.iter().map(|t| look(&t.key)).collect();
        for (i, main) in self.mains.iter().enumerate() {
            let mine = || self.twigs.iter().zip(&looks).filter(|(t, l)| t.cat == i && l.is_some());
            let Some(born) = mine().map(|(t, _)| t.born).reduce(f64::min) else { continue };
            let on = mine().any(|(_, l)| *l != Some(TwigLook::Off));
            let base = if on { soil.root } else { soil.root.gamma_multiply(0.45) };
            let grow = Self::grown(born - GROW_SECS * 0.6, now);
            let hair = base.gamma_multiply(0.5);
            for (k, h) in self.hairs[i].iter().enumerate() {
                h.paint(mesh, origin, (grow - 0.9 * k as f32 / self.hairs[i].len() as f32) * 8.0, hair, hair, 1.0, feather);
            }
            main.paint(mesh, origin, grow, base, base.lerp_to_gamma(soil.tip, 0.35), 1.0, feather);
        }
        for pass in [TwigLook::Off, TwigLook::On, TwigLook::Lit] {
            for (t, _) in self.twigs.iter().zip(&looks).filter(|(_, l)| **l == Some(pass)) {
                let Some(strand) = &t.strand else { continue };
                let g = Self::grown(t.born, now);
                let (base, tip) = match pass {
                    TwigLook::Off => (soil.root.gamma_multiply(0.38), soil.root.gamma_multiply(0.38)),
                    TwigLook::On => (soil.root, soil.tip),
                    TwigLook::Lit => (p.accent, p.accent),
                };
                strand.paint(mesh, origin, g, base, tip, 1.0, feather);
                let end = origin + strand.at(strand.len() * g);
                let clear = Color32::TRANSPARENT;
                match pass {
                    TwigLook::Off => {}
                    TwigLook::On => {
                        // La punta que acaba de nacer brilla un momento.
                        let glow = (1.0 - ((now - t.born) / 1.4) as f32).clamp(0.0, 1.0);
                        if glow > 0.0 {
                            disc(mesh, end, Vec2::splat(9.0), 0.0, p.accent.gamma_multiply(0.55 * glow), clear, feather);
                        }
                        disc(mesh, end, Vec2::splat(2.3), 0.0, soil.tip, soil.tip, feather);
                    }
                    TwigLook::Lit => {
                        disc(mesh, end, Vec2::splat(15.0), 0.0, p.accent.gamma_multiply(0.55), clear, feather);
                        disc(mesh, end, Vec2::splat(4.2), 0.0, p.accent, p.accent, feather);
                    }
                }
            }
        }
    }

    /// Lo que hay bajo el ratón (a menos de 13 puntos de una punta).
    pub fn at(&self, origin: Pos2, pos: Pos2) -> Option<&str> {
        self.twigs
            .iter()
            .filter_map(|t| Some(((origin + t.strand.as_ref()?.tip()).distance(pos), t)))
            .filter(|(d, _)| *d < 13.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, t)| t.key.as_str())
    }

    /// Dónde poner el nombre de cada grupo, y cuántas cosas tiene.
    pub fn labels(&self, origin: Pos2) -> Vec<(Category, usize, Pos2)> {
        FAN.iter()
            .enumerate()
            .filter(|(i, _)| self.counts[*i] > 0)
            .map(|(i, c)| (*c, self.counts[i], origin + self.mains[i].tip() + vec2(0.0, 13.0)))
            .collect()
    }
}

/// Un puñado de tierra que cae al arrancar la planta. `t`: segundos desde el tirón.
pub fn crumbs(mesh: &mut Mesh, foot: Pos2, seed: u64, t: f32, soil: &Soil, feather: f32) {
    if !(0.0..1.3).contains(&t) {
        return;
    }
    let mut rng = Rng::new(seed ^ 0xC2B);
    for _ in 0..34 {
        let (vx, vy) = (rng.range(-70.0, 70.0), rng.range(-150.0, -30.0));
        let start = rng.range(0.0, 0.35);
        let r = rng.range(1.2, 3.6);
        let u = t - start;
        if u <= 0.0 {
            continue;
        }
        let y = vy * u + 330.0 * u * u;
        if y > 12.0 {
            continue;
        }
        let c = soil.layers[rng.pick(3)];
        disc(mesh, pos2(foot.x + rng.range(-16.0, 16.0) + vx * u, foot.y + y), Vec2::splat(r), 0.0, c, c, feather);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crece_dentro_de_su_hueco_y_se_ajusta() {
        let (soil, p) = (Soil::get(true), Palette::get(true));
        let mut m = RootMap::new(42);
        for (i, cat) in FAN.iter().cycle().take(400).enumerate() {
            m.add(*cat, &format!("cosa {i}"), i as f64 * 0.01);
            m.add(*cat, &format!("cosa {i}"), 99.0);
        }
        assert_eq!(m.len(), 400);
        for size in [vec2(400.0, 420.0), vec2(150.0, 100.0), vec2(700.0, 900.0), vec2(0.0, 0.0), vec2(f32::NAN, 100.0)] {
            m.fit(size);
            assert_eq!(m.len(), 400);
            for t in &m.twigs {
                assert!(t.strand.iter().flat_map(|s| &s.pts).all(|q| q.x.abs() <= m.size.x && q.y <= m.size.y && q.y > -20.0), "{size:?}");
            }
            for now in [0.0, 2.0, 100.0] {
                let mut mesh = Mesh::default();
                m.paint(&mut mesh, pos2(10.0, 10.0), now, &|k| Some(if k.ends_with('3') { TwigLook::Lit } else if k.ends_with('5') { TwigLook::Off } else { TwigLook::On }), &soil, &p, 1.0);
                assert!(mesh.is_valid() && mesh.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()));
            }
        }
        m.retain(|k, _| k == "cosa 3" || k == "cosa 4");
        assert_eq!(m.len(), 2);
        assert_eq!(m.labels(Pos2::ZERO).len(), 2);
    }

    #[test]
    fn encuentra_la_punta_bajo_el_raton() {
        let mut m = RootMap::new(7);
        m.add(Category::Files, r"C:\a", 0.0);
        let tip = pos2(50.0, 60.0) + m.twigs[0].strand.as_ref().unwrap().tip();
        assert_eq!(m.at(pos2(50.0, 60.0), tip + vec2(3.0, 2.0)), Some(r"C:\a"));
        assert_eq!(m.at(pos2(50.0, 60.0), tip + vec2(90.0, 90.0)), None);
    }
}
