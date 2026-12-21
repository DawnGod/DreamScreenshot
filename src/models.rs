use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClipboardKind { Text, Image, Html, Files, Unknown }
impl ClipboardKind {
    pub fn as_str(&self) -> &'static str {
        match self { Self::Text => "text", Self::Image => "image", Self::Html => "html", Self::Files => "files", Self::Unknown => "unknown" }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String, pub kind: ClipboardKind, pub text: Option<String>,
    pub image_path: Option<String>, pub created_at: DateTime<Utc>, pub pinned: bool,
}
impl ClipboardEntry {
    pub fn text(value: String) -> Self {
        Self { id: Uuid::new_v4().to_string(), kind: ClipboardKind::Text, text: Some(value), image_path: None, created_at: Utc::now(), pinned: false }
    }
    pub fn image(path: String) -> Self {
        Self { id: Uuid::new_v4().to_string(), kind: ClipboardKind::Image, text: None, image_path: Some(path), created_at: Utc::now(), pinned: false }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect { pub x: u32, pub y: u32, pub width: u32, pub height: u32 }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Annotation {
    Rectangle { bounds: Rect, color: String, stroke: f32 },
    Arrow { from: (f32,f32), to: (f32,f32), color: String, stroke: f32 },
    Text { position: (f32,f32), value: String, color: String, size: f32 },
    Blur { bounds: Rect, radius: u32 },
}
