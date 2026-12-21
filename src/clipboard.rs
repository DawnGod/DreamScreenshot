use anyhow::{Context,Result};
use arboard::Clipboard;
use image::{ImageBuffer,Rgba};
use std::path::Path;
use crate::{db::HistoryStore,models::ClipboardEntry};

pub struct ClipboardService { clipboard: Clipboard }
impl ClipboardService {
    pub fn new()->Result<Self>{Ok(Self{clipboard:Clipboard::new()?})}
    /// Captures text first, then bitmap image. Unsupported clipboard formats are skipped.
    pub fn capture(&mut self,store:&HistoryStore,image_dir:impl AsRef<Path>)->Result<Option<ClipboardEntry>>{
        if let Ok(text)=self.clipboard.get_text(){
            if !text.trim().is_empty(){let e=ClipboardEntry::text(text);store.insert(&e)?;return Ok(Some(e));}
        }
        if let Ok(data)=self.clipboard.get_image(){
            std::fs::create_dir_all(image_dir.as_ref())?;
            let image:ImageBuffer<Rgba<u8>,Vec<u8>>=ImageBuffer::from_raw(data.width as u32,data.height as u32,data.bytes.into_owned()).context("Unexpected clipboard image buffer size")?;
            let path=image_dir.as_ref().join(format!("clipboard-{}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
            image.save(&path)?;
            let e=ClipboardEntry::image(path.to_string_lossy().into_owned());store.insert(&e)?;return Ok(Some(e));
        }
        Ok(None)
    }
    pub fn write_text(&mut self,text:&str)->Result<()>{self.clipboard.set_text(text.to_owned())?;Ok(())}
}

/// Start an opt-in clipboard polling worker. It stores changed text and bitmap images locally.
pub fn start_monitor(
    database_path: std::path::PathBuf,
    image_dir: std::path::PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::spawn(move || {
        use std::hash::{Hash, Hasher};
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        let Ok(mut clipboard) = Clipboard::new() else { return; };
        let Ok(store) = HistoryStore::open(database_path) else { return; };
        let mut last_fingerprint = String::new();
        while !stop.load(Ordering::Relaxed) {
            let mut try_image = true;
            if let Ok(text) = clipboard.get_text() {
                if text.trim().is_empty() {
                    last_fingerprint.clear();
                } else {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    text.hash(&mut hasher);
                    let fingerprint = format!("text:{:016x}", hasher.finish());
                    if fingerprint != last_fingerprint {
                        let entry = ClipboardEntry::text(text);
                        if store.insert(&entry).is_ok() {
                            let _ = store.prune_unpinned(500);
                            last_fingerprint = fingerprint;
                        }
                    }
                    try_image = false;
                }
            }
            if try_image {
                if let Ok(data) = clipboard.get_image() {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    data.width.hash(&mut hasher);
                    data.height.hash(&mut hasher);
                    data.bytes.hash(&mut hasher);
                    let fingerprint = format!("image:{:016x}", hasher.finish());
                    if fingerprint != last_fingerprint && std::fs::create_dir_all(&image_dir).is_ok() {
                        let path = image_dir.join(format!("clipboard-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
                        if let Some(bitmap) = image::RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned()) {
                            if bitmap.save(&path).is_ok() {
                                let entry = ClipboardEntry::image(path.to_string_lossy().into_owned());
                                if store.insert(&entry).is_ok() {
                                    let _ = store.prune_unpinned(500);
                                    last_fingerprint = fingerprint;
                                }
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    });
}
