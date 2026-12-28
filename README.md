# DreamScreenshot

A local-first screenshot, annotation, OCR and clipboard history tool written in Rust with
[GPUI](https://gpui.rs), inspired by the workflow of Snipaste.

## Features

- **Capture:** freezes every monitor; drag a region (a click selects the whole screen), then
  move it or resize it by its eight handles. A magnifier shows the pixels, position and color
  under the pointer while you select.
- **Annotate:** rectangle, oval, arrow, line, pen, marker, mosaic, text (with IME), numbered
  steps, undo and redo. Hover a button to see its key. The color and thickness are
  remembered. Stored images stay re-editable, and dropped image files can be opened; that
  window stays open when you copy or save.
- **Float:** pin an image or text on top. A captured area floats where it was taken. Drag to
  move, scroll to zoom, rotate, flip, save, double-click to close.
- **OCR:** Chinese, English and Japanese through a local Tesseract, with link and e-mail
  extraction. Language models are installed and removed in **Settings**.
- **History:** text, HTML, images, file lists and screenshots in SQLite, with search, filters,
  keyboard selection, keep (pin), delete and clear. A deleted entry can be brought back for
  ten seconds. Click an entry's text to copy it; right-click an entry for its menu.
- **Language:** English and 简体中文. The interface follows the system language; the button
  in the main window switches it and remembers the choice.

## Keys

Anywhere:

| Key | Action |
|---|---|
| F1 | Capture |
| F3 | Float the clipboard content; during a capture, float the selection |
| Ctrl+Shift+H | Show history with an empty search |

Capture and annotation (Cmd replaces Ctrl on macOS):

| Key | Action |
|---|---|
| Enter, Ctrl+C, double-click | Copy the selection |
| Ctrl+S | Save to `Pictures/DreamScreenshot` |
| Ctrl+T, Ctrl+O | Float, or recognize the text of, the selection |
| C, Shift+C | While selecting: copy the color under the pointer as hex, or RGB |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| 1 to 9 | Pick an annotation tool, in toolbar order |
| Mouse wheel | Change the stroke width while a tool is active |
| Arrows, Shift+arrows | Move, resize the selection by one pixel |
| Right-click | Drop the selection, then cancel |
| Esc | Cancel |

Floating windows: Ctrl+C copy, Ctrl+S save, R / Shift+R rotate, H flip, 0 reset zoom, Esc
close. In a text note the wheel scrolls, and Ctrl+wheel zooms.

History: ↑ ↓ choose, Enter copy and minimize, Delete remove, Ctrl+Z undo a delete, Esc clear
the search and then minimize. Recognized text: Ctrl+C copy all, Esc close.

## Privacy

- Screenshots and history are never uploaded. OCR pipes the image to a local Tesseract
  process. The only network access is downloading a language model when you press
  **Install**.
- **Pause monitoring** stops anything new entering the history, screenshots included. Content
  copied before launch or while paused is not recorded afterwards.
- Text that looks like a private key, token, card number or password is skipped, as is
  anything matching your own exclusion rules. Password-manager clipboard markers are honoured
  on Windows and macOS, and on Linux if `xclip` or `wl-paste` is installed.
- Mosaic areas are pixelated before the image is written to the database.
- These filters are heuristics, and images are not inspected. Pause monitoring when handling
  secrets. The database is **not encrypted** (owner-only permissions on Unix).

## Setup

OCR needs the Tesseract 4 or 5 engine. Language data from that installation is not used:
open **Settings** and install the models you want. They are stored in `model/` beside the
executable, so keep the app in a folder you can write to (not `Program Files`).

- **Windows:** use the UB Mannheim installer, or copy a Tesseract folder (`tesseract.exe`
  and its DLLs) to `tesseract/` beside the app.
- **macOS:** `brew install tesseract`
- **Debian / Ubuntu:** `sudo apt install tesseract-ocr`

```sh
cargo run --release
```

Linux also needs the usual GPUI development packages (fontconfig, xkbcommon, Wayland,
Vulkan, XCB and D-Bus headers) and `curl` for model downloads.

Environment overrides: `DREAMSHOT_TESSERACT` (executable path), `DREAMSHOT_OCR_LANG`
(for example `eng+jpn`), `DREAMSHOT_MODEL_URL` (an HTTPS mirror of `tessdata_fast` 4.1.0;
downloads are still checksum-verified). `curl` honours `HTTPS_PROXY`.

## Known limits

- Global hotkeys work on Windows, macOS and X11, not on Wayland.
- There is no tray icon. Closing the main window minimizes it so hotkeys keep working; use
  **Quit** to exit.
- The history view shows the latest 100 matches; 500 unkept items are retained.
- `screenshots` is no longer developed; its author's successor is `xcap`. Capture is isolated
  in `src/capture.rs` to make a later switch small.

## License

GPL-3.0. See `LICENSE`.
