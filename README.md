# DreamScreenshot

A local-first screenshot, annotation, OCR and clipboard history tool written in Rust with
[GPUI](https://gpui.rs), inspired by the workflow of Snipaste.

## Features

- **Capture:** freezes every monitor; drag a region (a click selects the whole screen), then
  move it or resize it by its eight handles.
- **Annotate:** rectangle, oval, arrow, line, pen, marker, mosaic, text (with IME), numbered
  steps, undo and redo. Stored images stay re-editable, and dropped image files can be opened.
- **Float:** pin an image or text on top; drag to move, scroll to zoom, double-click to close.
- **OCR:** Chinese, English and Japanese through a local Tesseract, with link and e-mail
  extraction.
- **History:** text, HTML, images, file lists and screenshots in SQLite, with search, filters,
  keep (pin), delete and clear. Click an entry's text to copy it.
- **Language:** English and 简体中文. The interface follows the system language; the button
  in the main window switches it and remembers the choice.

## Keys

| Key | Action |
|---|---|
| F1 | Capture |
| F3 | Float the clipboard content |
| Ctrl+Shift+H | Show history |
| Enter, Ctrl/Cmd+C, double-click | Copy the selection |
| Ctrl/Cmd+S | Save to `Pictures/DreamScreenshot` |
| Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z | Undo, redo |
| 1 to 9 | Pick an annotation tool, in toolbar order |
| Arrows, Shift+arrows | Move, resize the selection by one pixel |
| Right-click | Drop the selection, then cancel |
| Esc | Cancel capture; minimize the main window |

## Privacy

- Nothing is sent over the network. OCR pipes the image to a local Tesseract process.
- **Pause monitoring** stops anything new entering the history, screenshots included. Content
  copied before launch or while paused is not recorded afterwards.
- Text that looks like a private key, token, card number or password is skipped, as is
  anything matching your own exclusion rules. Password-manager clipboard markers are honoured
  on Windows and macOS, and on Linux if `xclip` or `wl-paste` is installed.
- Mosaic areas are pixelated before the image is written to the database.
- These filters are heuristics, and images are not inspected. Pause monitoring when handling
  secrets. The database is **not encrypted** (owner-only permissions on Unix).

## Setup

Install stable Rust and Tesseract with the `chi_sim`, `jpn` and `eng` data.

```sh
# macOS
brew install tesseract tesseract-lang
# Debian / Ubuntu
sudo apt install tesseract-ocr tesseract-ocr-chi-sim tesseract-ocr-jpn
# Windows: use the UB Mannheim installer and select the languages

cargo run --release
```

Linux also needs the usual GPUI development packages (fontconfig, xkbcommon, Wayland,
Vulkan, XCB and D-Bus headers).

Environment overrides: `DREAMSHOT_TESSERACT` (executable path), `DREAMSHOT_OCR_LANG`
(for example `eng+jpn`).

## Known limits

- Global hotkeys work on Windows, macOS and X11, not on Wayland.
- There is no tray icon. Closing the main window minimizes it so hotkeys keep working; use
  **Quit** to exit.
- The history view shows the latest 100 matches; 500 unkept items are retained.
- `screenshots` is no longer developed; its author's successor is `xcap`. Capture is isolated
  in `src/capture.rs` to make a later switch small.

## License

GPL-3.0. See `LICENSE`.
