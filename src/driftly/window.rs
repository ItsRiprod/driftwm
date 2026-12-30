use std::sync::Mutex;

use driftly_core::protocol::{Response, SizeLock};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;

use crate::ipc::protocol::{Response as IpcResponse, WindowSelector};
use crate::state::{DriftWm, StageWindow, output_logical_size};

struct Locked(Mutex<Option<SizeLock>>);

pub fn size_lock(window: &Window) -> Option<SizeLock> {
    let surface = window.wl_surface()?;
    with_states(&surface, |states| {
        states
            .data_map
            .get::<Locked>()
            .and_then(|locked| *locked.0.lock().unwrap())
    })
}

fn set_size_lock(window: &Window, lock: Option<SizeLock>) {
    let Some(surface) = window.wl_surface() else {
        return;
    };
    with_states(&surface, |states| {
        states
            .data_map
            .insert_if_missing_threadsafe(|| Locked(Mutex::new(None)));
        if let Some(locked) = states.data_map.get::<Locked>() {
            *locked.0.lock().unwrap() = lock;
        }
    });
}

fn refusal(lock: SizeLock) -> &'static str {
    match lock {
        SizeLock::Size => "Size locked",
        SizeLock::Ratio => "Ratio locked",
    }
}

impl DriftWm {
    fn driftly_window_target(&self) -> Option<Window> {
        self.focused_window().or_else(|| {
            self.stage
                .focus_history()
                .iter()
                .find_map(|window| window.client())
                .cloned()
        })
    }

    pub(crate) fn driftly_lock_refused(&mut self, window: &Window) -> bool {
        let Some(lock) = size_lock(window) else {
            return false;
        };
        let _ = self.annotation_notice(refusal(lock));
        true
    }

    pub(crate) fn driftly_size_locked(&mut self, element: &StageWindow) -> bool {
        let locked = element
            .client()
            .is_some_and(|window| size_lock(window) == Some(SizeLock::Size));
        if locked {
            let _ = self.annotation_notice(refusal(SizeLock::Size));
        }
        locked
    }

    pub(crate) fn driftly_window_lock(
        &mut self,
        set: bool,
        lock: Option<SizeLock>,
    ) -> Result<Response, String> {
        let window = self.driftly_window_target().ok_or("no focused window")?;
        let id = self.stage.id_of(&window).ok_or("no focused window")?.0;
        if set {
            if lock.is_some() {
                self.tile_release(&StageWindow::Client(window.clone()));
            }
            set_size_lock(&window, lock);
        }
        Ok(Response::WindowLock {
            window: id,
            lock: size_lock(&window),
        })
    }

    pub(crate) fn driftly_window_size(
        &mut self,
        width: i32,
        height: i32,
    ) -> Result<Response, String> {
        let window = self.driftly_window_target().ok_or("no focused window")?;
        let id = self.stage.id_of(&window).ok_or("no focused window")?.0;
        if let Some(lock) = size_lock(&window) {
            let text = refusal(lock);
            self.annotation_notice(text)?;
            return Ok(Response::Notice { text: text.into() });
        }
        let element = StageWindow::Client(window);
        let chrome = self.reported_chrome(&element);
        let frame = chrome.frame_size(Size::from((width, height)));
        let IpcResponse::Size { width, height } =
            crate::ipc::cmd_resize(Some(WindowSelector::Id(id)), Some((frame.w, frame.h)), self)?
        else {
            return Err("the resize gave no size".into());
        };
        let given = chrome.content_size(Size::from((width, height)));
        if let Some(output) = self.active_output()
            && let Some(loc) = self.stage.position_of(&element)
        {
            let at = chrome.frame_loc(loc);
            let center = Point::<f64, Logical>::from((
                at.x() + f64::from(width) / 2.0,
                at.y() + f64::from(height) / 2.0,
            ));
            let view = output_logical_size(&output).to_f64();
            let middle = Point::from((view.w / 2.0, view.h / 2.0));
            self.set_camera_anchor(&output, center, middle, 1.0);
        }
        Ok(Response::WindowSize {
            window: id,
            size: [given.w, given.h],
        })
    }
}
