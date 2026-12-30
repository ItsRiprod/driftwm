use driftly_core::model::{Id, MAX_EXTENT, Point, Rect};
use driftly_core::protocol::{
    Event, MAX_MENU_CHOICES, MAX_MENU_LABEL, MAX_MENU_ROWS, Menu, MenuRow,
};
use smithay::backend::input::ButtonState;
use smithay::input::SeatHandler;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::input::pointer::{
    ButtonEvent, CursorIcon, CursorImageStatus, Focus, GrabStartData, MotionEvent, PointerGrab,
    PointerInnerHandle,
};
use smithay::utils::{Logical, Point as SmithayPoint, SERIAL_COUNTER};

use super::text::Labels;
use crate::state::DriftWm;
use driftwm::config::BTN_LEFT;

pub const MENU_ID: Id = u64::MAX - 12;
pub const TEXT: [u8; 4] = [255, 255, 255, 255];
pub const TITLE: [u8; 4] = [235, 235, 245, 160];
const FONT: f64 = 14.0;
const PAD: f64 = 6.0;
const GAP: f64 = 4.0;
const ROW_GAP: f64 = 2.0;
const CHIP_PAD: [f64; 2] = [8.0, 3.0];
const TITLE_GAP: f64 = 12.0;
const ANCHOR_GAP: f64 = 8.0;

pub struct Text {
    pub key: u8,
    pub text: String,
    pub color: [u8; 4],
    pub at: Point,
}

pub struct Cell {
    pub id: u32,
    pub row: usize,
    pub rect: Rect,
    pub swatch: Option<[u8; 4]>,
    pub current: bool,
}

pub struct MenuState {
    pub token: u64,
    pub output: String,
    pub selected: Vec<Id>,
    pub font_size: f64,
    pub panel: Rect,
    pub texts: Vec<Text>,
    pub cells: Vec<Cell>,
    pub cursor: usize,
}

struct Sized {
    key: u8,
    text: String,
    width: f64,
    height: f64,
}

struct Entry {
    id: u32,
    text: Option<Sized>,
    swatch: Option<[u8; 4]>,
    current: bool,
}

struct Measured {
    title: Option<Sized>,
    cells: Vec<Entry>,
    hint: Option<Sized>,
}

fn check(menu: &Menu) -> Result<(), String> {
    if menu.rows.is_empty() || menu.rows.len() > MAX_MENU_ROWS {
        return Err(format!("a menu has 1 to {MAX_MENU_ROWS} rows"));
    }
    let around = menu.around;
    let finite = [around.x, around.y, around.w, around.h]
        .iter()
        .all(|value| value.is_finite());
    if !finite
        || around.x.abs() > MAX_EXTENT
        || around.y.abs() > MAX_EXTENT
        || !(0.0..=2.0 * MAX_EXTENT).contains(&around.w)
        || !(0.0..=2.0 * MAX_EXTENT).contains(&around.h)
    {
        return Err("the menu's anchor is out of range".into());
    }
    let label = |text: &str, empty: bool| {
        if text.chars().count() > MAX_MENU_LABEL || text.is_empty() && !empty {
            return Err(format!(
                "a menu label is 1 to {MAX_MENU_LABEL} characters, or empty on a swatch"
            ));
        }
        Ok(())
    };
    let mut ids = Vec::new();
    for row in &menu.rows {
        match row {
            MenuRow::Action {
                id,
                label: text,
                key,
            } => {
                label(text, false)?;
                label(key, true)?;
                ids.push(*id);
            }
            MenuRow::Choices {
                label: text,
                choices,
            } => {
                label(text, false)?;
                if choices.is_empty() || choices.len() > MAX_MENU_CHOICES {
                    return Err(format!("a menu row has 1 to {MAX_MENU_CHOICES} choices"));
                }
                for choice in choices {
                    label(&choice.label, choice.swatch.is_some())?;
                    ids.push(choice.id);
                }
            }
        }
    }
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("a menu entry id is used twice".into());
    }
    Ok(())
}

