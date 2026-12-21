# DreamScreenshot

Windows 10/11 本地截图、OCR 与剪贴板工具，使用 Rust、egui/eframe 和 Win32 API。

## Architecture
- **UI:** egui/eframe native desktop window.
- **Windows integration:** Win32 primary-display selection overlay and DPI awareness.
- **Core:** Rust image processing, local Tesseract OCR, SQLite clipboard history.
- **Storage:** local application data directory; clipboard monitoring is opt-in.

## Current functionality
- 截取主显示器并通过原生选区层选择区域（工具栏或 Ctrl+Shift+S）。
- 等比预览截图，拖动选择裁剪或标注区域。
- 支持多张无边框置顶贴图；拖动图片移动，滚轮缩放，双击关闭。
- 支持矩形、椭圆、直线、箭头、模糊、马赛克和文字标注。
- 支持撤销、重做、复制图片，以及 PNG/JPEG/WebP 格式保存。
- 本地 Tesseract OCR（需另行安装 Tesseract 及中文/英文/日文语言包）。
- SQLite 剪贴板历史，支持搜索、恢复、固定、删除和清空。
- 可选剪贴板监听，保存文本和图片，最多保留 500 条未固定记录。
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
