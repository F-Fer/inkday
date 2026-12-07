//! Line-art weather icons drawn from signed distance functions, so they stay crisp in 1-bit
//! at any size. Coordinates are in a unit box: (0,0) top left, (1,1) bottom right.

use super::canvas::{Canvas, Ink};
use crate::weather::Sky;

#[derive(Clone, Copy)]
struct P(f32, f32);

fn len(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

fn sd_circle(p: P, c: P, r: f32) -> f32 {
    len(p.0 - c.0, p.1 - c.1) - r
}

fn sd_segment(p: P, a: P, b: P) -> f32 {
    let (pax, pay) = (p.0 - a.0, p.1 - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    len(pax - bax * h, pay - bay * h)
}

fn sd_box(p: P, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let (dx, dy) = ((p.0 - cx).abs() - hx, (p.1 - cy).abs() - hy);
    len(dx.max(0.0), dy.max(0.0)) + dx.max(dy).min(0.0)
}

fn inside_polygon(p: P, pts: &[P]) -> bool {
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The cloud outline shape, scaled by `s` and moved by (dx, dy).
fn sd_cloud(p: P, dx: f32, dy: f32, s: f32) -> f32 {
    let q = P((p.0 - 0.5 - dx) / s + 0.5, (p.1 - 0.5 - dy) / s + 0.5);
    let d = sd_circle(q, P(0.30, 0.60), 0.16)
        .min(sd_circle(q, P(0.52, 0.47), 0.23))
        .min(sd_circle(q, P(0.74, 0.62), 0.14))
        .min(sd_box(q, 0.30, 0.60, 0.74, 0.76));
    d * s
}

struct Icon {
    sky: Sky,
    day: bool,
    /// Line thickness in unit coordinates.
    t: f32,
}

impl Icon {
    fn ink(&self, p: P) -> bool {
        let t = self.t;
        let ring = |d: f32| d.abs() <= t / 2.0;
        let with_precip = matches!(
            self.sky,
            Sky::Drizzle | Sky::Rain | Sky::Snow | Sky::Thunder | Sky::Fog
        );
        let (cdx, cdy, cs) = match self.sky {
            Sky::PartlyCloudy => (0.08, 0.06, 0.82),
            _ if with_precip => (0.0, -0.14, 0.95),
            _ => (0.0, 0.0, 1.0),
        };
        let cloud = sd_cloud(p, cdx, cdy, cs);
        // The cloud is a union of shapes, whose distance is only a bound inside it: where two
        // shape edges meet deep inside, |d| can be small and would leave stray dots. Only draw
        // outline pixels that have open space within one line width.
        let cloud_edge = ring(cloud)
            && (cloud > 0.0
                || (0..8).any(|i| {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    sd_cloud(P(p.0 + a.cos() * t, p.1 + a.sin() * t), cdx, cdy, cs) > 0.0
                }));

        let celestial = |p: P, c: P, r: f32| -> bool {
            if self.day {
                let d = sd_circle(p, c, r);
                if ring(d) {
                    return true;
                }
                (0..8).any(|i| {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    let (sx, sy) = (a.cos(), a.sin());
                    let inner = r + t * 1.6;
                    let outer = r + t * 1.6 + r * 0.55;
                    sd_segment(
                        p,
                        P(c.0 + sx * inner, c.1 + sy * inner),
                        P(c.0 + sx * outer, c.1 + sy * outer),
                    ) <= t / 2.0
                })
            } else {
                // Crescent moon: a disc with an offset disc cut out of it.
                let outer = sd_circle(p, c, r * 1.25);
                let cut = sd_circle(p, P(c.0 + r * 0.75, c.1 - r * 0.55), r * 1.05);
                ring(outer.max(-cut))
            }
        };

        match self.sky {
            Sky::Clear => celestial(p, P(0.5, 0.5), 0.2),
            Sky::PartlyCloudy => {
                cloud_edge || (cloud > t * 1.5 && celestial(p, P(0.36, 0.36), 0.15))
            }
            Sky::Cloudy => cloud_edge,
            Sky::Fog => {
                cloud_edge
                    || [0.80, 0.92].iter().enumerate().any(|(i, &y)| {
                        let x0 = 0.18 + i as f32 * 0.1;
                        sd_segment(p, P(x0, y), P(x0 + 0.62, y)) <= t / 2.0
                    })
            }
            Sky::Drizzle => {
                cloud_edge
                    || [0.36, 0.52, 0.68].iter().enumerate().any(|(i, &x)| {
                        let y = 0.78 + (i % 2) as f32 * 0.09;
                        sd_segment(p, P(x, y), P(x - 0.02, y + 0.04)) <= t / 2.0
                    })
            }
            Sky::Rain => {
                cloud_edge
                    || [0.34, 0.51, 0.68]
                        .iter()
                        .any(|&x| sd_segment(p, P(x, 0.74), P(x - 0.06, 0.94)) <= t / 2.0)
            }
            Sky::Snow => {
                cloud_edge
                    || [(0.34, 0.80), (0.52, 0.90), (0.70, 0.80)]
                        .iter()
                        .any(|&(x, y)| sd_circle(p, P(x, y), t * 0.85) <= 0.0)
            }
            Sky::Thunder => {
                let bolt = [
                    P(0.55, 0.66),
                    P(0.40, 0.84),
                    P(0.50, 0.84),
                    P(0.44, 1.0),
                    P(0.64, 0.78),
                    P(0.53, 0.78),
                    P(0.60, 0.66),
                ];
                let near_bolt = inside_polygon(p, &bolt);
                // Leave a gap around the bolt where it crosses the cloud outline.
                let gap = {
                    let grow = |q: P| inside_polygon(q, &bolt);
                    let o = t * 1.2;
                    grow(P(p.0 + o, p.1))
                        || grow(P(p.0 - o, p.1))
                        || grow(P(p.0, p.1 + o))
                        || grow(P(p.0, p.1 - o))
                };
                near_bolt || (cloud_edge && !gap)
            }
        }
    }
}

/// Draws a weather icon into the square at (x, y) with side `size` pixels.
pub fn weather_icon(
    c: &mut Canvas,
    sky: Sky,
    day: bool,
    x: i32,
    y: i32,
    size: i32,
    stroke_px: f32,
) {
    let icon = Icon {
        sky,
        day,
        t: stroke_px / size as f32,
    };
    // 3x3 supersampling, majority vote.
    let n = 3;
    for py in 0..size {
        for px in 0..size {
            let mut hits = 0;
            for sy in 0..n {
                for sx in 0..n {
                    let u = (px as f32 + (sx as f32 + 0.5) / n as f32) / size as f32;
                    let v = (py as f32 + (sy as f32 + 0.5) / n as f32) / size as f32;
                    if icon.ink(P(u, v)) {
                        hits += 1;
                    }
                }
            }
            if hits * 2 > n * n {
                c.set(x + px, y + py, Ink::Black);
            }
        }
    }
}
