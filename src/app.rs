use crate::{annotation::{self, Tool}, models::{ClipboardEntry, ClipboardKind}, selection::Selection};
#[cfg(windows)]
use crate::hotkey::GlobalHotkey;
use eframe::egui;
use std::{path::PathBuf, sync::{mpsc::{self, Receiver, TryRecvError}, Arc, atomic::{AtomicBool, AtomicU64, Ordering}, Mutex}, time::{Duration, Instant}};

static NEXT_PIN_ID: AtomicU64 = AtomicU64::new(1);

struct PinnedImage {
    id: u64,
    texture: egui::TextureHandle,
    source_size: [f32; 2],
    opacity: Arc<Mutex<f32>>,
    zoom: Arc<Mutex<f32>>,
    closed: Arc<AtomicBool>,
}

pub struct DreamScreenshot {
    status: String,
    last_capture: Option<PathBuf>,
    cropped_capture: Option<PathBuf>,
    preview: Option<egui::TextureHandle>,
    selection: Option<Selection>,
    image_size: [f32; 2],
    preview_size: [f32; 2],
    tool: Tool,
    annotation_color: [u8; 4],
    stroke_width: i32,
    annotation_text: String,
    ocr_text: String,
    ocr_result_rx: Option<Receiver<Result<String, String>>>,
    ocr_running: bool,
    undo_stack: Vec<PathBuf>,
    redo_stack: Vec<PathBuf>,
    history_entries: Vec<ClipboardEntry>,
    history_query: String,
    monitor_enabled: bool,
    monitor_stop: Option<Arc<AtomicBool>>,
    last_history_refresh: Instant,
    pinned_images: Vec<PinnedImage>,
    history_open: bool,
    options_open: bool,
    editor_session: Option<Arc<Mutex<crate::editor::EditorSession>>>,
    #[cfg(windows)]
    hotkey: Option<GlobalHotkey>,
}

impl Default for DreamScreenshot {
    fn default() -> Self {
        Self {
            status: "就绪。点击“截图”开始使用。".into(),
            last_capture: None,
            cropped_capture: None,
            preview: None,
            selection: None,
            image_size: [1.0, 1.0],
            preview_size: [1.0, 1.0],
            pinned_images: Vec::new(),
            history_open: false,
            options_open: false,
            editor_session: None,
            tool: Tool::Rectangle,
            annotation_color: [255, 70, 70, 255],
            stroke_width: 3,
            annotation_text: String::new(),
            ocr_text: String::new(),
            ocr_result_rx: None,
            ocr_running: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            history_entries: Vec::new(),
            history_query: String::new(),
            monitor_enabled: false,
            monitor_stop: None,
            last_history_refresh: Instant::now(),
            #[cfg(windows)]
            hotkey: None,
        }
    }
}

