use driftly_core::model::Rect;
use driftly_core::tiling;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Size};

use super::{content_at, frame_rect};
use crate::driftly::annotations::shows_at;
use crate::state::{DriftWm, PointerOver, StageWindow};
use driftwm::canvas::Chrome;
use driftwm::config::AppliedWindowRule;
use driftwm::window_ext::is_dialog;

impl DriftWm {
    fn hovered(&self, placing: &Window) -> Option<StageWindow> {
        if self.session_lock.is_locked() || !matches!(self.pointer_over, PointerOver::Canvas) {
            return None;
        }
        let at = self.seat.get_pointer()?.current_location();
        let (element, _) = self.topmost_under(at, |element, hit| {
            element != placing && shows_at(element, hit)
        })?;
        (!self.element_under_interactive_grab(&element)).then_some(element)
    }

    fn tile_claim(
        &mut self,
        window: &Window,
        root: &WlSurface,
        rule: Option<&AppliedWindowRule>,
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
        let anchor = self.hovered(window)?;
        if !self.tiles(&anchor) {
            return None;
        }
        let slot = self.tile_rect(&anchor)?;
        self.tile_frame_of(&slot)?;
        let anchor = self.stage.id_of(&anchor)?.0;
        let id = self.stage.id_of(window)?.0;
        Some(self.tile_pair(anchor, &slot, id))
    }

    pub(crate) fn tile_opening(
        &mut self,
        window: &Window,
        root: &WlSurface,
        rule: Option<AppliedWindowRule>,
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
                let Some(slot) = self.tile_claim(window, root, rule.as_ref()) else {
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

    pub(crate) fn opening_spot(
        &self,
        placing: &Window,
        pos: (i32, i32),
        size: Size<i32, Logical>,
        chrome: Chrome,
    ) -> (i32, i32) {
        let (Some(output), Some(pointer)) = (self.active_output(), self.seat.get_pointer()) else {
            return pos;
        };
        let cursor = pointer.current_location();
        let wanted = frame_rect(chrome, Point::from(pos), size);
        let except = self.stage.id_of(placing).map(|id| id.0);
        let taken: Vec<Rect> = self
            .tile_occupied(except)
            .into_iter()
            .map(|(_, rect, _)| rect)
            .collect();
        let (_, view, _) = self.annotation_area(&output);
        self.tile_frame_at(cursor)
            .map(Some)
            .into_iter()
            .chain([None])
            .map(|frame| self.tile_area(frame, view).0)
            .find_map(|area| {
                tiling::nearest_free(
                    &area,
                    [wanted.w, wanted.h],
                    &taken,
                    self.tiling.gap,
                    [cursor.x, cursor.y],
                )
            })
            .map(|spot| {
                let loc = content_at(chrome, &spot);
                (loc.x, loc.y)
            })
            .unwrap_or(pos)
    }
}