fn measure(
    rows: &[MenuRow],
    labels: &mut Labels,
    font_size: f64,
    scale: i32,
) -> Option<Vec<Measured>> {
    let mut next = 0u8;
    let mut sized = |text: &str, color: [u8; 4]| {
        let key = next;
        next += 1;
        let label = labels.get((MENU_ID, key), text, font_size, color, scale)?;
        Some(Sized {
            key,
            text: text.into(),
            width: label.width,
            height: label.height,
        })
    };
    rows.iter()
        .map(|row| match row {
            MenuRow::Action { id, label, key } => Some(Measured {
                title: None,
                cells: vec![Entry {
                    id: *id,
                    text: Some(sized(label, TEXT)?),
                    swatch: None,
                    current: false,
                }],
                hint: match key.is_empty() {
                    true => None,
                    false => Some(sized(key, TITLE)?),
                },
            }),
            MenuRow::Choices { label, choices } => Some(Measured {
                title: Some(sized(label, TITLE)?),
                cells: choices
                    .iter()
                    .map(|choice| {
                        let text = match choice.swatch {
                            Some(_) => None,
                            None => Some(sized(&choice.label, TEXT)?),
                        };
                        Some(Entry {
                            id: choice.id,
                            text,
                            swatch: choice.swatch.map(|color| color.0),
                            current: choice.current,
                        })
                    })
                    .collect::<Option<_>>()?,
                hint: None,
            }),
        })
        .collect()
}

fn layout(
    rows: &[MenuRow],
    labels: &mut Labels,
    font_size: f64,
    scale: i32,
    ui: f64,
) -> Option<(Rect, Vec<Text>, Vec<Cell>)> {
    let measured = measure(rows, labels, font_size, scale)?;
    let (pad, gap, row_gap, title_gap) = (PAD * ui, GAP * ui, ROW_GAP * ui, TITLE_GAP * ui);
    let chip_pad = [CHIP_PAD[0] * ui, CHIP_PAD[1] * ui];
    let line = measured
        .iter()
        .flat_map(|row| {
            row.title
                .iter()
                .chain(row.cells.iter().flat_map(|cell| &cell.text))
        })
        .map(|text| text.height)
        .fold(0.0, f64::max);
    let height = line + 2.0 * chip_pad[1];
    let cell_width = |text: &Option<Sized>| {
        text.as_ref()
            .map_or(height, |text| text.width + 2.0 * chip_pad[0])
    };
    let titles = measured
        .iter()
        .filter_map(|row| row.title.as_ref())
        .map(|title| chip_pad[0] + title.width + title_gap)
        .fold(0.0, f64::max);
    let inner = measured
        .iter()
        .map(|row| {
            let cells: f64 = row.cells.iter().map(|cell| cell_width(&cell.text)).sum();
            let gaps = gap * row.cells.len().saturating_sub(1) as f64;
            let hint = row.hint.as_ref().map_or(0.0, |hint| title_gap + hint.width);
            match row.title {
                Some(_) => titles + cells + gaps,
                None => cells + hint,
            }
        })
        .fold(0.0, f64::max);
    let count = measured.len() as f64;
    let panel = Rect::new(
        0.0,
        0.0,
        inner + 2.0 * pad,
        2.0 * pad + count * height + (count - 1.0) * row_gap,
    );
    let mut texts = Vec::new();
    let mut cells = Vec::new();
    let mut place_text = |text: Sized, x: f64, y: f64, color: [u8; 4]| {
        texts.push(Text {
            key: text.key,
            at: [x, y + (height - text.height) / 2.0],
            text: text.text,
            color,
        });
    };
    for (row, measured) in measured.into_iter().enumerate() {
        let y = pad + row as f64 * (height + row_gap);
        let mut x = pad;
        let action = measured.title.is_none();
        if let Some(title) = measured.title {
            place_text(title, x + chip_pad[0], y, TITLE);
            x += titles;
        }
        if let Some(hint) = measured.hint {
            let right = pad + inner - chip_pad[0] - hint.width;
            place_text(hint, right, y, TITLE);
        }
        for entry in measured.cells {
            let width = if action {
                inner
            } else {
                cell_width(&entry.text)
            };
            if let Some(text) = entry.text {
                place_text(text, x + chip_pad[0], y, TEXT);
            }
            cells.push(Cell {
                id: entry.id,
                row,
                rect: Rect::new(x, y, width, height),
                swatch: entry.swatch,
                current: entry.current,
            });
            x += width + gap;
        }
    }
    Some((panel, texts, cells))
}

pub fn place(anchor: Rect, size: [f64; 2], usable: Rect, gap: f64) -> Point {
    let [width, height] = size;
    let x = if anchor.right() + gap + width <= usable.right() {
        anchor.right() + gap
    } else {
        anchor.x - gap - width
    };
    let y = if anchor.y + height <= usable.bottom() {
        anchor.y
    } else {
        anchor.bottom() - height
    };
    [
        x.clamp(usable.x, (usable.right() - width).max(usable.x)),
        y.clamp(usable.y, (usable.bottom() - height).max(usable.y)),
    ]
}

enum Hit {
    Cell(usize),
    Panel,
    Outside,
}

pub struct MenuGrab {
    pub start_data: GrabStartData<DriftWm>,
}

