# Architecture

The project is split into independently testable service modules.

- **app**: GPUI presentation shell. UI state should call service APIs rather than issue SQL.
- **capture**: monitor enumeration and display capture. The UI refreshes the monitor list and stores only the current enumeration index; capture re-enumerates before use to reduce stale-index errors. Cropping is performed by the image-document layer so all image sources share identical validation and coordinate semantics.
- **image_document**: owns decoded image data, source metadata, managed preview files, crop operations, and PNG encoding.
- **selection**: maps GPUI viewport coordinates to source-image pixels. Persisted selection geometry never depends on UI layout units.
- **ocr**: local Tesseract adapter. The UI runs OCR on the current selection or full image in a background task and displays recognized text. TSV preserves text, confidence and word bounding boxes; overlay rendering and language selection remain pending.
- **annotation**: serializable image-coordinate primitives for rectangles, arrows, text and freehand paths.
- **clipboard**: OS clipboard adapter. The initial portable implementation reads text and images.
- **storage**: SQLite schema and clipboard-history operations.

## Clipboard formats

The database stores a kind, MIME type, text payload and binary payload separately. This leaves room for HTML, RTF, file URL lists and other native clipboard flavors. The current arboard adapter does not expose every OS clipboard format, so those require platform-specific adapters.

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

1. **Capture and image selection** — monitor capture and selection UI, image import, image-document lifecycle, coordinate mapping, drag selection, and crop workflow. Windows/Linux CI passes; real multi-monitor and DPI behavior still needs manual verification.
2. **OCR and annotations** — initial selection/full-image OCR action and text output are connected. Next: render OCR word boxes and annotation primitives in a GPUI canvas, add language selection, editing, and richer selection-to-OCR flow.
3. **Clipboard service** — add background polling, shutdown lifecycle, robust content hashing, and native HTML/RTF/file-list adapters.
4. **Storage hardening** — add SQLite migrations, FTS5 search, retention settings, and sensitive-content filters.
5. **Release readiness** — verify macOS permissions and behavior, DPI scaling, packaging, and install/update paths.
