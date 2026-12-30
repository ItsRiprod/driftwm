use driftly_core::model::{MAX_EXTENT, Rect};
use driftly_core::protocol::{Carried, CarriedWindow};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point};
use smithay::wayland::seat::WaylandFocus;

use crate::state::DriftWm;
use driftwm::stage::ElementId;

const STILL: f64 = 0.5;

impl DriftWm {
    pub(crate) fn tile_inside(&self, frame: &Rect) -> Vec<CarriedWindow> {
        self.tile_members(frame, None)
            .into_iter()
            .filter_map(|(id, ..)| {
                let element = self.stage.window_by_id(ElementId(id))?;
                let at = self.stage.position_of(element)?;
                Some(CarriedWindow {
                    id,
                    at: [at.x(), at.y()],
                })
            })
            .collect()
    }

    pub(crate) fn tile_carry(&mut self, windows: &[CarriedWindow], by: Point<i32, Logical>) {
        if by == Point::from((0, 0)) {
            return;
        }
        for CarriedWindow { id, .. } in windows {
            let Some(element) = self.stage.window_by_id(ElementId(*id)).cloned() else {
                continue;
            };
            if !self.is_canvas_window(&element) || self.stage.is_fit(&element) {
                continue;
            }
            let Some(at) = self.stage.position_of(&element) else {
                continue;
            };
            self.end_element_animation(&element);
            self.stage.set_position(&element, at + by);
            if let Some(filled) = self.tiling.filled.get_mut(id) {
                filled.carry(by);
            }
            if let Some(slot) = element
                .wl_surface()
                .and_then(|surface| self.tiling.opening.get_mut(&surface.id()))
            {
                *slot = slot.translate(f64::from(by.x), f64::from(by.y));
            }
        }
        self.mark_all_dirty();
    }

    pub(crate) fn tile_carry_back(&mut self, carried: &Carried) -> Result<(), String> {
        if !carried
            .by
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_EXTENT)
        {
            return Err("the shift is out of range".into());
        }
        let still: Vec<CarriedWindow> = carried
            .windows
            .iter()
            .filter(|window| {
                self.stage
                    .window_by_id(ElementId(window.id))
                    .and_then(|element| self.stage.position_of(element))
                    .is_some_and(|at| {
                        (at.x() - window.at[0]).abs() <= STILL
                            && (at.y() - window.at[1]).abs() <= STILL
                    })
            })
            .cloned()
            .collect();
        let by = carried.by.map(|value| value.round() as i32);
        self.tile_carry(&still, (by[0], by[1]).into());
        self.tile_carried(&still);
        Ok(())
    }

    pub(crate) fn tile_carried(&mut self, windows: &[CarriedWindow]) {
        for CarriedWindow { id, .. } in windows {
            if let Some(element) = self.stage.window_by_id(ElementId(*id)).cloned() {
                self.cache_moved_snap_rect(&element);
            }
        }
        self.session_store_mark_dirty();
    }
}
