//! Annotation model (persisted with serde) and the single rasterizer used for
//! both on-screen preview and export.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use ab_glyph::{Font, FontRef, ScaleFont, point};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Rect,
    Ellipse,
    Arrow,
    Line,
    Pen,
    Marker,
    Mosaic,
    Text,
    Number,
}

/// Coordinates are image pixels.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Annotation {
    pub tool: Tool,
    pub points: Vec<[f32; 2]>,
    pub color: [u8; 4],
    pub width: f32,
    #[serde(default)]
    pub text: String,
}

impl Annotation {
    pub fn translated(&self, dx: f32, dy: f32) -> Self {
        let mut moved = self.clone();
        for p in &mut moved.points {
            p[0] += dx;
            p[1] += dy;
        }
        moved
    }

    fn font_size(&self) -> f32 {
        self.width * 6.0 + 10.0
    }

    /// Padded bounding box as (x0, y0, x1, y1).
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &self.points {
            b = (b.0.min(p[0]), b.1.min(p[1]), b.2.max(p[0]), b.3.max(p[1]));
        }
        let pad = self.width * 6.0 + 12.0;
        let text_width = if self.tool == Tool::Text {
            self.text.chars().count() as f32 * self.font_size()
        } else {
            0.0
        };
        (b.0 - pad, b.1 - pad, b.2 + pad + text_width, b.3 + pad + self.font_size())
    }
}

/// Redactions go first so later shapes are never pixelated by them.
pub fn flatten(base: &RgbaImage, list: &[Annotation]) -> RgbaImage {
    let mut out = base.clone();
    for a in list.iter().filter(|a| a.tool == Tool::Mosaic) {
        apply(&mut out, a);
    }
    for a in list.iter().filter(|a| a.tool != Tool::Mosaic) {
        apply(&mut out, a);
    }
    out
}

/// Cheap live preview: only the region touched by the draft shape.
pub fn draft_layer(base: &RgbaImage, a: &Annotation) -> Option<(u32, u32, RgbaImage)> {
    if a.points.is_empty() {
        return None;
    }
    let (x0, y0, x1, y1) = a.bounds();
    let x0 = x0.max(0.0) as u32;
    let y0 = y0.max(0.0) as u32;
    let x1 = (x1.max(0.0) as u32).min(base.width());
    let y1 = (y1.max(0.0) as u32).min(base.height());
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut layer = crate::imaging::crop(base, x0, y0, x1 - x0, y1 - y0);
    apply(&mut layer, &a.translated(-(x0 as f32), -(y0 as f32)));
    Some((x0, y0, layer))
}

pub fn apply(img: &mut RgbaImage, a: &Annotation) {
    let Some(&first) = a.points.first() else {
        return;
    };
    let last = *a.points.last().unwrap_or(&first);
    let radius = (a.width / 2.0).max(0.5);
    match a.tool {
        Tool::Mosaic => mosaic(img, first, last, (a.width * 4.0).max(12.0) as u32),
        Tool::Text => draw_text(img, &a.text, first, a.font_size(), a.color),
        Tool::Number => {
            let r = a.width * 3.0 + 8.0;
            let mut mask = Mask::new(img, &[first], r + 2.0);
            mask.segment(first, first, r);
            mask.composite(img, a.color);
            let size = r * 1.4;
            let x = first[0] - size * 0.27 * a.text.len() as f32;
            draw_text(img, &a.text, [x, first[1] - size * 0.55], size, [255; 4]);
        }
        Tool::Rect => {
            let corners = [first, [last[0], first[1]], last, [first[0], last[1]], first];
            stroke(img, &corners, radius, a.color);
        }
        Tool::Ellipse => {
            let c = [(first[0] + last[0]) / 2.0, (first[1] + last[1]) / 2.0];
            let r = [(last[0] - first[0]).abs() / 2.0, (last[1] - first[1]).abs() / 2.0];
            let pts: Vec<[f32; 2]> = (0..=72)
                .map(|i| {
                    let t = i as f32 / 72.0 * std::f32::consts::TAU;
                    [c[0] + r[0] * t.cos(), c[1] + r[1] * t.sin()]
                })
                .collect();
            stroke(img, &pts, radius, a.color);
        }
        Tool::Line => stroke(img, &[first, last], radius, a.color),
        Tool::Arrow => arrow(img, first, last, a.width, a.color),
        Tool::Pen => stroke(img, &a.points, radius, a.color),
        Tool::Marker => {
            let color = [a.color[0], a.color[1], a.color[2], 90];
            stroke(img, &a.points, a.width * 3.0, color);
        }
    }
}

/// Coverage mask so that overlapping segments never double-blend.
struct Mask {
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    cov: Vec<f32>,
}

