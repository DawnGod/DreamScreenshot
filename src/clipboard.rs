use anyhow::{Context, Result};
use arboard::Clipboard;
use image::{DynamicImage, ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, io::Cursor};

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

    /// Reads image data before text because many clipboard providers publish
    /// both flavors for the same copied object.
    pub fn read(&mut self) -> Result<Option<ClipboardPayload>> {
        if let Ok(image) = self.clipboard.get_image() {
            let image = decode_clipboard_image(image)?;
            let width = image.width();
            let height = image.height();
            let mut png = Cursor::new(Vec::new());
            image
                .write_to(&mut png, ImageFormat::Png)
                .context("encoding clipboard image as PNG")?;
            return Ok(Some(ClipboardPayload::Image {
                png: png.into_inner(),
                width,
                height,
            }));
        }

        if let Ok(text) = self.clipboard.get_text() {
            if !text.trim().is_empty() {
                anyhow::ensure!(
                    text.len() <= 4 * 1024 * 1024,
                    "clipboard text is larger than the 4 MiB history limit"
                );
                return Ok(Some(ClipboardPayload::Text { text }));
            }
        }

        Ok(None)
    }
}

/// Reads an image from the current system clipboard.
/// Text-only clipboard contents are reported as `Ok(None)`.
pub fn read_image() -> Result<Option<DynamicImage>> {
    let mut clipboard = Clipboard::new().context("opening system clipboard")?;
    match clipboard.get_image() {
        Ok(data) => decode_clipboard_image(data).map(Some),
        Err(_) => Ok(None),
    }
}

fn decode_clipboard_image(data: arboard::ImageData<'_>) -> Result<DynamicImage> {
    const MAX_DIMENSION: usize = 32_768;
    const MAX_ALLOCATION: usize = 512 * 1024 * 1024;

    anyhow::ensure!(data.width > 0 && data.height > 0, "clipboard image has empty dimensions");
    anyhow::ensure!(
        data.width <= MAX_DIMENSION && data.height <= MAX_DIMENSION,
        "clipboard image dimensions exceed the supported limit"
    );

    let expected_len = data
        .width
        .checked_mul(data.height)
        .and_then(|pixels| pixels.checked_mul(4))
        .context("clipboard image dimensions overflow")?;
    anyhow::ensure!(expected_len <= MAX_ALLOCATION, "clipboard image exceeds the 512 MiB limit");

    let bytes = data.bytes.into_owned();
    anyhow::ensure!(
        bytes.len() == expected_len,
        "clipboard image buffer length does not match its dimensions"
    );

    let width = u32::try_from(data.width).context("clipboard image width is too large")?;
    let height = u32::try_from(data.height).context("clipboard image height is too large")?;
    let image = RgbaImage::from_raw(width, height, bytes)
        .context("clipboard image has an invalid RGBA buffer")?;
    Ok(DynamicImage::ImageRgba8(image))
}

/// Reads the richest useful content for the F3 pin workflow.
/// Images take precedence over text because many applications publish both.
pub fn read_for_pinning() -> Result<Option<ClipboardPayload>> {
    let mut clipboard = Clipboard::new().context("opening system clipboard")?;

    if let Ok(data) = clipboard.get_image() {
        let image = decode_clipboard_image(data)?;
        let width = image.width();
        let height = image.height();
        let mut png = Cursor::new(Vec::new());
        image
            .write_to(&mut png, ImageFormat::Png)
            .context("encoding clipboard image as PNG")?;
        return Ok(Some(ClipboardPayload::Image {
            png: png.into_inner(),
            width,
            height,
        }));
    }

    if let Ok(text) = clipboard.get_text() {
        if !text.trim().is_empty() {
            anyhow::ensure!(
                text.len() <= 4 * 1024 * 1024,
                "clipboard text is larger than the 4 MiB pin limit"
            );
            return Ok(Some(ClipboardPayload::Text { text }));
        }
    }

    Ok(None)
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
