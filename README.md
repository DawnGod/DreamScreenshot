# DreamScreenshot

Local-first screenshot, annotation, OCR and clipboard history tool, built with Rust and GPUI.

> **Status:** first implementation. It has not yet been compiled or run.

## Build

Install a current stable Rust toolchain and [Tesseract](https://github.com/tesseract-ocr/tesseract) with the `eng`, `chi_sim` and `jpn` language data, then:

```sh
cargo test
cargo run --release
```

- **Debian/Ubuntu:** `sudo apt install tesseract-ocr tesseract-ocr-chi-sim tesseract-ocr-jpn`, plus the development packages listed in `ci/github-actions.yml`. `xclip` or `wl-clipboard` enables password-manager markers.
- **macOS:** `brew install tesseract tesseract-lang`; install Xcode; grant Screen Recording permission.
- **Windows:** install the Visual Studio C++ build tools and Tesseract; add it to `PATH` or set `tesseract_path`.

## Use

| Key | Action |
|---|---|
| F1 | Capture screen (global) |
| F3 | Pin the clipboard image (global) |
| Enter, Ctrl/Cmd+C | Copy selection |
| Ctrl/Cmd+S | Save PNG to `Pictures/DreamScreenshot` |
| Ctrl/Cmd+T | Pin selection on screen |
| Ctrl/Cmd+O | Recognize text |
| Ctrl/Cmd+Z, Ctrl/Cmd+Y | Undo, redo |
| C | Copy the colour under the pointer |
| Arrows (+Shift) | Nudge the selection |
| Esc, right click | Cancel |

Drag a pin to move it; double-click or Esc closes it. Closing the main window quits.

## Privacy

- OCR pipes the image to the local Tesseract program. The app contains no upload or telemetry code.
- History stays in `history.db` in the local data directory. It is **not encrypted**.
- You can pause monitoring (remembered across restarts) and clear history. Captures taken while paused are not recorded.
- The secret filter skips text that looks like keys, tokens, passwords or card numbers, and entries marked private by password managers are ignored. This is best effort, and copied images are not inspected.
- When a capture uses Mosaic or Redact, the unhidden original is not kept. Prefer Redact: mosaic can sometimes be reversed.

## Settings

Edit `config.json` in the same directory and restart: hotkeys, `ocr_languages`, `tesseract_path`, `max_history`, `exclude_patterns` (regular expressions), `save_dir`, `font_path`.

## Known limitations

- Wayland restricts global hotkeys, window placement and screen capture.
- Text annotation and search have no IME composition; paste Chinese or Japanese text instead.
- A selection cannot span monitors when each has its own overlay.
- No window auto-detection, magnifier or tray icon yet.
