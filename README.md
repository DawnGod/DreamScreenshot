# DreamScreenshot

Rust + GPUI desktop application for screenshot capture, OCR, image annotation, and local SQLite clipboard history.

## Current scope

The first implementation stage is focused on screenshot capture and the image-document workflow:

- Enumerate connected displays, show each display's name and resolution, and identify the OS-designated primary display.
- Refresh the display list, select a connected display in the UI, and capture that display; the primary-display shortcut remains available.
- Capture a display by its current enumeration index or capture all connected displays through the capture service.
- Import local images through GPUI's native path prompt.
- Keep captured, imported, and cropped images in a shared `ImageDocument` model with managed preview-file lifetimes.
- Convert pointer positions through a contain-fit viewport into source-image pixel coordinates.
- Drag to select a region, preview its bounds, crop it in a background task, and continue with the derived image document.
- Bound image import dimensions and decoder allocation.

The initial OCR workflow is connected to the image UI: it can recognize either the current selection or the full image through local Tesseract and display extracted text. TSV word boxes and confidence are parsed by the OCR service. The service discovers installed Tesseract language packs and the UI allows switching between installed languages. Word-box geometry is translated back into source-image coordinates for selection OCR, clipped to image bounds, and rendered through the same contain-fit viewport as the image. Clicking a word box selects it and allows copying that word to the system clipboard; stale results are discarded when the image, selection, or OCR language changes.

The Windows app installs a system tray icon with “打开主窗口” and “退出 DreamScreenshot”. Closing the editor window hides the app to the tray; it remains resident and can still respond to global hotkeys. Explicit Exit removes the tray icon and quits the process. If tray initialization fails, the editor close button retains normal close behavior so the process cannot become inaccessible. Non-Windows builds do not yet enable tray-resident mode.

Press F1 in Windows from any foreground application to hide DreamScreenshot, capture the primary display, and open a fullscreen region-selection layer. Move the pointer over an application window to preview its bounds; click to snap the selection to that window, or drag to choose a free rectangular region. Window targets are clipped to the captured display and resolved in z-order. The area outside the current selection is dimmed while the selected pixels remain clear. A crosshair follows the pointer, and the footer shows the selected pixel dimensions. Use Ctrl+A to select the full display, Enter or Ctrl+C to copy, Ctrl+S to save PNG, Ctrl+T to pin the selection, and Esc to cancel. The Copy, Save, and Pin buttons remain available as mouse alternatives. On Windows, F1 and F3 are registered as system-wide hotkeys on a dedicated Win32 message thread, so they continue to work while another application is foregrounded or the main editor is hidden. If another application already owns either key, the application reports which registration failed. Non-Windows builds keep app-window-scoped F1/F3 fallbacks.

Press F3 anywhere in Windows (or click “F3 贴出剪贴板内容” in the editor) to open a floating pin window from the richest supported clipboard content: bitmap data first, then plain text. Image pins support 25%–500% mouse-wheel zoom, Ctrl+mouse-wheel opacity, rotation, horizontal/vertical flips, and reset. Keyboard shortcuts 1/2 rotate and 3/4 flip. Text pins use a separate floating note window with zoom and opacity controls. Plain color values such as #RRGGBB, RRGGBB, or rgb(r,g,b) are shown as color swatches. HTML, RTF, and file-list clipboard formats are not yet supported.

The screenshot output workflow supports copying the current image or selected region to the system image clipboard, saving it as PNG through the native save dialog, and opening it in a separate always-above-windows pin window. Rectangle, ellipse, arrow, and freehand annotations are flattened into copied/saved/pinned images before the current selection is cropped. Text annotations remain editable in the editor but are not yet rasterized into exported images; the operation status calls this out when applicable. The pin window retains its image document, can be moved with the title bar, and resized with the native window frame. While the main editor is focused, Ctrl+C copies the image, Ctrl+S opens PNG save, and Ctrl+T creates a pin window.

The F1 capture overlay also offers region selection, rectangle, ellipse, arrow, freehand annotation, and pixel color-picker tools. The color picker copies the selected pixel as #RRGGBB and makes it the active annotation color. Annotation color and line width can be adjusted before drawing; Ctrl+Z undoes the latest mark. Rectangle, ellipse, arrow, and freehand marks are composited into the actual PNG/clipboard/pin output rather than remaining preview-only.

The image editor now includes select, rectangle, ellipse, arrow, freehand, and text annotation tools. Annotation geometry is stored in source-image pixel coordinates and rendered through the contain-fit image viewport. Select mode supports hit-testing and drag-to-move, with moves constrained to the image bounds. The tool strip can set the drawing color and stroke width or apply those styles to a selected annotation; selected annotations can be deleted, undone, or cleared. Text annotations use a GPUI text input handler with UTF-16 range conversion for Windows IME composition, and selected text annotations can be edited in place. Annotation state is currently per open image and is cleared when another image is loaded.

The local clipboard-history workflow is now connected. A background watcher records text and bitmap clipboard changes into SQLite, deduplicates repeated contents, and retains the latest 100 unpinned entries. The “剪贴板历史” tab can copy an entry back to the system clipboard, pin it, toggle its retention, or delete it. Image blobs are loaded only when an entry is opened or copied. HTML, RTF, and file-list clipboard flavors remain follow-up work.

## Requirements

- Stable Rust
- Tesseract OCR engine
- At least one Tesseract language data file, such as `eng`, `chi_sim`, or `chi_tra`

### Windows OCR setup

The application supports both a system-wide Tesseract installation and a portable app-local installation.

1. Install Tesseract for Windows and make sure `tesseract.exe` can be launched from a terminal, or place it in one of these locations next to the application executable:
   - `tesseract.exe`
   - `tesseract/tesseract.exe`
   - `resources/tesseract.exe`
   - `resources/tesseract/tesseract.exe`
2. Install the language data you need. For example, `eng.traineddata`, `chi_sim.traineddata`, and `chi_tra.traineddata`.
3. For a custom installation, set `DREAMSCREENSHOT_TESSERACT_EXE` to the full path of `tesseract.exe`.
4. For portable deployments, a sibling `tessdata` directory is detected and supplied to Tesseract through `TESSDATA_PREFIX`.

The OCR service queries installed languages with `tesseract --list-langs` and exposes them in the OCR language selector after the first successful recognition. If Tesseract cannot be started or a language is missing, the application reports the executable path or Tesseract's diagnostic output instead of only showing a generic process-launch error.

Example PowerShell configuration:

```powershell
$env:DREAMSCREENSHOT_TESSERACT_EXE = "C:\Tools\Tesseract-OCR\tesseract.exe"
cargo run
```

## Run

```sh
cargo check
cargo run
```

GPUI is consumed through the standalone GPUI Community Edition crates (`gpui-ce` and `gpui_ce_platform`); see the GPUI-CE documentation for platform build prerequisites.

## Windows preview builds

Pushes to phase-1/capture-image-selection create a Windows x64 preview build. The ZIP is attached to a GitHub pre-release and is also available as a 30-day Actions artifact. These builds are previews, not stable releases. OCR requires a separately installed Tesseract runtime and language data.

## Privacy

Clipboard history is stored locally in the user's application data directory (on Windows, %LOCALAPPDATA%\\DreamScreenshot\\clipboard-history.sqlite3). No network synchronization is implemented. The watcher currently records ordinary text and bitmap clipboard contents automatically while the app is running; it does not yet identify or suppress passwords, API keys, or other sensitive text. Do not copy secrets while clipboard history is enabled.
