use anyhow::{Context, Result};
use arboard::Clipboard;
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipboardPayload {
    Text {
        text: String,
    },
    Image {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
}

/// Portable initial adapter for text and bitmap clipboard data.
/// HTML, RTF and file-list flavors need platform-specific native adapters.
pub struct ClipboardReader {
    clipboard: Clipboard,
}

impl ClipboardReader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            clipboard: Clipboard::new().context("opening system clipboard")?,
        })
    }

    pub fn read(&mut self) -> Result<Option<ClipboardPayload>> {
        if let Ok(text) = self.clipboard.get_text() {
            if !text.is_empty() {
                return Ok(Some(ClipboardPayload::Text { text }));
            }
        }
        if let Ok(image) = self.clipboard.get_image() {
            return Ok(Some(ClipboardPayload::Image {
                png: image.bytes.into_owned(),
                width: image.width as u32,
                height: image.height as u32,
            }));
        }
        Ok(None)
    }
}

/// Writes plain text to the system clipboard.
pub fn write_text(text: &str) -> Result<()> {
    let mut clipboard = Clipboard::new().context("opening system clipboard")?;
    clipboard
        .set_text(text.to_owned())
        .context("writing text to system clipboard")
}


/// Writes a 32-bit RGBA image to the system clipboard.
pub fn write_image(image: &DynamicImage) -> Result<()> {
    let rgba = image.to_rgba8();
    let data = arboard::ImageData {
        width: rgba.width() as usize,
        height: rgba.height() as usize,
        bytes: Cow::Owned(rgba.into_raw()),
    };

    let mut clipboard = Clipboard::new().context("opening system clipboard")?;
    clipboard
        .set_image(data)
        .context("writing image to system clipboard")
}
