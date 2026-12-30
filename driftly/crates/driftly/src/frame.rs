use driftly_core::model::{Id, Point, Rect};
use driftly_core::tiling::{Direction, center};

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: Id,
    pub number: Option<u8>,
    pub title: String,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub output: String,
    pub size: [f64; 2],
    pub zoom: f64,
    pub usable: Rect,
    pub area: Rect,
}

impl View {
    pub fn center(&self) -> Point {
        center(&self.area)
    }

    pub fn camera(&self, at: Point, zoom: f64) -> Point {
        let usable = center(&self.usable);
        [
            at[0] + (self.size[0] / 2.0 - usable[0]) / zoom,
            at[1] + (self.size[1] / 2.0 - usable[1]) / zoom,
        ]
    }

    pub fn zoom_to_fit(&self, rect: &Rect, margin: f64) -> f64 {
        (self.usable.w / (rect.w + 2.0 * margin))
            .min(self.usable.h / (rect.h + 2.0 * margin))
            .min(1.0)
    }

    pub fn shows(&self, at: Point, zoom: f64) -> bool {
        let here = self.center();
        (self.zoom - zoom).abs() < 1e-3 && (here[0] - at[0]).hypot(here[1] - at[1]) <= 2.0 / zoom
    }
}

pub fn ordered(mut frames: Vec<Frame>) -> Vec<Frame> {
    frames.sort_by(|a, b| {
        let key = |frame: &Frame| (frame.number.unwrap_or(u8::MAX), frame.rect.y, frame.rect.x);
        let (ka, kb) = (key(a), key(b));
        ka.0.cmp(&kb.0)
            .then(ka.1.total_cmp(&kb.1))
            .then(ka.2.total_cmp(&kb.2))
            .then(a.id.cmp(&b.id))
    });
    frames
}

fn distance(rect: &Rect, point: Point) -> f64 {
    let dx = (rect.x - point[0]).max(point[0] - rect.right()).max(0.0);
    let dy = (rect.y - point[1]).max(point[1] - rect.bottom()).max(0.0);
    dx.hypot(dy)
}

fn in_view(rect: &Rect, view: &Rect) -> bool {
    rect.x < view.right()
        && view.x < rect.right()
        && rect.y < view.bottom()
        && view.y < rect.bottom()
}

pub fn current(frames: &[Frame], last: Option<Id>, view: &Rect) -> Option<usize> {
    let at = center(view);
    let still = last.and_then(|id| {
        frames
            .iter()
            .position(|frame| frame.id == id && frame.rect.contains(at))
    });
    let area = |frame: &Frame| frame.rect.w * frame.rect.h;
    still
        .or_else(|| {
            frames
                .iter()
                .enumerate()
                .filter(|(_, frame)| frame.rect.contains(at))
                .min_by(|a, b| area(a.1).total_cmp(&area(b.1)))
                .map(|(index, _)| index)
        })
        .or_else(|| {
            frames
                .iter()
                .enumerate()
                .filter(|(_, frame)| in_view(&frame.rect, view))
                .min_by(|a, b| distance(&a.1.rect, at).total_cmp(&distance(&b.1.rect, at)))
                .map(|(index, _)| index)
        })
}

pub fn step(count: usize, current: Option<usize>, forward: bool) -> Option<usize> {
    match (count, current) {
        (0, _) => None,
        (_, None) => Some(if forward { 0 } else { count - 1 }),
        (_, Some(index)) if forward => Some((index + 1) % count),
        (_, Some(index)) => Some((index + count - 1) % count),
    }
}

