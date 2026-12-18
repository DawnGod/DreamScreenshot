use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use crate::selection::PixelRect;

const TESSERACT_PATH_ENV: &str = "DREAMSCREENSHOT_TESSERACT_EXE";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrWord {
    pub text: String,
    pub confidence: f32,
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub words: Vec<OcrWord>,
}

impl OcrResult {
    /// Moves OCR rectangles from a target image (possibly a crop) back into
    /// source-image coordinates and discards boxes outside the source bounds.
    pub fn translate_and_clip(
        mut self,
        offset_x: u32,
        offset_y: u32,
        image_width: u32,
        image_height: u32,
    ) -> Self {
        self.words = self
            .words
            .into_iter()
            .filter_map(|word| {
                let rect = PixelRect {
                    x: word.left,
                    y: word.top,
                    width: word.width,
                    height: word.height,
                }
                .translated_and_clipped(offset_x, offset_y, image_width, image_height)?;

                Some(OcrWord {
                    left: rect.x,
                    top: rect.y,
                    width: rect.width,
                    height: rect.height,
                    ..word
                })
            })
            .collect();
        self.text = self
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self
    }
}

/// Resolves the Tesseract executable for both installed and portable Windows builds.
///
/// DREAMSCREENSHOT_TESSERACT_EXE takes precedence. Without it, Windows builds
/// probe common app-local locations before falling back to PATH.
pub fn tesseract_executable() -> PathBuf {
    if let Some(path) = std::env::var_os(TESSERACT_PATH_ENV).filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }

    #[cfg(windows)]
    {
        if let Ok(current_exe) = std::env::current_exe() {
            if let Some(directory) = current_exe.parent() {
                let candidates = [
                    directory.join("tesseract.exe"),
                    directory.join("tesseract").join("tesseract.exe"),
                    directory.join("resources").join("tesseract.exe"),
                    directory.join("resources").join("tesseract").join("tesseract.exe"),
                ];
                if let Some(path) = candidates.into_iter().find(|path| path.is_file()) {
                    return path;
                }
            }
        }
        PathBuf::from("tesseract.exe")
    }

    #[cfg(not(windows))]
    {
        PathBuf::from("tesseract")
    }
}

fn tesseract_command() -> Command {
    let executable = tesseract_executable();
    let mut command = Command::new(&executable);

    // Portable deployments can place tessdata beside the executable. Only
    // override TESSDATA_PREFIX when that directory is actually present.
    if let Some(directory) = executable.parent() {
        let tessdata = directory.join("tessdata");
        if tessdata.is_dir() {
            command.env("TESSDATA_PREFIX", tessdata);
        }
    }

    command
}

fn run_tesseract(args: &[OsString]) -> Result<Output> {
    let executable = tesseract_executable();
    tesseract_command()
        .args(args)
        .output()
        .with_context(|| {
            format!(
                "无法启动 Tesseract（{}）。请安装 Tesseract，或设置环境变量 {} 指向 tesseract.exe",
                executable.display(),
                TESSERACT_PATH_ENV
            )
        })
}

