//! Raíces, plantas y tierra.
//!
//! Todo sale de una semilla (la huella del nombre), así que cada programa tiene siempre el
//! mismo dibujo. Una raíz, un tallo y una hoja son lo mismo: una cinta de ancho variable.
//! Las mallas llevan su propio suavizado de bordes porque epaint solo suaviza sus formas.

use std::sync::Arc;

use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Pos2, Rect, Vec2, lerp, pos2, vec2};

use crate::theme::Soil;

/// Números repetibles (splitmix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// De 0 a 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    pub fn pick(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() >> 33) as usize % n }
    }

    fn sign(&mut self) -> f32 {
        if self.next() & (1 << 40) == 0 { -1.0 } else { 1.0 }
    }
}

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn rot(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Dirección a partir del ángulo con la vertical hacia abajo (0 = abajo, + = derecha).
fn down(a: f32) -> Vec2 {
    vec2(a.sin(), a.cos())
}

// ================================================================== Cintas

/// Cinta de un color con semiancho `half[i]` en cada punto y bordes suavizados.
pub fn ribbon(mesh: &mut Mesh, pts: &[Pos2], half: impl Fn(usize) -> f32, color: impl Fn(usize) -> Color32, feather: f32) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    let f = feather * 0.5;
    for i in 0..n {
        let t = (pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)]).normalized();
        let normal = vec2(-t.y, t.x);
        let h = half(i).max(0.0);
        // Más fino que un píxel: mismo ancho, menos opaco.
        let c = color(i).gamma_multiply((h / f).min(1.0));
        let (inner, outer) = ((h - f).max(0.0), h.max(f) + f);
        for (d, col) in [(outer, Color32::TRANSPARENT), (inner, c), (-inner, c), (-outer, Color32::TRANSPARENT)] {
            mesh.vertices.push(Vertex::untextured(pts[i] + normal * d, col));
        }
    }
    for i in 0..n as u32 - 1 {
        let (a, b) = (base + i * 4, base + i * 4 + 4);
        for k in 0..3 {
            mesh.indices.extend_from_slice(&[a + k, a + k + 1, b + k, b + k, a + k + 1, b + k + 1]);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Leaf {
    pub len: f32,
    pub width: f32,
    /// Curvatura: + gira hacia la derecha de la dirección.
    pub bend: f32,
    pub light: Color32,
    pub shade: Color32,
    /// Ancha en la base (pitas, tulipanes) en vez de en el centro.
    pub blade: bool,
}

/// Hoja en dos tonos, partida por el nervio.
pub fn leaf(mesh: &mut Mesh, root: Pos2, dir: Vec2, l: Leaf, feather: f32) {
    if l.len < 1.0 || l.width < 0.3 {
        return;
    }
    let n = ((l.len / 5.0) as usize).clamp(4, 12);
    let perp = vec2(-dir.y, dir.x);
    let base = mesh.vertices.len() as u32;
    let f = feather * 0.5;
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let c = root + dir * (l.len * u) + perp * (l.bend * l.len * u * u);
        let t = (dir + perp * (2.0 * l.bend * u)).normalized();
        let normal = vec2(-t.y, t.x);
        let profile = if l.blade {
            (1.0 - u).powf(0.75) * (0.62 + 0.38 * (std::f32::consts::PI * u.min(0.5)).sin())
        } else {
            (std::f32::consts::PI * u.powf(0.78)).sin().max(0.0)
        };
        let h = l.width * 0.5 * profile;
        let a = (h / f).min(1.0);
        let (inner, outer) = ((h - f).max(0.0), h.max(f) + f);
        let (li, sh) = (l.light.gamma_multiply(a), l.shade.gamma_multiply(a));
        for (d, col) in [(outer, Color32::TRANSPARENT), (inner, li), (0.0, li), (0.0, sh), (-inner, sh), (-outer, Color32::TRANSPARENT)] {
            mesh.vertices.push(Vertex::untextured(c + normal * d, col));
        }
    }
    for i in 0..n as u32 {
        let (a, b) = (base + i * 6, base + i * 6 + 6);
        for k in [0, 1, 3, 4] {
            mesh.indices.extend_from_slice(&[a + k, a + k + 1, b + k, b + k, a + k + 1, b + k + 1]);
        }
    }
}

/// Disco u óvalo suavizado, con degradado del centro al borde.
pub fn disc(mesh: &mut Mesh, c: Pos2, r: Vec2, angle: f32, center: Color32, edge: Color32, feather: f32) {
    let n = ((r.x.max(r.y) * 2.2) as usize).clamp(8, 40);
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(Vertex::untextured(c, center));
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let (s, co) = a.sin_cos();
        let inner = vec2(co * (r.x - feather * 0.5).max(0.0), s * (r.y - feather * 0.5).max(0.0));
        let outer = vec2(co * (r.x + feather * 0.5), s * (r.y + feather * 0.5));
        mesh.vertices.push(Vertex::untextured(c + rot(inner, angle), edge));
        mesh.vertices.push(Vertex::untextured(c + rot(outer, angle), Color32::TRANSPARENT));
    }
    for i in 0..n as u32 {
        let j = (i + 1) % n as u32;
        let (a, b) = (base + 1 + i * 2, base + 1 + j * 2);
        mesh.indices.extend_from_slice(&[base, a, b, a, a + 1, b, b, a + 1, b + 1]);
    }
}

