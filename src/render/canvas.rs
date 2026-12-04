#![allow(clippy::too_many_arguments)]
//! A 1-bit canvas: shapes are drawn anti-aliased with tiny-skia and text with fontdue, and every
//! pixel ends up pure black or white, exactly as the e-paper panel will show it.

use std::path::Path;

use anyhow::{Context, Result};
use fontdue::{Font, FontSettings};
use tiny_skia::{FillRule, Paint, Path as SkPath, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// Coverage above which an anti-aliased pixel becomes black. A little below 50% keeps thin
/// strokes of small text intact.
const TEXT_THRESHOLD: u8 = 110;
const SHAPE_THRESHOLD: u8 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Black,
    White,
}

impl Ink {
    fn rgb(self) -> u8 {
        match self {
            Ink::Black => 0,
            Ink::White => 255,
        }
    }
}

pub struct Fonts {
    pub regular: Font,
    pub medium: Font,
    pub semibold: Font,
    pub display: Font,
}

impl Fonts {
    pub fn load() -> Result<Fonts> {
        let load = |bytes: &[u8]| {
            Font::from_bytes(
                bytes,
                FontSettings {
                    scale: 64.0,
                    ..Default::default()
                },
            )
            .map_err(|e| anyhow::anyhow!("font: {e}"))
        };
        Ok(Fonts {
            regular: load(include_bytes!("../../assets/fonts/Inter-Regular.ttf"))?,
            medium: load(include_bytes!("../../assets/fonts/Inter-Medium.ttf"))?,
            semibold: load(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"))?,
            display: load(include_bytes!("../../assets/fonts/InterDisplay-Bold.ttf"))?,
        })
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// One byte per pixel: 0 = black, 255 = white. Always exactly 0 or 255.
    px: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Canvas {
        Canvas {
            width,
            height,
            px: vec![255; (width * height) as usize],
        }
    }

    pub fn is_black(&self, x: u32, y: u32) -> bool {
        self.px[(y * self.width + x) as usize] == 0
    }

    pub fn set(&mut self, x: i32, y: i32, ink: Ink) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.px[(y as u32 * self.width + x as u32) as usize] = ink.rgb();
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, ink: Ink) {
        for yy in y.max(0)..(y + h).min(self.height as i32) {
            for xx in x.max(0)..(x + w).min(self.width as i32) {
                self.px[(yy as u32 * self.width + xx as u32) as usize] = ink.rgb();
            }
        }
    }

    pub fn hline(&mut self, x: i32, y: i32, w: i32, thickness: i32, ink: Ink) {
        self.fill_rect(x, y, w, thickness, ink);
    }

    /// Runs `draw` on an anti-aliased scratch layer and stamps its coverage onto the canvas.
    /// `draw` receives a transparent pixmap of the canvas' size and should paint opaque shapes.
    pub fn shapes(&mut self, ink: Ink, draw: impl FnOnce(&mut Pixmap)) {
        let mut layer = Pixmap::new(self.width, self.height).expect("canvas size");
        draw(&mut layer);
        for (i, p) in layer.pixels().iter().enumerate() {
            if p.alpha() >= SHAPE_THRESHOLD {
                self.px[i] = ink.rgb();
            }
        }
    }

    pub fn fill_path(&mut self, path: &SkPath, ink: Ink) {
        self.shapes(ink, |pm| {
            pm.fill_path(
                path,
                &solid(),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        });
    }

    pub fn stroke_path(&mut self, path: &SkPath, width: f32, ink: Ink) {
        self.shapes(ink, |pm| {
            let stroke = Stroke {
                width,
                line_cap: tiny_skia::LineCap::Round,
                ..Default::default()
            };
            pm.stroke_path(path, &solid(), &stroke, Transform::identity(), None);
        });
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, ink: Ink) {
        if let Some(p) = round_rect(x, y, w, h, r) {
            self.fill_path(&p, ink);
        }
    }

    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        width: f32,
        ink: Ink,
    ) {
        if let Some(p) = round_rect(x, y, w, h, r) {
            self.stroke_path(&p, width, ink);
        }
    }

    /// Draws `text` with its baseline at `y`. Returns the advance width.
    pub fn text(&mut self, font: &Font, size: f32, x: f32, y: f32, text: &str, ink: Ink) -> f32 {
        let mut pen = x;
        let mut prev: Option<char> = None;
        for c in text.chars() {
            if let Some(p) = prev {
                pen += font.horizontal_kern(p, c, size).unwrap_or(0.0);
            }
            let (m, bitmap) = font.rasterize(c, size);
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (y - m.height as f32 - m.ymin as f32).round() as i32;
            for row in 0..m.height {
                for col in 0..m.width {
                    if bitmap[row * m.width + col] >= TEXT_THRESHOLD {
                        self.set(gx + col as i32, gy + row as i32, ink);
                    }
                }
            }
            pen += m.advance_width;
            prev = Some(c);
        }
        pen - x
    }

    /// Text with extra spacing between letters, used for small uppercase labels.
    pub fn spaced_text(
        &mut self,
        font: &Font,
        size: f32,
        x: f32,
        y: f32,
        text: &str,
        spacing: f32,
        ink: Ink,
    ) -> f32 {
        let mut pen = x;
        for c in text.chars() {
            pen += self.text(font, size, pen, y, &c.to_string(), ink) + spacing;
        }
        pen - x - spacing
    }

    pub fn save_png(&self, path: &Path) -> Result<()> {
        let mut pm = Pixmap::new(self.width, self.height).context("pixmap")?;
        for (dst, &v) in pm.pixels_mut().iter_mut().zip(&self.px) {
            *dst = tiny_skia::PremultipliedColorU8::from_rgba(v, v, v, 255).unwrap();
        }
        pm.save_png(path)
            .with_context(|| format!("writing {}", path.display()))
    }

    /// The canvas rotated by 180 degrees.
    pub fn flipped(&self) -> Canvas {
        let mut px = self.px.clone();
        px.reverse();
        Canvas {
            width: self.width,
            height: self.height,
            px,
        }
    }
}

pub fn text_width(font: &Font, size: f32, text: &str) -> f32 {
    let mut w = 0.0;
    let mut prev: Option<char> = None;
    for c in text.chars() {
        if let Some(p) = prev {
            w += font.horizontal_kern(p, c, size).unwrap_or(0.0);
        }
        w += font.metrics(c, size).advance_width;
        prev = Some(c);
    }
    w
}

/// Shortens `text` with an ellipsis so it fits into `max` pixels.
pub fn ellipsize(font: &Font, size: f32, text: &str, max: f32) -> String {
    if text_width(font, size, text) <= max {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        let candidate: String = chars[..n].iter().collect::<String>().trim_end().to_string() + "…";
        if text_width(font, size, &candidate) <= max {
            return candidate;
        }
        n -= 1;
    }
    "…".into()
}

/// Splits `text` into at most `max_lines` lines no wider than `max`, ellipsizing the last one.
pub fn wrap(font: &Font, size: f32, text: &str, max: f32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() {
        let candidate = if current.is_empty() {
            words[i].to_string()
        } else {
            format!("{current} {}", words[i])
        };
        if text_width(font, size, &candidate) <= max || current.is_empty() {
            current = candidate;
            i += 1;
        } else {
            lines.push(std::mem::take(&mut current));
            if lines.len() == max_lines - 1 {
                break;
            }
        }
    }
    if i < words.len() {
        let rest = words[i..].join(" ");
        current = if current.is_empty() {
            rest
        } else {
            format!("{current} {rest}")
        };
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines.truncate(max_lines);
    if let Some(last) = lines.last_mut() {
        *last = ellipsize(font, size, last, max);
    }
    lines
}

pub fn solid() -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(0, 0, 0, 255);
    p.anti_alias = true;
    p
}

pub fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<SkPath> {
    let r = r.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    let mut pb = PathBuilder::new();
    let k = 0.552_284_8 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}
