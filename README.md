# DreamScreenshot

Windows-first local screenshot/OCR/clipboard desktop application built with Rust + GPUI.

## Implemented
- GPUI desktop shell and screenshot preview.
- Capture an individual display to PNG (current UI uses the first enumerated display).
- Cross-display selection and virtual-desktop composition are explicitly deferred for the current milestone.
- Drag-selection geometry with reverse-drag normalization and preview-to-image pixel conversion.
- Crop selected regions to PNG and run local Tesseract OCR.
- Save clipboard text and bitmap images to SQLite-backed history.
- SQLite history supports recent listing, text search, pin/unpin, delete and clear-unpinned.
- Annotation domain model for rectangle, arrow, text and blur.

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
The current drag selection runs inside the application preview on a single captured display. Cross-display selection is out of scope for now. It is not yet the full-desktop transparent overlay. The virtual-desktop composite uses the monitor origins reported by the capture backend and the actual captured bitmap dimensions; per-monitor DPI awareness and Windows virtual-screen coordinate validation still need native Windows integration. The preview uses a fixed 900×520 fill surface, so visual aspect ratio may be stretched.

Next: single-display Windows transparent topmost overlay, Escape cancellation, native hotkey integration, then annotation toolbar and editable shapes. Also remaining: clipboard watcher/history browser, HTML and file formats, tray integration, floating pin windows, preferences and installer.

## Privacy
Clipboard history may contain sensitive content. Background monitoring is not enabled. Add pause/resume, process exclusions, retention limits and clear-history controls before shipping an always-on watcher. OCR runs locally and does not upload images.