// ================================================================== Raíces

/// Una hebra: puntos desde que nace hasta la punta, relativos al cuello de la planta.
#[derive(Clone, Debug)]
pub struct Strand {
    pub pts: Vec<Vec2>,
    acc: Vec<f32>,
    w0: f32,
    w1: f32,
    /// Tramo del crecimiento total (0..1) en el que crece.
    t0: f32,
    t1: f32,
    pub level: u8,
}

impl Strand {
    pub fn new(pts: Vec<Vec2>, w0: f32, w1: f32, t0: f32, t1: f32, level: u8) -> Self {
        let mut acc = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        for (i, p) in pts.iter().enumerate() {
            if i > 0 {
                s += (*p - pts[i - 1]).length();
            }
            acc.push(s);
        }
        Self { pts, acc, w0, w1, t0, t1, level }
    }

    pub fn len(&self) -> f32 {
        self.acc.last().copied().unwrap_or(0.0)
    }

    /// Punto a una distancia del nacimiento.
    pub fn at(&self, s: f32) -> Vec2 {
        let Some(&last) = self.pts.last() else { return Vec2::ZERO };
        let i = self.acc.partition_point(|a| *a <= s);
        if i == 0 {
            return self.pts[0];
        }
        if i >= self.pts.len() {
            return last;
        }
        let d = (self.acc[i] - self.acc[i - 1]).max(1e-4);
        self.pts[i - 1] + (self.pts[i] - self.pts[i - 1]) * ((s - self.acc[i - 1]) / d)
    }

    /// Ángulo con la vertical hacia abajo a una distancia del nacimiento.
    pub fn angle_at(&self, s: f32) -> f32 {
        let d = self.at(s + 3.0) - self.at((s - 3.0).max(0.0));
        d.x.atan2(d.y)
    }

    pub fn tip(&self) -> Vec2 {
        self.pts.last().copied().unwrap_or_default()
    }

    /// Añade a la malla la parte que ya ha crecido.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, mesh: &mut Mesh, origin: Pos2, grow: f32, base: Color32, tip: Color32, scale: f32, feather: f32) {
        let g = ease_out((grow - self.t0) / (self.t1 - self.t0).max(1e-3));
        let total = self.len();
        let cut = total * g;
        if cut < 1.0 {
            return;
        }
        let mut pts: Vec<Pos2> = Vec::with_capacity(self.pts.len());
        let mut at: Vec<f32> = Vec::with_capacity(self.pts.len());
        for (p, s) in self.pts.iter().zip(&self.acc) {
            if *s >= cut {
                break;
            }
            pts.push(origin + *p * scale);
            at.push(*s);
        }
        pts.push(origin + self.at(cut) * scale);
        at.push(cut);
        let half = |i: usize| {
            let u = at[i] / total.max(1.0);
            let w = lerp(self.w0..=self.w1, u.powf(0.8));
            // La punta que está creciendo siempre es fina.
            0.5 * w.min(self.w1 + (cut - at[i]) * 0.16) * scale.sqrt()
        };
        let color = |i: usize| base.lerp_to_gamma(tip, (at[i] / total.max(1.0)).powf(1.2));
        ribbon(mesh, &pts, half, color, feather);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Roots {
    pub strands: Vec<Strand>,
}

/// Camino de una raíz lateral: sale de lado y la gravedad la va enderezando.
fn wander(rng: &mut Rng, from: Vec2, mut ang: f32, len: f32, step: f32, spread: f32, floor: f32) -> Vec<Vec2> {
    let n = ((len / step) as usize).clamp(3, 80);
    let mut pts = vec![from];
    let mut p = from;
    for _ in 0..n {
        ang = ang * 0.955 + rng.range(-0.17, 0.17);
        // Al llegar al borde de su hueco gira hacia abajo; cerca del fondo se tumba.
        if p.x.abs() > spread * 0.86 && ang * p.x > 0.0 {
            ang *= 0.55;
        }
        let mut d = down(ang) * step;
        if p.y + d.y > floor {
            d.y = (floor - p.y).max(0.0) * 0.3;
        }
        p += d;
        p.x = p.x.clamp(-spread, spread);
        pts.push(p);
    }
    pts
}

impl Roots {
    /// Raíz de un programa: la punta queda exactamente a `depth`.
    pub fn new(seed: u64, depth: f32, spread: f32) -> Self {
        let mut rng = Rng::new(seed ^ 0x5207);
        let depth = depth.max(14.0);
        let k = (depth / 300.0).clamp(0.0, 1.0);
        let step = 7.0;
        let n = ((depth / step) as usize).clamp(4, 90);
        let mut ang: f32 = 0.0;
        let mut p = Vec2::ZERO;
        let mut pts = vec![p];
        for _ in 0..n {
            ang = ang * 0.84 + rng.range(-0.19, 0.19);
            p += down(ang) * step;
            pts.push(p);
        }
        let (sy, max_x) = (depth / p.y.max(1.0), pts.iter().map(|q| q.x.abs()).fold(1.0, f32::max));
        let sx = (spread * 0.30 / max_x).min(1.0);
        for q in &mut pts {
            *q = vec2(q.x * sx, q.y * sy);
        }
        let w0 = lerp(2.6..=7.5, k.sqrt());
        let tap = Strand::new(pts, w0, 0.9, 0.0, 0.74, 0);
        let mut strands = vec![];

        let count = lerp(3.0..=15.0, k.sqrt()) as usize;
        let mut side = rng.sign();
        for i in 0..count {
            let u = 0.04 + 0.84 * (i as f32 + rng.range(0.15, 0.85)) / count as f32;
            side = if rng.unit() < 0.14 { side } else { -side };
            let s = u * tap.len();
            let from = tap.at(s);
            let len = (spread * lerp(1.30..=0.62, u) * rng.range(0.70, 1.20)).max(10.0);
            let ang = side * lerp(1.32..=0.72, u) + tap.angle_at(s) * 0.4;
            let lat = wander(&mut rng, from, ang, len, 5.5, spread, depth - 4.0);
            let lw = lerp(w0..=0.9, u) * rng.range(0.42, 0.6) + 0.5;
            let t0 = 0.70 * u;
            let lat = Strand::new(lat, lw, 0.55, t0, t0 + 0.26, 1);
            let subs = ((len / 17.0) as usize).min(5);
            let mut sside = rng.sign();
            for j in 0..subs {
                let v = 0.18 + 0.74 * (j as f32 + rng.unit()) / subs as f32;
                sside = -sside;
                let at = v * lat.len();
                let slen = (len * rng.range(0.20, 0.42)).max(6.0);
                let turn = sside * rng.range(0.55, 0.95);
                let sub = wander(&mut rng, lat.at(at), lat.angle_at(at) + turn, slen, 4.5, spread * 1.02, depth - 2.0);
                let st0 = t0 + 0.26 * v;
                strands.push(Strand::new(sub, lw * 0.5, 0.4, st0, st0 + 0.16, 2));
            }
            strands.push(lat);
        }
        // Pelillos: textura.
        let hairs = (tap.len() / 9.0) as usize;
        for i in 0..hairs {
            let u = (i as f32 + rng.unit()) / hairs as f32 * 0.96;
            let s = u * tap.len();
            let a = tap.angle_at(s) + rng.sign() * rng.range(0.9, 1.5);
            let from = tap.at(s);
            let l = rng.range(4.0, 10.0);
            strands.push(Strand::new(vec![from, from + down(a) * l * 0.55, from + down(a * 0.8) * l], 0.8, 0.4, 0.74 * u, 0.74 * u + 0.12, 3));
        }
        strands.push(tap);
        strands.sort_by_key(|s| std::cmp::Reverse(s.level));
        Self { strands }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, mesh: &mut Mesh, origin: Pos2, grow: f32, base: Color32, tip: Color32, scale: f32, feather: f32) {
        for s in &self.strands {
            let fade = [1.0, 0.94, 0.80, 0.42][s.level.min(3) as usize];
            s.paint(mesh, origin, grow, base.gamma_multiply(fade), tip.gamma_multiply(fade), scale, feather);
        }
    }
}

// ================================================================== Plantas

/// Aspecto de la parte de arriba según hace cuánto que se usa el programa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Vigor {
    /// Días sin usar; `None` si no se sabe.
    Days(Option<i64>),
    /// Programa roto: queda el tocón.
    Stump,
}

