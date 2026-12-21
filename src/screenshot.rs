use anyhow::{Context,Result};
use image::{DynamicImage,GenericImageView,ImageFormat};
use screenshots::Screen;
use std::path::{Path,PathBuf};
use crate::models::Rect;

/// Capture the primary display only. Cross-display capture is intentionally deferred.
pub fn capture_primary_display(output: impl AsRef<Path>) -> Result<PathBuf> {
    let screens = Screen::all().context("Unable to enumerate displays")?;
    let screen = screens.iter().find(|s| s.display_info.is_primary)
        .or_else(|| screens.first()).context("No display was detected")?;
    let bitmap = screen.capture().context("Primary display capture failed")?;
    if let Some(parent) = output.as_ref().parent() { std::fs::create_dir_all(parent)?; }
    bitmap.save(output.as_ref()).context("Unable to save primary display capture")?;
    Ok(output.as_ref().to_path_buf())
}

pub fn capture_displays(dir:impl AsRef<Path>)->Result<Vec<PathBuf>>{
    std::fs::create_dir_all(dir.as_ref())?;
    let screens=Screen::all().context("Unable to enumerate displays")?;
    let mut paths=Vec::new();
    for(i,screen)in screens.iter().enumerate(){
        let image=screen.capture().context("Screen capture failed")?;
        let path=dir.as_ref().join(format!("display-{}-{i}.png",chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
        image.save(&path)?;paths.push(path);
    }
    Ok(paths)
}
/// Crops a saved image using image-local pixel coordinates.
pub fn crop_region(source:impl AsRef<Path>,rect:Rect,output:impl AsRef<Path>)->Result<PathBuf>{
    anyhow::ensure!(rect.width>0&&rect.height>0,"Crop rectangle must be non-empty");
    let image=image::open(source.as_ref())?;let(w,h)=image.dimensions();
    anyhow::ensure!(rect.x<w&&rect.y<h,"Crop origin is outside the image");
    image.crop_imm(rect.x,rect.y,rect.width.min(w-rect.x),rect.height.min(h-rect.y)).save_with_format(output.as_ref(),ImageFormat::Png)?;
    Ok(output.as_ref().to_path_buf())
}
pub fn load(path:impl AsRef<Path>)->Result<DynamicImage>{Ok(image::open(path)?)}
pub fn export_png(image:&DynamicImage,path:impl AsRef<Path>)->Result<()>{image.save_with_format(path,ImageFormat::Png)?;Ok(())}
