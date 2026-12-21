use gpui::{div,prelude::*,rgb,Context,Render,Window};
use std::path::PathBuf;

#[derive(Default)]
pub struct DreamScreenshot { status:String,last_capture:Option<PathBuf>,ocr_text:String }
impl DreamScreenshot {
    fn data_dir()->PathBuf{
        directories::ProjectDirs::from("com","DawnGod","DreamScreenshot").map(|d|d.data_dir().to_path_buf()).unwrap_or_else(||std::env::current_dir().unwrap_or_default().join(".dream-screenshot"))
    }
}
impl Render for DreamScreenshot {
 fn render(&mut self,_window:&mut Window,cx:&mut Context<Self>)->impl IntoElement{
    let path_label=self.last_capture.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||"No screenshot captured yet".into());
    div().size_full().bg(rgb(0x17191f)).text_color(rgb(0xe8eaf0)).p_6().flex().flex_col().gap_4()
      .child(div().text_2xl().font_semibold().child("DreamScreenshot"))
      .child(div().text_color(rgb(0x9ba3b4)).child("Windows 10 / 11 · Capture · OCR · Clipboard"))
      .child(div().flex().gap_3()
        .child(div().id("capture-displays").px_4().py_3().rounded_md().bg(rgb(0x315c9b)).cursor_pointer().child("Capture all displays")
          .on_click(cx.listener(|this,_,_,cx|{
            match crate::screenshot::capture_displays(Self::data_dir().join("captures")){
              Ok(paths)=>{this.last_capture=paths.first().cloned();this.status=format!("Captured {} display(s).",paths.len());this.ocr_text.clear();}
              Err(e)=>this.status=format!("Capture failed: {e:#}"),
            }cx.notify();
          })))
        .child(div().id("run-ocr").px_4().py_3().rounded_md().bg(rgb(0x303746)).cursor_pointer().child("OCR latest screenshot")
          .on_click(cx.listener(|this,_,_,cx|{
            this.status=match this.last_capture.clone(){
              Some(path)=>match crate::ocr::recognize(path,"eng+jpn+chi_sim"){Ok(text)=>{this.ocr_text=text;format!("OCR complete ({} chars).",this.ocr_text.chars().count())},Err(e)=>format!("OCR failed: {e:#}")},
              None=>"Capture a display before running OCR.".into(),
            };cx.notify();
          })))
        .child(div().id("save-clipboard").px_4().py_3().rounded_md().bg(rgb(0x303746)).cursor_pointer().child("Save clipboard item")
          .on_click(cx.listener(|this,_,_,cx|{
            let result=(||->anyhow::Result<Option<String>>{
              let dir=Self::data_dir();std::fs::create_dir_all(&dir)?;
              let store=crate::db::HistoryStore::open(dir.join("history.sqlite3"))?;
              let mut clip=crate::clipboard::ClipboardService::new()?;
              Ok(clip.capture(&store,dir.join("clipboard-images"))?.map(|e|format!("{:?}",e.kind)))
            })();
            this.status=match result{Ok(Some(k))=>format!("Saved clipboard item: {k}."),Ok(None)=>"Clipboard has no supported text/image.".into(),Err(e)=>format!("Clipboard error: {e:#}")};cx.notify();
          }))))
      .child(div().p_4().rounded_lg().bg(rgb(0x222630)).flex().flex_col().gap_2().child("Latest screenshot").child(div().text_sm().text_color(rgb(0x9ba3b4)).child(path_label)))
      .child(div().p_4().rounded_lg().bg(rgb(0x222630)).flex().flex_col().gap_2().child("OCR result").child(div().text_sm().text_color(rgb(0xc6cad4)).child(if self.ocr_text.is_empty(){"Run OCR to extract text from the latest screenshot.".to_string()}else{self.ocr_text.clone()})))
      .child(div().text_sm().text_color(rgb(0x9ba3b4)).child(self.status.clone()))
      .child(div().mt_auto().text_xs().text_color(rgb(0x778092)).child("Local processing · SQLite · No cloud upload"))
 }
}
