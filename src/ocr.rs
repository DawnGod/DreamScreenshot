//! Local OCR through the Tesseract executable. Images are piped to a child
//! process on this machine; nothing is written to disk or sent over a network.

use std::io::{Cursor, Write};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context as _, Result};
use image::{imageops, DynamicImage, ImageFormat, RgbaImage};
use regex::Regex;

#[derive(Debug, Default, Clone)]
pub struct OcrResult {
    pub text: String,
    /// Mean word confidence, 0 to 100.
    pub confidence: f32,
    pub links: Vec<String>,
    pub missing_languages: Vec<String>,
}

fn command(program: &str) -> Command {
    let cmd = Command::new(program);
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = cmd;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        cmd
    };
    cmd
}

/// Grayscale, upscale small captures and make dark themes black-on-white.
fn preprocess(img: &RgbaImage) -> image::GrayImage {
    let mut gray = DynamicImage::ImageRgba8(img.clone()).to_luma8();
    let total: u64 = gray.pixels().map(|p| p.0[0] as u64).sum();
    if total / (gray.len().max(1) as u64) < 110 {
        imageops::invert(&mut gray);
    }
    if gray.height() < 1200 && gray.width() < 2400 {
        let (w, h) = (gray.width() * 2, gray.height() * 2);
        gray = imageops::resize(&gray, w, h, imageops::FilterType::CatmullRom);
    }
    gray
}

pub fn recognize(img: &RgbaImage, program: &str, wanted: &[String]) -> Result<OcrResult> {
    let listed = command(program)
        .arg("--list-langs")
        .output()
        .with_context(|| format!("could not run `{program}`; is Tesseract installed?"))?;
    let listing = format!(
        "{}\n{}",
        String::from_utf8_lossy(&listed.stdout),
        String::from_utf8_lossy(&listed.stderr)
    );
    let installed: Vec<&str> = listing.lines().map(str::trim).collect();
    let (found, missing): (Vec<&String>, Vec<&String>) =
        wanted.iter().partition(|l| installed.contains(&l.as_str()));
    if found.is_empty() {
        bail!("none of the OCR languages {wanted:?} are installed");
    }
    let langs = found.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("+");

    let mut png = Vec::new();
    preprocess(img).write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
    let mut child = command(program)
        .args(["stdin", "stdout", "-l", &langs, "--psm", "3", "tsv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("no stdin"))?
        .write_all(&png)?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("tesseract failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let mut result = parse_tsv(&String::from_utf8_lossy(&out.stdout));
    result.missing_languages = missing.into_iter().cloned().collect();
    Ok(result)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// Rebuilds lines from word rows. Tesseract reports CJK characters as separate
/// words, so no space is inserted between two CJK characters.
pub fn parse_tsv(tsv: &str) -> OcrResult {
    let mut text = String::new();
    let mut last: Option<[&str; 4]> = None;
    let (mut total, mut count) = (0.0f32, 0u32);
    for row in tsv.lines().skip(1) {
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 || cols[0] != "5" {
            continue;
        }
        let conf: f32 = cols[10].parse().unwrap_or(-1.0);
        let word = cols[11].trim();
        if conf < 0.0 || word.is_empty() {
            continue;
        }
        let key = [cols[1], cols[2], cols[3], cols[4]];
        match last {
            None => {}
            Some(prev) if prev == key => {
                let joined_cjk = text.chars().last().is_some_and(is_cjk)
                    && word.chars().next().is_some_and(is_cjk);
                if !joined_cjk {
                    text.push(' ');
                }
            }
            Some(prev) if prev[..3] == key[..3] => text.push('\n'),
            Some(_) => text.push_str("\n\n"),
        }
        text.push_str(word);
        last = Some(key);
        total += conf;
        count += 1;
    }
    let links = Regex::new(r"https?://[A-Za-z0-9\-._~:/?#@!$&'*+,;=%()]+|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
        .map(|re| re.find_iter(&text).map(|m| m.as_str().to_string()).collect())
        .unwrap_or_default();
    OcrResult {
        confidence: if count == 0 { 0.0 } else { total / count as f32 },
        links,
        text,
        missing_languages: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_cjk_without_spaces_and_extracts_links() {
        let row = |line: u32, word: &str| format!("5\t1\t1\t1\t{line}\t1\t0\t0\t1\t1\t90\t{word}");
        let tsv = [
            "header".to_string(),
            row(1, "\u{4f60}"),
            row(1, "\u{597d}"),
            row(2, "see"),
            row(2, "https://example.com/a"),
        ]
        .join("\n");
        let r = parse_tsv(&tsv);
        assert_eq!(r.text, "\u{4f60}\u{597d}\nsee https://example.com/a");
        assert_eq!(r.links, vec!["https://example.com/a"]);
        assert_eq!(r.confidence, 90.0);
    }
}
