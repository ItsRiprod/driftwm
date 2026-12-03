use serde::{Deserialize, Serialize};

use crate::model::{Anchor, MIN_SIZE, Point, Rect, Shape, Style};
use crate::outline::{distance_to_path, outline};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handle {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
    Start,
    End,
}

const CORNERS: [Handle; 4] = [
    Handle::TopLeft,
    Handle::TopRight,
    Handle::BottomRight,
    Handle::BottomLeft,
];

pub fn handles(shape: &Shape) -> Vec<(Handle, Point)> {
    match shape {
        Shape::Underline { from, to } => vec![(Handle::Start, *from), (Handle::End, *to)],
        Shape::Connector { .. } | Shape::Note { .. } => Vec::new(),
        _ => CORNERS.into_iter().zip(shape.bounds().corners()).collect(),
    }
}

fn dragged_rect(rect: &Rect, handle: Handle, to: Point) -> Rect {
    let (mut left, mut top, mut right, mut bottom) = (rect.x, rect.y, rect.right(), rect.bottom());
    match handle {
        Handle::TopLeft => {
            left = to[0].min(right - MIN_SIZE);
            top = to[1].min(bottom - MIN_SIZE);
        }
        Handle::TopRight => {
            right = to[0].max(left + MIN_SIZE);
            top = to[1].min(bottom - MIN_SIZE);
        }
        Handle::BottomRight => {
            right = to[0].max(left + MIN_SIZE);
            bottom = to[1].max(top + MIN_SIZE);
        }
        Handle::BottomLeft => {
            left = to[0].min(right - MIN_SIZE);
            bottom = to[1].max(top + MIN_SIZE);
        }
        Handle::Start | Handle::End => {}
    }
    Rect::new(left, top, right - left, bottom - top)
}

pub fn reshape(shape: &Shape, handle: Handle, to: Point) -> Shape {
    let mut reshaped = shape.clone();
    match &mut reshaped {
        Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } => {
            *rect = dragged_rect(rect, handle, to);
        }
        Shape::Frame { rect, around, .. } => {
            *rect = dragged_rect(rect, handle, to);
            around.clear();
        }
        Shape::Underline { from, to: end } => match handle {
            Handle::Start => *from = to,
            Handle::End => *end = to,
            _ => {}
        },
        Shape::Connector { from, to: end, .. } => match handle {
            Handle::Start => *from = Anchor::Point(to),
            Handle::End => *end = Anchor::Point(to),
            _ => {}
        },
        Shape::Note { .. } => {}
        Shape::Freehand { points } => {
            let before = shape.bounds();
            let after = dragged_rect(&before, handle, to);
            let scale = |value: f64, origin: f64, extent: f64, new_origin: f64, new_extent: f64| {
                if extent > 0.0 {
                    new_origin + (value - origin) / extent * new_extent
                } else {
                    new_origin + new_extent / 2.0
                }
            };
            for p in points {
                *p = [
                    scale(p[0], before.x, before.w, after.x, after.w),
                    scale(p[1], before.y, before.h, after.y, after.h),
                ];
            }
        }
    }
    reshaped
}

pub fn hit(shape: &Shape, style: &Style, p: Point, tolerance: f64) -> bool {
    let Some(outline) = outline(shape) else {
        return false;
    };
    if outline.fill.is_some_and(|fill| fill.contains(p)) {
        return true;
    }
    distance_to_path(&outline.path, p) <= style.width / 2.0 + tolerance
}

pub fn handle_at(shape: &Shape, p: Point, reach: f64) -> Option<Handle> {
    handles(shape)
        .into_iter()
        .map(|(handle, at)| (handle, (at[0] - p[0]).hypot(at[1] - p[1])))
        .filter(|(_, distance)| *distance <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(handle, _)| handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Color;

    const STYLE: Style = Style {
        color: Color([255, 255, 255, 255]),
        width: 4.0,
        font_size: 16.0,
    };

    fn rect(fill: bool) -> Shape {
        Shape::Rect {
            rect: Rect::new(0.0, 0.0, 100.0, 60.0),
            fill,
        }
    }

    #[test]
    fn an_unfilled_shape_is_hit_only_on_its_ink() {
        assert!(hit(&rect(false), &STYLE, [50.0, 1.0], 3.0));
        assert!(!hit(&rect(false), &STYLE, [50.0, 30.0], 3.0));
        assert!(hit(&rect(true), &STYLE, [50.0, 30.0], 3.0));
        assert!(!hit(&rect(true), &STYLE, [50.0, 80.0], 3.0));
    }

    #[test]
    fn dragging_a_corner_moves_only_that_corner() {
        let reshaped = reshape(&rect(false), Handle::BottomRight, [150.0, 90.0]);
        assert_eq!(reshaped.bounds(), Rect::new(0.0, 0.0, 150.0, 90.0));
        let reshaped = reshape(&rect(false), Handle::TopLeft, [20.0, 10.0]);
        assert_eq!(reshaped.bounds(), Rect::new(20.0, 10.0, 80.0, 50.0));
    }

    #[test]
    fn a_corner_cannot_cross_its_opposite() {
        let reshaped = reshape(&rect(false), Handle::BottomRight, [-500.0, -500.0]);
        assert_eq!(reshaped.bounds(), Rect::new(0.0, 0.0, MIN_SIZE, MIN_SIZE));
    }

    #[test]
    fn reshaping_a_stroke_scales_its_points() {
        let stroke = Shape::Freehand {
            points: vec![[0.0, 0.0], [10.0, 10.0], [20.0, 0.0]],
        };
        let reshaped = reshape(&stroke, Handle::BottomRight, [40.0, 30.0]);
        assert_eq!(
            reshaped,
            Shape::Freehand {
                points: vec![[0.0, 0.0], [20.0, 30.0], [40.0, 0.0]],
            }
        );
    }

    #[test]
    fn reshaping_a_frame_around_windows_makes_it_a_plain_frame() {
        let frame = Shape::Frame {
            rect: Rect::new(0.0, 0.0, 100.0, 60.0),
            title: "Config".into(),
            fill: false,
            around: vec![3, 4],
            pad: 32.0,
            slot: Some(2),
        };
        let Shape::Frame { around, slot, .. } = reshape(&frame, Handle::TopRight, [120.0, -10.0])
        else {
            panic!("still a frame");
        };
        assert!(around.is_empty());
        assert_eq!(slot, Some(2), "a reshaped space keeps its number");
    }

    #[test]
    fn an_underline_reshapes_by_its_ends() {
        let line = Shape::Underline {
            from: [0.0, 0.0],
            to: [50.0, 0.0],
        };
        assert_eq!(handle_at(&line, [49.0, 2.0], 6.0), Some(Handle::End));
        assert_eq!(handle_at(&line, [25.0, 0.0], 6.0), None);
        assert_eq!(
            reshape(&line, Handle::End, [80.0, 5.0]),
            Shape::Underline {
                from: [0.0, 0.0],
                to: [80.0, 5.0],
            }
        );
    }
}
