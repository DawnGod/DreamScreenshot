//! Cross-platform monitor enumeration and screen capture adapter.

use anyhow::{Context, Result, bail};
use image::DynamicImage;
use xcap::Monitor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Index in the current Monitor::all() result. Re-enumerate before use;
    /// display ordering can change when displays are connected or removed.
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    pub width: u32,
    pub height: u32,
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
