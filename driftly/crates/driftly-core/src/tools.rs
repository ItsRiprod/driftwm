use serde::{Deserialize, Serialize};

use crate::model::{MAX_POINTS, MIN_SIZE, Point, Rect, Shape};

pub const RECT_MARGIN: f64 = 4.0;
pub const ELLIPSE_MARGIN: [f64; 2] = [12.0, 8.0];
pub const UNDERLINE_DROP: f64 = 3.0;
const STROKE_SPACING: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Rect,
    Ellipse,
    Underline,
    Freehand,
    Frame,
}

impl Tool {
    pub fn is_stroke(self) -> bool {
        self == Tool::Freehand
    }
}

pub fn from_drag(tool: Tool, a: Point, b: Point, fill: bool) -> Option<Shape> {
    let dragged = Rect::from_points(a, b);
    match tool {
        Tool::Rect => (dragged.w >= MIN_SIZE || dragged.h >= MIN_SIZE).then(|| Shape::Rect {
            rect: dragged.inflate(RECT_MARGIN, RECT_MARGIN),
            fill,
            label: String::new(),
        }),
        Tool::Ellipse => (dragged.w >= MIN_SIZE || dragged.h >= MIN_SIZE).then(|| Shape::Ellipse {
            rect: dragged.inflate(ELLIPSE_MARGIN[0], ELLIPSE_MARGIN[1]),
            fill,
            label: String::new(),
        }),
        Tool::Frame => (dragged.w >= MIN_SIZE && dragged.h >= MIN_SIZE).then(|| Shape::Frame {
            rect: dragged,
            title: String::new(),
            fill,
            slot: None,
        }),
        Tool::Underline => (dragged.w.hypot(dragged.h) >= MIN_SIZE).then(|| Shape::Underline {
            from: [a[0], a[1] + UNDERLINE_DROP],
            to: [b[0], b[1] + UNDERLINE_DROP],
        }),
        Tool::Freehand => None,
    }
}

pub fn from_stroke(points: &[Point]) -> Option<Shape> {
    let mut kept: Vec<Point> = Vec::new();
    for p in points {
        let far_enough = kept
            .last()
            .is_none_or(|last| (last[0] - p[0]).hypot(last[1] - p[1]) >= STROKE_SPACING);
        if far_enough {
            kept.push(*p);
        }
    }
    while kept.len() > MAX_POINTS {
        kept = kept.into_iter().step_by(2).collect();
    }
    (!kept.is_empty()).then_some(Shape::Freehand { points: kept })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_sits_outside_what_was_dragged() {
        let shape = from_drag(Tool::Rect, [100.0, 50.0], [20.0, 10.0], false).unwrap();
        assert_eq!(shape.bounds(), Rect::new(16.0, 6.0, 88.0, 48.0));
    }

    #[test]
    fn an_underline_sits_below_the_drag_line() {
        let shape = from_drag(Tool::Underline, [0.0, 10.0], [80.0, 10.0], false).unwrap();
        assert_eq!(
            shape,
            Shape::Underline {
                from: [0.0, 13.0],
                to: [80.0, 13.0],
            }
        );
    }

    #[test]
    fn a_click_without_a_drag_makes_nothing() {
        for tool in [Tool::Rect, Tool::Ellipse, Tool::Underline, Tool::Frame] {
            assert_eq!(from_drag(tool, [5.0, 5.0], [6.0, 6.0], false), None);
        }
    }

    #[test]
    fn a_stroke_drops_crowded_points_and_stays_within_the_limit() {
        let shape = from_stroke(&[[0.0, 0.0], [0.5, 0.0], [3.0, 0.0]]).unwrap();
        assert_eq!(
            shape,
            Shape::Freehand {
                points: vec![[0.0, 0.0], [3.0, 0.0]],
            }
        );
        let long: Vec<Point> = (0..40_000).map(|i| [f64::from(i) * 2.0, 0.0]).collect();
        let Some(Shape::Freehand { points }) = from_stroke(&long) else {
            panic!("a stroke");
        };
        assert!(points.len() <= MAX_POINTS);
        assert_eq!(from_stroke(&[]), None);
    }
}
