use image::{Rgba, RgbaImage};

use crate::annotation::{Annotation, AnnotationKind, Point};

/// Paints the raster-safe annotation kinds onto an RGBA screenshot.
///
/// The F1 capture overlay currently creates rectangle, ellipse, arrow and
/// freehand annotations. Text is deliberately left out here because its raster output
/// must use the same font and shaping pipeline as the live GPUI preview.
pub fn draw_annotations(image: &mut RgbaImage, annotations: &[Annotation]) {
    for annotation in annotations {
        let color = parse_color(&annotation.color);
        let thickness = annotation.stroke_width.round().clamp(1.0, 32.0) as u32;

        match &annotation.kind {
            AnnotationKind::Rectangle {
                x,
                y,
                width,
                height,
            } => {
                if ![x, y, width, height].iter().all(|value| value.is_finite())
                    || *width <= 0.0
                    || *height <= 0.0
                {
                    continue;
                }

                let left = x.round() as i32;
                let top = y.round() as i32;
                let right = (x + width).round() as i32;
                let bottom = (y + height).round() as i32;
                draw_segment(image, left, top, right, top, thickness, color);
                draw_segment(image, right, top, right, bottom, thickness, color);
                draw_segment(image, right, bottom, left, bottom, thickness, color);
                draw_segment(image, left, bottom, left, top, thickness, color);
            }
            AnnotationKind::Ellipse {
                x,
                y,
                width,
                height,
            } => {
                if ![x, y, width, height].iter().all(|value| value.is_finite())
                    || *width <= 0.0
                    || *height <= 0.0
                {
                    continue;
                }

                let center_x = *x + *width * 0.5;
                let center_y = *y + *height * 0.5;
                let radius_x = *width * 0.5;
                let radius_y = *height * 0.5;
                let segments = 64;
                let mut previous = (center_x + radius_x, center_y);

                for index in 1..=segments {
                    let angle = std::f32::consts::TAU * index as f32 / segments as f32;
                    let next = (
                        center_x + radius_x * angle.cos(),
                        center_y + radius_y * angle.sin(),
                    );
                    draw_segment(
                        image,
                        previous.0.round() as i32,
                        previous.1.round() as i32,
                        next.0.round() as i32,
                        next.1.round() as i32,
                        thickness,
                        color,
                    );
                    previous = next;
                }
            }
            AnnotationKind::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            } => {
                if ![from_x, from_y, to_x, to_y]
                    .iter()
                    .all(|value| value.is_finite())
                {
                    continue;
                }

                let x1 = *from_x;
                let y1 = *from_y;
                let x2 = *to_x;
                let y2 = *to_y;
                draw_segment(
                    image,
                    x1.round() as i32,
                    y1.round() as i32,
                    x2.round() as i32,
                    y2.round() as i32,
                    thickness,
                    color,
                );

                let dx = x2 - x1;
                let dy = y2 - y1;
                let length = (dx * dx + dy * dy).sqrt();
                if length <= f32::EPSILON {
                    continue;
                }

                let head_length = (10.0 + thickness as f32 * 2.0).clamp(8.0, 24.0);
                let angle = dy.atan2(dx);
                let spread = 0.52_f32;
                for side in [-1.0_f32, 1.0_f32] {
                    let head_angle = angle + std::f32::consts::PI + side * spread;
                    let head_x = x2 + head_length * head_angle.cos();
                    let head_y = y2 + head_length * head_angle.sin();
                    draw_segment(
                        image,
                        x2.round() as i32,
                        y2.round() as i32,
                        head_x.round() as i32,
                        head_y.round() as i32,
                        thickness,
                        color,
                    );
                }
            }
            AnnotationKind::Freehand { points } => {
                for segment in points.windows(2) {
                    if ![
                        segment[0].x,
                        segment[0].y,
                        segment[1].x,
                        segment[1].y,
                    ]
                    .iter()
                    .all(|value| value.is_finite())
                    {
                        continue;
                    }

                    draw_segment(
                        image,
                        segment[0].x.round() as i32,
                        segment[0].y.round() as i32,
                        segment[1].x.round() as i32,
                        segment[1].y.round() as i32,
                        thickness,
                        color,
                    );
                }
            }
            AnnotationKind::Text { .. } => {
                // Text is not emitted by the F1 overlay yet; keep the variant
                // explicit so adding a text tool cannot silently change output.
            }
        }
    }
}

