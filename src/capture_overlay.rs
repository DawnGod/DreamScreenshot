use gpui::{
    div, img, prelude::*, px, rgb, rgba, Bounds, Context, DispatchPhase,
    Hitbox, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    Point as UiPoint, Render, Window,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    capture::WindowRegion,
    image_document::ImageDocument,
    selection::{ImageViewport, Point, Rect, SelectionRect},
    clipboard,
    pin_window,
};

gpui::actions!(capture_overlay_actions, [
    CancelCapture,
    ConfirmCapture,
    CopyCapture,
    SaveCapture,
    PinCapture,
    SelectAllCapture,
]);

pub struct CaptureOverlay {
    document: ImageDocument,
    drag_start: Option<Point>,
    drag_current: Option<Point>,
    selection: Option<SelectionRect>,
    status: Option<String>,
    cursor: Option<Point>,
    window_regions: Vec<WindowRegion>,
    hovered_window: Option<usize>,
    window_candidate: Option<usize>,
    capture_active: Arc<AtomicBool>,
}

impl CaptureOverlay {
    pub fn new(
        document: ImageDocument,
        capture_active: Arc<AtomicBool>,
        window_regions: Vec<WindowRegion>,
    ) -> Self {
        Self {
            document,
            drag_start: None,
            drag_current: None,
            selection: None,
            status: None,
            cursor: None,
            window_regions,
            hovered_window: None,
            window_candidate: None,
            capture_active,
        }
    }

    fn window_at(&self, point: Point) -> Option<usize> {
        self.window_regions.iter().position(|region| {
            let left = f64::from(region.x);
            let top = f64::from(region.y);
            let right = left + f64::from(region.width);
            let bottom = top + f64::from(region.height);
            point.x >= left && point.x < right && point.y >= top && point.y < bottom
        })
    }

