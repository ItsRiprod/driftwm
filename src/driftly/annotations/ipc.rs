use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use driftly_core::model::{MAX_EXTENT, MIN_SIZE, Rect};
use driftly_core::protocol::{Event, MAX_HINT, Pick, PickMode, Request, Response};
use serde::Serialize;
use smithay::output::Output;

use crate::ipc::protocol::Response as Reply;
use crate::state::DriftWm;

const EVENT_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Serialize)]
enum Pushed<'a> {
    Annotation(&'a Event),
}

impl DriftWm {
    pub(crate) fn emit_annotation(&mut self, event: &Event) {
        let Ok(mut line) = serde_json::to_vec(&Pushed::Annotation(event)) else {
            return;
        };
        line.push(b'\n');
        let deadline = Instant::now() + EVENT_TIMEOUT;
        let before = self.annotations.subscribers.len();
        self.annotations.subscribers.retain(|(_, stream)| {
            crate::ipc::write_line(stream, &line, deadline)
                .inspect_err(|e| tracing::debug!("annotations: dropping a subscriber: {e}"))
                .is_ok()
        });
        if self.annotations.subscribers.len() < before {
            self.end_annotation_mode();
        }
        if self.annotations.subscribers.is_empty() {
            self.cancel_annotation_pick();
        }
    }

    pub(crate) fn annotation_config_reloaded(&mut self) {
        if !self.annotations.subscribers.is_empty() {
            self.emit_annotation(&Event::ConfigReloaded);
        }
    }

    pub(crate) fn annotation_workspace(&mut self, name: &str) -> bool {
        if self.annotations.subscribers.is_empty() {
            return false;
        }
        self.emit_annotation(&Event::Workspace { name: name.into() });
        true
    }

    pub(crate) fn annotation_client_gone(&mut self, fd: RawFd) {
        let before = self.annotations.subscribers.len();
        self.annotations
            .subscribers
            .retain(|(known, _)| *known != fd);
        if self.annotations.subscribers.len() < before {
            self.end_annotation_mode();
        }
        if before > 0 && self.annotations.subscribers.is_empty() {
            self.close_annotation_menu();
            self.cancel_annotation_pick();
            self.drop_annotation_edit();
            self.annotation_laser(false);
            self.annotations.locked = false;
            self.annotations.hidden = false;
        }
    }

    fn start_pick(&mut self, pick: Pick) -> Result<(), String> {
        if self.annotations.subscribers.is_empty() {
            return Err("nothing is subscribed to receive the pick".into());
        }
        if pick.hint.chars().count() > MAX_HINT {
            return Err(format!("a hint is at most {MAX_HINT} characters"));
        }
        match &pick.mode {
            PickMode::Draw { style, .. }
                if !(style.width.is_finite() && (0.5..=64.0).contains(&style.width)) =>
            {
                return Err("the width must be 0.5 to 64".into());
            }
            PickMode::Place { size }
                if !size
                    .iter()
                    .all(|side| side.is_finite() && (MIN_SIZE..=MAX_EXTENT).contains(side)) =>
            {
                return Err(format!(
                    "a placed rectangle is {MIN_SIZE} to {MAX_EXTENT} px on each side"
                ));
            }
            _ => {}
        }
        self.begin_annotation_pick(pick)
    }

    pub(crate) fn annotation_area(&self, output: &Output) -> (Rect, Rect, f64) {
        let (camera, zoom) = self.landing_view_on(output);
        let usable = self.usable_area_on(output);
        let usable = Rect::new(
            f64::from(usable.loc.x),
            f64::from(usable.loc.y),
            f64::from(usable.size.w),
            f64::from(usable.size.h),
        );
        let area = Rect::new(
            camera.x + usable.x / zoom,
            camera.y + usable.y / zoom,
            usable.w / zoom,
            usable.h / zoom,
        );
        (usable, area, zoom)
    }

    fn annotation_view(&self) -> Result<Response, String> {
        let output = self.active_output().ok_or("driftwm has no output")?;
        let (usable, area, zoom) = self.annotation_area(&output);
        let size = crate::state::output_logical_size(&output);
        Ok(Response::View {
            output: output.name(),
            size: [f64::from(size.w), f64::from(size.h)],
            zoom,
            usable,
            area,
        })
    }

