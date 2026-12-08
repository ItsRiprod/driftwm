use serde::{Deserialize, Serialize};

use crate::model::{Point, Rect};

const CASCADE: f64 = 32.0;
const SLACK: f64 = 24.0;
const EDGE_MARGIN: f64 = 60.0;
const SPANS: f64 = 0.75;
const LONG_SIDE: f64 = 0.35;
const CELL_ASPECT: f64 = 1.6;
const EPSILON: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];

    pub fn horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn unit(self) -> Point {
        match self {
            Self::Left => [-1.0, 0.0],
            Self::Right => [1.0, 0.0],
            Self::Up => [0.0, -1.0],
            Self::Down => [0.0, 1.0],
        }
    }
}

pub fn center(rect: &Rect) -> Point {
    [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]
}

fn apart(a: &Rect, b: &Rect, gap: f64) -> bool {
    a.x >= b.right() + gap - EPSILON
        || b.x >= a.right() + gap - EPSILON
        || a.y >= b.bottom() + gap - EPSILON
        || b.y >= a.bottom() + gap - EPSILON
}

fn inside(outer: &Rect, inner: &Rect) -> bool {
    inner.x >= outer.x - EPSILON
        && inner.y >= outer.y - EPSILON
        && inner.right() <= outer.right() + EPSILON
        && inner.bottom() <= outer.bottom() + EPSILON
}

fn fitted(area: &Rect, size: [f64; 2]) -> [f64; 2] {
    [size[0].min(area.w.floor()), size[1].min(area.h.floor())]
}

pub fn nearest_free(
    area: &Rect,
    [w, h]: [f64; 2],
    taken: &[Rect],
    gap: f64,
    toward: Point,
) -> Option<Rect> {
    let mut xs = vec![area.x, area.right() - w, toward[0] - w / 2.0];
    let mut ys = vec![area.y, area.bottom() - h, toward[1] - h / 2.0];
    for rect in taken {
        xs.extend([rect.right() + gap, rect.x - gap - w, rect.x]);
        ys.extend([rect.bottom() + gap, rect.y - gap - h, rect.y]);
    }
    let away = |rect: &Rect| {
        let c = center(rect);
        (c[0] - toward[0]).hypot(c[1] - toward[1])
    };
    xs.iter()
        .flat_map(|x| {
            ys.iter()
                .map(move |y| Rect::new(x.round(), y.round(), w, h))
        })
        .filter(|spot| inside(area, spot) && taken.iter().all(|rect| apart(spot, rect, gap)))
        .min_by(|a, b| {
            away(a)
                .total_cmp(&away(b))
                .then(a.y.total_cmp(&b.y))
                .then(a.x.total_cmp(&b.x))
        })
}

pub fn free_spot(area: &Rect, window: &Rect, taken: &[Rect], gap: f64) -> Rect {
    if inside(area, window) && taken.iter().all(|rect| apart(window, rect, gap)) {
        return *window;
    }
    let [w, h] = fitted(area, [window.w, window.h]);
    let middle = center(area);
    nearest_free(area, [w, h], taken, gap, middle).unwrap_or_else(|| {
        let offset = CASCADE * taken.len() as f64;
        let x = (middle[0] - w / 2.0 + offset)
            .min(area.right() - w)
            .max(area.x);
        let y = (middle[1] - h / 2.0 + offset)
            .min(area.bottom() - h)
            .max(area.y);
        Rect::new(x.round(), y.round(), w, h)
    })
}

fn split(start: f64, length: f64, count: usize, gap: f64) -> Vec<(f64, f64)> {
    let usable = length - gap * (count as f64 - 1.0);
    let edges: Vec<f64> = (0..=count)
        .map(|i| (i as f64 * usable / count as f64).round())
        .collect();
    (0..count)
        .map(|i| (start + edges[i] + i as f64 * gap, edges[i + 1] - edges[i]))
        .collect()
}

pub fn columns(area: &Rect, count: usize, gap: f64) -> usize {
    let score = |columns: usize| {
        let rows = count.div_ceil(columns);
        let w = (area.w - gap * (columns as f64 - 1.0)) / columns as f64;
        let h = (area.h - gap * (rows as f64 - 1.0)) / rows as f64;
        ((w / h) / CELL_ASPECT).ln().abs()
    };
    (1..=count.max(1))
        .min_by(|a, b| {
            score(*a)
                .total_cmp(&score(*b))
                .then((a * count.div_ceil(*a)).cmp(&(b * count.div_ceil(*b))))
        })
        .unwrap_or(1)
}

