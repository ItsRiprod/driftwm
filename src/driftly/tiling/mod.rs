mod carry;
mod fill;
mod opening;
mod reshape;
mod resize;
mod undo;

pub use resize::TileResize;

use std::collections::{HashMap, VecDeque};

use driftly_core::model::{Id, Rect, Shape};
use driftly_core::protocol::Response;
use driftly_core::tiling::{self, Direction};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Logical, Point, Size};
use smithay::wayland::seat::WaylandFocus;

use crate::driftly::window::size_lock;
use crate::state::{DriftWm, StageWindow, resize_constraints};
use driftwm::canvas::{CanvasLoc, CanvasRect, Chrome};
use driftwm::config::{Direction as Key, applied_rule};
use driftwm::stage::ElementId;
use driftwm::window_ext::{WindowExt, is_dialog};

#[derive(Default)]
pub struct Tiling {
    pub auto: bool,
    pub gap: f64,
    pub padding: f64,
    partners: HashMap<u64, u64>,
    opening: HashMap<ObjectId, Rect>,
    filled: HashMap<u64, fill::Filled>,
    undo: VecDeque<undo::Step>,
    redo: VecDeque<undo::Step>,
}

impl Tiling {
    pub fn configure(&mut self, auto: bool, gap: f64, padding: f64) -> Result<(), String> {
        let sane = |value: f64| value.is_finite() && (0.0..=1000.0).contains(&value);
        if !sane(gap) || !sane(padding) {
            return Err("the gap and the padding must be 0 to 1000".into());
        }
        self.auto = auto;
        self.gap = gap;
        self.padding = padding;
        Ok(())
    }

    fn forget(&mut self, id: u64) -> Option<u64> {
        self.filled.remove(&id);
        let partner = self.partners.remove(&id);
        self.partners.retain(|_, other| *other != id);
        partner
    }

    #[cfg(test)]
    pub fn partner(&self, id: u64) -> Option<u64> {
        self.partners.get(&id).copied()
    }

    fn swap(&mut self, a: u64, b: u64) {
        let other = |id: u64| match id {
            id if id == a => b,
            id if id == b => a,
            id => id,
        };
        self.partners = self
            .partners
            .drain()
            .map(|(id, partner)| (other(id), other(partner)))
            .collect();
    }
}

fn area(rect: &Rect) -> f64 {
    rect.w * rect.h
}

fn frame_rect(chrome: Chrome, loc: CanvasLoc, size: Size<i32, Logical>) -> Rect {
    let at = chrome.frame_loc(loc);
    let size = chrome.frame_size(size);
    Rect::new(at.x(), at.y(), f64::from(size.w), f64::from(size.h))
}

fn content_at(chrome: Chrome, rect: &Rect) -> CanvasLoc {
    chrome.content_loc(CanvasLoc::rounded(Point::from((rect.x, rect.y))))
}

impl DriftWm {
    fn tile_frames_by_id(&self) -> Vec<(Id, Rect)> {
        self.annotations
            .items
            .iter()
            .filter_map(|item| match self.annotation_canvas_shape(item)? {
                Shape::Frame { rect, .. } => Some((item.id, rect)),
                _ => None,
            })
            .collect()
    }

    fn tile_frames(&self) -> Vec<Rect> {
        self.tile_frames_by_id()
            .into_iter()
            .map(|(_, rect)| rect)
            .collect()
    }

    fn tile_frame(&self, id: Id) -> Result<Rect, String> {
        let item = self
            .annotations
            .item(id)
            .ok_or_else(|| format!("there is no annotation {id}"))?;
        if !matches!(item.shape, Shape::Frame { .. }) {
            return Err("only a frame can hold windows".into());
        }
        match self.annotation_canvas_shape(item) {
            Some(Shape::Frame { rect, .. }) => Ok(rect),
            _ => Err(format!("frame {id} is not shown: its windows are closed")),
        }
    }

