use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use xcap::Monitor;

/// A monitor's position is in the same desktop-pixel coordinate space used by
/// XCap's capture API. Coordinates are signed because monitors can be left of
/// or above the primary display.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorBounds {
    pub id: u32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

/// A complete virtual-desktop capture. The image's pixel (0, 0) corresponds
/// to the desktop coordinate (origin_x, origin_y), not necessarily (0, 0).
#[derive(Debug, Clone)]
pub struct CapturedDesktop {
    pub image: DynamicImage,
    pub origin_x: i32,
    pub origin_y: i32,
    pub monitors: Vec<MonitorBounds>,
}

struct MonitorFrame {
    bounds: MonitorBounds,
    image: RgbaImage,
}

/// Capture every connected monitor and stitch the images into one virtual
/// desktop image. Empty areas between monitors remain transparent.
pub fn capture_virtual_desktop() -> Result<CapturedDesktop> {
    let monitors = Monitor::all().context("enumerating monitors")?;
    if monitors.is_empty() {
        bail!("no monitors are available");
    }

    let mut frames = Vec::with_capacity(monitors.len());
    for monitor in &monitors {
        let id = monitor.id().context("reading monitor id")?;
        let bounds = MonitorBounds {
            id,
            name: monitor.name().unwrap_or_else(|_| format!("Monitor {id}")),
            x: monitor.x().context("reading monitor x coordinate")?,
            y: monitor.y().context("reading monitor y coordinate")?,
            width: monitor.width().context("reading monitor width")?,
            height: monitor.height().context("reading monitor height")?,
            scale_factor: monitor.scale_factor().unwrap_or(1.0),
            is_primary: monitor.is_primary().unwrap_or(false),
        };
        let image = monitor
            .capture_image()
            .with_context(|| format!("capturing monitor {}", bounds.name))?;

        // XCap reports pixel dimensions. A mismatch means that monitor bounds
        // and image pixels cannot safely be composed into one coordinate space.
        if image.width() != bounds.width || image.height() != bounds.height {
            bail!(
                "monitor '{}' reported {}x{} pixels but capture returned {}x{}; refusing to misalign the desktop image",
                bounds.name,
                bounds.width,
                bounds.height,
                image.width(),
                image.height()
            );
        }

        frames.push(MonitorFrame { bounds, image });
    }

    compose_virtual_desktop(frames)
}

fn compose_virtual_desktop(mut frames: Vec<MonitorFrame>) -> Result<CapturedDesktop> {
    if frames.is_empty() {
        bail!("cannot compose an empty monitor list");
    }

    // Deterministic ordering matters in the unlikely event of overlapping
    // monitor rectangles.
    frames.sort_by_key(|frame| (frame.bounds.y, frame.bounds.x, frame.bounds.id));

    let min_x = frames.iter().map(|f| i64::from(f.bounds.x)).min().unwrap();
    let min_y = frames.iter().map(|f| i64::from(f.bounds.y)).min().unwrap();
    let max_x = frames
        .iter()
        .map(|f| i64::from(f.bounds.x) + i64::from(f.bounds.width))
        .max()
        .unwrap();
    let max_y = frames
        .iter()
        .map(|f| i64::from(f.bounds.y) + i64::from(f.bounds.height))
        .max()
        .unwrap();

    let width = u32::try_from(max_x - min_x).context("virtual desktop width overflow")?;
    let height = u32::try_from(max_y - min_y).context("virtual desktop height overflow")?;
    let pixels = u64::from(width) * u64::from(height);
    // Avoid allocating pathological buffers if a display reports invalid bounds.
    const MAX_VIRTUAL_DESKTOP_PIXELS: u64 = 250_000_000;
    if width == 0 || height == 0 || pixels > MAX_VIRTUAL_DESKTOP_PIXELS {
        bail!("virtual desktop dimensions are invalid or exceed the 250 MP safety limit");
    }

    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    let mut bounds = Vec::with_capacity(frames.len());

    for frame in frames {
        let offset_x = i64::from(frame.bounds.x) - min_x;
        let offset_y = i64::from(frame.bounds.y) - min_y;
        imageops::overlay(&mut canvas, &frame.image, offset_x, offset_y);
        bounds.push(frame.bounds);
    }

    Ok(CapturedDesktop {
        image: DynamicImage::ImageRgba8(canvas),
        origin_x: i32::try_from(min_x).context("virtual desktop x origin overflow")?,
        origin_y: i32::try_from(min_y).context("virtual desktop y origin overflow")?,
        monitors: bounds,
    })
}