impl DreamScreenshot {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::default();
        app.refresh_history();
        #[cfg(windows)]
        {
            match GlobalHotkey::start(cc.egui_ctx.clone()) {
                Ok(hotkey) => app.hotkey = Some(hotkey),
                Err(error) => app.status = format!("全局快捷键不可用（Ctrl+Shift+S）： {error:#}"),
            }
        }
        // Load a real CJK font from Windows instead of relying on glyphs that egui does not ship.
        #[cfg(windows)]
        {
            for font_path in [
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\Deng.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(font_path) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts.font_data.insert(
                        "dream-cjk".to_owned(),
                        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                    );
                    fonts.families.entry(egui::FontFamily::Proportional)
                        .or_default().insert(0, "dream-cjk".to_owned());
                    fonts.families.entry(egui::FontFamily::Monospace)
                        .or_default().insert(0, "dream-cjk".to_owned());
                    cc.egui_ctx.set_fonts(fonts);
                    break;
                }
            }
        }
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = egui::Color32::from_rgb(17, 19, 26);
        style.visuals.window_fill = egui::Color32::from_rgb(25, 28, 38);
        style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(39, 43, 56);
        style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(55, 65, 84);
        style.visuals.selection.bg_fill = egui::Color32::from_rgb(40, 115, 210);
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        cc.egui_ctx.set_style(style);
        app
    }

    fn data_dir() -> PathBuf {
        directories::ProjectDirs::from("com", "DawnGod", "DreamScreenshot")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default().join(".dream-screenshot"))
    }

    fn active_image(&self) -> Option<PathBuf> {
        self.cropped_capture.clone().or_else(|| self.last_capture.clone())
    }

    fn load_preview(&mut self, ctx: &egui::Context, path: PathBuf) -> anyhow::Result<()> {
        // A new active image invalidates any OCR result still running for the previous image.
        self.ocr_result_rx = None;
        self.ocr_running = false;
        self.ocr_text.clear();
        let image = image::open(&path)?;
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.preview = Some(ctx.load_texture("screenshot-preview", pixels, egui::TextureOptions::LINEAR));
        self.image_size = [size[0] as f32, size[1] as f32];
        self.last_capture = Some(path.clone());
        self.cropped_capture = Some(path);
        self.selection = None;
        Ok(())
    }

    fn open_capture_editor(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.active_image() {
            match crate::editor::EditorSession::new(ctx, path) {
                Ok(session) => {
                    self.editor_session = Some(Arc::new(Mutex::new(session)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                Err(error) => self.status = format!("无法打开截图编辑器：{error:#}"),
            }
        }
    }

    fn update_capture_editor(&mut self, ctx: &egui::Context) {
        let Some(session) = self.editor_session.clone() else { return; };
        crate::editor::show(ctx, session.clone());
        let finished = session.lock().map(|s| s.finished).unwrap_or(true);
        if !finished { return; }
        let (path, action) = {
            let s = session.lock().unwrap();
            (s.path.clone(), s.action.unwrap_or(crate::editor::EditorAction::Close))
        };
        self.editor_session = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        if let Err(error) = self.load_preview(ctx, path) {
            self.status = format!("编辑结果读取失败：{error:#}");
            return;
        }
        match action {
            crate::editor::EditorAction::Copy => self.status = "截图已复制".into(),
            crate::editor::EditorAction::Save => self.status = "截图已保存".into(),
            crate::editor::EditorAction::Pin => self.pin_current_image(ctx),
            crate::editor::EditorAction::Close => self.status = "编辑已结束".into(),
        }
        self.refresh_history();
    }

    fn pin_current_image(&mut self, ctx: &egui::Context) {
        let Some(path) = self.active_image() else {
            self.status = "请先截图，再使用贴图。".into();
            return;
        };
        let result = (|| -> anyhow::Result<PinnedImage> {
            let bitmap = image::open(&path)?.to_rgba8();
            let size = [bitmap.width() as usize, bitmap.height() as usize];
            let color_image = egui::ColorImage::from_rgba_unmultiplied(size, bitmap.as_raw());
            let texture = ctx.load_texture(
                format!("pinned-{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("image")),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            Ok(PinnedImage {
                id: NEXT_PIN_ID.fetch_add(1, Ordering::Relaxed),
                texture,
                source_size: [size[0] as f32, size[1] as f32],
                opacity: Arc::new(Mutex::new(1.0)),
                zoom: Arc::new(Mutex::new(1.0)),
                closed: Arc::new(AtomicBool::new(false)),
            })
        })();
        match result {
            Ok(pinned) => {
                self.pinned_images.push(pinned);
                self.status = "已创建置顶贴图。拖动图片可移动，滚轮缩放，Ctrl+滚轮调透明度，双击关闭。".into();
            }
            Err(error) => self.status = format!("创建贴图失败： {error:#}"),
        }
    }

    fn show_pinned_viewports(&mut self, ctx: &egui::Context) {
        self.pinned_images.retain(|pin| !pin.closed.load(Ordering::Relaxed));
        for pin in &self.pinned_images {
            let texture = pin.texture.clone();
            let source_size = pin.source_size;
            let opacity = pin.opacity.clone();
            let zoom = pin.zoom.clone();
            let closed = pin.closed.clone();
            let viewport_id = egui::ViewportId::from_hash_of(("dream-screenshot-pin", pin.id));
            let builder = egui::ViewportBuilder::default()
                .with_title("DreamScreenshot")
                .with_inner_size([source_size[0].min(900.0).max(160.0), source_size[1].min(700.0).max(120.0)])
                .with_min_inner_size([80.0, 60.0])
                .with_decorations(false).with_resizable(true);
            ctx.show_viewport_deferred(viewport_id, builder, move |viewport_ctx, _class| {
                if viewport_ctx.input(|input| input.viewport().close_requested()) { closed.store(true, Ordering::Relaxed); return; }
                viewport_ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(viewport_ctx, |ui| {
                    let (wheel, ctrl_down) = viewport_ctx.input(|input| (input.smooth_scroll_delta.y, input.modifiers.ctrl));
                    if wheel.abs() > 0.0 {
                        if ctrl_down {
                            if let Ok(mut alpha) = opacity.lock() { *alpha = (*alpha + wheel * 0.0015).clamp(0.1, 1.0); }
                        } else if let Ok(mut factor) = zoom.lock() {
                            *factor = (*factor * (1.0 + wheel * 0.0015)).clamp(0.1, 8.0);
                        }
                    }
                    let zoom_factor = zoom.lock().map(|value| *value).unwrap_or(1.0);
                    let alpha = opacity.lock().map(|value| *value).unwrap_or(1.0);
                    let draw_size = egui::vec2(source_size[0], source_size[1]) * zoom_factor;
                    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        let (rect, response) = ui.allocate_exact_size(draw_size, egui::Sense::click_and_drag());
                        ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::from_white_alpha((alpha * 255.0).round() as u8));
                        if response.drag_started() { viewport_ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag); }
                        if response.double_clicked() { closed.store(true, Ordering::Relaxed); viewport_ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                    });
                });
            });
        }
    }
    fn refresh_history(&mut self) {
        let result = (|| -> anyhow::Result<Vec<ClipboardEntry>> {
            let dir = Self::data_dir();
            std::fs::create_dir_all(&dir)?;
            let store = crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
            if self.history_query.trim().is_empty() {
                store.recent(100)
            } else {
                store.search_text(self.history_query.trim(), 100)
            }
        })();
        match result {
            Ok(entries) => {
                self.history_entries = entries;
                self.last_history_refresh = Instant::now();
            }
            Err(error) => self.status = format!("剪贴板历史出错： {error:#}"),
        }
    }

    fn capture_region(&mut self, ctx: &egui::Context) {
        let result = (|| -> anyhow::Result<Option<PathBuf>> {
            let dir = Self::data_dir().join("captures");
            std::fs::create_dir_all(&dir)?;
            let raw = dir.join(format!("screen-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
            let captured = crate::screenshot::capture_primary_display(&raw)?;
            #[cfg(windows)]
            {
                let bitmap = image::open(&captured)?;
                let rect = crate::native_overlay::select_primary_display_region(
                    i32::try_from(bitmap.width())?, i32::try_from(bitmap.height())?
                )?;
                if let Some(rect) = rect {
                    let crop = dir.join(format!("region-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                    crate::screenshot::crop_region(captured, crate::models::Rect {
                        x: rect.x, y: rect.y, width: rect.width, height: rect.height
                    }, &crop)?;
                    Ok(Some(crop))
                } else {
                    Ok(None)
                }
            }
            #[cfg(not(windows))]
            { Ok(Some(captured)) }
        })();
        match result {
            Ok(Some(path)) => {
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.ocr_text.clear();
                match self.load_preview(ctx, path) {
                    Ok(()) => {
                        self.status = "截图完成".into();
                        self.open_capture_editor(ctx);
                    }
                    Err(error) => self.status = format!("截图加载失败： {error:#}"),
                }
            }
            Ok(None) => self.status = "已取消截图。".into(),
            Err(error) => self.status = format!("截图失败： {error:#}"),
        }
    }

    fn apply_annotation(&mut self, ctx: &egui::Context) {
        let result = (|| -> anyhow::Result<PathBuf> {
            let source = self.active_image().ok_or_else(|| anyhow::anyhow!("请先截图"))?;
            let selection = self.selection.ok_or_else(|| anyhow::anyhow!("请先在预览图上框选区域"))?;
            let mut bitmap = image::open(&source)?;
            let rect = selection.to_image_rect(
                self.preview_size[0], self.preview_size[1], bitmap.width(), bitmap.height()
            ).ok_or_else(|| anyhow::anyhow!("选择区域太小"))?;
            let bounds = (rect.x, rect.y, rect.width, rect.height);
            if self.tool == Tool::Text {
                annotation::apply_text(&mut bitmap, bounds, &self.annotation_text, self.annotation_color, 28.0)?;
            } else {
                annotation::apply(&mut bitmap, self.tool, bounds, annotation::Style {
                    color: self.annotation_color,
                    stroke_width: self.stroke_width,
                    ..Default::default()
                })?;
            }
            let dir = Self::data_dir().join("captures");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("annotated-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
            bitmap.save(&path)?;
            Ok(path)
        })();
        match result {
            Ok(path) => {
                if let Some(previous) = self.active_image() { self.undo_stack.push(previous); }
                self.redo_stack.clear();
                match self.load_preview(ctx, path) {
                    Ok(()) => self.status = "标注已应用。".into(),
                    Err(error) => self.status = format!("预览刷新失败： {error:#}"),
                }
            }
            Err(error) => self.status = format!("标注失败： {error:#}"),
        }
    }

    fn crop_selection(&mut self, ctx: &egui::Context) {
        let result = (|| -> anyhow::Result<PathBuf> {
            let source = self.active_image().ok_or_else(|| anyhow::anyhow!("请先截图"))?;
            let selection = self.selection.ok_or_else(|| anyhow::anyhow!("请先在预览图上拖动选择裁剪区域"))?;
            let bitmap = image::open(&source)?;
            let rect = selection.to_image_rect(
                self.preview_size[0], self.preview_size[1], bitmap.width(), bitmap.height()
            ).ok_or_else(|| anyhow::anyhow!("选择区域太小"))?;
            let dir = Self::data_dir().join("captures");
            std::fs::create_dir_all(&dir)?;
            let output = dir.join(format!("crop-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
            crate::screenshot::crop_region(source, rect, &output)?;
            Ok(output)
        })();
        match result {
            Ok(path) => {
                if let Some(previous) = self.active_image() { self.undo_stack.push(previous); }
                self.redo_stack.clear();
                if let Err(error) = self.load_preview(ctx, path) {
                    self.status = format!("裁剪已保存，但预览加载失败： {error:#}");
                } else {
                    self.status = "裁剪完成。".into();
                }
            }
            Err(error) => self.status = format!("裁剪失败： {error:#}"),
        }
    }

    fn undo(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.undo_stack.pop() {
            if let Some(current) = self.active_image() { self.redo_stack.push(current); }
            if let Err(error) = self.load_preview(ctx, path) { self.status = format!("撤销失败： {error:#}"); }
            else { self.status = "已撤销。".into(); }
        } else { self.status = "没有可撤销的操作。".into(); }
    }

    fn redo(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.redo_stack.pop() {
            if let Some(current) = self.active_image() { self.undo_stack.push(current); }
            if let Err(error) = self.load_preview(ctx, path) { self.status = format!("重做失败： {error:#}"); }
            else { self.status = "已重做。".into(); }
        } else { self.status = "没有可重做的操作。".into(); }
    }

    fn copy_image(&mut self) {
        let result = (|| -> anyhow::Result<()> {
            let path = self.active_image().ok_or_else(|| anyhow::anyhow!("没有可复制的图片"))?;
            let bitmap = image::open(path)?.to_rgba8();
            let (width, height) = bitmap.dimensions();
            arboard::Clipboard::new()?.set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Owned(bitmap.into_raw()),
            })?;
            Ok(())
        })();
        self.status = match result {
            Ok(()) => "图片已复制到剪贴板。".into(),
            Err(error) => format!("复制失败： {error:#}"),
        };
    }

    fn save_as(&mut self) {
        let result = (|| -> anyhow::Result<Option<PathBuf>> {
            let source = self.active_image().ok_or_else(|| anyhow::anyhow!("没有可保存的图片"))?;
            let bitmap = image::open(source)?;
            let Some(path) = rfd::FileDialog::new()
                .set_title("保存截图")
                .set_file_name("screenshot.png")
                .add_filter("PNG 图片", &["png"])
                .add_filter("JPEG 图片", &["jpg", "jpeg"])
                .add_filter("WebP 图片", &["webp"])
                .save_file() else { return Ok(None); };
            let format = match path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
                "jpg" | "jpeg" => image::ImageFormat::Jpeg,
                "webp" => image::ImageFormat::WebP,
                _ => image::ImageFormat::Png,
            };
            match format {
                image::ImageFormat::Jpeg => bitmap.to_rgb8().save_with_format(&path, format)?,
                _ => bitmap.save_with_format(&path, format)?,
            }
            Ok(Some(path))
        })();
        self.status = match result {
            Ok(Some(path)) => format!("已保存 {}", path.display()),
            Ok(None) => "已取消保存。".into(),
            Err(error) => format!("保存失败： {error:#}"),
        };
    }

    fn run_ocr(&mut self) {
        if self.ocr_running {
            self.status = "文字识别正在进行，请稍候。".into();
            return;
        }
        let Some(path) = self.active_image() else {
            self.status = "请先截图，再识别文字。".into();
            return;
        };
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("dream-screenshot-ocr".into())
            .spawn(move || {
                let result = crate::ocr::recognize(path, "eng+jpn+chi_sim")
                    .map_err(|error| format!("{error:#}"));
                let _ = tx.send(result);
            });
        match worker {
            Ok(_) => {
                self.ocr_result_rx = Some(rx);
                self.ocr_running = true;
                self.status = "正在后台识别文字，窗口可以继续使用……".into();
            }
            Err(error) => {
                self.status = format!("无法启动 OCR 后台任务： {error}");
            }
        }
    }

    fn copy_history_entry(&mut self, entry: &ClipboardEntry) {
        let result = (|| -> anyhow::Result<()> {
            let mut clipboard = arboard::Clipboard::new()?;
            match &entry.kind {
                ClipboardKind::Text => clipboard.set_text(entry.text.clone().unwrap_or_default())?,
                ClipboardKind::Image => {
                    let path = entry.image_path.as_ref().ok_or_else(|| anyhow::anyhow!("图片 path missing"))?;
                    let bitmap = image::open(path)?.to_rgba8();
                    let (width, height) = bitmap.dimensions();
                    clipboard.set_image(arboard::ImageData {
                        width: width as usize, height: height as usize,
                        bytes: std::borrow::Cow::Owned(bitmap.into_raw()),
                    })?;
                }
                _ => anyhow::bail!("暂不支持恢复此剪贴板格式"),
            }
            Ok(())
        })();
        self.status = match result {
            Ok(()) => "已恢复到剪贴板。".into(),
            Err(error) => format!("恢复剪贴板失败： {error:#}"),
        };
    }

    fn toggle_monitor(&mut self) {
        if self.monitor_enabled {
            if let Some(stop) = self.monitor_stop.take() { stop.store(true, Ordering::Relaxed); }
            self.monitor_enabled = false;
            self.status = "已暂停剪贴板监听。".into();
        } else {
            let dir = Self::data_dir();
            let stop = Arc::new(AtomicBool::new(false));
            crate::clipboard::start_monitor(dir.join("history.sqlite3"), dir.join("clipboard-images"), stop.clone());
            self.monitor_stop = Some(stop);
            self.monitor_enabled = true;
            self.status = "已开启剪贴板监听。文本和图片仅保存在本机。".into();
        }
    }

    fn draw_preview(&mut self, ui: &mut egui::Ui) {
        let Some(texture) = self.preview.as_ref() else {
            ui.centered_and_justified(|ui| {
                ui.label("还没有截图。点击顶部“截图”开始。");
            });
            return;
        };
        let available = ui.available_size().max(egui::vec2(200.0, 160.0));
        let source = egui::vec2(self.image_size[0], self.image_size[1]);
        let scale = (available.x / source.x).min(available.y / source.y).min(1.0).max(0.05);
        let size = source * scale;
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(
            egui::Pos2::ZERO, egui::pos2(1.0, 1.0)
        ), egui::Color32::WHITE);

        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                let local = pos - rect.min;
                self.selection = Some(Selection::new(local.x, local.y));
            }
        }
        if response.dragged() {
            if let (Some(pos), Some(selection)) = (response.interact_pointer_pos(), self.selection.as_mut()) {
                let local = pos - rect.min;
                selection.update(local.x, local.y);
            }
        }
        if response.drag_stopped() {
            if let (Some(pos), Some(selection)) = (response.interact_pointer_pos(), self.selection.as_mut()) {
                let local = pos - rect.min;
                selection.update(local.x, local.y);
            }
        }
        if let Some(selection) = self.selection {
            let selected = egui::Rect::from_min_size(
                rect.min + egui::vec2(selection.left(), selection.top()),
                egui::vec2(selection.width(), selection.height())
            );
            let painter = ui.painter();
            let color = egui::Color32::from_rgba_unmultiplied(
                self.annotation_color[0], self.annotation_color[1],
                self.annotation_color[2], self.annotation_color[3]
            );
            let stroke = egui::Stroke::new(self.stroke_width as f32, color);
            match self.tool {
                Tool::Rectangle => {
                    painter.rect_stroke(selected, 0.0, stroke, egui::StrokeKind::Inside);
                }
                Tool::Ellipse => {
                    let center = selected.center();
                    let rx = selected.width() * 0.5;
                    let ry = selected.height() * 0.5;
                    if rx > 1.0 && ry > 1.0 {
                        let points = (0..=64).map(|i| {
                            let angle = std::f32::consts::TAU * i as f32 / 64.0;
                            center + egui::vec2(rx * angle.cos(), ry * angle.sin())
                        }).collect::<Vec<_>>();
                        painter.add(egui::Shape::closed_line(points, stroke));
                    }
                }
                Tool::Brush => {
                    painter.line_segment([selected.left_top(), selected.right_bottom()], stroke);
                }
                Tool::Line | Tool::Arrow => {
                    let start = selected.left_top();
                    let end = selected.right_bottom();
                    painter.line_segment([start, end], stroke);
                    if self.tool == Tool::Arrow {
                        let direction = (end - start).normalized();
                        let normal = egui::vec2(-direction.y, direction.x);
                        let head = (18.0_f32).max(self.stroke_width as f32 * 4.0);
                        painter.line_segment([end, end - direction * head + normal * head * 0.45], stroke);
                        painter.line_segment([end, end - direction * head - normal * head * 0.45], stroke);
                    }
                }
                Tool::Blur | Tool::Mosaic => {
                    painter.rect_filled(selected, 0.0, egui::Color32::from_rgba_unmultiplied(
                        self.annotation_color[0], self.annotation_color[1],
                        self.annotation_color[2], 65
                    ));
                    painter.rect_stroke(selected, 0.0, stroke, egui::StrokeKind::Inside);
                    painter.text(selected.center(), egui::Align2::CENTER_CENTER,
                        if self.tool == Tool::Blur { "模糊区域" } else { "马赛克区域" },
                        egui::FontId::proportional(14.0), egui::Color32::WHITE);
                }
                Tool::Text => {
                    painter.rect_stroke(selected, 0.0, stroke, egui::StrokeKind::Inside);
                    if !self.annotation_text.trim().is_empty() {
                        painter.text(selected.left_top() + egui::vec2(5.0, 5.0),
                            egui::Align2::LEFT_TOP, &self.annotation_text,
                            egui::FontId::proportional(18.0), color);
                    } else {
                        painter.text(selected.center(), egui::Align2::CENTER_CENTER,
                            "请在左侧输入文字", egui::FontId::proportional(14.0),
                            egui::Color32::WHITE);
                    }
                }
            }
        }
        self.preview_size = [size.x, size.y];
        ui.label(format!("{} × {} px", source.x as u32, source.y as u32));
    }
}

