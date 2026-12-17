use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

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

/// Runs local Tesseract and parses TSV word boxes. Requires Tesseract and
/// the requested language data to be installed on the host.
pub fn recognize(image_path: &Path, language: &str) -> Result<OcrResult> {
    let output = Command::new("tesseract")
        .arg(image_path)
        .arg("stdout")
        .arg("-l")
        .arg(language)
        .arg("tsv")
        .output()
        .context("starting Tesseract; check that it is installed and on PATH")?;
    if !output.status.success() {
        bail!(
            "Tesseract failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    parse_tsv(&String::from_utf8(output.stdout).context("Tesseract returned non-UTF8 TSV")?)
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
        if confidence < 0.0 {
            continue;
        }
        words.push(OcrWord {
            text: text.to_owned(),
            confidence: confidence / 100.0,
            left: columns[6].parse().unwrap_or(0),
            top: columns[7].parse().unwrap_or(0),
            width: columns[8].parse().unwrap_or(0),
            height: columns[9].parse().unwrap_or(0),
        });
    }
    let text = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(OcrResult { text, words })
}