fn parse_color(value: &str) -> Rgba<u8> {
    let normalized = value.trim().trim_start_matches('#');
    let parsed = u32::from_str_radix(normalized, 16).unwrap_or(0xff595e);
    Rgba([
        ((parsed >> 16) & 0xff) as u8,
        ((parsed >> 8) & 0xff) as u8,
        (parsed & 0xff) as u8,
        255,
    ])
}

fn draw_segment(
    image: &mut RgbaImage,
    mut x0: i32,
    mut y0: i32,
    x1: i32,
    y1: i32,
    thickness: u32,
    color: Rgba<u8>,
) {
    if image.width() == 0 || image.height() == 0 {
        return;
    }

    // All points originate from pointer coordinates in the screenshot and are
    // bounded by the image dimensions. Clamp defensively before Bresenham so a
    // malformed annotation cannot cause an unbounded loop.
    let max_x = image.width().saturating_sub(1) as i32;
    let max_y = image.height().saturating_sub(1) as i32;
    x0 = x0.clamp(-32, max_x.saturating_add(32));
    y0 = y0.clamp(-32, max_y.saturating_add(32));
    let x1 = x1.clamp(-32, max_x.saturating_add(32));
    let y1 = y1.clamp(-32, max_y.saturating_add(32));

    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let radius = (thickness.saturating_add(1) / 2).min(16) as i32;

    loop {
        draw_disc(image, x0, y0, radius, color);

        if x0 == x1 && y0 == y1 {
            break;
        }

        let doubled_error = error.saturating_mul(2);
        if doubled_error >= dy {
            error += dy;
            x0 += sx;
        }
        if doubled_error <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

fn draw_disc(image: &mut RgbaImage, center_x: i32, center_y: i32, radius: i32, color: Rgba<u8>) {
    let min_x = (center_x - radius).max(0);
    let max_x = (center_x + radius).min(image.width() as i32 - 1);
    let min_y = (center_y - radius).max(0);
    let max_y = (center_y + radius).min(image.height() as i32 - 1);
    let radius_squared = radius * radius;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x - center_x;
            let dy = y - center_y;
            if dx * dx + dy * dy <= radius_squared {
                image.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn annotation(kind: AnnotationKind, color: &str, stroke_width: f32) -> Annotation {
        Annotation {
            id: Uuid::new_v4(),
            kind,
            color: color.to_owned(),
            stroke_width,
        }
    }

    #[test]
    fn rectangle_is_composited_into_output_pixels() {
        let mut image = RgbaImage::new(24, 20);
        let item = annotation(
            AnnotationKind::Rectangle {
                x: 4.0,
                y: 3.0,
                width: 12.0,
                height: 10.0,
            },
            "ff0000",
            1.0,
        );

        draw_annotations(&mut image, &[item]);

        assert_eq!(image.get_pixel(4, 3), &Rgba([255, 0, 0, 255]));
        assert_eq!(image.get_pixel(10, 8), &Rgba([0, 0, 0, 0]));
        assert_eq!(image.get_pixel(16, 13), &Rgba([255, 0, 0, 255]));
    }

    #[test]
    fn ellipse_outline_is_composited_without_filling_the_center() {
        let mut image = RgbaImage::new(40, 30);
        let item = annotation(
            AnnotationKind::Ellipse {
                x: 5.0,
                y: 5.0,
                width: 25.0,
                height: 15.0,
            },
            "00ff00",
            1.0,
        );

        draw_annotations(&mut image, &[item]);

        assert!((10..=15).any(|y| image.get_pixel(5, y)[3] == 255));
        assert_eq!(image.get_pixel(17, 12)[3], 0);
    }

    #[test]
    fn freehand_segments_are_clipped_to_image_bounds() {
        let mut image = RgbaImage::new(12, 12);
        let item = annotation(
            AnnotationKind::Freehand {
                points: vec![
                    Point { x: -20.0, y: 6.0 },
                    Point { x: 20.0, y: 6.0 },
                ],
            },
            "00ff00",
            2.0,
        );

        draw_annotations(&mut image, &[item]);

        assert_eq!(image.get_pixel(0, 6), &Rgba([0, 255, 0, 255]));
        assert_eq!(image.get_pixel(11, 6), &Rgba([0, 255, 0, 255]));
    }

    #[test]
    fn invalid_color_uses_a_safe_default() {
        assert_eq!(parse_color("not-hex"), Rgba([255, 89, 94, 255]));
    }
}
