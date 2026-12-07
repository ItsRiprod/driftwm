use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

use driftly_core::edit::Handle;
use driftly_core::model::{
    Anchor, Color, Heads, Item, Layer, NoteStyle, Rect, Route, Shape, Style,
};
use driftly_core::patch::Patch;
use driftly_core::protocol::{
    Change, CodeTheme, Event, Pick, PickMode, Request, Response, SelectMode,
};
use smithay::backend::input::ButtonState;
use smithay::desktop::Window;
use smithay::input::keyboard::{Keysym, ModifiersState};
use smithay::utils::{Logical, Point};

use crate::driftly::annotations::ipc::serve;
use crate::state::StageWindow;
use driftwm::canvas::{CanvasPos, canvas_to_screen};
use driftwm::config::Action;

use super::input_backend::{key_press, key_release};
use super::{Fixture, fonts, map_window, motion, tick_until_settled, window_by_app_id};

fn rect(id: u64, layer: Layer, x: f64, y: f64) -> Item {
    Item {
        id,
        layer,
        shape: Shape::Rect {
            rect: Rect::new(x, y, 200.0, 100.0),
            fill: true,
        },
        style: Style {
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            font_size: 16.0,
        },
    }
}

fn window(f: &mut Fixture, app_id: &str, at: (i32, i32)) -> (Window, u64) {
    let client = f.add_client();
    map_window(f, client, app_id, (400, 300));
    let window = window_by_app_id(f, app_id).unwrap();
    f.state()
        .map_window(StageWindow::Client(window.clone()), Point::from(at), false);
    let id = f.state().stage.id_of(&window).unwrap().0;
    (window, id)
}

fn under(f: &mut Fixture, x: f64, y: f64) -> Option<u64> {
    let canvas = Point::<f64, Logical>::from((x, y));
    let state = f.state();
    let screen = canvas_to_screen(CanvasPos(canvas), state.camera(), state.zoom()).0;
    state.annotation_under(screen, canvas)
}

fn scene() -> (Fixture, u64, u64) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let (_, lower) = window(&mut f, "lower", (500, 300));
    let (_, upper) = window(&mut f, "upper", (700, 400));
    (f, lower, upper)
}

#[test]
fn a_bad_list_is_refused_and_the_shown_one_stays() {
    let (mut f, ..) = scene();
    let good = vec![rect(1, Layer::Below, 0.0, 0.0)];
    f.state().annotations.set(good.clone()).unwrap();
    let mut wide = rect(2, Layer::Below, 0.0, 0.0);
    wide.style.width = 500.0;
    assert!(f.state().annotations.set(vec![wide]).is_err());
    let reserved = rect(u64::MAX, Layer::Below, 0.0, 0.0);
    assert!(f.state().annotations.set(vec![reserved]).is_err());
    assert!(f.state().annotations.select(vec![9]).is_err());
    assert!(f.state().annotations.select(vec![1, 1]).is_err());
    assert_eq!(f.state().annotations.items, good);
}

#[test]
fn a_patch_applies_only_on_top_of_the_revision_it_was_made_from() {
    let (mut f, ..) = scene();
    let items: Vec<Item> = (1..=3)
        .map(|id| rect(id, Layer::Below, id as f64 * 100.0, 0.0))
        .collect();
    let base = f.state().annotations.set(items.clone()).unwrap();
    let moved = rect(2, Layer::Below, 900.0, 0.0);
    let put = |item: &Item| Patch {
        put: vec![item.clone()],
        ..Patch::default()
    };
    assert!(f.state().annotations.patch(base - 1, put(&moved)).is_err());
    let reserved = Patch {
        put: vec![rect(u64::MAX, Layer::Below, 0.0, 0.0)],
        order: Some(vec![1, 2, 3, u64::MAX]),
        ..Patch::default()
    };
    assert!(f.state().annotations.patch(base, reserved).is_err());
    assert_eq!(f.state().annotations.items, items);
    assert_eq!(f.state().annotations.revision, base);

    let next = f.state().annotations.patch(base, put(&moved)).unwrap();
    assert_eq!(next, base + 1);
    assert_eq!(
        f.state().annotations.items,
        vec![items[0].clone(), moved, items[2].clone()]
    );
    assert!(f.state().annotations.patch(base, put(&items[1])).is_err());
}

#[test]
fn a_below_item_is_reachable_only_where_no_window_covers_it() {
    let (mut f, ..) = scene();
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Below, 400.0, 250.0)])
        .unwrap();
    assert_eq!(under(&mut f, 450.0, 280.0), Some(1), "on open canvas");
    assert_eq!(under(&mut f, 550.0, 320.0), None, "under the lower window");
    assert_eq!(under(&mut f, 100.0, 100.0), None, "away from it");
}

#[test]
fn an_attached_item_sits_on_its_window_and_under_the_windows_above() {
    let (mut f, lower, upper) = scene();
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(lower), 50.0, 50.0)])
        .unwrap();
    assert_eq!(under(&mut f, 600.0, 380.0), Some(1), "on its own window");
    assert_eq!(
        under(&mut f, 720.0, 420.0),
        None,
        "where the upper window covers it"
    );
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(upper), -150.0, -80.0)])
        .unwrap();
    assert_eq!(
        under(&mut f, 600.0, 350.0),
        Some(1),
        "an item on the upper window wins over the lower window beneath it"
    );
}

#[test]
fn an_above_item_wins_over_every_window_and_later_items_are_on_top() {
    let (mut f, ..) = scene();
    f.state()
        .annotations
        .set(vec![
            rect(1, Layer::Above, 650.0, 380.0),
            rect(2, Layer::Above, 700.0, 420.0),
        ])
        .unwrap();
    assert_eq!(under(&mut f, 660.0, 390.0), Some(1));
    assert_eq!(under(&mut f, 760.0, 440.0), Some(2));
}

#[test]
fn an_item_follows_its_window_and_vanishes_with_it() {
    let (mut f, lower, _) = scene();
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(lower), 50.0, 50.0)])
        .unwrap();
    let origin = |f: &mut Fixture| f.state().annotation_query()[0].origin;
    assert_eq!(origin(&mut f), Some([500.0, 300.0]));
    let moved = window_by_app_id(&mut f, "lower").unwrap();
    f.state()
        .map_window(StageWindow::Client(moved), Point::from((100, 40)), false);
    assert_eq!(origin(&mut f), Some([100.0, 40.0]));
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(987_654), 50.0, 50.0)])
        .unwrap();
    assert_eq!(origin(&mut f), None);
    assert_eq!(f.state().annotation_query()[0].bounds, None);
}

#[test]
fn a_frame_around_windows_resolves_to_their_union() {
    let (mut f, lower, upper) = scene();
    let mut frame = rect(1, Layer::Below, 0.0, 0.0);
    frame.shape = Shape::Frame {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        title: String::new(),
        fill: false,
        around: vec![lower, upper],
        pad: 20.0,
        slot: Some(3),
    };
    f.state().annotations.set(vec![frame]).unwrap();
    tick_until_settled(&mut f);
    let item = f.state().annotations.items[0].clone();
    let shape = f.state().annotation_shape(&item).unwrap();
    assert_eq!(shape.bounds(), Rect::new(480.0, 280.0, 640.0, 440.0));
    assert_eq!(
        shape.slot(),
        Some(3),
        "resolving the rectangle keeps the space number"
    );
}

