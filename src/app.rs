use gpui::{div, img, prelude::*, px, rgb, Context, MouseButton, Render, Window};
use std::path::PathBuf;
use crate::selection::Selection;
use crate::annotation::Tool;

gpui::actions!(dream_screenshot, [Undo, Redo, CopyImage]);

const PREVIEW_WIDTH: f32 = 900.0;
const PREVIEW_HEIGHT: f32 = 520.0;

#[derive(Default)]
pub struct DreamScreenshot {
    focus_handle: Option<gpui::FocusHandle>,
    status: String,
    last_capture: Option<PathBuf>,
    cropped_capture: Option<PathBuf>,
    ocr_text: String,
    selection: Option<Selection>,
    dragging: bool,
    tool: Tool,
    undo_stack: Vec<PathBuf>,
    redo_stack: Vec<PathBuf>,
    annotation_color: Option<[u8; 4]>,
    stroke_width: Option<i32>,
    annotation_text: String,
    history_entries: Vec<crate::models::ClipboardEntry>,
    history_query: String,
    monitor_enabled: bool,
    monitor_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl DreamScreenshot {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut app=Self { focus_handle: Some(cx.focus_handle()), ..Default::default() };
        if let Err(error)=app.refresh_history() { app.status=format!("Clipboard history unavailable: {error:#}"); }
        app
    }

    fn refresh_history(&mut self) -> anyhow::Result<()> {
        let dir=Self::data_dir();
        std::fs::create_dir_all(&dir)?;
        let store=crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
        self.history_entries=if self.history_query.trim().is_empty() {
            store.recent(50)?
        } else {
            store.search_text(self.history_query.trim(),50)?
        };
        Ok(())
    }


    fn undo_action(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous)=self.undo_stack.pop() {
            if let Some(current)=self.active_image() { self.redo_stack.push(current); }
            self.cropped_capture=Some(previous);
            self.status="Undo complete.".into();
        } else { self.status="Nothing to undo.".into(); }
        cx.notify();
    }
    fn redo_action(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(next)=self.redo_stack.pop() {
            if let Some(current)=self.active_image() { self.undo_stack.push(current); }
            self.cropped_capture=Some(next);
            self.status="Redo complete.".into();
        } else { self.status="Nothing to redo.".into(); }
        cx.notify();
    }
    fn copy_action(&mut self, _: &CopyImage, _: &mut Window, cx: &mut Context<Self>) {
        let result=(|| -> anyhow::Result<()> {
            let path=self.active_image().ok_or_else(||anyhow::anyhow!("No image to copy"))?;
            let image=image::open(path)?.to_rgba8();
            let (width,height)=image.dimensions();
            let mut clipboard=arboard::Clipboard::new()?;
            clipboard.set_image(arboard::ImageData{width:width as usize,height:height as usize,bytes:std::borrow::Cow::Owned(image.into_raw())})?;
            Ok(())
        })();
        self.status=match result { Ok(())=>"Image copied to clipboard.".into(),Err(e)=>format!("Copy failed: {e:#}") };
        cx.notify();
    }

    fn data_dir() -> PathBuf {
        directories::ProjectDirs::from("com", "DawnGod", "DreamScreenshot")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default().join(".dream-screenshot"))
    }
    fn active_image(&self) -> Option<PathBuf> {
        self.cropped_capture.clone().or_else(|| self.last_capture.clone())
    }
    fn export_image(&self, format: image::ImageFormat, extension: &str) -> anyhow::Result<PathBuf> {
        let source=self.active_image().ok_or_else(||anyhow::anyhow!("No image to save"))?;
        let image=image::open(source)?;
        let dir=Self::data_dir().join("exports");
        std::fs::create_dir_all(&dir)?;
        let path=dir.join(format!("screenshot-{}.{}",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f"),extension));
        Self::write_image(image, &path, format)?;
        Ok(path)
    }
    fn write_image(image: image::DynamicImage, path: &std::path::Path, format: image::ImageFormat) -> anyhow::Result<()> {
        if let Some(parent)=path.parent() { std::fs::create_dir_all(parent)?; }
        match format {
            image::ImageFormat::Jpeg => image.to_rgb8().save_with_format(path,format)?,
            _ => image.save_with_format(path,format)?,
        }
        Ok(())
    }
    fn save_as(&self) -> anyhow::Result<Option<PathBuf>> {
        let source=self.active_image().ok_or_else(||anyhow::anyhow!("No image to save"))?;
        let image=image::open(source)?;
        let Some(path)=rfd::FileDialog::new()
            .set_title("Save screenshot")
            .set_file_name("screenshot.png")
            .add_filter("PNG image", &["png"])
            .add_filter("JPEG image", &["jpg", "jpeg"])
            .add_filter("WebP image", &["webp"])
            .save_file() else { return Ok(None); };
        let format=match path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => image::ImageFormat::Jpeg,
            "webp" => image::ImageFormat::WebP,
            _ => image::ImageFormat::Png,
        };
        Self::write_image(image,&path,format)?;
        Ok(Some(path))
    }
}

