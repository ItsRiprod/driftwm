use serde::{Deserialize, Serialize};

use crate::model::{Anchor, MAX_NOTE, MIN_NOTE, MIN_SIZE, Point, Rect, Shape, Style};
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
    Right,
    Bottom,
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

pub fn note_handles(rect: &Rect) -> [(Handle, Point); 3] {
    let (middle, center) = (rect.y + rect.h / 2.0, rect.x + rect.w / 2.0);
    [
        (Handle::Right, [rect.right(), middle]),
        (Handle::Bottom, [center, rect.bottom()]),
        (Handle::BottomRight, [rect.right(), rect.bottom()]),
    ]
}

fn sizes(handle: Handle) -> (bool, bool) {
    (
        matches!(handle, Handle::Right | Handle::BottomRight),
        matches!(handle, Handle::Bottom | Handle::BottomRight),
    )
}

pub fn auto(shape: &Shape, handle: Handle) -> Shape {
    let mut fitted = shape.clone();
    if let Shape::Note {
        wrap, max_height, ..
    } = &mut fitted
    {
        let (across, down) = sizes(handle);
        if across {
            *wrap = None;
        }
        if down {
            *max_height = None;
        }
    }
    fitted
}

pub fn toggle_task(text: &str, line: usize, index: usize) -> Option<String> {
    let start: usize = text.split('\n').take(line).map(|row| row.len() + 1).sum();
    let row = text.get(start..)?.split('\n').next()?;
    let at = start + index;
    let mark = match row.get(index..index + 3)? {
        "[ ]" => "[x]",
        "[x]" | "[X]" => "[ ]",
        _ => return None,
    };
    Some(format!("{}{mark}{}", &text[..at], &text[at + 3..]))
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
        Handle::Start | Handle::End | Handle::Right | Handle::Bottom => {}
    }
    Rect::new(left, top, right - left, bottom - top)
}

pub fn reshape(shape: &Shape, handle: Handle, to: Point) -> Shape {
    let mut reshaped = shape.clone();
    match &mut reshaped {
        Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Frame { rect, .. } => {
            *rect = dragged_rect(rect, handle, to);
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
        Shape::Note {
            at,
            wrap,
            max_height,
            ..
        } => {
            let (across, down) = sizes(handle);
            if across {
                *wrap = Some((to[0] - at[0]).clamp(MIN_NOTE, MAX_NOTE));
            }
            if down {
                *max_height = Some((to[1] - at[1]).clamp(MIN_NOTE, MAX_NOTE));
            }
        }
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
    outline.fill.is_some_and(|fill| fill.contains(p))
        || distance_to_path(&outline.path, p) <= style.width / 2.0 + tolerance
}

pub fn on_line(shape: &Shape, style: &Style, p: Point, tolerance: f64) -> bool {
    outline(shape)
        .is_some_and(|outline| distance_to_path(&outline.path, p) <= style.width / 2.0 + tolerance)
}

pub fn handle_at(shape: &Shape, p: Point, reach: f64) -> Option<Handle> {
    nearest(handles(shape), p, reach).map(|(handle, _)| handle)
}

pub fn nearest(
    handles: impl IntoIterator<Item = (Handle, Point)>,
    p: Point,
    reach: f64,
) -> Option<(Handle, Point)> {
    handles
        .into_iter()
        .map(|(handle, at)| (handle, at, (at[0] - p[0]).hypot(at[1] - p[1])))
        .filter(|(_, _, distance)| *distance <= reach)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(handle, at, _)| (handle, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Color, NoteStyle};

    const STYLE: Style = Style {
        color: Color([255, 255, 255, 255]),
        width: 4.0,
        font_size: 16.0,
    };

    fn rect(fill: bool) -> Shape {
        Shape::Rect {
            rect: Rect::new(0.0, 0.0, 100.0, 60.0),
            fill,
            label: String::new(),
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
    fn the_line_of_a_filled_shape_is_its_edge_only() {
        assert!(on_line(&rect(true), &STYLE, [50.0, 1.0], 3.0));
        assert!(!on_line(&rect(true), &STYLE, [50.0, 30.0], 3.0));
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
    fn a_reshaped_frame_keeps_its_number() {
        let frame = Shape::Frame {
            rect: Rect::new(0.0, 0.0, 100.0, 60.0),
            title: "Config".into(),
            fill: false,
            slot: Some(2),
        };
        let Shape::Frame { slot, .. } = reshape(&frame, Handle::TopRight, [120.0, -10.0]) else {
            panic!("still a frame");
        };
        assert_eq!(slot, Some(2), "a reshaped frame keeps its number");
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

    fn note(wrap: Option<f64>, max_height: Option<f64>) -> Shape {
        Shape::Note {
            at: [100.0, 50.0],
            text: "Plan".into(),
            style: NoteStyle::Plain,
            wrap,
            max_height,
            file: None,
        }
    }

    #[test]
    fn a_note_handle_sizes_the_note_from_its_corner_and_not_below_the_minimum() {
        let drawn = Rect::new(100.0, 50.0, 80.0, 30.0);
        let [right, bottom, corner] = note_handles(&drawn);
        assert_eq!(right, (Handle::Right, [180.0, 65.0]));
        assert_eq!(bottom, (Handle::Bottom, [140.0, 80.0]));
        assert_eq!(corner, (Handle::BottomRight, [180.0, 80.0]));
        assert_eq!(
            nearest(note_handles(&drawn), [178.0, 66.0], 6.0),
            Some(right)
        );
        assert_eq!(
            reshape(&note(None, None), Handle::Right, [400.0, 999.0]),
            note(Some(300.0), None)
        );
        assert_eq!(
            reshape(&note(Some(300.0), None), Handle::Bottom, [0.0, 250.0]),
            note(Some(300.0), Some(200.0))
        );
        assert_eq!(
            reshape(&note(None, None), Handle::BottomRight, [90.0, 9e9]),
            note(Some(MIN_NOTE), Some(MAX_NOTE))
        );
    }

    #[test]
    fn a_box_toggles_between_open_and_checked() {
        assert_eq!(
            toggle_task("- [ ] a\n- [X] b", 0, 2).as_deref(),
            Some("- [x] a\n- [X] b")
        );
        assert_eq!(
            toggle_task("- [ ] a\n- [X] b", 1, 2).as_deref(),
            Some("- [ ] a\n- [ ] b")
        );
        assert_eq!(toggle_task("- [ ] a", 0, 0), None);
        assert_eq!(toggle_task("- [ ] a", 3, 2), None);
    }

    #[test]
    fn auto_clears_only_what_its_handle_sizes() {
        let sized = note(Some(300.0), Some(200.0));
        assert_eq!(auto(&sized, Handle::Right), note(None, Some(200.0)));
        assert_eq!(auto(&sized, Handle::Bottom), note(Some(300.0), None));
        assert_eq!(auto(&sized, Handle::BottomRight), note(None, None));
    }
}