struct Look {
    leaf: Color32,
    light: Color32,
    stem: Color32,
    /// 0 = erguida, 1 = caída.
    droop: f32,
    size: f32,
    bloom: bool,
}

impl Vigor {
    fn look(self, s: &Soil) -> Look {
        let days = match self {
            Vigor::Days(d) => d.unwrap_or(45).max(0) as f32,
            Vigor::Stump => 400.0,
        };
        let known = matches!(self, Vigor::Days(Some(_)));
        // 0 hasta 45 días, 1 a los 150 (amarilla), 2 a los 180 o más (seca).
        let yellow = ((days - 45.0) / 105.0).clamp(0.0, 1.0);
        let dry = ((days - 150.0) / 30.0).clamp(0.0, 1.0);
        let mix = |c: Color32, old: Color32, dead: Color32| c.lerp_to_gamma(old, yellow).lerp_to_gamma(dead, dry);
        Look {
            leaf: mix(s.leaf, s.old.gamma_multiply(0.92), s.dead),
            light: mix(s.leaf_light, s.old, s.dead.lerp_to_gamma(s.tip, 0.18)),
            stem: mix(s.stem, s.old.lerp_to_gamma(s.dead, 0.4), s.wood),
            droop: 0.10 * (days / 45.0).min(1.0) + 0.30 * yellow + 0.55 * dry,
            size: 1.0 - 0.10 * yellow - 0.14 * dry,
            bloom: known && days <= 21.0,
        }
    }
}

const PETALS: [(u32, u32); 6] =
    [(0xFBF0D9, 0xE4D2AE), (0xF2C14E, 0xD9982B), (0xE9876B, 0xC9603F), (0xC79BD6, 0x9F6DB3), (0xF0A6B6, 0xD0768B), (0x9DB9E8, 0x6F8FC9)];

fn petal(rng: &mut Rng) -> (Color32, Color32) {
    let (a, b) = PETALS[rng.pick(PETALS.len())];
    (crate::theme::hex(a), crate::theme::hex(b))
}