impl PointerGrab<DriftWm> for MenuGrab {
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
        if let Hit::Cell(index) = data.annotation_menu_hit(event.location)
            && let Some(menu) = &mut data.annotations.menu
            && menu.cursor != index
        {
            menu.cursor = index;
            data.mark_all_dirty();
        }
    }

    fn button(
        &mut self,
        data: &mut DriftWm,
        handle: &mut PointerInnerHandle<'_, DriftWm>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if event.state != ButtonState::Pressed {
            return;
        }
        let hit = if data.annotation_menu_stale() {
            Hit::Outside
        } else {
            data.annotation_menu_hit(handle.current_location())
        };
        let chosen = match hit {
            Hit::Panel => return,
            Hit::Cell(_) if event.button != BTN_LEFT => return,
            Hit::Cell(index) => data.annotation_menu_entry(index),
            Hit::Outside => None,
        };
        data.swallowed_buttons.insert(event.button);
        handle.unset_grab(self, data, event.serial, event.time, true);
        if let Some(chosen) = chosen {
            data.emit_annotation(&chosen);
        }
    }

    fn unset(&mut self, data: &mut DriftWm) {
        data.annotations.grab_active = false;
        data.annotations.menu = None;
        data.cursor.grab_cursor = false;
        data.cursor.cursor_status = CursorImageStatus::default_named();
        data.annotations.drop_chrome();
        data.mark_all_dirty();
    }

    crate::grabs::forward_pointer_grab_methods!();
}

impl DriftWm {
    pub(crate) fn open_annotation_menu(&mut self, menu: Menu) -> Result<(), String> {
        if self.annotations.subscribers.is_empty() {
            return Err("nothing is subscribed to receive the choice".into());
        }
        check(&menu)?;
        if self.annotations.locked || self.annotations.hidden {
            return Err("annotations are locked or hidden".into());
        }
        let output = self.active_output().ok_or("driftwm has no output")?;
        if self.is_output_fullscreen(&output) {
            return Err("a fullscreen window covers the output".into());
        }
        self.finish_annotation_edit();
        self.cancel_annotation_pick();
        self.close_annotation_menu();
        let pointer = self.seat.get_pointer().unwrap();
        if pointer.is_grabbed() {
            return Err("the pointer is busy with another drag".into());
        }
        let ui = self.annotations.ui_scale;
        let font_size = FONT * ui;
        let scale = self.decoration_scale;
        let (panel, texts, cells) = layout(
            &menu.rows,
            &mut self.annotations.render.labels,
            font_size,
            scale,
            ui,
        )
        .ok_or("fonts are not loaded yet")?;
        let corner = |x: f64, y: f64| self.screen_of(SmithayPoint::from((x, y)));
        let (low, high) = (
            corner(menu.around.x, menu.around.y),
            corner(menu.around.right(), menu.around.bottom()),
        );
        let anchor = Rect::from_points([low.x, low.y], [high.x, high.y]);
        let usable = self.usable_area_on(&output);
        let usable = Rect::new(
            f64::from(usable.loc.x),
            f64::from(usable.loc.y),
            f64::from(usable.size.w),
            f64::from(usable.size.h),
        );
        let [x, y] = place(anchor, [panel.w, panel.h], usable, ANCHOR_GAP * ui);
        let cursor = cells
            .iter()
            .position(|cell| cell.current)
            .unwrap_or_default();
        self.annotations.menu = Some(MenuState {
            token: menu.token,
            output: output.name(),
            selected: self.annotations.selected.clone(),
            font_size,
            panel: panel.translate(x, y),
            texts: texts
                .into_iter()
                .map(|text| Text {
                    at: [text.at[0] + x, text.at[1] + y],
                    ..text
                })
                .collect(),
            cells: cells
                .into_iter()
                .map(|cell| Cell {
                    rect: cell.rect.translate(x, y),
                    ..cell
                })
                .collect(),
            cursor,
        });
        self.annotations.grab_active = true;
        self.cursor.grab_cursor = true;
        self.cursor.cursor_status = CursorImageStatus::Named(CursorIcon::Default);
        let location = pointer.current_location();
        let grab = MenuGrab {
            start_data: GrabStartData {
                focus: None,
                button: 0,
                location,
            },
        };
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
        self.mark_all_dirty();
        Ok(())
    }

    pub(crate) fn close_annotation_menu(&mut self) {
        if self.annotations.menu.is_none() {
            return;
        }
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        pointer.unset_grab(self, serial, crate::input::monotonic_time());
    }

