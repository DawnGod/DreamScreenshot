//! Pure geometry shared by the editor and the exporter.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn from_corners(a: (f32, f32), b: (f32, f32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    /// Integer pixel rectangle clipped to an image; `None` if nothing is left.
    pub fn to_pixels(self, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
        let x0 = self.x.round().clamp(0.0, width as f32) as u32;
        let y0 = self.y.round().clamp(0.0, height as f32) as u32;
        let x1 = (self.x + self.w).round().clamp(0.0, width as f32) as u32;
        let y1 = (self.y + self.h).round().clamp(0.0, height as f32) as u32;
        (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
    }
}

/// Aspect-preserving placement of an image inside a view.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

impl Fit {
    /// `upscale` allows the image to be drawn larger than its pixel size.
    pub fn new(view: (f32, f32), img: (u32, u32), upscale: bool) -> Self {
        let (iw, ih) = (img.0.max(1) as f32, img.1.max(1) as f32);
        let mut scale = (view.0 / iw).min(view.1 / ih).max(0.001);
        if !upscale {
            scale = scale.min(1.0);
        }
        Self {
            scale,
            x: (view.0 - iw * scale) / 2.0,
            y: (view.1 - ih * scale) / 2.0,
        }
    }

    pub fn to_image(self, p: (f32, f32)) -> (f32, f32) {
        ((p.0 - self.x) / self.scale, (p.1 - self.y) / self.scale)
    }

    pub fn to_view(self, r: RectF) -> RectF {
        RectF {
            x: self.x + r.x * self.scale,
            y: self.y + r.y * self.scale,
            w: r.w * self.scale,
            h: r.h * self.scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_is_normalised_and_clipped() {
        let r = RectF::from_corners((50.0, 60.0), (-10.0, 10.0));
        assert_eq!(r.to_pixels(40, 100), Some((0, 10, 40, 50)));
        assert_eq!(RectF::from_corners((5.0, 5.0), (5.0, 9.0)).to_pixels(10, 10), None);
    }

    #[test]
    fn fit_round_trips() {
        let fit = Fit::new((200.0, 200.0), (400, 200), true);
        assert_eq!(fit.to_image((0.0, 50.0)), (0.0, 0.0));
        assert_eq!(fit.to_image((200.0, 150.0)), (400.0, 200.0));
    }
}
