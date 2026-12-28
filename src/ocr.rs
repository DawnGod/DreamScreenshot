//! Local OCR through the Tesseract executable. The image is piped over stdin:
//! nothing is uploaded and no temporary file is written.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, GrayImage, Luma, RgbaImage, imageops};
use regex::Regex;

use crate::i18n::tr;
use crate::models;

/// White space added around the image before recognition, in pixels.
const MARGIN: u32 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
}

#[derive(Clone, Debug, Default)]
pub struct OcrResult {
    pub lines: Vec<OcrLine>,
    pub links: Vec<String>,
    pub emails: Vec<String>,
    pub languages: String,
}

impl OcrResult {
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// The Tesseract program: an override, a copy shipped beside the app, a usual
/// install location, then `PATH`.
pub fn engine() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DREAMSHOT_TESSERACT") {
        return Some(path.into());
    }
    let name = if cfg!(windows) { "tesseract.exe" } else { "tesseract" };
    let bundled = models::app_dir().ok().map(|d| d.join("tesseract").join(name));
    let per_user = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join(r"Programs\Tesseract-OCR\tesseract.exe"));
    let known = [
        r"C:\Program Files\Tesseract-OCR\tesseract.exe",
        "/opt/homebrew/bin/tesseract",
        "/usr/local/bin/tesseract",
    ]
    .map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    bundled
        .into_iter()
        .chain(per_user)
        .chain(known)
        .chain(std::env::split_paths(&path).map(|d| d.join(name)))
        .find(|p| p.is_file())
}

fn languages(folder: &Path) -> Result<String> {
    if let Ok(lang) = std::env::var("DREAMSHOT_OCR_LANG") {
        return Ok(lang);
    }
    let found = models::installed(folder);
    if found.is_empty() {
        bail!(
            "{}",
            tr(
                "No OCR language model is installed. Open Settings and install one.",
                "尚未安装 OCR 语言模型。请在“设置”中安装。",
            )
        );
    }
    Ok(found.join("+"))
}

/// Grayscale, dark-theme inversion, upscaling and a margin: Tesseract misreads
/// small UI text and text that sits close to the edge of a crop.
fn preprocess(img: &RgbaImage) -> DynamicImage {
    let mut gray = DynamicImage::ImageRgba8(img.clone()).to_luma8();
    let total: u64 = gray.pixels().map(|p| p.0[0] as u64).sum();
    if total / (gray.width() as u64 * gray.height() as u64).max(1) < 100 {
        imageops::invert(&mut gray);
    }
    let scale = match gray.width().max(gray.height()) {
        0..1400 => 3,
        1400..2600 => 2,
        _ => 1,
    };
    if scale > 1 {
        let (w, h) = (gray.width() * scale, gray.height() * scale);
        gray = imageops::resize(&gray, w, h, imageops::FilterType::Lanczos3);
    }
    // Pad with the typical color along the top and bottom edges: the background.
    let (w, h) = gray.dimensions();
    let mut edge: Vec<u8> = (0..w)
        .flat_map(|x| [gray.get_pixel(x, 0).0[0], gray.get_pixel(x, h - 1).0[0]])
        .collect();
    edge.sort_unstable();
    let background = edge.get(edge.len() / 2).copied().unwrap_or(255);
    let mut padded = GrayImage::from_pixel(w + 2 * MARGIN, h + 2 * MARGIN, Luma([background]));
    imageops::replace(&mut padded, &gray, MARGIN.into(), MARGIN.into());
    DynamicImage::ImageLuma8(padded)
}