pub fn grid(area: &Rect, count: usize, gap: f64) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let columns = columns(area, count, gap);
    let rows = count.div_ceil(columns);
    let xs = split(area.x.round(), area.w.floor(), columns, gap);
    let ys = split(area.y.round(), area.h.floor(), rows, gap);
    ys.iter()
        .flat_map(|(y, h)| xs.iter().map(move |(x, w)| Rect::new(*x, *y, *w, *h)))
        .take(count)
        .collect()
}

pub fn stack(area: &Rect, count: usize, gap: f64, rows: bool) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    if rows {
        split(area.y.round(), area.h.floor(), count, gap)
            .iter()
            .map(|(y, h)| Rect::new(area.x.round(), *y, area.w.floor(), *h))
            .collect()
    } else {
        split(area.x.round(), area.w.floor(), count, gap)
            .iter()
            .map(|(x, w)| Rect::new(*x, area.y.round(), *w, area.h.floor()))
            .collect()
    }
}

pub fn majority(frame: &Rect, window: &Rect) -> bool {
    let w = (frame.right().min(window.right()) - frame.x.max(window.x)).max(0.0);
    let h = (frame.bottom().min(window.bottom()) - frame.y.max(window.y)).max(0.0);
    w * h * 2.0 > window.w * window.h
}

pub fn halve(rect: &Rect, gap: f64) -> [Rect; 2] {
    halve_along(rect, gap, rect.h > rect.w)
}

fn span(rect: &Rect, horizontal: bool) -> (f64, f64) {
    if horizontal {
        (rect.y, rect.bottom())
    } else {
        (rect.x, rect.right())
    }
}

