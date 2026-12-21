//! Small local raster annotation primitives used by the screenshot editor.
use anyhow::{ensure, Result};
use image::{imageops, DynamicImage, GenericImageView, Rgba, RgbaImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Rectangle,
    Arrow,
    Blur,
}

pub fn apply(image: &mut DynamicImage, tool: Tool, rect: (u32,u32,u32,u32)) -> Result<()> {
    let (x,y,w,h)=rect;
    let (iw,ih)=image.dimensions();
    ensure!(w>=3 && h>=3, "Select a larger region");
    ensure!(x<iw && y<ih, "Selection is outside the image");
    let w=w.min(iw-x); let h=h.min(ih-y);
    match tool {
        Tool::Rectangle => {
            let rgba=image.as_mut_rgba8().ok_or_else(|| anyhow::anyhow!("Unsupported image pixel format"))?;
            draw_rect(rgba,x,y,w,h,Rgba([255,70,70,255]),3);
        }
        Tool::Arrow => {
            let rgba=image.as_mut_rgba8().ok_or_else(|| anyhow::anyhow!("Unsupported image pixel format"))?;
            draw_arrow(rgba,(x,y),(x+w-1,y+h-1),Rgba([255,70,70,255]),3);
        }
        Tool::Blur => {
            let rgba=image.as_mut_rgba8().ok_or_else(|| anyhow::anyhow!("Unsupported image pixel format"))?;
            let crop=imageops::crop_imm(rgba,x,y,w,h).to_image();
            let blurred=imageops::blur(&crop,8.0);
            imageops::replace(rgba,&blurred,x as i64,y as i64);
        }
    }
    Ok(())
}

fn put_thick(image:&mut RgbaImage,x:i32,y:i32,color:Rgba<u8>,width:i32) {
    let r=width/2;
    for dy in -r..=r { for dx in -r..=r {
        let px=x+dx; let py=y+dy;
        if px>=0 && py>=0 && (px as u32)<image.width() && (py as u32)<image.height() {
            image.put_pixel(px as u32,py as u32,color);
        }
    }}
}
fn draw_line(image:&mut RgbaImage,a:(i32,i32),b:(i32,i32),color:Rgba<u8>,width:i32) {
    let (mut x0,mut y0)=(a.0,a.1); let (x1,y1)=(b.0,b.1);
    let dx=(x1-x0).abs(); let sx=if x0<x1{1}else{-1};
    let dy=-(y1-y0).abs(); let sy=if y0<y1{1}else{-1};
    let mut err=dx+dy;
    loop {
        put_thick(image,x0,y0,color,width);
        if x0==x1 && y0==y1 { break; }
        let e2=2*err;
        if e2>=dy { err+=dy; x0+=sx; }
        if e2<=dx { err+=dx; y0+=sy; }
    }
}
fn draw_rect(image:&mut RgbaImage,x:u32,y:u32,w:u32,h:u32,color:Rgba<u8>,stroke:i32) {
    let l=x as i32; let t=y as i32; let r=(x+w-1) as i32; let b=(y+h-1) as i32;
    draw_line(image,(l,t),(r,t),color,stroke);
    draw_line(image,(r,t),(r,b),color,stroke);
    draw_line(image,(r,b),(l,b),color,stroke);
    draw_line(image,(l,b),(l,t),color,stroke);
}
fn draw_arrow(image:&mut RgbaImage,a:(u32,u32),b:(u32,u32),color:Rgba<u8>,stroke:i32) {
    let (x0,y0)=(a.0 as f32,a.1 as f32); let (x1,y1)=(b.0 as f32,b.1 as f32);
    let angle=(y1-y0).atan2(x1-x0); let head=18.0_f32.max(stroke as f32*4.0);
    draw_line(image,(x0 as i32,y0 as i32),(x1 as i32,y1 as i32),color,stroke);
    for offset in [-0.55_f32,0.55_f32] {
        let theta=angle+std::f32::consts::PI+offset;
        let end=(x1+head*theta.cos(),y1+head*theta.sin());
        draw_line(image,(x1 as i32,y1 as i32),(end.0 as i32,end.1 as i32),color,stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangle_annotation_changes_border_pixels() {
        let mut image=DynamicImage::ImageRgba8(RgbaImage::from_pixel(64,64,Rgba([0,0,0,255])));
        apply(&mut image,Tool::Rectangle,(8,8,32,24)).unwrap();
        assert_eq!(image.get_pixel(8,8),Rgba([255,70,70,255]));
        assert_eq!(image.get_pixel(20,20),Rgba([0,0,0,255]));
    }
    #[test]
    fn blur_changes_selected_region() {
        let mut image=RgbaImage::from_fn(32,32,|x,y| if x<16 {Rgba([0,0,0,255])} else {Rgba([255,255,255,255])});
        let before=image.get_pixel(15,16).0;
        let mut dynamic=DynamicImage::ImageRgba8(image);
        apply(&mut dynamic,Tool::Blur,(8,8,16,16)).unwrap();
        assert_ne!(dynamic.get_pixel(15,16).0,before);
    }
}
