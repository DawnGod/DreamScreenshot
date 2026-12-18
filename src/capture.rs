//! Cross-platform monitor enumeration and screen capture adapter.

use anyhow::{Context, Result, bail};
use image::DynamicImage;
use xcap::{Monitor, Window};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Index in the current Monitor::all() result. Re-enumerate before use;
    /// display ordering can change when displays are connected or removed.
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    /// Display origin in the virtual desktop coordinate space.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRegion {
    pub title: String,
    /// Bounds clipped to the captured monitor and expressed in image pixels.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Higher values are visually above lower values on Windows.
    pub z: i32,
}

pub struct CapturedMonitor {
    pub info: MonitorInfo,
    pub image: DynamicImage,
}

fn describe_monitor(index: usize, monitor: &Monitor) -> Result<MonitorInfo> {
    Ok(MonitorInfo {
        index,
        name: monitor
            .friendly_name()
            .unwrap_or_else(|_| format!("Display {}", index + 1)),
        is_primary: monitor
            .is_primary()
            .context("reading primary-display flag")?,
        x: monitor.x().context("reading display X coordinate")?,
        y: monitor.y().context("reading display Y coordinate")?,
        width: monitor.width().context("reading display width")?,
        height: monitor.height().context("reading display height")?,
    })
}

fn capture_one(index: usize, monitor: Monitor) -> Result<CapturedMonitor> {
    let info = describe_monitor(index, &monitor)?;
    let image = monitor
        .capture_image()
        .with_context(|| format!("capturing display '{}'", info.name))?;

    if image.width() == 0 || image.height() == 0 {
        bail!("display '{}' returned an empty capture", info.name);
    }

    Ok(CapturedMonitor {
        info,
        image: DynamicImage::ImageRgba8(image),
    })
}

/// Returns all connected displays in the order reported by the OS.
pub fn list_monitors() -> Result<Vec<MonitorInfo>> {
    Monitor::all()
        .context("enumerating displays")?
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| describe_monitor(index, &monitor))
        .collect()
}

/// Captures a display by its current enumeration index.
/// Call list_monitors again before presenting a long-lived selection to the user.
pub fn capture_monitor(index: usize) -> Result<CapturedMonitor> {
    let monitors = Monitor::all().context("enumerating displays")?;
    let monitor = monitors
        .into_iter()
        .nth(index)
        .with_context(|| format!("display index {index} is no longer available"))?;
    capture_one(index, monitor)
}

/// Captures the OS-designated primary display, not simply the first display.
pub fn capture_primary_monitor() -> Result<CapturedMonitor> {
    let monitors = Monitor::all().context("enumerating displays")?;
    for (index, monitor) in monitors.into_iter().enumerate() {
        if monitor
            .is_primary()
            .context("reading primary-display flag")?
        {
            return capture_one(index, monitor);
        }
    }
    bail!("no primary display is available")
}

/// Captures every connected display. A failure is returned rather than silently
/// producing a partial desktop image set.
pub fn capture_all_monitors() -> Result<Vec<CapturedMonitor>> {
    let monitors = Monitor::all().context("enumerating displays")?;
    if monitors.is_empty() {
        bail!("no displays are available");
    }

    monitors
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| capture_one(index, monitor))
        .collect()
}


fn intersect_window_with_monitor(
    title: String,
    window_x: i32,
    window_y: i32,
    window_width: u32,
    window_height: u32,
    z: i32,
    monitor: &MonitorInfo,
) -> Option<WindowRegion> {
    if window_width == 0 || window_height == 0 || monitor.width == 0 || monitor.height == 0 {
        return None;
    }

    let monitor_left = i64::from(monitor.x);
    let monitor_top = i64::from(monitor.y);
    let monitor_right = monitor_left + i64::from(monitor.width);
    let monitor_bottom = monitor_top + i64::from(monitor.height);
    let window_left = i64::from(window_x);
    let window_top = i64::from(window_y);
    let window_right = window_left + i64::from(window_width);
    let window_bottom = window_top + i64::from(window_height);

    let left = window_left.max(monitor_left);
    let top = window_top.max(monitor_top);
    let right = window_right.min(monitor_right);
    let bottom = window_bottom.min(monitor_bottom);

    if right <= left || bottom <= top {
        return None;
    }

    Some(WindowRegion {
        title: if title.trim().is_empty() {
            "未命名窗口".to_owned()
        } else {
            title
        },
        x: (left - monitor_left) as u32,
        y: (top - monitor_top) as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
        z,
    })
}

/// Enumerates visible application windows intersecting the captured monitor.
/// XCap enumerates top-level windows in z-order; this helper retains that order
/// after clipping every rectangle into the monitor image coordinate space.
pub fn list_window_regions(monitor: &MonitorInfo) -> Result<Vec<WindowRegion>> {
    let windows = Window::all().context("enumerating desktop windows")?;
    let mut regions = Vec::with_capacity(windows.len());

    for window in windows {
        if window.is_minimized().unwrap_or(true) {
            continue;
        }

        let geometry = (
            window.x(),
            window.y(),
            window.width(),
            window.height(),
        );
        let (Ok(x), Ok(y), Ok(width), Ok(height)) = geometry else {
            continue;
        };
        if width < 24 || height < 24 {
            continue;
        }

        let region = intersect_window_with_monitor(
            window.title().unwrap_or_default(),
            x,
            y,
            width,
            height,
            window.z().unwrap_or_default(),
            monitor,
        );
        if let Some(region) = region {
            regions.push(region);
        }
    }

    // XCap's Windows implementation walks EnumWindows from foreground to
    // background, but sorting explicitly makes overlap resolution deterministic.
    regions.sort_by(|left, right| right.z.cmp(&left.z));
    Ok(regions)
}

#[cfg(test)]
mod window_region_tests {
    use super::*;

    fn test_monitor() -> MonitorInfo {
        MonitorInfo {
            index: 0,
            name: "Primary".to_owned(),
            is_primary: true,
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn window_bounds_are_clipped_into_monitor_image_coordinates() {
        let region = intersect_window_with_monitor(
            "Editor".to_owned(),
            80,
            40,
            500,
            300,
            9,
            &test_monitor(),
        )
        .expect("window intersects monitor");

        assert_eq!(
            region,
            WindowRegion {
                title: "Editor".to_owned(),
                x: 0,
                y: 0,
                width: 480,
                height: 290,
                z: 9,
            }
        );
    }

    #[test]
    fn window_outside_monitor_is_not_returned() {
        assert!(
            intersect_window_with_monitor(
                "Other display".to_owned(),
                2100,
                80,
                400,
                300,
                1,
                &test_monitor(),
            )
            .is_none()
        );
    }

    #[test]
    fn empty_window_title_gets_a_visible_label() {
        let region = intersect_window_with_monitor(
            String::new(),
            200,
            100,
            200,
            100,
            4,
            &test_monitor(),
        )
        .expect("window intersects monitor");
        assert_eq!(region.title, "未命名窗口");
    }
}