impl eframe::App for DreamScreenshot {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.show_pinned_viewports(ctx);
        let ocr_result = self.ocr_result_rx.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(Some(result)),
            Err(TryRecvError::Disconnected) => Some(None),
            Err(TryRecvError::Empty) => None,
        });
        if let Some(result) = ocr_result {
            self.ocr_result_rx = None;
            self.ocr_running = false;
            match result {
                Some(Ok(text)) => { self.ocr_text = text; self.status = "文字识别完成".into(); }
                Some(Err(error)) => self.status = format!("文字识别失败：{error}"),
                None => self.status = "OCR 任务意外退出，请重试".into(),
            }
        } else if self.ocr_running {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(windows)]
        if self.hotkey.as_ref().is_some_and(GlobalHotkey::poll) {
            self.capture_region(ctx);
        }
        if self.monitor_enabled {
            if self.last_history_refresh.elapsed() >= Duration::from_secs(2) { self.refresh_history(); }
            ctx.request_repaint_after(Duration::from_millis(700));
        }
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Z)) { self.undo(ctx); }
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Y)) { self.redo(ctx); }
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::C)) && self.preview.is_some() { self.copy_image(); }

        egui::TopBottomPanel::top("ds_header").exact_height(60.0).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(12.0);
                ui.label(egui::RichText::new("DreamScreenshot").size(18.0).strong());
                ui.add_space(24.0);
                if ui.button("＋ 立即截图").clicked() { self.capture_region(ctx); }
                if ui.selectable_label(self.history_open, "剪贴板历史").clicked() {
                    self.history_open = !self.history_open;
                    if self.history_open { self.refresh_history(); }
                }
                if ui.selectable_label(self.options_open, "设置").clicked() { self.options_open = !self.options_open; }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("Ctrl + Shift + S").size(11.0).color(egui::Color32::GRAY));
                });
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(18, 20, 27)).inner_margin(egui::Margin::same(28)))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(42.0);
                    ui.label(egui::RichText::new("◈").size(42.0).color(egui::Color32::from_rgb(91, 158, 255)));
                    ui.add_space(10.0);
                    ui.heading("DreamScreenshot");
                    ui.label(egui::RichText::new("捕捉屏幕上的灵感").size(14.0).color(egui::Color32::from_gray(155)));
                    ui.add_space(24.0);
                    if ui.add_sized([220.0, 48.0], egui::Button::new("＋  开始截图")).clicked() { self.capture_region(ctx); }
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(&self.status).size(12.0).color(egui::Color32::from_gray(145)));
                });
                ui.add_space(40.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.heading("最近剪贴板");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("刷新").clicked() { self.refresh_history(); }
                        if ui.button(if self.monitor_enabled { "暂停记录" } else { "开启记录" }).clicked() { self.toggle_monitor(); }
                    });
                });
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let recent_entries = self.history_entries.iter().take(8).cloned().collect::<Vec<_>>();
                    for entry in recent_entries {
                        ui.horizontal(|ui| {
                            let summary = match &entry.kind {
                                ClipboardKind::Text => entry.text.as_deref().unwrap_or("文本").chars().take(100).collect::<String>(),
                                ClipboardKind::Image => "图片".into(),
                                ClipboardKind::Html => "网页内容".into(),
                                ClipboardKind::Files => "文件".into(),
                                ClipboardKind::Unknown => "其他内容".into(),
                            };
                            ui.label(summary);
                            if ui.small_button("复制").clicked() { self.copy_history_entry(&entry); }
                        });
                        ui.separator();
                    }
                });
            });

        // Optional floating inspector; hidden by default to keep the editor uncluttered.
        if self.options_open {
            egui::Window::new("工具设置")
                .default_width(280.0)
                .resizable(true)
                .show(ctx, |ui| {
                    if ui.button("关闭").clicked() { self.options_open = false; }
                    ui.separator();
                    ui.label("线条粗细");
                    ui.add(egui::Slider::new(&mut self.stroke_width, 1..=24));
                    ui.label("标注颜色");
                    let mut color = egui::Color32::from_rgba_unmultiplied(
                        self.annotation_color[0], self.annotation_color[1],
                        self.annotation_color[2], self.annotation_color[3]
                    );
                    if ui.color_edit_button_srgba(&mut color).changed() {
                        self.annotation_color = [color.r(), color.g(), color.b(), color.a()];
                    }
                    if self.tool == Tool::Text {
                        ui.separator();
                        ui.label("文字内容");
                        ui.text_edit_multiline(&mut self.annotation_text);
                        if ui.button("从剪贴板粘贴").clicked() {
                            self.annotation_text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                        }
                    }
                    ui.separator();
                    ui.label("提示：在图片上拖动即可预览标注；确认后点击“应用标注”。");
                });
        }

        if self.history_open {
            egui::Window::new("剪贴板历史")
                .default_width(360.0)
                .default_height(520.0)
                .resizable(true)
                .show(ctx, |ui| {
                    if ui.button("关闭").clicked() { self.history_open = false; }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.history_query);
                        if ui.button("搜索").clicked() { self.refresh_history(); }
                        if ui.button("刷新").clicked() { self.refresh_history(); }
                    });
                    ui.horizontal(|ui| {
                        if ui.button(if self.monitor_enabled { "暂停监听" } else { "开始监听" }).clicked() { self.toggle_monitor(); }
                        if ui.button("清空未固定").clicked() {
                            let result = crate::db::HistoryStore::open(Self::data_dir().join("history.sqlite3"))
                                .and_then(|store| store.clear_unpinned());
                            self.status = match result {
                                Ok(()) => "未固定记录已清空".into(),
                                Err(error) => format!("清空失败：{error:#}"),
                            };
                            self.refresh_history();
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for entry in self.history_entries.clone() {
                            egui::Frame::default()
                                .fill(egui::Color32::from_rgb(31, 35, 46))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    let summary = match &entry.kind {
                                        ClipboardKind::Text => entry.text.as_deref().unwrap_or("").chars().take(160).collect::<String>(),
                                        ClipboardKind::Image => "图片".into(),
                                        ClipboardKind::Html => "网页内容".into(),
                                        ClipboardKind::Files => "文件".into(),
                                        ClipboardKind::Unknown => "未知格式".into(),
                                    };
                                    ui.label(if entry.pinned { format!("📌 {summary}") } else { summary });
                                    ui.horizontal(|ui| {
                                        if ui.small_button("复制").clicked() { self.copy_history_entry(&entry); }
                                        if ui.small_button(if entry.pinned { "取消固定" } else { "固定" }).clicked() {
                                            let result = crate::db::HistoryStore::open(Self::data_dir().join("history.sqlite3"))
                                                .and_then(|store| store.set_pinned(&entry.id, !entry.pinned));
                                            self.status = match result { Ok(()) => "固定状态已更新".into(), Err(error) => format!("固定失败：{error:#}") };
                                            self.refresh_history();
                                        }
                                        if ui.small_button("删除").clicked() {
                                            let result = crate::db::HistoryStore::open(Self::data_dir().join("history.sqlite3"))
                                                .and_then(|store| store.delete(&entry.id));
                                            self.status = match result { Ok(()) => "记录已删除".into(), Err(error) => format!("删除失败：{error:#}") };
                                            self.refresh_history();
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
                });
        }

        if !self.ocr_text.is_empty() {
            egui::Window::new("文字识别结果")
                .default_width(420.0)
                .default_height(260.0)
                .resizable(true)
                .show(ctx, |ui| {
                    if ui.button("关闭").clicked() { self.ocr_text.clear(); }
                    ui.separator();
                    ui.text_edit_multiline(&mut self.ocr_text);
                    if ui.button("复制识别文字").clicked() {
                        self.status = match arboard::Clipboard::new().and_then(|mut c| c.set_text(self.ocr_text.clone())) {
                            Ok(()) => "识别文字已复制".into(),
                            Err(error) => format!("复制失败：{error}"),
                        };
                    }
                });
        }
        // Create the editor viewport after hotkey/button handling so it opens in the same frame.
        self.update_capture_editor(ctx);
    }
}

impl Drop for DreamScreenshot {
    fn drop(&mut self) {
        if let Some(stop) = self.monitor_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}
