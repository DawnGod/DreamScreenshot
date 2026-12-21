use anyhow::{Context,Result};
use std::{path::Path,process::Command};
/// Local Tesseract adapter. Install language data such as eng+jpn+chi_sim.
pub fn recognize(path:impl AsRef<Path>,languages:&str)->Result<String>{
    let out=Command::new("tesseract").arg(path.as_ref()).arg("stdout").arg("-l").arg(languages).output().context("Install Tesseract and add it to PATH")?;
    if !out.status.success(){anyhow::bail!("Tesseract failed: {}",String::from_utf8_lossy(&out.stderr));}
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
