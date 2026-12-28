//! Tesseract language models, kept in `model/` beside the executable.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sha1::{Digest, Sha1};

use crate::i18n::tr;

pub const FOLDER: &str = "model";
/// A tagged release, so that the checksums below stay valid.
const SOURCE: &str = "https://github.com/tesseract-ocr/tessdata_fast/raw/4.1.0";

pub struct Model {
    pub code: &'static str,
    pub english: &'static str,
    pub chinese: &'static str,
    pub bytes: u64,
    /// Git blob ID of the file in the pinned release.
    checksum: &'static str,
}

/// In recognition priority order.
pub static MODELS: [Model; 4] = [
    Model {
        code: "chi_sim",
        english: "Chinese (Simplified)",
        chinese: "简体中文",
        bytes: 2_469_156,
        checksum: "388bac276d033d06e5ed5ba7a7ad14ae58f97dab",
    },
    Model {
        code: "chi_tra",
        english: "Chinese (Traditional)",
        chinese: "繁体中文",
        bytes: 2_366_642,
        checksum: "1955cd8b8d076b898616e9c2c1ace65b43105356",
    },
    Model {
        code: "jpn",
        english: "Japanese",
        chinese: "日语",
        bytes: 2_471_260,
        checksum: "c4178f89991bde90b7fdc647e3e1901868423bd0",
    },
    Model {
        code: "eng",
        english: "English",
        chinese: "英语",
        bytes: 4_113_088,
        checksum: "bbef4675053b5b468cdb477053e28b1c698ba08e",
    },
];

pub fn app_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().context("executable has no parent folder")?.to_path_buf())
}

fn file_name(code: &str) -> String {
    format!("{code}.traineddata")
}

pub fn installed(folder: &Path) -> Vec<&'static str> {
    MODELS
        .iter()
        .map(|m| m.code)
        .filter(|code| folder.join(file_name(code)).is_file())
        .collect()
}

/// Keep child processes from flashing a console window on Windows.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Download with the system `curl` (part of Windows 10 and later), then verify.
/// This is the app's only network access, and it happens only on request.
pub fn install(model: &Model, folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder).with_context(|| {
        format!("{}: {}", tr("cannot write to", "无法写入"), folder.display())
    })?;
    let name = file_name(model.code);
    let part = format!("{name}.part");
    let source = std::env::var("DREAMSHOT_MODEL_URL").unwrap_or_else(|_| SOURCE.to_string());
    let mut curl = Command::new("curl");
    // The output name is relative: curl on Windows can mangle non-ASCII paths.
    curl.current_dir(folder)
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "20", "--max-time", "600", "--output", &part])
        .arg(format!("{}/{name}", source.trim_end_matches('/')));
    hide_console(&mut curl);
    let output = curl.output().context(tr("could not run curl", "无法运行 curl"))?;
    let partial = folder.join(&part);
    let result = (|| -> Result<()> {
        if !output.status.success() {
            bail!(
                "{}: {}",
                tr("download failed", "下载失败"),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        if blob_id(&std::fs::read(&partial)?) != model.checksum {
            bail!("{}", tr("the downloaded file failed verification", "下载的文件校验失败"));
        }
        std::fs::rename(&partial, folder.join(&name))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

pub fn uninstall(model: &Model, folder: &Path) -> Result<()> {
    std::fs::remove_file(folder.join(file_name(model.code)))?;
    Ok(())
}

fn blob_id(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", data.len()));
    hasher.update(data);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_git() {
        assert_eq!(blob_id(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
    }

    #[test]
    fn lists_and_removes_models() {
        let folder = std::env::temp_dir().join(format!("dreamshot-models-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("eng.traineddata"), b"x").unwrap();
        std::fs::write(folder.join("jpn.traineddata.part"), b"x").unwrap();
        assert_eq!(installed(&folder), ["eng"]);
        uninstall(&MODELS[3], &folder).unwrap();
        assert!(installed(&folder).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
