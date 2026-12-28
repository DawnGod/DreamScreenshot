//! OCR results: recognized lines, extracted links and e-mail addresses.

use std::path::Path;
use std::process;
use std::sync::Arc;

use gpui::{Context, Window, div, prelude::*, rgb};
use image::RgbaImage;

use super::{BACKGROUND, MUTED, TEXT, button};
use crate::app::AppState;
use crate::clipboard::{Command, Snapshot, lock, record};
use crate::i18n::{is_chinese, tr};
use crate::models;
use crate::ocr::{OcrResult, engine, recognize};
use crate::privacy::sensitive_reason;

pub struct OcrView {
    image: Arc<RgbaImage>,
    id: Option<i64>,
    result: Option<Result<OcrResult, String>>,
    installing: bool,
    install_error: Option<String>,
}

/// The package manager command that installs Tesseract, where one can do so
/// from a desktop app.
fn installer() -> Option<process::Command> {
    if cfg!(windows) {
        let mut command = process::Command::new("winget");
        command.args([
            "install",
            "--exact",
            "--id",
            "UB-Mannheim.TesseractOCR",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
        ]);
        models::hide_console(&mut command);
        Some(command)
    } else if cfg!(target_os = "macos") {
        let brew = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
            .into_iter()
            .find(|p| Path::new(p).is_file())?;
        let mut command = process::Command::new(brew);
        command.args(["install", "tesseract"]);
        Some(command)
    } else {
        None
    }
}

fn install_engine() -> Result<(), String> {
    let mut command = installer().ok_or_else(|| {
        tr("Automatic installation is not available here", "此系统不支持自动安装").to_string()
    })?;
    let output = command.output().map_err(|e| {
        format!("{}: {e}", tr("Could not run the package manager", "无法运行包管理器"))
    })?;
    // winget can exit non-zero when the package is already there, so look for
    // the program itself.
    if engine().is_some() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    let log = if errors.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        errors
    };
    let last = log
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.len() > 3)
        .unwrap_or_default();
    Err(format!(
        "{} ({}): {last}",
        tr("Engine installation failed", "引擎安装失败"),
        output.status
    ))
}

impl OcrView {
    pub fn new(image: RgbaImage, id: Option<i64>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            image: Arc::new(image),
            id,
            result: None,
            installing: false,
            install_error: None,
        };
        this.run(cx);
        this
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        self.result = None;
        let image = self.image.clone();
        let id = self.id;
        let task = cx
            .background_executor()
            .spawn(async move { recognize(&image).map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if let (Ok(found), Some(id)) = (&result, id) {
                    let state = cx.global::<AppState>();
                    let store = lock(&state.store);
                    let text = found.text();
                    // Never index text that looks like a secret.
                    if sensitive_reason(&text, &store.exclusions()).is_none() {
                        if let Err(error) = store.set_ocr(id, &text) {
                            log::error!("could not store OCR text: {error}");
                        }
                        state.clip.changed();
                    }
                }
                this.result = Some(result);
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    /// Install the engine on request, then recognize the same image again.
    fn install(&mut self, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        self.install_error = None;
        let task = cx.background_executor().spawn(async { install_engine() });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            this.update(cx, |this, cx| {
                this.installing = false;
                match outcome {
                    Ok(()) => this.run(cx),
                    Err(error) => this.install_error = Some(error),
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }
}

/// Copy to the clipboard and, unless paused or sensitive, keep in history.
fn copy(text: String, cx: &mut gpui::App) {
    let state = cx.global::<AppState>();
    let snapshot = Snapshot::Text { text: text.clone(), html: None };
    if !state.clip.is_paused() && matches!(record(&state.store, snapshot), Ok(true)) {
        state.clip.changed();
    }
    state.clip.send(Command::Write(Snapshot::Text { text, html: None }));
}

impl Render for OcrView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("ocr")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT));
        let result = match &self.result {
            None => return root.child(tr("Recognizing on this computer…", "正在本机识别…")),
            Some(Err(error)) => {
                let mut root = root.child(error.clone());
                if engine().is_none() && installer().is_some() {
                    let label = if self.installing {
                        tr(
                            "Installing… accept the system prompt if one appears",
                            "安装中……如弹出系统授权提示请确认",
                        )
                    } else {
                        tr("Install OCR engine", "安装 OCR 引擎")
                    };
                    root = root.child(
                        button("install-engine", label, true)
                            .on_click(cx.listener(|this, _, _, cx| this.install(cx))),
                    );
                }
                if let Some(error) = &self.install_error {
                    root = root.child(error.clone());
                }
                return root;
            }
            Some(Ok(result)) => result,
        };
        if result.lines.is_empty() {
            return root.child(tr("No text found.", "未识别到文字。"));
        }
        let average = result.lines.iter().map(|l| l.confidence).sum::<f32>() / result.lines.len() as f32;
        let all = result.text();
        let note = if is_chinese() {
            format!("{} · 置信度 {average:.0}% · 单击某行即可复制", result.languages)
        } else {
            format!("{} · {average:.0}% confidence · click a line to copy it", result.languages)
        };
        let mut root = root
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_xs().text_color(rgb(MUTED)).child(note))
                    .child(
                        button("all", tr("Copy all", "全部复制"), true)
                            .on_click(move |_, _, cx| copy(all.clone(), cx)),
                    ),
            );
        let extracted = result.links.iter().chain(&result.emails);
        for (i, value) in extracted.enumerate() {
            let value = value.clone();
            root = root.child(
                button(("found", i), format!("{} {value}", tr("Copy", "复制")), false)
                    .on_click(move |_, _, cx| copy(value.clone(), cx)),
            );
        }
        for (i, line) in result.lines.iter().enumerate() {
            let value = line.text.clone();
            root = root.child(
                button(("line", i), line.text.clone(), false).on_click(move |_, _, cx| copy(value.clone(), cx)),
            );
        }
        root
    }
}
