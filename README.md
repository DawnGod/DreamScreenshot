# DreamScreenshot

Windows-first local screenshot/OCR/clipboard desktop application built with Rust + GPUI.

## Implemented
- GPUI desktop shell and screenshot preview.
- Capture the primary display to PNG.
- Windows-native dimmed topmost region-selection overlay with mouse drag, Enter confirmation and Escape cancellation.
- Crop the selected primary-display region automatically to PNG.
- Cross-display selection and virtual-desktop composition are explicitly deferred for the current milestone.
- Drag-selection geometry with reverse-drag normalization and preview-to-image pixel conversion.
- Crop selected regions to PNG and run local Tesseract OCR.
- Save clipboard text and bitmap images to SQLite-backed history.
- SQLite history supports recent listing, text search, pin/unpin, delete and clear-unpinned.
- Working raster annotations: rectangle, ellipse, line, arrow, Gaussian blur and pixel mosaic tools with drag-to-select and apply.
- Preset annotation colors (red, blue, green, yellow) and adjustable stroke widths.
- Export active screenshots to PNG or JPEG; JPEG is converted to RGB to discard alpha safely.\n- Multi-step undo/redo using immutable image snapshots.\n- Copy the active image to the Windows clipboard.

## Windows setup
1. Install Rust stable with the MSVC toolchain and Visual Studio Build Tools (C++ workload).
2. Install Tesseract OCR and language data for the languages you need.
3. Add `tesseract.exe` to PATH.
4. Run in PowerShell:

```powershell
cargo check --all-targets
cargo run
```

Data is stored in the Windows local application data directory.

## Windows-native display foundation
- Requests Per-Monitor DPI Awareness V2 before creating the GPUI window.
- Exposes Win32 virtual-screen origin and dimensions using `GetSystemMetrics`.
- Keeps DPI setup best-effort if another library has already established the process awareness context.

## Current limitations / next milestone
The Windows capture action now uses a native primary-display overlay; cross-display selection is intentionally out of scope. The old in-app preview drag interaction remains available for inspecting/cropping a loaded image. The virtual-desktop composite uses the monitor origins reported by the capture backend and the actual captured bitmap dimensions; per-monitor DPI awareness and Windows virtual-screen coordinate validation still need native Windows integration. The preview uses a fixed 900×520 fill surface, so visual aspect ratio may be stretched.

Next: text annotation with Windows font fallback, native Save As dialog and global hotkey integration. Also remaining: clipboard watcher/history browser, HTML and file formats, tray integration, floating pin windows, preferences and installer.

## Privacy
Clipboard history may contain sensitive content. Background monitoring is not enabled. Add pause/resume, process exclusions, retention limits and clear-history controls before shipping an always-on watcher. OCR runs locally and does not upload images.


## Release candidate additions
- Optional clipboard monitoring can be started/stopped from the history panel. It polls every 700 ms, stores changed text and bitmap images locally, and is disabled by default.
- Automatic retention keeps the newest 500 unpinned history entries; pinned entries are excluded from pruning.
- Image history rows show local thumbnails.
- Monitoring currently captures text and bitmap images only. HTML fragments and file-drop lists are not captured/restored yet.
- The monitor is polling-based, not a native AddClipboardFormatListener message window. Clipboard monitoring should remain opt-in because clipboard data can be sensitive.
- History search currently has a clipboard-keyword action; a dedicated editable search field remains outstanding.

## Windows release build
Push a version tag such as v0.3.0 to trigger the Windows x64 release workflow. It builds the MSVC executable and publishes a GitHub Release with the executable ZIP and SHA-256 checksum. Tesseract OCR remains an external prerequisite and is not bundled.