fn quad(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Pos2 {
    let a = p0 + (p1 - p0) * t;
    let b = p1 + (p2 - p1) * t;
    a + (b - a) * t
}

/// Crecimiento local de lo que nace a la altura `u` del tallo.
fn local(grow: f32, u: f32) -> f32 {
    ease_out(((grow - 0.55 * u) / 0.45).clamp(0.0, 1.0))
}

pub struct Plant {
    pub seed: u64,
    pub vigor: Vigor,
    /// Altura con todo su vigor.
    pub height: f32,
}

impl Plant {
    /// Dibuja la planta con el pie en `foot`. `sway` va de -1 a 1; `grow`, de 0 a 1.
    pub fn paint(&self, mesh: &mut Mesh, foot: Pos2, sway: f32, grow: f32, soil: &Soil, feather: f32) {
        if grow <= 0.01 {
            return;
        }
        let mut rng = Rng::new(self.seed ^ 0xF01A);
        let k = self.vigor.look(soil);
        if self.vigor == Vigor::Stump {
            return stump(mesh, &mut rng, foot, self.height, grow, soil, feather);
        }
        let h = self.height * k.size * (0.35 + 0.65 * ease_out(grow));
        let ctx = Pen { foot, h, sway, grow, k: &k, soil, feather };
        match rng.pick(8) {
            0 => sprout(mesh, &mut rng, &ctx),
            1 => fern(mesh, &mut rng, &ctx),
            2 => grass(mesh, &mut rng, &ctx),
            3 => broadleaf(mesh, &mut rng, &ctx),
            4 => daisy(mesh, &mut rng, &ctx),
            5 => shrub(mesh, &mut rng, &ctx),
            6 => tulip(mesh, &mut rng, &ctx),
            _ => agave(mesh, &mut rng, &ctx),
        }
    }
}

struct Pen<'a> {
    foot: Pos2,
    h: f32,
    sway: f32,
    grow: f32,
    k: &'a Look,
    soil: &'a Soil,
    feather: f32,
}

impl Pen<'_> {
    /// Tallo curvo desde el pie. Devuelve la función que da un punto y su dirección.
    fn stem(&self, mesh: &mut Mesh, lean: f32, height: f32, w0: f32, w1: f32) -> impl Fn(f32) -> (Pos2, Vec2) + use<> {
        let lean = lean + self.sway * 0.22 + self.k.droop * lean.signum() * 0.45;
        let top = self.foot + vec2(lean * height, -height * (1.0 - self.k.droop * 0.16));
        let mid = self.foot + vec2(lean * height * 0.12, -height * 0.62);
        let foot = self.foot;
        let n = ((height / 6.0) as usize).clamp(5, 18);
        let pts: Vec<Pos2> = (0..=n).map(|i| quad(foot, mid, top, i as f32 / n as f32)).collect();
        ribbon(mesh, &pts, |i| lerp(w0..=w1, i as f32 / n as f32) * 0.5, |_| self.k.stem, self.feather);
        move |t: f32| {
            let p = quad(foot, mid, top, t);
            let q = quad(foot, mid, top, (t + 0.05).min(1.0)) - quad(foot, mid, top, (t - 0.05).max(0.0));
            (p, q.normalized())
        }
    }

    fn leaf(&self, mesh: &mut Mesh, at: Pos2, dir: Vec2, len: f32, width: f32, bend: f32) {
        // La luz viene de arriba a la izquierda.
        let (a, b) = if dir.x > 0.0 { (self.k.light, self.k.leaf) } else { (self.k.leaf, self.k.light) };
        leaf(mesh, at, dir, Leaf { len, width, bend, light: b, shade: a, blade: false }, self.feather);
    }
}

fn sprout(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let lean = rng.range(0.05, 0.18) * rng.sign();
    let at = p.stem(mesh, lean, p.h * 0.92, 3.4, 1.8);
    let pairs = 2 + (p.h > 58.0) as usize;
    for i in 0..pairs {
        let u = 0.42 + 0.58 * (i as f32 + 1.0) / pairs as f32;
        let g = local(p.grow, u);
        let (pos, up) = at(u.min(1.0));
        let len = p.h * lerp(0.36..=0.46, u) * g;
        for side in [-1.0, 1.0] {
            let a = side * (lerp(1.25..=0.86, u) + p.k.droop * 1.2 + rng.range(-0.08, 0.08));
            p.leaf(mesh, pos, rot(up, a), len, len * 0.44, side * (0.16 + p.k.droop * 0.35));
        }
    }
}

fn fern(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let fronds = 5 + rng.pick(2);
    for i in 0..fronds {
        let f = i as f32 / (fronds - 1) as f32 * 2.0 - 1.0;
        let a = f * 1.0 + rng.range(-0.08, 0.08) + p.sway * 0.2;
        let len = p.h * (1.06 - 0.22 * f.abs()) * rng.range(0.92, 1.06);
        let dir = rot(vec2(0.0, -1.0), a * 0.55);
        let fall = a.signum() * (0.30 * a.abs() + p.k.droop * 0.55);
        let perp = vec2(-dir.y, dir.x);
        let n = 9;
        let pt = |u: f32| p.foot + dir * (len * u) + perp * (fall * len * u * u) + vec2(0.0, p.k.droop * len * 0.35 * u * u);
        let pts: Vec<Pos2> = (0..=n).map(|j| pt(j as f32 / n as f32)).collect();
        ribbon(mesh, &pts, |j| lerp(1.1..=0.5, j as f32 / n as f32), |_| p.k.stem, p.feather);
        for j in 2..=n {
            let u = j as f32 / n as f32;
            let g = local(p.grow, u);
            let t = (pt((u + 0.04).min(1.0)) - pt(u - 0.04)).normalized();
            let l = len * 0.25 * (1.0 - u).powf(0.6).max(0.16) * g;
            for side in [-1.0, 1.0] {
                p.leaf(mesh, pt(u), rot(t, side * 1.05), l, l * 0.36, side * -0.10);
            }
        }
        p.leaf(mesh, pt(1.0), (pt(1.0) - pt(0.9)).normalized(), len * 0.10 * local(p.grow, 1.0), len * 0.045, 0.0);
    }
}