/// Capture the primary monitor. Unlike relying on Monitor::all() ordering,
/// this explicitly checks the primary flag and only falls back to the first
/// monitor if the platform does not report a primary display.
pub fn capture_primary_monitor() -> Result<DynamicImage> {
    let monitors = Monitor::all().context("enumerating monitors")?;
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())
        .context("no monitor available")?;
    let image = monitor
        .capture_image()
        .context("capturing primary monitor")?;
    Ok(DynamicImage::ImageRgba8(image))
}

/// Crop coordinates are relative to the source image's top-left pixel.
pub fn crop(image: &DynamicImage, x: u32, y: u32, width: u32, height: u32) -> DynamicImage {
    image.crop_imm(x, y, width, height)
}

/// Crop a rectangle expressed in absolute virtual-desktop coordinates.
pub fn crop_absolute(
    desktop: &CapturedDesktop,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<DynamicImage> {
    if width == 0 || height == 0 {
        bail!("crop width and height must be greater than zero");
    }

    let image_x = i64::from(x) - i64::from(desktop.origin_x);
    let image_y = i64::from(y) - i64::from(desktop.origin_y);
    let right = image_x + i64::from(width);
    let bottom = image_y + i64::from(height);

    if image_x < 0
        || image_y < 0
        || right > i64::from(desktop.image.width())
        || bottom > i64::from(desktop.image.height())
    {
        bail!("crop rectangle is outside the captured virtual desktop");
    }

    Ok(desktop
        .image
        .crop_imm(image_x as u32, image_y as u32, width, height))
}

pub fn encode_png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    fn frame(id: u32, x: i32, y: i32, color: [u8; 4]) -> MonitorFrame {
        let image = RgbaImage::from_pixel(2, 2, Rgba(color));
        MonitorFrame {
            bounds: MonitorBounds {
                id,
                name: format!("Monitor {id}"),
                x,
                y,
                width: 2,
                height: 2,
                scale_factor: 1.0,
                is_primary: id == 1,
            },
            image,
        }
    }

    #[test]
    fn composes_monitors_with_negative_origin() {
        let desktop = compose_virtual_desktop(vec![
            frame(1, 0, 0, [255, 0, 0, 255]),
            frame(2, -2, 0, [0, 255, 0, 255]),
        ])
        .unwrap();

        assert_eq!(desktop.origin_x, -2);
        assert_eq!(desktop.origin_y, 0);
        assert_eq!(desktop.image.dimensions(), (4, 2));

        let pixels = desktop.image.to_rgba8();
        assert_eq!(pixels.get_pixel(0, 0).0, [0, 255, 0, 255]);
        assert_eq!(pixels.get_pixel(2, 0).0, [255, 0, 0, 255]);
    }

    #[test]
    fn preserves_transparent_gaps_between_monitors() {
        let desktop = compose_virtual_desktop(vec![
            frame(1, 0, 0, [255, 0, 0, 255]),
            frame(2, 4, 0, [0, 0, 255, 255]),
        ])
        .unwrap();

        let pixels = desktop.image.to_rgba8();
        assert_eq!(pixels.get_pixel(2, 0).0, [0, 0, 0, 0]);
        assert_eq!(pixels.get_pixel(4, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn crop_absolute_uses_virtual_desktop_origin() {
        let desktop = compose_virtual_desktop(vec![frame(1, -2, -1, [9, 8, 7, 255])]).unwrap();
        let cropped = crop_absolute(&desktop, -1, 0, 1, 1).unwrap();
        assert_eq!(cropped.to_rgba8().get_pixel(0, 0).0, [9, 8, 7, 255]);
    }
}
