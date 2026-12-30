use driftly_core::model::Rect;
use driftly_core::tiling;
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Size};

use super::content_at;
use crate::state::{DriftWm, StageWindow};
use driftwm::canvas::CanvasLoc;
use driftwm::stage::ElementId;

pub(super) struct Filled {
    pub(super) cell: Rect,
    at: CanvasLoc,
    area: Rect,
}

impl Filled {
    pub(super) fn carry(&mut self, by: Point<i32, Logical>) {
        let (dx, dy) = (f64::from(by.x), f64::from(by.y));
        self.cell = self.cell.translate(dx, dy);
        self.area = self.area.translate(dx, dy);
        self.at += by;
    }
}

impl DriftWm {
    pub(super) fn tile_cell_at(&self, element: &StageWindow, at: CanvasLoc) -> Option<Rect> {
        if self.tiling.filled.is_empty() {
            return None;
        }
        let id = self.stage.id_of(element)?.0;
        let filled = self.tiling.filled.get(&id)?;
        let taken = self.stage.is_fit(element) || self.stage.is_fill(element);
        let framed = self
            .tile_frame_of(&filled.cell)
            .is_some_and(|frame| self.tile_inner(&frame) == filled.area);
        (filled.at == at && framed && !taken).then_some(filled.cell)
    }

    pub(super) fn tile_cell(&self, element: &StageWindow) -> Option<Rect> {
        self.tile_cell_at(element, self.stage.position_of(element)?)
    }

    fn tile_fill_lapsed(&mut self, id: u64) -> bool {
        if !self.tiling.filled.contains_key(&id) {
            return false;
        }
        let Some(element) = self.stage.window_by_id(ElementId(id)).cloned() else {
            self.tiling.filled.remove(&id);
            return false;
        };
        if self.tile_cell(&element).is_some() {
            return false;
        }
        self.tiling.filled.remove(&id);
        match &element {
            StageWindow::Client(window) if !self.stage.is_fit(window) => {
                self.tile_maximized(window, false);
                true
            }
            _ => false,
        }
    }

    pub(super) fn tile_maximized(&self, window: &Window, on: bool) {
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        let changed = toplevel.with_pending_state(|state| {
            if state.states.contains(State::Maximized) == on {
                return false;
            }
            if on {
                state.states.set(State::Maximized);
            } else {
                state.states.unset(State::Maximized);
            }
            true
        });
        if changed {
            toplevel.send_configure();
        }
    }

    pub(super) fn tile_unfill(&mut self, id: u64, cell: &Rect) {
        self.tiling.filled.remove(&id);
        if let Some(element) = self.stage.window_by_id(ElementId(id)).cloned() {
            self.tile_place(&element, cell);
        }
    }

    pub(crate) fn tile_fill_check(&mut self) {
        let ids: Vec<u64> = self.tiling.filled.keys().copied().collect();
        for id in ids {
            self.tile_fill_lapsed(id);
        }
    }

    pub(super) fn tile_unfill_in(&mut self, rects: impl IntoIterator<Item = Rect>) {
        self.tile_fill_check();
        if self.tiling.filled.is_empty() {
            return;
        }
        let frames: Vec<Rect> = rects
            .into_iter()
            .filter_map(|rect| self.tile_frame_of(&rect))
            .collect();
        let ended: Vec<(u64, Rect)> = self
            .tiling
            .filled
            .iter()
            .filter(|(_, filled)| {
                frames
                    .iter()
                    .any(|frame| tiling::majority(frame, &filled.cell))
            })
            .map(|(id, filled)| (*id, filled.cell))
            .collect();
        for (id, cell) in ended {
            self.tile_unfill(id, &cell);
        }
    }

    pub(crate) fn tile_fill(&mut self, window: &Window, fill: Option<bool>) -> bool {
        let element = StageWindow::Client(window.clone());
        let Some(id) = self.stage.id_of(window).map(|id| id.0) else {
            return false;
        };
        let entering = fill != Some(false) && !self.stage.is_fit(window);
        if entering && self.driftly_lock_refused(window) {
            if let Some(toplevel) = window.toplevel() {
                toplevel.send_configure();
            }
            return true;
        }
        let lapsed = self.tile_fill_lapsed(id);
        if let Some(cell) = self.tile_cell(&element) {
            match fill {
                Some(true) => {
                    if let Some(toplevel) = window.toplevel() {
                        toplevel.send_configure();
                    }
                }
                _ => self.tile_unfill(id, &cell),
            }
            return true;
        }
        if fill == Some(false) {
            return lapsed;
        }
        if self.stage.is_fit(window) || !self.tiles(&element) {
            return false;
        }
        let Some(cell) = self.tile_rect(&element) else {
            return false;
        };
        let Some(frame) = self.tile_frame_of(&cell) else {
            return false;
        };
        let area = self.tile_inner(&frame);
        self.tile_to(id, &area);
        let Some(at) = self.stage.position_of(&element) else {
            return false;
        };
        self.tiling.filled.insert(id, Filled { cell, at, area });
        self.tile_maximized(window, true);
        self.raise_and_focus(window, SERIAL_COUNTER.next_serial());
        true
    }

    pub(crate) fn tile_filled_rect(
        &self,
        window: &Window,
    ) -> Option<(CanvasLoc, Size<i32, Logical>)> {
        let cell = self.tile_cell(&StageWindow::Client(window.clone()))?;
        let chrome = self.element_chrome(window);
        let size = Size::from((cell.w.round() as i32, cell.h.round() as i32));
        Some((content_at(chrome, &cell), chrome.content_size(size)))
    }
}