    fn hovered_window_ui_rect(
        &self,
        bounds: Bounds<gpui::Pixels>,
    ) -> Option<(f32, f32, f32, f32)> {
        let region = self.window_regions.get(self.hovered_window?)?;
        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(bounds.size.width),
                height: (f64::from(bounds.size.height) - 84.0).max(1.0),
            },
            self.document.width(),
            self.document.height(),
        )?;
        Some((
            (viewport.content.x + f64::from(region.x) * viewport.scale) as f32,
            (viewport.content.y + f64::from(region.y) * viewport.scale) as f32,
            (f64::from(region.width) * viewport.scale) as f32,
            (f64::from(region.height) * viewport.scale) as f32,
        ))
    }

    fn hovered_window_label(&self) -> Option<String> {
        self.window_regions.get(self.hovered_window?).map(|region| {
            format!("窗口：{}", region.title)
        })
    }

    fn selected_document(&self) -> anyhow::Result<ImageDocument> {
        match self.selection {
            Some(selection) => self.document.crop(selection),
            None => anyhow::bail!("请先拖动鼠标选择截图区域"),
        }
    }

    fn close_overlay(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        self.capture_active.store(false, Ordering::Release);
        // The main editor was hidden before capture. Removing this overlay
        // returns focus to the application that was active before the capture.
        window.remove_window();
    }

    fn cancel(&mut self, _: &CancelCapture, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlay(window, cx);
    }

    fn confirm(&mut self, _: &ConfirmCapture, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(window, cx);
    }

    fn copy_action(&mut self, _: &CopyCapture, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(window, cx);
    }

    fn save_action(&mut self, _: &SaveCapture, window: &mut Window, cx: &mut Context<Self>) {
        self.save_selection(window, cx);
    }

    fn pin_action(&mut self, _: &PinCapture, window: &mut Window, cx: &mut Context<Self>) {
        self.pin_selection(window, cx);
    }

    fn select_all_action(
        &mut self,
        _: &SelectAllCapture,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection = SelectionRect::from_points(
            Point { x: 0.0, y: 0.0 },
            Point {
                x: f64::from(self.document.width()),
                y: f64::from(self.document.height()),
            },
            self.document.width(),
            self.document.height(),
        );
        self.drag_start = None;
        self.drag_current = None;
        self.window_candidate = None;
        self.hovered_window = None;
        self.status = Some("已选择整个屏幕。Enter 复制，Ctrl+S 保存，Ctrl+T 贴图。".into());
        cx.notify();
    }

    fn current_selection(&self) -> Option<SelectionRect> {
        self.selection.or_else(|| {
            let (Some(start), Some(end)) = (self.drag_start, self.drag_current) else {
                return None;
            };
            SelectionRect::from_points(
                start,
                end,
                self.document.width(),
                self.document.height(),
            )
        })
    }

    fn cursor_ui_position(&self, bounds: Bounds<gpui::Pixels>) -> Option<(f32, f32)> {
        let point = self.cursor?;
        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(bounds.size.width),
                height: (f64::from(bounds.size.height) - 84.0).max(1.0),
            },
            self.document.width(),
            self.document.height(),
        )?;
        Some((
            (viewport.content.x + point.x * viewport.scale) as f32,
            (viewport.content.y + point.y * viewport.scale) as f32,
        ))
    }

    fn copy_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_document().and_then(|document| {
            clipboard::write_image(document.image())?;
            Ok((document.width(), document.height()))
        }) {
            Ok((width, height)) => {
                self.status = Some(format!("已复制 {width} × {height} px"));
                self.close_overlay(window, cx);
            }
            Err(error) => {
                self.status = Some(format!("复制失败：{error:#}"));
                cx.notify();
            }
        }
    }

    fn save_selection(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let document = match self.selected_document() {
            Ok(document) => document,
            Err(error) => {
                self.status = Some(format!("无法保存：{error:#}"));
                cx.notify();
                return;
            }
        };

        let directory = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&directory, Some("Screenshot.png"));

        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(mut path))) => {
                    if !path.extension().is_some_and(|extension| {
                        extension.to_string_lossy().eq_ignore_ascii_case("png")
                    }) {
                        path.set_extension("png");
                    }
                    cx.background_spawn(async move {
                        document.save_png(&path).map(|()| path)
                    })
                    .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(error)) => Err(error.into()),
                Err(_) => return,
            };

            let _ = this.update(cx, |this, cx| {
                this.status = Some(match result {
                    Ok(path) => format!("已保存：{}", path.display()),
                    Err(error) => format!("保存失败：{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn pin_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_document() {
            Ok(document) => match pin_window::open(document, cx) {
                Ok(()) => self.close_overlay(window, cx),
                Err(error) => {
                    self.status = Some(format!("贴图失败：{error:#}"));
                    cx.notify();
                },
            },
            Err(error) => {
                self.status = Some(format!("无法贴图：{error:#}"));
                cx.notify();
            },
        }
    }

    fn pointer_to_image(
        position: UiPoint<gpui::Pixels>,
        bounds: Bounds<gpui::Pixels>,
        image_width: u32,
        image_height: u32,
        clamp_to_image: bool,
    ) -> Option<Point> {
        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(bounds.size.width),
                height: f64::from(bounds.size.height),
            },
            image_width,
            image_height,
        )?;

        let mut local = Point {
            x: f64::from(position.x - bounds.origin.x),
            y: f64::from(position.y - bounds.origin.y),
        };

        if clamp_to_image {
            local.x = local.x.clamp(viewport.content.x, viewport.content.right());
            local.y = local.y.clamp(viewport.content.y, viewport.content.bottom());
        }

        viewport.to_image_point(local)
    }

    fn begin_drag(
        &mut self,
        event: &MouseDownEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        window: &Window,
    ) {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }

        let bounds = hitbox.bounds;
        // Leave the bottom toolbar interactive instead of treating it as a
        // selection start.
        if event.position.y >= bounds.bottom() {
            return;
        }

        if let Some(point) = Self::pointer_to_image(
            event.position,
            bounds,
            self.document.width(),
            self.document.height(),
            false,
        ) {
            let hovered_window = self.window_at(point);
            self.cursor = Some(point);
            self.hovered_window = hovered_window;
            self.window_candidate = hovered_window;
            self.drag_start = Some(point);
            self.drag_current = Some(point);
            self.selection = None;
            self.status = None;
            let _ = window;
        }
    }

    fn update_drag(
        &mut self,
        event: &MouseMoveEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble {
            return;
        }

        let Some(point) = Self::pointer_to_image(
            event.position,
            hitbox.bounds,
            self.document.width(),
            self.document.height(),
            true,
        ) else {
            return;
        };

        self.cursor = Some(point);
        if self.drag_start.is_some() {
            self.drag_current = Some(point);
        } else {
            let hovered = self.window_at(point);
            if self.hovered_window != hovered {
                self.hovered_window = hovered;
                self.status = None;
            }
        }
        cx.notify();
    }

    fn finish_drag(
        &mut self,
        event: &MouseUpEvent,
        phase: DispatchPhase,
        hitbox: &Hitbox,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
            return;
        }

        let Some(start) = self.drag_start.take() else {
            return;
        };
        let end = Self::pointer_to_image(
            event.position,
            hitbox.bounds,
            self.document.width(),
            self.document.height(),
            true,
        )
        .or(self.drag_current);

        self.drag_current = None;
        self.cursor = end;
        let is_click = end.is_some_and(|end| {
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            dx * dx + dy * dy <= 16.0
        });

        if is_click {
            if let Some(index) = self.window_candidate.take() {
                if let Some(region) = self.window_regions.get(index) {
                    self.selection = SelectionRect::from_points(
                        Point {
                            x: f64::from(region.x),
                            y: f64::from(region.y),
                        },
                        Point {
                            x: f64::from(region.x + region.width),
                            y: f64::from(region.y + region.height),
                        },
                        self.document.width(),
                        self.document.height(),
                    );
                    self.status = Some(format!(
                        "已选中窗口：{} · {} × {} px",
                        region.title,
                        region.width,
                        region.height,
                    ));
                    self.hovered_window = Some(index);
                    cx.notify();
                    return;
                }
            }
        }

        self.window_candidate = None;
        self.selection = end.and_then(|end| {
            SelectionRect::from_points(
                start,
                end,
                self.document.width(),
                self.document.height(),
            )
        });
        self.status = None;
        cx.notify();
    }

    fn selection_ui_rect(&self, bounds: Bounds<gpui::Pixels>) -> Option<(f32, f32, f32, f32)> {
        let selection = self.current_selection()?;

        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(bounds.size.width),
                height: (f64::from(bounds.size.height) - 84.0).max(1.0),
            },
            self.document.width(),
            self.document.height(),
        )?;

        Some((
            (viewport.content.x + selection.rect.x * viewport.scale) as f32,
            (viewport.content.y + selection.rect.y * viewport.scale) as f32,
            (selection.rect.width * viewport.scale) as f32,
            (selection.rect.height * viewport.scale) as f32,
        ))
    }

    fn toolbar_button(
        id: &'static str,
        label: &'static str,
        color: u32,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(7.0))
            .bg(rgb(color))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _event, window, cx| {
                action(this, window, cx);
            }))
            .child(label)
    }
}

