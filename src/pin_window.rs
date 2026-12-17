use anyhow::{Context as _, Result};
use gpui::{
    div, img, point, prelude::*, px, rgb, size, Bounds, Context, ObjectFit, Render, Window,
    WindowBounds, WindowKind, WindowOptions,
};
use std::path::PathBuf;

use crate::image_document::ImageDocument;

struct PinnedImageWindow {
    // Keep the document alive so generated preview files are not deleted.
    _document: ImageDocument,
    preview_path: PathBuf,
}

impl Render for PinnedImageWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x111318))
            .child(
                img(self.preview_path.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
    }
}

/// Opens an independent popup window for the selected image. GPUI's PopUp
/// window kind stays above ordinary application windows, which is the key
/// interaction expected from a desktop pin.
pub fn open<T: 'static>(document: ImageDocument, cx: &mut Context<T>) -> Result<()> {
    let preview_path = document
        .preview_path()
        .context("the image document has no preview path")?
        .to_path_buf();

    let source_width = document.width() as f32;
    let source_height = document.height() as f32;
    let scale = (720.0 / source_width)
        .min(560.0 / source_height)
        .min(1.0);
    let window_width = (source_width * scale).max(240.0);
    let window_height = (source_height * scale).max(160.0);

    let bounds = Bounds::new(
        point(px(120.0), px(120.0)),
        size(px(window_width), px(window_height)),
    );

    let _window = cx.open_window(
        WindowOptions::default()
            .window_bounds(WindowBounds::Windowed(bounds))
            .kind(WindowKind::PopUp),
        move |_, cx| {
            cx.new(|_| PinnedImageWindow {
                _document: document,
                preview_path,
            })
        },
    )?;

    Ok(())
}