    fn annotate(&mut self, request: Request) -> Result<Response, String> {
        match request {
            Request::Set { items } => {
                let revision = self.annotations.set(items)?;
                self.tile_fill_check();
                self.mark_all_dirty();
                return Ok(Response::Revision { revision });
            }
            Request::Patch { base, patch } => {
                let layouts = self.tile_layouts();
                let revision = self.annotations.patch(base, patch)?;
                self.tile_reshaped(layouts);
                self.mark_all_dirty();
                return Ok(Response::Revision { revision });
            }
            Request::Select { ids } => self.annotations.select(ids)?,
            Request::Ui {
                scale,
                code_theme,
                runners,
                keys,
            } => {
                if !(scale.is_finite() && (0.25..=8.0).contains(&scale)) {
                    return Err("the scale must be 0.25 to 8".into());
                }
                self.annotations.keys = super::mode::parse(&keys)?;
                self.annotations.ui_scale = scale;
                self.annotations.texts.get_mut().theme = code_theme;
                self.annotations.runners(runners);
                self.annotations.drop_chrome();
            }
            Request::Pick { pick } => self.start_pick(pick)?,
            Request::CancelPick => self.cancel_annotation_pick(),
            Request::Edit { id: Some(id), at } => self.begin_annotation_edit(id, at)?,
            Request::Edit { id: None, .. } => self.finish_annotation_edit(),
            Request::Flags { locked, hidden } => {
                self.annotations.locked = locked;
                self.annotations.hidden = hidden;
                self.annotations.drop_chrome();
            }
            Request::Laser { on } => self.annotation_laser(on),
            Request::Pointer => {
                let at = self.seat.get_pointer().unwrap().current_location();
                return Ok(Response::Pointer {
                    at: [at.x, at.y],
                    window: self.window_ref_under(at),
                });
            }
            Request::PasteText => self.paste_annotation_text()?,
            Request::View => return self.annotation_view(),
            Request::Query => {
                return Ok(Response::Items {
                    items: self.annotation_query(),
                });
            }
            Request::Window { id } => {
                return Ok(Response::Window {
                    window: self.annotation_window_ref(id),
                });
            }
            Request::Standin { app_id, rect, csd } => {
                let id = self.create_standin(&app_id, rect, csd)?;
                self.mark_all_dirty();
                return Ok(Response::Standin { id });
            }
            Request::Dismiss { ids } => {
                let ids = self.dismiss_standins(&ids)?;
                self.mark_all_dirty();
                return Ok(Response::Dismissed { ids });
            }
            Request::Tiling { auto, gap, padding } => {
                self.tiling.configure(auto, gap, padding)?;
            }
            Request::Send {
                window,
                frame,
                follow,
            } => {
                let placed = self.tile_recorded(follow, |state| state.tile_send(window, frame))?;
                self.mark_all_dirty();
                return Ok(placed);
            }
            Request::Grid { frame } => {
                let gridded = self.tile_recorded(false, |state| state.tile_grid(frame))?;
                self.mark_all_dirty();
                return Ok(gridded);
            }
            Request::Carry { carried } => self.tile_carry_back(&carried)?,
            Request::LayoutUndo | Request::LayoutRedo => {
                let restored = self.tile_undo(request == Request::LayoutRedo)?;
                self.mark_all_dirty();
                return Ok(restored);
            }
            Request::Notice { text, seconds } => self.annotation_notice_for(&text, seconds)?,
            Request::Menu { menu: Some(menu) } => self.open_annotation_menu(menu)?,
            Request::Menu { menu: None } => self.close_annotation_menu(),
            Request::Mode { on, pen } => self.set_annotation_mode(on.then_some(pen))?,
            Request::Typing => {
                return Ok(Response::Typing {
                    typing: self.annotation_typing(),
                });
            }
            Request::Outputs => {
                return Ok(Response::Outputs {
                    outputs: self.driftly_monitors(),
                });
            }
            Request::WindowSize { width, height } => {
                return self.driftly_window_size(width, height);
            }
            Request::WindowLock { set, lock } => return self.driftly_window_lock(set, lock),
            Request::Subscribe => unreachable!("Subscribe needs the stream"),
        }
        self.mark_all_dirty();
        Ok(Response::Done)
    }
}

pub(crate) fn serve(stream: &UnixStream, request: Request, state: &mut DriftWm) -> io::Result<()> {
    let reply = if request == Request::Subscribe {
        match stream.try_clone() {
            Ok(clone) => {
                let fd = stream.as_raw_fd();
                state
                    .annotations
                    .subscribers
                    .retain(|(known, _)| *known != fd);
                state.annotations.subscribers.push((fd, clone));
                Ok(Response::Done)
            }
            Err(e) => Err(format!("cannot subscribe: {e}")),
        }
    } else {
        let reply = state.annotate(request);
        state.revalidate_annotation_menu();
        reply
    };
    crate::ipc::write_reply(stream, &reply.map(Reply::Annotations))
}
