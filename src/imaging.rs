use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageFormat, RgbaImage, imageops};

/// GPUI expects BGRA pixel order.
pub fn render_image(img: &RgbaImage) -> Arc<RenderImage> {
    let mut bgra = img.clone();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(bgra)]))
}

pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    Ok(image::load_from_memory(bytes)?.to_rgba8())
}

pub fn thumbnail(img: &RgbaImage) -> Result<Vec<u8>> {
    let small = DynamicImage::ImageRgba8(img.clone()).thumbnail(240, 140);
    encode_png(&small.to_rgba8())
}

/// Crop with the rectangle clamped to the image; never returns an empty image.
pub fn crop(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> RgbaImage {
    let x = x.min(img.width().saturating_sub(1));
    let y = y.min(img.height().saturating_sub(1));
    let w = w.clamp(1, img.width() - x);
    let h = h.clamp(1, img.height() - y);
    imageops::crop_imm(img, x, y, w, h).to_image()
}

/// Save as png, jpg, webp or bmp, chosen by `format`.
pub fn save(img: &RgbaImage, dir: &Path, format: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let path = dir.join(format!("shot-{stamp}.{format}"));
    if format == "jpg" {
        DynamicImage::ImageRgba8(img.clone()).to_rgb8().save(&path)?;
    } else {
        img.save(&path)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_is_clamped() {
        let img = RgbaImage::new(10, 8);
        assert_eq!(crop(&img, 8, 6, 100, 100).dimensions(), (2, 2));
        assert_eq!(crop(&img, 50, 50, 0, 0).dimensions(), (1, 1));
    }

    #[test]
    fn png_round_trip() {
        let img = RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]));
        assert_eq!(decode(&encode_png(&img).unwrap()).unwrap(), img);
    }
}
