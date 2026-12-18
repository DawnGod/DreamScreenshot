# DreamScreenshot

Windows-first screenshot editor built with Rust and GPUI. The current workflow focuses on multi-monitor capture, crop/annotation, export, and pinned desktop images.

## Implemented Windows workflow

- **F1** hides the editor, captures all connected monitors, then restores the editor with the stitched virtual desktop image.
- Drag in the preview to crop. The crop is performed in source-image pixels; annotations already applied to the selected region are retained in the cropped result.
- Rectangle, arrow, freehand and text annotations. Shape tools use mouse drags; text is placed at the clicked image position.
- Text input is connected to GPUI's native input handler, including UTF-16 ranges and IME marked-text composition.
- **Ctrl+C** copies the composited image to the system image clipboard.
- **Save PNG** writes the composited image to `Pictures/DreamScreenshot`.
- **F3** creates a floating pinned image window from the same composited document.
- **F4** toggles mouse click-through on the most recently created pinned window. Press it again to restore interaction.
- Annotation rendering is shared by preview, copy, save and pin, so exported pixels include the annotations.

## Coordinate and image model

- Monitor rectangles use signed virtual-desktop coordinates; monitors to the left or above the primary display are supported.
- The virtual desktop image is a stitched RGBA canvas. Unoccupied gaps between monitor rectangles remain transparent.
- Annotation coordinates are always source-image pixels, not preview layout coordinates.
- `ImageDocument` owns the source image and annotation list. It is the single source for preview rendering, PNG export, clipboard copy and pinning.

## Requirements

- Stable Rust toolchain
- On Windows, a working desktop session with screen-capture permission
- Tesseract on PATH and language data such as `eng`, `chi_sim` or `chi_tra` for OCR

## Build and test

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo build --release
```

The Windows GitHub Actions workflow performs these checks and uploads `dream-screenshot.exe` as the `DreamScreenshot-windows-x64` artifact when the run succeeds.

## Current limitations

- Region selection currently happens inside the screenshot preview editor. A full-screen, edge-to-edge selection overlay over the live desktop is not yet implemented.
- F4 controls the most recently registered pin; there is not yet a per-pin management panel or shortcut routing for multiple pin windows.
- The current Save command uses a generated filename in the Pictures folder; a Save As dialog is not yet implemented.
- OCR, SQLite clipboard history, import, clipboard polling, and non-image clipboard formats remain service-level modules and are not all connected to this editor workflow.
- Native window and hotkey controls are Windows-specific. Other platforms currently expose explicit unsupported stubs for those actions.

## Privacy

Screenshot images and clipboard history are kept locally. No network synchronization is implemented.
