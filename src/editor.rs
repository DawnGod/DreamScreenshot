use crate::{annotation::{self, Tool}, selection::Selection};
use eframe::egui;
use std::{path::PathBuf, sync::{Arc, Mutex}};
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum EditorAction{Copy,Save,Pin,Close}
pub struct EditorSession{pub path:PathBuf,texture:egui::TextureHandle,size:[f32;2],tool:Tool,color:[u8;4],stroke:i32,text:String,selection:Option<Selection>,brush_points:Vec<(u32,u32)>,effect_preview:Option<egui::TextureHandle>,undo:Vec<PathBuf>,redo:Vec<PathBuf>,pub finished:bool,pub action:Option<EditorAction>}
impl EditorSession{
 pub fn new(ctx:&egui::Context,path:PathBuf)->anyhow::Result<Self>{let im=image::open(&path)?.to_rgba8();let size=[im.width() as usize,im.height() as usize];let texture=ctx.load_texture("capture-editor",egui::ColorImage::from_rgba_unmultiplied(size,im.as_raw()),egui::TextureOptions::LINEAR);Ok(Self{path,texture,size:[size[0] as f32,size[1] as f32],tool:Tool::Arrow,color:[255,70,70,255],stroke:3,text:String::new(),selection:None,brush_points:vec![],effect_preview:None,undo:vec![],redo:vec![],finished:false,action:None})}
 fn reload(&mut self,ctx:&egui::Context,path:PathBuf)->anyhow::Result<()>{let im=image::open(&path)?.to_rgba8();let size=[im.width() as usize,im.height() as usize];self.texture=ctx.load_texture("capture-editor",egui::ColorImage::from_rgba_unmultiplied(size,im.as_raw()),egui::TextureOptions::LINEAR);self.size=[size[0] as f32,size[1] as f32];self.path=path;self.effect_preview=None;Ok(())}
}
fn refresh_effect_preview(ctx:&egui::Context,s:&mut EditorSession,draw:egui::Vec2)->anyhow::Result<()>{
 if !matches!(s.tool,Tool::Blur|Tool::Mosaic){s.effect_preview=None;return Ok(());}
 let Some(selection)=s.selection else {s.effect_preview=None;return Ok(());};
 let bounds=selection.to_image_rect(draw.x,draw.y,s.size[0] as u32,s.size[1] as u32).ok_or_else(||anyhow::anyhow!("选择区域太小"))?;
 let source=image::open(&s.path)?.to_rgba8();
 let crop=image::imageops::crop_imm(&source,bounds.x,bounds.y,bounds.width,bounds.height).to_image();
 let mut region=image::DynamicImage::ImageRgba8(crop);
 annotation::apply(&mut region,s.tool,(0,0,bounds.width,bounds.height),annotation::Style{color:s.color,stroke_width:s.stroke,..Default::default()})?;
 let rgba=region.to_rgba8();let size=[rgba.width() as usize,rgba.height() as usize];
 s.effect_preview=Some(ctx.load_texture("capture-effect-preview",egui::ColorImage::from_rgba_unmultiplied(size,rgba.as_raw()),egui::TextureOptions::LINEAR));
 Ok(())
}
pub fn show(ctx:&egui::Context,shared:Arc<Mutex<EditorSession>>){
 let(w,h)={let s=shared.lock().unwrap();(s.size[0].min(1500.0).max(420.0),s.size[1].min(950.0).max(240.0))};
 let id=egui::ViewportId::from_hash_of("dream-screenshot-editor");
 let builder=egui::ViewportBuilder::default().with_title("DreamScreenshot").with_inner_size([w,h+60.0]).with_min_inner_size([420.0,260.0]).with_decorations(false).with_resizable(true);
 ctx.show_viewport_deferred(id,builder,move|vc,_|{
  vc.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));let mut s=shared.lock().unwrap();
  if vc.input(|i|i.key_pressed(egui::Key::Escape)||i.viewport().close_requested()){s.finished=true;s.action=Some(EditorAction::Close);vc.send_viewport_cmd(egui::ViewportCommand::Close);return;}
  egui::TopBottomPanel::top("capture_toolbar").exact_height(56.0).show(vc,|ui|{ui.horizontal_centered(|ui|{
   for(t,n)in[(Tool::Arrow,"箭头"),(Tool::Brush,"画笔"),(Tool::Rectangle,"矩形"),(Tool::Ellipse,"椭圆"),(Tool::Line,"直线"),(Tool::Text,"文字"),(Tool::Mosaic,"马赛克"),(Tool::Blur,"模糊")]{ui.selectable_value(&mut s.tool,t,n);}
   ui.separator();let mut c=egui::Color32::from_rgba_unmultiplied(s.color[0],s.color[1],s.color[2],s.color[3]);if ui.color_edit_button_srgba(&mut c).changed(){s.color=[c.r(),c.g(),c.b(),c.a()];}
   ui.add(egui::Slider::new(&mut s.stroke,1..=16).text("粗细").show_value(false));if s.tool==Tool::Text{ui.add(egui::TextEdit::singleline(&mut s.text).hint_text("输入文字").desired_width(130.0));}
   if ui.add_enabled(!s.undo.is_empty(),egui::Button::new("撤销")).clicked(){if let Some(p)=s.undo.pop(){let current=s.path.clone();s.redo.push(current);let _=s.reload(vc,p);}}
   if ui.add_enabled(!s.redo.is_empty(),egui::Button::new("重做")).clicked(){if let Some(p)=s.redo.pop(){let current=s.path.clone();s.undo.push(current);let _=s.reload(vc,p);}}
   if ui.button("复制").clicked(){let r=(||->anyhow::Result<()>{let im=image::open(&s.path)?.to_rgba8();let(w,h)=im.dimensions();arboard::Clipboard::new()?.set_image(arboard::ImageData{width:w as usize,height:h as usize,bytes:std::borrow::Cow::Owned(im.into_raw())})?;Ok(())})();if r.is_ok(){s.finished=true;s.action=Some(EditorAction::Copy);}}
   if ui.button("保存").clicked(){if let Some(p)=rfd::FileDialog::new().set_title("保存截图").set_file_name("screenshot.png").add_filter("PNG",&["png"]).save_file(){if image::open(&s.path).and_then(|im|im.save(&p)).is_ok(){s.finished=true;s.action=Some(EditorAction::Save);}}}
   if ui.button("贴图").clicked(){s.finished=true;s.action=Some(EditorAction::Pin);}if ui.button("完成").clicked(){s.finished=true;s.action=Some(EditorAction::Close);}
  });});
  egui::CentralPanel::default().frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(20,22,28))).show(vc,|ui|{
   let avail=ui.available_size().max(egui::vec2(100.0,100.0));let source=egui::vec2(s.size[0],s.size[1]);let scale=(avail.x/source.x).min(avail.y/source.y).min(1.0).max(0.02);let draw=source*scale;let tex=s.texture.clone();
   let(rect,response)=ui.allocate_exact_size(draw,egui::Sense::click_and_drag());ui.painter().image(tex.id(),rect,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),egui::Color32::WHITE);
   if response.drag_started(){if let Some(p)=response.interact_pointer_pos(){let p=p-rect.min;s.selection=Some(Selection::new(p.x,p.y));s.brush_points.clear();s.effect_preview=None;if s.tool==Tool::Brush{s.brush_points.push(((p.x/scale).clamp(0.0,source.x-1.0) as u32,(p.y/scale).clamp(0.0,source.y-1.0) as u32));}}}
   if response.dragged(){if let(Some(p),Some(sel))=(response.interact_pointer_pos(),s.selection.as_mut()){let p=p-rect.min;sel.update(p.x,p.y);if s.tool==Tool::Brush{let point=((p.x/scale).clamp(0.0,source.x-1.0) as u32,(p.y/scale).clamp(0.0,source.y-1.0) as u32);if s.brush_points.last().copied()!=Some(point){s.brush_points.push(point);}}}if matches!(s.tool,Tool::Blur|Tool::Mosaic){let _=refresh_effect_preview(vc,&mut s,draw);}}
   if let Some(sel)=s.selection{let r=egui::Rect::from_min_size(rect.min+egui::vec2(sel.left(),sel.top()),egui::vec2(sel.width(),sel.height()));let c=egui::Color32::from_rgba_unmultiplied(s.color[0],s.color[1],s.color[2],s.color[3]);let st=egui::Stroke::new(s.stroke as f32,c);match s.tool{
    Tool::Brush=>{let points=s.brush_points.iter().map(|(x,y)|rect.min+egui::vec2(*x as f32*scale,*y as f32*scale)).collect::<Vec<_>>();for pair in points.windows(2){ui.painter().line_segment([pair[0],pair[1]],egui::Stroke::new(s.stroke as f32,c));}},
    Tool::Ellipse=>{let center=r.center();let pts=(0..=64).map(|i|{let a=std::f32::consts::TAU*i as f32/64.0;center+egui::vec2(r.width()*0.5*a.cos(),r.height()*0.5*a.sin())}).collect();ui.painter().add(egui::Shape::closed_line(pts,st));},
    Tool::Line|Tool::Arrow=>{let a=r.left_top();let b=r.right_bottom();ui.painter().line_segment([a,b],st);if s.tool==Tool::Arrow{let d=(b-a).normalized();let n=egui::vec2(-d.y,d.x);let h=18.0_f32.max(s.stroke as f32*4.0);ui.painter().line_segment([b,b-d*h+n*h*0.45],st);ui.painter().line_segment([b,b-d*h-n*h*0.45],st);}},
    Tool::Text=>{ui.painter().rect_stroke(r,0.0,st,egui::StrokeKind::Inside);ui.painter().text(r.left_top(),egui::Align2::LEFT_TOP,if s.text.is_empty(){"输入文字"}else{&s.text},egui::FontId::proportional(18.0),c);},
    Tool::Blur|Tool::Mosaic=>{if let Some(preview)=s.effect_preview.as_ref(){ui.painter().image(preview.id(),r,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),egui::Color32::WHITE);}ui.painter().rect_stroke(r,0.0,st,egui::StrokeKind::Inside);},
    Tool::Rectangle=>{ui.painter().rect_stroke(r,0.0,st,egui::StrokeKind::Inside);}}}
   if response.drag_stopped(){if let(Some(p),Some(mut sel))=(response.interact_pointer_pos(),s.selection.take()){let p=p-rect.min;sel.update(p.x,p.y);if let Some(b)=sel.to_image_rect(draw.x,draw.y,s.size[0] as u32,s.size[1] as u32){let result=(||->anyhow::Result<PathBuf>{let mut im=image::open(&s.path)?;let bounds=(b.x,b.y,b.width,b.height);if s.tool==Tool::Text{annotation::apply_text(&mut im,bounds,&s.text,s.color,28.0)?;}else if s.tool==Tool::Brush{annotation::apply_brush(&mut im,&s.brush_points,annotation::Style{color:s.color,stroke_width:s.stroke,..Default::default()})?;}else{annotation::apply(&mut im,s.tool,bounds,annotation::Style{color:s.color,stroke_width:s.stroke,..Default::default()})?;}let out=s.path.with_file_name(format!("edit-{}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));im.save(&out)?;Ok(out)})();if let Ok(path)=result{let current=s.path.clone();s.undo.push(current);s.redo.clear();let _=s.reload(vc,path);}}}}
  });if s.finished{vc.send_viewport_cmd(egui::ViewportCommand::Close);}
 });
}
