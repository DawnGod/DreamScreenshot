# DreamScreenshot

Rust + GPUI desktop application for screenshot capture, OCR, image annotation, and local SQLite clipboard history.

## Current scope

The first implementation stage is focused on screenshot capture and the image-document workflow:

- Enumerate connected displays, show each display's name and resolution, and identify the OS-designated primary display.
- Refresh the display list, select a connected display in the UI, and capture that display; the primary-display shortcut remains available.
- Capture a display by its current enumeration index or capture all connected displays through the capture service.
- Import local images through GPUI's native path prompt.
- Keep captured, imported, and cropped images in a shared `ImageDocument` model with managed preview-file lifetimes.
- Convert pointer positions through a contain-fit viewport into source-image pixel coordinates.
- Drag to select a region, preview its bounds, crop it in a background task, and continue with the derived image document.
- Bound image import dimensions and decoder allocation.

The repository also contains initial service foundations for local Tesseract TSV OCR, serializable annotation primitives, SQLite clipboard history, and text/bitmap clipboard access. Their user-facing workflows are not part of the first stage yet.

HTML, RTF, file-list clipboard flavors, OCR overlay rendering, annotation editing, and background clipboard watching remain follow-up tasks. The database model is designed to accommodate additional MIME types.

## Requirements

- Stable Rust
- Tesseract installed and available on PATH, with language data such as `eng`, `chi_sim`, or `chi_tra`

## Run

```sh
cargo check
cargo run
```

GPUI is consumed through the standalone GPUI Community Edition crates (`gpui-ce` and `gpui_ce_platform`); see the GPUI-CE documentation for platform build prerequisites.

## Privacy

Clipboard history is intended to remain local in the user's application data directory. No network synchronization is implemented.
