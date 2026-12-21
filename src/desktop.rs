use anyhow::{Context, Result};
use image::{imageops, Rgba, RgbaImage};
use screenshots::Screen;
use std::path::{Path, PathBuf};

/// Pixel-space bounds of the captured Windows virtual desktop.
/// left/top may be negative when a monitor is positioned left/above the primary display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualDesktopBounds {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl VirtualDesktopBounds {
    pub fn to_local(&self, screen_x: i32, screen_y: i32) -> Option<(u32, u32)> {
        let x = screen_x.checked_sub(self.left)?;
        let y = screen_y.checked_sub(self.top)?;
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return None;
        }
        Some((x as u32, y as u32))
    }
}

#[derive(Debug, Clone)]
pub struct VirtualDesktopCapture {
    pub path: PathBuf,
    pub bounds: VirtualDesktopBounds,
    pub display_count: usize,
}

/// Capture every attached display and compose them into one virtual-desktop bitmap.
/// Display origins come from screenshots::DisplayInfo; captured bitmap dimensions are used
/// for each display's extent, preserving mixed-resolution monitors and negative origins.
pub fn capture_virtual_desktop(output: impl AsRef<Path>) -> Result<VirtualDesktopCapture> {
    let screens = Screen::all().context("Unable to enumerate displays")?;
    anyhow::ensure!(!screens.is_empty(), "No displays were detected");

    let mut captures = Vec::with_capacity(screens.len());
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;

    for screen in screens {
        let info = screen.display_info;
        let bitmap = screen.capture().context("Display capture failed")?;
        let x = info.x;
        let y = info.y;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(i64::from(x) + i64::from(bitmap.width()));
        max_y = max_y.max(i64::from(y) + i64::from(bitmap.height()));
        captures.push((x, y, bitmap));
    }

    let width = u32::try_from(max_x - i64::from(min_x)).context("Virtual desktop width overflow")?;
    let height = u32::try_from(max_y - i64::from(min_y)).context("Virtual desktop height overflow")?;
    anyhow::ensure!(width > 0 && height > 0, "Virtual desktop has invalid dimensions");

    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    for (x, y, bitmap) in &captures {
        let offset_x = u32::try_from(i64::from(*x) - i64::from(min_x))?;
        let offset_y = u32::try_from(i64::from(*y) - i64::from(min_y))?;
        // screenshots currently depends on image 0.24 while this crate uses image 0.25.
        // Rebuild the RGBA buffer from raw bytes to cross that crate-version boundary safely.
        let compatible = RgbaImage::from_raw(
            bitmap.width(),
            bitmap.height(),
            bitmap.as_raw().clone(),
        ).context("Display capture returned an invalid RGBA buffer")?;
        imageops::overlay(&mut canvas, &compatible, i64::from(offset_x), i64::from(offset_y));
    }

    let path = output.as_ref().to_path_buf();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    canvas.save(&path).context("Unable to save virtual desktop capture")?;

    Ok(VirtualDesktopCapture {
        path,
        bounds: VirtualDesktopBounds { left: min_x, top: min_y, width, height },
        display_count: captures.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_negative_monitor_origins_to_canvas_coordinates() {
        let bounds = VirtualDesktopBounds { left: -1920, top: -200, width: 3840, height: 1280 };
        assert_eq!(bounds.to_local(-1920, -200), Some((0, 0)));
        assert_eq!(bounds.to_local(0, 0), Some((1920, 200)));
        assert_eq!(bounds.to_local(1920, 0), None);
        assert_eq!(bounds.to_local(-1921, 0), None);
    }
}
