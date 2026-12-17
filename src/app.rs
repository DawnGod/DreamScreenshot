use gpui::{prelude::*, *};
use std::path::PathBuf;

use crate::{
    capture,
    image_document::{ImageDocument, ImageOrigin},
};

#[derive(Default)]
pub struct DreamScreenshotApp {
    selected_tab: usize,
    active_document: Option<ImageDocument>,
    status: String,
}

impl DreamScreenshotApp {
    fn capture_screen(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.status = "正在捕获主显示器…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let captured = capture::capture_primary_monitor()?;
                    ImageDocument::from_capture(captured.image, captured.info.name)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "截图完成");
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_image(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择图片".into()),
        });

        self.status = "等待选择图片…".into();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(mut paths))) => {
                    if paths.is_empty() {
                        return;
                    }
                    let path: PathBuf = paths.remove(0);
                    cx.background_spawn(async move { ImageDocument::open(path) })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error.into()),
                Err(_) => return,
            };

            let _ = this.update(cx, |this, cx| {
                this.set_document_result(result, "图片已导入");
                cx.notify();
            });
        })
        .detach();
    }

    fn set_document_result(&mut self, result: anyhow::Result<ImageDocument>, success: &str) {
        match result {
            Ok(document) => {
                self.status = format!("{success} · {} × {}", document.width(), document.height());
                self.active_document = Some(document);
            }
            Err(error) => {
                self.status = format!("操作失败：{error:#}");
            }
        }
    }
}

impl Render for DreamScreenshotApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = ["截图与 OCR", "剪贴板历史", "设置"];
        let preview = self
            .active_document
            .as_ref()
            .and_then(|document| document.preview_path().map(|path| path.to_path_buf()));
        let dimensions = self
            .active_document
            .as_ref()
            .map(|document| format!("{} × {} px", document.width(), document.height()));
        let origin = self
            .active_document
            .as_ref()
            .map(|document| match &document.origin {
                ImageOrigin::File { path } => format!("文件：{}", path.display()),
                ImageOrigin::ScreenCapture { monitor_name, .. } => {
                    format!("屏幕捕获：{monitor_name}")
                }
                ImageOrigin::Derived { parent_id } => format!("裁剪结果 · 来源 {parent_id}"),
            });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x17191f))
            .text_color(rgb(0xe8eaf0))
            .child(
                div()
                    .h(px(56.))
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(0x30343d))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child("DreamScreenshot"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .children(tabs.iter().enumerate().map(|(index, title)| {
                                div()
                                    .px(px(12.))
                                    .py(px(7.))
                                    .rounded(px(7.))
                                    .bg(if self.selected_tab == index {
                                        rgb(0x343b4a)
                                    } else {
                                        rgb(0x22262e)
                                    })
                                    .child(*title)
                            })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .p(px(24.))
                    .gap(px(16.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .child(match self.selected_tab {
                                1 => "本地剪贴板历史",
                                2 => "应用设置",
                                _ => "截图与图片输入",
                            }),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xaeb5c2))
                            .child(match self.selected_tab {
                                1 => "剪贴板历史将在后续阶段接入。",
                                2 => "应用设置将在后续阶段接入。",
                                _ => {
                                    "捕获主显示器，或导入本地图片。图像文档统一使用源图片像素坐标。"
                                }
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .id("capture-primary-display")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x354b70))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::capture_screen))
                                    .child("截取主显示器"),
                            )
                            .child(
                                div()
                                    .id("import-image")
                                    .px(px(14.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(rgb(0x303640))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::choose_image))
                                    .child("导入图片"),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .min_h(px(280.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgb(0x3a414d))
                            .bg(rgb(0x1d2028))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(preview, |container, path| {
                                container
                                    .child(img(path).size_full().object_fit(ObjectFit::Contain))
                            })
                            .when(self.active_document.is_none(), |container| {
                                container
                                    .child(div().text_color(rgb(0x7f8999)).child("尚未打开图片"))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_color(rgb(0xb9c3d2))
                                    .child(dimensions.unwrap_or_else(|| "未加载图像".into())),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0x7f8999))
                                    .child(origin.unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0x9aa5b5))
                                    .child(self.status.clone()),
                            ),
                    ),
            )
    }
}
