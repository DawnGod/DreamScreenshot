use anyhow::{Context, Result};
use image::{DynamicImage, ImageFormat};
use std::io::Cursor;
use xcap::Monitor;

pub fn capture_primary_monitor() -> Result<DynamicImage> {
    let monitors = Monitor::all().context("enumerating monitors")?;
    let monitor = monitors.first().context("no monitor available")?;
    let image = monitor.capture_image().context("capturing monitor")?;
    Ok(DynamicImage::ImageRgba8(image))
}

/// Crop coordinates are in source-image pixels.
pub fn crop(image: &DynamicImage, x: u32, y: u32, width: u32, height: u32) -> DynamicImage {
    image.crop_imm(x, y, width, height)
}

pub fn encode_png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}
