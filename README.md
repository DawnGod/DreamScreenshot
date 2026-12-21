# DreamScreenshot

Windows-first local screenshot/OCR/clipboard desktop application built with Rust + GPUI.

## Current preview-selection milestone
- Capture all attached displays to timestamped PNG files.
- Display the first captured screen in a GPUI preview.
- Drag with the left mouse button to draw a selection rectangle.
- Crop the selected preview rectangle to a new PNG.
- Run local Tesseract OCR against the active (captured or cropped) image.
- Save clipboard text and bitmap images to local SQLite-backed history.
- Selection geometry handles reverse-direction drags and converts preview coordinates to source pixels.

## Windows setup
1. Install Rust stable with the MSVC toolchain and Visual Studio Build Tools (C++ workload).
2. Install Tesseract OCR and language data for the languages you need.
3. Add `tesseract.exe` to PATH.
4. Run in PowerShell:

```powershell
cargo check
cargo run
```

Data is stored in the Windows local application data directory.

## Important limitations
The current selection is a crop interaction inside the application preview, not yet the full-desktop transparent overlay used by Snipaste. The preview uses a fixed 900×520 fill-fit surface; crop mapping is accurate to that surface, but the image may be visually stretched. The next Windows-native milestone is a virtual-desktop overlay with DPI-aware coordinate mapping, multi-monitor bounds, Escape cancellation and a floating annotation toolbar.

The annotation domain model exists, but editable drawing tools, blur rendering, global hotkeys, clipboard background watcher/history browser, HTML and file clipboard formats, tray integration, floating pin windows, preferences and installer remain to be implemented.

## Privacy
Clipboard history can contain sensitive content. Background monitoring is not enabled. Add pause/resume, process exclusions, retention limits and clear-history controls before shipping an always-on watcher. OCR runs locally and does not upload images.