pub fn toward(origin: Point, direction: Direction, rects: &[Rect]) -> Option<usize> {
    let [ux, uy] = direction.unit();
    rects
        .iter()
        .enumerate()
        .filter_map(|(index, rect)| {
            let mut point = [
                origin[0].clamp(rect.x, rect.right()),
                origin[1].clamp(rect.y, rect.bottom()),
            ];
            if point == origin {
                point = center(rect);
            }
            let (dx, dy) = (point[0] - origin[0], point[1] - origin[1]);
            let along = dx * ux + dy * uy;
            (along > 0.0 && (dx * uy - dy * ux).abs() <= along)
                .then_some((index, (dx * dx + dy * dy) / along))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(id: Id, number: Option<u8>, x: f64, y: f64) -> Frame {
        Frame {
            id,
            number,
            title: String::new(),
            rect: Rect::new(x, y, 100.0, 100.0),
        }
    }

    #[test]
    fn numbered_frames_come_first_then_the_rest_top_to_bottom_left_to_right() {
        let frames = vec![
            frame(1, None, 500.0, 0.0),
            frame(2, Some(3), 0.0, 900.0),
            frame(3, None, 0.0, 400.0),
            frame(4, Some(1), 800.0, 800.0),
            frame(5, None, 100.0, 0.0),
        ];
        let ids: Vec<Id> = ordered(frames).iter().map(|frame| frame.id).collect();
        assert_eq!(ids, vec![4, 2, 5, 1, 3]);
    }

    #[test]
    fn the_current_frame_is_the_last_one_while_the_view_is_in_it_else_the_one_around_or_nearest_in_view()
     {
        let frames = vec![
            frame(1, Some(1), 0.0, 0.0),
            Frame {
                rect: Rect::new(-500.0, -500.0, 1000.0, 1000.0),
                ..frame(2, Some(2), 0.0, 0.0)
            },
            frame(3, None, 1000.0, 0.0),
        ];
        let view = |x: f64, y: f64| Rect::new(x - 300.0, y - 100.0, 600.0, 200.0);
        assert_eq!(current(&frames, Some(2), &view(50.0, 50.0)), Some(1));
        assert_eq!(
            current(&frames, None, &view(50.0, 50.0)),
            Some(0),
            "the smallest around the view"
        );
        assert_eq!(
            current(&frames, Some(1), &view(1300.0, 50.0)),
            Some(2),
            "the nearest one partly in view when none is around"
        );
        assert_eq!(
            current(&frames, Some(1), &view(1800.0, 50.0)),
            None,
            "none when no frame is in view"
        );
        assert_eq!(step(3, Some(2), true), Some(0));
        assert_eq!(step(3, Some(0), false), Some(2));
        assert_eq!(step(3, None, false), Some(2));
        assert_eq!(step(0, None, true), None);
    }

    #[test]
    fn the_camera_puts_the_target_in_the_middle_of_the_usable_area() {
        let view = View {
            output: "DP-1".into(),
            size: [1920.0, 1080.0],
            zoom: 1.0,
            usable: Rect::new(0.0, 40.0, 1920.0, 1040.0),
            area: Rect::new(0.0, 40.0, 1920.0, 1040.0),
        };
        assert_eq!(view.camera([1000.0, 1000.0], 0.5), [1000.0, 960.0]);
        assert_eq!(
            view.zoom_to_fit(&Rect::new(0.0, 0.0, 1920.0, 1040.0), 0.0),
            1.0
        );
        assert_eq!(
            view.zoom_to_fit(&Rect::new(0.0, 0.0, 3840.0, 1040.0), 0.0),
            0.5
        );
        assert_eq!(
            view.zoom_to_fit(&Rect::new(0.0, 0.0, 10.0, 10.0), 0.0),
            1.0,
            "never magnified"
        );
        assert!(view.shows([960.0, 560.0], 1.0));
        assert!(!view.shows([960.0, 560.0], 0.5));
    }

    #[test]
    fn the_nearest_rect_in_a_direction_is_within_its_quarter() {
        let rects = [
            Rect::new(1200.0, -100.0, 1000.0, 800.0),
            Rect::new(3000.0, 0.0, 1000.0, 800.0),
            Rect::new(0.0, 1500.0, 1000.0, 800.0),
            Rect::new(1500.0, 1600.0, 1000.0, 800.0),
        ];
        let origin = [500.0, 400.0];
        assert_eq!(toward(origin, Direction::Right, &rects), Some(0));
        assert_eq!(toward(origin, Direction::Down, &rects), Some(2));
        assert_eq!(toward(origin, Direction::Left, &rects), None);
        assert_eq!(toward(origin, Direction::Up, &rects), None);
    }
}