fn view(f: &mut Fixture) -> Response {
    let (server, client) = UnixStream::pair().unwrap();
    serve(&server, Request::View, f.state()).unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
    serde_json::from_value(reply["Ok"]["Annotations"].clone()).unwrap()
}

#[test]
fn the_view_reply_leaves_out_what_a_panel_claims() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let client = f.add_client();
    super::map_top_panel(&mut f, client, 100);
    f.state().set_camera(Point::from((-200.0, 50.0)));
    f.state().set_zoom(0.5);
    let Response::View {
        size,
        zoom,
        usable,
        area,
        ..
    } = view(&mut f)
    else {
        panic!("a view");
    };
    assert_eq!((size, zoom), ([1920.0, 1080.0], 0.5));
    assert_eq!(usable, Rect::new(0.0, 100.0, 1920.0, 980.0));
    assert_eq!(area, Rect::new(-200.0, 250.0, 3840.0, 1960.0));
}

#[test]
fn a_pick_needs_a_subscriber_and_ends_when_it_leaves() {
    let (mut f, ..) = scene();
    let (server, client) = UnixStream::pair().unwrap();
    let pick = || Request::Pick {
        pick: Pick {
            token: 5,
            mode: PickMode::Windows,
            hint: "choose".into(),
        },
    };
    let mut replies = BufReader::new(client.try_clone().unwrap());
    let mut line = String::new();
    let mut next = |line: &mut String| {
        line.clear();
        replies.read_line(line).unwrap();
        line.clone()
    };

    serve(&server, pick(), f.state()).unwrap();
    assert!(next(&mut line).contains("nothing is subscribed"));
    assert!(f.state().annotations.pick.is_none());

    serve(&server, Request::Subscribe, f.state()).unwrap();
    assert!(next(&mut line).contains("done"));
    serve(&server, pick(), f.state()).unwrap();
    assert!(next(&mut line).contains("done"));
    assert!(f.state().annotations.pick.is_some());
    assert!(f.state().seat.get_pointer().unwrap().is_grabbed());

    let fd = server.as_raw_fd();
    f.state().annotation_client_gone(fd);
    assert!(f.state().annotations.pick.is_none());
    assert!(!f.state().seat.get_pointer().unwrap().is_grabbed());
    assert!(!f.state().annotations.grab_active);
}

fn arrow(id: u64, from: Anchor, to: Anchor) -> Item {
    let mut item = rect(id, Layer::Below, 0.0, 0.0);
    item.shape = Shape::Connector {
        from,
        to,
        route: Route::Straight,
        heads: Heads::End,
        dashed: false,
        label: String::new(),
    };
    item
}

fn side_by_side() -> (Fixture, u64, u64) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let (_, left) = window(&mut f, "left", (0, 0));
    let (_, right) = window(&mut f, "right", (800, 0));
    tick_until_settled(&mut f);
    (f, left, right)
}

#[test]
fn an_arrow_runs_between_the_facing_sides_of_its_windows() {
    let (mut f, left, right) = side_by_side();
    f.state()
        .annotations
        .set(vec![arrow(1, Anchor::Window(left), Anchor::Window(right))])
        .unwrap();
    let ends = f.state().annotation_query()[0].ends;
    assert_eq!(ends, Some([[404.0, 150.0], [796.0, 150.0]]));
    assert_eq!(under(&mut f, 600.0, 151.0), Some(1), "on the line");
    assert_eq!(under(&mut f, 600.0, 200.0), None, "beside it");
}

#[test]
fn the_end_of_a_selected_arrow_can_be_grabbed_inside_a_resize_border() {
    let (mut f, left, right) = side_by_side();
    f.state()
        .annotations
        .set(vec![arrow(1, Anchor::Window(left), Anchor::Window(right))])
        .unwrap();
    f.state().annotations.select(vec![1]).unwrap();
    let canvas = Point::<f64, Logical>::from((404.0, 150.0));
    let state = f.state();
    let screen = canvas_to_screen(CanvasPos(canvas), state.camera(), state.zoom()).0;
    let grabbed = state.annotation_handle_under(screen, canvas);
    assert_eq!(
        grabbed.map(|(id, handle, _)| (id, handle)),
        Some((1, Handle::Start))
    );
}

#[test]
fn a_dropped_end_takes_the_smallest_shape_around_it_then_the_window_then_the_point() {
    let (mut f, left, _) = side_by_side();
    let mut big = rect(1, Layer::Below, 0.0, 400.0);
    big.shape = Shape::Rect {
        rect: Rect::new(0.0, 400.0, 600.0, 400.0),
        fill: false,
    };
    f.state()
        .annotations
        .set(vec![big, rect(2, Layer::Below, 100.0, 500.0)])
        .unwrap();
    let mut drop = |x: f64, y: f64| {
        f.state()
            .anchor_under(Point::<f64, Logical>::from((x, y)), u64::MAX)
    };
    assert_eq!(drop(150.0, 550.0), Anchor::Item(2));
    assert_eq!(drop(500.0, 700.0), Anchor::Item(1));
    assert_eq!(drop(200.0, 150.0), Anchor::Window(left));
    assert_eq!(drop(600.0, 900.0), Anchor::Point([600.0, 900.0]));
}

#[test]
fn an_arrow_with_a_missing_end_is_not_drawn() {
    let (mut f, left, _) = side_by_side();
    f.state()
        .annotations
        .set(vec![arrow(1, Anchor::Window(left), Anchor::Item(99))])
        .unwrap();
    let resolved = f.state().annotation_query().remove(0);
    assert_eq!((resolved.ends, resolved.bounds), (None, None));
    let mut attached = arrow(1, Anchor::Point([0.0, 0.0]), Anchor::Point([9.0, 9.0]));
    attached.layer = Layer::Attached(left);
    assert!(f.state().annotations.set(vec![attached]).is_err());
}

const KEY_X: u32 = 45;

fn note(id: u64, text: &str) -> Item {
    let mut item = rect(id, Layer::Below, 0.0, 0.0);
    item.shape = Shape::Note {
        at: [100.0, 100.0],
        text: text.into(),
        style: NoteStyle::Plain,
    };
    item
}

fn editing(text: &str) -> (Fixture, UnixStream, BufReader<UnixStream>) {
    editing_item(note(1, text))
}

fn editing_item(item: Item) -> (Fixture, UnixStream, BufReader<UnixStream>) {
    fonts();
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state().annotations.set(vec![item]).unwrap();
    let (server, client) = UnixStream::pair().unwrap();
    let mut events = BufReader::new(client);
    serve(&server, Request::Subscribe, f.state()).unwrap();
    serve(&server, Request::Edit { id: Some(1) }, f.state()).unwrap();
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    line.clear();
    events.read_line(&mut line).unwrap();
    assert!(line.contains("done"), "{line}");
    (f, server, events)
}

fn press(f: &mut Fixture, modifiers: ModifiersState, sym: Keysym) -> bool {
    f.state().annotation_key(&modifiers, sym, 0)
}

fn text_of(f: &mut Fixture) -> String {
    f.state().annotations.items[0]
        .shape
        .text()
        .unwrap()
        .to_string()
}

