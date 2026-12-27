//! Multi-monitor capture built on the `screenshots` crate.

use anyhow::{anyhow, Result};
use image::{imageops, RgbaImage};
use screenshots::Screen;

pub struct Shot {
    /// Monitor origin in the OS's desktop coordinate space.
    pub x: i32,
    pub y: i32,
    /// Image pixels per desktop coordinate unit.
    pub density: f32,
    pub image: RgbaImage,
}

/// Captures every monitor, ordered left to right then top to bottom.
pub fn capture_all() -> Result<Vec<Shot>> {
    let mut shots = Vec::new();
    for screen in Screen::all()? {
        let captured = screen.capture()?;
        let (w, h) = captured.dimensions();
        // Rebuild from raw bytes: `screenshots` may use another `image` version.
        let image = RgbaImage::from_raw(w, h, captured.into_raw())
            .ok_or_else(|| anyhow!("capture returned a truncated buffer"))?;
        let info = screen.display_info;
        shots.push(Shot {
            x: info.x,
            y: info.y,
            density: w as f32 / (info.width.max(1) as f32),
            image,
        });
    }
    if shots.is_empty() {
        return Err(anyhow!("no monitors found"));
    }
    shots.sort_by_key(|s| (s.x, s.y));
    Ok(shots)
}

/// Joins all monitors into one virtual-desktop image.
pub fn stitch(shots: &[Shot]) -> RgbaImage {
    let k = shots.iter().map(|s| s.density).fold(1.0f32, f32::max);
    let placed: Vec<(i64, i64, RgbaImage)> = shots
        .iter()
        .map(|s| {
            let zoom = k / s.density;
            let w = (s.image.width() as f32 * zoom).round() as u32;
            let h = (s.image.height() as f32 * zoom).round() as u32;
            let image = if (w, h) == s.image.dimensions() {
                s.image.clone()
            } else {
                imageops::resize(&s.image, w, h, imageops::FilterType::Triangle)
            };
            ((s.x as f32 * k) as i64, (s.y as f32 * k) as i64, image)
        })
        .collect();
    let left = placed.iter().map(|p| p.0).min().unwrap_or(0);
    let top = placed.iter().map(|p| p.1).min().unwrap_or(0);
    let right = placed.iter().map(|p| p.0 + p.2.width() as i64).max().unwrap_or(1);
    let bottom = placed.iter().map(|p| p.1 + p.2.height() as i64).max().unwrap_or(1);
    let mut canvas = RgbaImage::new((right - left).max(1) as u32, (bottom - top).max(1) as u32);
    for (x, y, image) in &placed {
        imageops::replace(&mut canvas, image, x - left, y - top);
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitch_handles_negative_origins() {
        let shot = |x, v| Shot {
            x,
            y: 0,
            density: 1.0,
            image: RgbaImage::from_pixel(10, 5, image::Rgba([v, 0, 0, 255])),
        };
        let all = stitch(&[shot(-10, 1), shot(0, 2)]);
        assert_eq!(all.dimensions(), (20, 5));
        assert_eq!((all.get_pixel(0, 0).0[0], all.get_pixel(19, 4).0[0]), (1, 2));
    }
}
