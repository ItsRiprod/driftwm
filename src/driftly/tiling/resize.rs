use driftly_core::model::Rect;
use driftly_core::protocol::SizeLock;
use driftly_core::tiling::{self, Direction, Tile};
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::utils::{IsAlive, Logical, Point, Size};
use smithay::wayland::seat::WaylandFocus;

use super::{content_at, frame_rect};
use crate::driftly::window::size_lock;
use crate::grabs::{
    constrain_to_ratio, finish_client_resize, has_bottom, has_left, has_right, has_top,
    send_resizing_configure,
};
use crate::state::{DriftWm, StageWindow, resize_constraints};
use driftwm::canvas::{CanvasLoc, Chrome};
use driftwm::layout::snap::SnapRect;
use driftwm::stage::ElementId;

#[derive(Default)]
pub enum TileResize {
    #[default]
    Unarmed,
    Off,
    Locked(Size<i32, Logical>),
    On(Box<Shared>),
}

pub struct Shared {
    edges: ResizeEdge,
    loc: CanvasLoc,
    size: Size<i32, Logical>,
    chrome: Chrome,
    start: Rect,
    tiles: Vec<Tile>,
    neighbors: Vec<Neighbor>,
}

struct Neighbor {
    id: u64,
    window: Window,
    chrome: Chrome,
    edges: ResizeEdge,
    start: Size<i32, Logical>,
    sent: Size<i32, Logical>,
    seeded: bool,
}

fn rounded(rect: &Rect) -> Size<i32, Logical> {
    Size::from((rect.w.round() as i32, rect.h.round() as i32))
}

fn moved_sides(edges: ResizeEdge, locked: bool) -> Vec<Direction> {
    let across = if has_left(edges) {
        Some(Direction::Left)
    } else {
        (has_right(edges) || locked).then_some(Direction::Right)
    };
    let down = if has_top(edges) {
        Some(Direction::Up)
    } else {
        (has_bottom(edges) || locked).then_some(Direction::Down)
    };
    [across, down].into_iter().flatten().collect()
}

fn ratio_kept(
    element: &StageWindow,
    current: Size<i32, Logical>,
    size: Size<i32, Logical>,
    loc: CanvasLoc,
) -> (Size<i32, Logical>, CanvasLoc) {
    let locked = element
        .client()
        .is_some_and(|window| size_lock(window) == Some(SizeLock::Ratio));
    let edges = match (size.w != current.w, size.h != current.h) {
        (true, true) => ResizeEdge::BottomRight,
        (true, false) => ResizeEdge::Right,
        (false, true) => ResizeEdge::Bottom,
        (false, false) => return (size, loc),
    };
    if !locked || current.w <= 0 || current.h <= 0 {
        return (size, loc);
    }
    let ratio = f64::from(current.w) / f64::from(current.h);
    let kept = constrain_to_ratio(size, current, ratio, edges);
    let shift = Point::from(((size.w - kept.w) / 2, (size.h - kept.h) / 2));
    (kept, loc + shift)
}

fn resize_edge(sides: &[Direction]) -> ResizeEdge {
    let bits = sides.iter().fold(0, |bits, side| {
        bits | match side {
            Direction::Up => 1,
            Direction::Down => 2,
            Direction::Left => 4,
            Direction::Right => 8,
        }
    });
    ResizeEdge::try_from(bits)
        .or_else(|_| ResizeEdge::try_from(bits & 5))
        .unwrap_or(ResizeEdge::None)
}

impl DriftWm {
    fn tile_limits(&self, element: &StageWindow, id: u64, rect: Rect) -> Tile {
        let held = self.element_under_interactive_grab(element)
            || element
                .client()
                .is_some_and(|window| self.placement_owns_size(window));
        if held {
            return Tile {
                id,
                rect,
                min: [rect.w, rect.h],
                max: [rect.w, rect.h],
            };
        }
        let chrome = self.element_chrome(element);
        let limits = resize_constraints(element, chrome);
        let min = chrome.frame_size(Size::from((limits.min.w.max(1), limits.min.h.max(1))));
        let framed = chrome.frame_size(limits.max);
        let max = |limit: i32, frame: i32| {
            if limit > 0 {
                f64::from(frame)
            } else {
                f64::INFINITY
            }
        };
        Tile {
            id,
            rect,
            min: [f64::from(min.w), f64::from(min.h)],
            max: [max(limits.max.w, framed.w), max(limits.max.h, framed.h)],
        }
    }

    fn tile_shared(
        &mut self,
        element: &StageWindow,
        start: &Rect,
    ) -> Option<Vec<(StageWindow, Tile)>> {
        let id = self.stage.id_of(element)?.0;
        if self.tiling.filled.remove(&id).is_some()
            && let StageWindow::Client(window) = element
        {
            self.tile_maximized(window, false);
        }
        if !self.tiles(element) {
            return None;
        }
        let frame = self.tile_frame_of(start)?;
        self.tile_unfill_in([*start]);
        let others = self
            .tiles_in(&frame, Some(id))
            .into_iter()
            .filter_map(|(other, rect)| {
                let neighbor = self.stage.window_by_id(ElementId(other))?.clone();
                let tile = self.tile_limits(&neighbor, other, rect);
                Some((neighbor, tile))
            })
            .collect();
        Some(others)
    }