#[test]
fn typing_edits_a_note_and_escape_reports_the_text() {
    let (mut f, _server, mut events) = editing("ab");
    let plain = ModifiersState::default();
    let shift = ModifiersState {
        shift: true,
        ..plain
    };
    for sym in [Keysym::c, Keysym::Return, Keysym::d] {
        assert!(press(&mut f, plain, sym));
    }
    assert!(press(&mut f, shift, Keysym::Left));
    assert!(press(&mut f, plain, Keysym::e));
    assert_eq!(
        text_of(&mut f),
        "ab",
        "the item keeps its text until editing ends"
    );
    assert!(
        !press(&mut f, shift, Keysym::Shift_L),
        "modifier keys pass through"
    );
    assert!(press(&mut f, plain, Keysym::Escape));
    assert!(f.state().annotations.editing.is_none());
    assert_eq!(text_of(&mut f), "abc\ne");
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    assert!(
        line.contains("edited") && line.contains("abc\\ne"),
        "{line}"
    );
    assert!(
        !press(&mut f, plain, Keysym::z),
        "keys go to applications again"
    );
}

#[test]
fn a_fence_closes_itself_and_its_body_keeps_its_indent_until_an_empty_enter() {
    let (mut f, _server, mut events) = editing_item(note(1, ""));
    let plain = ModifiersState::default();
    for c in "```py".chars() {
        assert!(press(&mut f, plain, Keysym::from_char(c)));
    }
    for sym in [
        Keysym::Return,
        Keysym::i,
        Keysym::f,
        Keysym::Return,
        Keysym::Tab,
        Keysym::x,
        Keysym::Return,
        Keysym::Return,
        Keysym::y,
    ] {
        assert!(press(&mut f, plain, sym));
    }
    assert!(press(&mut f, plain, Keysym::Escape));
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    assert!(
        line.contains("```py\\nif\\n    x\\ny\\n```"),
        "the daemon gets the raw text: {line}"
    );
    assert_eq!(text_of(&mut f), "```py\nif\n    x\ny\n```");
}

#[test]
fn a_code_block_widens_its_note_outward_and_keeps_the_text_in_place() {
    fonts();
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state()
        .annotations
        .set(vec![note(1, "same"), note(2, "```\nsame\n```")])
        .unwrap();
    let query = f.state().annotation_query();
    let (prose, block) = (query[0].bounds.unwrap(), query[1].bounds.unwrap());
    let outset = prose.x - block.x;
    assert!(outset > 0.0, "{block:?} against {prose:?}");
    assert_eq!(
        prose.y - block.y,
        outset,
        "the text stays where it was placed"
    );
    assert!(
        block.h > prose.h + 2.0 * outset,
        "{block:?} against {prose:?}"
    );
    assert_eq!(
        under(&mut f, block.right() - 2.0, block.bottom() - 2.0),
        Some(2)
    );
}

#[test]
fn a_note_is_hit_anywhere_on_its_text_and_grows_with_it() {
    let (mut f, _server, _events) = editing("short");
    let first = f.state().annotation_query()[0].bounds.unwrap();
    assert_eq!((first.x, first.y), (100.0, 100.0));
    assert_eq!(under(&mut f, 110.0, 110.0), Some(1));
    assert_eq!(under(&mut f, first.right() + 30.0, 110.0), None);
    for _ in 0..12 {
        press(&mut f, ModifiersState::default(), Keysym::m);
    }
    let grown = f.state().annotation_query()[0].bounds.unwrap();
    assert!(grown.w > first.w + 50.0, "{grown:?} against {first:?}");
    assert_eq!(under(&mut f, first.right() + 30.0, 110.0), Some(1));
}

#[test]
fn a_note_shows_its_markdown_source_only_on_the_line_being_typed() {
    let source = "# **wide**\nx";
    let (mut f, _server, _events) = editing(source);
    let plain = ModifiersState::default();
    let size = |f: &mut Fixture, index: usize| {
        let bounds = f.state().annotation_query()[index].bounds.unwrap();
        (bounds.w, bounds.h)
    };
    let formatted = size(&mut f, 0);
    press(&mut f, plain, Keysym::Up);
    let revealed = size(&mut f, 0);
    assert!(
        revealed.0 > formatted.0 + 10.0,
        "{revealed:?} against {formatted:?}"
    );
    press(&mut f, plain, Keysym::Down);
    assert_eq!(size(&mut f, 0), formatted);
    press(&mut f, plain, Keysym::Escape);
    assert_eq!(text_of(&mut f), source);
    f.state()
        .annotations
        .set(vec![note(1, source), note(2, "wide\nx")])
        .unwrap();
    assert_eq!(size(&mut f, 0), formatted);
    let unmarked = size(&mut f, 1);
    assert!(
        formatted.0 > unmarked.0 && formatted.1 > unmarked.1,
        "a heading is larger: {formatted:?} against {unmarked:?}"
    );
}

#[test]
fn a_held_key_repeats_until_it_is_released() {
    let (mut f, _server, _events) = editing("");
    key_press(&mut f, KEY_X);
    let config = &f.state().config;
    let wait = config.repeat_delay as u64 + 3 * (1000 / config.repeat_rate.max(1) as u64) + 30;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait);
    while std::time::Instant::now() < deadline {
        f.pump(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    key_release(&mut f, KEY_X);
    press(&mut f, ModifiersState::default(), Keysym::Escape);
    let typed = text_of(&mut f);
    assert!(
        typed.len() >= 3 && typed.chars().all(|c| c == 'x'),
        "{typed:?}"
    );
    let settled = typed.len();
    f.pump(3);
    assert_eq!(text_of(&mut f).len(), settled);
}

#[test]
fn locked_annotations_leave_the_click_to_what_is_under_them() {
    let (mut f, ..) = scene();
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Below, 100.0, 800.0)])
        .unwrap();
    motion(&mut f, Point::from((150.0, 850.0)));
    f.state().annotations.locked = true;
    assert!(!f.state().annotation_button(0x110, ButtonState::Pressed, 0));
    f.state().annotations.locked = false;
    assert!(f.state().annotation_button(0x110, ButtonState::Pressed, 0));
    assert!(f.state().annotation_button(0x110, ButtonState::Released, 0));
    assert!(!f.state().annotations.grab_active);
}

#[test]
fn a_departing_daemon_ends_editing_the_laser_and_the_lock() {
    let (mut f, server, _events) = editing("kept");
    f.state().annotation_laser(true);
    f.state().annotations.locked = true;
    let fd = server.as_raw_fd();
    f.state().annotation_client_gone(fd);
    let annotations = &f.state().annotations;
    assert!(annotations.editing.is_none() && annotations.laser.is_none() && !annotations.locked);
    assert_eq!(text_of(&mut f), "kept");
}

const KEY_LEFTSHIFT: u32 = 42;
const KEY_LEFTALT: u32 = 56;
const KEY_LEFTMETA: u32 = 125;
const BTN_LEFT: u32 = 0x110;

#[derive(serde::Deserialize)]
enum Pushed {
    Annotation(Event),
}

fn subscribed(f: &mut Fixture) -> (UnixStream, BufReader<UnixStream>) {
    let (server, client) = UnixStream::pair().unwrap();
    let mut events = BufReader::new(client);
    serve(&server, Request::Subscribe, f.state()).unwrap();
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    assert!(line.contains("done"), "{line}");
    events.get_ref().set_nonblocking(true).unwrap();
    (server, events)
}

fn received(events: &mut BufReader<UnixStream>) -> Vec<Event> {
    let mut seen = Vec::new();
    let mut line = String::new();
    while events.read_line(&mut line).is_ok_and(|read| read > 0) {
        let Pushed::Annotation(event) = serde_json::from_str(&line).unwrap();
        seen.push(event);
        line.clear();
    }
    seen
}

