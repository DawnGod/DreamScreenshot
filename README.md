# DreamScreenshot

Windows-first local screenshot, OCR and clipboard utility built with Rust + egui/eframe and native Win32 APIs.

## Architecture
- **UI:** egui/eframe native desktop window.
- **Windows integration:** Win32 primary-display selection overlay and DPI awareness.
- **Core:** Rust image processing, local Tesseract OCR, SQLite clipboard history.
- **Storage:** local application data directory; clipboard monitoring is opt-in.

## Current functionality
- Capture the primary display and select a region using a native Windows overlay (toolbar or Ctrl+Shift+S global hotkey).
- Preview screenshots with aspect ratio preserved and drag-select crop/annotation regions.
- Open the current screenshot in a separate always-on-top, resizable pin window; move it by its title bar, adjust opacity, scroll to zoom, and close it independently.
- Raster annotations: rectangle, ellipse, line, arrow, blur and mosaic; Unicode text annotation.
- Undo/redo image snapshots, copy image, Save As PNG/JPEG/WebP.
- Local Tesseract OCR adapter (install Tesseract and language data separately).
- SQLite clipboard history with search, copy/restore, pin/unpin, delete and clear-unpinned.
- Optional clipboard polling for text and bitmap images, with 500 unpinned-entry retention.
- Windows 10/11 primary-display workflow; multi-monitor composition is not part of this milestone.

## Build on Windows
1. Install Rust stable with the MSVC toolchain and Visual Studio Build Tools (C++ workload).
2. Install Tesseract OCR and language data for the languages you need (e.g. eng, jpn, chi_sim).
3. Add `tesseract.exe` to PATH.
4. Run:

```powershell
cargo check --all-targets
cargo test
cargo run
```

## Privacy
Clipboard monitoring is disabled by default and only starts after the user opts in. Captured clipboard data remains local. Pause monitoring before copying passwords or other sensitive material.