    fn smallest_frame(&self, holds: impl Fn(&Rect) -> bool) -> Option<Rect> {
        self.tile_frames()
            .into_iter()
            .filter(|frame| holds(frame))
            .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    fn tile_frame_of(&self, rect: &Rect) -> Option<Rect> {
        self.smallest_frame(|frame| tiling::majority(frame, rect))
    }

    fn tile_frame_at(&self, at: Point<f64, Logical>) -> Option<Rect> {
        self.smallest_frame(|frame| frame.contains([at.x, at.y]))
    }

    fn tile_inner(&self, rect: &Rect) -> Rect {
        let pad = self.tiling.padding.min(rect.w / 4.0).min(rect.h / 4.0);
        rect.inflate(-pad, -pad)
    }

    fn tile_area(&self, frame: Option<Rect>, view: Rect) -> Rect {
        match frame {
            Some(frame) => self.tile_inner(&frame),
            None => view.inflate(-self.tiling.gap, -self.tiling.gap),
        }
    }

    fn tile_placed(&self, element: &StageWindow) -> bool {
        match element {
            StageWindow::Client(window) => {
                self.is_canvas_window(window)
                    && window
                        .wl_surface()
                        .is_some_and(|surface| !self.queues_geometry_request(&surface))
            }
            StageWindow::Suspended(_) => true,
        }
    }

    fn tiles(&self, element: &StageWindow) -> bool {
        element.client().is_some_and(|window| {
            !is_dialog(window)
                && size_lock(window).is_none()
                && self.tile_placed(element)
                && window
                    .wl_surface()
                    .and_then(|surface| applied_rule(&surface))
                    .is_none_or(|rule| rule.position.is_none())
        })
    }

    fn tile_rect(&self, element: &StageWindow) -> Option<Rect> {
        if let Some(cell) = self.tile_cell(element) {
            return Some(cell);
        }
        Some(frame_rect(
            self.element_chrome(element),
            self.stage.position_of(element)?,
            self.requested_element_size(element),
        ))
    }

    fn tile_slot(&self, element: &StageWindow) -> Option<Rect> {
        let surface = element.wl_surface()?;
        self.tiling.opening.get(&surface.id()).copied()
    }

    fn tile_occupied(&self, except: Option<u64>) -> Vec<(u64, Rect, bool)> {
        self.stage
            .windows()
            .filter(|element| !element.is_widget())
            .filter_map(|element| {
                let id = self.stage.id_of(element)?.0;
                if let Some(slot) = self.tile_slot(element) {
                    return Some((id, slot, false));
                }
                if !self.tile_placed(element) {
                    return None;
                }
                Some((id, self.tile_rect(element)?, self.tiles(element)))
            })
            .filter(|(id, ..)| Some(*id) != except)
            .collect()
    }

    fn tile_members(&self, frame: &Rect, except: Option<u64>) -> Vec<(u64, Rect, bool)> {
        self.tile_occupied(except)
            .into_iter()
            .filter(|(_, rect, _)| tiling::majority(frame, rect))
            .collect()
    }

    fn tiles_in(&self, frame: &Rect, except: Option<u64>) -> Vec<(u64, Rect)> {
        self.tile_members(frame, except)
            .into_iter()
            .filter(|(.., tiles)| *tiles)
            .map(|(id, rect, _)| (id, rect))
            .collect()
    }

    fn tile_to(&mut self, id: u64, rect: &Rect) {
        let Some(element) = self.stage.window_by_id(ElementId(id)).cloned() else {
            return;
        };
        if self.element_under_interactive_grab(&element) {
            return;
        }
        let current = self.tile_rect(&element);
        self.tiling.filled.remove(&id);
        self.tile_unfill_in([Some(*rect), current].into_iter().flatten());
        self.tile_place(&element, rect);
    }

    fn tile_place(&mut self, element: &StageWindow, rect: &Rect) {
        let chrome = self.element_chrome(element);
        let frame = Size::from((rect.w.round() as i32, rect.h.round() as i32));
        let wanted = chrome.content_size(frame);
        let size = match element.client().and_then(size_lock) {
            Some(_) => self.requested_element_size(element),
            None => Size::from(resize_constraints(element, chrome).clamp(wanted.w, wanted.h)),
        };
        let loc = content_at(chrome, rect);
        self.resize_element_to(element, size, loc, false, None);
        if let StageWindow::Client(window) = element {
            self.tile_maximized(window, false);
            self.pointer_follows(window);
        }
        self.session_store_mark_dirty();
    }

    pub(crate) fn tile_release(&mut self, element: &StageWindow) {
        let Some(id) = self.stage.id_of(element).map(|id| id.0) else {
            return;
        };
        if let Some(cell) = self.tile_cell(element) {
            self.tile_unfill(id, &cell);
        }
        self.tiling.forget(id);
    }

    fn tile_all(&mut self, moves: &[(u64, Rect)]) {
        for (id, rect) in moves {
            self.tile_to(*id, rect);
        }
    }

    fn tile_pair(&mut self, anchor: u64, [keep, new]: [Rect; 2], newcomer: u64) -> Rect {
        self.tile_to(anchor, &keep);
        self.tiling.partners.insert(newcomer, anchor);
        self.tiling.partners.insert(anchor, newcomer);
        new
    }

    fn tile_heirs(&self, id: u64, rect: &Rect) -> Vec<(u64, Rect)> {
        if !self.tiling.auto {
            return Vec::new();
        }
        let Some(frame) = self.tile_frame_of(rect) else {
            return Vec::new();
        };
        let partner = self.tiling.partners.get(&id).copied();
        let others = self.tiles_in(&frame, Some(id));
        tiling::heirs(rect, &others, partner, self.tiling.gap)
    }

    fn tile_vacate(&mut self, id: u64, rect: &Rect) {
        let grown = self.tile_heirs(id, rect);
        self.tiling.forget(id);
        self.tile_all(&grown);
    }

    pub(crate) fn tile_closing(&mut self, window: &Window, fullscreen: Option<CanvasRect>) {
        let element = StageWindow::Client(window.clone());
        let Some(id) = self.stage.id_of(window).map(|id| id.0) else {
            return;
        };
        let opening = window
            .wl_surface()
            .and_then(|surface| self.tiling.opening.remove(&surface.id()));
        let rect = opening.or_else(|| {
            if !self.tiles(&element) {
                return None;
            }
            match fullscreen {
                Some(restore) => self.tile_cell_at(&element, restore.loc).or_else(|| {
                    Some(frame_rect(
                        self.element_chrome(&element),
                        restore.loc,
                        restore.size,
                    ))
                }),
                None => self.tile_rect(&element),
            }
        });
        match rect {
            Some(rect) => self.tile_vacate(id, &rect),
            None => {
                self.tiling.forget(id);
            }
        }
    }

    pub(crate) fn tile_moved(
        &mut self,
        element: &StageWindow,
        from: CanvasLoc,
        dropped: Option<Point<f64, Logical>>,
    ) {
        if !self.tiles(element) {
            return;
        }
        let Some(id) = self.stage.id_of(element).map(|id| id.0) else {
            return;
        };
        let at = self.stage.position_of(element);
        if at == Some(from) {
            if self.tile_cell_at(element, from).is_some() {
                return;
            }
        } else if let Some(pointer) = dropped.filter(|_| self.tiling.auto)
            && self.tile_dropped(element, (id, from), pointer)
        {
            return;
        }
        let cell = self.tile_cell_at(element, from);
        let chrome = self.element_chrome(element);
        let size = self.requested_element_size(element);
        let was = cell.unwrap_or_else(|| frame_rect(chrome, from, size));
        let Some(frame) = self.tile_frame_of(&was) else {
            return;
        };
        let left = at.is_none_or(|at| !tiling::majority(&frame, &frame_rect(chrome, at, size)));
        match (cell, left) {
            (Some(cell), false) => self.tile_unfill(id, &cell),
            (Some(_), true) => {
                self.tile_vacate(id, &was);
                if let StageWindow::Client(window) = element {
                    self.tile_maximized(window, false);
                }
            }
            (None, true) => self.tile_vacate(id, &was),
            (None, false) => {}
        }
    }

    pub(crate) fn tile_move_to_snap(&mut self, key: &Key) -> bool {
        let side = match key {
            Key::Left => Direction::Left,
            Key::Right => Direction::Right,
            Key::Up => Direction::Up,
            Key::Down => Direction::Down,
            _ => return false,
        };
        let Some(element) = self.focused_element().filter(|element| self.tiles(element)) else {
            return false;
        };
        let (Some(id), Some(rect)) = (self.stage.id_of(&element), self.tile_rect(&element)) else {
            return false;
        };
        let Some(frame) = self.tile_frame_of(&rect) else {
            return false;
        };
        let others = self.tiles_in(&frame, Some(id.0));
        if let Some(other) = tiling::neighbor_on(&rect, &others, side, self.tiling.gap) {
            self.tile_swap((id.0, rect), other);
        } else if !others.is_empty() {
            self.tile_slot_in((id.0, rect), &frame, &others, side);
        }
        true
    }

    fn tile_slot_in(
        &mut self,
        (id, rect): (u64, Rect),
        frame: &Rect,
        others: &[(u64, Rect)],
        side: Direction,
    ) {
        let partner = self.tiling.partners.get(&id).copied();
        let area = self.tile_inner(frame);
        let (slot, laid) = tiling::slot_in(&area, &rect, others, side, partner, self.tiling.gap);
        let moves: Vec<(u64, Rect)> = std::iter::once((id, slot))
            .chain(laid)
            .filter(|(moved, to)| {
                let now = others
                    .iter()
                    .find(|(other, _)| other == moved)
                    .map_or(rect, |(_, now)| *now);
                now != *to
            })
            .collect();
        if moves.is_empty() {
            return;
        }
        if moves.iter().any(|(moved, to)| !self.tile_fits(*moved, to)) {
            let _ = self.annotation_notice("These windows do not fit that way");
            return;
        }
        let _ = self.tile_recorded(false, |state| {
            state.tiling.forget(id);
            state.tile_all(&moves);
            Ok(())
        });
    }

    fn tile_dropped(
        &mut self,
        element: &StageWindow,
        (id, from): (u64, CanvasLoc),
        pointer: Point<f64, Logical>,
    ) -> bool {
        let Some(target) = self
            .hovered(element, pointer)
            .filter(|target| self.tiles(target))
        else {
            return false;
        };
        let (Some(anchor), Some(current)) = (
            self.stage.id_of(&target).map(|id| id.0),
            self.tile_rect(&target),
        ) else {
            return false;
        };
        if self.tile_frame_of(&current).is_none() {
            return false;
        }
        let was = self.tile_cell_at(element, from).unwrap_or_else(|| {
            frame_rect(
                self.element_chrome(element),
                from,
                self.requested_element_size(element),
            )
        });
        let grown = self.tile_heirs(id, &was);
        let slot = grown
            .iter()
            .find(|(heir, _)| *heir == anchor)
            .map_or(current, |(_, rect)| *rect);
        let side = tiling::nearest_side(&slot, [pointer.x, pointer.y]);
        let [keep, new] = tiling::halve_toward(&slot, self.tiling.gap, side);
        if !self.tile_fits(anchor, &keep) || !self.tile_fits(id, &new) {
            let _ = self.annotation_notice("These windows do not fit that way");
            return false;
        }
        let _ = self.tile_recorded_from((id, was), |state| {
            state.tiling.forget(id);
            state.tile_all(&grown);
            state.tile_pair(anchor, [keep, new], id);
            state.tile_place(element, &new);
            Ok(())
        });
        true
    }

    fn tile_fits(&self, id: u64, cell: &Rect) -> bool {
        let Some(element) = self.stage.window_by_id(ElementId(id)) else {
            return false;
        };
        let chrome = self.element_chrome(element);
        let room = chrome.content_size(Size::from((cell.w.round() as i32, cell.h.round() as i32)));
        let min = resize_constraints(element, chrome).min;
        min.w <= room.w && min.h <= room.h
    }

    fn tile_swap(&mut self, (a, at): (u64, Rect), (b, bt): (u64, Rect)) {
        if !self.tile_fits(a, &bt) || !self.tile_fits(b, &at) {
            let _ = self.annotation_notice("These windows do not fit in each other's place");
            return;
        }
        let _ = self.tile_recorded(false, |state| {
            state.tile_to(a, &bt);
            state.tile_to(b, &at);
            state.tiling.swap(a, b);
            Ok(())
        });
    }

    pub(crate) fn tile_send(&mut self, window: u64, frame: Id) -> Result<Response, String> {
        let frame = self.tile_frame(frame)?;
        let element = self
            .stage
            .window_by_id(ElementId(window))
            .filter(|element| !element.is_widget() && self.tile_placed(element))
            .cloned()
            .ok_or("that window cannot go into a frame: it is fullscreen, pinned or a widget")?;
        let from = self
            .tile_rect(&element)
            .ok_or("that window has no place on the canvas")?;
        if tiling::majority(&frame, &from) {
            return Ok(Response::Placed { rect: from });
        }
        let mates = self.tile_members(&frame, Some(window));
        let anchor = mates
            .iter()
            .filter(|(.., tiles)| *tiles)
            .max_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
            .map(|(id, ..)| *id);
        self.tile_vacate(window, &from);
        let slot = anchor.and_then(|anchor| {
            let rect = self.tile_rect(self.stage.window_by_id(ElementId(anchor))?)?;
            Some((anchor, rect))
        });
        let rect = match slot {
            Some((anchor, slot)) if self.tiling.auto && self.tiles(&element) => {
                self.tile_pair(anchor, tiling::halve(&slot, self.tiling.gap), window)
            }
            _ => {
                let taken: Vec<Rect> = mates.iter().map(|(_, rect, _)| *rect).collect();
                tiling::free_spot(&self.tile_inner(&frame), &from, &taken, self.tiling.gap)
            }
        };
        self.tile_to(window, &rect);
        Ok(Response::Placed { rect })
    }

    pub(crate) fn tile_grid(&mut self, frame: Id) -> Result<Response, String> {
        let frame = self.tile_frame(frame)?;
        let windows = self.tiles_in(&frame, None);
        let area = self.tile_inner(&frame);
        let gap = self.tiling.gap;
        let columns = tiling::columns(&area, windows.len(), gap);
        let cells = tiling::grid(&area, windows.len(), gap);
        let order = tiling::reading_order(windows, columns);
        let moves: Vec<(u64, Rect)> = order.iter().copied().zip(cells).collect();
        self.tile_all(&moves);
        Ok(Response::Gridded {
            windows: order,
            columns,
        })
    }
}