fn heirs_on(
    gone: &Rect,
    others: &[(u64, Rect)],
    side: Direction,
    gap: f64,
) -> Option<Vec<(u64, Rect)>> {
    let horizontal = side.horizontal();
    let (start, end) = span(gone, horizontal);
    let group: Vec<&(u64, Rect)> = others
        .iter()
        .filter(|(_, rect)| {
            let distance = match side {
                Direction::Left => gone.x - rect.right(),
                Direction::Right => rect.x - gone.right(),
                Direction::Up => gone.y - rect.bottom(),
                Direction::Down => rect.y - gone.bottom(),
            };
            let (from, to) = span(rect, horizontal);
            (-SLACK..=gap + SLACK).contains(&distance) && from >= start - SLACK && to <= end + SLACK
        })
        .collect();
    let spans: Vec<(f64, f64)> = group
        .iter()
        .map(|(_, rect)| span(rect, horizontal))
        .collect();
    let first = spans
        .iter()
        .map(|span| span.0)
        .fold(f64::INFINITY, f64::min);
    let last = spans
        .iter()
        .map(|span| span.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let count = group.len() as f64;
    let covered: f64 = spans.iter().map(|(from, to)| to - from).sum::<f64>() + gap * (count - 1.0);
    if first > start + SLACK || last < end - SLACK || covered < end - start - SLACK * count {
        return None;
    }
    Some(
        group
            .into_iter()
            .map(|(id, rect)| {
                let grown = match side {
                    Direction::Left => Rect::new(rect.x, rect.y, gone.right() - rect.x, rect.h),
                    Direction::Right => Rect::new(gone.x, rect.y, rect.right() - gone.x, rect.h),
                    Direction::Up => Rect::new(rect.x, rect.y, rect.w, gone.bottom() - rect.y),
                    Direction::Down => Rect::new(rect.x, gone.y, rect.w, rect.bottom() - gone.y),
                };
                (*id, grown)
            })
            .collect(),
    )
}

pub fn heirs(
    gone: &Rect,
    others: &[(u64, Rect)],
    partner: Option<u64>,
    gap: f64,
) -> Vec<(u64, Rect)> {
    Direction::ALL
        .iter()
        .filter_map(|side| heirs_on(gone, others, *side, gap))
        .min_by_key(|group| {
            let strangers = !group.iter().any(|(id, _)| Some(*id) == partner);
            (strangers, group.len())
        })
        .unwrap_or_default()
}

pub fn shove(
    area: &Rect,
    mine: &Rect,
    others: &[(u64, Rect)],
    direction: Direction,
    gap: f64,
    zoom: f64,
) -> (Rect, Vec<(u64, Rect)>) {
    let horizontal = direction.horizontal();
    let spans = |rect: &Rect| {
        if horizontal {
            rect.h >= area.h * SPANS
        } else {
            rect.w >= area.w * SPANS
        }
    };
    let long = if horizontal {
        mine.w >= area.w * LONG_SIDE
    } else {
        mine.h >= area.h * LONG_SIDE
    };
    let off_edge = match direction {
        Direction::Left => mine.x - area.x,
        Direction::Right => area.right() - mine.right(),
        Direction::Up => mine.y - area.y,
        Direction::Down => area.bottom() - mine.bottom(),
    };
    let settled = off_edge <= EDGE_MARGIN / zoom && spans(mine) && long;
    let (mine, rows) = if settled {
        (
            *mine,
            horizontal == others.iter().any(|(_, rect)| spans(rect)),
        )
    } else {
        let halves = halve_along(area, gap, !horizontal);
        let near = matches!(direction, Direction::Left | Direction::Up);
        (halves[usize::from(!near)], horizontal)
    };
    let rest = match direction {
        Direction::Left => Rect::new(
            mine.right() + gap,
            area.y,
            area.right() - mine.right() - gap,
            area.h,
        ),
        Direction::Right => Rect::new(area.x, area.y, mine.x - gap - area.x, area.h),
        Direction::Up => Rect::new(
            area.x,
            mine.bottom() + gap,
            area.w,
            area.bottom() - mine.bottom() - gap,
        ),
        Direction::Down => Rect::new(area.x, area.y, area.w, mine.y - gap - area.y),
    };
    let mut order: Vec<&(u64, Rect)> = others.iter().collect();
    order.sort_by(|a, b| {
        let (ca, cb) = (center(&a.1), center(&b.1));
        if rows {
            ca[1].total_cmp(&cb[1]).then(ca[0].total_cmp(&cb[0]))
        } else {
            ca[0].total_cmp(&cb[0]).then(ca[1].total_cmp(&cb[1]))
        }
    });
    if rest.w <= 0.0 || rest.h <= 0.0 {
        return (mine, Vec::new());
    }
    let cells = stack(&rest, order.len(), gap, rows);
    (
        mine,
        order
            .iter()
            .zip(cells)
            .map(|((id, _), cell)| (*id, cell))
            .collect(),
    )
}

fn halve_along(area: &Rect, gap: f64, rows: bool) -> [Rect; 2] {
    let halves = stack(area, 2, gap, rows);
    [halves[0], halves[1]]
}

pub fn reading_order(mut rects: Vec<(u64, Rect)>, columns: usize) -> Vec<u64> {
    rects.sort_by(|a, b| center(&a.1)[1].total_cmp(&center(&b.1)[1]));
    rects
        .chunks_mut(columns.max(1))
        .flat_map(|row| {
            row.sort_by(|a, b| center(&a.1)[0].total_cmp(&center(&b.1)[0]));
            row.iter().map(|(id, _)| *id).collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn far(w: f64, h: f64) -> Rect {
        Rect::new(5000.0, 5000.0, w, h)
    }

    #[test]
    fn a_free_spot_is_centered_when_nothing_is_inside_and_clears_what_is() {
        let area = Rect::new(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(
            free_spot(&area, &far(400.0, 200.0), &[], 10.0),
            Rect::new(300.0, 200.0, 400.0, 200.0)
        );
        let taken = [Rect::new(250.0, 150.0, 500.0, 300.0)];
        let spot = free_spot(&area, &far(200.0, 150.0), &taken, 10.0);
        assert!(inside(&area, &spot), "{spot:?}");
        assert!(apart(&spot, &taken[0], 10.0), "{spot:?}");
        assert_eq!((spot.w, spot.h), (200.0, 150.0), "the size is kept");
        let settled = Rect::new(800.0, 20.0, 150.0, 100.0);
        assert_eq!(
            free_spot(&area, &settled, &taken, 10.0),
            settled,
            "a window already in a free spot stays"
        );
    }

    #[test]
    fn a_window_too_big_shrinks_to_the_frame_and_a_full_frame_cascades() {
        let area = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let spot = free_spot(&area, &far(1400.0, 300.0), &[], 10.0);
        assert_eq!(spot, Rect::new(0.0, 150.0, 1000.0, 300.0));
        let full = [area];
        let first = free_spot(&area, &far(400.0, 200.0), &full, 10.0);
        assert_eq!(first, Rect::new(332.0, 232.0, 400.0, 200.0));
        let crowded = [area, area, area, area, area, area, area, area, area, area];
        let last = free_spot(&area, &far(400.0, 200.0), &crowded, 10.0);
        assert!(
            inside(&area, &last),
            "the cascade stays in the frame: {last:?}"
        );
    }

    #[test]
    fn the_nearest_free_spot_is_the_one_closest_to_the_point_it_aims_at() {
        let area = Rect::new(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(
            nearest_free(&area, [200.0, 100.0], &[], 10.0, [500.0, 300.0]),
            Some(Rect::new(400.0, 250.0, 200.0, 100.0)),
            "with nothing in the way it is centered on the point"
        );
        assert_eq!(
            nearest_free(&area, [200.0, 100.0], &[], 10.0, [20.0, 20.0]),
            Some(Rect::new(0.0, 0.0, 200.0, 100.0)),
            "near an edge it stays inside the area"
        );
        let taken = [Rect::new(300.0, 200.0, 300.0, 200.0)];
        assert_eq!(
            nearest_free(&area, [200.0, 100.0], &taken, 10.0, [580.0, 300.0]),
            Some(Rect::new(610.0, 250.0, 200.0, 100.0)),
            "a window under the point pushes it flush beside the nearer side"
        );
    }

    #[test]
    fn nothing_is_free_for_a_window_bigger_than_the_area() {
        let area = Rect::new(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(
            nearest_free(&area, [1200.0, 300.0], &[], 10.0, [500.0, 300.0]),
            None
        );
        assert_eq!(
            nearest_free(&area, [400.0, 300.0], &[area], 10.0, [500.0, 300.0]),
            None,
            "nor in an area that is already full"
        );
    }

    #[test]
    fn a_grid_fills_the_area_evenly_without_overlap() {
        let area = Rect::new(-800.0, -450.0, 1600.0, 900.0);
        for count in 1..=7 {
            let cells = grid(&area, count, 12.0);
            assert_eq!(cells.len(), count);
            for (i, a) in cells.iter().enumerate() {
                assert!(inside(&area, a), "{count}: {a:?}");
                for b in &cells[i + 1..] {
                    assert!(apart(a, b, 12.0), "{count}: {a:?} {b:?}");
                }
            }
        }
        assert_eq!(columns(&area, 2, 12.0), 2, "two sit side by side");
        assert_eq!(columns(&area, 4, 12.0), 2);
        assert_eq!(columns(&area, 5, 12.0), 3);
        let two = grid(&area, 2, 12.0);
        assert_eq!(two[0], Rect::new(-800.0, -450.0, 794.0, 900.0));
        assert_eq!(two[1].right(), area.right());
        assert_eq!(
            columns(&Rect::new(0.0, 0.0, 600.0, 1800.0), 3, 12.0),
            1,
            "a tall frame stacks"
        );
    }

    #[test]
    fn windows_take_cells_in_reading_order() {
        let at = |x: f64, y: f64| Rect::new(x, y, 100.0, 100.0);
        let windows = vec![
            (1, at(900.0, 0.0)),
            (2, at(0.0, 600.0)),
            (3, at(0.0, 20.0)),
            (4, at(800.0, 640.0)),
        ];
        assert_eq!(reading_order(windows, 2), vec![3, 1, 2, 4]);
    }

    #[test]
    fn a_window_is_in_a_frame_when_more_than_half_of_it_is() {
        let frame = Rect::new(0.0, 0.0, 1000.0, 800.0);
        assert!(majority(&frame, &Rect::new(-190.0, 100.0, 400.0, 300.0)));
        assert!(!majority(&frame, &Rect::new(-210.0, 100.0, 400.0, 300.0)));
        assert!(!majority(&frame, &Rect::new(2000.0, 0.0, 400.0, 300.0)));
    }

    #[test]
    fn halving_splits_the_longer_side_and_leaves_the_gap() {
        let [left, right] = halve(&Rect::new(0.0, 0.0, 1012.0, 600.0), 12.0);
        assert_eq!(left, Rect::new(0.0, 0.0, 500.0, 600.0));
        assert_eq!(right, Rect::new(512.0, 0.0, 500.0, 600.0));
        let [top, bottom] = halve(&Rect::new(0.0, 0.0, 500.0, 612.0), 12.0);
        assert_eq!(top, Rect::new(0.0, 0.0, 500.0, 300.0));
        assert_eq!(bottom, Rect::new(0.0, 312.0, 500.0, 300.0));
    }

    #[test]
    fn the_neighbors_that_span_a_closed_window_grow_into_it() {
        let left = Rect::new(0.0, 0.0, 500.0, 612.0);
        let top = Rect::new(512.0, 0.0, 500.0, 300.0);
        let bottom = Rect::new(512.0, 312.0, 500.0, 300.0);
        assert_eq!(
            heirs(&left, &[(2, top), (3, bottom)], None, 12.0),
            vec![
                (2, Rect::new(0.0, 0.0, 1012.0, 300.0)),
                (3, Rect::new(0.0, 312.0, 1012.0, 300.0))
            ]
        );
        assert_eq!(
            heirs(&top, &[(1, left), (3, bottom)], None, 12.0),
            vec![(3, Rect::new(512.0, 0.0, 500.0, 612.0))],
            "the left window is taller than the hole, so only the one below fits"
        );
        assert!(heirs(&top, &[(1, left)], None, 12.0).is_empty());
    }

    #[test]
    fn the_window_it_split_from_is_preferred_and_a_ragged_fit_still_counts() {
        let gone = Rect::new(0.0, 0.0, 500.0, 300.0);
        let right = Rect::new(512.0, 0.0, 500.0, 300.0);
        let below = Rect::new(0.0, 312.0, 500.0, 300.0);
        let others = [(2, right), (3, below)];
        assert_eq!(heirs(&gone, &others, None, 12.0)[0].0, 2);
        assert_eq!(
            heirs(&gone, &others, Some(3), 12.0),
            vec![(3, Rect::new(0.0, 0.0, 500.0, 612.0))]
        );
        let ragged = Rect::new(520.0, 6.0, 480.0, 290.0);
        assert_eq!(
            heirs(&gone, &[(2, ragged)], None, 12.0),
            vec![(2, Rect::new(0.0, 6.0, 1000.0, 290.0))]
        );
    }

    #[test]
    fn a_shove_takes_the_half_on_that_side_and_stacks_the_rest() {
        let area = Rect::new(0.0, 0.0, 1012.0, 612.0);
        let mine = Rect::new(300.0, 200.0, 300.0, 200.0);
        let others = [
            (2, Rect::new(700.0, 400.0, 200.0, 100.0)),
            (3, Rect::new(100.0, 10.0, 200.0, 100.0)),
        ];
        let (placed, rest) = shove(&area, &mine, &others, Direction::Left, 12.0, 1.0);
        assert_eq!(placed, Rect::new(0.0, 0.0, 500.0, 612.0));
        assert_eq!(
            rest,
            vec![
                (3, Rect::new(512.0, 0.0, 500.0, 300.0)),
                (2, Rect::new(512.0, 312.0, 500.0, 300.0))
            ]
        );
        let now = [(3, rest[0].1), (2, rest[1].1)];
        let (again, columns) = shove(&area, &placed, &now, Direction::Left, 12.0, 1.0);
        assert_eq!(again, placed, "a window already on that side stays");
        assert_eq!(
            columns,
            vec![
                (3, Rect::new(512.0, 0.0, 244.0, 612.0)),
                (2, Rect::new(768.0, 0.0, 244.0, 612.0))
            ],
            "and the rest flips between rows and columns"
        );
        let (down, _) = shove(&area, &placed, &now, Direction::Down, 12.0, 1.0);
        assert_eq!(down, Rect::new(0.0, 312.0, 1012.0, 300.0));
    }
}
