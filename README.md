# DreamScreenshot

Windows-first local screenshot/OCR/clipboard desktop application built with Rust + GPUI.

## Implemented foundation
- GPUI desktop shell with capture, OCR and clipboard actions.
- Capture all attached displays to timestamped PNG files.
- Crop saved screenshot using display-local pixel coordinates.
- Local Tesseract OCR (default languages: eng+jpn+chi_sim).
- Capture clipboard text and bitmap images into local history.
- SQLite history: insert, recent listing, text search, pin/unpin, delete and clear-unpinned.
- Annotation domain model: rectangle, arrow, text and blur.

## Windows setup
1. Install Rust stable with MSVC toolchain and Visual Studio Build Tools (C++ workload).
2. Install Tesseract OCR and language data for required languages.
3. Add tesseract.exe to PATH.
4. Run in PowerShell:

```powershell
cargo check
cargo run
```

Data is stored under the Windows local application data directory.

## Remaining work
This is a functional foundation, not yet a complete Snipaste replacement. Transparent region-selection overlay, interactive annotation canvas, clipboard background watcher and history browser, HTML/file clipboard formats, global Windows hotkeys, tray integration, floating pin windows, preferences and installer remain future milestones. Crop currently uses display-local coordinates; virtual-desktop coordinate and DPI conversion belongs in the native Windows selection layer.

## Privacy
Clipboard history can contain sensitive content. Background monitoring is not enabled. Add pause/resume, process exclusions, retention limits and clear-history controls before shipping an always-on watcher. OCR is local and does not upload images.