impl Mask {
    fn new(img: &RgbaImage, pts: &[[f32; 2]], pad: f32) -> Self {
        let min_x = pts.iter().map(|p| p[0]).fold(f32::MAX, f32::min) - pad;
        let min_y = pts.iter().map(|p| p[1]).fold(f32::MAX, f32::min) - pad;
        let max_x = pts.iter().map(|p| p[0]).fold(f32::MIN, f32::max) + pad;
        let max_y = pts.iter().map(|p| p[1]).fold(f32::MIN, f32::max) + pad;
        let x0 = (min_x.max(0.0) as u32).min(img.width());
        let y0 = (min_y.max(0.0) as u32).min(img.height());
        let x1 = (max_x.max(0.0).ceil() as u32).min(img.width());
        let y1 = (max_y.max(0.0).ceil() as u32).min(img.height());
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        Self { x0, y0, w, h, cov: vec![0.0; (w * h) as usize] }
    }

    fn visit(&mut self, lo: [f32; 2], hi: [f32; 2], coverage: impl Fn(f32, f32) -> f32) {
        let xs = (lo[0].max(0.0) as u32).max(self.x0);
        let ys = (lo[1].max(0.0) as u32).max(self.y0);
        let xe = (hi[0].max(0.0).ceil() as u32).min(self.x0 + self.w);
        let ye = (hi[1].max(0.0).ceil() as u32).min(self.y0 + self.h);
        for y in ys..ye {
            for x in xs..xe {
                let c = coverage(x as f32 + 0.5, y as f32 + 0.5);
                let i = ((y - self.y0) * self.w + (x - self.x0)) as usize;
                self.cov[i] = self.cov[i].max(c);
            }
        }
    }

    fn segment(&mut self, a: [f32; 2], b: [f32; 2], radius: f32) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let pad = radius + 1.0;
        let lo = [a[0].min(b[0]) - pad, a[1].min(b[1]) - pad];
        let hi = [a[0].max(b[0]) + pad, a[1].max(b[1]) + pad];
        self.visit(lo, hi, |px, py| {
            let t = if len2 > 0.0 {
                (((px - a[0]) * dx + (py - a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = (px - a[0] - t * dx).hypot(py - a[1] - t * dy);
            (radius + 0.5 - d).clamp(0.0, 1.0)
        });
    }

    fn triangle(&mut self, p: [[f32; 2]; 3]) {
        let lo = [p[0][0].min(p[1][0]).min(p[2][0]), p[0][1].min(p[1][1]).min(p[2][1])];
        let hi = [p[0][0].max(p[1][0]).max(p[2][0]), p[0][1].max(p[1][1]).max(p[2][1])];
        self.visit(lo, hi, |x, y| {
            let side = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
            let s = [side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0])];
            if s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0) {
                1.0
            } else {
                0.0
            }
        });
    }

    fn composite(&self, img: &mut RgbaImage, color: [u8; 4]) {
        for y in 0..self.h {
            for x in 0..self.w {
                let c = self.cov[(y * self.w + x) as usize];
                if c > 0.0 {
                    blend(img.get_pixel_mut(self.x0 + x, self.y0 + y), color, c);
                }
            }
        }
    }
}

fn blend(dst: &mut Rgba<u8>, color: [u8; 4], coverage: f32) {
    let a = coverage.clamp(0.0, 1.0) * color[3] as f32 / 255.0;
    for i in 0..3 {
        dst.0[i] = (color[i] as f32 * a + dst.0[i] as f32 * (1.0 - a)).round() as u8;
    }
}

fn stroke(img: &mut RgbaImage, pts: &[[f32; 2]], radius: f32, color: [u8; 4]) {
    let mut mask = Mask::new(img, pts, radius + 1.0);
    if pts.len() == 1 {
        mask.segment(pts[0], pts[0], radius);
    }
    for pair in pts.windows(2) {
        mask.segment(pair[0], pair[1], radius);
    }
    mask.composite(img, color);
}

fn arrow(img: &mut RgbaImage, from: [f32; 2], to: [f32; 2], width: f32, color: [u8; 4]) {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let head = (width * 4.0 + 6.0).min(len);
    let neck = [to[0] - ux * head, to[1] - uy * head];
    let half = head * 0.5;
    let left = [neck[0] - uy * half, neck[1] + ux * half];
    let right = [neck[0] + uy * half, neck[1] - ux * half];
    let mut mask = Mask::new(img, &[from, to, left, right], width + 1.0);
    mask.segment(from, neck, (width / 2.0).max(0.5));
    mask.triangle([to, left, right]);
    mask.composite(img, color);
}

