use std::collections::HashMap;

use driftly_core::model::{Id, Rect, Shape};
use driftly_core::protocol::Response;
use driftly_core::tiling::{self, Direction};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Point, Size};
use smithay::wayland::seat::WaylandFocus;

use crate::state::{DriftWm, StageWindow, resize_constraints};
use driftwm::config::AppliedWindowRule;
use driftwm::stage::ElementId;
use driftwm::window_ext::{WindowExt, is_dialog};

#[derive(Default)]
pub struct Tiling {
    pub auto: bool,
    pub gap: f64,
    pub padding: f64,
    partners: HashMap<u64, u64>,
    opening: HashMap<ObjectId, Rect>,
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
        let partner = self.partners.remove(&id);
        self.partners.retain(|_, other| *other != id);
        partner
    }
}

fn area(rect: &Rect) -> f64 {
    rect.w * rect.h
}

impl DriftWm {
    fn tile_frames(&self) -> Vec<Rect> {
        self.annotations
            .items
            .iter()
            .filter_map(|item| match self.annotation_canvas_shape(item)? {
                Shape::Frame { rect, .. } => Some(rect),
                _ => None,
            })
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

    fn tile_frame_of(&self, rect: &Rect) -> Option<Rect> {
        self.tile_frames()
            .into_iter()
            .filter(|frame| tiling::majority(frame, rect))
            .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    fn tile_inner(&self, rect: &Rect) -> Rect {
        let pad = self.tiling.padding.min(rect.w / 4.0).min(rect.h / 4.0);
        rect.inflate(-pad, -pad)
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
        element
            .client()
            .is_some_and(|window| !is_dialog(window) && self.tile_placed(element))
    }

    fn tile_rect(&self, element: &StageWindow) -> Option<Rect> {
        let chrome = self.element_chrome(element);
        let at = chrome.frame_loc(self.stage.position_of(element)?);
        let size = chrome.frame_size(self.requested_element_size(element));
        Some(Rect::new(
            f64::from(at.x),
            f64::from(at.y),
            f64::from(size.w),
            f64::from(size.h),
        ))
    }

    fn tile_slot(&self, element: &StageWindow) -> Option<Rect> {
        let surface = element.wl_surface()?;
        self.tiling.opening.get(&surface.id()).copied()
    }

    fn tile_members(&self, frame: &Rect, except: Option<u64>) -> Vec<(u64, Rect, bool)> {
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
            .filter(|(id, rect, _)| Some(*id) != except && tiling::majority(frame, rect))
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
        let chrome = self.element_chrome(&element);
        let frame = Size::from((rect.w.round() as i32, rect.h.round() as i32));
        let wanted = chrome.content_size(frame);
        let size = resize_constraints(&element, chrome).clamp(wanted.w, wanted.h);
        let loc = chrome.content_loc(Point::from((rect.x.round() as i32, rect.y.round() as i32)));
        self.resize_element_to(&element, Size::from(size), loc, false, None);
        if let StageWindow::Client(window) = &element {
            self.pointer_follows(window);
        }
        self.session_store_mark_dirty();
    }

    fn tile_all(&mut self, moves: &[(u64, Rect)]) {
        for (id, rect) in moves {
            self.tile_to(*id, rect);
        }
    }

    fn tile_pair(&mut self, anchor: u64, slot: &Rect, newcomer: u64) -> Rect {
        let [keep, new] = tiling::halve(slot, self.tiling.gap);
        self.tile_to(anchor, &keep);
        self.tiling.partners.insert(newcomer, anchor);
        self.tiling.partners.insert(anchor, newcomer);
        new
    }

    fn tile_vacate(&mut self, id: u64, rect: &Rect) {
        let partner = self.tiling.forget(id);
        if !self.tiling.auto {
            return;
        }
        let Some(frame) = self.tile_frame_of(rect) else {
            return;
        };
        let others = self.tiles_in(&frame, Some(id));
        let grown = tiling::heirs(rect, &others, partner, self.tiling.gap);
        self.tile_all(&grown);
    }

    fn tile_claim(
        &mut self,
        window: &Window,
        root: &WlSurface,
        rule: Option<&AppliedWindowRule>,
        anchor: Option<&StageWindow>,
    ) -> Option<Rect> {
        if !self.tiling.auto
            || is_dialog(window)
            || self.stage.is_fullscreen(window)
            || self.stage.is_fit(window)
            || self.pending_fullscreen.contains_key(root)
            || self.pending_fit.contains(root)
            || rule.is_some_and(|rule| {
                rule.widget.is_some()
                    || rule.pinned_to_screen
                    || rule.position.is_some()
                    || rule.fullscreen == Some(true)
            })
        {
            return None;
        }
        let anchor = anchor?;
        if !self.tiles(anchor) {
            return None;
        }
        let slot = self.tile_rect(anchor)?;
        self.tile_frame_of(&slot)?;
        let anchor = self.stage.id_of(anchor)?.0;
        let id = self.stage.id_of(window)?.0;
        Some(self.tile_pair(anchor, &slot, id))
    }

    pub(crate) fn tile_opening(
        &mut self,
        window: &Window,
        root: &WlSurface,
        rule: Option<AppliedWindowRule>,
        anchor: Option<&StageWindow>,
        placing: bool,
    ) -> (Option<AppliedWindowRule>, bool) {
        let slot = match self.tiling.opening.remove(&root.id()) {
            Some(slot) if placing => slot,
            Some(slot) => {
                if let Some(id) = self.stage.id_of(window) {
                    self.tile_vacate(id.0, &slot);
                }
                return (rule, false);
            }
            None if placing => {
                let Some(slot) = self.tile_claim(window, root, rule.as_ref(), anchor) else {
                    return (rule, false);
                };
                self.tiling.opening.insert(root.id(), slot);
                slot
            }
            None => return (rule, false),
        };
        let at = Point::from((slot.x.round() as i32, slot.y.round() as i32));
        let size = Size::from((slot.w.round() as i32, slot.h.round() as i32));
        let mut rule = rule.unwrap_or_default();
        rule.size = Some((size.w, size.h));
        rule.position = Some(driftwm::canvas::internal_to_rule(at, size));
        (Some(rule), true)
    }

    pub(crate) fn tile_closing(&mut self, window: &Window, fullscreen: bool) {
        let element = StageWindow::Client(window.clone());
        let Some(id) = self.stage.id_of(window).map(|id| id.0) else {
            return;
        };
        let opening = window
            .wl_surface()
            .and_then(|surface| self.tiling.opening.remove(&surface.id()));
        let rect = opening.or_else(|| {
            (!fullscreen && self.tiles(&element))
                .then(|| self.tile_rect(&element))
                .flatten()
        });
        match rect {
            Some(rect) => self.tile_vacate(id, &rect),
            None => {
                self.tiling.forget(id);
            }
        }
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
                self.tile_pair(anchor, &slot, window)
            }
            _ => {
                let taken: Vec<Rect> = mates.iter().map(|(_, rect, _)| *rect).collect();
                tiling::free_spot(&self.tile_inner(&frame), &from, &taken, self.tiling.gap)
            }
        };
        self.tile_to(window, &rect);
        Ok(Response::Placed { rect })
    }

    pub(crate) fn tile_shove(
        &mut self,
        window: u64,
        direction: Direction,
    ) -> Result<Response, String> {
        let from = self
            .stage
            .window_by_id(ElementId(window))
            .filter(|element| self.tiles(element))
            .and_then(|element| self.tile_rect(element))
            .ok_or("no window that can move is focused")?;
        let output = self.active_output().ok_or("driftwm has no output")?;
        let (_, view, zoom) = self.annotation_area(&output);
        let gap = self.tiling.gap;
        let (area, scope) = match self.tile_frame_of(&from) {
            Some(frame) => (self.tile_inner(&frame), frame),
            None => (view.inflate(-gap, -gap), view),
        };
        let others = self.tiles_in(&scope, Some(window));
        let (rect, rest) = tiling::shove(&area, &from, &others, direction, gap, zoom);
        self.tile_to(window, &rect);
        self.tile_all(&rest);
        Ok(Response::Shoved {
            rect,
            others: rest.iter().map(|(id, _)| *id).collect(),
        })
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
