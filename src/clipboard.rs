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
