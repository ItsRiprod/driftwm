use std::collections::HashMap;

use driftly_core::model::{Anchor, Id, Point, Rect, Shape};

use crate::board::{Board, Object, Placement, SavedWindow, Snapshot, VERSION};
use driftly_core::tiling::center;

#[derive(Debug, Default)]
pub struct Resolution {
    pub bounds: HashMap<Id, Rect>,
    pub origins: HashMap<Id, Point>,
    pub ends: HashMap<Id, [Point; 2]>,
    pub frames: HashMap<Id, Rect>,
}

fn joins(
    object: &Object,
    members: &[Id],
    windows: &[SavedWindow],
    area: &Rect,
    resolution: &Resolution,
) -> bool {
    let Shape::Connector { from, to, .. } = &object.shape else {
        return false;
    };
    let ends = resolution.ends.get(&object.id);
    [from, to].into_iter().enumerate().all(|(index, anchor)| {
        let attached = match anchor {
            Anchor::Item(id) => members.contains(id),
            Anchor::Window(_) => object.anchors[index]
                .as_ref()
                .and_then(|binding| binding.window)
                .is_some_and(|window| windows.iter().any(|saved| saved.id == window)),
            Anchor::Point(point) => area.contains(*point),
        };
        attached || ends.is_some_and(|ends| area.contains(ends[index]))
    })
}

pub fn capture(
    board: &Board,
    frame: Id,
    area: Rect,
    resolution: &Resolution,
    windows: &[SavedWindow],
) -> Snapshot {
    let mut members = vec![frame];
    members.extend(
        board
            .objects
            .iter()
            .filter(|object| object.id != frame && !matches!(object.shape, Shape::Connector { .. }))
            .filter(|object| {
                resolution
                    .bounds
                    .get(&object.id)
                    .is_some_and(|bounds| area.contains_rect(bounds))
            })
            .map(|object| object.id),
    );
    let arrows: Vec<Id> = board
        .objects
        .iter()
        .filter(|object| joins(object, &members, windows, &area, resolution))
        .map(|object| object.id)
        .collect();
    members.extend(arrows);
    let renumbered = |id: Id| {
        members
            .iter()
            .position(|member| *member == id)
            .map(|index| index as Id + 1)
    };
    let saved = |window: Option<u64>| {
        window
            .and_then(|window| windows.iter().position(|saved| saved.id == window))
            .map(|index| index as u64 + 1)
    };
    let objects = members
        .iter()
        .filter_map(|id| board.object(*id))
        .map(|original| {
            let mut object = original.clone();
            object.id = renumbered(original.id).unwrap_or_default();
            object.shape.set_slot(None);
            let attached = match &mut object.placement {
                Placement::Attached(binding) => match saved(binding.window) {
                    Some(window) => {
                        binding.saved = Some(window);
                        binding.window = None;
                        binding.at = None;
                        true
                    }
                    None => {
                        let origin = resolution.origins.get(&original.id).copied();
                        let [x, y] = origin.unwrap_or_default();
                        object.shape.translate(x, y);
                        object.placement = Placement::Below;
                        false
                    }
                },
                Placement::Below | Placement::Above => false,
            };
            if original.id == frame {
                object.placement = match original.placement {
                    Placement::Above => Placement::Above,
                    Placement::Below | Placement::Attached(_) => Placement::Below,
                };
                object.around.clear();
                if let Shape::Frame {
                    rect, around, pad, ..
                } = &mut object.shape
                {
                    *rect = Rect::new(0.0, 0.0, area.w, area.h);
                    around.clear();
                    *pad = 0.0;
                }
                return object;
            }
            if attached {
                return object;
            }
            if let (
                Shape::Frame {
                    rect, around, pad, ..
                },
                Some(resolved),
            ) = (
                &mut object.shape,
                resolution
                    .frames
                    .get(&original.id)
                    .filter(|_| !original.around.is_empty()),
            ) {
                *rect = *resolved;
                let kept: Option<Vec<u64>> = original
                    .around
                    .iter()
                    .map(|binding| saved(binding.window))
                    .collect();
                match kept {
                    Some(kept) => {
                        for (binding, window) in object.around.iter_mut().zip(&kept) {
                            binding.saved = Some(*window);
                            binding.window = None;
                            binding.at = None;
                        }
                        *around = kept;
                    }
                    None => {
                        object.around.clear();
                        around.clear();
                        *pad = 0.0;
                    }
                }
            }
            object.shape.translate(-area.x, -area.y);
            let ends = resolution.ends.get(&original.id).copied();
            if let Shape::Connector { from, to, .. } = &mut object.shape {
                for (index, anchor) in [from, to].into_iter().enumerate() {
                    let binding = &mut object.anchors[index];
                    let window = binding.as_ref().and_then(|binding| saved(binding.window));
                    let end = ends.map(|ends| [ends[index][0] - area.x, ends[index][1] - area.y]);
                    match (*anchor, window) {
                        (Anchor::Item(id), _) if renumbered(id).is_some() => {
                            *anchor = Anchor::Item(renumbered(id).unwrap_or_default());
                        }
                        (Anchor::Window(_), Some(window)) => {
                            *anchor = Anchor::Window(window);
                            if let Some(binding) = binding {
                                binding.saved = Some(window);
                                binding.window = None;
                                binding.at = None;
                            }
                        }
                        (Anchor::Point(_), _) => {}
                        _ => {
                            *anchor = Anchor::Point(end.unwrap_or_default());
                            *binding = None;
                        }
                    }
                }
            }
            object
        })
        .collect();
    let relative = |rect: &Rect| rect.translate(-area.x, -area.y);
    Snapshot {
        board: Board {
            version: VERSION,
            next_id: members.len() as Id + 1,
            objects,
        },
        size: [area.w, area.h],
        windows: windows
            .iter()
            .enumerate()
            .map(|(index, window)| SavedWindow {
                id: index as u64 + 1,
                frame: relative(&window.frame),
                content: relative(&window.content),
                ..window.clone()
            })
            .collect(),
    }
}

