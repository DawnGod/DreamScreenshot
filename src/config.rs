use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub capture_hotkey: String,
    pub pin_hotkey: String,
    pub ocr_languages: Vec<String>,
    pub tesseract_path: String,
    pub max_history: usize,
    pub monitoring_paused: bool,
    pub skip_sensitive: bool,
    pub exclude_patterns: Vec<String>,
    pub save_dir: Option<PathBuf>,
    pub font_path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            capture_hotkey: "F1".into(),
            pin_hotkey: "F3".into(),
            ocr_languages: vec!["eng".into(), "chi_sim".into(), "jpn".into()],
            tesseract_path: "tesseract".into(),
            max_history: 500,
            monitoring_paused: false,
            skip_sensitive: true,
            exclude_patterns: Vec::new(),
            save_dir: None,
            font_path: None,
        }
    }
}

impl Config {
    /// A missing file gives defaults. An unreadable or invalid file is an
    /// error, so that privacy settings are never silently reset.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(json) => Ok(serde_json::from_str(&json)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}