fn grass(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let blades = 8 + rng.pick(4);
    for i in 0..blades {
        let f = i as f32 / (blades - 1) as f32 * 2.0 - 1.0;
        let a = f * 0.55 + rng.range(-0.12, 0.12) + p.sway * 0.25;
        let len = p.h * rng.range(0.62, 1.05) * (1.0 - 0.18 * f.abs());
        let foot = p.foot + vec2(f * 6.0, 0.0);
        let fall = a.signum() * (0.16 + p.k.droop * 0.7) * rng.range(0.6, 1.3);
        let (l, s) = if i % 2 == 0 { (p.k.light, p.k.leaf) } else { (p.k.leaf, p.k.stem) };
        leaf(mesh, foot, rot(vec2(0.0, -1.0), a), Leaf { len, width: rng.range(4.6, 6.4), bend: fall, light: l, shade: s, blade: true }, p.feather);
    }
    if p.k.bloom {
        for _ in 0..3 {
            let a = rng.range(-0.28, 0.28) + p.sway * 0.25;
            let top = p.foot + rot(vec2(0.0, -p.h * rng.range(1.0, 1.16)), a);
            ribbon(mesh, &[p.foot, quad(p.foot, p.foot + vec2(0.0, -p.h * 0.6), top, 0.6), top], |_| 0.55, |_| p.k.stem, p.feather);
            for j in 0..5 {
                let q = top + (p.foot - top).normalized() * (j as f32 * 3.4);
                disc(mesh, q + vec2(rng.range(-1.6, 1.6), 0.0), vec2(1.7, 2.6), a, p.soil.old, p.soil.old, p.feather);
            }
        }
    }
}

fn broadleaf(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let n = 4 + rng.pick(2);
    for i in 0..n {
        // Las de los lados primero: la del centro queda delante.
        let order = if i % 2 == 0 { n - 1 - i / 2 } else { i / 2 };
        let f = order as f32 / (n - 1) as f32 * 2.0 - 1.0;
        let a = f * 0.95 + rng.range(-0.07, 0.07) + p.sway * 0.18 + p.k.droop * f.signum() * 0.35;
        let stalk = p.h * (0.62 - 0.16 * f.abs()) * rng.range(0.92, 1.08);
        let mid = p.foot + rot(vec2(0.0, -stalk * 0.6), a * 0.45);
        let end = p.foot + rot(vec2(0.0, -stalk), a) + vec2(0.0, p.k.droop * stalk * 0.22);
        let pts: Vec<Pos2> = (0..=6).map(|j| quad(p.foot, mid, end, j as f32 / 6.0)).collect();
        ribbon(mesh, &pts, |_| 1.1, |_| p.k.stem, p.feather);
        let g = local(p.grow, 0.7);
        let len = p.h * 0.56 * g * rng.range(0.92, 1.08);
        let dir = rot((end - mid).normalized(), f.signum() * (0.25 + p.k.droop * 0.9));
        p.leaf(mesh, end - dir * len * 0.06, dir, len, len * 0.62, f.signum() * (0.10 + 0.3 * p.k.droop));
    }
}

fn daisy(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    for side in [-1.0f32, 1.0] {
        let l = p.h * 0.46 * local(p.grow, 0.2);
        p.leaf(mesh, p.foot + vec2(side * 1.5, -1.0), rot(vec2(0.0, -1.0), side * (0.95 + p.k.droop * 0.4)), l, l * 0.36, side * (0.24 + p.k.droop * 0.4));
    }
    let lean = rng.range(0.06, 0.2) * rng.sign();
    let at = p.stem(mesh, lean, p.h * 0.98, 2.8, 1.7);
    for (u, side) in [(0.45, 1.0), (0.66, -1.0)] {
        let (pos, up) = at(u);
        let l = p.h * 0.30 * local(p.grow, u);
        p.leaf(mesh, pos, rot(up, side * (0.95 + p.k.droop)), l, l * 0.36, side * 0.2);
    }
    let (head, up) = at(1.0);
    let g = local(p.grow, 1.0);
    if p.k.bloom {
        let (light, shade) = petal(rng);
        let n = 11 + rng.pick(4);
        let r = p.h * 0.21 * g;
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            leaf(mesh, head, rot(up, a), Leaf { len: r, width: r * 0.52, bend: 0.0, light, shade, blade: false }, p.feather);
        }
        disc(mesh, head, Vec2::splat(r * 0.36), 0.0, p.soil.old, p.soil.old.lerp_to_gamma(p.soil.wood, 0.45), p.feather);
    } else {
        // Capullo cerrado, cabizbajo si está seca.
        let dir = rot(up, lean.signum() * p.k.droop * 1.9);
        let l = p.h * 0.20 * g;
        leaf(mesh, head, dir, Leaf { len: l, width: l * 0.6, bend: 0.0, light: p.k.light, shade: p.k.leaf, blade: false }, p.feather);
    }
}

