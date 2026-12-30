use std::cell::RefCell;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

use driftly_core::fence;
use driftly_core::markdown::Lines;
use driftly_core::model::{Id, Point, Rect, Shape};
use driftly_core::protocol::{Event, Typed};
use smithay::backend::input::AxisSource;
use smithay::input::SeatHandler;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::{
    ButtonEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction, generic::Generic};
use smithay::utils::{Logical, Point as SmithayPoint};
use smithay::wayland::selection::data_device::{
    SelectionRequestError, request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::{SelectionSource, SelectionTarget};

use super::editor::{Key, TextKind, TextView, Typeset, key_for};
use super::rewrite::Position;
use super::{Editing, Laser};
use crate::state::DriftWm;

const MAX_PASTE: usize = 1 << 20;
const PASTE_WAIT: Duration = Duration::from_secs(3);
const TEXT_MIME_TYPES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
];
type Pasted = dyn FnOnce(&mut DriftWm, String);
const LASER_TICK: Duration = Duration::from_millis(16);
const EDGE_TICK: Duration = Duration::from_millis(16);
const WHEEL_NOTCH: f64 = 15.0;
const WHEEL_ROWS: f64 = 3.0;
const LASER_FADE: Duration = Duration::from_millis(600);
const LASER_POINTS: usize = 96;

pub struct EditGrab {
    pub start_data: GrabStartData<DriftWm>,
    origin: [f64; 2],
}

impl EditGrab {
    fn point(&self, data: &mut DriftWm, location: SmithayPoint<f64, Logical>, drag: bool) {
        let Some(id) = data.annotations.editing.as_ref().map(|editing| editing.id) else {
            return;
        };
        let (x, y) = (location.x - self.origin[0], location.y - self.origin[1]);
        let beyond = data
            .annotations
            .texts
            .borrow_mut()
            .get_mut(id)
            .map_or(0.0, |view| {
                view.point(x, y, drag);
                view.beyond(y)
            });
        if drag && beyond != 0.0 {
            data.edge_scroll(self.origin);
        }
        data.mark_all_dirty();
    }
}

impl PointerGrab<DriftWm> for EditGrab {
    fn motion(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        _focus: Option<(
            <DriftWm as SeatHandler>::PointerFocus,
            SmithayPoint<f64, Logical>,
        )>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        self.point(data, event.location, true);
    }

    fn button(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, data: &mut DriftWm) {
        data.annotations.grab_active = false;
        data.stop_edge_scroll();
    }

    crate::grabs::forward_pointer_grab_methods!();
}

impl DriftWm {
    pub(crate) fn begin_annotation_edit(
        &mut self,
        id: Id,
        at: Option<Point>,
    ) -> Result<(), String> {
        let item = self
            .annotations
            .item(id)
            .ok_or_else(|| format!("there is no item {id}"))?;
        let text = item
            .shape
            .text()
            .ok_or_else(|| format!("item {id} has no text"))?
            .to_string();
        let font_size = item.style.font_size;
        let typeset = Typeset::of(&item.shape);
        if self.annotations.subscribers.is_empty() {
            return Err("nothing is subscribed to receive the text".into());
        }
        self.close_annotation_menu();
        self.finish_annotation_edit();
        self.cancel_annotation_pick();
        let scale = self.decoration_scale;
        self.annotations
            .texts
            .borrow_mut()
            .view(id, &text, &typeset, font_size, scale, false)
            .ok_or("fonts are not loaded yet")?
            .begin();
        self.annotations.editing = Some(Editing {
            id,
            repeat: None,
            drag: None,
        });
        if let (Some(at), Some(rect)) = (at, self.annotation_edit_rect()) {
            self.with_edited(|view| view.point(at[0] - rect.x, at[1] - rect.y, false));
        }
        self.mark_all_dirty();
        Ok(())
    }

