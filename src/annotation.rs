use anyhow::{Context, Result, bail};
use fontdue::{Font, FontSettings};
use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use uuid::Uuid;

/// Annotation coordinates use source-image pixels, never fitted preview coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: Uuid,
    pub kind: AnnotationKind,
    /// Hex color: #RGB, #RRGGBB or #RRGGBBAA.
    pub color: String,
    pub stroke_width: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AnnotationKind {
    Rectangle {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Arrow {
        from_x: f32,
        from_y: f32,
        to_x: f32,
        to_y: f32,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        font_size: f32,
    },
    Freehand {
        points: Vec<Point>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Annotation {
    pub fn new(kind: AnnotationKind, color: impl Into<String>, stroke_width: f32) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            color: color.into(),
            stroke_width,
        }
    }
}

/// Render annotations into a new RGBA image. The input image is never mutated.
///
/// Text uses a system font. On Windows the Microsoft YaHei font is preferred
/// so Chinese annotations render correctly; Arial and common Linux/macOS fonts
/// are fallbacks. Call `render_annotations_with_font` to provide an explicit
/// font when deterministic typography is required.
pub fn render_annotations(
    image: &DynamicImage,
    annotations: &[Annotation],
) -> Result<DynamicImage> {
    let needs_font = annotations
        .iter()
        .any(|a| matches!(&a.kind, AnnotationKind::Text { .. }));
    let font = if needs_font {
        Some(load_system_font()?)
    } else {
        None
    };
    render_annotations_with_font(image, annotations, font.as_ref())
}

/// Render with an optional caller-supplied font. A font is required only when
/// at least one text annotation exists.
pub fn render_annotations_with_font(
    image: &DynamicImage,
    annotations: &[Annotation],
    font: Option<&Font>,
) -> Result<DynamicImage> {
    if image.width() == 0 || image.height() == 0 {
        bail!("cannot annotate an empty image");
    }

    let mut output = image.to_rgba8();
    for annotation in annotations {
        let color = parse_color(&annotation.color)
            .with_context(|| format!("invalid annotation color '{}'", annotation.color))?;
        let stroke = safe_stroke(annotation.stroke_width, output.width(), output.height());

        match &annotation.kind {
            AnnotationKind::Rectangle {
                x,
                y,
                width,
                height,
            } => {
                draw_rectangle(&mut output, *x, *y, *width, *height, stroke, color);
            }
            AnnotationKind::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                draw_arrow(
                    &mut output,
                    (*from_x, *from_y),
                    (*to_x, *to_y),
                    stroke,
                    color,
                );
            }
            AnnotationKind::Text {
                x,
                y,
                text,
                font_size,
            } => {
                let font = font.context("text annotations require a usable system font")?;
                draw_text(&mut output, font, *x, *y, text, *font_size, color);
            }
            AnnotationKind::Freehand { points } => {
                draw_freehand(&mut output, points, stroke, color);
            }
        }
    }

    Ok(DynamicImage::ImageRgba8(output))
}

/// Parse #RGB, #RRGGBB, or #RRGGBBAA.
pub fn parse_color(value: &str) -> Result<Rgba<u8>> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if !hex.is_ascii() {
        bail!("hex colors must contain ASCII digits");
    }
    let (r, g, b, a) = match hex.len() {
        3 => {
            let mut c = hex.chars();
            let r = expand_nibble(c.next().unwrap())?;
            let g = expand_nibble(c.next().unwrap())?;
            let b = expand_nibble(c.next().unwrap())?;
            (r, g, b, 255)
        }
        6 | 8 => {
            let r = u8::from_str_radix(&hex[0..2], 16)?;
            let g = u8::from_str_radix(&hex[2..4], 16)?;
            let b = u8::from_str_radix(&hex[4..6], 16)?;
            let a = if hex.len() == 8 {
                u8::from_str_radix(&hex[6..8], 16)?
            } else {
                255
            };
            (r, g, b, a)
        }
        _ => bail!("expected #RGB, #RRGGBB, or #RRGGBBAA"),
    };
    Ok(Rgba([r, g, b, a]))
}

fn expand_nibble(value: char) -> Result<u8> {
    let nibble = value.to_digit(16).context("invalid hex color digit")? as u8;
    Ok(nibble * 17)
}

