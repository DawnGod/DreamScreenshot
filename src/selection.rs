use crate::models::Rect;

/// Drag-selection geometry in the screenshot preview's local coordinate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub start_x: f32,
    pub start_y: f32,
    pub end_x: f32,
    pub end_y: f32,
}

impl Selection {
    pub fn new(x: f32, y: f32) -> Self {
        Self { start_x: x, start_y: y, end_x: x, end_y: y }
    }

    pub fn update(&mut self, x: f32, y: f32) {
        self.end_x = x;
        self.end_y = y;
    }

    pub fn left(&self) -> f32 { self.start_x.min(self.end_x) }
    pub fn top(&self) -> f32 { self.start_y.min(self.end_y) }
    pub fn width(&self) -> f32 { (self.end_x - self.start_x).abs() }
    pub fn height(&self) -> f32 { (self.end_y - self.start_y).abs() }

    /// Convert preview-space coordinates to source image pixels.
    /// The preview must use a fill fit for this mapping.
    pub fn to_image_rect(&self, preview_width: f32, preview_height: f32,
                         image_width: u32, image_height: u32) -> Option<Rect> {
        if preview_width <= 0.0 || preview_height <= 0.0 ||
           self.width() < 3.0 || self.height() < 3.0 {
            return None;
        }
        let sx = image_width as f32 / preview_width;
        let sy = image_height as f32 / preview_height;
        let x = (self.left().max(0.0) * sx).floor() as u32;
        let y = (self.top().max(0.0) * sy).floor() as u32;
        let right = ((self.left() + self.width()).min(preview_width) * sx).ceil() as u32;
        let bottom = ((self.top() + self.height()).min(preview_height) * sy).ceil() as u32;
        (right > x && bottom > y).then_some(Rect {
            x, y, width: right - x, height: bottom - y,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_reverse_drag_and_scales_to_pixels() {
        let mut selection = Selection::new(80.0, 60.0);
        selection.update(20.0, 10.0);
        let rect = selection.to_image_rect(100.0, 100.0, 1000, 500).unwrap();
        assert_eq!(rect, Rect { x: 200, y: 50, width: 600, height: 250 });
    }

    #[test]
    fn ignores_tiny_selection() {
        let mut selection = Selection::new(1.0, 1.0);
        selection.update(2.0, 2.0);
        assert!(selection.to_image_rect(100.0, 100.0, 1000, 1000).is_none());
    }
}