    pub(crate) fn drop_annotation_edit(&mut self) -> Option<(Id, String)> {
        let editing = self.annotations.editing.take()?;
        for token in editing.repeat.into_iter().chain(editing.drag) {
            self.loop_handle.remove(token);
        }
        let text = self
            .annotations
            .texts
            .borrow_mut()
            .get_mut(editing.id)
            .map(|view| view.text());
        self.annotations.drop_chrome();
        self.mark_all_dirty();
        Some((editing.id, text?))
    }

    pub(crate) fn finish_annotation_edit(&mut self) {
        if let Some((id, text)) = self.drop_annotation_edit() {
            self.commit_annotation_text(id, text);
        }
    }

    pub(crate) fn commit_annotation_text(&mut self, id: Id, text: String) {
        let Some(item) = self.annotations.items.iter_mut().find(|item| item.id == id) else {
            return;
        };
        let text = match item.shape {
            Shape::Note { .. } => text,
            _ => text.replace('\n', " "),
        };
        let text: String = text.chars().take(item.shape.text_limit()).collect();
        item.shape.set_text(text.clone());
        self.annotations.arrived(|changed| changed == id);
        let revision = self.annotations.revise();
        self.emit_annotation(&Event::Edited { id, text, revision });
    }

    fn with_edited<R>(&self, f: impl FnOnce(&mut TextView) -> R) -> Option<R> {
        let id = self.annotations.editing.as_ref()?.id;
        self.annotations.texts.borrow_mut().get_mut(id).map(f)
    }

    pub(crate) fn annotation_typing(&self) -> Option<Typed> {
        let id = self.annotations.editing.as_ref()?.id;
        if !self.edited_is_note() {
            return None;
        }
        let (text, cursor) = self.with_edited(|view| view.typed())?;
        Some(Typed { id, text, cursor })
    }

    fn typed_run_block(&self) -> Option<(Id, usize)> {
        let typed = self.annotation_typing()?;
        let line = Lines::of(&typed.text).line(typed.cursor.min(typed.text.len()));
        fence::run_blocks(&typed.text)
            .into_iter()
            .find(|run| run.lines.contains(&line))
            .map(|run| (typed.id, run.ordinal))
    }

    fn edited_is_note(&self) -> bool {
        self.annotations
            .editing
            .as_ref()
            .and_then(|editing| self.annotations.item(editing.id))
            .is_some_and(|item| matches!(item.shape, Shape::Note { .. }))
    }

    fn room_left(&self) -> usize {
        let limit = self
            .annotations
            .editing
            .as_ref()
            .and_then(|editing| self.annotations.item(editing.id))
            .map_or(0, |item| item.shape.text_limit());
        let used = self
            .with_edited(|view| view.text().chars().count())
            .unwrap_or(limit);
        limit.saturating_sub(used)
    }

    fn apply_edit_key(&mut self, key: Key) {
        let room = self.room_left();
        if matches!(key, Key::Insert(_) | Key::Enter | Key::ShiftEnter) && room == 0 {
            return;
        }
        self.with_edited(|view| view.apply(key, room));
        self.mark_all_dirty();
    }