fn safe_stroke(value: f32, width: u32, height: u32) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        return 1;
    }
    value.round().clamp(1.0, width.min(height).max(1) as f32) as u32
}

fn clamp_point(image: &RgbaImage, x: f32, y: f32) -> Option<(f32, f32)> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    // Clipping points to the canvas keeps drawing work bounded even for
    // malformed annotation coordinates from imported JSON.
    Some((
        x.clamp(0.0, image.width().saturating_sub(1) as f32),
        y.clamp(0.0, image.height().saturating_sub(1) as f32),
    ))
}

fn blend_pixel(image: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>, coverage: f32) {
    if x < 0 || y < 0 || x >= image.width() as i32 || y >= image.height() as i32 {
        return;
    }
    let coverage = coverage.clamp(0.0, 1.0);
    let src_alpha = (color[3] as f32 / 255.0) * coverage;
    if src_alpha <= 0.0 {
        return;
    }

    let pixel = image.get_pixel_mut(x as u32, y as u32);
    let dst_alpha = pixel[3] as f32 / 255.0;
    let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);

    if out_alpha <= 0.0 {
        *pixel = Rgba([0, 0, 0, 0]);
        return;
    }

    for channel in 0..3 {
        let src = color[channel] as f32;
        let dst = pixel[channel] as f32;
        pixel[channel] = ((src * src_alpha + dst * dst_alpha * (1.0 - src_alpha)) / out_alpha)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    pixel[3] = (out_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_disc(image: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: Rgba<u8>) {
    if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() {
        return;
    }
    let radius = radius.max(0.5);
    let left = (cx - radius - 1.0).floor().max(0.0) as i32;
    let right = (cx + radius + 1.0).ceil().min(image.width() as f32 - 1.0) as i32;
    let top = (cy - radius - 1.0).floor().max(0.0) as i32;
    let bottom = (cy + radius + 1.0).ceil().min(image.height() as f32 - 1.0) as i32;
    let edge = radius + 0.5;

    for y in top..=bottom {
        for x in left..=right {
            let distance =
                (((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)) as f32).sqrt();
            let coverage = (edge - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend_pixel(image, x, y, color, coverage);
            }
        }
    }
}

fn draw_line(
    image: &mut RgbaImage,
    from: (f32, f32),
    to: (f32, f32),
    stroke: u32,
    color: Rgba<u8>,
) {
    let Some((x0, y0)) = clamp_point(image, from.0, from.1) else {
        return;
    };
    let Some((x1, y1)) = clamp_point(image, to.0, to.1) else {
        return;
    };
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
    let radius = stroke as f32 / 2.0;

    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        draw_disc(image, x0 + dx * t, y0 + dy * t, radius, color);
    }
}

fn draw_rectangle(
    image: &mut RgbaImage,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    stroke: u32,
    color: Rgba<u8>,
) {
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return;
    }
    let x2 = x + width;
    let y2 = y + height;
    if !x2.is_finite() || !y2.is_finite() {
        return;
    }
    draw_line(image, (x, y), (x2, y), stroke, color);
    draw_line(image, (x2, y), (x2, y2), stroke, color);
    draw_line(image, (x2, y2), (x, y2), stroke, color);
    draw_line(image, (x, y2), (x, y), stroke, color);
}

fn draw_arrow(
    image: &mut RgbaImage,
    from: (f32, f32),
    to: (f32, f32),
    stroke: u32,
    color: Rgba<u8>,
) {
    if !from.0.is_finite() || !from.1.is_finite() || !to.0.is_finite() || !to.1.is_finite() {
        return;
    }
    draw_line(image, from, to, stroke, color);
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let length = dx.hypot(dy);
    if length < 0.5 {
        return;
    }

    let angle = dy.atan2(dx);
    let head = (stroke as f32 * 4.0).max(9.0).min(length * 0.75);
    let spread = 0.55_f32;
    let left = (
        to.0 - head * (angle - spread).cos(),
        to.1 - head * (angle - spread).sin(),
    );
    let right = (
        to.0 - head * (angle + spread).cos(),
        to.1 - head * (angle + spread).sin(),
    );
    draw_line(image, to, left, stroke, color);
    draw_line(image, to, right, stroke, color);
}