fn mosaic(img: &mut RgbaImage, a: [f32; 2], b: [f32; 2], block: u32) {
    let clamp = |v: f32, max: u32| (v.max(0.0) as u32).min(max);
    let x0 = clamp(a[0].min(b[0]), img.width());
    let y0 = clamp(a[1].min(b[1]), img.height());
    let x1 = clamp(a[0].max(b[0]).ceil(), img.width());
    let y1 = clamp(a[1].max(b[1]).ceil(), img.height());
    for by in (y0..y1).step_by(block as usize) {
        for bx in (x0..x1).step_by(block as usize) {
            let (ex, ey) = ((bx + block).min(x1), (by + block).min(y1));
            let mut sum = [0u64; 3];
            for y in by..ey {
                for x in bx..ex {
                    for i in 0..3 {
                        sum[i] += img.get_pixel(x, y).0[i] as u64;
                    }
                }
            }
            let n = ((ex - bx) * (ey - by)).max(1) as u64;
            let avg = Rgba([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
            for y in by..ey {
                for x in bx..ex {
                    img.put_pixel(x, y, avg);
                }
            }
        }
    }
}

static FONTS: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db
});
static GLYPH_FACES: LazyLock<Mutex<HashMap<char, Option<fontdb::ID>>>> = LazyLock::new(Default::default);

fn has_glyph(id: fontdb::ID, ch: char) -> bool {
    FONTS
        .with_face_data(id, |data, index| {
            FontRef::try_from_slice_and_index(data, index).is_ok_and(|f| f.glyph_id(ch).0 != 0)
        })
        .unwrap_or(false)
}

/// Pick a system face containing `ch`, preferring fonts with CJK coverage.
fn face_for(ch: char) -> Option<fontdb::ID> {
    const PREFERRED: [&str; 8] = [
        "Noto Sans CJK SC",
        "PingFang SC",
        "Microsoft YaHei",
        "Yu Gothic",
        "Noto Sans",
        "Helvetica",
        "Arial",
        "DejaVu Sans",
    ];
    let mut cache = GLYPH_FACES.lock().unwrap_or_else(|e| e.into_inner());
    *cache.entry(ch).or_insert_with(|| {
        PREFERRED
            .iter()
            .filter_map(|name| {
                FONTS.query(&fontdb::Query {
                    families: &[fontdb::Family::Name(name)],
                    ..Default::default()
                })
            })
            .chain(FONTS.faces().map(|f| f.id))
            .find(|id| has_glyph(*id, ch))
    })
}

fn draw_text(img: &mut RgbaImage, text: &str, at: [f32; 2], size: f32, color: [u8; 4]) {
    let mut pen_x = at[0];
    for ch in text.chars() {
        let Some(id) = face_for(ch) else {
            continue;
        };
        let advance = FONTS.with_face_data(id, |data, index| {
            let font = FontRef::try_from_slice_and_index(data, index).ok()?;
            let scaled = font.as_scaled(size);
            let gid = font.glyph_id(ch);
            let glyph = gid.with_scale_and_position(size, point(pen_x, at[1] + scaled.ascent()));
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, c| {
                    let x = bounds.min.x as i32 + gx as i32;
                    let y = bounds.min.y as i32 + gy as i32;
                    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
                        blend(img.get_pixel_mut(x as u32, y as u32), color, c);
                    }
                });
            }
            Some(scaled.h_advance(gid))
        });
        pen_x += advance.flatten().unwrap_or(size / 2.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ann(tool: Tool, points: Vec<[f32; 2]>) -> Annotation {
        Annotation { tool, points, color: [255, 0, 0, 255], width: 4.0, text: String::new() }
    }

    #[test]
    fn shapes_draw_and_round_trip() {
        let base = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 255]));
        let line = ann(Tool::Line, vec![[5.0, 32.0], [60.0, 32.0]]);
        assert_eq!(flatten(&base, std::slice::from_ref(&line)).get_pixel(30, 32).0, [255, 0, 0, 255]);
        let json = serde_json::to_string(&line).unwrap();
        assert_eq!(serde_json::from_str::<Annotation>(&json).unwrap().points, line.points);
    }

    #[test]
    fn mosaic_destroys_detail_and_offscreen_is_safe() {
        let base = RgbaImage::from_fn(32, 32, |x, y| {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            Rgba([v, v, v, 255])
        });
        let out = flatten(&base, &[ann(Tool::Mosaic, vec![[0.0, 0.0], [32.0, 32.0]])]);
        assert_eq!(out.get_pixel(0, 0), out.get_pixel(1, 0));
        flatten(&base, &[ann(Tool::Arrow, vec![[-90.0, -90.0], [200.0, 200.0]])]);
        flatten(&base, &[ann(Tool::Pen, vec![[500.0, 500.0]])]);
    }
}
