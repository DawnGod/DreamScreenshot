use anyhow::{Context as _, Result};
use image::RgbaImage;

/// One monitor, captured at physical resolution.
pub struct Shot {
    pub image: RgbaImage,
    pub x: i32,
    pub y: i32,
    pub scale: f32,
}

pub fn capture_all() -> Result<Vec<Shot>> {
    let mut shots = Vec::new();
    for screen in screenshots::Screen::all()? {
        let info = screen.display_info;
        let captured = screen.capture()?;
        let (w, h) = (captured.width(), captured.height());
        // Rebuild from raw bytes so we do not depend on which `image` version
        // the capture crate links.
        let image = RgbaImage::from_raw(w, h, captured.into_raw()).context("bad capture buffer")?;
        shots.push(Shot {
            image,
            x: info.x,
            y: info.y,
            scale: info.scale_factor,
        });
    }
    anyhow::ensure!(!shots.is_empty(), "no monitors found");
    Ok(shots)
}
