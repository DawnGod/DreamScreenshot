use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Annotation coordinates use source-image pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: Uuid,
    pub kind: AnnotationKind,
    pub color: String,
    pub stroke_width: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AnnotationKind {
    Rectangle {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Ellipse {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Arrow {
        from_x: f32,
        from_y: f32,
        to_x: f32,
        to_y: f32,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        font_size: f32,
    },
    Freehand {
        points: Vec<Point>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Annotation {
    pub fn new(kind: AnnotationKind, color: impl Into<String>, stroke_width: f32) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            color: color.into(),
            stroke_width,
        }
    }
}
