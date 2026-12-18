//! Shared image document used by capture, import, OCR and annotation features.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::{
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::{Builder, NamedTempFile};
use uuid::Uuid;

const MAX_IMAGE_DIMENSION: u32 = 32_768;
const MAX_IMAGE_ALLOCATION: u64 = 512 * 1024 * 1024;

use crate::selection::{PixelRect, SelectionRect};

#[derive(Debug, Clone)]
pub enum ImageOrigin {
    File {
        path: PathBuf,
    },
    ScreenCapture {
        monitor_name: String,
        captured_at: DateTime<Utc>,
    },
    Clipboard {
        captured_at: DateTime<Utc>,
    },
    Derived {
        parent_id: Uuid,
    },
}

#[derive(Clone)]
pub struct ImageDocument {
    pub id: Uuid,
    pub origin: ImageOrigin,
    image: Arc<DynamicImage>,
    // Keeps generated preview files alive for as long as the document is used.
    preview_file: Option<Arc<NamedTempFile>>,
}

impl ImageDocument {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut reader = ImageReader::open(&path)
            .with_context(|| format!("opening image file: {}", path.display()))?
            .with_guessed_format()
            .context("detecting image format")?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
        limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
        limits.max_alloc = Some(MAX_IMAGE_ALLOCATION);
        reader.limits(limits);
        let image = reader
            .decode()
            .with_context(|| format!("decoding image file: {}", path.display()))?;
        let preview_file = write_preview(&image)?;

        Ok(Self {
            id: Uuid::new_v4(),
            origin: ImageOrigin::File { path },
            image: Arc::new(image),
            preview_file: Some(Arc::new(preview_file)),
        })
    }

    pub fn from_capture(image: DynamicImage, monitor_name: impl Into<String>) -> Result<Self> {
        let preview_file = write_preview(&image)?;
        Ok(Self {
            id: Uuid::new_v4(),
            origin: ImageOrigin::ScreenCapture {
                monitor_name: monitor_name.into(),
                captured_at: Utc::now(),
            },
            image: Arc::new(image),
            preview_file: Some(Arc::new(preview_file)),
        })
    }

    pub fn from_clipboard(image: DynamicImage) -> Result<Self> {
        let preview_file = write_preview(&image)?;
        Ok(Self {
            id: Uuid::new_v4(),
            origin: ImageOrigin::Clipboard {
                captured_at: Utc::now(),
            },
            image: Arc::new(image),
            preview_file: Some(Arc::new(preview_file)),
        })
    }

    /// Creates a new image document derived from an existing document.
    /// Used by non-destructive operations such as rotating pinned images.
    pub fn from_derived(image: DynamicImage, parent_id: Uuid) -> Result<Self> {
        let preview_file = write_preview(&image)?;
        Ok(Self {
            id: Uuid::new_v4(),
            origin: ImageOrigin::Derived { parent_id },
            image: Arc::new(image),
            preview_file: Some(Arc::new(preview_file)),
        })
    }

    fn new(image: DynamicImage, origin: ImageOrigin) -> Self {
        Self {
            id: Uuid::new_v4(),
            origin,
            image: Arc::new(image),
            preview_file: None,
        }
    }

    pub fn width(&self) -> u32 {
        self.image.width()
    }
    pub fn height(&self) -> u32 {
        self.image.height()
    }
    pub fn image(&self) -> &DynamicImage {
        &self.image
    }

    /// Returns a stable path suitable for GPUI's `img(path)` loader.
    /// Generated paths are backed by a NamedTempFile owned by this document.
    pub fn preview_path(&self) -> Option<&Path> {
        self.preview_file
            .as_ref()
            .map(|file| file.path())
            .or_else(|| match &self.origin {
                ImageOrigin::File { path } => Some(path.as_path()),
                ImageOrigin::ScreenCapture { .. }
                | ImageOrigin::Clipboard { .. }
                | ImageOrigin::Derived { .. } => None,
            })
    }

    pub fn crop(&self, selection: SelectionRect) -> Result<Self> {
        let rect = selection
            .to_pixels(self.width(), self.height())
            .context("selection does not contain a valid image area")?;
        self.crop_pixels(rect)
    }

    pub fn crop_pixels(&self, rect: PixelRect) -> Result<Self> {
        validate_crop(rect, self.width(), self.height())?;
        let cropped = self.image.crop_imm(rect.x, rect.y, rect.width, rect.height);
        let preview_file = write_preview(&cropped)?;
        Ok(Self {
            id: Uuid::new_v4(),
            origin: ImageOrigin::Derived { parent_id: self.id },
            image: Arc::new(cropped),
            preview_file: Some(Arc::new(preview_file)),
        })
    }

    pub fn encode_png(&self) -> Result<Vec<u8>> {
        let mut bytes = Cursor::new(Vec::new());
        self.image
            .write_to(&mut bytes, ImageFormat::Png)
            .context("encoding image document as PNG")?;
        Ok(bytes.into_inner())
    }

    /// Saves the document as PNG. The extension is intentionally the caller's
    /// responsibility so the selected file name can be normalized by the UI.
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let bytes = self.encode_png()?;
        std::fs::write(path, bytes)
            .with_context(|| format!("writing PNG image: {}", path.display()))?;
        Ok(())
    }
}

