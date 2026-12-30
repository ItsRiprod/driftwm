use serde::{Deserialize, Serialize};

use crate::model::{Point, Rect};

const CASCADE: f64 = 32.0;
const SLACK: f64 = 24.0;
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

    fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }

    fn outward(self) -> f64 {
        match self {
            Self::Left | Self::Up => -1.0,
            Self::Right | Self::Down => 1.0,
        }
    }

    fn axis(self) -> usize {
        usize::from(!self.horizontal())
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

fn borders(rect: &Rect, other: &Rect, side: Direction, gap: f64) -> bool {
    let distance = match side {
        Direction::Left => rect.x - other.right(),
        Direction::Right => other.x - rect.right(),
        Direction::Up => rect.y - other.bottom(),
        Direction::Down => other.y - rect.bottom(),
    };
    (-SLACK..=gap + SLACK).contains(&distance)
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
            let (from, to) = span(rect, horizontal);
            borders(gone, rect, side, gap) && from >= start - SLACK && to <= end + SLACK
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

pub fn neighbor_on(
    rect: &Rect,
    others: &[(u64, Rect)],
    side: Direction,
    gap: f64,
) -> Option<(u64, Rect)> {
    let horizontal = side.horizontal();
    let (start, end) = span(rect, horizontal);
    let shared = |other: &Rect| {
        let (from, to) = span(other, horizontal);
        to.min(end) - from.max(start)
    };
    others
        .iter()
        .filter(|(_, other)| borders(rect, other, side, gap) && shared(other) > 0.0)
        .max_by(|a, b| shared(&a.1).total_cmp(&shared(&b.1)).then(b.0.cmp(&a.0)))
        .copied()
}

pub fn tidy(area: &Rect, rects: &[Rect]) -> bool {
    rects.iter().enumerate().all(|(i, rect)| {
        inside(area, rect) && rects[i + 1..].iter().all(|other| apart(rect, other, 0.0))
    })
}

fn remap_span(
    (start, end): (f64, f64),
    (from, to): (f64, f64),
    (onto, until): (f64, f64),
    gap: f64,
) -> (f64, f64) {
    let scale = (until - onto + gap) / (to - from + gap);
    let at = |c: f64| onto + (c - from) * scale;
    (at(start).round(), (at(end + gap) - gap).round())
}

pub fn remap(rect: &Rect, from: &Rect, to: &Rect, gap: f64) -> Rect {
    let (x, right) = remap_span(
        (rect.x, rect.right()),
        (from.x, from.right()),
        (to.x, to.right()),
        gap,
    );
    let (y, bottom) = remap_span(
        (rect.y, rect.bottom()),
        (from.y, from.bottom()),
        (to.y, to.bottom()),
        gap,
    );
    Rect::new(x, y, right - x, bottom - y)
}

pub fn halve_toward(rect: &Rect, gap: f64, side: Direction) -> [Rect; 2] {
    let [first, second] = halve_along(rect, gap, !side.horizontal());
    if side.outward() < 0.0 {
        [second, first]
    } else {
        [first, second]
    }
}

pub fn nearest_side(rect: &Rect, at: Point) -> Direction {
    let distance = |side: Direction| (edge(rect, side) - at[side.axis()]).abs();
    Direction::ALL
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap_or(Direction::Right)
}

pub fn slot_in(
    area: &Rect,
    window: &Rect,
    others: &[(u64, Rect)],
    side: Direction,
    partner: Option<u64>,
    gap: f64,
) -> (Rect, Vec<(u64, Rect)>) {
    let whole = Rect::new(
        area.x.round(),
        area.y.round(),
        area.w.floor(),
        area.h.floor(),
    );
    let count = if others.len() == 1 { 2 } else { 3 };
    let mut cells = stack(&whole, count, gap, !side.horizontal());
    let slot = if side.outward() < 0.0 {
        cells.remove(0)
    } else {
        cells.remove(count - 1)
    };
    let rest = cells[0].union(&cells[cells.len() - 1]);
    let placed: Vec<Rect> = others.iter().map(|(_, rect)| *rect).collect();
    if tidy(&rest, &placed) {
        return (slot, others.to_vec());
    }
    let mut laid = others.to_vec();
    let mut rects: Vec<Rect> = laid.iter().map(|(_, rect)| *rect).collect();
    rects.push(*window);
    if tidy(&whole, &rects) {
        for (id, grown) in heirs(window, others, partner, gap) {
            if let Some(entry) = laid.iter_mut().find(|(other, _)| *other == id) {
                entry.1 = grown;
            }
        }
    }
    let rects: Vec<Rect> = laid.iter().map(|(_, rect)| *rect).collect();
    if tidy(&whole, &rects) {
        let mapped = laid
            .into_iter()
            .map(|(id, rect)| (id, remap(&rect, &whole, &rest, gap)))
            .collect();
        return (slot, mapped);
    }
    let columns = columns(&rest, laid.len(), gap);
    let order = reading_order(laid, columns);
    (
        slot,
        order
            .into_iter()
            .zip(grid(&rest, rects.len(), gap))
            .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub id: u64,
    pub rect: Rect,
    pub min: [f64; 2],
    pub max: [f64; 2],
}

fn edge(rect: &Rect, side: Direction) -> f64 {
    match side {
        Direction::Left => rect.x,
        Direction::Right => rect.right(),
        Direction::Up => rect.y,
        Direction::Down => rect.bottom(),
    }
}

fn move_edge(rect: &mut Rect, side: Direction, by: f64) {
    match side {
        Direction::Left => {
            rect.x += by;
            rect.w -= by;
        }
        Direction::Right => rect.w += by,
        Direction::Up => {
            rect.y += by;
            rect.h -= by;
        }
        Direction::Down => rect.h += by,
    }
}

fn length(rect: &Rect, axis: usize) -> f64 {
    if axis == 0 { rect.w } else { rect.h }
}

fn meets(rect: &Rect, other: &Rect, side: Direction, gap: f64) -> bool {
    let horizontal = side.horizontal();
    let (start, end) = span(rect, horizontal);
    let (from, to) = span(other, horizontal);
    borders(rect, other, side, gap) && to.min(end) - from.max(start) > 0.0
}

fn line(rect: &Rect, others: &[Tile], side: Direction, gap: f64) -> (Vec<usize>, Vec<usize>) {
    let mut near: Vec<usize> = Vec::new();
    let mut far: Vec<usize> = Vec::new();
    let mut grown = true;
    while grown {
        grown = false;
        for (i, tile) in others.iter().enumerate() {
            if near.contains(&i) || far.contains(&i) {
                continue;
            }
            let mut behind = std::iter::once(rect).chain(near.iter().map(|&n| &others[n].rect));
            if behind.any(|r| meets(r, &tile.rect, side, gap)) {
                far.push(i);
                grown = true;
            } else if far
                .iter()
                .any(|&f| meets(&others[f].rect, &tile.rect, side.opposite(), gap))
            {
                near.push(i);
                grown = true;
            }
        }
    }
    (near, far)
}

fn room(others: &[Tile], (near, far): &(Vec<usize>, Vec<usize>), side: Direction) -> (f64, f64) {
    let axis = side.axis();
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for &i in near {
        let size = length(&others[i].rect, axis);
        low = low.max(others[i].min[axis] - size);
        high = high.min(others[i].max[axis] - size);
    }
    for &i in far {
        let size = length(&others[i].rect, axis);
        low = low.max(size - others[i].max[axis]);
        high = high.min(size - others[i].min[axis]);
    }
    (low.min(0.0), high.max(0.0))
}

pub fn shared_edges(
    rect: &Rect,
    others: &[Tile],
    sides: &[Direction],
    gap: f64,
) -> Vec<(u64, Vec<Direction>)> {
    let mut edges: Vec<(u64, Vec<Direction>)> = Vec::new();
    for &side in sides {
        let (near, far) = line(rect, others, side, gap);
        let moving = near
            .into_iter()
            .map(|i| (i, side))
            .chain(far.into_iter().map(|i| (i, side.opposite())));
        for (i, moved) in moving {
            match edges.iter_mut().find(|(id, _)| *id == others[i].id) {
                Some((_, sides)) => sides.push(moved),
                None => edges.push((others[i].id, vec![moved])),
            }
        }
    }
    edges
}

pub fn resize_shared(
    start: &Rect,
    want: &Rect,
    others: &[Tile],
    gap: f64,
) -> (Rect, Vec<(u64, Rect)>) {
    let growth = |side: Direction| (edge(want, side) - edge(start, side)) * side.outward();
    let mut got = *start;
    let mut rects: Vec<Rect> = others.iter().map(|tile| tile.rect).collect();
    for sides in [
        [Direction::Left, Direction::Right],
        [Direction::Up, Direction::Down],
    ] {
        let wanted = sides.map(growth);
        let lines = [0, 1].map(|i| {
            if wanted[i] == 0.0 {
                Default::default()
            } else {
                line(start, others, sides[i], gap)
            }
        });
        let rooms = [0, 1].map(|i| room(others, &lines[i], sides[i]));
        let mut given = [0, 1].map(|i| wanted[i].clamp(rooms[i].0, rooms[i].1));
        if wanted[0] != 0.0 && wanted[1] != 0.0 && wanted[0].signum() == wanted[1].signum() {
            let mut left = wanted[0] + wanted[1] - given[0] - given[1];
            for i in [1, 0] {
                let more = (given[i] + left).clamp(rooms[i].0, rooms[i].1);
                left -= more - given[i];
                given[i] = more;
            }
        }
        for (i, side) in sides.into_iter().enumerate() {
            if given[i] == 0.0 {
                continue;
            }
            let by = given[i] * side.outward();
            move_edge(&mut got, side, by);
            let (near, far) = &lines[i];
            for &n in near {
                move_edge(&mut rects[n], side, by);
            }
            for &f in far {
                move_edge(&mut rects[f], side.opposite(), by);
            }
        }
    }
    let moves = others
        .iter()
        .zip(rects)
        .filter(|(tile, rect)| tile.rect != *rect)
        .map(|(tile, rect)| (tile.id, rect))
        .collect();
    (got, moves)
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

    fn tile(id: u64, rect: Rect) -> Tile {
        Tile {
            id,
            rect,
            min: [1.0, 1.0],
            max: [f64::INFINITY, f64::INFINITY],
        }
    }

    #[test]
    fn a_moved_shared_edge_takes_every_window_along_the_line_and_stops_at_the_limits() {
        let top = Rect::new(0.0, 0.0, 500.0, 300.0);
        let bottom = tile(2, Rect::new(0.0, 312.0, 500.0, 300.0));
        let right = tile(3, Rect::new(512.0, 0.0, 500.0, 612.0));
        let wider = Rect::new(0.0, 0.0, 600.0, 300.0);
        let (got, moves) = resize_shared(&top, &wider, &[bottom, right], 12.0);
        assert_eq!(got, wider);
        assert_eq!(
            moves,
            vec![
                (2, Rect::new(0.0, 312.0, 600.0, 300.0)),
                (3, Rect::new(612.0, 0.0, 400.0, 612.0))
            ]
        );
        assert_eq!(
            shared_edges(&top, &[bottom, right], &Direction::ALL, 12.0),
            vec![
                (2, vec![Direction::Right, Direction::Up]),
                (3, vec![Direction::Left])
            ]
        );
        assert_eq!(
            shared_edges(&top, &[bottom, right], &[Direction::Right], 12.0),
            vec![(2, vec![Direction::Right]), (3, vec![Direction::Left])],
            "only the edges the resize moves"
        );

        let held = Tile {
            min: [450.0, 1.0],
            ..right
        };
        let (got, _) = resize_shared(&top, &wider, &[bottom, held], 12.0);
        assert_eq!(got.w, 550.0, "the neighbor's minimum stops the edge");
        let (got, moves) = resize_shared(
            &top,
            &Rect::new(-50.0, 0.0, 550.0, 300.0),
            &[bottom, right],
            12.0,
        );
        assert_eq!(
            got,
            Rect::new(-50.0, 0.0, 550.0, 300.0),
            "an edge with no neighbor moves past the frame"
        );
        assert!(moves.is_empty());
        let (got, moves) = resize_shared(
            &top,
            &Rect::new(40.0, 0.0, 460.0, 300.0),
            &[bottom, right],
            12.0,
        );
        assert_eq!(got.x, 40.0, "and inward");
        assert!(moves.is_empty());
        let (got, moves) = resize_shared(
            &top,
            &Rect::new(0.0, 0.0, 1100.0, 300.0),
            &[bottom, right],
            12.0,
        );
        assert_eq!(
            got.w, 999.0,
            "past the frame a shared edge still stops only at the neighbor's minimum"
        );
        assert_eq!(moves[1], (3, Rect::new(1011.0, 0.0, 1.0, 612.0)));
    }

    #[test]
    fn a_tidy_layout_lies_inside_the_area_without_overlap() {
        let area = Rect::new(0.0, 0.0, 1012.0, 612.0);
        let left = Rect::new(0.0, 0.0, 500.0, 612.0);
        let right = Rect::new(512.0, 0.0, 500.0, 612.0);
        assert!(tidy(&area, &[left, right]));
        assert!(!tidy(&area, &[left, Rect::new(400.0, 0.0, 500.0, 612.0)]));
        assert!(!tidy(&area, &[Rect::new(600.0, 0.0, 500.0, 612.0)]));
    }

    #[test]
    fn a_remap_scales_the_layout_and_keeps_the_gap() {
        let from = Rect::new(0.0, 0.0, 1012.0, 612.0);
        let to = Rect::new(100.0, 0.0, 2012.0, 612.0);
        assert_eq!(
            remap(&Rect::new(0.0, 0.0, 500.0, 612.0), &from, &to, 12.0),
            Rect::new(100.0, 0.0, 1000.0, 612.0)
        );
        assert_eq!(
            remap(&Rect::new(512.0, 0.0, 500.0, 612.0), &from, &to, 12.0),
            Rect::new(1112.0, 0.0, 1000.0, 612.0)
        );
    }

    #[test]
    fn halving_toward_a_side_gives_the_new_half_on_that_side() {
        let rect = Rect::new(0.0, 0.0, 1012.0, 612.0);
        let [keep, new] = halve_toward(&rect, 12.0, Direction::Left);
        assert_eq!(new, Rect::new(0.0, 0.0, 500.0, 612.0));
        assert_eq!(keep, Rect::new(512.0, 0.0, 500.0, 612.0));
        let [keep, new] = halve_toward(&rect, 12.0, Direction::Down);
        assert_eq!(keep, Rect::new(0.0, 0.0, 1012.0, 300.0));
        assert_eq!(new, Rect::new(0.0, 312.0, 1012.0, 300.0));
        assert_eq!(nearest_side(&rect, [900.0, 300.0]), Direction::Right);
        assert_eq!(nearest_side(&rect, [500.0, 20.0]), Direction::Up);
    }

    #[test]
    fn a_window_slotted_in_takes_the_side_and_the_others_keep_their_arrangement() {
        let area = Rect::new(0.0, 0.0, 1012.0, 612.0);
        let top = Rect::new(0.0, 0.0, 1012.0, 300.0);
        let bottom = Rect::new(0.0, 312.0, 1012.0, 300.0);
        assert_eq!(
            slot_in(&area, &top, &[(2, bottom)], Direction::Left, Some(2), 12.0),
            (
                Rect::new(0.0, 0.0, 500.0, 612.0),
                vec![(2, Rect::new(512.0, 0.0, 500.0, 612.0))]
            ),
            "a stacked pair ends side by side"
        );

        let a = Rect::new(0.0, 0.0, 500.0, 300.0);
        let c = Rect::new(0.0, 312.0, 500.0, 300.0);
        let b = Rect::new(512.0, 0.0, 500.0, 612.0);
        let (slot, laid) = slot_in(&area, &b, &[(1, a), (3, c)], Direction::Up, None, 12.0);
        assert_eq!(
            slot,
            Rect::new(0.0, 0.0, 1012.0, 196.0),
            "a third with more"
        );
        assert_eq!(
            laid,
            vec![
                (1, Rect::new(0.0, 208.0, 1012.0, 196.0)),
                (3, Rect::new(0.0, 416.0, 1012.0, 196.0))
            ],
            "the hole reflows, then the rest is mapped below"
        );

        let loose = Rect::new(300.0, 200.0, 400.0, 300.0);
        let left = Rect::new(0.0, 0.0, 500.0, 612.0);
        let right = Rect::new(512.0, 0.0, 500.0, 612.0);
        let (slot, laid) = slot_in(
            &area,
            &loose,
            &[(1, left), (2, right)],
            Direction::Right,
            None,
            12.0,
        );
        assert_eq!(slot, Rect::new(683.0, 0.0, 329.0, 612.0));
        assert_eq!(
            laid,
            vec![
                (1, Rect::new(0.0, 0.0, 330.0, 612.0)),
                (2, Rect::new(342.0, 0.0, 329.0, 612.0))
            ],
            "a loose window leaves no hole to reflow"
        );

        let piled = Rect::new(100.0, 100.0, 500.0, 400.0);
        let (_, laid) = slot_in(
            &area,
            &left,
            &[(2, right), (3, piled)],
            Direction::Left,
            None,
            12.0,
        );
        assert_eq!(
            laid,
            vec![
                (3, Rect::new(341.0, 0.0, 671.0, 300.0)),
                (2, Rect::new(341.0, 312.0, 671.0, 300.0))
            ],
            "windows that overlap are tiled the way frame tile does"
        );

        let (slot, laid) = slot_in(
            &area,
            &loose,
            &[(1, left), (2, right)],
            Direction::Right,
            None,
            12.0,
        );
        let (again, kept) = slot_in(&area, &slot, &laid, Direction::Right, None, 12.0);
        assert_eq!(
            (again, kept),
            (slot, laid),
            "a second press changes nothing"
        );
    }

    #[test]
    fn the_neighbor_on_a_side_is_the_one_sharing_the_longest_edge() {
        let window = Rect::new(0.0, 0.0, 500.0, 612.0);
        let short = Rect::new(512.0, 0.0, 500.0, 200.0);
        let long = Rect::new(512.0, 212.0, 500.0, 400.0);
        let others = [(2, short), (3, long)];
        assert_eq!(
            neighbor_on(&window, &others, Direction::Right, 12.0),
            Some((3, long))
        );
        assert_eq!(neighbor_on(&window, &others, Direction::Left, 12.0), None);
        assert_eq!(
            neighbor_on(&short, &[(1, window), (3, long)], Direction::Down, 12.0),
            Some((3, long))
        );
        let corner = Rect::new(512.0, 624.0, 500.0, 300.0);
        assert_eq!(
            neighbor_on(&window, &[(4, corner)], Direction::Right, 12.0),
            None,
            "a window touching only a corner is no neighbor"
        );
    }
}
