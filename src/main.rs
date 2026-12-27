mod annotation;
mod capture;
mod clipboard;
mod config;
mod geometry;
mod ocr;
mod privacy;
mod store;
mod ui;

use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use anyhow::{Context as _, Result};

fn main() -> Result<()> {
    let dir = dirs::data_local_dir()
        .context("no local data directory")?
        .join("DreamScreenshot");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }

    let config_path = dir.join("config.json");
    let config = config::Config::load(&config_path)
        .with_context(|| format!("invalid {}", config_path.display()))?;
    if !config_path.exists() {
        config.save(&config_path)?;
    }
    let db = dir.join("history.db");
    let store = store::Store::open(&db)?;

    let shared = Arc::new(clipboard::Shared::default());
    shared.paused.store(config.monitoring_paused, SeqCst);
    shared.skip_sensitive.store(config.skip_sensitive, SeqCst);
    let clip = clipboard::start(
        db,
        privacy::Filter::new(&config.exclude_patterns),
        config.max_history,
        shared,
    );
    let font = annotation::load_font(config.font_path.as_deref()).map(Arc::new);

    let state = ui::AppState {
        config,
        config_path,
        store,
        clip,
        font,
        overlays: Vec::new(),
        capturing: false,
        notice: String::new(),
    };
    gpui_platform::application().run(move |cx| ui::run(cx, state));
    Ok(())
}