fn write_preview(image: &DynamicImage) -> Result<NamedTempFile> {
    let mut file = Builder::new()
        .prefix("dream-screenshot-")
        .suffix(".png")
        .tempfile()
        .context("creating temporary image preview")?;
    image
        .write_to(&mut file, ImageFormat::Png)
        .context("writing temporary image preview")?;
    file.flush().context("flushing temporary image preview")?;
    Ok(file)
}

fn validate_crop(rect: PixelRect, image_width: u32, image_height: u32) -> Result<()> {
    anyhow::ensure!(
        rect.width > 0 && rect.height > 0,
        "crop dimensions must be non-zero"
    );
    let right = rect
        .x
        .checked_add(rect.width)
        .context("crop right edge overflow")?;
    let bottom = rect
        .y
        .checked_add(rect.height)
        .context("crop bottom edge overflow")?;
    anyhow::ensure!(
        right <= image_width && bottom <= image_height,
        "crop rectangle exceeds image bounds"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Rect;

    #[test]
    fn crop_rejects_out_of_bounds_rectangles() {
        let document = ImageDocument::new(
            DynamicImage::new_rgba8(20, 10),
            ImageOrigin::ScreenCapture {
                monitor_name: "test".into(),
                captured_at: Utc::now(),
            },
        );
        assert!(
            document
                .crop_pixels(PixelRect {
                    x: 19,
                    y: 0,
                    width: 2,
                    height: 1
                })
                .is_err()
        );
        assert!(
            document
                .crop_pixels(PixelRect {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 1
                })
                .is_err()
        );
    }

    #[test]
    fn crop_preserves_exact_requested_dimensions_and_has_preview() {
        let document = ImageDocument::new(
            DynamicImage::new_rgba8(20, 10),
            ImageOrigin::ScreenCapture {
                monitor_name: "test".into(),
                captured_at: Utc::now(),
            },
        );
        let cropped = document
            .crop(SelectionRect {
                rect: Rect {
                    x: 2.0,
                    y: 3.0,
                    width: 8.0,
                    height: 4.0,
                },
            })
            .unwrap();
        assert_eq!((cropped.width(), cropped.height()), (8, 4));
        assert!(cropped.preview_path().unwrap().exists());
    }

    #[test]
    fn captured_document_has_a_stable_preview_file() {
        let document =
            ImageDocument::from_capture(DynamicImage::new_rgba8(12, 7), "Primary").unwrap();
        let path = document.preview_path().unwrap();
        assert!(path.exists());
        let decoded = image::open(path).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (12, 7));
    }

    #[test]
    fn clipboard_document_owns_a_stable_preview() {
        let document =
            ImageDocument::from_clipboard(DynamicImage::new_rgba8(17, 9)).unwrap();
        assert_eq!((document.width(), document.height()), (17, 9));
        assert!(document.preview_path().unwrap().exists());
        assert!(matches!(document.origin, ImageOrigin::Clipboard { .. }));
    }

    #[test]
    fn png_round_trip_keeps_dimensions() {
        let document = ImageDocument::new(
            DynamicImage::new_rgba8(12, 7),
            ImageOrigin::ScreenCapture {
                monitor_name: "test".into(),
                captured_at: Utc::now(),
            },
        );
        let bytes = document.encode_png().unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (12, 7));
    }
}
