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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_word_rows_and_joins_text() {
        let tsv = concat!(
            "level\\tpage_num\\tblock_num\\tpar_num\\tline_num\\tword_num\\tleft\\ttop\\twidth\\theight\\tconf\\ttext\\n",
            "5\\t1\\t1\\t1\\t1\\t1\\t12\\t24\\t80\\t18\\t96.5\\tHello\\n",
            "5\\t1\\t1\\t1\\t1\\t2\\t100\\t24\\t52\\t18\\t88.0\\tworld\\n"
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
    fn ignores_non_word_rows_and_low_confidence_rows() {
        let tsv = concat!(
            "level\\tpage_num\\tblock_num\\tpar_num\\tline_num\\tword_num\\tleft\\ttop\\twidth\\theight\\tconf\\ttext\\n",
            "4\\t1\\t1\\t1\\t1\\t0\\t0\\t0\\t200\\t20\\t-1\\t\\n",
            "5\\t1\\t1\\t1\\t1\\t1\\t0\\t0\\t20\\t20\\t-1\\tnoise\\n",
            "5\\t1\\t1\\t1\\t1\\t2\\t2\\t3\\t30\\t12\\t75.0\\tvalid\\n"
        );
        let result = parse_tsv(tsv).unwrap();

        assert_eq!(result.text, "valid");
        assert_eq!(result.words.len(), 1);
    }
}
