//! Serializable annotations and their rasterizer. The editor preview and the
//! exported image both go through `render`, so they cannot drift apart.

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::geometry::RectF;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    Rect,
    Ellipse,
    Line,
    Arrow,
    Pen,
    Marker,
    Mosaic,
    Redact,
    Text,
    Step,
}

impl Tool {
    pub const ALL: [(Tool, &'static str); 10] = [
        (Tool::Rect, "Rect"),
        (Tool::Ellipse, "Ellipse"),
        (Tool::Line, "Line"),
        (Tool::Arrow, "Arrow"),
        (Tool::Pen, "Pen"),
        (Tool::Marker, "Marker"),
        (Tool::Mosaic, "Mosaic"),
        (Tool::Redact, "Redact"),
        (Tool::Text, "Text"),
        (Tool::Step, "Step"),
    ];

    /// Tools used to hide information.
    pub fn conceals(self) -> bool {
        matches!(self, Tool::Mosaic | Tool::Redact)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub tool: Tool,
    /// Image pixel coordinates.
    pub points: Vec<(f32, f32)>,
    pub color: [u8; 4],
    pub width: f32,
    #[serde(default)]
    pub text: String,
}

impl Annotation {
    pub fn translated(&self, dx: f32, dy: f32) -> Self {
        let mut out = self.clone();
        for p in &mut out.points {
            *p = (p.0 + dx, p.1 + dy);
        }
        out
    }
}

pub fn render(base: &RgbaImage, items: &[Annotation], font: Option<&FontVec>) -> RgbaImage {
    let mut img = base.clone();
    for item in items {
        draw(&mut img, item, font);
    }
    img
}

fn draw(img: &mut RgbaImage, a: &Annotation, font: Option<&FontVec>) {
    let (Some(&start), Some(&end)) = (a.points.first(), a.points.last()) else {
        return;
    };
    let rect = RectF::from_corners(start, end);
    match a.tool {
        Tool::Line => stroke(img, &[start, end], a.width, a.color),
        Tool::Pen => stroke(img, &a.points, a.width, a.color),
        Tool::Rect => {
            let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
            stroke(img, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)], a.width, a.color);
        }
        Tool::Ellipse => {
            let (rx, ry) = (rect.w / 2.0, rect.h / 2.0);
            let pts: Vec<_> = (0..=120)
                .map(|i| {
                    let t = i as f32 / 120.0 * std::f32::consts::TAU;
                    (rect.x + rx + rx * t.cos(), rect.y + ry + ry * t.sin())
                })
                .collect();
            stroke(img, &pts, a.width, a.color);
        }
        Tool::Arrow => {
            let angle = (end.1 - start.1).atan2(end.0 - start.0);
            let head = a.width * 4.0 + 6.0;
            let wing = |d: f32| (end.0 - head * (angle + d).cos(), end.1 - head * (angle + d).sin());
            stroke(img, &[start, end], a.width, a.color);
            stroke(img, &[wing(0.5), end, wing(-0.5)], a.width, a.color);
        }
        Tool::Marker => {
            let mut color = a.color;
            color[3] = 90;
            fill(img, rect, color);
        }
        Tool::Redact => fill(img, rect, [0, 0, 0, 255]),
        Tool::Mosaic => mosaic(img, rect, (a.width * 4.0).max(10.0) as u32),
        Tool::Text => {
            if let Some(font) = font {
                text(img, font, &a.text, start, a.width * 6.0 + 10.0, a.color);
            }
        }
        Tool::Step => {
            let r = a.width * 3.0 + 10.0;
            stroke(img, &[start, start], r * 2.0, a.color);
            if let Some(font) = font {
                let size = r * 1.4;
                let x = start.0 - a.text.chars().count() as f32 * size * 0.25;
                text(img, font, &a.text, (x, start.1 - size * 0.55), size, [255, 255, 255, 255]);
            }
        }
    }
}

fn blend(img: &mut RgbaImage, x: u32, y: u32, color: [u8; 4], coverage: f32) {
    let alpha = coverage.clamp(0.0, 1.0) * color[3] as f32 / 255.0;
    let Rgba(dst) = img.get_pixel_mut(x, y);
    for i in 0..3 {
        dst[i] = (color[i] as f32 * alpha + dst[i] as f32 * (1.0 - alpha)).round() as u8;
    }
    dst[3] = dst[3].max((alpha * 255.0) as u8);
}

