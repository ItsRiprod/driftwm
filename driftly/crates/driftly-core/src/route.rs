use std::collections::HashMap;

use crate::model::{Id, Point, Rect, Route};

pub const GAP: f64 = 4.0;
pub const CLEARANCE: f64 = 8.0;
pub const ELBOW_RADIUS: f64 = 10.0;
const CORNER_STEPS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Window(u64),
    Item(Id),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum End {
    Point(Point),
    Rect { rect: Rect, target: Target },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub from: End,
    pub to: End,
    pub route: Route,
    pub avoid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    pub rect: Rect,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Routed {
    pub corners: Vec<Point>,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelSite {
    pub at: Point,
    pub room: f64,
    pub horizontal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Direct,
    Hvh,
    Vhv,
    Hv,
    Vh,
    Around {
        across: bool,
        lane: f64,
        enter: f64,
        exit: f64,
    },
}

struct SharedEnd {
    plan: usize,
    slot: usize,
    along: f64,
}

impl End {
    fn center(&self) -> Point {
        match self {
            End::Point(p) => *p,
            End::Rect { rect, .. } => [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0],
        }
    }

    fn half(&self) -> Point {
        match self {
            End::Point(_) => [0.0, 0.0],
            End::Rect { rect, .. } => [rect.w / 2.0, rect.h / 2.0],
        }
    }

    fn target(&self) -> Option<Target> {
        match self {
            End::Point(_) => None,
            End::Rect { target, .. } => Some(*target),
        }
    }

    fn slot(&self, side: Side, fraction: f64) -> Point {
        match self {
            End::Point(p) => *p,
            End::Rect { rect, .. } => match side {
                Side::Left => [rect.x - GAP, rect.y + rect.h * fraction],
                Side::Right => [rect.right() + GAP, rect.y + rect.h * fraction],
                Side::Top => [rect.x + rect.w * fraction, rect.y - GAP],
                Side::Bottom => [rect.x + rect.w * fraction, rect.bottom() + GAP],
            },
        }
    }
}

fn horizontal_dominates(plan: &Plan) -> bool {
    let (a, b) = (plan.from.center(), plan.to.center());
    let (ha, hb) = (plan.from.half(), plan.to.half());
    (b[0] - a[0]).abs() - ha[0] - hb[0] >= (b[1] - a[1]).abs() - ha[1] - hb[1]
}

fn sides(kind: Kind, plan: &Plan) -> (Side, Side) {
    let (a, b) = (plan.from.center(), plan.to.center());
    let across = if b[0] >= a[0] {
        (Side::Right, Side::Left)
    } else {
        (Side::Left, Side::Right)
    };
    let down = if b[1] >= a[1] {
        (Side::Bottom, Side::Top)
    } else {
        (Side::Top, Side::Bottom)
    };
    match kind {
        Kind::Direct if horizontal_dominates(plan) => across,
        Kind::Direct => down,
        Kind::Hvh | Kind::Around { across: true, .. } => across,
        Kind::Vhv | Kind::Around { across: false, .. } => down,
        Kind::Hv => (across.0, down.1),
        Kind::Vh => (down.0, across.1),
    }
}

fn tidy(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if out.last().is_some_and(|last| *last == p) {
            continue;
        }
        if let [.., a, b] = out[..]
            && ((b[0] - a[0]) * (p[1] - b[1]) - (b[1] - a[1]) * (p[0] - b[0])).abs() < 1e-9
            && (b[0] - a[0]) * (p[0] - b[0]) + (b[1] - a[1]) * (p[1] - b[1]) >= 0.0
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

fn corners(kind: Kind, p: Point, q: Point) -> Vec<Point> {
    tidy(match kind {
        Kind::Direct => vec![p, q],
        Kind::Hvh => {
            let middle = (p[0] + q[0]) / 2.0;
            vec![p, [middle, p[1]], [middle, q[1]], q]
        }
        Kind::Vhv => {
            let middle = (p[1] + q[1]) / 2.0;
            vec![p, [p[0], middle], [q[0], middle], q]
        }
        Kind::Hv => vec![p, [q[0], p[1]], q],
        Kind::Vh => vec![p, [p[0], q[1]], q],
        Kind::Around {
            across: true,
            lane,
            enter,
            exit,
        } => vec![
            p,
            [enter, p[1]],
            [enter, lane],
            [exit, lane],
            [exit, q[1]],
            q,
        ],
        Kind::Around {
            across: false,
            lane,
            enter,
            exit,
        } => vec![
            p,
            [p[0], enter],
            [lane, enter],
            [lane, exit],
            [q[0], exit],
            q,
        ],
    })
}

fn segment_hits_rect(a: Point, b: Point, rect: &Rect) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    for (delta, start, low, high) in [
        (dx, a[0], rect.x, rect.right()),
        (dy, a[1], rect.y, rect.bottom()),
    ] {
        if delta.abs() < 1e-12 {
            if start < low || start > high {
                return false;
            }
            continue;
        }
        let (t0, t1) = ((low - start) / delta, (high - start) / delta);
        enter = enter.max(t0.min(t1));
        leave = leave.min(t0.max(t1));
        if enter > leave {
            return false;
        }
    }
    true
}

fn crossings(corners: &[Point], plan: &Plan, obstacles: &[Obstacle]) -> usize {
    let own = [plan.from, plan.to];
    let own_targets = [plan.from.target(), plan.to.target()];
    let mut blocked: Vec<Rect> = own
        .iter()
        .filter_map(|end| match end {
            End::Rect { rect, .. } if rect.w > 2.0 && rect.h > 2.0 => {
                Some(rect.inflate(-1.0, -1.0))
            }
            _ => None,
        })
        .collect();
    if plan.avoid {
        blocked.extend(
            obstacles
                .iter()
                .filter(|obstacle| !own_targets.contains(&Some(obstacle.target)))
                .map(|obstacle| obstacle.rect.inflate(CLEARANCE, CLEARANCE)),
        );
    }
    corners
        .windows(2)
        .map(|pair| {
            blocked
                .iter()
                .filter(|rect| segment_hits_rect(pair[0], pair[1], rect))
                .count()
        })
        .sum()
}

fn detours(plan: &Plan, obstacles: &[Obstacle]) -> Vec<Kind> {
    let across = horizontal_dominates(plan);
    let (a, b) = (plan.from.center(), plan.to.center());
    let own = [plan.from.target(), plan.to.target()];
    let room = CLEARANCE + ELBOW_RADIUS;
    let mut kinds = Vec::new();
    for obstacle in obstacles {
        if own.contains(&Some(obstacle.target))
            || !segment_hits_rect(a, b, &obstacle.rect.inflate(CLEARANCE, CLEARANCE))
        {
            continue;
        }
        let rect = obstacle.rect.inflate(room, room);
        let (low, high, lanes) = if across {
            (rect.x, rect.right(), [rect.y, rect.bottom()])
        } else {
            (rect.y, rect.bottom(), [rect.x, rect.right()])
        };
        let forward = if across { b[0] >= a[0] } else { b[1] >= a[1] };
        let (enter, exit) = if forward { (low, high) } else { (high, low) };
        for lane in lanes {
            kinds.push(Kind::Around {
                across,
                lane,
                enter,
                exit,
            });
        }
    }
    kinds
}

fn candidates(plan: &Plan, obstacles: &[Obstacle]) -> Vec<Kind> {
    let elbows = if horizontal_dominates(plan) {
        [Kind::Hvh, Kind::Hv, Kind::Vh, Kind::Vhv]
    } else {
        [Kind::Vhv, Kind::Vh, Kind::Hv, Kind::Hvh]
    };
    let direct = (plan.route == Route::Straight).then_some(Kind::Direct);
    let detours = if plan.avoid {
        detours(plan, obstacles)
    } else {
        Vec::new()
    };
    direct.into_iter().chain(elbows).chain(detours).collect()
}

fn choose(plan: &Plan, obstacles: &[Obstacle]) -> Kind {
    let mut best = (usize::MAX, f64::INFINITY, Kind::Direct);
    for kind in candidates(plan, obstacles) {
        let (from_side, to_side) = sides(kind, plan);
        let path = corners(
            kind,
            plan.from.slot(from_side, 0.5),
            plan.to.slot(to_side, 0.5),
        );
        let count = crossings(&path, plan, obstacles);
        if count == 0 && !matches!(kind, Kind::Around { .. }) {
            return kind;
        }
        let reach = length(&path);
        if (count, reach) < (best.0, best.1) {
            best = (count, reach, kind);
        }
    }
    best.2
}

fn rounded(corners: &[Point], radius: f64) -> Vec<Point> {
    if corners.len() < 3 {
        return corners.to_vec();
    }
    let mut out = vec![corners[0]];
    for triple in corners.windows(3) {
        let [before, corner, after] = [triple[0], triple[1], triple[2]];
        let toward = |other: Point| {
            let (dx, dy) = (other[0] - corner[0], other[1] - corner[1]);
            let length = dx.hypot(dy);
            let reach = radius.min(length / 2.0);
            if length > 0.0 {
                [
                    corner[0] + dx / length * reach,
                    corner[1] + dy / length * reach,
                ]
            } else {
                corner
            }
        };
        let (start, end) = (toward(before), toward(after));
        for step in 0..=CORNER_STEPS {
            let t = step as f64 / CORNER_STEPS as f64;
            let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            out.push([
                u * start[0] + v * corner[0] + w * end[0],
                u * start[1] + v * corner[1] + w * end[1],
            ]);
        }
    }
    out.push(corners[corners.len() - 1]);
    tidy(out)
}

pub fn route_all(plans: &[Plan], obstacles: &[Obstacle]) -> Vec<Routed> {
    let chosen: Vec<(Kind, Side, Side)> = plans
        .iter()
        .map(|plan| {
            let kind = choose(plan, obstacles);
            let (from_side, to_side) = sides(kind, plan);
            (kind, from_side, to_side)
        })
        .collect();
    let mut shared: HashMap<(Target, Side), Vec<SharedEnd>> = HashMap::new();
    for (index, (plan, (_, from_side, to_side))) in plans.iter().zip(&chosen).enumerate() {
        for (end, other, side, is_from) in [
            (plan.from, plan.to, *from_side, true),
            (plan.to, plan.from, *to_side, false),
        ] {
            let Some(target) = end.target() else {
                continue;
            };
            let along = match side {
                Side::Left | Side::Right => other.center()[1],
                Side::Top | Side::Bottom => other.center()[0],
            };
            shared.entry((target, side)).or_default().push(SharedEnd {
                plan: index,
                slot: usize::from(!is_from),
                along,
            });
        }
    }
    let mut fractions = vec![[0.5f64; 2]; plans.len()];
    for ends in shared.values_mut() {
        ends.sort_by(|a, b| a.along.total_cmp(&b.along).then(a.plan.cmp(&b.plan)));
        let count = ends.len() as f64;
        for (order, end) in ends.iter().enumerate() {
            fractions[end.plan][end.slot] = (order as f64 + 1.0) / (count + 1.0);
        }
    }
    plans
        .iter()
        .zip(&chosen)
        .zip(&fractions)
        .map(|((plan, (kind, from_side, to_side)), fraction)| {
            let corners = corners(
                *kind,
                plan.from.slot(*from_side, fraction[0]),
                plan.to.slot(*to_side, fraction[1]),
            );
            let points = match plan.route {
                _ if *kind == Kind::Direct => corners.clone(),
                Route::Curve => rounded(&corners, f64::INFINITY),
                Route::Straight | Route::Elbow => rounded(&corners, ELBOW_RADIUS),
            };
            Routed { corners, points }
        })
        .collect()
}

pub fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
        .sum()
}

fn point_at(points: &[Point], distance: f64) -> Point {
    let mut left = distance.max(0.0);
    for pair in points.windows(2) {
        let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
        let step = dx.hypot(dy);
        if left <= step && step > 0.0 {
            return [pair[0][0] + dx * left / step, pair[0][1] + dy * left / step];
        }
        left -= step;
    }
    points.last().copied().unwrap_or([0.0, 0.0])
}

pub fn trimmed(points: &[Point], start: f64, end: f64) -> Vec<Point> {
    let total = length(points);
    if points.len() < 2 || start + end >= total {
        return points.to_vec();
    }
    let mut out = vec![point_at(points, start)];
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        travelled += (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
        if travelled > start && travelled < total - end {
            out.push(pair[1]);
        }
    }
    out.push(point_at(points, total - end));
    tidy(out)
}

pub fn head(points: &[Point], at_end: bool, size: f64) -> Option<[Point; 3]> {
    let total = length(points);
    if total <= 0.0 {
        return None;
    }
    let (tip, back) = if at_end {
        (
            point_at(points, total),
            point_at(points, (total - size).max(0.0)),
        )
    } else {
        (point_at(points, 0.0), point_at(points, size.min(total)))
    };
    let (dx, dy) = (tip[0] - back[0], tip[1] - back[1]);
    let reach = dx.hypot(dy);
    if reach <= 0.0 {
        return None;
    }
    let (ux, uy) = (dx / reach, dy / reach);
    let (base, half) = ([tip[0] - ux * size, tip[1] - uy * size], size * 0.45);
    Some([
        tip,
        [base[0] - uy * half, base[1] + ux * half],
        [base[0] + uy * half, base[1] - ux * half],
    ])
}

pub fn label_site(routed: &Routed, covered: &[Rect]) -> LabelSite {
    let open = |p: Point| !covered.iter().any(|rect| rect.contains(p));
    let middle = point_at(&routed.points, length(&routed.points) / 2.0);
    if routed.corners.len() < 3 {
        return LabelSite {
            at: middle,
            room: length(&routed.points),
            horizontal: false,
        };
    }
    let mut spans: Vec<(f64, Point, bool)> = routed
        .corners
        .windows(2)
        .map(|pair| {
            let (dx, dy) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            (
                dx.hypot(dy),
                [
                    (pair[0][0] + pair[1][0]) / 2.0,
                    (pair[0][1] + pair[1][1]) / 2.0,
                ],
                dx.abs() > dy.abs(),
            )
        })
        .collect();
    spans.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (room, at, horizontal) = spans
        .iter()
        .find(|span| open(span.1))
        .copied()
        .unwrap_or(spans[0]);
    LabelSite {
        at,
        room,
        horizontal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, x: f64, y: f64) -> End {
        End::Rect {
            rect: Rect::new(x, y, 100.0, 100.0),
            target: Target::Window(id),
        }
    }

    fn plan(from: End, to: End, route: Route) -> Plan {
        Plan {
            from,
            to,
            route,
            avoid: true,
        }
    }

    fn one(plan: Plan, obstacles: &[Obstacle]) -> Routed {
        route_all(&[plan], obstacles).remove(0)
    }

    #[test]
    fn a_straight_arrow_joins_the_facing_sides() {
        let routed = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 0.0), Route::Straight),
            &[],
        );
        assert_eq!(routed.points, vec![[104.0, 50.0], [296.0, 50.0]]);
        let down = one(
            plan(window(1, 0.0, 0.0), window(2, 20.0, 400.0), Route::Straight),
            &[],
        );
        assert_eq!(down.points, vec![[50.0, 104.0], [70.0, 396.0]]);
    }

    #[test]
    fn an_elbow_leaves_and_arrives_square_with_rounded_corners() {
        let routed = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 200.0), Route::Elbow),
            &[],
        );
        assert_eq!(
            routed.corners,
            vec![[104.0, 50.0], [200.0, 50.0], [200.0, 250.0], [296.0, 250.0]]
        );
        assert_eq!(routed.points.first(), Some(&[104.0, 50.0]));
        assert_eq!(routed.points.last(), Some(&[296.0, 250.0]));
        assert!(routed.points.len() > routed.corners.len());
        assert!(
            !routed.points.contains(&[200.0, 50.0]),
            "the corner itself is cut"
        );
        let stacked = one(
            plan(window(1, 0.0, 0.0), window(2, 40.0, 400.0), Route::Elbow),
            &[],
        );
        assert_eq!(
            stacked.corners,
            vec![[50.0, 104.0], [50.0, 250.0], [90.0, 250.0], [90.0, 396.0]]
        );
    }

    #[test]
    fn aligned_ends_make_an_elbow_a_straight_line() {
        let routed = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 0.0), Route::Elbow),
            &[],
        );
        assert_eq!(routed.points, vec![[104.0, 50.0], [296.0, 50.0]]);
    }

    #[test]
    fn a_curve_is_the_same_path_fully_rounded() {
        let elbow = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 200.0), Route::Elbow),
            &[],
        );
        let curve = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 200.0), Route::Curve),
            &[],
        );
        assert_eq!(curve.corners, elbow.corners);
        assert!(length(&curve.points) < length(&elbow.points));
    }

    #[test]
    fn a_window_in_the_way_is_routed_around() {
        let blocker = Obstacle {
            rect: Rect::new(200.0, 100.0, 100.0, 100.0),
            target: Target::Window(9),
        };
        let direct = plan(
            window(1, 0.0, 0.0),
            window(2, 400.0, 200.0),
            Route::Straight,
        );
        assert_eq!(one(direct, &[]).corners.len(), 2);
        let routed = one(direct, &[blocker]);
        assert_eq!(
            routed.corners,
            vec![[104.0, 50.0], [450.0, 50.0], [450.0, 196.0]]
        );
        let ignoring = Plan {
            avoid: false,
            ..direct
        };
        assert_eq!(one(ignoring, &[blocker]).corners.len(), 2);
    }

    #[test]
    fn an_arrow_goes_around_a_window_that_blocks_every_simple_path() {
        let blocker = Obstacle {
            rect: Rect::new(250.0, -50.0, 100.0, 200.0),
            target: Target::Window(9),
        };
        let direct = plan(window(1, 0.0, 0.0), window(2, 500.0, 0.0), Route::Straight);
        let routed = one(direct, &[blocker]);
        assert_eq!(
            routed.corners,
            vec![
                [104.0, 50.0],
                [232.0, 50.0],
                [232.0, -68.0],
                [368.0, -68.0],
                [368.0, 50.0],
                [496.0, 50.0]
            ]
        );
        let clear = routed.corners.windows(2).all(|pair| {
            !segment_hits_rect(
                pair[0],
                pair[1],
                &blocker.rect.inflate(CLEARANCE, CLEARANCE),
            )
        });
        assert!(clear);
        let back = plan(window(2, 500.0, 0.0), window(1, 0.0, 0.0), Route::Elbow);
        assert_eq!(one(back, &[blocker]).corners[1], [368.0, 50.0]);
    }

    #[test]
    fn an_arrow_never_cuts_through_its_own_ends() {
        let own = [
            Obstacle {
                rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                target: Target::Window(1),
            },
            Obstacle {
                rect: Rect::new(300.0, 0.0, 100.0, 100.0),
                target: Target::Window(2),
            },
        ];
        let routed = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 0.0), Route::Straight),
            &own,
        );
        assert_eq!(routed.points, vec![[104.0, 50.0], [296.0, 50.0]]);
    }

    #[test]
    fn ends_sharing_a_side_are_spread_in_the_order_of_their_other_ends() {
        let plans = [
            plan(
                window(1, 0.0, 100.0),
                window(2, 400.0, 300.0),
                Route::Straight,
            ),
            plan(
                window(1, 0.0, 100.0),
                window(3, 400.0, -100.0),
                Route::Straight,
            ),
        ];
        let routed = route_all(&plans, &[]);
        assert!((routed[1].points[0][1] - (100.0 + 100.0 / 3.0)).abs() < 1e-9);
        assert!((routed[0].points[0][1] - (100.0 + 200.0 / 3.0)).abs() < 1e-9);
        assert_eq!(routed[0].points[0][0], 104.0);
        assert_eq!(routed[0].points[1], [396.0, 350.0]);
    }

    #[test]
    fn points_are_joined_exactly() {
        let routed = one(
            plan(
                End::Point([0.0, 0.0]),
                End::Point([100.0, 60.0]),
                Route::Elbow,
            ),
            &[],
        );
        assert_eq!(routed.points.first(), Some(&[0.0, 0.0]));
        assert_eq!(routed.points.last(), Some(&[100.0, 60.0]));
        assert_eq!(routed.corners[1], [50.0, 0.0]);
    }

    #[test]
    fn heads_point_along_the_last_stretch() {
        let points = [[0.0, 0.0], [100.0, 0.0]];
        assert_eq!(
            head(&points, true, 10.0),
            Some([[100.0, 0.0], [90.0, 4.5], [90.0, -4.5]])
        );
        assert_eq!(head(&points, false, 10.0).unwrap()[0], [0.0, 0.0]);
        assert_eq!(head(&[[5.0, 5.0], [5.0, 5.0]], true, 10.0), None);
    }

    #[test]
    fn trimming_shortens_both_ends_along_the_path() {
        let points = [[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]];
        assert_eq!(
            trimmed(&points, 10.0, 20.0),
            vec![[10.0, 0.0], [100.0, 0.0], [100.0, 30.0]]
        );
        assert_eq!(trimmed(&points, 100.0, 100.0), points.to_vec());
    }

    #[test]
    fn a_label_goes_on_the_longest_stretch_that_is_not_covered() {
        let routed = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 400.0), Route::Elbow),
            &[],
        );
        let site = label_site(&routed, &[]);
        assert_eq!((site.at, site.horizontal), ([200.0, 250.0], true));
        let covered = [Rect::new(150.0, 200.0, 100.0, 100.0)];
        let moved = label_site(&routed, &covered);
        assert_ne!(moved.at, site.at);
        let straight = one(
            plan(window(1, 0.0, 0.0), window(2, 300.0, 0.0), Route::Straight),
            &[],
        );
        assert_eq!(label_site(&straight, &[]).at, [200.0, 50.0]);
    }
}