fn shrub(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let branches = 4 + rng.pick(2);
    for i in 0..branches {
        let f = i as f32 / (branches - 1) as f32 * 2.0 - 1.0;
        let len = p.h * rng.range(0.82, 1.04) * (1.0 - 0.16 * f.abs());
        let a = f * 0.72 + rng.range(-0.08, 0.08) + p.sway * 0.2;
        let top = p.foot + rot(vec2(0.0, -len), a) + vec2(0.0, p.k.droop * len * 0.2);
        let mid = p.foot + rot(vec2(0.0, -len * 0.55), a * 0.35);
        let n = 9;
        let pts: Vec<Pos2> = (0..=n).map(|j| quad(p.foot, mid, top, j as f32 / n as f32)).collect();
        ribbon(mesh, &pts, |j| lerp(1.4..=0.6, j as f32 / n as f32), |_| p.k.stem.lerp_to_gamma(p.soil.wood, 0.45), p.feather);
        // Seca, casi pelada.
        let leaves = if p.k.droop > 0.7 { 3 } else { 6 };
        let mut side = rng.sign();
        for j in 0..leaves {
            let u = 0.34 + 0.66 * (j as f32 + 1.0) / leaves as f32;
            side = -side;
            let pos = quad(p.foot, mid, top, u);
            let t = (quad(p.foot, mid, top, (u + 0.05).min(1.0)) - quad(p.foot, mid, top, u - 0.05)).normalized();
            let l = p.h * rng.range(0.18, 0.25) * local(p.grow, u);
            let a = if j + 1 == leaves { 0.0 } else { side * (0.85 + p.k.droop * 1.1) };
            p.leaf(mesh, pos, rot(t, a), l, l * 0.62, side * 0.1);
        }
        if p.k.bloom && i % 2 == 0 {
            let r = p.h * 0.036 * local(p.grow, 1.0);
            disc(mesh, top + vec2(rng.range(-5.0, 5.0), 6.0), Vec2::splat(r.max(0.5)), 0.0, p.soil.ghost, p.soil.ghost, p.feather);
        }
    }
}

fn tulip(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let lean = rng.range(0.03, 0.12) * rng.sign();
    let at = p.stem(mesh, lean, p.h * 0.86, 3.2, 2.2);
    for (side, l) in [(-1.0f32, 0.80), (1.0, 0.66), (-1.0, 0.44)] {
        let len = p.h * l * local(p.grow, 0.1) * rng.range(0.95, 1.05);
        let (a, b) = if side < 0.0 { (p.k.light, p.k.leaf) } else { (p.k.leaf, p.k.light) };
        let bend = side * (0.16 + p.k.droop * 0.7);
        leaf(mesh, p.foot + vec2(side * 2.0, 0.0), rot(vec2(0.0, -1.0), side * 0.28 + p.sway * 0.2), Leaf { len, width: 11.0, bend, light: b, shade: a, blade: true }, p.feather);
    }
    let (head, up) = at(1.0);
    let g = local(p.grow, 1.0);
    let dir = rot(up, lean.signum() * p.k.droop * 1.7);
    let l = p.h * 0.30 * g;
    let (light, shade) = if p.k.bloom || p.k.droop < 0.5 { petal(rng) } else { (p.k.light, p.k.leaf) };
    for (a, w) in [(-0.30, 0.50), (0.30, 0.50), (0.0, 0.56)] {
        leaf(mesh, head - dir * 1.5, rot(dir, a), Leaf { len: l, width: l * w, bend: -a * 0.7, light, shade, blade: false }, p.feather);
    }
}

fn agave(mesh: &mut Mesh, rng: &mut Rng, p: &Pen) {
    let n = 9 + rng.pick(3);
    for i in 0..n {
        let order = if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 };
        let f = order as f32 / (n - 1) as f32 * 2.0 - 1.0;
        let a = f * (1.30 + p.k.droop * 0.35) + p.sway * 0.08;
        let len = p.h * lerp(0.78..=0.60, f.abs()) * rng.range(0.92, 1.06) * local(p.grow, 0.2);
        let (l, s) = if f < 0.0 { (p.k.light, p.k.leaf) } else { (p.k.leaf, p.k.light) };
        leaf(mesh, p.foot + vec2(f * 3.0, 0.0), rot(vec2(0.0, -1.0), a), Leaf { len, width: p.h * 0.20, bend: -f * 0.22 + f * p.k.droop * 0.7, light: s, shade: l, blade: true }, p.feather);
    }
    disc(mesh, p.foot + vec2(0.0, -1.0), vec2(p.h * 0.12, p.h * 0.07), 0.0, p.k.leaf, p.k.leaf, p.feather);
}