    pub(crate) fn annotation_edit_key(
        &mut self,
        modifiers: &ModifiersState,
        sym: Keysym,
        keycode: u32,
    ) -> bool {
        if sym.is_modifier_key() || self.config.lookup(modifiers, sym).is_some() {
            return false;
        }
        if let Some(token) = self
            .annotations
            .editing
            .as_mut()
            .and_then(|editing| editing.repeat.take())
        {
            self.loop_handle.remove(token);
        }
        let note = self.edited_is_note();
        match sym.raw() {
            keysyms::KEY_Escape => self.finish_annotation_edit(),
            keysyms::KEY_Return | keysyms::KEY_KP_Enter if note && modifiers.ctrl => {
                match self.typed_run_block() {
                    Some((id, block)) => self.emit_annotation(&Event::RunWanted { id, block }),
                    None => self.finish_annotation_edit(),
                }
            }
            keysyms::KEY_Return | keysyms::KEY_KP_Enter if !note => {
                self.finish_annotation_edit();
            }
            keysyms::KEY_z | keysyms::KEY_Z if modifiers.ctrl => {
                if self
                    .with_edited(|view| view.undo(modifiers.shift))
                    .unwrap_or(false)
                {
                    self.mark_all_dirty();
                }
            }
            keysyms::KEY_v if modifiers.ctrl => self.paste_into_edit(),
            keysyms::KEY_c if modifiers.ctrl => {
                if let Some(text) = self.with_edited(|view| view.selected()).flatten() {
                    self.copy_from_edit(text);
                }
            }
            keysyms::KEY_x if modifiers.ctrl => {
                if let Some(text) = self.with_edited(|view| view.cut()).flatten() {
                    self.copy_from_edit(text);
                    self.mark_all_dirty();
                }
            }
            _ => {
                if let Some(key) = key_for(modifiers, sym) {
                    self.apply_edit_key(key);
                    self.arm_edit_repeat(key, keycode);
                }
            }
        }
        true
    }

    fn arm_edit_repeat(&mut self, key: Key, keycode: u32) {
        let delay = Duration::from_millis(self.config.repeat_delay.max(1) as u64);
        let rate = Duration::from_millis(1000 / self.config.repeat_rate.max(1) as u64);
        let timer = Timer::from_duration(delay);
        let token = self
            .loop_handle
            .insert_source(timer, move |_, _, state: &mut DriftWm| {
                let held = state.seat.get_keyboard().is_some_and(|keyboard| {
                    keyboard
                        .pressed_keys()
                        .into_iter()
                        .any(|pressed| u32::from(pressed) == keycode)
                });
                if !held || state.annotations.editing.is_none() {
                    if let Some(editing) = &mut state.annotations.editing {
                        editing.repeat = None;
                    }
                    return TimeoutAction::Drop;
                }
                state.apply_edit_key(key);
                TimeoutAction::ToDuration(rate)
            })
            .ok();
        if let Some(editing) = &mut self.annotations.editing {
            editing.repeat = token;
        }
    }

    fn edge_scroll(&mut self, origin: [f64; 2]) {
        if self
            .annotations
            .editing
            .as_ref()
            .is_none_or(|editing| editing.drag.is_some())
        {
            return;
        }
        let token = self
            .loop_handle
            .insert_source(
                Timer::from_duration(EDGE_TICK),
                move |_, _, state: &mut DriftWm| {
                    let at = state.seat.get_pointer().unwrap().current_location();
                    let scrolled = state.annotations.grab_active
                        && state
                            .with_edited(|view| {
                                view.drag_scroll(at.x - origin[0], at.y - origin[1])
                            })
                            .unwrap_or(false);
                    if !scrolled {
                        if let Some(editing) = &mut state.annotations.editing {
                            editing.drag = None;
                        }
                        return TimeoutAction::Drop;
                    }
                    state.mark_all_dirty();
                    TimeoutAction::ToDuration(EDGE_TICK)
                },
            )
            .ok();
        if let Some(editing) = &mut self.annotations.editing {
            editing.drag = token;
        }
    }

    fn stop_edge_scroll(&mut self) {
        if let Some(token) = self
            .annotations
            .editing
            .as_mut()
            .and_then(|editing| editing.drag.take())
        {
            self.loop_handle.remove(token);
        }
    }

