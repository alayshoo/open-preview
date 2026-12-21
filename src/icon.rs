//! Procedurally generated window/taskbar icon: the same artwork as
//! `scripts/make-icon.py` (which makes the .ico). Material 3 Expressive's
//! nine-lobed "cookie" in the default deep blue, lit from the top left, with
//! a rounded play glyph.

use std::f32::consts::FRAC_PI_2;

use egui::IconData;

/// Tones 50 and 35 of the default palette (hue 258), and 95 for the glyph.
const A: [f32; 3] = [60.0, 121.0, 192.0];
const B: [f32; 3] = [0.0, 83.0, 151.0];
const GLYPH: [f32; 3] = [235.0, 241.0, 255.0];
const LOBES: f32 = 9.0;
const RADIUS: f32 = 31.0;
const DEPTH: f32 = 0.075;
const TRIANGLE: [(f32, f32); 3] = [(24.5, 19.0), (45.5, 32.0), (24.5, 45.0)];
const ROUND: f32 = 3.0;

pub fn app_icon() -> IconData {
    const N: usize = 64;
    let mut rgba = vec![0u8; N * N * 4];
    let core = shrink(TRIANGLE, ROUND);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cover = (0.5 - cookie(fx, fy)).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let t = ((fx + fy - 12.0) / 104.0).clamp(0.0, 1.0);
            let g = (0.5 - glyph(fx, fy, &core)).clamp(0.0, 1.0);
            let o = (y * N + x) * 4;
            for i in 0..3 {
                let c = A[i] + (B[i] - A[i]) * t;
                rgba[o + i] = (c + (GLYPH[i] - c) * g).round() as u8;
            }
            rgba[o + 3] = (cover * 255.0).round() as u8;
        }
    }
    IconData { rgba, width: N as u32, height: N as u32 }
}

/// Roughly the signed distance outside the scalloped shape.
fn cookie(fx: f32, fy: f32) -> f32 {
    let (dx, dy) = (fx - 32.0, fy - 32.0);
    let a = dy.atan2(dx) + FRAC_PI_2; // a lobe straight up
    let r = RADIUS * (1.0 - DEPTH + DEPTH * (LOBES * a).cos());
    dx.hypot(dy) - r
}

/// Signed distance outside the play triangle with its corners rounded by
/// `ROUND`: the distance to `core` (the triangle pulled in by that much).
fn glyph(px: f32, py: f32, core: &[(f32, f32); 3]) -> f32 {
    let edges = [(core[0], core[1]), (core[1], core[2]), (core[2], core[0])];
    let d = edges.iter().map(|&(a, b)| segment(px, py, a, b)).fold(f32::INFINITY, f32::min);
    // Clockwise on screen: inside is right of every edge.
    let inside = edges.iter().all(|&((ax, ay), (bx, by))| (bx - ax) * (py - ay) - (by - ay) * (px - ax) >= 0.0);
    (if inside { -d } else { d }) - ROUND
}

fn segment(px: f32, py: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

/// The triangle pulled in by `r`: scaled about its incentre, so every edge
/// moves in by exactly `r`.
fn shrink(p: [(f32, f32); 3], r: f32) -> [(f32, f32); 3] {
    let dist = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let (a, b, c) = (dist(p[1], p[2]), dist(p[2], p[0]), dist(p[0], p[1]));
    let perimeter = a + b + c;
    let ix = (a * p[0].0 + b * p[1].0 + c * p[2].0) / perimeter;
    let iy = (a * p[0].1 + b * p[1].1 + c * p[2].1) / perimeter;
    let area = ((p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1)).abs() / 2.0;
    let k = 1.0 - r / (2.0 * area / perimeter);
    p.map(|(x, y)| (ix + (x - ix) * k, iy + (y - iy) * k))
}