fn stump(mesh: &mut Mesh, rng: &mut Rng, foot: Pos2, h: f32, grow: f32, s: &Soil, feather: f32) {
    let w = 11.0;
    let t = (h * 0.26).max(12.0) * ease_out(grow);
    let top = foot + vec2(0.0, -t);
    ribbon(mesh, &[foot + vec2(0.0, 3.0), foot + vec2(0.0, -t * 0.4), top], |i| w - i as f32 * 0.9, |i| if i == 0 { s.wood.gamma_multiply(0.85) } else { s.wood }, feather);
    disc(mesh, top, vec2(w - 1.8, 3.6), 0.0, s.root, s.root.lerp_to_gamma(s.wood, 0.35), feather);
    disc(mesh, top, vec2(w * 0.42, 1.7), 0.0, s.wood, s.wood, feather);
    disc(mesh, top, vec2(w * 0.30, 1.1), 0.0, s.root, s.root, feather);
    let a = rng.range(0.5, 0.8) * rng.sign();
    let twig = foot + vec2(a.signum() * w * 0.7, -t * 0.45);
    ribbon(mesh, &[twig, twig + rot(vec2(0.0, -9.0), a), twig + rot(vec2(0.0, -16.0), a * 1.2)], |i| 1.5 - i as f32 * 0.5, |_| s.wood, feather);
}

// ================================================================== Tierra

/// Corte del suelo: superficie ondulada, capas y piedras.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    pub rect: Rect,
    /// Altura media de la superficie.
    pub surface: f32,
    /// Fronteras entre capas, de arriba abajo (sin la superficie ni el fondo).
    pub bounds: Vec<f32>,
    /// Centros de los montoncitos de tierra que hay bajo cada planta.
    pub mounds: Vec<f32>,
    pub seed: u64,
}

impl Ground {
    fn wave(&self, k: usize, x: f32) -> f32 {
        let s = (self.seed % 97) as f32 + k as f32 * 13.7;
        let amp = if k == 0 { 1.8 } else { 4.2 };
        amp * ((x * 0.013 + s).sin() + 0.55 * (x * 0.031 + s * 1.7).sin() + 0.25 * (x * 0.083 + s * 0.6).sin())
    }

    /// Altura de la superficie en `x`.
    pub fn top(&self, x: f32) -> f32 {
        let mound: f32 = self.mounds.iter().map(|m| 6.0 * (-((x - m) / 21.0).powi(2)).exp()).sum();
        self.surface + self.wave(0, x) - mound
    }

    pub fn paint(&self, mesh: &mut Mesh, soil: &Soil, feather: f32) {
        let r = self.rect;
        if r.width() < 2.0 || r.bottom() <= self.surface {
            return;
        }
        let step = 7.0;
        let cols = ((r.width() / step).ceil() as usize + 1).min(600);
        let xs: Vec<f32> = (0..cols).map(|i| (r.left() + i as f32 * r.width() / (cols - 1) as f32).min(r.right())).collect();
        let bands = self.bounds.len() + 1;
        let y_at = |k: usize, x: f32| {
            if k == 0 {
                self.top(x)
            } else if k == bands {
                r.bottom()
            } else {
                (self.bounds[k - 1] + self.wave(k, x)).clamp(self.surface + 6.0, r.bottom())
            }
        };
        let depth = |y: f32| (y - self.surface) / (r.bottom() - self.surface).max(1.0);
        for k in 0..bands {
            let base = mesh.vertices.len() as u32;
            for &x in &xs {
                let (a, b) = (y_at(k, x), y_at(k + 1, x).max(y_at(k, x)));
                // Cada capa arranca un poco más clara que donde acabó la anterior: se ve el corte.
                let ca = soil.at(depth(a)).lerp_to_gamma(soil.stone, if k == 0 { 0.0 } else { 0.10 });
                mesh.vertices.push(Vertex::untextured(pos2(x, a), ca));
                mesh.vertices.push(Vertex::untextured(pos2(x, b), soil.at(depth(b))));
            }
            for i in 0..cols as u32 - 1 {
                let a = base + i * 2;
                mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
            }
        }
        // Borde de la superficie: humus más oscuro y suavizado hacia el aire.
        let top: Vec<Pos2> = xs.iter().map(|&x| pos2(x, self.top(x) + 0.8)).collect();
        ribbon(mesh, &top, |_| 1.5, |_| soil.layers[2], feather);
        for k in 1..bands {
            let line: Vec<Pos2> = xs.iter().map(|&x| pos2(x, y_at(k, x))).collect();
            ribbon(mesh, &line, |_| 0.6, |_| soil.line.gamma_multiply(0.75), feather);
        }

        let mut rng = Rng::new(self.seed);
        let area = r.width() * (r.bottom() - self.surface);
        for _ in 0..((area / 1500.0) as usize).min(700) {
            let x = rng.range(r.left(), r.right());
            let y = rng.range(self.surface + 9.0, r.bottom());
            let rad = rng.range(0.5, 1.5);
            let c = if rng.unit() < 0.5 { soil.speck } else { soil.layers[3] };
            disc(mesh, pos2(x, y), Vec2::splat(rad), 0.0, c.gamma_multiply(0.42), c.gamma_multiply(0.42), feather);
        }
        for _ in 0..((area / 26_000.0) as usize).min(40) {
            let x = rng.range(r.left(), r.right());
            let y = rng.range(self.surface + 34.0, r.bottom());
            let rad = rng.range(3.0, 8.5);
            let c = soil.at(depth(y)).lerp_to_gamma(soil.stone, rng.range(0.25, 0.5));
            let a = rng.range(-0.5, 0.5);
            disc(mesh, pos2(x, y), vec2(rad, rad * rng.range(0.55, 0.8)), a, c.lerp_to_gamma(soil.stone, 0.35), c, feather);
        }
    }