fn board(items: Vec<Item>) -> (Fixture, UnixStream, BufReader<UnixStream>) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state().annotations.set(items).unwrap();
    let (server, events) = subscribed(&mut f);
    (f, server, events)
}

fn drag(f: &mut Fixture, keys: &[u32], from: (f64, f64), to: Option<(f64, f64)>) {
    for key in keys {
        key_press(f, *key);
    }
    motion(f, Point::from(from));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    if let Some(to) = to {
        motion(
            f,
            Point::from(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0)),
        );
        motion(f, Point::from(to));
    }
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Released, 0)
    );
    for key in keys.iter().rev() {
        key_release(f, *key);
    }
    assert!(!f.state().annotations.grab_active);
}

fn moved(item: &Item, dx: f64, dy: f64) -> Change {
    let mut shape = item.shape.clone();
    shape.translate(dx, dy);
    Change { id: item.id, shape }
}

fn three_in_a_row() -> Vec<Item> {
    vec![
        rect(1, Layer::Below, 100.0, 100.0),
        rect(2, Layer::Below, 400.0, 200.0),
        rect(3, Layer::Below, 650.0, 200.0),
    ]
}

#[test]
fn a_marquee_selects_only_what_lies_fully_inside_even_when_it_starts_on_an_item() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    let marquee = [KEY_LEFTMETA, KEY_LEFTALT];
    for key in marquee {
        key_press(&mut f, key);
    }
    motion(&mut f, Point::from((150.0, 150.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    motion(&mut f, Point::from((620.0, 320.0)));
    assert_eq!(
        f.state().annotations.marquee,
        Some(Rect::new(150.0, 150.0, 470.0, 170.0)),
        "the live rectangle follows the pointer"
    );
    assert!(f.state().annotations.drag.is_empty(), "nothing is moved");
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Released, 0)
    );
    for key in marquee {
        key_release(&mut f, key);
    }
    assert_eq!(f.state().annotations.marquee, None);
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![2],
            mode: SelectMode::Replace
        }],
        "the item it started on and the one sticking out are left out"
    );
}

#[test]
fn shift_makes_the_marquee_add_to_the_selection() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    drag(
        &mut f,
        &[KEY_LEFTMETA, KEY_LEFTALT, KEY_LEFTSHIFT],
        (390.0, 190.0),
        Some((900.0, 310.0)),
    );
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![2, 3],
            mode: SelectMode::Add
        }]
    );
}

#[test]
fn a_marquee_click_toggles_the_item_under_it_and_does_nothing_on_open_canvas() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    f.state().annotations.select(vec![2]).unwrap();
    drag(&mut f, &[KEY_LEFTMETA, KEY_LEFTALT], (150.0, 150.0), None);
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![1],
            mode: SelectMode::Toggle
        }]
    );
    drag(&mut f, &[KEY_LEFTMETA, KEY_LEFTALT], (50.0, 900.0), None);
    assert_eq!(received(&mut events), vec![]);
    assert_eq!(
        f.state().annotations.selected,
        vec![2],
        "the daemon decides"
    );
}

#[test]
fn other_modifiers_and_a_lock_leave_the_press_alone() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    motion(&mut f, Point::from((50.0, 900.0)));
    key_press(&mut f, KEY_LEFTALT);
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    key_release(&mut f, KEY_LEFTALT);
    f.state().annotations.locked = true;
    key_press(&mut f, KEY_LEFTMETA);
    key_press(&mut f, KEY_LEFTALT);
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    assert_eq!(received(&mut events), vec![]);
}

#[test]
fn a_plain_click_off_the_board_clears_the_selection_and_still_reaches_what_is_under_it() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    f.state().annotations.select(vec![2]).unwrap();
    motion(&mut f, Point::from((50.0, 900.0)));
    key_press(&mut f, KEY_LEFTSHIFT);
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    key_release(&mut f, KEY_LEFTSHIFT);
    assert_eq!(received(&mut events), vec![], "shift keeps the selection");
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![],
            mode: SelectMode::Replace
        }]
    );
    f.state().annotations.select(vec![]).unwrap();
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    assert_eq!(received(&mut events), vec![], "nothing to clear");
}

#[test]
fn close_window_deletes_the_item_under_the_pointer_instead() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    motion(&mut f, Point::from((450.0, 250.0)));
    f.state().execute_action(&Action::CloseWindow);
    assert_eq!(received(&mut events), vec![Event::Deleted { ids: vec![2] }]);
    f.state().annotations.locked = true;
    f.state().execute_action(&Action::CloseWindow);
    f.state().annotations.locked = false;
    motion(&mut f, Point::from((50.0, 900.0)));
    f.state().execute_action(&Action::CloseWindow);
    assert_eq!(received(&mut events), vec![]);
}

#[test]
fn deleting_the_note_being_typed_reports_its_text_first() {
    let (mut f, _server, mut events) = editing("ab");
    events.get_ref().set_nonblocking(true).unwrap();
    assert!(press(&mut f, ModifiersState::default(), Keysym::c));
    motion(&mut f, Point::from((105.0, 105.0)));
    assert!(f.state().delete_annotation_under_pointer());
    assert!(f.state().annotations.editing.is_none());
    assert_eq!(
        received(&mut events),
        vec![
            Event::Edited {
                id: 1,
                text: "abc".into(),
                revision: 2,
            },
            Event::Deleted { ids: vec![1] }
        ]
    );
}

