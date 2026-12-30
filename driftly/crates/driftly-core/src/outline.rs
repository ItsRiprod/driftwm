use std::f64::consts::{FRAC_PI_2, TAU};

use crate::model::{Point, Rect, Shape};

pub const CORNER_RADIUS: f64 = 8.0;
pub const CHUNK: f64 = 128.0;
const CORNER_STEPS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub points: Vec<Point>,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    pub rect: Rect,
    pub radius: f64,
    pub ellipse: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub path: Path,
    pub fill: Option<Fill>,
    pub ring: Option<Fill>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub a: Point,
    pub b: Point,
    pub start: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub segment: Segment,
    pub previous: Option<Segment>,
}

pub fn corner_radius(rect: &Rect) -> f64 {
    CORNER_RADIUS.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0)
}

fn rounded_rect(rect: &Rect) -> Vec<Point> {
    let radius = corner_radius(rect);
    let centers = [
        ([rect.right() - radius, rect.y + radius], -FRAC_PI_2),
        ([rect.right() - radius, rect.bottom() - radius], 0.0),
        ([rect.x + radius, rect.bottom() - radius], FRAC_PI_2),
        ([rect.x + radius, rect.y + radius], 2.0 * FRAC_PI_2),
    ];
    let mut points = Vec::with_capacity(4 * (CORNER_STEPS + 1));
    for (center, from) in centers {
        for step in 0..=CORNER_STEPS {
            let angle = from + FRAC_PI_2 * step as f64 / CORNER_STEPS as f64;
            points.push([
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]);
        }
    }
    points
}

fn ellipse(rect: &Rect) -> Vec<Point> {
    let (rx, ry) = (rect.w / 2.0, rect.h / 2.0);
    let (cx, cy) = (rect.x + rx, rect.y + ry);
    let perimeter = TAU * ((rx * rx + ry * ry) / 2.0).sqrt();
    let steps = ((perimeter / 10.0).ceil() as usize).clamp(24, 96);
    (0..steps)
        .map(|step| {
            let angle = TAU * step as f64 / steps as f64;
            [cx + rx * angle.cos(), cy + ry * angle.sin()]
        })
        .collect()
}

pub fn outline(shape: &Shape) -> Option<Outline> {
    Some(match shape {
        Shape::Connector { .. } | Shape::Note { .. } => return None,
        Shape::Rect { rect, fill, .. } | Shape::Frame { rect, fill, .. } => {
            let area = Fill {
                rect: *rect,
                radius: corner_radius(rect),
                ellipse: false,
            };
            Outline {
                path: Path {
                    points: rounded_rect(rect),
                    closed: true,
                },
                fill: fill.then_some(area),
                ring: Some(area),
            }
        }
        Shape::Ellipse { rect, fill, .. } => {
            let area = Fill {
                rect: *rect,
                radius: 0.0,
                ellipse: true,
            };
            Outline {
                path: Path {
                    points: ellipse(rect),
                    closed: true,
                },
                fill: fill.then_some(area),
                ring: Some(area),
            }
        }
        Shape::Underline { from, to } => Outline {
            path: Path {
                points: vec![*from, *to],
                closed: false,
            },
            fill: None,
            ring: None,
        },
        Shape::Freehand { points } => Outline {
            path: Path {
                points: if points.len() == 1 {
                    vec![points[0], points[0]]
                } else {
                    points.clone()
                },
                closed: false,
            },
            fill: None,
            ring: None,
        },
    })
}