    fn annotation_menu_stale(&self) -> bool {
        let Some(menu) = &self.annotations.menu else {
            return false;
        };
        self.annotations.locked
            || self.annotations.hidden
            || self.annotations.subscribers.is_empty()
            || self.annotations.selected != menu.selected
            || self
                .output_by_name(&menu.output)
                .is_none_or(|output| self.is_output_fullscreen(&output))
    }

    pub(crate) fn revalidate_annotation_menu(&mut self) {
        if self.annotation_menu_stale() {
            self.close_annotation_menu();
        }
    }

    fn annotation_menu_hit(&self, canvas: SmithayPoint<f64, Logical>) -> Hit {
        let Some(menu) = &self.annotations.menu else {
            return Hit::Outside;
        };
        if self
            .active_output()
            .is_none_or(|output| output.name() != menu.output)
        {
            return Hit::Outside;
        }
        let screen = self.screen_of(canvas);
        let point = [screen.x, screen.y];
        match menu.cells.iter().position(|cell| cell.rect.contains(point)) {
            Some(index) => Hit::Cell(index),
            None if menu.panel.contains(point) => Hit::Panel,
            None => Hit::Outside,
        }
    }

    fn annotation_menu_entry(&self, index: usize) -> Option<Event> {
        let menu = self.annotations.menu.as_ref()?;
        Some(Event::Chosen {
            token: menu.token,
            id: menu.cells.get(index)?.id,
        })
    }

    fn choose_annotation_menu(&mut self) {
        let chosen = self
            .annotations
            .menu
            .as_ref()
            .and_then(|menu| self.annotation_menu_entry(menu.cursor));
        self.close_annotation_menu();
        if let Some(chosen) = chosen {
            self.emit_annotation(&chosen);
        }
    }

    fn move_annotation_menu_cursor(&mut self, rows: isize, cells: isize) {
        let Some(menu) = &mut self.annotations.menu else {
            return;
        };
        let Some(at) = menu.cells.get(menu.cursor) else {
            return;
        };
        let row = at.row;
        let last = menu.cells.last().map_or(0, |cell| cell.row);
        let cursor = if rows == 0 {
            let same: Vec<usize> = (0..menu.cells.len())
                .filter(|index| menu.cells[*index].row == row)
                .collect();
            let place = same
                .iter()
                .position(|index| *index == menu.cursor)
                .unwrap_or_default();
            same[place.saturating_add_signed(cells).min(same.len() - 1)]
        } else {
            let target = (row as isize + rows).rem_euclid(last as isize + 1) as usize;
            let in_row = |index: &usize| menu.cells[*index].row == target;
            (0..menu.cells.len())
                .filter(in_row)
                .find(|index| menu.cells[*index].current)
                .or_else(|| (0..menu.cells.len()).find(in_row))
                .unwrap_or(menu.cursor)
        };
        if cursor != menu.cursor {
            menu.cursor = cursor;
            self.mark_all_dirty();
        }
    }

    pub(crate) fn annotation_menu_key(&mut self, modifiers: &ModifiersState, sym: Keysym) -> bool {
        if sym.is_modifier_key() || self.config.lookup(modifiers, sym).is_some() {
            return false;
        }
        match sym.raw() {
            keysyms::KEY_Escape => self.close_annotation_menu(),
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => self.choose_annotation_menu(),
            keysyms::KEY_Up => self.move_annotation_menu_cursor(-1, 0),
            keysyms::KEY_Down => self.move_annotation_menu_cursor(1, 0),
            keysyms::KEY_Left => self.move_annotation_menu_cursor(0, -1),
            keysyms::KEY_Right => self.move_annotation_menu_cursor(0, 1),
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_opens_beside_its_anchor_on_the_side_with_room_and_stays_inside() {
        let usable = Rect::new(0.0, 30.0, 1000.0, 800.0);
        let size = [200.0, 300.0];
        let selection = Rect::new(100.0, 100.0, 50.0, 50.0);
        assert_eq!(place(selection, size, usable, 8.0), [158.0, 100.0]);
        let at_right = Rect::new(900.0, 100.0, 50.0, 50.0);
        assert_eq!(place(at_right, size, usable, 8.0), [692.0, 100.0]);
        let pointer = Rect::new(990.0, 820.0, 0.0, 0.0);
        assert_eq!(place(pointer, size, usable, 8.0), [782.0, 520.0]);
        let off_screen = Rect::new(-5000.0, -5000.0, 10.0, 10.0);
        assert_eq!(place(off_screen, size, usable, 8.0), [0.0, 30.0]);
        let huge = [2000.0, 2000.0];
        assert_eq!(place(selection, huge, usable, 8.0), [0.0, 30.0]);
    }
}