#[test]
fn dragging_a_member_moves_the_whole_selection_in_one_change_and_arrows_follow() {
    let mut items = three_in_a_row();
    items.push(arrow(4, Anchor::Item(1), Anchor::Item(3)));
    items.push(arrow(5, Anchor::Point([100.0, 600.0]), Anchor::Item(3)));
    let (mut f, _server, mut events) = board(items.clone());
    f.state().annotations.select(vec![1, 2, 5]).unwrap();
    let before = f.state().annotation_query();
    let start_of = |resolved: &[driftly_core::protocol::Resolved], id: u64| {
        resolved
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .ends
            .unwrap()[0]
    };

    motion(&mut f, Point::from((150.0, 150.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    motion(&mut f, Point::from((200.0, 175.0)));
    motion(&mut f, Point::from((250.0, 200.0)));
    let during = f.state().annotation_query();
    assert_ne!(
        start_of(&during, 4),
        start_of(&before, 4),
        "an arrow on a dragged item follows it while it moves"
    );
    assert_eq!(
        start_of(&during, 5),
        [200.0, 650.0],
        "a free end moves along"
    );
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Released, 0)
    );

    assert_eq!(
        received(&mut events),
        vec![
            Event::Clicked { id: 1 },
            Event::Changed {
                changes: vec![
                    moved(&items[0], 100.0, 50.0),
                    moved(&items[1], 100.0, 50.0),
                    moved(&items[4], 100.0, 50.0),
                ],
                revision: 2,
            }
        ]
    );
    let Shape::Connector { to, .. } = &f.state().annotations.item(5).unwrap().shape else {
        panic!("an arrow");
    };
    assert_eq!(
        *to,
        Anchor::Item(3),
        "the end on an unselected item stays on it"
    );

    drag(&mut f, &[], (700.0, 250.0), Some((700.0, 300.0)));
    let after = received(&mut events);
    assert_eq!(
        after.last(),
        Some(&Event::Changed {
            changes: vec![moved(&items[2], 0.0, 50.0)],
            revision: 3,
        }),
        "an item outside the selection moves alone"
    );
}

#[test]
fn only_a_single_selection_offers_reshape_handles() {
    let (mut f, _server, _events) = board(three_in_a_row());
    let corner = Point::<f64, Logical>::from((100.0, 100.0));
    let handle = |f: &mut Fixture| {
        let state = f.state();
        let screen = canvas_to_screen(CanvasPos(corner), state.camera(), state.zoom()).0;
        state
            .annotation_handle_under(screen, corner)
            .map(|(id, ..)| id)
    };
    f.state().annotations.select(vec![1]).unwrap();
    assert_eq!(handle(&mut f), Some(1));
    f.state().annotations.select(vec![1, 2]).unwrap();
    assert_eq!(handle(&mut f), None);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_multi_selection_draws_one_outline_and_no_handles() {
    use crate::driftly::annotations::{RESERVED_IDS, SELECTION_ID};
    use smithay::utils::{Physical, Scale, Size};

    let _gl = super::gl::lock();
    let Some(renderer) = super::gl::surfaceless_renderer("multi-selection chrome") else {
        return;
    };
    let mut f = Fixture::new();
    let output = f.add_output(1, (1920, 1080));
    super::gl::install(&mut f, renderer);
    f.state().annotations.set(three_in_a_row()).unwrap();
    let chrome = |f: &mut Fixture, selected: Vec<u64>| {
        f.state().annotations.select(selected).unwrap();
        let mut backend = f
            .state()
            .backend
            .take()
            .expect("the fixture has a renderer");
        {
            let renderer = backend.renderer();
            let elements = crate::render::compose_frame(f.state(), renderer, &output, Vec::new());
            let refs: Vec<&crate::render::OutputRenderElements> = elements.iter().collect();
            crate::render::render_elements_to_rgba(
                renderer,
                Size::<i32, Physical>::from((1920, 1080)),
                Scale::from(1.0),
                &refs,
            )
            .expect("render the frame");
        }
        f.state().backend = Some(backend);
        let mut keys: Vec<u64> = f
            .state()
            .annotations
            .render
            .outputs
            .values()
            .flat_map(|output| output.elements.keys())
            .map(|(id, ..)| *id)
            .filter(|id| *id >= RESERVED_IDS)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    };
    assert_eq!(
        chrome(&mut f, vec![1]),
        vec![SELECTION_ID],
        "one item: its outline and handles"
    );
    assert_eq!(
        chrome(&mut f, vec![1, 2, 3]),
        vec![SELECTION_ID - 2],
        "several: only the shared outline"
    );
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_numbered_frame_wears_its_number_on_a_badge() {
    use smithay::utils::{Physical, Scale, Size};

    fonts();
    let _gl = super::gl::lock();
    let Some(renderer) = super::gl::surfaceless_renderer("number badge") else {
        return;
    };
    let mut f = Fixture::new();
    let output = f.add_output(1, (1920, 1080));
    super::gl::install(&mut f, renderer);
    f.state().set_camera(Point::from((0.0, 0.0)));
    let frame = |slot| {
        let mut item = rect(1, Layer::Below, 0.0, 0.0);
        item.style.color = Color([142, 142, 147, 255]);
        item.shape = Shape::Frame {
            rect: Rect::new(400.0, 400.0, 600.0, 300.0),
            title: "Docs".into(),
            fill: false,
            around: Vec::new(),
            pad: 0.0,
            slot,
        };
        item
    };
    let render = |f: &mut Fixture| {
        let mut backend = f
            .state()
            .backend
            .take()
            .expect("the fixture has a renderer");
        let image = {
            let renderer = backend.renderer();
            let elements = crate::render::compose_frame(f.state(), renderer, &output, Vec::new());
            let refs: Vec<&crate::render::OutputRenderElements> = elements.iter().collect();
            crate::render::render_elements_to_rgba(
                renderer,
                Size::<i32, Physical>::from((1920, 1080)),
                Scale::from(1.0),
                &refs,
            )
            .expect("render the frame")
        };
        f.state().backend = Some(backend);
        image
    };
    let badge_pixels = |image: &[u8]| {
        (380..396)
            .flat_map(|y| (940..1000).map(move |x| (y * 1920 + x) * 4))
            .filter(|&at| {
                let [r, g, b] = [image[at], image[at + 1], image[at + 2]];
                (i32::from(r) - 10).abs() < 30 && (i32::from(g) - 132).abs() < 30 && b > 220
            })
            .count()
    };
    f.state().annotations.set(vec![frame(Some(7))]).unwrap();
    let numbered = render(&mut f);
    assert!(
        badge_pixels(&numbered) > 200,
        "a blue badge sits on the top right corner, above the frame"
    );
    f.state().annotations.set(vec![frame(None)]).unwrap();
    let plain = render(&mut f);
    assert_eq!(badge_pixels(&plain), 0, "an unnumbered frame has no badge");
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
}

fn composed(
    f: &mut Fixture,
    output: &smithay::output::Output,
    pixels: bool,
) -> (usize, Option<Vec<u8>>) {
    use smithay::utils::{Physical, Scale, Size};

    let mut backend = f
        .state()
        .backend
        .take()
        .expect("the fixture has a renderer");
    let composed = {
        let renderer = backend.renderer();
        let elements = crate::render::compose_frame(f.state(), renderer, output, Vec::new());
        let image = pixels.then(|| {
            let refs: Vec<&crate::render::OutputRenderElements> = elements.iter().collect();
            crate::render::render_elements_to_rgba(
                renderer,
                Size::<i32, Physical>::from((1920, 1080)),
                Scale::from(1.0),
                &refs,
            )
            .expect("render the frame")
        });
        (elements.len(), image)
    };
    f.state().backend = Some(backend);
    composed
}

fn gl_scene() -> Option<(Fixture, smithay::output::Output)> {
    let renderer = super::gl::surfaceless_renderer("whiteboard drawing")?;
    let mut f = Fixture::with_config(super::config("[background]\ntype = \"none\"\n"));
    let output = f.add_output(1, (1920, 1080));
    super::gl::install(&mut f, renderer);
    f.state().set_camera(Point::from((0.0, 0.0)));
    Some((f, output))
}

fn end_gl_scene(mut f: Fixture, output: &smithay::output::Output) {
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
}

fn outlined(id: u64, x: f64, y: f64) -> Item {
    let mut item = rect(id, Layer::Below, x, y);
    item.shape = Shape::Rect {
        rect: Rect::new(x, y, 200.0, 100.0),
        fill: false,
    };
    item
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_box_outline_is_one_ring_drawn_on_its_edge() {
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    let (empty, _) = composed(&mut f, &output, false);
    f.state()
        .annotations
        .set(vec![outlined(1, 400.0, 400.0)])
        .unwrap();
    let (drawn, image) = composed(&mut f, &output, true);
    assert_eq!(drawn - empty, 1, "the whole outline is a single element");
    let image = image.unwrap();
    let pixel = |x: usize, y: usize| {
        let at = (y * 1920 + x) * 4;
        [image[at], image[at + 1], image[at + 2], image[at + 3]]
    };
    let [r, g, b, a] = pixel(500, 400);
    assert!(
        a > 200 && r > 200 && g > 160 && b < 80,
        "the top edge is inked: {:?}",
        [r, g, b, a]
    );
    assert!(
        pixel(500, 450)[3] < 10,
        "the inside of an unfilled box is clear"
    );
    assert!(pixel(399, 399)[3] < 10, "the corner is rounded off");
    assert!(pixel(500, 420)[3] < 10, "the ring is only the stroke wide");
    end_gl_scene(f, &output);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn an_item_off_screen_is_not_drawn_until_the_view_reaches_it() {
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    let (empty, _) = composed(&mut f, &output, false);
    let near = rect(1, Layer::Below, 100.0, 100.0);
    let far = outlined(2, 50_000.0, 100.0);
    f.state().annotations.set(vec![near.clone()]).unwrap();
    let (only_near, _) = composed(&mut f, &output, false);
    assert_eq!(
        only_near - empty,
        2,
        "a filled box is its ring and its fill"
    );
    f.state().annotations.set(vec![near, far]).unwrap();
    let (both, _) = composed(&mut f, &output, false);
    assert_eq!(
        both, only_near,
        "the far box costs nothing while it is away"
    );
    f.state().set_camera(Point::from((49_900.0, 0.0)));
    let (there, _) = composed(&mut f, &output, false);
    assert_eq!(there - empty, 1, "only the far box once the view is on it");
    end_gl_scene(f, &output);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn an_unplugged_output_leaves_nothing_drawn_behind() {
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    let second = f.add_output(2, (1920, 1080));
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Below, 100.0, 100.0)])
        .unwrap();
    composed(&mut f, &output, false);
    composed(&mut f, &second, false);
    let cached = |f: &mut Fixture| {
        let mut names: Vec<String> = f
            .state()
            .annotations
            .render
            .outputs
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    };
    assert_eq!(cached(&mut f), vec![output.name(), second.name()]);
    f.remove_output(&second);
    composed(&mut f, &output, false);
    assert_eq!(cached(&mut f), vec![output.name()]);
    end_gl_scene(f, &output);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_frame_below_the_view_is_drawn_while_its_title_reaches_in() {
    fonts();
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    let (empty, _) = composed(&mut f, &output, false);
    let frame = |y| {
        let mut item = rect(1, Layer::Below, 0.0, 0.0);
        item.shape = Shape::Frame {
            rect: Rect::new(400.0, y, 600.0, 300.0),
            title: "Docs".into(),
            fill: false,
            around: Vec::new(),
            pad: 0.0,
            slot: None,
        };
        item
    };
    f.state().annotations.set(vec![frame(1090.0)]).unwrap();
    composed(&mut f, &output, false);
    let (peeking, _) = composed(&mut f, &output, false);
    assert_eq!(
        peeking - empty,
        3,
        "the ring, the title text and its backing still draw"
    );
    f.state().annotations.set(vec![frame(1600.0)]).unwrap();
    composed(&mut f, &output, false);
    let (gone, _) = composed(&mut f, &output, false);
    assert_eq!(gone, empty, "a frame well below the view draws nothing");
    end_gl_scene(f, &output);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_code_block_repaints_its_panel_in_the_theme_the_daemon_sends() {
    use crate::driftly::annotations::highlight;
    use smithay::utils::{Physical, Scale, Size};

    fonts();
    let _gl = super::gl::lock();
    let Some(renderer) = super::gl::surfaceless_renderer("code theme") else {
        return;
    };
    let mut f = Fixture::new();
    let output = f.add_output(1, (1920, 1080));
    super::gl::install(&mut f, renderer);
    f.state().set_camera(Point::from((0.0, 0.0)));
    f.state()
        .annotations
        .set(vec![note(1, "```\nsame\n```")])
        .unwrap();
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    let probe = |image: &[u8]| {
        let (x, y) = (
            (bounds.x + 3.0) as usize,
            (bounds.y + bounds.h / 2.0) as usize,
        );
        let at = (y * 1920 + x) * 4;
        [image[at], image[at + 1], image[at + 2]]
    };
    let close = |seen: [u8; 3], theme: CodeTheme| {
        let wanted = highlight::background(theme);
        seen.iter()
            .zip(wanted)
            .all(|(seen, wanted)| seen.abs_diff(wanted) <= 2)
    };
    let render = |f: &mut Fixture| {
        let mut backend = f
            .state()
            .backend
            .take()
            .expect("the fixture has a renderer");
        let image = {
            let renderer = backend.renderer();
            let elements = crate::render::compose_frame(f.state(), renderer, &output, Vec::new());
            let refs: Vec<&crate::render::OutputRenderElements> = elements.iter().collect();
            crate::render::render_elements_to_rgba(
                renderer,
                Size::<i32, Physical>::from((1920, 1080)),
                Scale::from(1.0),
                &refs,
            )
            .expect("render the frame")
        };
        f.state().backend = Some(backend);
        image
    };
    let first = probe(&render(&mut f));
    assert!(close(first, CodeTheme::OceanDark), "{first:?}");
    let light = Request::Ui {
        scale: 1.0,
        code_theme: CodeTheme::SolarizedLight,
    };
    assert_eq!(reply(&mut f, light), Ok(Response::Done));
    let second = probe(&render(&mut f));
    assert!(close(second, CodeTheme::SolarizedLight), "{second:?}");
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
}

fn reply(f: &mut Fixture, request: Request) -> Result<Response, String> {
    let (server, client) = UnixStream::pair().unwrap();
    serve(&server, request, f.state()).unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    match value.get("Err").and_then(serde_json::Value::as_str) {
        Some(error) => Err(error.to_string()),
        None => Ok(serde_json::from_value(value["Ok"]["Annotations"].clone()).unwrap()),
    }
}

fn standin(f: &mut Fixture, app_id: &str, rect: Rect, csd: bool) -> Result<u64, String> {
    let request = Request::Standin {
        app_id: app_id.into(),
        rect,
        csd,
    };
    match reply(f, request)? {
        Response::Standin { id } => Ok(id),
        other => panic!("a placeholder id, not {other:?}"),
    }
}

fn dismiss(f: &mut Fixture, ids: Vec<u64>) -> Vec<u64> {
    match reply(f, Request::Dismiss { ids }).unwrap() {
        Response::Dismissed { ids } => ids,
        other => panic!("dismissed ids, not {other:?}"),
    }
}

fn placeholder_scene(apps: &[&str]) -> (Fixture, super::real::TempDir) {
    let tmp = super::real::TempDir::new();
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state().set_camera(Point::from((0.0, 0.0)));
    super::relaunch::inject_cache(&mut f, &tmp, apps);
    f.state().session_store.path = Some(tmp.path().join("session.json"));
    (f, tmp)
}

fn standin_body(
    f: &mut Fixture,
    id: u64,
) -> (Point<i32, Logical>, smithay::utils::Size<i32, Logical>) {
    let state = f.state();
    let element = state
        .stage
        .window_by_id(driftwm::stage::ElementId(id))
        .expect("the placeholder is on the stage")
        .clone();
    let standin = element
        .suspended()
        .expect("a placeholder, not a live window");
    (
        state.stage.position_of(&element).unwrap(),
        standin.size.get(),
    )
}

#[test]
fn a_placeholder_made_over_the_annotation_channel_sits_on_its_frame_and_is_saved() {
    let (mut f, tmp) = placeholder_scene(&["editor"]);
    let frame = Rect::new(500.0, 300.0, 600.0, 400.0);
    let id = standin(&mut f, "editor", frame, false).unwrap();
    let chrome = f.state().suspended_chrome();
    let (loc, size) = standin_body(&mut f, id);
    assert_eq!(
        (loc.x, loc.y),
        (500 + chrome.border, 300 + chrome.bar + chrome.border),
        "the visual frame's top-left is the requested corner"
    );
    assert_eq!(
        (size.w, size.h),
        (
            600 - 2 * chrome.border,
            400 - chrome.bar - 2 * chrome.border
        )
    );
    let window = f.state().annotation_window_ref(id).unwrap();
    assert_eq!(window.app_id, "editor");
    assert!(!window.csd);
    assert_eq!(
        window.rect,
        Rect::new(
            f64::from(loc.x),
            f64::from(loc.y),
            f64::from(size.w),
            f64::from(size.h)
        ),
        "an SSD app will draw its content where the body is"
    );

    let drawn = standin(&mut f, "editor", frame, true).unwrap();
    let csd = f.state().annotation_window_ref(drawn).unwrap();
    assert!(csd.csd);
    assert_eq!(
        csd.rect,
        Rect::new(
            f64::from(loc.x),
            f64::from(loc.y - chrome.bar),
            f64::from(size.w),
            f64::from(size.h + chrome.bar)
        ),
        "a CSD app takes the bar's height too, so its content starts above the body"
    );

    assert!(f.state().session_store_dirty());
    f.state().session_store_write_now();
    let saved = driftwm::session::read(&tmp.path().join("session.json"));
    assert_eq!(saved.entries.len(), 2);
    for (entry, csd) in saved.entries.iter().zip([false, true]) {
        // canvas.rs internal_to_rule: (x + w / 2, -(y + h / 2)) for the frame's top-left and size
        assert_eq!(entry.position, [800, -500]);
        assert_eq!(entry.size, [600, 400]);
        assert_eq!(entry.origin, driftwm::session::Origin::Explicit);
        assert_eq!((entry.app_id.as_str(), entry.csd), ("editor", csd));
    }

    assert_eq!(dismiss(&mut f, vec![id, drawn, id]), vec![id, drawn]);
    assert!(
        f.state()
            .stage
            .window_by_id(driftwm::stage::ElementId(id))
            .is_none()
    );
    assert_eq!(dismiss(&mut f, vec![id]), Vec::<u64>::new(), "already gone");
}

#[test]
fn an_app_that_cannot_be_a_placeholder_is_refused_and_nothing_changes() {
    let (mut f, _tmp) = placeholder_scene(&["editor"]);
    let (_, live) = window(&mut f, "editor", (0, 0));
    let count = |f: &mut Fixture| f.state().stage.windows().count();
    let before = count(&mut f);
    f.state().session_store_write_now();
    let good = Rect::new(0.0, 0.0, 400.0, 300.0);
    let refused = standin(&mut f, "not-installed", good, false).unwrap_err();
    assert!(
        refused.contains("no launchable .desktop entry"),
        "{refused}"
    );
    for bad in [
        Rect::new(0.0, 0.0, f64::NAN, 300.0),
        Rect::new(0.0, 0.0, 0.2, 300.0),
        Rect::new(2.0e7, 0.0, 400.0, 300.0),
        Rect::new(0.0, 0.0, 40000.0, 300.0),
    ] {
        assert!(standin(&mut f, "editor", bad, false).is_err(), "{bad:?}");
    }
    assert!(standin(&mut f, "", good, false).is_err());
    assert_eq!(count(&mut f), before);
    assert!(!f.state().session_store_dirty());
    assert_eq!(
        dismiss(&mut f, vec![live]),
        Vec::<u64>::new(),
        "a live window is never dismissed"
    );
    assert_eq!(count(&mut f), before);
}

#[test]
fn a_mark_on_a_placeholder_is_shown_in_place_and_keeps_its_window_across_the_launch() {
    let (mut f, _tmp) = placeholder_scene(&["editor"]);
    let id = standin(
        &mut f,
        "editor",
        Rect::new(500.0, 300.0, 600.0, 400.0),
        false,
    )
    .unwrap();
    let (loc, _) = standin_body(&mut f, id);
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(id), 50.0, 50.0)])
        .unwrap();
    let resolved = f.state().annotation_query().remove(0);
    let origin = [f64::from(loc.x), f64::from(loc.y)];
    assert_eq!(resolved.origin, Some(origin));
    assert!(resolved.bounds.is_some());
    let (x, y) = (origin[0] + 52.0, origin[1] + 80.0);
    assert_eq!(under(&mut f, x, y), Some(1), "on the placeholder, above it");

    let sid = f
        .state()
        .stage
        .window_by_id(driftwm::stage::ElementId(id))
        .and_then(|element| element.suspended().map(|standin| standin.id))
        .unwrap();
    assert!(f.state().relaunch_suspended(sid));
    let token = f.state().pending_relaunch_token_for_test(sid).unwrap();
    let client = f.add_client();
    let surface = super::relaunch::begin_window(&mut f, client, "editor");
    super::relaunch::present_token(&mut f, client, &surface, token);
    super::relaunch::finish_window(&mut f, client, &surface, (300, 200));
    let launched = window_by_app_id(&mut f, "editor").unwrap();
    assert_eq!(
        f.state().stage.id_of(&launched).map(|id| id.0),
        Some(id),
        "the launched window keeps the placeholder's id"
    );
    assert!(
        f.state()
            .stage
            .window_by_id(driftwm::stage::ElementId(id))
            .is_some_and(|element| element.suspended().is_none())
    );
    let after = f.state().annotation_query().remove(0);
    assert_eq!(after.origin, Some(origin), "the mark stays where it was");
    assert_eq!(under(&mut f, x, y), Some(1));
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_mark_on_a_placeholder_is_drawn_over_it() {
    use smithay::utils::{Physical, Scale, Size};

    let _gl = super::gl::lock();
    let Some(renderer) = super::gl::surfaceless_renderer("placeholder mark") else {
        return;
    };
    let (mut f, _tmp) = placeholder_scene(&["editor"]);
    let output = f.state().active_output().unwrap();
    super::gl::install(&mut f, renderer);
    let id = standin(
        &mut f,
        "editor",
        Rect::new(400.0, 300.0, 800.0, 500.0),
        false,
    )
    .unwrap();
    let (loc, _) = standin_body(&mut f, id);
    let mut mark = rect(1, Layer::Attached(id), 100.0, 100.0);
    mark.style.width = 8.0;
    f.state().annotations.set(vec![mark]).unwrap();
    let mut backend = f
        .state()
        .backend
        .take()
        .expect("the fixture has a renderer");
    let image = {
        let renderer = backend.renderer();
        let elements = crate::render::compose_frame(f.state(), renderer, &output, Vec::new());
        let refs: Vec<&crate::render::OutputRenderElements> = elements.iter().collect();
        crate::render::render_elements_to_rgba(
            renderer,
            Size::<i32, Physical>::from((1920, 1080)),
            Scale::from(1.0),
            &refs,
        )
        .expect("render the frame")
    };
    f.state().backend = Some(backend);
    let top = (loc.y + 100) as usize;
    let yellow = (loc.x as usize + 120..loc.x as usize + 280)
        .map(|x| (top * 1920 + x) * 4)
        .filter(|&at| image[at] > 200 && image[at + 1] > 170 && image[at + 2] < 90)
        .count();
    assert!(
        yellow > 140,
        "the mark's top edge is drawn over the placeholder: {yellow}"
    );
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
    dismiss(&mut f, vec![id]);
}

#[test]
fn the_place_pick_returns_the_corner_under_the_pointer_and_escape_cancels() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let (_server, mut events) = subscribed(&mut f);
    let place = |token| Request::Pick {
        pick: Pick {
            token,
            mode: PickMode::Place {
                size: [400.0, 200.0],
            },
            hint: "place it".into(),
        },
    };
    motion(&mut f, Point::from((1000.0, 600.0)));
    reply(&mut f, place(1)).unwrap();
    assert!(f.state().annotations.pick.is_some());
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, 0)
    );
    assert_eq!(
        received(&mut events),
        vec![Event::Picked {
            token: 1,
            picked: driftly_core::protocol::Picked::Placed { at: [800.0, 500.0] },
        }],
        "the outline is centered on the pointer and the answer is its top-left"
    );
    assert!(f.state().annotations.pick.is_none());

    reply(&mut f, place(2)).unwrap();
    motion(&mut f, Point::from((300.0, 300.0)));
    assert!(press(&mut f, ModifiersState::default(), Keysym::Return));
    assert_eq!(
        received(&mut events),
        vec![Event::Picked {
            token: 2,
            picked: driftly_core::protocol::Picked::Placed { at: [100.0, 200.0] },
        }]
    );

    reply(&mut f, place(3)).unwrap();
    assert!(press(&mut f, ModifiersState::default(), Keysym::Escape));
    assert_eq!(
        received(&mut events),
        vec![Event::PickCancelled { token: 3 }]
    );
    assert!(f.state().annotations.pick.is_none());

    let flat = Request::Pick {
        pick: Pick {
            token: 4,
            mode: PickMode::Place { size: [0.0, 200.0] },
            hint: String::new(),
        },
    };
    assert!(reply(&mut f, flat).is_err());
    assert!(f.state().annotations.pick.is_none());
}