fn fill(img: &mut RgbaImage, rect: RectF, color: [u8; 4]) {
    if let Some((x0, y0, w, h)) = rect.to_pixels(img.width(), img.height()) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                blend(img, x, y, color, 1.0);
            }
        }
    }
}

/// Anti-aliased polyline. Coverage is accumulated in a mask first so that
/// overlapping segments do not darken translucent strokes.
fn stroke(img: &mut RgbaImage, pts: &[(f32, f32)], width: f32, color: [u8; 4]) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut mask = std::collections::HashMap::<(u32, u32), f32>::new();
    let pad = width / 2.0 + 1.0;
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let x0 = (a.0.min(b.0) - pad).max(0.0) as usize;
        let y0 = (a.1.min(b.1) - pad).max(0.0) as usize;
        let x1 = ((a.0.max(b.0) + pad).max(0.0) as usize + 1).min(w);
        let y1 = ((a.1.max(b.1) + pad).max(0.0) as usize + 1).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = if len2 > 0.0 {
                    (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let dist = (px - a.0 - t * dx).hypot(py - a.1 - t * dy);
                let cover = (width / 2.0 + 0.5 - dist).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let slot = mask.entry((x as u32, y as u32)).or_insert(0.0);
                    *slot = slot.max(cover);
                }
            }
        }
    }
    for ((x, y), cover) in mask {
        blend(img, x, y, color, cover);
    }
}

fn mosaic(img: &mut RgbaImage, rect: RectF, block: u32) {
    let Some((x0, y0, w, h)) = rect.to_pixels(img.width(), img.height()) else {
        return;
    };
    for by in (y0..y0 + h).step_by(block as usize) {
        for bx in (x0..x0 + w).step_by(block as usize) {
            let (ex, ey) = ((bx + block).min(x0 + w), (by + block).min(y0 + h));
            let mut sum = [0u64; 4];
            for y in by..ey {
                for x in bx..ex {
                    for (s, v) in sum.iter_mut().zip(img.get_pixel(x, y).0) {
                        *s += v as u64;
                    }
                }
            }
            let n = ((ex - bx) * (ey - by)) as u64;
            let avg = Rgba(sum.map(|s| (s / n) as u8));
            for y in by..ey {
                for x in bx..ex {
                    img.put_pixel(x, y, avg);
                }
            }
        }
    }
}

fn text(img: &mut RgbaImage, font: &FontVec, s: &str, at: (f32, f32), size: f32, color: [u8; 4]) {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut x = at.0;
    let baseline = at.1 + scaled.ascent();
    for ch in s.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(size, point(x, baseline));
        x += scaled.h_advance(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, cover| {
                let px = bounds.min.x as i64 + gx as i64;
                let py = bounds.min.y as i64 + gy as i64;
                if px >= 0 && py >= 0 && px < img.width() as i64 && py < img.height() as i64 {
                    blend(img, px as u32, py as u32, color, cover);
                }
            });
        }
    }
}

/// Loads a font for text annotations, preferring ones with CJK coverage.
pub fn load_font(preferred: Option<&std::path::Path>) -> Option<FontVec> {
    let known = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/meiryo.ttc",
        "C:/Windows/Fonts/arial.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    preferred
        .into_iter()
        .chain(known.iter().map(std::path::Path::new))
        .find_map(|path| FontVec::try_from_vec_and_index(std::fs::read(path).ok()?, 0).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(tool: Tool) -> Annotation {
        Annotation {
            tool,
            points: vec![(2.0, 2.0), (18.0, 18.0)],
            color: [255, 0, 0, 255],
            width: 2.0,
            text: String::new(),
        }
    }

    #[test]
    fn line_and_redact_change_only_their_area() {
        let base = RgbaImage::from_pixel(20, 20, Rgba([255, 255, 255, 255]));
        let line = render(&base, &[item(Tool::Line)], None);
        assert_eq!(line.get_pixel(10, 10).0, [255, 0, 0, 255]);
        assert_eq!(line.get_pixel(18, 2).0, [255, 255, 255, 255]);
        let redacted = render(&base, &[item(Tool::Redact)], None);
        assert_eq!(redacted.get_pixel(5, 12).0, [0, 0, 0, 255]);
        assert_eq!(redacted.get_pixel(0, 0).0, [255, 255, 255, 255]);
    }

    #[test]
    fn serde_round_trip() {
        let a = item(Tool::Arrow);
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Annotation>(&json).unwrap(), a);
    }
}