impl Render for DreamScreenshot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview_path = self.active_image();
        let path_label = preview_path.as_ref().map(|p| p.display().to_string())
            .unwrap_or_else(|| "No capture yet".into());
        let selection = self.selection;
        let selection_box = selection.map(|s| {
            div().absolute().left(px(s.left())).top(px(s.top()))
                .w(px(s.width().max(1.0))).h(px(s.height().max(1.0)))
                .border_2().border_color(rgb(0x42d7ff))
                .bg(rgb(0x42d7ff)).opacity(0.18)
        });

        // The preview is deliberately the first child at window origin (0, 0):
        // GPUI mouse positions are window-relative, so drag coordinates map directly.
        div().size_full().key_context("DreamScreenshot")
            .when_some(self.focus_handle.as_ref(), |this, handle| this.track_focus(handle))
            .on_action(cx.listener(Self::undo_action))
            .on_action(cx.listener(Self::redo_action))
            .on_action(cx.listener(Self::copy_action))
            .bg(rgb(0x17191f)).text_color(rgb(0xe8eaf0))
            .flex().flex_col().gap_3()
            .child(
                div().id("screenshot-preview")
                    .w(px(PREVIEW_WIDTH)).h(px(PREVIEW_HEIGHT))
                    .relative().overflow_hidden().bg(rgb(0x252a34))
                    .when_some(preview_path.clone(), |this, path| {
                        this.child(img(path).size_full().object_fit(gpui::ObjectFit::Fill))
                    })
                    .when(preview_path.is_none(), |this| {
                        this.child(div().size_full().flex().items_center().justify_center()
                            .text_color(rgb(0x9ba3b4))
                            .child("Capture display to load a screenshot preview"))
                    })
                    .when_some(selection_box, |this, selection| this.child(selection))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                        if this.active_image().is_some() {
                            this.selection = Some(Selection::new(f32::from(event.position.x), f32::from(event.position.y)));
                            this.dragging = true;
                            cx.notify();
                        }
                    }))
                    .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                        if this.dragging {
                            if let Some(selection) = this.selection.as_mut() {
                                selection.update(f32::from(event.position.x), f32::from(event.position.y));
                            }
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                        if this.dragging {
                            if let Some(selection) = this.selection.as_mut() {
                                selection.update(f32::from(event.position.x), f32::from(event.position.y));
                            }
                            this.dragging = false;
                            cx.notify();
                        }
                    }))
            )
            .child(div().px_4().pt_2().text_2xl().child("DreamScreenshot"))
            .child(div().px_4().text_color(rgb(0x9ba3b4))
                .child("Windows 10 / 11 · Drag on the preview to select a crop region"))
            .child(div().px_4().flex().gap_2()
                .child(action("矩形", "tool-rectangle", cx.listener(|this,_,_,cx| { this.tool=Tool::Rectangle; this.status="Rectangle tool selected. Drag a region, then Apply.".into(); cx.notify(); })))
                .child(action("箭头", "tool-arrow", cx.listener(|this,_,_,cx| { this.tool=Tool::Arrow; this.status="Arrow tool selected. Drag from start to end, then Apply.".into(); cx.notify(); })))
                .child(action("椭圆", "tool-ellipse", cx.listener(|this,_,_,cx| { this.tool=Tool::Ellipse; this.status="Ellipse tool selected.".into(); cx.notify(); })))
                .child(action("直线", "tool-line", cx.listener(|this,_,_,cx| { this.tool=Tool::Line; this.status="Line tool selected.".into(); cx.notify(); })))
                .child(action("马赛克", "tool-mosaic", cx.listener(|this,_,_,cx| { this.tool=Tool::Mosaic; this.status="Mosaic tool selected.".into(); cx.notify(); })))
                .child(action("文字", "tool-text", cx.listener(|this,_,_,cx| { this.tool=Tool::Text; this.status="Text tool selected. Load text from clipboard, select an area, then apply.".into(); cx.notify(); })))
                .child(action("模糊", "tool-blur", cx.listener(|this,_,_,cx| { this.tool=Tool::Blur; this.status="Blur tool selected.".into(); cx.notify(); })))
                .child(action("红色", "color-red", cx.listener(|this,_,_,cx| { this.annotation_color=Some([255,70,70,255]); this.status="Annotation color: red".into(); cx.notify(); })))
                .child(action("蓝色", "color-blue", cx.listener(|this,_,_,cx| { this.annotation_color=Some([0,160,255,255]); this.status="Annotation color: blue".into(); cx.notify(); })))
                .child(action("绿色", "color-green", cx.listener(|this,_,_,cx| { this.annotation_color=Some([40,200,120,255]); this.status="Annotation color: green".into(); cx.notify(); })))
                .child(action("黄色", "color-yellow", cx.listener(|this,_,_,cx| { this.annotation_color=Some([255,210,40,255]); this.status="Annotation color: yellow".into(); cx.notify(); })))
                .child(action("细", "stroke-thin", cx.listener(|this,_,_,cx| { this.stroke_width=Some(2); this.status="Stroke width: 2 px".into(); cx.notify(); })))
                .child(action("中", "stroke-medium", cx.listener(|this,_,_,cx| { this.stroke_width=Some(4); this.status="Stroke width: 4 px".into(); cx.notify(); })))
                .child(action("粗", "stroke-thick", cx.listener(|this,_,_,cx| { this.stroke_width=Some(8); this.status="Stroke width: 8 px".into(); cx.notify(); })))
                .child(action("读取剪贴板文字", "load-annotation-text", cx.listener(|this,_,_,cx| {
                    this.annotation_text=match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                        Ok(text) => { this.status=format!("Loaded {} characters from clipboard.",text.chars().count()); text }
                        Err(e) => { this.status=format!("Clipboard text unavailable: {e}"); this.annotation_text.clone() }
                    };
                    cx.notify();
                })))
                .child(action("应用标注", "apply-annotation", cx.listener(|this,_,_,cx| {
                    let result=(|| -> anyhow::Result<PathBuf> {
                        let source=this.active_image().ok_or_else(||anyhow::anyhow!("Capture a region first"))?;
                        let s=this.selection.ok_or_else(||anyhow::anyhow!("Select an area on the preview first"))?;
                        let image=image::open(&source)?;
                        let rect=s.to_image_rect(PREVIEW_WIDTH,PREVIEW_HEIGHT,image.width(),image.height()).ok_or_else(||anyhow::anyhow!("Selection is too small"))?;
                        let mut edited=image;
                        let bounds=(rect.x,rect.y,rect.width,rect.height);
                        let color=this.annotation_color.unwrap_or([255,70,70,255]);
                        if this.tool==Tool::Text {
                            crate::annotation::apply_text(&mut edited,bounds,&this.annotation_text,color,28.0)?;
                        } else {
                            crate::annotation::apply(&mut edited,this.tool,bounds,crate::annotation::Style {
                                color,
                                stroke_width:this.stroke_width.unwrap_or(3),
                                ..Default::default()
                            })?;
                        }
                        let dir=Self::data_dir().join("captures"); std::fs::create_dir_all(&dir)?;
                        let path=dir.join(format!("annotated-{}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                        edited.save(&path)?; Ok(path)
                    })();
                    match result {
                        Ok(path) => { if let Some(previous)=this.active_image() { this.undo_stack.push(previous); } this.redo_stack.clear(); this.cropped_capture=Some(path); this.selection=None; this.status="Annotation applied.".into(); }
                        Err(e) => this.status=format!("Annotation failed: {e:#}"),
                    }
                    cx.notify();
                })))
                .child(action("撤销", "undo-annotation", cx.listener(|this,_,_,cx| {
                    if let Some(previous)=this.undo_stack.pop() {
                        if let Some(current)=this.active_image() { this.redo_stack.push(current); }
                        this.cropped_capture=Some(previous);
                        this.status="Undo complete.".into();
                    } else { this.status="Nothing to undo.".into(); }
                    cx.notify();
                })))
                .child(action("重做", "redo-annotation", cx.listener(|this,_,_,cx| {
                    if let Some(next)=this.redo_stack.pop() {
                        if let Some(current)=this.active_image() { this.undo_stack.push(current); }
                        this.cropped_capture=Some(next);
                        this.status="Redo complete.".into();
                    } else { this.status="Nothing to redo.".into(); }
                    cx.notify();
                }))))
            .child(div().px_4().flex().gap_3()
                .child(action("Capture region", "capture-region", cx.listener(|this, _, _, cx| {
                    let result = (|| -> anyhow::Result<Option<PathBuf>> {
                        let output_dir=Self::data_dir().join("captures");
                        std::fs::create_dir_all(&output_dir)?;
                        let raw=output_dir.join(format!("screen-{}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                        let captured=crate::screenshot::capture_primary_display(&raw)?;
                        #[cfg(windows)]
                        {
                            let image=image::open(&captured)?;
                            let width=i32::try_from(image.width())?;
                            let height=i32::try_from(image.height())?;
                            match crate::native_overlay::select_primary_display_region(width,height)? {
                                Some(rect) => {
                                    let crop=output_dir.join(format!("region-{}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                                    crate::screenshot::crop_region(captured,crate::models::Rect{x:rect.x,y:rect.y,width:rect.width,height:rect.height},&crop)?;
                                    Ok(Some(crop))
                                }
                                None => Ok(None),
                            }
                        }
                        #[cfg(not(windows))]
                        { Ok(Some(captured)) }
                    })();
                    match result {
                        Ok(Some(path)) => {
                            this.last_capture=Some(path.clone());
                            this.cropped_capture=Some(path);
                            this.selection=None;
                            this.undo_stack.clear();
                            this.redo_stack.clear();
                            this.ocr_text.clear();
                            this.status="Region captured. Run OCR or copy/save the image.".into();
                        }
                        Ok(None) => this.status="Screenshot selection cancelled.".into(),
                        Err(e) => this.status=format!("Region capture failed: {e:#}"),
                    }
                    cx.notify();
                })))
                .child(action("Crop selection", "crop-selection", cx.listener(|this, _, _, cx| {
                    let result = (|| -> anyhow::Result<PathBuf> {
                        let source = this.last_capture.clone().ok_or_else(|| anyhow::anyhow!("Capture a display first"))?;
                        let selection = this.selection.ok_or_else(|| anyhow::anyhow!("Drag to select a region first"))?;
                        let image = image::open(&source)?;
                        let rect = selection.to_image_rect(PREVIEW_WIDTH, PREVIEW_HEIGHT, image.width(), image.height())
                            .ok_or_else(|| anyhow::anyhow!("Selection is too small"))?;
                        let output_dir = Self::data_dir().join("captures");
                        std::fs::create_dir_all(&output_dir)?;
                        let output = output_dir.join(format!("crop-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                        crate::screenshot::crop_region(source, rect, &output)?;
                        Ok(output)
                    })();
                    match result {
                        Ok(path) => {
                            this.cropped_capture = Some(path);
                            this.selection = None;
                            this.status = "Region cropped and saved.".into();
                        }
                        Err(e) => this.status = format!("Crop failed: {e:#}"),
                    }
                    cx.notify();
                })))
                .child(action("另存为…", "save-as", cx.listener(|this,_,_,cx| {
                    this.status=match this.save_as() {
                        Ok(Some(path))=>format!("Screenshot saved: {}",path.display()),
                        Ok(None)=>"Save cancelled.".into(),
                        Err(e)=>format!("Save failed: {e:#}"),
                    };
                    cx.notify();
                })))
                .child(action("快速保存 PNG", "save-png", cx.listener(|this,_,_,cx| {
                    this.status=match this.export_image(image::ImageFormat::Png,"png") {
                        Ok(path)=>format!("PNG saved: {}",path.display()),
                        Err(e)=>format!("PNG save failed: {e:#}"),
                    };
                    cx.notify();
                })))
                .child(action("复制图片", "copy-image", cx.listener(|this,_,_,cx| {
                    let result=(|| -> anyhow::Result<()> {
                        let path=this.active_image().ok_or_else(||anyhow::anyhow!("No image to copy"))?;
                        let image=image::open(path)?.to_rgba8();
                        let (width,height)=image.dimensions();
                        let mut clipboard=arboard::Clipboard::new()?;
                        clipboard.set_image(arboard::ImageData{width:width as usize,height:height as usize,bytes:std::borrow::Cow::Owned(image.into_raw())})?;
                        Ok(())
                    })();
                    this.status=match result { Ok(())=>"Image copied to clipboard.".into(),Err(e)=>format!("Copy failed: {e:#}") };
                    cx.notify();
                })))
                .child(action("OCR active image", "run-ocr", cx.listener(|this, _, _, cx| {
                    this.status = match this.active_image() {
                        Some(path) => match crate::ocr::recognize(path, "eng+jpn+chi_sim") {
                            Ok(text) => {
                                this.ocr_text = text;
                                format!("OCR complete ({} chars).", this.ocr_text.chars().count())
                            }
                            Err(e) => format!("OCR failed: {e:#}"),
                        },
                        None => "Capture a display before running OCR.".into(),
                    };
                    cx.notify();
                })))
                .child(action("Save clipboard item", "save-clipboard", cx.listener(|this, _, _, cx| {
                    let result = (|| -> anyhow::Result<Option<String>> {
                        let dir = Self::data_dir();
                        std::fs::create_dir_all(&dir)?;
                        let store = crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
                        let mut clip = crate::clipboard::ClipboardService::new()?;
                        Ok(clip.capture(&store, dir.join("clipboard-images"))?.map(|e| format!("{:?}", e.kind)))
                    })();
                    this.status = match result {
                        Ok(Some(kind)) => { let _=this.refresh_history(); format!("Saved clipboard item: {kind}.") },
                        Ok(None) => "Clipboard has no supported text/image.".into(),
                        Err(e) => format!("Clipboard error: {e:#}"),
                    };
                    cx.notify();
                }))))
            .child(div().px_4().text_sm().text_color(rgb(0x9ba3b4)).child(path_label))
            .child(div().mx_4().p_3().rounded_lg().bg(rgb(0x222630)).flex().flex_col().gap_2()
                .child("OCR result")
                .child(action("复制 OCR 文字", "copy-ocr-text", cx.listener(|this,_,_,cx| {
                    this.status=match arboard::Clipboard::new().and_then(|mut c| c.set_text(this.ocr_text.clone())) {
                        Ok(()) => "OCR text copied to clipboard.".into(),
                        Err(e) => format!("Copy OCR text failed: {e}"),
                    };
                    cx.notify();
                })))
                .child(div().text_sm().text_color(rgb(0xc6cad4)).child(
                    if self.ocr_text.is_empty() { "Run OCR to extract text from the active image.".to_string() }
                    else { self.ocr_text.clone() }
                )))

            .child(div().mx_4().p_3().rounded_lg().bg(rgb(0x222630)).flex().flex_col().gap_2()
                .child(div().flex().items_center().justify_between()
                    .child("Clipboard history (latest 50)")
                    .child(action("刷新", "refresh-clipboard-history", cx.listener(|this,_,_,cx| {
                        this.status=match this.refresh_history() {
                            Ok(())=>format!("Loaded {} clipboard items.",this.history_entries.len()),
                            Err(e)=>format!("History load failed: {e:#}"),
                        };
                        cx.notify();
                    })))
                    .child(action("按剪贴板关键词搜索", "search-history-from-clipboard", cx.listener(|this,_,_,cx| {
                        let result=(|| -> anyhow::Result<()> {
                            let query=arboard::Clipboard::new()?.get_text()?;
                            if query.trim().is_empty() { anyhow::bail!("Clipboard text is empty"); }
                            this.history_query=query.chars().take(128).collect();
                            this.refresh_history()?;
                            Ok(())
                        })();
                        this.status=match result {
                            Ok(())=>format!("Search results for: {}",this.history_query.chars().take(40).collect::<String>()),
                            Err(e)=>format!("History search failed: {e:#}"),
                        };
                        cx.notify();
                    })))
                    .child(action("清除搜索", "clear-history-search", cx.listener(|this,_,_,cx| {
                        this.history_query.clear();
                        this.status=match this.refresh_history() {
                            Ok(())=>"History search cleared.".into(),
                            Err(e)=>format!("History refresh failed: {e:#}"),
                        };
                        cx.notify();
                    })))
                    .child(action(if self.monitor_enabled {"停止自动监听"} else {"启动自动监听"}, "toggle-clipboard-monitor", cx.listener(|this,_,_,cx| {
                        if this.monitor_enabled {
                            if let Some(stop)=this.monitor_stop.take() {
                                stop.store(true,std::sync::atomic::Ordering::Relaxed);
                            }
                            this.monitor_enabled=false;
                            this.status="Clipboard monitoring paused.".into();
                        } else {
                            let dir=Self::data_dir();
                            let stop=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                            crate::clipboard::start_monitor(dir.join("history.sqlite3"),dir.join("clipboard-images"),stop.clone());
                            this.monitor_stop=Some(stop);
                            this.monitor_enabled=true;
                            this.status="Clipboard monitoring enabled (700 ms polling; max 500 unpinned entries).".into();
                        }
                        cx.notify();
                    })))
                    .child(action("清空未置顶", "clear-unpinned-history", cx.listener(|this,_,_,cx| {
                        let result=(|| -> anyhow::Result<()> {
                            let dir=Self::data_dir();
                            let store=crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
                            store.clear_unpinned()?;
                            this.refresh_history()?;
                            Ok(())
                        })();
                        this.status=match result { Ok(())=>"Cleared all unpinned clipboard items.".into(), Err(e)=>format!("Clear history failed: {e:#}") };
                        cx.notify();
                    }))))
                .children(self.history_entries.iter().enumerate().map(|(index,entry)| {
                    let label=match &entry.kind {
                        crate::models::ClipboardKind::Text => format!("文本 · {}", entry.text.as_deref().unwrap_or("").chars().take(100).collect::<String>().replace('\n'," ")),
                        crate::models::ClipboardKind::Image => "图片".to_string(),
                        crate::models::ClipboardKind::Html => "HTML 内容".to_string(),
                        crate::models::ClipboardKind::Files => "文件列表".to_string(),
                        crate::models::ClipboardKind::Unknown => "未知内容".to_string(),
                    };
                    let copy_entry=entry.clone();
                    let pin_id=entry.id.clone();
                    let delete_id=entry.id.clone();
                    div().id(("history-entry", index)).px_2().py_2().flex().gap_2().items_center()
                        .when(entry.image_path.is_some(), |row| {
                            let path=entry.image_path.clone().map(PathBuf::from).unwrap_or_default();
                            row.child(div().id(("history-thumbnail", index)).w(px(64.0)).h(px(44.0)).overflow_hidden()
                                .child(img(path).size_full().object_fit(gpui::ObjectFit::Contain)))
                        })
                        .child(div().id(("history-copy", index)).flex_1().text_sm().text_color(rgb(0xc6cad4))
                            .child(format!("{} {}", if entry.pinned {"📌"} else {" "}, label))
                            .on_click(cx.listener(move |this,_,_,cx| {
                                let result=(|| -> anyhow::Result<()> {
                                    let mut clipboard=arboard::Clipboard::new()?;
                                    match &copy_entry.kind {
                                        crate::models::ClipboardKind::Text => clipboard.set_text(copy_entry.text.clone().unwrap_or_default())?,
                                        crate::models::ClipboardKind::Image => {
                                            let path=copy_entry.image_path.as_ref().ok_or_else(||anyhow::anyhow!("Image history path is missing"))?;
                                            let bitmap=image::open(path)?.to_rgba8();
                                            let (width,height)=bitmap.dimensions();
                                            clipboard.set_image(arboard::ImageData{width:width as usize,height:height as usize,bytes:std::borrow::Cow::Owned(bitmap.into_raw())})?;
                                        }
                                        _ => anyhow::bail!("This clipboard format cannot be restored yet"),
                                    }
                                    Ok(())
                                })();
                                this.status=match result {
                                    Ok(())=>"Clipboard item copied.".into(),
                                    Err(e)=>format!("Copy history item failed: {e:#}"),
                                };
                                cx.notify();
                            })))
                        .child(div().id(("history-pin", index)).px_2().py_1().rounded_md().bg(rgb(0x303746))
                            .text_sm().child(if entry.pinned {"取消置顶"} else {"置顶"})
                            .on_click(cx.listener(move |this,_,_,cx| {
                                let result=(|| -> anyhow::Result<()> {
                                    let dir=Self::data_dir();
                                    let store=crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
                                    let current=this.history_entries.iter().find(|item|item.id==pin_id).map(|item|item.pinned).unwrap_or(false);
                                    store.set_pinned(&pin_id,!current)?;
                                    this.refresh_history()?;
                                    Ok(())
                                })();
                                this.status=match result {Ok(())=>"Clipboard item pin updated.".into(),Err(e)=>format!("Pin update failed: {e:#}")};
                                cx.notify();
                            })))
                        .child(div().id(("history-delete", index)).px_2().py_1().rounded_md().bg(rgb(0x493039))
                            .text_sm().child("删除")
                            .on_click(cx.listener(move |this,_,_,cx| {
                                let result=(|| -> anyhow::Result<()> {
                                    let dir=Self::data_dir();
                                    let store=crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
                                    store.delete(&delete_id)?;
                                    this.refresh_history()?;
                                    Ok(())
                                })();
                                this.status=match result {Ok(())=>"Clipboard item deleted.".into(),Err(e)=>format!("Delete failed: {e:#}")};
                                cx.notify();
                            })))
                })))
            .child(div().px_4().text_sm().text_color(rgb(0x9ba3b4)).child(self.status.clone()))
    }
}

fn action(
    label: &'static str,
    id: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div().id(id).px_4().py_3().rounded_md().bg(rgb(0x303746))
        .text_color(rgb(0xf4f6fb)).text_sm().cursor_pointer()
        .child(label).on_click(on_click)
}
