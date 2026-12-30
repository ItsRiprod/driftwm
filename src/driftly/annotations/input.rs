use driftly_core::edit::{self, Handle};
use driftly_core::model::{Anchor, Id, Layer, Point, Rect, Shape};
use driftly_core::protocol::{
    Carried, CarriedWindow, Change, Event, Pick, PickMode, Picked, SelectMode, WindowRef,
};
use driftly_core::tiling;
use driftly_core::tools::{self, Tool};
use smithay::backend::input::{ButtonState, InputTime};
use smithay::input::SeatHandler;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::{
    ButtonEvent, CursorIcon, CursorImageStatus, Focus, GrabStartData, MotionEvent, PointerGrab,
    PointerInnerHandle,
};
use smithay::utils::{Logical, Point as SmithayPoint, SERIAL_COUNTER};

use super::{Candidate, Drag, PickState};
use crate::state::DriftWm;
use driftwm::canvas::{CanvasPos, canvas_to_screen};
use driftwm::config::{BTN_LEFT, BTN_RIGHT, Modifiers};

const DRAG_THRESHOLD: f64 = 3.0;
const CONNECT_DRAG: f64 = 6.0;
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

fn canvas_point(location: SmithayPoint<f64, Logical>) -> Point {
    [location.x, location.y]
}

struct Carry {
    windows: Vec<CarriedWindow>,
    by: SmithayPoint<i32, Logical>,
}

enum GrabMode {
    Move {
        originals: Vec<Drag>,
        handle: Option<(Handle, Point)>,
        link: Option<(Id, usize, usize)>,
        carry: Option<Carry>,
    },
    Marquee {
        mode: SelectMode,
        under: Option<Id>,
    },
}

pub struct ItemGrab {
    pub start_data: GrabStartData<DriftWm>,
    mode: GrabMode,
    moved: bool,
}

fn part_icon(held: Option<Handle>, note: bool, pressed: bool) -> CursorIcon {
    match held {
        Some(Handle::Right) => CursorIcon::EwResize,
        Some(Handle::Bottom) => CursorIcon::NsResize,
        Some(Handle::BottomRight) if note => CursorIcon::NwseResize,
        Some(_) => CursorIcon::Crosshair,
        None if pressed => CursorIcon::Grabbing,
        None => CursorIcon::Grab,
    }
}

fn moved_shape(original: &Shape, handle: Option<(Handle, Point)>, dx: f64, dy: f64) -> Shape {
    match handle {
        Some((handle, at)) => edit::reshape(original, handle, [at[0] + dx, at[1] + dy]),
        None => {
            let mut shape = original.clone();
            shape.translate(dx, dy);
            shape
        }
    }
}

impl ItemGrab {
    fn drop_moved(
        &self,
        data: &mut DriftWm,
        originals: &[Drag],
        handle: Option<(Handle, Point)>,
        carry: Option<Carry>,
        at: SmithayPoint<f64, Logical>,
    ) {
        let mut dragged = std::mem::take(&mut data.annotations.drag);
        if let (Some((end, _)), [drag]) = (handle, &mut dragged[..])
            && let Shape::Connector { from, to, .. } = &mut drag.shape
        {
            let dropped = data.anchor_under(at, drag.id);
            let (moved, other) = match end {
                Handle::Start => (from, *to),
                _ => (to, *from),
            };
            if dropped != other || matches!(dropped, Anchor::Point(_)) {
                *moved = dropped;
            }
        }
        let changes: Vec<Change> = dragged
            .into_iter()
            .filter(|drag| {
                originals
                    .iter()
                    .any(|original| original.id == drag.id && original.shape != drag.shape)
            })
            .map(|drag| Change {
                id: drag.id,
                shape: drag.shape,
            })
            .collect();
        if !changes.is_empty() {
            data.annotations.last_click = None;
        }
        let carried = carry
            .filter(|carry| carry.by != SmithayPoint::from((0, 0)) && !carry.windows.is_empty())
            .map(|carry| Carried {
                windows: carry.windows,
                by: [f64::from(carry.by.x), f64::from(carry.by.y)],
            });
        if let Some(carried) = &carried {
            data.tile_carried(&carried.windows);
        }
        data.commit_annotation_changes(changes, carried);
    }

