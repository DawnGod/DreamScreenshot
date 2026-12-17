# DreamScreenshot

Rust + GPUI desktop application for screenshot capture, OCR, image annotation, and local SQLite clipboard history.

## Current scope

- Screen capture and image cropping via `xcap`.
- OCR adapter using local Tesseract TSV output, retaining word boxes and confidence.
- Serializable rectangle, arrow, text, and freehand annotation primitives.
- SQLite clipboard history with text insertion, deduplication, search, pinning, and retention pruning.
- Clipboard adapter for text and bitmap payloads via `arboard`.
- GPUI application shell.

HTML, RTF, file-list clipboard flavors, region-selection UI, OCR overlay rendering, annotation editing, and background clipboard watching are follow-up implementation tasks. The database model is designed to accommodate additional MIME types.

## Requirements

- Stable Rust
- Tesseract installed and available on PATH, with language data such as `eng`, `chi_sim`, or `chi_tra`

## Run

```sh
cargo check
cargo run
```

GPUI is consumed from the upstream Zed repository; see its documentation for platform build prerequisites.

## Privacy

Clipboard history is intended to remain local in the user's application data directory. No network synchronization is implemented.