#[test]
fn a_config_reload_tells_the_subscriber_and_a_broken_one_does_not() {
    let mut f = Fixture::new();
    let (_server, mut events) = subscribed(&mut f);
    f.state()
        .reload_config_from_contents("[navigation]\ndrift = 0.75\n");
    assert_eq!(received(&mut events), vec![Event::ConfigReloaded]);
    f.state().reload_config_from_contents("not [valid toml");
    assert_eq!(received(&mut events), Vec::new());
}

#[test]
fn a_workspace_activation_goes_to_the_subscriber_and_to_the_bookmark_without_one() {
    use driftwm::protocols::ext_workspace::ExtWorkspaceHandler;

    let (mut f, server, mut events) = board(Vec::new());
    f.state().bookmarks.insert("3".into(), [900.0, -400.0]);
    let before = f.state().landing_view().0;
    f.state().workspace_activate("3".into());
    assert_eq!(
        received(&mut events),
        vec![Event::Workspace { name: "3".into() }]
    );
    assert_eq!(
        f.state().landing_view().0,
        before,
        "the subscriber decides where the view goes"
    );

    f.state().annotation_client_gone(server.as_raw_fd());
    f.state().workspace_activate("3".into());
    assert_ne!(f.state().landing_view().0, before);
}

fn box_on(f: &mut Fixture, line: usize) -> Option<(f64, f64)> {
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    let view = texts.get_mut(1)?;
    (0..bounds.h as i32)
        .flat_map(|y| (0..bounds.w as i32).map(move |x| (x, y)))
        .find(|(x, y)| {
            view.task_at(f64::from(*x), f64::from(*y))
                .is_some_and(|spot| spot.0 == line)
        })
        .map(|(x, y)| (bounds.x + f64::from(x), bounds.y + f64::from(y)))
}

