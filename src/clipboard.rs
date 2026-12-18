use anyhow::{Context, Result};
use arboard::{Clipboard, ImageData};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipboardPayload {
    Text {
        text: String,
    },
    /// Raw, tightly packed RGBA8 pixels (not PNG bytes).
    Image {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
}

/// Portable adapter for text and bitmap clipboard data.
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
            let width = u32::try_from(image.width).context("clipboard image width exceeds u32")?;
            let height =
                u32::try_from(image.height).context("clipboard image height exceeds u32")?;
            let expected = u64::from(width) * u64::from(height) * 4;
            if expected != image.bytes.len() as u64 {
                anyhow::bail!("clipboard returned an invalid RGBA image buffer");
            }
            return Ok(Some(ClipboardPayload::Image {
                rgba: image.bytes.into_owned(),
                width,
                height,
            }));
        }

        Ok(None)
    }
}

/// Clipboard writer is deliberately separate from the reader so the
/// application can create it only when a user invokes Copy.
pub struct ClipboardWriter {
    clipboard: Clipboard,
}

impl ClipboardWriter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            clipboard: Clipboard::new().context("opening system clipboard")?,
        })
    }

    pub fn set_text(&mut self, text: impl Into<String>) -> Result<()> {
        self.clipboard
            .set_text(text.into())
            .context("writing text to clipboard")
    }

    pub fn set_rgba_image(&mut self, width: u32, height: u32, rgba: Vec<u8>) -> Result<()> {
        let expected = u64::from(width) * u64::from(height) * 4;
        if width == 0 || height == 0 || expected != rgba.len() as u64 {
            anyhow::bail!("invalid RGBA image dimensions or buffer length");
        }

        self.clipboard
            .set_image(ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Owned(rgba),
            })
            .context("writing image to clipboard")
    }
}
