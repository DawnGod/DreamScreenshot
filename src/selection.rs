//! Image-space selection geometry.
//!
//! All persisted selection coordinates are expressed in source-image pixels,
//! never in GPUI layout units. Convert pointer coordinates through
//! `ImageViewport` before constructing a `SelectionRect`.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    /// Clips a pixel rectangle to image bounds without overflowing u32 edges.
    pub fn clipped_to(self, image_width: u32, image_height: u32) -> Option<Self> {
        self.translated_and_clipped(0, 0, image_width, image_height)
    }

    /// Translates a rectangle (for example, from a cropped OCR image) into
    /// source-image coordinates and clips it to the source image bounds.
    pub fn translated_and_clipped(
        self,
        offset_x: u32,
        offset_y: u32,
        image_width: u32,
        image_height: u32,
    ) -> Option<Self> {
        if self.width == 0 || self.height == 0 || image_width == 0 || image_height == 0 {
            return None;
        }

        let left = u64::from(self.x) + u64::from(offset_x);
        let top = u64::from(self.y) + u64::from(offset_y);
        let right = left + u64::from(self.width);
        let bottom = top + u64::from(self.height);

        let left = left.min(u64::from(image_width));
        let top = top.min(u64::from(image_height));
        let right = right.min(u64::from(image_width));
        let bottom = bottom.min(u64::from(image_height));
        if right <= left || bottom <= top {
            return None;
        }

        Some(Self {
            x: left as u32,
            y: top as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionRect {
    pub rect: Rect,
}

impl SelectionRect {
    /// Builds a normalized selection from two image-space points.
    /// Coordinates are clamped to image bounds, so reverse-direction drags
    /// and drags ending outside the image behave predictably.
    pub fn from_points(
        start: Point,
        end: Point,
        image_width: u32,
        image_height: u32,
    ) -> Option<Self> {
        if image_width == 0
            || image_height == 0
            || !start.x.is_finite()
            || !start.y.is_finite()
            || !end.x.is_finite()
            || !end.y.is_finite()
        {
            return None;
        }

        let max_x = f64::from(image_width);
        let max_y = f64::from(image_height);
        let x1 = start.x.clamp(0.0, max_x);
        let y1 = start.y.clamp(0.0, max_y);
        let x2 = end.x.clamp(0.0, max_x);
        let y2 = end.y.clamp(0.0, max_y);

        let left = x1.min(x2);
        let top = y1.min(y2);
        let right = x1.max(x2);
        let bottom = y1.max(y2);

        if right - left < 1.0 || bottom - top < 1.0 {
            return None;
        }

        Some(Self {
            rect: Rect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            },
        })
    }

    /// Converts a floating-point image selection into a safe integer crop.
    /// The right/bottom edges are rounded up to avoid losing covered pixels.
    pub fn to_pixels(self, image_width: u32, image_height: u32) -> Option<PixelRect> {
        if image_width == 0
            || image_height == 0
            || !self.rect.x.is_finite()
            || !self.rect.y.is_finite()
            || !self.rect.width.is_finite()
            || !self.rect.height.is_finite()
            || self.rect.width <= 0.0
            || self.rect.height <= 0.0
            || !self.rect.right().is_finite()
            || !self.rect.bottom().is_finite()
        {
            return None;
        }

        let max_x = f64::from(image_width);
        let max_y = f64::from(image_height);
        let left = self.rect.x.floor().clamp(0.0, max_x) as u32;
        let top = self.rect.y.floor().clamp(0.0, max_y) as u32;
        let right = self.rect.right().ceil().clamp(0.0, max_x) as u32;
        let bottom = self.rect.bottom().ceil().clamp(0.0, max_y) as u32;

        if right <= left || bottom <= top {
            return None;
        }

        Some(PixelRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }
}

/// Describes the image's letterboxed content rectangle inside a UI viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageViewport {
    pub content: Rect,
    pub image_width: u32,
    pub image_height: u32,
    pub scale: f64,
}

impl ImageViewport {
    /// Fits an image inside a layout rectangle using contain semantics.
    /// The returned content rect excludes letterbox/pillarbox padding.
    pub fn contain(bounds: Rect, image_width: u32, image_height: u32) -> Option<Self> {
        if !bounds.x.is_finite()
            || !bounds.y.is_finite()
            || !bounds.width.is_finite()
            || !bounds.height.is_finite()
            || bounds.width <= 0.0
            || bounds.height <= 0.0
            || image_width == 0
            || image_height == 0
        {
            return None;
        }

        let scale =
            (bounds.width / f64::from(image_width)).min(bounds.height / f64::from(image_height));
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }

        let width = f64::from(image_width) * scale;
        let height = f64::from(image_height) * scale;
        Some(Self {
            content: Rect {
                x: bounds.x + (bounds.width - width) / 2.0,
                y: bounds.y + (bounds.height - height) / 2.0,
                width,
                height,
            },
            image_width,
            image_height,
            scale,
        })
    }

    /// Converts a source-image pixel rectangle into viewport-local UI units.
    /// Rectangles are clipped first so malformed OCR geometry cannot extend
    /// beyond the image or its contain-fitted content area.
    pub fn to_ui_rect(self, rect: PixelRect) -> Option<Rect> {
        let rect = rect.clipped_to(self.image_width, self.image_height)?;
        Some(Rect {
            x: self.content.x + f64::from(rect.x) * self.scale,
            y: self.content.y + f64::from(rect.y) * self.scale,
            width: f64::from(rect.width) * self.scale,
            height: f64::from(rect.height) * self.scale,
        })
    }

    /// Converts a UI-space pointer position into source-image pixels.
    /// Returns None for clicks in the letterboxed area.
    pub fn to_image_point(self, point: Point) -> Option<Point> {
        let right = self.content.right();
        let bottom = self.content.bottom();
        if !point.x.is_finite()
            || !point.y.is_finite()
            || point.x < self.content.x
            || point.y < self.content.y
            || point.x > right
            || point.y > bottom
        {
            return None;
        }

        Some(Point {
            x: ((point.x - self.content.x) / self.scale).clamp(0.0, f64::from(self.image_width)),
            y: ((point.y - self.content.y) / self.scale).clamp(0.0, f64::from(self.image_height)),
        })
    }

    pub fn selection_from_ui_points(self, start: Point, end: Point) -> Option<SelectionRect> {
        let start = self.to_image_point(start)?;
        let end = self.to_image_point(end)?;
        SelectionRect::from_points(start, end, self.image_width, self.image_height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_drag_is_normalized() {
        let selection = SelectionRect::from_points(
            Point { x: 90.0, y: 70.0 },
            Point { x: 10.0, y: 20.0 },
            100,
            100,
        )
        .unwrap();
        assert_eq!(
            selection.rect,
            Rect {
                x: 10.0,
                y: 20.0,
                width: 80.0,
                height: 50.0
            }
        );
    }

    #[test]
    fn selection_is_clamped_to_image_bounds() {
        let selection = SelectionRect::from_points(
            Point { x: -10.0, y: 20.0 },
            Point { x: 40.0, y: 120.0 },
            100,
            80,
        )
        .unwrap();
        assert_eq!(
            selection.to_pixels(100, 80),
            Some(PixelRect {
                x: 0,
                y: 20,
                width: 40,
                height: 60
            })
        );
    }

    #[test]
    fn rejects_zero_area_and_empty_images() {
        assert!(
            SelectionRect::from_points(
                Point { x: 1.0, y: 1.0 },
                Point { x: 1.0, y: 20.0 },
                100,
                100
            )
            .is_none()
        );
        assert!(
            SelectionRect::from_points(Point { x: 0.0, y: 0.0 }, Point { x: 5.0, y: 5.0 }, 0, 100)
                .is_none()
        );
    }

    #[test]
    fn viewport_excludes_letterbox_padding() {
        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 400.0,
            },
            800,
            400,
        )
        .unwrap();
        assert_eq!(
            viewport.content,
            Rect {
                x: 0.0,
                y: 100.0,
                width: 400.0,
                height: 200.0
            }
        );
        assert!(
            viewport
                .to_image_point(Point { x: 200.0, y: 50.0 })
                .is_none()
        );
        assert_eq!(
            viewport.to_image_point(Point { x: 200.0, y: 200.0 }),
            Some(Point { x: 400.0, y: 200.0 })
        );
    }

    #[test]
    fn pixel_rect_clips_to_image_bounds() {
        assert_eq!(
            PixelRect {
                x: 95,
                y: 95,
                width: 10,
                height: 12,
            }
            .clipped_to(100, 100),
            Some(PixelRect {
                x: 95,
                y: 95,
                width: 5,
                height: 5,
            })
        );
        assert!(PixelRect {
            x: u32::MAX,
            y: 0,
            width: 1,
            height: 1,
        }
        .clipped_to(100, 100)
        .is_none());
    }

    #[test]
    fn translated_pixel_rect_is_clipped_to_source_image() {
        assert_eq!(
            PixelRect {
                x: 8,
                y: 5,
                width: 10,
                height: 10,
            }
            .translated_and_clipped(90, 80, 100, 100),
            Some(PixelRect {
                x: 98,
                y: 85,
                width: 2,
                height: 10,
            })
        );
    }

    #[test]
    fn viewport_maps_pixel_rects_through_contain_scale_and_offset() {
        let viewport = ImageViewport::contain(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 400.0,
            },
            800,
            400,
        )
        .unwrap();
        assert_eq!(
            viewport.to_ui_rect(PixelRect {
                x: 100,
                y: 40,
                width: 200,
                height: 20,
            }),
            Some(Rect {
                x: 50.0,
                y: 120.0,
                width: 100.0,
                height: 10.0,
            })
        );
    }

    #[test]
    fn rejects_non_finite_coordinates() {
        assert!(
            SelectionRect::from_points(
                Point {
                    x: f64::NAN,
                    y: 0.0
                },
                Point { x: 10.0, y: 10.0 },
                100,
                100,
            )
            .is_none()
        );

        let invalid = SelectionRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: f64::INFINITY,
                height: 10.0,
            },
        };
        assert!(invalid.to_pixels(100, 100).is_none());
    }

    #[test]
    fn fractional_selection_rounds_outward() {
        let selection = SelectionRect {
            rect: Rect {
                x: 1.2,
                y: 2.2,
                width: 3.1,
                height: 4.1,
            },
        };
        assert_eq!(
            selection.to_pixels(20, 20),
            Some(PixelRect {
                x: 1,
                y: 2,
                width: 4,
                height: 5
            })
        );
    }
}