fn click(f: &mut Fixture, at: (f64, f64)) -> bool {
    motion(f, Point::from(at));
    let taken = f
        .state()
        .annotation_button(BTN_LEFT, ButtonState::Pressed, 0);
    f.state()
        .annotation_button(BTN_LEFT, ButtonState::Released, 0);
    taken
}

#[test]
fn clicking_a_drawn_box_toggles_its_task_without_selecting_or_editing_the_note() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, "- [ ] milk\n- [x] eggs")]);
    let open = box_on(&mut f, 0).expect("an open box is drawn");
    assert!(click(&mut f, open));
    assert!(
        f.state().swallowed_buttons.contains(&BTN_LEFT),
        "the release never reaches a client"
    );
    let toggled = "- [x] milk\n- [x] eggs";
    assert_eq!(text_of(&mut f), toggled);
    assert_eq!(
        received(&mut events),
        [Event::Edited {
            id: 1,
            text: toggled.into(),
            revision: 2,
        }]
    );
    let checked = box_on(&mut f, 1).expect("a checked box is drawn");
    assert!(click(&mut f, checked));
    assert_eq!(text_of(&mut f), "- [x] milk\n- [ ] eggs");
    assert!(
        f.state().annotations.editing.is_none(),
        "two quick clicks on boxes are not a double click"
    );
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    drag(&mut f, &[], (bounds.right() - 3.0, bounds.y + 8.0), None);
    let seen = received(&mut events);
    assert!(seen.contains(&Event::Clicked { id: 1 }), "{seen:?}");
    assert_eq!(text_of(&mut f), "- [x] milk\n- [ ] eggs");
}

