use smithay::desktop::Window;

use crate::state::DriftWm;

impl DriftWm {
    pub fn activate_window_on_active_output(&mut self, window: &Window) {
        let bound_to_its_output = self.is_pinned(window) || self.is_window_fullscreen(window);
        match self.active_output() {
            Some(active) if !bound_to_its_output => self.activate_window_on(window, &active),
            _ => self.activate_window_output_local(window),
        }
    }
}