pub fn copies(snapshot: &Snapshot, at: Point, created: &HashMap<u64, u64>) -> Vec<Object> {
    let saved =
        |id: Option<u64>| id.and_then(|id| snapshot.windows.iter().find(|window| window.id == id));
    let placed = |window: &SavedWindow| center(&window.frame.translate(at[0], at[1]));
    let open = |id: Option<u64>| id.and_then(|id| created.get(&id).copied());
    snapshot
        .board
        .objects
        .iter()
        .map(|object| {
            let mut copy = object.clone();
            if let Placement::Attached(binding) = &mut copy.placement {
                match (open(binding.saved), saved(binding.saved)) {
                    (Some(window), saved) => {
                        binding.window = Some(window);
                        binding.at = saved.map(placed);
                        binding.saved = None;
                    }
                    (None, saved) => {
                        let origin =
                            saved.map_or([0.0, 0.0], |window| [window.content.x, window.content.y]);
                        copy.shape.translate(origin[0] + at[0], origin[1] + at[1]);
                        copy.placement = Placement::Below;
                    }
                }
                return copy;
            }
            copy.shape.translate(at[0], at[1]);
            let reopened: Option<Vec<u64>> = copy
                .around
                .iter()
                .map(|binding| open(binding.saved))
                .collect();
            if let Shape::Frame { around, pad, .. } = &mut copy.shape
                && !copy.around.is_empty()
            {
                match reopened {
                    Some(windows) => {
                        for (binding, window) in copy.around.iter_mut().zip(&windows) {
                            binding.at = saved(binding.saved).map(placed);
                            binding.window = Some(*window);
                            binding.saved = None;
                        }
                        *around = windows;
                    }
                    None => {
                        copy.around.clear();
                        around.clear();
                        *pad = 0.0;
                    }
                }
            }
            if let Shape::Connector { from, to, .. } = &mut copy.shape {
                for (anchor, binding) in [from, to].into_iter().zip(copy.anchors.iter_mut()) {
                    let Some(known) = binding else {
                        continue;
                    };
                    match (open(known.saved), saved(known.saved)) {
                        (Some(window), saved) => {
                            *anchor = Anchor::Window(window);
                            known.at = saved.map(placed);
                            known.window = Some(window);
                            known.saved = None;
                        }
                        (None, saved) => {
                            *anchor = Anchor::Point(saved.map_or(at, placed));
                            *binding = None;
                        }
                    }
                }
            }
            copy
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Binding;
    use driftly_core::model::{Color, Heads, Route};

    fn object(id: Id, shape: Shape) -> Object {
        Object {
            id,
            shape,
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            placement: Placement::Below,
            around: Vec::new(),
            anchors: [None, None],
            font: None,
        }
    }

    fn rect(id: Id, x: f64, y: f64) -> Object {
        object(
            id,
            Shape::Rect {
                rect: Rect::new(x, y, 50.0, 40.0),
                fill: false,
            },
        )
    }

    fn arrow(id: Id, from: Anchor, to: Anchor) -> Object {
        object(
            id,
            Shape::Connector {
                from,
                to,
                route: Route::Straight,
                heads: Heads::End,
                dashed: false,
                label: String::new(),
            },
        )
    }

    fn binding(window: u64) -> Binding {
        Binding {
            app_id: "editor".into(),
            title: "notes.txt".into(),
            at: None,
            saved: None,
            window: Some(window),
        }
    }

    const AREA: Rect = Rect {
        x: 1000.0,
        y: 500.0,
        w: 800.0,
        h: 600.0,
    };

    fn frame(id: Id) -> Object {
        let mut frame = object(
            id,
            Shape::Frame {
                rect: AREA,
                title: "Work".into(),
                fill: false,
                around: Vec::new(),
                pad: 0.0,
                slot: Some(2),
            },
        );
        frame.color = Color([142, 142, 147, 255]);
        frame
    }

    fn editor() -> SavedWindow {
        SavedWindow {
            id: 33,
            app_id: "editor".into(),
            title: "notes.txt".into(),
            frame: Rect::new(1100.0, 560.0, 404.0, 330.0),
            content: Rect::new(1102.0, 588.0, 400.0, 300.0),
            csd: false,
        }
    }

    fn resolve(board: &Board) -> Resolution {
        let mut resolution = Resolution::default();
        for object in &board.objects {
            let origin = match &object.placement {
                Placement::Attached(_) => [1102.0, 588.0],
                _ => [0.0, 0.0],
            };
            resolution.origins.insert(object.id, origin);
            let mut shape = object.shape.clone();
            shape.translate(origin[0], origin[1]);
            resolution
                .bounds
                .insert(object.id, shape.bounds().inflate(2.0, 2.0));
        }
        resolution
    }

    fn board(objects: Vec<Object>) -> Board {
        Board {
            version: VERSION,
            next_id: 100,
            objects,
        }
    }

    #[test]
    fn a_saved_frame_stores_geometry_from_its_corner_and_pastes_back_where_it_was() {
        let original = board(vec![
            rect(40, 1100.0, 1000.0),
            frame(7),
            rect(41, 1700.0, 900.0),
        ]);
        let snapshot = capture(&original, 7, AREA, &resolve(&original), &[editor()]);
        let ids: Vec<Id> = snapshot
            .board
            .objects
            .iter()
            .map(|object| object.id)
            .collect();
        assert_eq!(ids, vec![1, 2, 3], "the frame first, ids from 1");
        assert_eq!(snapshot.board.next_id, 4);
        assert_eq!(snapshot.size, [800.0, 600.0]);
        assert_eq!(
            snapshot.board.objects[0].shape.bounds(),
            Rect::new(0.0, 0.0, 800.0, 600.0)
        );
        assert_eq!(
            snapshot.board.objects[0].shape.slot(),
            None,
            "a saved frame keeps no number"
        );
        assert_eq!(
            snapshot.board.objects[1].shape.bounds(),
            Rect::new(100.0, 500.0, 50.0, 40.0)
        );
        assert_eq!(snapshot.windows[0].id, 1);
        assert_eq!(
            snapshot.windows[0].frame,
            Rect::new(100.0, 60.0, 404.0, 330.0)
        );
        assert_eq!(
            snapshot.windows[0].content,
            Rect::new(102.0, 88.0, 400.0, 300.0)
        );

        let pasted = copies(&snapshot, [AREA.x, AREA.y], &HashMap::new());
        assert_eq!(pasted[0].shape.bounds(), AREA);
        assert_eq!(pasted[1].shape, original.objects[0].shape);
        assert_eq!(pasted[2].shape, original.objects[2].shape);
        let elsewhere = copies(&snapshot, [-300.0, 20.0], &HashMap::new());
        assert_eq!(
            elsewhere[1].shape.bounds(),
            Rect::new(-200.0, 520.0, 50.0, 40.0)
        );
    }

    #[test]
    fn only_what_lies_fully_inside_is_saved_and_arrows_between_members_stay_joined() {
        let original = board(vec![
            frame(7),
            rect(40, 1100.0, 1000.0),
            rect(41, 1790.0, 900.0),
            arrow(50, Anchor::Item(40), Anchor::Item(7)),
            arrow(51, Anchor::Item(40), Anchor::Point([1500.0, 700.0])),
            arrow(52, Anchor::Item(40), Anchor::Point([2500.0, 700.0])),
            arrow(53, Anchor::Item(41), Anchor::Point([1500.0, 700.0])),
            arrow(54, Anchor::Item(41), Anchor::Point([1500.0, 700.0])),
        ]);
        let mut resolution = resolve(&original);
        resolution
            .ends
            .insert(53, [[1790.0, 920.0], [1500.0, 700.0]]);
        resolution
            .ends
            .insert(54, [[1845.0, 920.0], [1500.0, 700.0]]);
        let snapshot = capture(&original, 7, AREA, &resolution, &[]);
        let kinds: Vec<(Id, &str)> = snapshot
            .board
            .objects
            .iter()
            .map(|object| (object.id, object.shape.kind()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (1, "frame"),
                (2, "rect"),
                (3, "arrow"),
                (4, "arrow"),
                (5, "arrow")
            ],
            "the box over the edge, the arrow that leaves the frame and the arrow whose end is outside stay behind"
        );
        let ends = |object: &Object| match &object.shape {
            Shape::Connector { from, to, .. } => (*from, *to),
            _ => panic!("an arrow"),
        };
        assert_eq!(
            ends(&snapshot.board.objects[2]),
            (Anchor::Item(2), Anchor::Item(1))
        );
        assert_eq!(
            ends(&snapshot.board.objects[3]),
            (Anchor::Item(2), Anchor::Point([500.0, 200.0]))
        );
        assert_eq!(
            ends(&snapshot.board.objects[4]),
            (Anchor::Point([790.0, 420.0]), Anchor::Point([500.0, 200.0])),
            "the end on the box left behind is a free point where it was"
        );
    }

    #[test]
    fn an_arrow_end_on_something_left_behind_becomes_a_free_point_where_it_was() {
        let mut outside_window = arrow(50, Anchor::Window(9), Anchor::Point([1500.0, 700.0]));
        outside_window.anchors = [Some(binding(9)), None];
        let original = board(vec![
            frame(7),
            rect(40, 3000.0, 3000.0),
            arrow(51, Anchor::Item(40), Anchor::Point([1200.0, 600.0])),
            outside_window,
        ]);
        let mut resolution = resolve(&original);
        resolution
            .ends
            .insert(51, [[1010.0, 590.0], [1200.0, 600.0]]);
        resolution
            .ends
            .insert(50, [[1020.0, 1000.0], [1500.0, 700.0]]);
        let snapshot = capture(&original, 7, AREA, &resolution, &[]);
        let arrows: Vec<(Anchor, Anchor, bool)> = snapshot.board.objects[1..]
            .iter()
            .map(|object| match &object.shape {
                Shape::Connector { from, to, .. } => (*from, *to, object.anchors[0].is_some()),
                _ => panic!("an arrow"),
            })
            .collect();
        assert_eq!(
            arrows,
            vec![
                (
                    Anchor::Point([10.0, 90.0]),
                    Anchor::Point([200.0, 100.0]),
                    false
                ),
                (
                    Anchor::Point([20.0, 500.0]),
                    Anchor::Point([500.0, 200.0]),
                    false
                ),
            ]
        );
    }

    #[test]
    fn marks_on_a_saved_window_follow_its_placeholder_and_the_rest_land_on_the_canvas() {
        let mut on_editor = rect(40, 10.0, 20.0);
        on_editor.placement = Placement::Attached(binding(33));
        let mut on_other = rect(41, 10.0, 20.0);
        on_other.placement = Placement::Attached(binding(34));
        let mut wire = arrow(42, Anchor::Window(33), Anchor::Point([1500.0, 1000.0]));
        wire.anchors = [Some(binding(33)), None];
        let original = board(vec![frame(7), on_editor, on_other, wire]);
        let snapshot = capture(&original, 7, AREA, &resolve(&original), &[editor()]);
        let saved = |object: &Object| match &object.placement {
            Placement::Attached(binding) => (binding.saved, binding.window),
            _ => (None, None),
        };
        assert_eq!(saved(&snapshot.board.objects[1]), (Some(1), None));
        assert_eq!(
            snapshot.board.objects[2].placement,
            Placement::Below,
            "a mark on a window left out moves onto the canvas"
        );
        assert_eq!(
            snapshot.board.objects[2].shape.bounds(),
            Rect::new(112.0, 108.0, 50.0, 40.0)
        );
        assert_eq!(
            snapshot.board.objects[3].anchors[0]
                .as_ref()
                .and_then(|b| b.saved),
            Some(1)
        );

        let created = HashMap::from([(1, 501)]);
        let pasted = copies(&snapshot, [0.0, 0.0], &created);
        assert_eq!(saved(&pasted[1]), (None, Some(501)));
        let Placement::Attached(binding) = &pasted[1].placement else {
            panic!("attached");
        };
        assert_eq!(binding.at, Some([302.0, 225.0]), "the placeholder's center");
        assert_eq!(
            pasted[1].shape, original.objects[1].shape,
            "still relative to its window"
        );
        match &pasted[3].shape {
            Shape::Connector { from, .. } => assert_eq!(*from, Anchor::Window(501)),
            _ => panic!("an arrow"),
        }

        let skipped = copies(&snapshot, [0.0, 0.0], &HashMap::new());
        assert_eq!(skipped[1].placement, Placement::Below);
        assert_eq!(
            skipped[1].shape.bounds(),
            Rect::new(112.0, 108.0, 50.0, 40.0)
        );
        match &skipped[3].shape {
            Shape::Connector { from, .. } => assert_eq!(*from, Anchor::Point([302.0, 225.0])),
            _ => panic!("an arrow"),
        }
        assert!(skipped[3].anchors[0].is_none());
    }

    #[test]
    fn a_frame_around_saved_windows_keeps_fitting_them() {
        let mut around = frame(40);
        around.shape.set_slot(None);
        around.around = vec![binding(33)];
        let original = board(vec![frame(7), around]);
        let mut resolution = resolve(&original);
        resolution
            .bounds
            .insert(40, Rect::new(1090.0, 550.0, 424.0, 350.0));
        resolution
            .frames
            .insert(40, Rect::new(1092.0, 552.0, 420.0, 346.0));
        let snapshot = capture(&original, 7, AREA, &resolution, &[editor()]);
        let saved = &snapshot.board.objects[1];
        assert_eq!(saved.around[0].saved, Some(1));
        assert_eq!(saved.shape.bounds(), Rect::new(92.0, 52.0, 420.0, 346.0));
        let pasted = copies(&snapshot, [0.0, 0.0], &HashMap::from([(1, 8)]));
        assert_eq!(pasted[1].around[0].window, Some(8));
        let left = copies(&snapshot, [0.0, 0.0], &HashMap::new());
        assert!(
            left[1].around.is_empty(),
            "without its window it is a plain frame"
        );
        assert_eq!(left[1].shape.bounds(), Rect::new(92.0, 52.0, 420.0, 346.0));
    }
}
