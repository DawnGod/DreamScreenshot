//! Hit testing and dragging for the capture selection, in image pixels.

/// x0, y0, x1, y1.
pub type Rect = [f32; 4];

/// What a drag changes. For `Edge`, -1 is left/top, 1 right/bottom, 0 neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Move,
    Edge(i8, i8),
}

pub const HANDLES: [(i8, i8); 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

pub fn handle_point(r: Rect, (h, v): (i8, i8)) -> [f32; 2] {
    let pick = |side: i8, low: f32, high: f32| match side {
        -1 => low,
        1 => high,
        _ => (low + high) / 2.0,
    };
    [pick(h, r[0], r[2]), pick(v, r[1], r[3])]
}

/// Handles win over the inside of the selection.
pub fn hit(r: Rect, at: [f32; 2], reach: f32) -> Option<Grip> {
    for (h, v) in HANDLES {
        let p = handle_point(r, (h, v));
        if (p[0] - at[0]).abs() <= reach && (p[1] - at[1]).abs() <= reach {
            return Some(Grip::Edge(h, v));
        }
    }
    (at[0] >= r[0] && at[1] >= r[1] && at[0] <= r[2] && at[1] <= r[3]).then_some(Grip::Move)
}

/// Apply a drag of (dx, dy) to `start`, staying inside an image of `extent`.
pub fn drag(start: Rect, grip: Grip, dx: f32, dy: f32, extent: [f32; 2]) -> Rect {
    let [mut x0, mut y0, mut x1, mut y1] = start;
    match grip {
        Grip::Move => {
            let dx = dx.clamp(-x0, extent[0] - x1);
            let dy = dy.clamp(-y0, extent[1] - y1);
            [x0 + dx, y0 + dy, x1 + dx, y1 + dy]
        }
        Grip::Edge(h, v) => {
            if h == -1 {
                x0 = (x0 + dx).clamp(0.0, extent[0]);
            }
            if h == 1 {
                x1 = (x1 + dx).clamp(0.0, extent[0]);
            }
            if v == -1 {
                y0 = (y0 + dy).clamp(0.0, extent[1]);
            }
            if v == 1 {
                y1 = (y1 + dy).clamp(0.0, extent[1]);
            }
            [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = [10.0, 10.0, 50.0, 30.0];

    #[test]
    fn handles_win_over_inside() {
        assert_eq!(hit(R, [11.0, 11.0], 4.0), Some(Grip::Edge(-1, -1)));
        assert_eq!(hit(R, [30.0, 20.0], 4.0), Some(Grip::Move));
        assert_eq!(hit(R, [80.0, 80.0], 4.0), None);
    }

    #[test]
    fn drag_stays_inside_and_normalized() {
        assert_eq!(drag(R, Grip::Move, 100.0, -100.0, [60.0, 40.0]), [20.0, 0.0, 60.0, 20.0]);
        assert_eq!(drag(R, Grip::Edge(1, 0), -45.0, 9.0, [60.0, 40.0]), [5.0, 10.0, 10.0, 30.0]);
    }
}
