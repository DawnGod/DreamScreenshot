# Architecture

The application is split into small service modules and a GPUI editor.

- **app**: screenshot editor view, global-hotkey bridge, crop selection and annotation tool interaction.
- **capture**: monitor enumeration, full virtual-desktop capture, stitching, coordinate conversion, cropping and PNG encoding.
- **document**: canonical editable image document (source pixels + annotation list), rendered preview, PNG export and clipboard copy.
- **annotation**: serializable image-space primitives and CPU pixel renderer for rectangles, arrows, text and freehand paths.
- **overlay**: Windows native window visibility, topmost and click-through styles. GPUI does not expose its HWND publicly, so the Windows adapter resolves application windows by unique native titles.
- **hotkey**: Windows system-wide F1/F3/F4 registration through RegisterHotKey.
- **ocr**: local Tesseract adapter. TSV preserves text, confidence and word bounding boxes.
- **clipboard**: OS clipboard adapter for text and RGBA bitmap data.
- **storage**: SQLite schema and clipboard-history operations.

## Canonical image and coordinate rules

- Monitor locations are signed virtual-desktop coordinates. Captured image dimensions are physical pixels.
- The stitched desktop image's pixel (0, 0) corresponds to its signed virtual origin. Gaps between monitors are transparent.
- Annotation positions are always relative to the source image in pixels. GPUI preview scaling is only a view transform.
- `ImageDocument` is the authoritative state for source pixels and annotations. Preview, copy, save and pin all render from it, rather than maintaining independent export logic.
- Cropping a document first renders its annotations, then crops that composite. This intentionally preserves the visible annotation result in the cropped image.

## Windows interaction flow

1. F1 hides the editor window, waits briefly for it to leave the desktop, captures the complete virtual desktop, then restores the editor in crop mode.
2. Crop, rectangle, arrow and freehand tools use pointer coordinates converted from the fitted preview back into source pixels.
3. Text input is registered with GPUI's native `EntityInputHandler`, so platform IME composition and UTF-16 range requests update the annotation text buffer.
4. Ctrl+C and Save PNG export the composited document.
5. F3 opens a floating image window and sets it topmost using Win32.
6. F4 toggles `WS_EX_TRANSPARENT` for the most recently registered pinned window.

## Clipboard formats

The database stores kind, MIME type, text payload and binary payload separately. The portable clipboard adapter currently reads/writes text and bitmap data. HTML, RTF and file-list flavors still require native platform adapters.

## OCR

Install Tesseract and language data such as `eng`, `chi_sim` or `chi_tra`. OCR word bounds are in source-image pixels; UI overlays must transform them into fitted preview coordinates.

## Current follow-up work

- Full-screen desktop selection overlay (current crop interaction is inside the preview editor).
- Multiple pin-window lifecycle and independent per-pin controls.
- Save As dialog and image import.
- OCR overlay interaction and connection of OCR actions to the editor.
- Background clipboard polling and connection of SQLite history to the UI.
- Native HTML/RTF/file-list clipboard flavors, retention settings and sensitive-content filters.
- macOS/Linux platform adapters and packaging.