/// Returns installed language codes reported by the configured Tesseract binary.
pub fn available_languages() -> Result<Vec<String>> {
    let output = run_tesseract(&[OsString::from("--list-langs")])?;
    if !output.status.success() {
        bail!(
            "Tesseract 查询语言包失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let stdout = String::from_utf8(output.stdout)
        .context("Tesseract returned non-UTF8 language list")?;
    Ok(parse_languages(&stdout))
}

/// Runs local Tesseract and parses TSV word boxes. Requires the requested
/// language data to be installed alongside Tesseract or in its configured tessdata path.
pub fn recognize(image_path: &Path, language: &str) -> Result<OcrResult> {
    let args = [
        image_path.as_os_str().to_owned(),
        OsString::from("stdout"),
        OsString::from("-l"),
        OsString::from(language),
        OsString::from("tsv"),
    ];
    let output = run_tesseract(&args)?;
    if !output.status.success() {
        bail!(
            "Tesseract 识别失败（语言：{language}）：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    parse_tsv(&String::from_utf8(output.stdout).context("Tesseract returned non-UTF8 TSV")?)
}

fn parse_languages(output: &str) -> Vec<String> {
    output
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains(char::is_whitespace))
        .map(str::to_owned)
        .collect()
}

pub fn parse_tsv(tsv: &str) -> Result<OcrResult> {
    let mut words = Vec::new();
    for line in tsv.lines().skip(1) {
        let columns: Vec<&str> = line.splitn(12, '\t').collect();
        if columns.len() < 12 {
            continue;
        }
        let text = columns[11].trim();
        if text.is_empty() {
            continue;
        }
        let confidence: f32 = columns[10].parse().unwrap_or(-1.0);
        if !(0.0..=100.0).contains(&confidence) {
            continue;
        }
        let (Ok(left), Ok(top), Ok(width), Ok(height)) = (
            columns[6].parse::<u32>(),
            columns[7].parse::<u32>(),
            columns[8].parse::<u32>(),
            columns[9].parse::<u32>(),
        ) else {
            continue;
        };
        if width == 0 || height == 0 {
            continue;
        }
        words.push(OcrWord {
            text: text.to_owned(),
            confidence: confidence / 100.0,
            left,
            top,
            width,
            height,
        });
    }
    let text = words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(OcrResult { text, words })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_word_rows_and_joins_text() {
        let tsv = concat!(
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",
            "5\t1\t1\t1\t1\t1\t12\t24\t80\t18\t96.5\tHello\n",
            "5\t1\t1\t1\t1\t2\t100\t24\t52\t18\t88.0\tworld\n"
        );
        let result = parse_tsv(tsv).unwrap();

        assert_eq!(result.text, "Hello world");
        assert_eq!(result.words.len(), 2);
        assert_eq!(result.words[0].left, 12);
        assert_eq!(result.words[0].top, 24);
        assert_eq!(result.words[0].width, 80);
        assert_eq!(result.words[0].height, 18);
        assert!((result.words[0].confidence - 0.965).abs() < 0.001);
    }

    #[test]
    fn ignores_non_word_rows_and_invalid_geometry() {
        let tsv = concat!(
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",
            "4\t1\t1\t1\t1\t0\t0\t0\t200\t20\t-1\t\n",
            "5\t1\t1\t1\t1\t1\t0\t0\t20\t20\t-1\tnoise\n",
            "5\t1\t1\t1\t1\t2\t2\t3\t0\t12\t75.0\tzero-width\n",
            "5\t1\t1\t1\t1\t3\t2\t3\t30\t12\t75.0\tvalid\n"
        );
        let result = parse_tsv(tsv).unwrap();

        assert_eq!(result.text, "valid");
        assert_eq!(result.words.len(), 1);
    }

    #[test]
    fn maps_crop_word_boxes_back_to_source_image_and_clips_edges() {
        let result = OcrResult {
            text: "edge outside".into(),
            words: vec![
                OcrWord {
                    text: "edge".into(),
                    confidence: 0.9,
                    left: 8,
                    top: 5,
                    width: 10,
                    height: 10,
                },
                OcrWord {
                    text: "outside".into(),
                    confidence: 0.8,
                    left: u32::MAX,
                    top: 0,
                    width: 20,
                    height: 10,
                },
            ],
        };

        let result = result.translate_and_clip(90, 80, 100, 100);
        assert_eq!(result.text, "edge");
        assert_eq!(result.words.len(), 1);
        assert_eq!(result.words[0].left, 98);
        assert_eq!(result.words[0].top, 85);
        assert_eq!(result.words[0].width, 2);
        assert_eq!(result.words[0].height, 10);
    }

    #[test]
    fn parses_language_list_and_ignores_header() {
        let languages = parse_languages(
            "List of available languages (3):\neng\nchi_sim\nchi_tra\n",
        );
        assert_eq!(languages, ["eng", "chi_sim", "chi_tra"]);
    }

    #[test]
    fn ignores_empty_language_list_entries() {
        assert!(parse_languages("List of available languages (0):\n\n").is_empty());
    }
}
