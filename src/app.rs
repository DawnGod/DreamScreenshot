use gpui::*;

#[derive(Default)]
pub struct DreamScreenshotApp {
    selected_tab: usize,
}

impl Render for DreamScreenshotApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = ["截图与 OCR", "剪贴板历史", "设置"];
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
                    .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).child("DreamScreenshot"))
                    .child(div().flex().gap(px(8.)).children(tabs.iter().enumerate().map(|(index, title)| {
                        div()
                            .px(px(12.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .bg(if self.selected_tab == index { rgb(0x343b4a) } else { rgb(0x22262e) })
                            .child(*title)
                    }))),
            )
            .child(
                div()
                    .flex_1()
                    .p(px(24.))
                    .gap(px(16.))
                    .child(div().text_size(px(24.)).font_weight(FontWeight::BOLD).child(match self.selected_tab {
                        1 => "本地剪贴板历史",
                        2 => "应用设置",
                        _ => "截图、识别与标注",
                    }))
                    .child(div().text_color(rgb(0xaeb5c2)).child(match self.selected_tab {
                        1 => "剪贴板服务与 SQLite 存储模块已拆分。",
                        2 => "OCR 引擎、历史保留策略与隐私过滤设置。",
                        _ => "从屏幕捕获或导入图片，提取文字并在原图上查看识别区域。",
                    }))
                    .child(div().flex().gap(px(10.)).child(action_button("开始截图")).child(action_button("导入图片")).child(action_button("识别当前图片")))
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .min_h(px(240.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgb(0x3a414d))
                            .bg(rgb(0x1d2028))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(0x7f8999))
                            .child("图片预览 / OCR 文字框 / 标注画布"),
                    ),
            )
    }
}

fn action_button(label: &'static str) -> impl IntoElement {
    div().px(px(14.)).py(px(9.)).rounded(px(8.)).bg(rgb(0x354b70)).text_color(rgb(0xffffff)).child(label)
}