    fn finish_marquee(
        &self,
        data: &mut DriftWm,
        mode: SelectMode,
        under: Option<Id>,
        at: SmithayPoint<f64, Logical>,
    ) {
        if !self.moved {
            let ids = match (under, mode) {
                (Some(id), _) => Some((vec![id], SelectMode::Toggle)),
                (None, SelectMode::Replace) if !data.annotations.selected.is_empty() => {
                    Some((Vec::new(), SelectMode::Replace))
                }
                (None, _) => None,
            };
            if let Some((ids, mode)) = ids {
                data.emit_annotation(&Event::Selected { ids, mode });
            }
            return;
        }
        let area = Rect::from_points(canvas_point(self.start_data.location), canvas_point(at));
        let ids = data
            .annotation_query()
            .into_iter()
            .filter(|resolved| {
                resolved
                    .bounds
                    .is_some_and(|bounds| area.contains_rect(&bounds))
            })
            .map(|resolved| resolved.id)
            .collect();
        data.emit_annotation(&Event::Selected { ids, mode });
    }
}

impl PointerGrab<DriftWm> for ItemGrab {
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
        let start = self.start_data.location;
        let (dx, dy) = (event.location.x - start.x, event.location.y - start.y);
        if !self.moved && dx.hypot(dy) * data.zoom() < DRAG_THRESHOLD {
            return;
        }
        self.moved = true;
        match &mut self.mode {
            GrabMode::Move {
                originals,
                handle,
                carry,
                ..
            } => {
                let (dx, dy) = match carry {
                    Some(carry) => {
                        let by = SmithayPoint::from((dx.round() as i32, dy.round() as i32));
                        data.tile_carry(&carry.windows, by - carry.by);
                        carry.by = by;
                        (f64::from(by.x), f64::from(by.y))
                    }
                    None => (dx, dy),
                };
                data.annotations.drag = originals
                    .iter()
                    .map(|original| Drag {
                        id: original.id,
                        shape: moved_shape(&original.shape, *handle, dx, dy),
                    })
                    .collect();
            }
            GrabMode::Marquee { .. } => {
                data.annotations.marquee = Some(Rect::from_points(
                    canvas_point(start),
                    canvas_point(event.location),
                ));
            }
        }
        data.mark_all_dirty();
    }

    fn button(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if !handle.current_pressed().is_empty() {
            return;
        }
        let at = handle.current_location();
        match &mut self.mode {
            GrabMode::Move {
                originals,
                handle,
                link,
                carry,
            } => {
                let (originals, handle, link) = (std::mem::take(originals), *handle, *link);
                let carry = carry.take();
                self.drop_moved(data, &originals, handle, carry, at);
                if !self.moved
                    && let Some((id, line, index)) = link
                {
                    data.emit_annotation(&Event::LinkWanted { id, line, index });
                }
            }
            GrabMode::Marquee { mode, under } => {
                let (mode, under) = (*mode, *under);
                self.finish_marquee(data, mode, under, at);
            }
        }
        handle.unset_grab(self, data, event.serial, event.time, true);
    }

    fn unset(&mut self, data: &mut DriftWm) {
        if let GrabMode::Move {
            carry: Some(carry), ..
        } = &mut self.mode
        {
            data.tile_carry(&carry.windows, SmithayPoint::from((0, 0)) - carry.by);
        }
        data.annotations.grab_active = false;
        data.annotations.drag.clear();
        data.annotations.marquee = None;
        data.cursor.grab_cursor = false;
        data.cursor.cursor_status = CursorImageStatus::default_named();
        data.mark_all_dirty();
    }

    crate::grabs::forward_pointer_grab_methods!();
}

pub struct PickGrab {
    pub start_data: GrabStartData<DriftWm>,
}