pub fn recognize(img: &RgbaImage) -> Result<OcrResult> {
    let app_dir = models::app_dir()?;
    let languages = languages(&app_dir.join(models::FOLDER))?;
    let program = engine().context(tr(
        "Tesseract engine not found. Install it or set DREAMSHOT_TESSERACT",
        "未找到 Tesseract 引擎。请安装，或设置 DREAMSHOT_TESSERACT",
    ))?;
    let mut png = std::io::Cursor::new(Vec::new());
    preprocess(img).write_to(&mut png, image::ImageFormat::Png)?;
    let mut command = Command::new(program);
    models::hide_console(&mut command);
    let mut child = command
        // A relative model folder avoids Tesseract's trouble with non-ASCII paths.
        .current_dir(&app_dir)
        .args(["stdin", "stdout", "--tessdata-dir", models::FOLDER, "-l", &languages])
        // Not the `tsv` config file: that is only found in Tesseract's own data folder.
        .args(["--psm", "3", "--dpi", "300", "-c", "tessedit_create_tsv=1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context(tr("failed to start Tesseract", "无法启动 Tesseract"))?;
    child
        .stdin
        .take()
        .context("no stdin")?
        .write_all(png.get_ref())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "{}: {}",
            tr("Tesseract failed", "Tesseract 运行失败"),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut result = process(parse_tsv(&String::from_utf8_lossy(&output.stdout)));
    result.languages = languages;
    Ok(result)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// Tesseract splits CJK text into "words"; do not put spaces between them.
fn push_word(line: &mut String, word: &str) {
    let previous = line.chars().last();
    let next = word.chars().next();
    if previous.is_some_and(|p| !(is_cjk(p) || next.is_some_and(is_cjk))) {
        line.push(' ');
    }
    line.push_str(word);
}

fn parse_tsv(tsv: &str) -> Vec<OcrLine> {
    let mut lines: Vec<(String, OcrLine, u32)> = Vec::new();
    for row in tsv.lines() {
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 || cols[0] != "5" {
            continue;
        }
        let confidence: f32 = cols[10].parse().unwrap_or(-1.0);
        let word = cols[11].trim();
        if confidence < 10.0 || word.is_empty() {
            continue;
        }
        let key = cols[1..5].join(":");
        match lines.last_mut() {
            Some((last_key, line, count)) if *last_key == key => {
                push_word(&mut line.text, word);
                line.confidence += confidence;
                *count += 1;
            }
            _ => lines.push((key, OcrLine { text: word.to_string(), confidence }, 1)),
        }
    }
    lines
        .into_iter()
        .map(|(_, mut line, count)| {
            line.confidence /= count as f32;
            line
        })
        .collect()
}

fn process(lines: Vec<OcrLine>) -> OcrResult {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"https?://[A-Za-z0-9._~:/?#@!$&'()*+,;=%-]+"#).unwrap());
    static EMAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Za-z0-9._+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+").unwrap());
    let mut result = OcrResult { lines, ..Default::default() };
    let text = result.text();
    let collect = |re: &Regex| {
        let mut found: Vec<String> = re.find_iter(&text).map(|m| m.as_str().to_string()).collect();
        found.dedup();
        found
    };
    result.links = collect(&LINK);
    result.emails = collect(&EMAIL);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_and_upscales_small_crops() {
        let img = RgbaImage::from_pixel(40, 10, image::Rgba([255, 255, 255, 255]));
        let out = preprocess(&img).to_luma8();
        assert_eq!(out.dimensions(), (120 + 2 * MARGIN, 30 + 2 * MARGIN));
        assert_eq!(out.get_pixel(0, 0).0, [255]);
    }

    #[test]
    fn parses_and_processes_tsv() {
        let row = |line: u32, word: u32, text: &str| format!("5\t1\t1\t1\t{line}\t{word}\t0\t0\t9\t9\t90\t{text}\n");
        let tsv = [
            row(1, 1, "Hello"),
            row(1, 2, "https://example.com"),
            row(2, 1, "截"),
            row(2, 2, "图"),
            row(3, 1, "a@b.co"),
        ]
        .concat();
        let result = process(parse_tsv(&tsv));
        assert_eq!(result.text(), "Hello https://example.com\n截图\na@b.co");
        assert_eq!(result.links, ["https://example.com"]);
        assert_eq!(result.emails, ["a@b.co"]);
    }
}