    pub(crate) fn tile_resized(
        &mut self,
        element: &StageWindow,
        from: CanvasLoc,
        current: Size<i32, Logical>,
        size: Size<i32, Logical>,
        loc: CanvasLoc,
    ) -> (Size<i32, Logical>, CanvasLoc) {
        if self.driftly_size_locked(element) {
            return (current, from);
        }
        let (size, loc) = ratio_kept(element, current, size, loc);
        let chrome = self.element_chrome(element);
        let start = frame_rect(chrome, from, current);
        let Some(others) = self.tile_shared(element, &start) else {
            return (size, loc);
        };
        let tiles: Vec<Tile> = others.into_iter().map(|(_, tile)| tile).collect();
        let want = frame_rect(chrome, loc, size);
        let (got, moves) = tiling::resize_shared(&start, &want, &tiles, self.tiling.gap);
        for (id, rect) in moves {
            self.tile_to(id, &rect);
        }
        (chrome.content_size(rounded(&got)), content_at(chrome, &got))
    }

    pub(crate) fn tile_resize_begin(
        &mut self,
        tile: &mut TileResize,
        element: &StageWindow,
        (edges, locked): (ResizeEdge, bool),
        loc: CanvasLoc,
        size: Size<i32, Logical>,
    ) -> bool {
        if matches!(tile, TileResize::Unarmed) {
            *tile = self.tile_resize_arm(element, (edges, locked), loc, size);
        }
        matches!(tile, TileResize::On(_) | TileResize::Locked(_))
    }

    fn tile_resize_arm(
        &mut self,
        element: &StageWindow,
        (edges, locked): (ResizeEdge, bool),
        loc: CanvasLoc,
        size: Size<i32, Logical>,
    ) -> TileResize {
        if self.driftly_size_locked(element) {
            return TileResize::Locked(size);
        }
        let chrome = self.element_chrome(element);
        let start = frame_rect(chrome, loc, size);
        let Some(others) = self.tile_shared(element, &start) else {
            return TileResize::Off;
        };
        let tiles: Vec<Tile> = others.iter().map(|(_, tile)| *tile).collect();
        let sides = moved_sides(edges, locked);
        let moving = tiling::shared_edges(&start, &tiles, &sides, self.tiling.gap);
        let neighbors = others
            .iter()
            .filter_map(|(other, tile)| {
                let window = other.client()?.clone();
                let (_, sides) = moving.iter().find(|(id, _)| *id == tile.id)?;
                let chrome = self.element_chrome(other);
                let start = chrome.content_size(rounded(&tile.rect));
                Some(Neighbor {
                    id: tile.id,
                    window,
                    chrome,
                    edges: resize_edge(sides),
                    start,
                    sent: start,
                    seeded: false,
                })
            })
            .collect();
        TileResize::On(Box::new(Shared {
            edges,
            loc,
            size,
            chrome,
            start,
            tiles,
            neighbors,
        }))
    }

    pub(crate) fn tile_resize_step(&mut self, tile: &mut TileResize, w: i32, h: i32) -> (i32, i32) {
        let shared = match tile {
            TileResize::On(shared) => shared,
            TileResize::Locked(size) => return (size.w, size.h),
            _ => return (w, h),
        };
        let shift = Point::from((
            if has_left(shared.edges) {
                shared.size.w - w
            } else {
                0
            },
            if has_top(shared.edges) {
                shared.size.h - h
            } else {
                0
            },
        ));
        let want = frame_rect(shared.chrome, shared.loc + shift, Size::from((w, h)));
        let (got, moves) =
            tiling::resize_shared(&shared.start, &want, &shared.tiles, self.tiling.gap);
        for neighbor in &mut shared.neighbors {
            let size = moves
                .iter()
                .find(|(id, _)| *id == neighbor.id)
                .map_or(neighbor.start, |(_, rect)| {
                    neighbor.chrome.content_size(rounded(rect))
                });
            if size == neighbor.sent || !neighbor.window.alive() {
                continue;
            }
            if !neighbor.seeded {
                let Some(surface) = neighbor.window.wl_surface().map(|s| s.into_owned()) else {
                    continue;
                };
                let committed = neighbor.window.geometry().size;
                self.begin_client_resize(
                    &neighbor.window,
                    &surface,
                    neighbor.edges,
                    committed,
                    None,
                );
                neighbor.seeded = true;
            }
            send_resizing_configure(&neighbor.window, size);
            self.end_element_animation(&StageWindow::Client(neighbor.window.clone()));
            neighbor.sent = size;
        }
        let size = shared.chrome.content_size(rounded(&got));
        (size.w, size.h)
    }

    pub(crate) fn tile_resize_end(&mut self, tile: &TileResize) {
        let TileResize::On(shared) = tile else {
            return;
        };
        for neighbor in &shared.neighbors {
            if neighbor.seeded && neighbor.window.alive() {
                finish_client_resize(
                    self,
                    &neighbor.window,
                    neighbor.edges,
                    neighbor.start,
                    neighbor.sent,
                    None,
                );
            }
        }
    }

    pub(crate) fn tile_cluster_rects(
        &self,
        window: &StageWindow,
        rects: &mut Vec<(StageWindow, SnapRect)>,
    ) {
        if !self.tiles(window) {
            return;
        }
        let Some(frame) = self
            .tile_rect(window)
            .and_then(|rect| self.tile_frame_of(&rect))
        else {
            return;
        };
        rects.retain(|(other, _)| {
            other == window
                || !self.tiles(other)
                || self
                    .tile_rect(other)
                    .is_none_or(|rect| !tiling::majority(&frame, &rect))
        });
    }
}
