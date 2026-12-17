# Architecture

The project is split into independently testable service modules.

- **app**: GPUI presentation shell. UI state should call service APIs rather than issue SQL.
- **capture**: monitor enumeration, capture, image cropping and encoding.
- **ocr**: local Tesseract adapter. TSV preserves text, confidence and word bounding boxes.
- **annotation**: serializable image-coordinate primitives for rectangles, arrows, text and freehand paths.
- **clipboard**: OS clipboard adapter. The initial portable implementation reads text and images.
- **storage**: SQLite schema and clipboard-history operations.

## Clipboard formats

The database stores a kind, MIME type, text payload and binary payload separately. This leaves room for HTML, RTF, file URL lists and other native clipboard flavors. The current arboard adapter does not expose every OS clipboard format, so those require platform-specific adapters.

## OCR

Install Tesseract and language data such as `eng`, `chi_sim`, or `chi_tra`. OCR word bounds are in source-image pixels; the UI must transform them into the fitted image-preview coordinate space.

## Platform considerations

Test macOS screen-recording permissions, Linux Wayland portal behavior, Windows DPI scaling, and packaging on each target OS.

## Milestones

1. Connect capture/import actions to image-document state and implement region-selection overlay.
2. Render OCR boxes and annotation primitives in a GPUI canvas.
3. Add background clipboard polling, shutdown lifecycle, and robust content hashing.
4. Implement native HTML/RTF/file-list clipboard adapters.
5. Add SQLite migrations, FTS5 search, retention settings, and sensitive-content filters.
6. Add tests and CI for Windows, macOS, and Linux.