impl PointerGrab<DriftWm> for PickGrab {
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
        data.pick_moved(event.location);
    }

    fn button(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        let location = handle.current_location();
        let picked = match (event.button, event.state) {
            (BTN_RIGHT, ButtonState::Pressed) => {
                handle.unset_grab(self, data, event.serial, event.time, true);
                return;
            }
            (BTN_LEFT, ButtonState::Pressed) => data.pick_pressed(location),
            (BTN_LEFT, ButtonState::Released) => data.pick_released(location),
            _ => None,
        };
        if let Some(picked) = picked
            && let Some(pick) = data.annotations.pick.take()
        {
            data.emit_annotation(&Event::Picked {
                token: pick.pick.token,
                picked,
            });
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, data: &mut DriftWm) {
        data.annotations.grab_active = false;
        data.cursor.grab_cursor = false;
        data.cursor.cursor_status = CursorImageStatus::default_named();
        data.annotations.drop_chrome();
        if let Some(pick) = data.annotations.pick.take() {
            data.emit_annotation(&Event::PickCancelled {
                token: pick.pick.token,
            });
        }
        data.mark_all_dirty();
    }

    crate::grabs::forward_pointer_grab_methods!();
}

impl DriftWm {
    fn commit_annotation_changes(&mut self, changes: Vec<Change>, carried: Option<Carried>) {
        if changes.is_empty() {
            return;
        }
        let layouts = self.tile_layouts();
        for change in &changes {
            if let Some(item) = self
                .annotations
                .items
                .iter_mut()
                .find(|item| item.id == change.id)
            {
                item.shape = change.shape.clone();
            }
        }
        let revision = self.annotations.revise();
        self.tile_reshaped(layouts);
        self.emit_annotation(&Event::Changed {
            changes,
            revision,
            carried,
        });
    }

    pub(super) fn screen_of(
        &self,
        canvas: SmithayPoint<f64, Logical>,
    ) -> SmithayPoint<f64, Logical> {
        canvas_to_screen(CanvasPos(canvas), self.camera(), self.zoom()).0
    }

    pub(crate) fn anchor_under(&self, canvas: SmithayPoint<f64, Logical>, except: Id) -> Anchor {
        let screen = self.screen_of(canvas);
        match (
            self.annotation_containing(screen, canvas, except),
            self.window_ref_under(canvas),
        ) {
            (Some(id), _) => Anchor::Item(id),
            (None, Some(window)) => Anchor::Window(window.id),
            (None, None) => Anchor::Point(canvas_point(canvas)),
        }
    }

    pub(crate) fn window_ref_under(&self, canvas: SmithayPoint<f64, Logical>) -> Option<WindowRef> {
        let (element, _) = self.topmost_under(canvas, super::shows_at)?;
        self.annotation_window_ref(self.stage.id_of(&element)?.0)
    }