    pub(crate) fn annotation_scroll(
        &mut self,
        at: SmithayPoint<f64, Logical>,
        modifiers: &ModifiersState,
        source: AxisSource,
        amount: Option<f64>,
    ) -> bool {
        if modifiers.ctrl || modifiers.alt || modifiers.shift || modifiers.logo {
            return false;
        }
        if !self.edited_is_note()
            || !self
                .annotation_edit_rect()
                .is_some_and(|rect| rect.contains([at.x, at.y]))
        {
            return false;
        }
        let amount = amount.unwrap_or(0.0);
        let (speed, zoom) = (self.config.trackpad_speed, self.zoom());
        let scrolled = self
            .with_edited(|view| {
                if !view.scrolls() {
                    return false;
                }
                let delta = match source {
                    AxisSource::Wheel | AxisSource::WheelTilt => {
                        amount / WHEEL_NOTCH * WHEEL_ROWS * view.row()
                    }
                    _ => amount * speed / zoom,
                };
                view.scroll_by(delta);
                true
            })
            .unwrap_or(false);
        if scrolled {
            self.mark_all_dirty();
        }
        scrolled
    }

    fn copy_from_edit(&mut self, text: String) {
        self.annotations.clipboard = text;
        set_data_device_selection(
            &self.display_handle,
            &self.seat,
            TEXT_MIME_TYPES
                .iter()
                .map(|mime| (*mime).to_string())
                .collect(),
            (),
        );
        self.emit_annotation(&Event::ClipboardChanged);
    }

    pub(crate) fn annotation_send_selection(&mut self, fd: OwnedFd) {
        let bytes = self.annotations.clipboard.clone().into_bytes();
        let spawned = std::thread::Builder::new()
            .name("driftwm-annotation-copy".into())
            .spawn(move || {
                let _ = std::fs::File::from(fd).write_all(&bytes);
            });
        if let Err(e) = spawned {
            tracing::warn!("annotations: cannot serve the clipboard: {e}");
        }
    }

    fn insert_into_edit(&mut self, text: &str) {
        let room = self.room_left();
        let note = self.edited_is_note();
        let text: String = text
            .chars()
            .filter(|c| *c != '\r')
            .map(|c| if c == '\n' && !note { ' ' } else { c })
            .take(room)
            .collect();
        self.with_edited(|view| view.insert(&text));
        self.mark_all_dirty();
    }

    fn paste_into_edit(&mut self) {
        let Some(id) = self.annotations.editing.as_ref().map(|editing| editing.id) else {
            return;
        };
        self.read_clipboard(move |state, text| {
            if state.annotations.is_editing(id) {
                state.insert_into_edit(&text);
            }
        });
    }

    pub(crate) fn paste_annotation_text(&mut self) -> Result<(), String> {
        let pointer = self.seat.get_pointer().unwrap().current_location();
        let at = [pointer.x, pointer.y];
        let window = self.window_ref_under(pointer);
        let started = self.read_clipboard(move |state, text| {
            state.emit_annotation(&Event::ClipboardText { text, at, window });
        });
        if started {
            Ok(())
        } else {
            Err("the clipboard holds no text".into())
        }
    }

    pub(crate) fn annotation_selection_changed(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
    ) {
        let text = source.is_some_and(|source| {
            source
                .mime_types()
                .iter()
                .any(|mime| TEXT_MIME_TYPES.contains(&mime.as_str()))
        });
        if target == SelectionTarget::Clipboard && text && !self.annotations.subscribers.is_empty()
        {
            self.emit_annotation(&Event::ClipboardChanged);
        }
    }

