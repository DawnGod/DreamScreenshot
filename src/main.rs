// Hide the console window in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod annotation;
mod app;
mod capture;
mod clipboard;
mod i18n;
mod imaging;
mod models;
mod ocr;
mod privacy;
mod store;
mod ui;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    app::run();
}