pub fn segments(path: &Path) -> Vec<Segment> {
    let count = path.points.len();
    let pairs = if path.closed {
        count
    } else {
        count.saturating_sub(1)
    };
    let mut out = Vec::new();
    let mut travelled = 0.0;
    for index in 0..pairs {
        let (a, b) = (path.points[index], path.points[(index + 1) % count]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        let split = (dx.abs().min(dy.abs()) / CHUNK).ceil().max(1.0) as usize;
        for part in 0..split {
            let (t0, t1) = (part as f64 / split as f64, (part + 1) as f64 / split as f64);
            out.push(Segment {
                a: [a[0] + dx * t0, a[1] + dy * t0],
                b: [a[0] + dx * t1, a[1] + dy * t1],
                start: travelled + length * t0,
            });
        }
        travelled += length;
    }
    out
}

pub fn pieces(path: &Path) -> Vec<Piece> {
    let segments = segments(path);
    let last = segments.last().copied();
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| Piece {
            segment: *segment,
            previous: match index {
                0 if path.closed && segments.len() > 1 => last,
                0 => None,
                _ => Some(segments[index - 1]),
            },
        })
        .collect()
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (bax, bay) = (b[0] - a[0], b[1] - a[1]);
    let (pax, pay) = (p[0] - a[0], p[1] - a[1]);
    let length_squared = bax * bax + bay * bay;
    let t = if length_squared > 0.0 {
        ((pax * bax + pay * bay) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (pax - bax * t).hypot(pay - bay * t)
}

pub fn distance_to_path(path: &Path, p: Point) -> f64 {
    let count = path.points.len();
    let pairs = if path.closed {
        count
    } else {
        count.saturating_sub(1)
    };
    (0..pairs)
        .map(|index| distance_to_segment(p, path.points[index], path.points[(index + 1) % count]))
        .fold(f64::INFINITY, f64::min)
}

impl Fill {
    pub fn contains(&self, p: Point) -> bool {
        if !self.rect.contains(p) {
            return false;
        }
        if self.ellipse {
            let (rx, ry) = (self.rect.w / 2.0, self.rect.h / 2.0);
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            let (nx, ny) = (
                (p[0] - self.rect.x - rx) / rx,
                (p[1] - self.rect.y - ry) / ry,
            );
            return nx * nx + ny * ny <= 1.0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rounded_rectangle_stays_inside_its_rect_and_closes() {
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        let outline = outline(&Shape::Rect {
            rect,
            fill: true,
            label: String::new(),
        })
        .unwrap();
        assert!(outline.path.closed);
        assert!(
            outline
                .path
                .points
                .iter()
                .all(|p| rect.inflate(1e-9, 1e-9).contains(*p))
        );
        assert_eq!(outline.fill.map(|f| f.radius), Some(CORNER_RADIUS));
        let tiny = Rect::new(0.0, 0.0, 6.0, 40.0);
        assert_eq!(corner_radius(&tiny), 3.0);
    }

    #[test]
    fn closed_shapes_are_rings_around_their_area_and_strokes_are_not() {
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        let boxed = outline(&Shape::Rect {
            rect,
            fill: false,
            label: String::new(),
        })
        .unwrap();
        assert_eq!(boxed.fill, None);
        assert_eq!(
            boxed.ring,
            Some(Fill {
                rect,
                radius: CORNER_RADIUS,
                ellipse: false
            })
        );
        let oval = outline(&Shape::Ellipse {
            rect,
            fill: true,
            label: String::new(),
        })
        .unwrap();
        assert_eq!(oval.ring, oval.fill);
        assert!(oval.ring.is_some_and(|ring| ring.ellipse));
        let pen = outline(&Shape::Freehand {
            points: vec![[0.0, 0.0], [5.0, 5.0]],
        })
        .unwrap();
        assert_eq!(pen.ring, None);
    }

    #[test]
    fn arc_length_is_continuous_across_pieces() {
        let path = Path {
            points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]],
            closed: false,
        };
        let pieces = pieces(&path);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].previous, None);
        assert_eq!(pieces[1].segment.start, 100.0);
        assert_eq!(pieces[1].previous, Some(pieces[0].segment));
    }

    #[test]
    fn a_long_diagonal_is_split_so_no_piece_has_a_large_box() {
        let path = Path {
            points: vec![[0.0, 0.0], [4000.0, 4000.0]],
            closed: false,
        };
        let pieces = pieces(&path);
        assert_eq!(pieces.len(), 32);
        for piece in &pieces {
            let s = piece.segment;
            assert!((s.b[0] - s.a[0]).abs().min((s.b[1] - s.a[1]).abs()) <= CHUNK + 1e-9);
        }
        let end = pieces.last().unwrap().segment;
        assert_eq!(end.b, [4000.0, 4000.0]);
        let axis = Path {
            points: vec![[0.0, 0.0], [9000.0, 0.0]],
            closed: false,
        };
        assert_eq!(super::pieces(&axis).len(), 1);
    }

    #[test]
    fn a_closed_path_joins_its_first_piece_to_its_last() {
        let path = Path {
            points: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            closed: true,
        };
        let pieces = pieces(&path);
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0].previous, Some(pieces[2].segment));
        assert_eq!(pieces[2].segment.b, [0.0, 0.0]);
    }

    #[test]
    fn a_single_point_stroke_still_has_ink() {
        let outline = outline(&Shape::Freehand {
            points: vec![[5.0, 5.0]],
        })
        .unwrap();
        assert_eq!(pieces(&outline.path).len(), 1);
        assert_eq!(distance_to_path(&outline.path, [5.0, 9.0]), 4.0);
    }

    #[test]
    fn an_ellipse_fill_excludes_its_corners() {
        let fill = Fill {
            rect: Rect::new(0.0, 0.0, 100.0, 50.0),
            radius: 0.0,
            ellipse: true,
        };
        assert!(fill.contains([50.0, 25.0]));
        assert!(!fill.contains([2.0, 2.0]));
        assert!(!fill.contains([150.0, 25.0]));
    }
}