    fn read_clipboard(&mut self, done: impl FnOnce(&mut DriftWm, String) + 'static) -> bool {
        let mut own = false;
        let reader = TEXT_MIME_TYPES.iter().find_map(|mime| {
            let (reader, writer) = std::io::pipe().ok()?;
            match request_data_device_client_selection(
                &self.seat,
                (*mime).to_string(),
                OwnedFd::from(writer),
            ) {
                Ok(()) => Some(reader),
                Err(SelectionRequestError::ServerSideSelection) => {
                    own = true;
                    None
                }
                Err(_) => None,
            }
        });
        let Some(reader) = reader else {
            if own {
                let text = self.annotations.clipboard.clone();
                done(self, text);
            }
            return own;
        };
        let fd = reader.as_raw_fd();
        // SAFETY: `fd` is the pipe end owned by `reader`, alive for both calls.
        let nonblocking = unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
        };
        if !nonblocking {
            return false;
        }
        let mut received: Vec<u8> = Vec::new();
        let waiting: Rc<RefCell<Option<Box<Pasted>>>> = Rc::new(RefCell::new(Some(Box::new(done))));
        let expired = waiting.clone();
        let source = Generic::new(reader, Interest::READ, Mode::Level);
        let registered = self
            .loop_handle
            .insert_source(source, move |_, reader, state| {
                let mut chunk = [0u8; 4096];
                let finish = |state: &mut DriftWm, text: String| {
                    let done = waiting.borrow_mut().take();
                    if let Some(done) = done {
                        done(state, text);
                    }
                    Ok(PostAction::Remove)
                };
                loop {
                    let mut pipe: &std::io::PipeReader = reader;
                    match pipe.read(&mut chunk) {
                        Ok(0) => {
                            let text = String::from_utf8_lossy(&received).into_owned();
                            return finish(state, text);
                        }
                        Ok(n) if received.len() + n > MAX_PASTE => {
                            return finish(state, String::new());
                        }
                        Ok(n) => received.extend_from_slice(&chunk[..n]),
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            return Ok(PostAction::Continue);
                        }
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(_) => return finish(state, String::new()),
                    }
                }
            });
        let token = match registered {
            Ok(token) => token,
            Err(e) => {
                tracing::warn!("annotations: failed to register the paste reader: {e}");
                return false;
            }
        };
        let bounded = self.loop_handle.insert_source(
            Timer::from_duration(PASTE_WAIT),
            move |_, _, state: &mut DriftWm| {
                let done = expired.borrow_mut().take();
                if let Some(done) = done {
                    state.loop_handle.remove(token);
                    done(state, String::new());
                }
                TimeoutAction::Drop
            },
        );
        if let Err(e) = bounded {
            tracing::warn!("annotations: failed to bound the paste reader: {e}");
        }
        true
    }

    pub(crate) fn annotation_edit_rect(&self) -> Option<Rect> {
        let item = self
            .annotations
            .item(self.annotations.editing.as_ref()?.id)?;
        match item.shape {
            Shape::Note { .. } => self.annotation_rect(item),
            _ => {
                let origin = self.annotation_origin(item)?;
                let rect = self.annotations.label_rects.get(&item.id)?;
                Some(rect.translate(origin[0], origin[1]))
            }
        }
    }

    pub(crate) fn toggle_edited_task(
        &mut self,
        rect: Rect,
        at: SmithayPoint<f64, Logical>,
    ) -> bool {
        let toggled = self
            .with_edited(|view| view.toggle_task_at(at.x - rect.x, at.y - rect.y))
            .unwrap_or(false);
        if toggled {
            self.mark_all_dirty();
        }
        toggled
    }

    fn markdown_spot(
        &self,
        id: Id,
        at: SmithayPoint<f64, Logical>,
        find: impl FnOnce(&mut TextView, f64, f64) -> Option<Position>,
        keep: impl FnOnce(&str, usize, usize) -> bool,
    ) -> Option<Position> {
        if self.annotations.subscribers.is_empty() {
            return None;
        }
        let item = self.annotations.item(id)?;
        let shape = self.annotations.local_shape(item);
        if TextKind::of(shape) != TextKind::Markdown {
            return None;
        }
        let rect = self.annotation_rect(item)?;
        let (line, index) = find(
            self.annotations.texts.borrow_mut().get_mut(id)?,
            at.x - rect.x,
            at.y - rect.y,
        )?;
        keep(shape.text()?, line, index).then_some((line, index))
    }

    pub(crate) fn toggle_note_task(&mut self, id: Id, at: SmithayPoint<f64, Logical>) -> bool {
        let Some((line, index)) =
            self.markdown_spot(id, at, TextView::task_at, |text, line, index| {
                driftly_core::edit::toggle_task(text, line, index).is_some()
            })
        else {
            return false;
        };
        self.emit_annotation(&Event::ToggleWanted { id, line, index });
        true
    }

    pub(crate) fn note_link_at(&self, id: Id, at: SmithayPoint<f64, Logical>) -> Option<Position> {
        self.markdown_spot(id, at, TextView::glyph_at, |text, line, index| {
            driftly_core::markdown::note_link(text, line, index).is_some()
        })
    }

    fn want_run(&mut self, id: Id, rect: Rect, at: SmithayPoint<f64, Logical>) -> bool {
        let block = self
            .annotations
            .texts
            .borrow_mut()
            .get_mut(id)
            .and_then(|view| view.run_at(at.x - rect.x, at.y - rect.y));
        let Some(block) = block else {
            return false;
        };
        self.emit_annotation(&Event::RunWanted { id, block });
        true
    }

    pub(crate) fn run_edited(&mut self, rect: Rect, at: SmithayPoint<f64, Logical>) -> bool {
        self.annotations
            .editing
            .as_ref()
            .map(|editing| editing.id)
            .is_some_and(|id| self.want_run(id, rect, at))
    }

    pub(crate) fn run_note(&mut self, at: SmithayPoint<f64, Logical>) -> bool {
        if !self.annotations.runs_shown() || self.annotations.subscribers.is_empty() {
            return false;
        }
        let Some(id) = self
            .annotation_under(self.screen_of(at), at)
            .filter(|id| self.annotations.runnable.contains(id))
        else {
            return false;
        };
        let Some(rect) = self
            .annotations
            .item(id)
            .and_then(|item| self.annotation_rect(item))
        else {
            return false;
        };
        self.want_run(id, rect, at)
    }

    pub(crate) fn edit_grab(
        &mut self,
        rect: Rect,
        location: SmithayPoint<f64, Logical>,
        button: u32,
    ) -> EditGrab {
        let grab = EditGrab {
            start_data: GrabStartData {
                focus: None,
                button,
                location,
            },
            origin: [rect.x, rect.y],
        };
        grab.point(self, location, false);
        grab
    }

    pub(crate) fn annotation_laser(&mut self, on: bool) {
        if let Some(laser) = self.annotations.laser.take() {
            self.loop_handle.remove(laser.timer);
        }
        if on {
            let timer = Timer::from_duration(LASER_TICK);
            let token = self
                .loop_handle
                .insert_source(timer, |_, _, state: &mut DriftWm| {
                    state.laser_tick();
                    TimeoutAction::ToDuration(LASER_TICK)
                });
            if let Ok(timer) = token {
                self.annotations.laser = Some(Laser {
                    trail: Default::default(),
                    timer,
                });
            }
        }
        self.annotations.drop_chrome();
        self.mark_all_dirty();
    }

    fn laser_tick(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let at = pointer.current_location();
        let now = Instant::now();
        let Some(laser) = &mut self.annotations.laser else {
            return;
        };
        let fading = !laser.trail.is_empty();
        while laser
            .trail
            .front()
            .is_some_and(|(_, since)| now.duration_since(*since) > LASER_FADE)
        {
            laser.trail.pop_front();
        }
        let moved = laser
            .trail
            .back()
            .is_none_or(|(last, _)| (last[0] - at.x).hypot(last[1] - at.y) > 1.0);
        if moved {
            laser.trail.push_back(([at.x, at.y], now));
            if laser.trail.len() > LASER_POINTS {
                laser.trail.pop_front();
            }
        }
        let resting = laser.trail.len() == 1 && !moved;
        if (moved || fading) && !resting {
            self.mark_all_dirty();
        }
    }
}