    pub(crate) fn annotation_button(
        &mut self,
        button: u32,
        state: ButtonState,
        time: InputTime,
    ) -> bool {
        let pointer = self.seat.get_pointer().unwrap();
        if self.annotations.grab_active {
            let serial = SERIAL_COUNTER.next_serial();
            pointer.button(
                self,
                &ButtonEvent {
                    button,
                    state,
                    serial,
                    time,
                },
            );
            pointer.frame(self);
            return true;
        }
        if state != ButtonState::Pressed || pointer.is_grabbed() {
            return false;
        }
        let canvas = pointer.current_location();
        let typing = self.annotations.editing.is_some();
        let modifiers = self.seat.get_keyboard().unwrap().modifier_state();
        let plain = !(modifiers.ctrl || modifiers.alt || modifiers.logo || modifiers.shift);
        if let Some(rect) = self.annotation_edit_rect() {
            if button == BTN_LEFT && rect.contains(canvas_point(canvas)) {
                if (plain && self.run_edited(rect, canvas)) || self.toggle_edited_task(rect, canvas)
                {
                    self.swallowed_buttons.insert(button);
                    return true;
                }
                let grab = self.edit_grab(rect, canvas, button);
                self.annotations.grab_active = true;
                let serial = SERIAL_COUNTER.next_serial();
                pointer.set_grab(self, grab, serial, Focus::Clear);
                pointer.button(
                    self,
                    &ButtonEvent {
                        button,
                        state,
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
                return true;
            }
            self.finish_annotation_edit();
        }
        if button == BTN_LEFT && plain && self.run_note(canvas) {
            self.swallowed_buttons.insert(button);
            return true;
        }
        if button == BTN_RIGHT {
            return !typing && self.annotation_context(canvas, &modifiers);
        }
        if button != BTN_LEFT || self.annotations.locked {
            return false;
        }
        let screen = self.screen_of(canvas);
        let alone = modifiers.alt;
        let under = match alone {
            true => self.annotation_frame_grip_under(screen, canvas),
            false => self.annotation_under(screen, canvas),
        };
        if let Some(mode) = self.marquee_mode(&modifiers, canvas, under) {
            let grab = GrabMode::Marquee { mode, under };
            self.start_item_grab(grab, CursorIcon::Crosshair, canvas, button, state, time);
            return true;
        }
        if self.annotations.shown().is_empty() {
            return false;
        }
        if modifiers.ctrl || modifiers.logo || (alone && under.is_none()) {
            return false;
        }
        let handled = (!alone)
            .then(|| self.annotation_handle_under(screen, canvas))
            .flatten()
            .filter(|(id, ..)| {
                !typing
                    || self
                        .annotations
                        .item(*id)
                        .is_none_or(|item| !matches!(item.shape, Shape::Note { .. }))
            });
        let (id, handle) = match handled {
            Some((id, handle, at)) => (id, Some((handle, at))),
            None => match under {
                Some(id) => (id, None),
                None => {
                    if !modifiers.shift && !self.annotations.selected.is_empty() {
                        self.emit_annotation(&Event::Selected {
                            ids: Vec::new(),
                            mode: SelectMode::Replace,
                        });
                    }
                    return false;
                }
            },
        };
        if handle.is_none() && self.toggle_note_task(id, canvas) {
            self.swallowed_buttons.insert(button);
            return true;
        }
        let Some(clicked) = self
            .annotations
            .item(id)
            .map(|item| self.annotations.local_shape(item).clone())
        else {
            return false;
        };
        let link = match (handle, plain) {
            (None, true) => self
                .note_link_at(id, canvas)
                .map(|(line, index)| (id, line, index)),
            _ => None,
        };
        self.emit_annotation(&Event::Clicked { id });
        let now = std::time::Instant::now();
        let held = handle.map(|(handle, _)| handle);
        let note = matches!(clicked, Shape::Note { .. });
        let last = match link {
            Some(_) => self.annotations.last_click.take(),
            None => self.annotations.last_click.replace((id, held, now)),
        };
        let again = link.is_none()
            && last.is_some_and(|(last, on, at)| {
                last == id && on == held && now.duration_since(at) < DOUBLE_CLICK
            });
        if again
            && let Some(handle) = held
            && note
        {
            self.annotations.last_click = None;
            self.commit_annotation_changes(
                vec![Change {
                    id,
                    shape: edit::auto(&clicked, handle),
                }],
                None,
            );
            self.swallowed_buttons.insert(button);
            return true;
        }
        if again && handle.is_none() && clicked.text().is_some() {
            self.annotations.last_click = None;
            self.emit_annotation(&Event::EditWanted {
                id,
                at: Some(canvas_point(canvas)),
            });
            self.swallowed_buttons.insert(button);
            return true;
        }
        let selected = &self.annotations.selected;
        let group = handle.is_none() && selected.len() > 1 && selected.contains(&id);
        let carries = matches!(clicked, Shape::Frame { .. })
            && self
                .annotations
                .item(id)
                .is_some_and(|item| !matches!(item.layer, Layer::Attached(_)));
        let (marks, carry) = match !group && !alone && handle.is_none() && carries {
            true => {
                let (marks, windows) = self.frame_load(id, &clicked);
                let by = SmithayPoint::from((0, 0));
                (marks, Some(Carry { windows, by }))
            }
            false => (Vec::new(), None),
        };
        let originals = if group {
            selected
                .iter()
                .filter_map(|id| {
                    let item = self.annotations.item(*id)?;
                    Some(Drag {
                        id: *id,
                        shape: self.annotations.local_shape(item).clone(),
                    })
                })
                .collect()
        } else {
            std::iter::once(Drag { id, shape: clicked })
                .chain(marks)
                .collect()
        };
        let icon = part_icon(held, note, true);
        let grab = GrabMode::Move {
            originals,
            handle,
            link,
            carry,
        };
        self.start_item_grab(grab, icon, canvas, button, state, time);
        true
    }

    fn frame_load(&self, frame: Id, shape: &Shape) -> (Vec<Drag>, Vec<CarriedWindow>) {
        let rect = shape.bounds();
        let marks = self
            .annotation_query()
            .into_iter()
            .filter(|resolved| resolved.id != frame)
            .filter(|resolved| {
                resolved
                    .bounds
                    .is_some_and(|bounds| tiling::majority(&rect, &bounds))
            })
            .filter_map(|resolved| {
                let item = self.annotations.item(resolved.id)?;
                (!matches!(item.layer, Layer::Attached(_))).then(|| Drag {
                    id: item.id,
                    shape: self.annotations.local_shape(item).clone(),
                })
            })
            .collect();
        (marks, self.tile_inside(&rect))
    }

    fn annotation_cursor_icon(&self, canvas: SmithayPoint<f64, Logical>) -> Option<CursorIcon> {
        if self.annotations.locked || self.annotations.shown().is_empty() {
            return None;
        }
        let point = canvas_point(canvas);
        if self
            .annotation_edit_rect()
            .is_some_and(|rect| rect.contains(point))
        {
            return Some(CursorIcon::Text);
        }
        let screen = self.screen_of(canvas);
        if let Some((id, handle, _)) = self.annotation_handle_under(screen, canvas) {
            let note = self
                .annotations
                .item(id)
                .is_some_and(|item| matches!(item.shape, Shape::Note { .. }));
            return Some(part_icon(Some(handle), note, false));
        }
        self.annotation_under(screen, canvas)
            .map(|_| part_icon(None, false, false))
    }

    pub(crate) fn annotation_cursor(&mut self, canvas: SmithayPoint<f64, Logical>) -> bool {
        match self.annotation_cursor_icon(canvas) {
            Some(icon) => {
                self.annotations.hovering = true;
                self.cursor.decoration_cursor = true;
                self.cursor.cursor_status = CursorImageStatus::Named(icon);
                true
            }
            None => {
                if std::mem::take(&mut self.annotations.hovering) {
                    self.cursor.decoration_cursor = false;
                    self.cursor.cursor_status = CursorImageStatus::default_named();
                }
                false
            }
        }
    }

    fn annotation_context(
        &mut self,
        canvas: SmithayPoint<f64, Logical>,
        modifiers: &ModifiersState,
    ) -> bool {
        if self.annotations.locked
            || self.annotations.subscribers.is_empty()
            || self.annotations.shown().is_empty()
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.logo
        {
            return false;
        }
        let Some(id) = self.annotation_under(self.screen_of(canvas), canvas) else {
            return false;
        };
        self.emit_annotation(&Event::Context {
            id,
            at: canvas_point(canvas),
        });
        self.swallowed_buttons.insert(BTN_RIGHT);
        true
    }

    pub(crate) fn delete_annotation_under_pointer(&mut self) -> bool {
        if self.annotations.locked
            || self.annotations.grab_active
            || self.annotations.subscribers.is_empty()
        {
            return false;
        }
        let canvas = self.seat.get_pointer().unwrap().current_location();
        let Some(id) = self.annotation_under(self.screen_of(canvas), canvas) else {
            return false;
        };
        if self.annotations.is_editing(id) {
            self.finish_annotation_edit();
        }
        self.emit_annotation(&Event::Deleted { ids: vec![id] });
        true
    }

    fn marquee_mode(
        &self,
        modifiers: &ModifiersState,
        canvas: SmithayPoint<f64, Logical>,
        under: Option<Id>,
    ) -> Option<SelectMode> {
        if self.annotations.mode.is_none() || self.annotations.editing.is_some() {
            return None;
        }
        let held = Modifiers::from_state(modifiers);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::EMPTY
        };
        let open = || under.is_none() && self.window_ref_under(canvas).is_none();
        match () {
            () if held == Modifiers::EMPTY && open() => Some(SelectMode::Replace),
            () if held == shift && (under.is_some() || open()) => Some(SelectMode::Add),
            () => None,
        }
    }

    fn start_item_grab(
        &mut self,
        mode: GrabMode,
        icon: CursorIcon,
        canvas: SmithayPoint<f64, Logical>,
        button: u32,
        state: ButtonState,
        time: InputTime,
    ) {
        let pointer = self.seat.get_pointer().unwrap();
        self.annotations.grab_active = true;
        self.cursor.grab_cursor = true;
        self.cursor.cursor_status = CursorImageStatus::Named(icon);
        let serial = SERIAL_COUNTER.next_serial();
        let grab = ItemGrab {
            start_data: GrabStartData {
                focus: None,
                button,
                location: canvas,
            },
            mode,
            moved: false,
        };
        pointer.set_grab(self, grab, serial, Focus::Clear);
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    pub(crate) fn begin_annotation_pick(&mut self, pick: Pick) -> Result<(), String> {
        self.finish_annotation_edit();
        self.close_annotation_menu();
        if let Some(armed) = self.annotations.pick.as_mut().filter(|armed| {
            armed.pick.tool == pick.tool
                && std::mem::discriminant(&armed.pick.mode) == std::mem::discriminant(&pick.mode)
        }) {
            let token = std::mem::replace(&mut armed.pick, pick).token;
            self.emit_annotation(&Event::PickCancelled { token });
            self.mark_all_dirty();
            return Ok(());
        }
        let pointer = self.seat.get_pointer().unwrap();
        if self.annotations.grab_active {
            self.cancel_annotation_pick();
        }
        if pointer.is_grabbed() {
            return Err("the pointer is busy with another drag".into());
        }
        let location = pointer.current_location();
        self.annotation_notice_clear();
        self.annotations.pick = Some(PickState {
            pick,
            cursor: canvas_point(location),
            press: None,
            press_window: None,
            stroke: Vec::new(),
            from: None,
            candidate: None,
        });
        self.annotations.grab_active = true;
        self.cursor.grab_cursor = true;
        self.cursor.cursor_status = CursorImageStatus::Named(CursorIcon::Crosshair);
        let serial = SERIAL_COUNTER.next_serial();
        let grab = PickGrab {
            start_data: GrabStartData {
                focus: None,
                button: 0,
                location,
            },
        };
        pointer.set_grab(self, grab, serial, Focus::Clear);
        self.pick_moved(location);
        Ok(())
    }

    pub(crate) fn cancel_annotation_pick(&mut self) {
        if self.annotations.pick.is_none() {
            return;
        }
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        pointer.unset_grab(self, serial, crate::input::monotonic_time());
    }

    fn finish_annotation_pick(&mut self, picked: Picked) {
        if let Some(pick) = self.annotations.pick.take() {
            self.emit_annotation(&Event::Picked {
                token: pick.pick.token,
                picked,
            });
        }
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        pointer.unset_grab(self, serial, crate::input::monotonic_time());
    }

    pub(crate) fn annotation_key(
        &mut self,
        modifiers: &ModifiersState,
        sym: Keysym,
        raw: Option<Keysym>,
        keycode: u32,
    ) -> bool {
        if self.annotations.menu.is_some() {
            return self.annotation_menu_key(modifiers, sym);
        }
        if self.annotations.pick.is_some() {
            if self.annotation_pick_key(sym) {
                return true;
            }
        } else if self.annotations.editing.is_some() {
            return self.annotation_edit_key(modifiers, sym, keycode);
        }
        self.annotation_mode_key(modifiers, sym, raw)
    }

    fn annotation_pick_key(&mut self, sym: Keysym) -> bool {
        let Some(pick) = &self.annotations.pick else {
            return false;
        };
        match (sym.raw(), &pick.pick.mode) {
            (keysyms::KEY_Escape, _) => {
                self.cancel_annotation_pick();
                true
            }
            (keysyms::KEY_Return | keysyms::KEY_KP_Enter, PickMode::Place { size }) => {
                let at = super::placed(*size, pick.cursor);
                self.finish_annotation_pick(Picked::Placed { at: [at.x, at.y] });
                true
            }
            _ => false,
        }
    }

    fn pick_candidate(&self, canvas: SmithayPoint<f64, Logical>) -> Option<Candidate> {
        let (items, windows) = match self.annotations.pick.as_ref()?.pick.mode {
            PickMode::Target { items, windows } => (items, windows),
            PickMode::Connect { .. } => {
                return match self.anchor_under(canvas, u64::MAX) {
                    Anchor::Item(id) => Some(Candidate::Item(id)),
                    Anchor::Window(id) => self.annotation_window_ref(id).map(Candidate::Window),
                    Anchor::Point(_) => None,
                };
            }
            PickMode::Draw { .. } | PickMode::Place { .. } => return None,
        };
        let item = items
            .then(|| self.annotation_under(self.screen_of(canvas), canvas))
            .flatten()
            .map(Candidate::Item);
        item.or_else(|| {
            windows
                .then(|| self.window_ref_under(canvas))
                .flatten()
                .map(Candidate::Window)
        })
    }

    fn pick_moved(&mut self, location: SmithayPoint<f64, Logical>) {
        let candidate = self.pick_candidate(location);
        let Some(pick) = &mut self.annotations.pick else {
            return;
        };
        pick.cursor = canvas_point(location);
        pick.candidate = candidate;
        if pick.press.is_some() && matches!(pick.pick.mode, PickMode::Draw { .. }) {
            pick.stroke.push(pick.cursor);
        }
        self.mark_all_dirty();
    }

    fn pick_pressed(&mut self, location: SmithayPoint<f64, Logical>) -> Option<Picked> {
        let window = self.window_ref_under(location);
        let anchor = self.anchor_under(location, u64::MAX);
        let pick = self.annotations.pick.as_mut()?;
        self.redraws_needed.clone_from(&self.active_outputs);
        match &pick.pick.mode {
            PickMode::Draw { .. } => {
                pick.press = Some(canvas_point(location));
                pick.press_window = window;
                pick.stroke = vec![canvas_point(location)];
                None
            }
            PickMode::Connect { .. } => match pick.from {
                None => {
                    pick.from = Some(anchor);
                    pick.press = Some(canvas_point(location));
                    None
                }
                Some(from) if from == anchor && !matches!(anchor, Anchor::Point(_)) => None,
                Some(from) => Some(Picked::Connected { from, to: anchor }),
            },
            PickMode::Place { size } => {
                let at = super::placed(*size, canvas_point(location));
                Some(Picked::Placed { at: [at.x, at.y] })
            }
            PickMode::Target { .. } => match pick.candidate.clone()? {
                Candidate::Item(id) => Some(Picked::Item { id }),
                Candidate::Window(window) => Some(Picked::Window { window }),
            },
        }
    }

    fn pick_released(&mut self, location: SmithayPoint<f64, Logical>) -> Option<Picked> {
        let anchor = self.anchor_under(location, u64::MAX);
        let zoom = self.zoom();
        let pick = self.annotations.pick.as_mut()?;
        if let PickMode::Connect { .. } = pick.pick.mode {
            let (from, press) = (pick.from?, pick.press.take()?);
            let dragged = (location.x - press[0]).hypot(location.y - press[1]) * zoom;
            let same = from == anchor && !matches!(anchor, Anchor::Point(_));
            return (dragged >= CONNECT_DRAG && !same)
                .then_some(Picked::Connected { from, to: anchor });
        }
        let PickMode::Draw { tool, fill, .. } = pick.pick.mode else {
            return None;
        };
        let from = pick.press.take()?;
        let stroke = std::mem::take(&mut pick.stroke);
        let window = pick.press_window.take();
        self.redraws_needed.clone_from(&self.active_outputs);
        let shape = if tool.is_stroke() {
            tools::from_stroke(&stroke)
        } else {
            tools::from_drag(tool, from, canvas_point(location), fill)
        };
        match (shape, window) {
            (Some(shape), window) => Some(Picked::Drawn { shape, window }),
            (None, Some(window)) if tool == Tool::Frame => Some(Picked::Window { window }),
            (None, _) => None,
        }
    }
}