#[test]
fn a_box_does_not_toggle_while_annotations_are_locked() {
    fonts();
    let (mut f, _server, _events) = board(vec![note(1, "- [ ] milk")]);
    let open = box_on(&mut f, 0).unwrap();
    f.state().annotations.locked = true;
    assert!(!click(&mut f, open));
    assert_eq!(text_of(&mut f), "- [ ] milk");
}

#[test]
fn a_box_clicked_while_editing_toggles_in_the_text_being_typed() {
    let (mut f, _server, _events) = editing("- [ ] a\nb");
    let at = box_on(&mut f, 0).expect("a box off the typed line is drawn");
    assert!(click(&mut f, at));
    assert!(f.state().annotations.editing.is_some());
    assert_eq!(
        text_of(&mut f),
        "- [ ] a\nb",
        "the item keeps its text until editing ends"
    );
    let plain = ModifiersState::default();
    press(&mut f, plain, Keysym::Up);
    assert_eq!(box_on(&mut f, 0), None, "the typed line shows its source");
    press(&mut f, plain, Keysym::Escape);
    assert_eq!(text_of(&mut f), "- [x] a\nb");
}

#[test]
fn enter_continues_a_list_and_tab_nests_it() {
    let (mut f, _server, _events) = editing("- [x] a");
    let plain = ModifiersState::default();
    for sym in [
        Keysym::Return,
        Keysym::b,
        Keysym::Return,
        Keysym::Tab,
        Keysym::c,
        Keysym::Return,
        Keysym::Return,
        Keysym::Return,
        Keysym::d,
    ] {
        assert!(press(&mut f, plain, sym));
    }
    press(&mut f, plain, Keysym::Escape);
    assert_eq!(text_of(&mut f), "- [x] a\n- [ ] b\n  - [ ] c\nd");
}

#[test]
fn shift_enter_and_shift_tab_stay_inside_the_list() {
    let (mut f, _server, _events) = editing("1. a\n   1. b");
    let plain = ModifiersState::default();
    let shift = ModifiersState {
        shift: true,
        ..plain
    };
    assert!(press(&mut f, shift, Keysym::ISO_Left_Tab));
    assert!(press(&mut f, shift, Keysym::Return));
    assert!(press(&mut f, plain, Keysym::x));
    press(&mut f, plain, Keysym::Escape);
    assert_eq!(text_of(&mut f), "1. a\n2. b\n   x");
}
