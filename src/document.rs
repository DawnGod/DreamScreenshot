use anyhow::{Context, Result};
use image::{DynamicImage, ImageFormat};
use std::{fs::File, io::BufWriter, path::Path};
use uuid::Uuid;

use crate::{
    annotation::{Annotation, render_annotations},
    clipboard::ClipboardWriter,
};

/// The canonical editable image document used by copy, save and pin actions.
/// Preview code should display `rendered_image()`; export paths always render
/// from the same base image + annotation list to avoid visual/export drift.
#[derive(Debug, Clone)]
pub struct ImageDocument {
    base_image: DynamicImage,
    annotations: Vec<Annotation>,
}

impl ImageDocument {
    pub fn new(base_image: DynamicImage) -> Result<Self> {
        if base_image.width() == 0 || base_image.height() == 0 {
            anyhow::bail!("image document cannot contain an empty image");
        }
        Ok(Self {
            base_image,
            annotations: Vec::new(),
        })
    }

    pub fn base_image(&self) -> &DynamicImage {
        &self.base_image
    }

    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    pub fn add_annotation(&mut self, annotation: Annotation) {
        self.annotations.push(annotation);
    }

    pub fn remove_annotation(&mut self, id: Uuid) -> bool {
        let before = self.annotations.len();
        self.annotations.retain(|annotation| annotation.id != id);
        self.annotations.len() != before
    }

    pub fn clear_annotations(&mut self) {
        self.annotations.clear();
    }

    /// Render the canonical final image. Every output action uses this result.
    pub fn rendered_image(&self) -> Result<DynamicImage> {
        render_annotations(&self.base_image, &self.annotations)
    }

    pub fn export_png(&self) -> Result<Vec<u8>> {
        let rendered = self.rendered_image()?;
        let mut bytes = std::io::Cursor::new(Vec::new());
        rendered.write_to(&mut bytes, ImageFormat::Png)?;
        Ok(bytes.into_inner())
    }

    /// Save the fully composited image as PNG. The file contents always include
    /// annotations, rather than saving the untouched source screenshot.
    pub fn save_png(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating output directory {}", parent.display()))?;
            }
        }

        let rendered = self.rendered_image()?;
        let file = File::create(path)
            .with_context(|| format!("creating output file {}", path.display()))?;
        rendered
            .write_to(BufWriter::new(file), ImageFormat::Png)
            .with_context(|| format!("encoding PNG {}", path.display()))?;
        Ok(())
    }

    /// Copy the final composited pixels to the system clipboard in bitmap form.
    pub fn copy_to_clipboard(&self) -> Result<()> {
        let rendered = self.rendered_image()?.to_rgba8();
        ClipboardWriter::new()?.set_rgba_image(
            rendered.width(),
            rendered.height(),
            rendered.into_raw(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{AnnotationKind, Point};
    use image::{Rgba, RgbaImage};

    #[test]
    fn export_png_contains_baked_annotation_pixels() {
        let base = DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 0])));
        let mut document = ImageDocument::new(base).unwrap();
        document.add_annotation(Annotation::new(
            AnnotationKind::Freehand {
                points: vec![Point { x: 12.0, y: 12.0 }],
            },
            "#ff0000",
            6.0,
        ));

        let bytes = document.export_png().unwrap();
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
            .unwrap()
            .to_rgba8();

        assert_ne!(decoded.get_pixel(12, 12).0, [0, 0, 0, 0]);
    }

    #[test]
    fn removing_annotation_restores_original_pixels() {
        let base = DynamicImage::new_rgba8(16, 16);
        let mut document = ImageDocument::new(base.clone()).unwrap();
        let annotation = Annotation::new(
            AnnotationKind::Rectangle {
                x: 1.0,
                y: 1.0,
                width: 10.0,
                height: 10.0,
            },
            "#00ff00",
            2.0,
        );
        let id = annotation.id;
        document.add_annotation(annotation);
        assert_ne!(
            document.rendered_image().unwrap().to_rgba8(),
            base.to_rgba8()
        );
        assert!(document.remove_annotation(id));
        assert_eq!(
            document.rendered_image().unwrap().to_rgba8(),
            base.to_rgba8()
        );
    }
}