impl Render for CaptureOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = self
            .document
            .preview_path()
            .map(|path| path.to_path_buf());
        let bounds = _window.bounds();
        let selection_ui = self.selection_ui_rect(bounds);
        let current_selection = self.current_selection();
        let has_selection = current_selection.is_some();
        let hovered_window_ui = if self.selection.is_none() && self.drag_start.is_none() {
            self.hovered_window_ui_rect(bounds)
        } else {
            None
        };
        let visual_selection_ui = selection_ui.or(hovered_window_ui);
        let selection_details = current_selection.map(|selection| {
            format!(
                "{} × {} px",
                selection.rect.width.round() as u32,
                selection.rect.height.round() as u32,
            )
        }).or_else(|| self.hovered_window_label());
        let cursor_ui = self.cursor_ui_position(bounds);

        div()
            .size_full()
            .relative()
            .key_context("DreamScreenshotCaptureOverlay")
            .bg(rgb(0x12151c))
            .on_action(cx.listener(|this, action: &CancelCapture, window, cx| {
                this.cancel(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ConfirmCapture, window, cx| {
                this.confirm(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &CopyCapture, window, cx| {
                this.copy_action(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SaveCapture, window, cx| {
                this.save_action(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &PinCapture, window, cx| {
                this.pin_action(action, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SelectAllCapture, window, cx| {
                this.select_all_action(action, window, cx);
            }))
            .when_some(preview, |root, path| {
                root.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .right(px(0.0))
                        .bottom(px(84.0))
                        .child(
                            img(path)
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
            })
            .child({
                let mut shade = div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .right(px(0.0))
                    .bottom(px(84.0));
                if let Some((x, y, width, height)) = visual_selection_ui {
                    let screen_width = f32::from(bounds.size.width);
                    let content_height = (f32::from(bounds.size.height) - 84.0).max(1.0);
                    let shade_color = rgba(0x00000058);

                    if y > 0.0 {
                        shade = shade.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .right(px(0.0))
                                .top(px(0.0))
                                .h(px(y))
                                .bg(shade_color),
                        );
                    }
                    if y + height < content_height {
                        shade = shade.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .right(px(0.0))
                                .top(px(y + height))
                                .bottom(px(0.0))
                                .bg(shade_color),
                        );
                    }
                    if x > 0.0 {
                        shade = shade.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .top(px(y))
                                .w(px(x))
                                .h(px(height))
                                .bg(shade_color),
                        );
                    }
                    if x + width < screen_width {
                        shade = shade.child(
                            div()
                                .absolute()
                                .left(px(x + width))
                                .right(px(0.0))
                                .top(px(y))
                                .h(px(height))
                                .bg(shade_color),
                        );
                    }
                    shade
                } else {
                    shade.bg(rgba(0x00000058))
                }
            })
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(px(84.0))
                    .px(px(24.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(rgba(0x17191fee))
                    .border_t_1()
                    .border_color(rgb(0x454c59))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .text_color(rgb(0xffffff))
                                    .child(if has_selection {
                                        "已选择区域"
                                    } else {
                                        "拖动鼠标选择截图区域"
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0xaeb5c2))
                                    .child(
                                        self.status
                                            .clone()
                                            .or_else(|| selection_details.clone())
                                            .unwrap_or_else(|| {
                                                "Enter / Ctrl+C 复制 · Ctrl+S 保存 · Ctrl+T 贴图 · Ctrl+A 全屏 · Esc 取消"
                                                    .to_owned()
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(Self::toolbar_button(
                                "capture-fullscreen",
                                "全屏 Ctrl+A",
                                0x3c424d,
                                |this, _window, cx| {
                                    this.selection = SelectionRect::from_points(
                                        Point { x: 0.0, y: 0.0 },
                                        Point {
                                            x: f64::from(this.document.width()),
                                            y: f64::from(this.document.height()),
                                        },
                                        this.document.width(),
                                        this.document.height(),
                                    );
                                    this.drag_start = None;
                                    this.drag_current = None;
                                    this.status = Some("已选择整个屏幕。".into());
                                    cx.notify();
                                },
                                cx,
                            ))
                            .when(has_selection, |row| {
                                row.child(Self::toolbar_button(
                                    "capture-copy",
                                    "复制",
                                    0x276749,
                                    |this, window, cx| this.copy_selection(window, cx),
                                    cx,
                                ))
                                .child(Self::toolbar_button(
                                    "capture-save",
                                    "保存",
                                    0x354b70,
                                    |this, window, cx| this.save_selection(window, cx),
                                    cx,
                                ))
                                .child(Self::toolbar_button(
                                    "capture-pin",
                                    "贴图",
                                    0x8a6d2f,
                                    |this, window, cx| this.pin_selection(window, cx),
                                    cx,
                                ))
                            })
                            .child(Self::toolbar_button(
                                "capture-cancel",
                                "取消 Esc",
                                0x3c424d,
                                |this, window, cx| {
                                    this.close_overlay(window, cx);
                                },
                                cx,
                            )),
                    ),
            )
            .when_some(visual_selection_ui, |root, (x, y, width, height)| {
                let is_actual_selection = selection_ui.is_some();
                root.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(width))
                        .h(px(height))
                        .border_2()
                        .border_color(if is_actual_selection {
                            rgb(0x55d6be)
                        } else {
                            rgb(0xf6c85f)
                        })
                        .bg(if is_actual_selection {
                            rgba(0x55d6be12)
                        } else {
                            rgba(0xf6c85f10)
                        }),
                )
            })
            .when_some(cursor_ui, |root, (x, y)| {
                root.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .top(px(y))
                        .h(px(1.0))
                        .bg(rgba(0xffffffb0)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(0.0))
                        .bottom(px(84.0))
                        .w(px(1.0))
                        .bg(rgba(0xffffffb0)),
                )
            })
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .right(px(0.0))
                    .bottom(px(84.0))
                    .on_mouse_down_all({
                        let view = cx.weak_entity();
                        move |event, phase, hitbox, window, app| {
                            let _ = view.update_in(app, |this, _, _cx| {
                                this.begin_drag(event, phase, hitbox, window);
                            });
                        }
                    })
                    .on_mouse_move_all({
                        let view = cx.weak_entity();
                        move |event, phase, hitbox, _window, app| {
                            let _ = view.update_in(app, |this, _, cx| {
                                this.update_drag(event, phase, hitbox, cx);
                            });
                        }
                    })
                    .on_mouse_up_all({
                        let view = cx.weak_entity();
                        move |event, phase, hitbox, _window, app| {
                            let _ = view.update_in(app, |this, _, cx| {
                                this.finish_drag(event, phase, hitbox, cx);
                            });
                        }
                    }),
            )
    }
}
