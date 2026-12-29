use driftly_core::model::{MAX_EXTENT, MAX_ITEMS, MAX_TITLE, Rect};
use driftwm::canvas::{CanvasLoc, internal_to_rule};
use driftwm::session::{Origin, SessionEntry};
use driftwm::stage::ElementId;
use smithay::utils::{Point, Size};

use crate::state::{DriftWm, StageWindow, valid_entry_geometry};

impl DriftWm {
    pub(crate) fn create_standin(
        &mut self,
        app_id: &str,
        rect: Rect,
        csd: bool,
    ) -> Result<u64, String> {
        if app_id.is_empty() || app_id.chars().count() > MAX_TITLE {
            return Err(format!("an app id is 1 to {MAX_TITLE} characters"));
        }
        if ![rect.x, rect.y, rect.w, rect.h]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_EXTENT)
        {
            return Err("the rectangle is out of range".into());
        }
        let identity = self.resolve_identity(app_id).ok_or_else(|| {
            format!("'{app_id}' has no launchable .desktop entry, so it cannot be a placeholder")
        })?;
        let frame = Size::from((rect.w.round() as i32, rect.h.round() as i32));
        let loc = CanvasLoc::rounded(Point::from((rect.x, rect.y)));
        let (x, y) = internal_to_rule(loc, frame);
        let entry = SessionEntry {
            id: 0,
            app_id: identity.app_id,
            desktop_id: identity.desktop_id,
            display_name: identity.display_name,
            position: [x, y],
            size: [frame.w, frame.h],
            origin: Origin::Explicit,
            csd,
            focused: false,
            relaunch_command: None,
            relaunch_label: None,
        };
        if !valid_entry_geometry(&entry) {
            return Err(format!(
                "a placeholder is 1 to {} px on each side",
                crate::decorations::MAX_BUFFER_EXTENT
            ));
        }
        let sid = self.materialize_entry(entry);
        self.session_store_mark_dirty();
        self.find_suspended(sid)
            .and_then(|standin| self.stage.id_of(&StageWindow::Suspended(standin)))
            .map(|id| id.0)
            .ok_or_else(|| "the placeholder did not reach the canvas".into())
    }

    pub(crate) fn dismiss_standins(&mut self, ids: &[u64]) -> Result<Vec<u64>, String> {
        if ids.len() > MAX_ITEMS {
            return Err(format!("at most {MAX_ITEMS} placeholders at a time"));
        }
        let mut dismissed = Vec::new();
        for id in ids {
            let standin = self
                .stage
                .window_by_id(ElementId(*id))
                .and_then(|element| element.suspended())
                .map(|standin| standin.id);
            if let Some(standin) = standin
                && !dismissed.contains(id)
            {
                self.dismiss_suspended(standin);
                dismissed.push(*id);
            }
        }
        Ok(dismissed)
    }
}