    /// Hierba baja a ras de suelo, dejando libre el pie de las plantas.
    pub fn grass(&self, mesh: &mut Mesh, soil: &Soil, feather: f32) {
        let mut rng = Rng::new(self.seed ^ 0x6A55);
        let mut x = self.rect.left() + 3.0;
        while x < self.rect.right() {
            if self.mounds.iter().all(|m| (m - x).abs() > 11.0) {
                for _ in 0..1 + rng.pick(3) {
                    let foot = pos2(x + rng.range(-3.0, 3.0), self.top(x) + 1.0);
                    let len = rng.range(4.0, 10.0);
                    let l = Leaf { len, width: 2.3, bend: rng.range(-0.4, 0.4), light: soil.grass, shade: soil.grass, blade: true };
                    leaf(mesh, foot, rot(vec2(0.0, -1.0), rng.range(-0.5, 0.5)), l, feather);
                }
            }
            x += rng.range(6.0, 22.0);
        }
    }
}

/// Tierra y hierba ya dibujadas: solo se rehacen si cambian sus medidas o el tema.
#[derive(Default)]
pub struct Plot(Option<(Ground, bool, Arc<Mesh>, Arc<Mesh>)>);

impl Plot {
    /// (tierra, hierba): la hierba va por encima de las plantas.
    pub fn meshes(&mut self, ground: &Ground, dark: bool, feather: f32) -> (Arc<Mesh>, Arc<Mesh>) {
        if let Some((_, _, a, b)) = self.0.as_ref().filter(|(g, d, ..)| g == ground && *d == dark) {
            return (a.clone(), b.clone());
        }
        let soil = Soil::get(dark);
        let (mut a, mut b) = (Mesh::default(), Mesh::default());
        ground.paint(&mut a, &soil, feather);
        ground.grass(&mut b, &soil, feather);
        let (a, b) = (Arc::new(a), Arc::new(b));
        self.0 = Some((ground.clone(), dark, a.clone(), b.clone()));
        (a, b)
    }
}

/// El aire que hay encima, algo más claro junto al horizonte.
pub fn sky(mesh: &mut Mesh, r: Rect, surface: f32, top: Color32, horizon: Color32) {
    let base = mesh.vertices.len() as u32;
    for (y, c) in [(r.top(), top), (surface + 14.0, horizon)] {
        mesh.vertices.push(Vertex::untextured(pos2(r.left(), y), c));
        mesh.vertices.push(Vertex::untextured(pos2(r.right(), y), c));
    }
    mesh.indices.extend([0, 1, 2, 2, 1, 3].map(|i| base + i));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(m: &Mesh) {
        assert!(m.is_valid());
        assert!(m.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()));
    }

    #[test]
    fn la_punta_queda_a_la_profundidad_pedida() {
        for seed in 0..60u64 {
            for depth in [14.0, 60.0, 180.0, 420.0] {
                let r = Roots::new(seed * 7919, depth, 44.0);
                let tap = r.strands.iter().find(|s| s.level == 0).unwrap();
                assert!((tap.tip().y - depth).abs() < 0.5, "semilla {seed}: {} != {depth}", tap.tip().y);
                for s in &r.strands {
                    for p in &s.pts {
                        assert!(p.x.abs() <= 44.0 * 1.35 + 10.0 && p.y <= depth + 12.0 && p.y > -30.0, "semilla {seed}: {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn mallas_validas_en_cualquier_momento() {
        let soil = Soil::get(true);
        for seed in 0..64u64 {
            let r = Roots::new(seed, 220.0, 46.0);
            for g in [0.0, 0.2, 0.7, 1.0] {
                let mut m = Mesh::default();
                r.paint(&mut m, pos2(10.0, 10.0), g, soil.root, soil.tip, 1.0, 1.0);
                sound(&m);
                assert!(m.vertices.len() < 12_000, "demasiados vértices: {}", m.vertices.len());
            }
            for v in [Vigor::Days(None), Vigor::Days(Some(0)), Vigor::Days(Some(100)), Vigor::Days(Some(900)), Vigor::Days(Some(-5)), Vigor::Stump] {
                for g in [0.0, 0.05, 0.5, 1.0] {
                    let mut m = Mesh::default();
                    Plant { seed, vigor: v, height: 70.0 }.paint(&mut m, pos2(0.0, 0.0), 0.3, g, &soil, 1.0);
                    sound(&m);
                }
            }
        }
    }

    #[test]
    fn mismo_nombre_mismo_dibujo() {
        let a = Roots::new(crate::theme::hash("Steam"), 200.0, 40.0);
        let b = Roots::new(crate::theme::hash("steam"), 200.0, 40.0);
        assert_eq!(a.strands.len(), b.strands.len());
        assert_eq!(a.strands[3].pts, b.strands[3].pts);
    }

    #[test]
    fn suelo_con_medidas_raras() {
        let soil = Soil::get(false);
        for (w, h) in [(0.0, 0.0), (1.0, 500.0), (900.0, 400.0), (5000.0, 1200.0)] {
            let g = Ground { rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)), surface: 100.0, bounds: vec![200.0, 280.0, 5000.0], mounds: vec![50.0, 200.0], seed: 3 };
            let mut m = Mesh::default();
            g.paint(&mut m, &soil, 1.0);
            g.grass(&mut m, &soil, 1.0);
            sound(&m);
        }
    }
}
