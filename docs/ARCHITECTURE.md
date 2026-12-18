# Architecture

The project is split into independently testable service modules.

- **app**: GPUI presentation shell. UI state should call service APIs rather than issue SQL.
- **capture**: monitor enumeration and display capture. The UI refreshes the monitor list and stores only the current enumeration index; capture re-enumerates before use to reduce stale-index errors. Cropping is performed by the image-document layer so all image sources share identical validation and coordinate semantics.
- **image_document**: owns decoded image data, source metadata, managed preview files, crop operations, and PNG encoding.
- **selection**: maps GPUI viewport coordinates to source-image pixels. Persisted selection geometry never depends on UI layout units.
- **ocr**: local Tesseract adapter. The UI runs OCR on the current selection or full image in a background task and displays recognized text. TSV preserves text, confidence and word bounding boxes; language selection and word overlays are connected to the editor.
- **annotation**: serializable image-coordinate primitives for rectangles, arrows, text and freehand paths.
- **clipboard**: OS clipboard adapter. It reads text and bitmap content, writes both back to the system clipboard, and exposes clipboard content for pinning.
- **clipboard_watcher**: long-lived worker that polls the clipboard, deduplicates content in SQLite, applies an unpinned retention limit, and sends UI refresh events.
- **storage**: per-user SQLite database, content deduplication, lightweight recent-item queries, on-demand blob loading, pinning and deletion.

## Clipboard history

The watcher runs on a dedicated worker thread so clipboard access and SQLite writes do not block the GPUI event loop. Text and image payloads are stored in separate columns; image blobs are omitted from list queries and loaded only when the user copies or pins an item. Duplicate payloads are suppressed by a content hash. The watcher keeps at most 100 unpinned records; pinned records are exempt from automatic pruning.

The database is stored under the current user's application-data directory and is never synchronized over the network. The current adapter supports plain text and bitmap data. HTML, RTF, file URL lists, rich text, and Windows-specific native clipboard formats still require platform-specific adapters. Automatic sensitive-content filtering and per-app exclusions are not implemented yet.

## OCR

Install Tesseract and language data such as `eng`, `chi_sim`, or `chi_tra`. OCR word bounds are in source-image pixels; the UI must transform them into the fitted image-preview coordinate space.

## Image coordinate and lifetime rules

- The decoded image is the source of truth. OCR boxes, annotation geometry, and crop rectangles use source-image pixel coordinates.
- The preview uses contain-fit behavior. Pointer coordinates must first be translated through `ImageViewport`, which excludes letterbox/pillarbox padding.
- A selection's right and bottom edges are rounded outward when converted to integer crop bounds, avoiding accidental loss of covered pixels.
- Imported images are decoded with explicit maximum dimensions and allocation limits. A managed PNG preview copy is kept alive by the image document so the UI does not depend on the original path remaining unchanged.
- Crop operations produce a new document with a parent document ID; they do not mutate the source image.

## Platform considerations

Test macOS screen-recording permissions, Linux Wayland portal behavior, Windows DPI scaling, and packaging on each target OS.

## Milestones

1. **Capture and image selection** — monitor enumeration, image import/capture, source-pixel selection, crop, window snapping, and the F1 overlay are connected. The F1 workflow currently captures the primary display only; multi-monitor capture-overlay support and real mixed-DPI verification remain.
2. **OCR and annotations** — selection/full-image OCR, Tesseract language discovery, word-box overlays, and rectangle/arrow/freehand/text annotation editing are connected. Ellipse, marker, mosaic, blur, eraser, and persistent annotation projects remain.
3. **Clipboard and pins** — F3 supports image and plain-text pins, with zoom, opacity, rotation, and flips; a SQLite-backed text/image history tab is connected. HTML/RTF/file lists, click-through, pin groups, and automatic restore remain.
4. **Storage hardening** — migrations, FTS5 search, configurable retention, sensitive-content exclusions, and database backup/restore remain.
5. **Release readiness** — verify multi-monitor and mixed-DPI behavior on real Windows hardware, install/update paths, and application signing.