fn draw_freehand(image: &mut RgbaImage, points: &[Point], stroke: u32, color: Rgba<u8>) {
    match points {
        [] => {}
        [point] => {
            if let Some((x, y)) = clamp_point(image, point.x, point.y) {
                draw_disc(image, x, y, stroke as f32 / 2.0, color);
            }
        }
        _ => {
            for pair in points.windows(2) {
                draw_line(
                    image,
                    (pair[0].x, pair[0].y),
                    (pair[1].x, pair[1].y),
                    stroke,
                    color,
                );
            }
        }
    }
}

fn draw_text(
    image: &mut RgbaImage,
    font: &Font,
    x: f32,
    y: f32,
    text: &str,
    font_size: f32,
    color: Rgba<u8>,
) {
    if !x.is_finite() || !y.is_finite() || !font_size.is_finite() || text.is_empty() {
        return;
    }
    let size = font_size.clamp(1.0, 512.0);
    let line_height = size * 1.25;
    let mut pen_x = x;
    let mut baseline_y = y + size;

    for character in text.chars() {
        if character == '\n' {
            pen_x = x;
            baseline_y += line_height;
            continue;
        }
        if character == '\r' {
            continue;
        }

        let (metrics, bitmap) = font.rasterize(character, size);
        let left = pen_x + metrics.xmin as f32;
        let top = baseline_y - metrics.ymin as f32 - metrics.height as f32;

        for gy in 0..metrics.height {
            for gx in 0..metrics.width {
                let coverage = bitmap[gy * metrics.width + gx] as f32 / 255.0;
                if coverage > 0.0 {
                    let px = (left + gx as f32).round() as i32;
                    let py = (top + gy as f32).round() as i32;
                    blend_pixel(image, px, py, color, coverage);
                }
            }
        }
        pen_x += metrics.advance_width;
    }
}

fn load_system_font() -> Result<Font> {
    let candidates = system_font_candidates();
    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
                return Ok(font);
            }
        }
    }
    bail!(
        "no supported system font was found; install Arial, Microsoft YaHei, Segoe UI, or DejaVu Sans"
    )
}

fn system_font_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        vec![
            PathBuf::from(r"C:\Windows\Fonts\msyh.ttc"),
            PathBuf::from(r"C:\Windows\Fonts\msyh.ttf"),
            PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
            PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        vec![
            PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
            PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf"),
            PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
        ]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        vec![
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            PathBuf::from("/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", unix)))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn parses_short_and_long_hex_colors() {
        assert_eq!(parse_color("#f08").unwrap().0, [255, 0, 136, 255]);
        assert_eq!(parse_color("#11223380").unwrap().0, [17, 34, 51, 128]);
        assert!(parse_color("not-a-color").is_err());
    }

    #[test]
    fn rectangle_and_arrow_are_baked_into_output() {
        let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0])));
        let annotations = vec![
            Annotation::new(
                AnnotationKind::Rectangle {
                    x: 5.0,
                    y: 5.0,
                    width: 20.0,
                    height: 18.0,
                },
                "#ff0000",
                2.0,
            ),
            Annotation::new(
                AnnotationKind::Arrow {
                    from_x: 30.0,
                    from_y: 30.0,
                    to_x: 55.0,
                    to_y: 50.0,
                },
                "#00ff00",
                2.0,
            ),
        ];

        let rendered = render_annotations_with_font(&image, &annotations, None)
            .unwrap()
            .to_rgba8();
        assert_ne!(rendered.get_pixel(5, 5).0, [0, 0, 0, 0]);
        assert_ne!(rendered.get_pixel(40, 38).0, [0, 0, 0, 0]);
        assert_eq!(image.to_rgba8().get_pixel(5, 5).0, [0, 0, 0, 0]);
    }

    #[test]
    fn freehand_single_point_renders_a_dot() {
        let image = DynamicImage::new_rgba8(16, 16);
        let annotation = Annotation::new(
            AnnotationKind::Freehand {
                points: vec![Point { x: 8.0, y: 8.0 }],
            },
            "#3366ff",
            4.0,
        );
        let rendered = render_annotations_with_font(&image, &[annotation], None)
            .unwrap()
            .to_rgba8();
        assert_ne!(rendered.get_pixel(8, 8).0[3], 0);
    }
}
