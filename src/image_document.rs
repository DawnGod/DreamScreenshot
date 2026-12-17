//! Shared image document used by capture, import, OCR and annotation features.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use image::{DynamicImage, ImageFormat, ImageReader};
use std::{io::Cursor, path::{Path, PathBuf}, sync::Arc};
use uuid::Uuid;

use crate::selection::{PixelRect, SelectionRect};

#[derive(Debug, Clone)]
pub enum ImageOrigin {
    File { path: PathBuf },
    ScreenCapture { monitor_name: String, captured_at: DateTime<Utc> },
}

#[derive(Clone)]
pub struct ImageDocument {
    pub id: Uuid,
    pub origin: ImageOrigin,
    image: Arc<DynamicImage>,
}

impl ImageDocument {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let image = ImageReader::open(&path)
            .with_context(|| format!("opening image file: {}", path.display()))?
            .with_guessed_format()
            .context("detecting image format")?
            .decode()
            .with_context(|| format!("decoding image file: {}", path.display()))?;

        Ok(Self::new(image, ImageOrigin::File { path }))
    }

    pub fn from_capture(image: DynamicImage, monitor_name: impl Into<String>) -> Self {
        Self::new(
            image,
            ImageOrigin::ScreenCapture {
                monitor_name: monitor_name.into(),
                captured_at: Utc::now(),
            },
        )
    }

    fn new(image: DynamicImage, origin: ImageOrigin) -> Self {
        Self { id: Uuid::new_v4(), origin, image: Arc::new(image) }
    }

    pub fn width(&self) -> u32 { self.image.width() }
    pub fn height(&self) -> u32 { self.image.height() }
    pub fn image(&self) -> &DynamicImage { &self.image }

    pub fn crop(&self, selection: SelectionRect) -> Result<Self> {
        let rect = selection.to_pixels(self.width(), self.height())
            .context("selection does not contain a valid image area")?;
        self.crop_pixels(rect)
    }

    pub fn crop_pixels(&self, rect: PixelRect) -> Result<Self> {
        validate_crop(rect, self.width(), self.height())?;
        let cropped = self.image.crop_imm(rect.x, rect.y, rect.width, rect.height);
        Ok(Self::new(cropped, self.origin.clone()))
    }

    pub fn encode_png(&self) -> Result<Vec<u8>> {
        let mut bytes = Cursor::new(Vec::new());
        self.image.write_to(&mut bytes, ImageFormat::Png)
            .context("encoding image document as PNG")?;
        Ok(bytes.into_inner())
    }
}

fn validate_crop(rect: PixelRect, image_width: u32, image_height: u32) -> Result<()> {
    anyhow::ensure!(rect.width > 0 && rect.height > 0, "crop dimensions must be non-zero");
    let right = rect.x.checked_add(rect.width).context("crop right edge overflow")?;
    let bottom = rect.y.checked_add(rect.height).context("crop bottom edge overflow")?;
    anyhow::ensure!(right <= image_width && bottom <= image_height, "crop rectangle exceeds image bounds");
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
            ImageOrigin::ScreenCapture { monitor_name: "test".into(), captured_at: Utc::now() },
        );
        assert!(document.crop_pixels(PixelRect { x: 19, y: 0, width: 2, height: 1 }).is_err());
        assert!(document.crop_pixels(PixelRect { x: 0, y: 0, width: 0, height: 1 }).is_err());
    }

    #[test]
    fn crop_preserves_exact_requested_dimensions() {
        let document = ImageDocument::new(
            DynamicImage::new_rgba8(20, 10),
            ImageOrigin::ScreenCapture { monitor_name: "test".into(), captured_at: Utc::now() },
        );
        let cropped = document.crop(SelectionRect {
            rect: Rect { x: 2.0, y: 3.0, width: 8.0, height: 4.0 },
        }).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (8, 4));
    }

    #[test]
    fn png_round_trip_keeps_dimensions() {
        let document = ImageDocument::new(
            DynamicImage::new_rgba8(12, 7),
            ImageOrigin::ScreenCapture { monitor_name: "test".into(), captured_at: Utc::now() },
        );
        let bytes = document.encode_png().unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (12, 7));
    }
}
