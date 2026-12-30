use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

use driftly_core::edit::Handle;
use driftly_core::model::{
    Anchor, Color, Heads, Item, Layer, NoteStyle, Rect, Route, RunMark, RunState, Shape, Style,
};
use driftly_core::patch::Patch;
use driftly_core::protocol::{
    Change, CodeTheme, Event, Menu, MenuChoice, MenuRow, Pick, PickMode, Request, Response,
    SelectMode,
};
use smithay::backend::input::{ButtonState, InputTime};
use smithay::desktop::Window;
use smithay::input::keyboard::{Keysym, ModifiersState};
use smithay::utils::{Logical, Point};

use crate::driftly::annotations::ipc::serve;
use crate::state::StageWindow;
use driftwm::canvas::{CanvasLoc, CanvasPos, canvas_to_screen};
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
            label: String::new(),
        },
        style: Style {
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            font_size: 16.0,
        },
        broken: false,
        runs: Vec::new(),
        tail: false,
    }
}

fn window(f: &mut Fixture, app_id: &str, at: (i32, i32)) -> (Window, u64) {
    let client = f.add_client();
    map_window(f, client, app_id, (400, 300));
    let window = window_by_app_id(f, app_id).unwrap();
    f.state()
        .map_window(StageWindow::Client(window.clone()), at, false);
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
        .map_window(StageWindow::Client(moved), (100, 40), false);
    assert_eq!(origin(&mut f), Some([100.0, 40.0]));
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Attached(987_654), 50.0, 50.0)])
        .unwrap();
    assert_eq!(origin(&mut f), None);
    assert_eq!(f.state().annotation_query()[0].bounds, None);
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
            mode: PickMode::Target {
                items: false,
                windows: true,
            },
            hint: "choose".into(),
            tool: String::new(),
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
        label: String::new(),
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
        wrap: None,
        max_height: None,
        file: None,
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
    present(&mut f, &["sh", "py"]);
    f.state().annotations.set(vec![item]).unwrap();
    let (server, client) = UnixStream::pair().unwrap();
    let mut events = BufReader::new(client);
    serve(&server, Request::Subscribe, f.state()).unwrap();
    serve(
        &server,
        Request::Edit {
            id: Some(1),
            at: None,
        },
        f.state(),
    )
    .unwrap();
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    line.clear();
    events.read_line(&mut line).unwrap();
    assert!(line.contains("done"), "{line}");
    (f, server, events)
}

fn press(f: &mut Fixture, modifiers: ModifiersState, sym: Keysym) -> bool {
    f.state().annotation_key(&modifiers, sym, None, 0)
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
    assert!(
        !f.state()
            .annotation_button(0x110, ButtonState::Pressed, InputTime::from_millis(0))
    );
    f.state().annotations.locked = false;
    assert!(
        f.state()
            .annotation_button(0x110, ButtonState::Pressed, InputTime::from_millis(0))
    );
    assert!(
        f.state()
            .annotation_button(0x110, ButtonState::Released, InputTime::from_millis(0))
    );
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

fn present(f: &mut Fixture, runners: &[&str]) {
    let ui = Request::Ui {
        scale: 1.0,
        code_theme: CodeTheme::default(),
        runners: runners.iter().map(|lang| lang.to_string()).collect(),
        keys: Vec::new(),
    };
    assert_eq!(reply(f, ui), Ok(Response::Done));
}

fn board(items: Vec<Item>) -> (Fixture, UnixStream, BufReader<UnixStream>) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    present(&mut f, &["sh", "py"]);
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
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    if let Some(to) = to {
        motion(
            f,
            Point::from(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0)),
        );
        motion(f, Point::from(to));
    }
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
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

fn mode_on(f: &mut Fixture) {
    let on = Request::Mode {
        on: true,
        pen: "default pen".into(),
    };
    assert_eq!(reply(f, on), Ok(Response::Done));
}

#[test]
fn in_the_mode_a_drag_on_empty_canvas_selects_only_what_lies_fully_inside() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    mode_on(&mut f);
    motion(&mut f, Point::from((380.0, 150.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((620.0, 320.0)));
    assert_eq!(
        f.state().annotations.marquee,
        Some(Rect::new(380.0, 150.0, 240.0, 170.0)),
        "the live rectangle follows the pointer"
    );
    assert!(f.state().annotations.drag.is_empty(), "nothing is moved");
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
    assert_eq!(f.state().annotations.marquee, None);
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![2],
            mode: SelectMode::Replace
        }],
        "the one sticking out is left out"
    );
}

#[test]
fn in_the_mode_shift_makes_the_marquee_add_to_the_selection() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    mode_on(&mut f);
    drag(
        &mut f,
        &[KEY_LEFTSHIFT],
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
fn in_the_mode_shift_click_toggles_an_item_and_a_plain_click_on_empty_canvas_clears() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    mode_on(&mut f);
    f.state().annotations.select(vec![2]).unwrap();
    drag(&mut f, &[KEY_LEFTSHIFT], (150.0, 150.0), None);
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![1],
            mode: SelectMode::Toggle
        }]
    );
    drag(&mut f, &[], (50.0, 900.0), None);
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![],
            mode: SelectMode::Replace
        }]
    );
    assert_eq!(
        f.state().annotations.selected,
        vec![2],
        "the daemon decides"
    );
}

#[test]
fn the_old_mod_alt_marquee_is_gone_and_a_lock_leaves_the_press_alone() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    motion(&mut f, Point::from((50.0, 900.0)));
    key_press(&mut f, KEY_LEFTMETA);
    key_press(&mut f, KEY_LEFTALT);
    assert!(!f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Pressed,
        InputTime::from_millis(0)
    ));
    key_release(&mut f, KEY_LEFTALT);
    key_release(&mut f, KEY_LEFTMETA);
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0)),
        "outside the mode a plain press on empty canvas pans as before"
    );
    mode_on(&mut f);
    f.state().annotations.locked = true;
    assert!(!f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Pressed,
        InputTime::from_millis(0)
    ));
    assert_eq!(received(&mut events), vec![]);
}

#[test]
fn a_plain_click_off_the_board_clears_the_selection_and_still_reaches_what_is_under_it() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    f.state().annotations.select(vec![2]).unwrap();
    motion(&mut f, Point::from((50.0, 900.0)));
    key_press(&mut f, KEY_LEFTSHIFT);
    assert!(!f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Pressed,
        InputTime::from_millis(0)
    ));
    key_release(&mut f, KEY_LEFTSHIFT);
    assert_eq!(received(&mut events), vec![], "shift keeps the selection");
    assert!(!f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Pressed,
        InputTime::from_millis(0)
    ));
    assert_eq!(
        received(&mut events),
        vec![Event::Selected {
            ids: vec![],
            mode: SelectMode::Replace
        }]
    );
    f.state().annotations.select(vec![]).unwrap();
    assert!(!f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Pressed,
        InputTime::from_millis(0)
    ));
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
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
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
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));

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
                carried: None,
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
            carried: None,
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
        label: String::new(),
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
        runners: Vec::new(),
        keys: Vec::new(),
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

fn standin_body(f: &mut Fixture, id: u64) -> (CanvasLoc, smithay::utils::Size<i32, Logical>) {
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
        (loc.x(), loc.y()),
        (
            f64::from(500 + chrome.border),
            f64::from(300 + chrome.bar + chrome.border)
        ),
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
        Rect::new(loc.x(), loc.y(), f64::from(size.w), f64::from(size.h)),
        "an SSD app will draw its content where the body is"
    );

    let drawn = standin(&mut f, "editor", frame, true).unwrap();
    let csd = f.state().annotation_window_ref(drawn).unwrap();
    assert!(csd.csd);
    assert_eq!(
        csd.rect,
        Rect::new(
            loc.x(),
            loc.y() - f64::from(chrome.bar),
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
    let origin = [loc.x(), loc.y()];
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
    let top = loc.y() as usize + 100;
    let yellow = (loc.x() as usize + 120..loc.x() as usize + 280)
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
            tool: String::new(),
        },
    };
    motion(&mut f, Point::from((1000.0, 600.0)));
    reply(&mut f, place(1)).unwrap();
    assert!(f.state().annotations.pick.is_some());
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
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
            tool: String::new(),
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
    let taken =
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0));
    f.state()
        .annotation_button(BTN_LEFT, ButtonState::Released, InputTime::from_millis(0));
    taken
}

#[test]
fn clicking_a_drawn_box_asks_the_daemon_to_toggle_it_without_selecting_or_editing_the_note() {
    fonts();
    let text = "- [ ] milk\n- [x] eggs";
    let (mut f, _server, mut events) = board(vec![note(1, text)]);
    let open = box_on(&mut f, 0).expect("an open box is drawn");
    assert!(click(&mut f, open));
    assert!(
        f.state().swallowed_buttons.contains(&BTN_LEFT),
        "the release never reaches a client"
    );
    let checked = box_on(&mut f, 1).expect("a checked box is drawn");
    assert!(click(&mut f, checked));
    assert_eq!(
        received(&mut events),
        [
            Event::ToggleWanted {
                id: 1,
                line: 0,
                index: 2,
            },
            Event::ToggleWanted {
                id: 1,
                line: 1,
                index: 2,
            },
        ]
    );
    assert_eq!(
        text_of(&mut f),
        text,
        "the daemon changes the text, not the click"
    );
    assert!(
        f.state().annotations.editing.is_none(),
        "two quick clicks on boxes are not a double click"
    );
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    drag(&mut f, &[], (bounds.right() - 3.0, bounds.y + 8.0), None);
    let seen = received(&mut events);
    assert!(seen.contains(&Event::Clicked { id: 1 }), "{seen:?}");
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

fn buttons(f: &mut Fixture) -> Vec<(usize, (f64, f64))> {
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    let Some(view) = texts.get_mut(1) else {
        return Vec::new();
    };
    let mut found: Vec<(usize, Vec<(f64, f64)>)> = Vec::new();
    for y in 0..bounds.h as i32 {
        for x in 0..bounds.w as i32 {
            let (x, y) = (f64::from(x), f64::from(y));
            let Some(block) = view.run_at(x, y) else {
                continue;
            };
            match found.iter_mut().find(|(seen, _)| *seen == block) {
                Some((_, spots)) => spots.push((x, y)),
                None => found.push((block, vec![(x, y)])),
            }
        }
    }
    found
        .into_iter()
        .map(|(block, spots)| {
            let count = spots.len() as f64;
            let (sx, sy) = spots
                .iter()
                .fold((0.0, 0.0), |(sx, sy), (x, y)| (sx + x, sy + y));
            (block, (bounds.x + sx / count, bounds.y + sy / count))
        })
        .collect()
}

fn button_on(f: &mut Fixture, block: usize) -> Option<(f64, f64)> {
    buttons(f)
        .into_iter()
        .find(|(seen, _)| *seen == block)
        .map(|(_, at)| at)
}

const TWO_RUNS: &str =
    "```sh run\necho a\n```\n\n```rust\nfn x() {}\n```\n\n- [ ] task\n\n```py run\nprint(1)\n```";

#[test]
fn clicking_the_button_asks_the_daemon_to_run() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, TWO_RUNS)]);
    let found = buttons(&mut f);
    assert_eq!(
        found.iter().map(|(block, _)| *block).collect::<Vec<_>>(),
        [0, 1],
        "only run blocks get a button, counted among run blocks"
    );
    assert!(click(&mut f, found[1].1));
    assert!(
        f.state().swallowed_buttons.contains(&BTN_LEFT),
        "the release never reaches a client"
    );
    assert!(click(&mut f, found[0].1));
    assert_eq!(
        received(&mut events),
        [
            Event::RunWanted { id: 1, block: 1 },
            Event::RunWanted { id: 1, block: 0 },
        ],
        "no click, selection or drag reaches the daemon"
    );
    assert!(!f.state().annotations.grab_active);
    assert!(f.state().annotations.editing.is_none());
}

#[test]
fn the_button_works_while_locked_and_nothing_else_does() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, TWO_RUNS)]);
    let run = button_on(&mut f, 0).unwrap();
    let task = box_on(&mut f, 8).unwrap();
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    f.state().annotations.locked = true;
    assert!(click(&mut f, run));
    assert!(!click(&mut f, task));
    assert!(!click(&mut f, (bounds.x + 8.0, bounds.y + bounds.h - 8.0)));
    assert_eq!(
        received(&mut events),
        [Event::RunWanted { id: 1, block: 0 }]
    );
}

#[test]
fn the_button_works_while_typing_in_its_note() {
    let (mut f, _server, mut events) = editing(TWO_RUNS);
    events.get_ref().set_nonblocking(true).unwrap();
    let run = button_on(&mut f, 1).expect("the typed note keeps its buttons");
    assert!(click(&mut f, run));
    assert!(f.state().annotations.editing.is_some());
    let seen = received(&mut events);
    assert!(
        seen.contains(&Event::RunWanted { id: 1, block: 1 }),
        "{seen:?}"
    );
}

#[test]
fn a_block_with_bad_flags_has_no_button() {
    fonts();
    let text = "```sh run nope\nls\n```\n\n```sh run confirm\nls\n```";
    let (mut f, _server, mut events) = board(vec![note(1, text)]);
    let found = buttons(&mut f);
    assert_eq!(
        found.iter().map(|(block, _)| *block).collect::<Vec<_>>(),
        [1],
        "the bad block still takes its place in the count"
    );
    f.state()
        .annotations
        .set(vec![note(1, "```sh run nope\nls\n```")])
        .unwrap();
    assert!(buttons(&mut f).is_empty());
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    click(&mut f, (bounds.right() - 14.0, bounds.y + 14.0));
    let seen = received(&mut events);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::RunWanted { .. })),
        "{seen:?}"
    );
}

#[test]
fn a_language_without_a_runner_has_no_button() {
    fonts();
    let text = "```lua run\nprint(1)\n```\n\n```lua run\n#!/usr/bin/env lua\nprint(2)\n```\n\n```sh run\nls\n```";
    let (mut f, _server, mut events) = board(vec![note(1, text)]);
    let shown = |f: &mut Fixture| {
        buttons(f)
            .iter()
            .map(|(block, _)| *block)
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut f), [1, 2], "a shebang runs without a runner");
    present(&mut f, &["sh", "lua"]);
    assert_eq!(shown(&mut f), [0, 1, 2]);
    present(&mut f, &[]);
    f.state()
        .annotations
        .set(vec![note(1, "```lua run\nprint(1)\n```")])
        .unwrap();
    assert!(buttons(&mut f).is_empty());
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    click(&mut f, (bounds.right() - 14.0, bounds.y + 14.0));
    let seen = received(&mut events);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::RunWanted { .. })),
        "{seen:?}"
    );
}

fn capped(id: u64, text: &str, max_height: f64) -> Item {
    let mut item = note(id, text);
    if let Shape::Note {
        max_height: cap, ..
    } = &mut item.shape
    {
        *cap = Some(max_height);
    }
    item
}

fn scroll(f: &mut Fixture, delta: f64) {
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    assert!(texts.get_mut(1).unwrap().scroll_by(delta));
}

#[test]
fn the_button_follows_the_scroll_and_a_hidden_one_is_not_clickable() {
    fonts();
    let prose = |from: usize| {
        (from..from + 15)
            .map(|row| format!("row {row}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let code = (0..20)
        .map(|row| format!("echo {row}"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!("{}\n```sh run\n{code}\n```\n{}", prose(0), prose(15));
    let (mut f, _server, mut events) = board(vec![capped(1, &text, 200.0)]);
    let top = f.state().annotation_query()[0].bounds.unwrap().y;
    assert_eq!(button_on(&mut f, 0), None, "the panel starts below the cut");
    scroll(&mut f, 200.0);
    let entered = button_on(&mut f, 0).expect("the panel scrolled into view");
    scroll(&mut f, 20.0);
    let lifted = button_on(&mut f, 0).unwrap();
    assert!(
        (entered.1 - lifted.1 - 20.0).abs() < 1.5,
        "{entered:?} {lifted:?}"
    );
    scroll(&mut f, 300.0);
    let pinned = button_on(&mut f, 0).expect("a panel partly in view keeps its button");
    assert!(
        pinned.1 - top < 30.0,
        "pinned to the visible top: {pinned:?}"
    );
    assert!((pinned.0 - entered.0).abs() < 1.5);
    assert!(click(&mut f, pinned));
    assert_eq!(
        received(&mut events),
        [Event::RunWanted { id: 1, block: 0 }]
    );
    scroll(&mut f, -1000.0);
    assert_eq!(button_on(&mut f, 0), None);
    click(&mut f, pinned);
    click(&mut f, entered);
    let seen = received(&mut events);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::RunWanted { .. })),
        "{seen:?}"
    );
}

fn at_end(f: &mut Fixture) -> bool {
    f.state().annotation_query();
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    let view = texts.get_mut(1).unwrap();
    assert!(view.scrolls());
    let row = view.row();
    let moved = view.scroll_by(row);
    if moved {
        view.scroll_by(-row);
    }
    !moved
}

#[test]
fn a_tailed_note_stays_at_its_end_as_output_grows() {
    fonts();
    let output = |rows: usize| {
        (0..rows)
            .map(|row| format!("out {row}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (mut f, _server, _events) = board(vec![capped(1, &output(20), 100.0)]);
    assert!(!at_end(&mut f), "an untailed note opens at its top");
    let mut tailed = capped(1, &output(20), 100.0);
    tailed.tail = true;
    f.state().annotations.set(vec![tailed.clone()]).unwrap();
    assert!(at_end(&mut f), "the same text starts tailing");
    for rows in [40, 80] {
        tailed.shape.set_text(output(rows));
        f.state().annotations.set(vec![tailed.clone()]).unwrap();
        assert!(at_end(&mut f), "{rows} rows");
    }
    let mut fresh = Fixture::new();
    fresh.add_output(1, (1920, 1080));
    fresh.state().annotations.set(vec![tailed.clone()]).unwrap();
    assert!(
        at_end(&mut fresh),
        "a view made for a tailed note starts at its end"
    );
    let mut quick = Fixture::new();
    quick.add_output(1, (1920, 1080));
    quick.state().annotations.set(vec![tailed.clone()]).unwrap();
    tailed.tail = false;
    tailed.shape.set_text(output(100));
    quick.state().annotations.set(vec![tailed]).unwrap();
    assert!(
        at_end(&mut quick),
        "a run that ends before its note is first drawn leaves the note at its end"
    );
}

#[test]
fn output_reaches_the_view_without_a_rebuild() {
    fonts();
    let (mut f, _server, _events) = board(vec![note(1, "a\nb")]);
    f.state().annotation_query();
    {
        let state = f.state();
        let mut texts = state.annotations.texts.borrow_mut();
        let view = texts.get_mut(1).unwrap();
        view.point(5.5, 10.0, false);
        assert_eq!(view.typed().1, 0);
    }
    f.state().annotations.set(vec![note(1, "a\nb\nc")]).unwrap();
    f.state().annotation_query();
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    assert_eq!(
        texts.get_mut(1).unwrap().typed(),
        ("a\nb\nc".to_string(), 0),
        "a rebuilt view would put the cursor at the end"
    );
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_running_block_shows_stop() {
    fonts();
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    present(&mut f, &["sh"]);
    let mut item = note(1, "```sh run\nsleep 10\n```");
    item.style.font_size = 48.0;
    f.state().annotations.set(vec![item.clone()]).unwrap();
    let (_, image) = composed(&mut f, &output, true);
    let idle = image.unwrap();
    let (cx, cy) = button_on(&mut f, 0).unwrap();
    let pixel = |image: &[u8], dx: f64, dy: f64| {
        let at = (((cy + dy) as usize) * 1920 + (cx + dx) as usize) * 4;
        [image[at], image[at + 1], image[at + 2]]
    };
    let shown = |f: &mut Fixture, item: &Item, state: RunState| {
        let mut item = item.clone();
        item.runs = vec![RunMark { block: 0, state }];
        f.state().annotations.set(vec![item]).unwrap();
        composed(f, &output, true).1.unwrap()
    };
    let running = shown(&mut f, &item, RunState::Running);
    let corner = |image: &[u8]| pixel(image, 6.0, -6.5);
    let bright = |rgb: [u8; 3]| rgb.iter().map(|c| u32::from(*c)).sum::<u32>();
    assert!(
        bright(corner(&running)) > bright(corner(&idle)) + 90,
        "the stop square fills the corner the play triangle leaves empty: {:?} {:?}",
        corner(&running),
        corner(&idle)
    );
    let differs = |a: &[u8], b: &[u8]| {
        (0..1080usize)
            .flat_map(|y| (0..1920usize).map(move |x| (x, y)))
            .find(|(x, y)| {
                let at = (y * 1920 + x) * 4;
                a[at..at + 3] != b[at..at + 3]
            })
    };
    let outside = (0..1080usize)
        .flat_map(|y| (0..1920usize).map(move |x| (x, y)))
        .find(|(x, y)| {
            let at = (y * 1920 + x) * 4;
            let near = (*x as f64 - cx).hypot(*y as f64 - cy) < 32.0;
            !near && idle[at..at + 3] != running[at..at + 3]
        });
    assert_eq!(outside, None, "only the button redraws");
    let failed = pixel(&shown(&mut f, &item, RunState::Failed), 0.0, 0.0);
    let passed = pixel(&shown(&mut f, &item, RunState::Passed), 0.0, 0.0);
    assert!(
        failed[0] > failed[1] && passed[1] > passed[0],
        "{failed:?} {passed:?}"
    );
    f.state().annotations.set(vec![item]).unwrap();
    let (_, image) = composed(&mut f, &output, true);
    assert_eq!(differs(&idle, &image.unwrap()), None);
    end_gl_scene(f, &output);
}

const BTN_RIGHT: u32 = 0x111;

fn swatch(id: u32, rgb: [u8; 3], current: bool) -> MenuChoice {
    MenuChoice {
        id,
        label: String::new(),
        swatch: Some(Color([rgb[0], rgb[1], rgb[2], 255])),
        current,
    }
}

fn chip(id: u32, label: &str, current: bool) -> MenuChoice {
    MenuChoice {
        id,
        label: label.into(),
        swatch: None,
        current,
    }
}

fn menu_rows() -> Vec<MenuRow> {
    vec![
        MenuRow::Choices {
            label: "Color".into(),
            choices: vec![
                swatch(0, [255, 69, 58], false),
                swatch(1, [10, 132, 255], true),
            ],
        },
        MenuRow::Choices {
            label: "Route".into(),
            choices: vec![
                chip(2, "straight", true),
                chip(3, "elbow", false),
                chip(4, "curve", false),
            ],
        },
        MenuRow::Action {
            id: 5,
            label: "Delete".into(),
            key: String::new(),
        },
    ]
}

fn open_menu(f: &mut Fixture, around: Rect, rows: Vec<MenuRow>) -> Result<Response, String> {
    let menu = Menu {
        token: 9,
        around,
        rows,
    };
    reply(f, Request::Menu { menu: Some(menu) })
}

fn menu_board() -> (Fixture, UnixStream, BufReader<UnixStream>) {
    fonts();
    let mut sticky = note(2, "hi");
    sticky.shape.translate(500.0, 500.0);
    let (mut f, server, events) = board(vec![rect(1, Layer::Below, 100.0, 100.0), sticky]);
    f.state().annotations.select(vec![1]).unwrap();
    (f, server, events)
}

fn opened(f: &mut Fixture) {
    let around = Rect::new(100.0, 100.0, 200.0, 100.0);
    assert_eq!(open_menu(f, around, menu_rows()), Ok(Response::Done));
    assert!(f.state().annotations.menu.is_some());
}

fn on_screen(f: &mut Fixture, at: [f64; 2]) -> Point<f64, Logical> {
    let state = f.state();
    let (camera, zoom) = (state.camera(), state.zoom());
    Point::from((at[0] / zoom + camera.x, at[1] / zoom + camera.y))
}

fn cell_center(f: &mut Fixture, index: usize) -> Point<f64, Logical> {
    let rect = f.state().annotations.menu.as_ref().unwrap().cells[index].rect;
    on_screen(f, [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0])
}

fn panel(f: &mut Fixture) -> Rect {
    f.state().annotations.menu.as_ref().unwrap().panel
}

fn press_at(f: &mut Fixture, button: u32, at: Point<f64, Logical>) -> bool {
    motion(f, at);
    let taken =
        f.state()
            .annotation_button(button, ButtonState::Pressed, InputTime::from_millis(0));
    f.state()
        .annotation_button(button, ButtonState::Released, InputTime::from_millis(0));
    taken
}

#[test]
fn a_right_click_on_an_item_asks_for_its_menu_and_the_window_never_sees_it() {
    let (mut f, _server, mut events) = menu_board();
    assert!(press_at(&mut f, BTN_RIGHT, Point::from((150.0, 150.0))));
    assert_eq!(
        received(&mut events),
        [Event::Context {
            id: 1,
            at: [150.0, 150.0]
        }]
    );
    assert!(f.state().swallowed_buttons.contains(&BTN_RIGHT));
}

#[test]
fn a_right_click_on_open_canvas_or_with_a_modifier_passes_through() {
    let (mut f, _server, mut events) = menu_board();
    assert!(!press_at(&mut f, BTN_RIGHT, Point::from((900.0, 150.0))));
    key_press(&mut f, KEY_LEFTALT);
    assert!(!press_at(&mut f, BTN_RIGHT, Point::from((150.0, 150.0))));
    key_release(&mut f, KEY_LEFTALT);
    assert!(received(&mut events).is_empty());
}

#[test]
fn a_right_click_while_typing_or_locked_opens_nothing() {
    let (mut f, _server, mut events) = menu_board();
    assert_eq!(
        reply(
            &mut f,
            Request::Edit {
                id: Some(2),
                at: None,
            }
        ),
        Ok(Response::Done)
    );
    let on_note = Point::from((605.0, 605.0));
    assert!(!press_at(&mut f, BTN_RIGHT, on_note));
    assert!(
        f.state().annotations.editing.is_none(),
        "the click ends typing"
    );
    let seen = received(&mut events);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Context { .. })),
        "{seen:?}"
    );
    f.state().annotations.locked = true;
    assert!(!press_at(&mut f, BTN_RIGHT, on_note));
    f.state().annotations.locked = false;
    assert!(press_at(&mut f, BTN_RIGHT, on_note));
    assert!(matches!(
        received(&mut events)[..],
        [Event::Context { id: 2, .. }]
    ));
}

#[test]
fn a_menu_needs_a_subscriber_and_refuses_bad_rows() {
    fonts();
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state()
        .annotations
        .set(vec![rect(1, Layer::Below, 100.0, 100.0)])
        .unwrap();
    let around = Rect::new(0.0, 0.0, 10.0, 10.0);
    let refused = open_menu(&mut f, around, menu_rows()).unwrap_err();
    assert!(refused.contains("subscribed"), "{refused}");
    let (_server, _events) = subscribed(&mut f);
    let twice = vec![
        MenuRow::Action {
            id: 1,
            label: "Duplicate".into(),
            key: String::new(),
        },
        MenuRow::Action {
            id: 1,
            label: "Delete".into(),
            key: String::new(),
        },
    ];
    let unnamed = vec![MenuRow::Choices {
        label: "Route".into(),
        choices: vec![chip(1, "", false)],
    }];
    let crowded = vec![MenuRow::Choices {
        label: "Number".into(),
        choices: (0..13).map(|id| chip(id, "n", false)).collect(),
    }];
    let long = vec![MenuRow::Action {
        id: 0,
        label: "x".repeat(65),
        key: String::new(),
    }];
    for rows in [Vec::new(), twice, unnamed, crowded, long] {
        assert!(open_menu(&mut f, around, rows).is_err());
    }
    let far = Rect::new(f64::NAN, 0.0, 0.0, 0.0);
    assert!(open_menu(&mut f, far, menu_rows()).is_err());
    assert!(f.state().annotations.menu.is_none());
    assert!(!f.state().seat.get_pointer().unwrap().is_grabbed());
    assert_eq!(open_menu(&mut f, around, menu_rows()), Ok(Response::Done));
    assert!(f.state().seat.get_pointer().unwrap().is_grabbed());
}

#[test]
fn clicking_an_entry_reports_its_id_and_closes() {
    let (mut f, _server, mut events) = menu_board();
    opened(&mut f);
    let inside = panel(&mut f);
    let edge = on_screen(&mut f, [inside.x + 1.0, inside.y + 1.0]);
    assert!(press_at(&mut f, BTN_LEFT, edge));
    assert!(
        f.state().annotations.menu.is_some(),
        "the panel's edge is no entry"
    );
    let elbow = cell_center(&mut f, 3);
    assert!(press_at(&mut f, BTN_LEFT, elbow));
    assert_eq!(received(&mut events), [Event::Chosen { token: 9, id: 3 }]);
    assert!(f.state().annotations.menu.is_none());
    assert!(!f.state().annotations.grab_active);
    assert!(!f.state().seat.get_pointer().unwrap().is_grabbed());
}

#[test]
fn hovering_an_entry_marks_it_for_enter() {
    let (mut f, _server, mut events) = menu_board();
    opened(&mut f);
    let delete = cell_center(&mut f, 5);
    motion(&mut f, delete);
    assert_eq!(f.state().annotations.menu.as_ref().unwrap().cursor, 5);
    assert!(press(&mut f, ModifiersState::default(), Keysym::Return));
    assert_eq!(received(&mut events), [Event::Chosen { token: 9, id: 5 }]);
}

#[test]
fn arrows_and_enter_choose_and_bound_keys_still_reach_driftwm() {
    let (mut f, _server, mut events) = menu_board();
    opened(&mut f);
    let plain = ModifiersState::default();
    assert_eq!(
        f.state().annotations.menu.as_ref().unwrap().cursor,
        1,
        "the cursor starts on the first current choice"
    );
    let (combo, _) = f
        .state()
        .config
        .iter_key_bindings()
        .find(|(combo, _)| !combo.modifiers.mod3)
        .map(|(combo, action)| (combo.clone(), action.clone()))
        .expect("the default config binds keys");
    let held = ModifiersState {
        ctrl: combo.modifiers.ctrl,
        alt: combo.modifiers.alt,
        shift: combo.modifiers.shift,
        logo: combo.modifiers.logo,
        ..plain
    };
    assert!(
        !press(&mut f, held, combo.sym),
        "a bound key reaches driftwm"
    );
    assert!(press(&mut f, plain, Keysym::a), "other keys are swallowed");
    for sym in [Keysym::Down, Keysym::Right, Keysym::Right, Keysym::Right] {
        assert!(press(&mut f, plain, sym));
    }
    assert!(press(&mut f, plain, Keysym::Return));
    assert_eq!(received(&mut events), [Event::Chosen { token: 9, id: 4 }]);
    opened(&mut f);
    assert!(press(&mut f, plain, Keysym::Up));
    assert!(press(&mut f, plain, Keysym::Return));
    assert_eq!(
        received(&mut events),
        [Event::Chosen { token: 9, id: 5 }],
        "up from the first row wraps to the last"
    );
}

#[test]
fn escape_or_a_click_outside_closes_without_choosing() {
    let (mut f, _server, mut events) = menu_board();
    opened(&mut f);
    assert!(press(&mut f, ModifiersState::default(), Keysym::Escape));
    assert!(f.state().annotations.menu.is_none());
    opened(&mut f);
    let outside = on_screen(&mut f, [1500.0, 900.0]);
    assert!(press_at(&mut f, BTN_LEFT, outside));
    assert!(f.state().annotations.menu.is_none());
    assert!(!f.state().seat.get_pointer().unwrap().is_grabbed());
    assert!(received(&mut events).is_empty());
}

#[test]
fn a_new_selection_a_lock_a_pick_or_typing_closes_the_menu() {
    let (mut f, _server, _events) = menu_board();
    let closed = |f: &mut Fixture| f.state().annotations.menu.is_none();
    opened(&mut f);
    assert_eq!(
        reply(&mut f, Request::Select { ids: vec![1] }),
        Ok(Response::Done)
    );
    assert!(!closed(&mut f), "the same selection keeps it");
    assert_eq!(
        reply(&mut f, Request::Select { ids: vec![2] }),
        Ok(Response::Done)
    );
    assert!(closed(&mut f));
    opened(&mut f);
    let lock = Request::Flags {
        locked: true,
        hidden: false,
    };
    assert_eq!(reply(&mut f, lock), Ok(Response::Done));
    assert!(closed(&mut f));
    let unlock = Request::Flags {
        locked: false,
        hidden: false,
    };
    assert_eq!(reply(&mut f, unlock), Ok(Response::Done));
    opened(&mut f);
    let pick = Request::Pick {
        pick: Pick {
            token: 3,
            mode: PickMode::Target {
                items: false,
                windows: true,
            },
            hint: String::new(),
            tool: String::new(),
        },
    };
    assert_eq!(reply(&mut f, pick), Ok(Response::Done));
    assert!(closed(&mut f));
    assert!(f.state().annotations.pick.is_some());
    opened(&mut f);
    assert!(f.state().annotations.pick.is_none(), "a menu ends a pick");
    assert_eq!(
        reply(
            &mut f,
            Request::Edit {
                id: Some(2),
                at: None,
            }
        ),
        Ok(Response::Done)
    );
    assert!(closed(&mut f));
    opened(&mut f);
    assert!(
        f.state().annotations.editing.is_none(),
        "a menu ends typing"
    );
}

#[test]
fn the_menu_keeps_its_size_at_any_zoom_and_stays_inside_the_output() {
    let (mut f, _server, _events) = menu_board();
    opened(&mut f);
    let near = panel(&mut f);
    f.state().close_annotation_menu();
    f.state().set_zoom(4.0);
    opened(&mut f);
    let far = panel(&mut f);
    assert_eq!((near.w, near.h), (far.w, far.h));
    f.state().close_annotation_menu();
    let corner = on_screen(&mut f, [1915.0, 1075.0]);
    let around = Rect::new(corner.x, corner.y, 0.0, 0.0);
    assert_eq!(open_menu(&mut f, around, menu_rows()), Ok(Response::Done));
    let flipped = panel(&mut f);
    assert!(
        Rect::new(0.0, 0.0, 1920.0, 1080.0).contains_rect(&flipped),
        "{flipped:?}"
    );
    assert!(flipped.right() <= 1915.0 && flipped.bottom() <= 1075.0);
}

#[test]
fn the_menu_grows_with_the_ui_scale() {
    let (mut f, _server, _events) = menu_board();
    opened(&mut f);
    let small = panel(&mut f);
    f.state().close_annotation_menu();
    let ui = Request::Ui {
        scale: 2.0,
        code_theme: CodeTheme::default(),
        runners: Vec::new(),
        keys: Vec::new(),
    };
    assert_eq!(reply(&mut f, ui), Ok(Response::Done));
    opened(&mut f);
    let large = panel(&mut f);
    assert!(
        large.w > 1.8 * small.w && large.h > 1.8 * small.h,
        "{small:?} {large:?}"
    );
}

#[test]
fn the_daemon_leaving_closes_the_menu() {
    let (mut f, server, _events) = menu_board();
    opened(&mut f);
    f.state().annotation_client_gone(server.as_raw_fd());
    assert!(f.state().annotations.menu.is_none());
    assert!(!f.state().seat.get_pointer().unwrap().is_grabbed());
}

fn sized(id: u64, text: &str, wrap: Option<f64>, max_height: Option<f64>) -> Item {
    let mut item = note(id, text);
    if let Shape::Note {
        wrap: w,
        max_height: h,
        ..
    } = &mut item.shape
    {
        (*w, *h) = (wrap, max_height);
    }
    item
}

const PARAGRAPH: &str = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima";

fn bounds_of(f: &mut Fixture, index: usize) -> Rect {
    f.state().annotation_query()[index].bounds.unwrap()
}

fn handle_at(f: &mut Fixture, handle: Handle) -> (f64, f64) {
    let drawn = bounds_of(f, 0);
    let [x, y] = driftly_core::edit::note_handles(&drawn)
        .into_iter()
        .find(|(candidate, _)| *candidate == handle)
        .unwrap()
        .1;
    (x, y)
}

fn last_change(events: &mut BufReader<UnixStream>) -> Vec<Change> {
    received(events)
        .into_iter()
        .filter_map(|event| match event {
            Event::Changed { changes, .. } => Some(changes),
            _ => None,
        })
        .next_back()
        .expect("a change was sent")
}

#[test]
fn a_note_with_a_wrap_width_is_exactly_that_wide_and_grows_down() {
    fonts();
    let (mut f, _server, _events) = board(vec![
        note(1, PARAGRAPH),
        sized(2, PARAGRAPH, Some(200.0), None),
    ]);
    let (line, wrapped) = (bounds_of(&mut f, 0), bounds_of(&mut f, 1));
    assert_eq!((wrapped.x, wrapped.w), (100.0, 200.0));
    assert!(line.w > 300.0, "{line:?}");
    assert_eq!(wrapped.h, 3.0 * (line.h - 10.0) + 10.0, "three rows");
    assert_eq!(under(&mut f, 290.0, wrapped.bottom() - 4.0), Some(2));
}

#[test]
fn clicking_where_a_hanging_row_starts_types_before_its_first_word() {
    fonts();
    let (mut f, _server, _events) = board(vec![note(1, "- alpha"), note(2, "alpha")]);
    let hang = bounds_of(&mut f, 0).w - bounds_of(&mut f, 1).w;
    let row = bounds_of(&mut f, 1).h - 10.0;
    assert!(hang > 4.0, "{hang}");
    let item = sized(1, &format!("- {PARAGRAPH}\nend"), Some(220.0), None);
    let (mut f, _server, _events) = editing_item(item);
    assert!(click(
        &mut f,
        (100.0 + 5.0 + hang + 2.0, 100.0 + 5.0 + 1.5 * row)
    ));
    assert!(press(&mut f, ModifiersState::default(), Keysym::q));
    press(&mut f, ModifiersState::default(), Keysym::Escape);
    let typed = text_of(&mut f);
    let first = typed.lines().next().unwrap();
    assert!(
        first.split(' ').any(|word| word.len() > 1
            && word.starts_with('q')
            && PARAGRAPH.split(' ').any(|known| known == &word[1..])),
        "{typed}"
    );
}

#[test]
fn dragging_across_wrapped_rows_selects_every_row_between() {
    let item = sized(1, &format!("- {PARAGRAPH}\nend"), Some(220.0), None);
    let (mut f, _server, _events) = editing_item(item);
    let first_line = bounds_of(&mut f, 0);
    let last_row = first_line.bottom() - 5.0 - 35.0;
    drag(
        &mut f,
        &[],
        (100.0 + 1.0, 100.0 + 8.0),
        Some((first_line.right() - 3.0, last_row)),
    );
    assert!(press(&mut f, ModifiersState::default(), Keysym::Z));
    press(&mut f, ModifiersState::default(), Keysym::Escape);
    assert_eq!(text_of(&mut f), "Z\nend");
}

#[test]
fn a_task_box_on_a_wrapped_item_still_toggles_on_click() {
    fonts();
    let text = format!("- [ ] {PARAGRAPH}");
    let (mut f, _server, mut events) = board(vec![sized(1, &text, Some(200.0), None)]);
    let open = box_on(&mut f, 0).expect("the box is drawn on the first row");
    assert!(click(&mut f, open));
    assert_eq!(
        received(&mut events),
        [Event::ToggleWanted {
            id: 1,
            line: 0,
            index: 2,
        }]
    );
}

#[test]
fn a_long_code_line_wraps_inside_its_panel_and_the_note_keeps_its_width() {
    fonts();
    let code = format!("```sh\n  {PARAGRAPH}\n```");
    let (mut f, _server, _events) = board(vec![
        sized(1, &code, Some(200.0), None),
        sized(2, "```sh\n  x\n```", Some(200.0), None),
    ]);
    let (long, short) = (bounds_of(&mut f, 0), bounds_of(&mut f, 1));
    assert_eq!(long.right(), 300.0, "{long:?}");
    assert!(long.h > short.h + 40.0, "{long:?} against {short:?}");
}

#[test]
fn a_capped_note_is_cut_at_its_cap_even_while_typed_in() {
    fonts();
    let text = format!("{PARAGRAPH}\n{PARAGRAPH}\n{PARAGRAPH}");
    let mut arrow = arrow(2, Anchor::Item(1), Anchor::Point([150.0, 600.0]));
    arrow.layer = Layer::Above;
    let (mut f, server, _events) = board(vec![sized(1, &text, Some(200.0), Some(60.0)), arrow]);
    let cut = bounds_of(&mut f, 0);
    assert_eq!((cut.y, cut.h), (100.0, 60.0));
    assert_eq!(under(&mut f, 150.0, 150.0), Some(1));
    assert_eq!(
        under(&mut f, 120.0, 180.0),
        None,
        "nothing is drawn below the cap"
    );
    let leaves = |f: &mut Fixture| f.state().annotation_query()[1].ends.unwrap()[0][1];
    let from_cut = leaves(&mut f);
    assert!(
        from_cut < 170.0,
        "the arrow leaves from the cut edge: {from_cut}"
    );
    serve(
        &server,
        Request::Edit {
            id: Some(1),
            at: None,
        },
        f.state(),
    )
    .unwrap();
    assert!(f.state().annotations.is_editing(1));
    assert_eq!(bounds_of(&mut f, 0), cut);
    assert_eq!(leaves(&mut f), from_cut);
    assert_eq!(under(&mut f, 120.0, 180.0), None);
}

fn numbered(count: usize) -> String {
    (0..count)
        .map(|row| format!("row{row}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn ctrl() -> ModifiersState {
    ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    }
}

fn line_with(text: &str, mark: char) -> Option<usize> {
    text.lines().position(|line| line.contains(mark))
}

fn type_at(f: &mut Fixture, at: (f64, f64), key: Keysym) {
    assert!(click(f, at));
    assert!(press(f, ModifiersState::default(), key));
}

fn finish(f: &mut Fixture) -> String {
    press(f, ModifiersState::default(), Keysym::Escape);
    text_of(f)
}

#[test]
fn the_cursor_stays_in_view_while_typing_below_the_cap() {
    let item = sized(1, &numbered(40), Some(200.0), Some(120.0));
    let (mut f, _server, _events) = editing_item(item);
    press(&mut f, ctrl(), Keysym::End);
    assert!(press(&mut f, ModifiersState::default(), Keysym::Z));
    let frame = bounds_of(&mut f, 0);
    assert_eq!(frame.h, 120.0);
    type_at(&mut f, (frame.x + 8.0, frame.bottom() - 30.0), Keysym::Y);
    let typed = finish(&mut f);
    assert_eq!(line_with(&typed, 'Z'), Some(39), "{typed}");
    let shown = line_with(&typed, 'Y').unwrap();
    assert!((36..=39).contains(&shown), "{typed}");
}

#[test]
fn page_down_moves_the_cursor_a_window_down_and_the_note_follows() {
    let item = sized(1, &numbered(40), Some(200.0), Some(120.0));
    let (mut f, _server, _events) = editing_item(item);
    press(&mut f, ctrl(), Keysym::Home);
    press(&mut f, ModifiersState::default(), Keysym::Page_Down);
    press(&mut f, ModifiersState::default(), Keysym::Page_Down);
    assert!(press(&mut f, ModifiersState::default(), Keysym::Z));
    let frame = bounds_of(&mut f, 0);
    type_at(&mut f, (frame.x + 8.0, frame.y + 12.0), Keysym::Y);
    let typed = finish(&mut f);
    let paged = line_with(&typed, 'Z').unwrap();
    assert!(paged >= 8, "{typed}");
    assert!(line_with(&typed, 'Y').unwrap() >= 4, "{typed}");
}

#[test]
fn the_wheel_scrolls_the_note_being_typed_in_and_pans_the_canvas_elsewhere() {
    use super::input_backend::{FakeDevice, pointer_to, trackpad_scroll, wheel_notch_down};

    let item = sized(1, &numbered(40), Some(200.0), Some(120.0));
    let (mut f, _server, _events) = editing_item(item);
    f.state().set_camera(Point::from((0.0, 0.0)));
    let (mouse, pad) = (FakeDevice::mouse(), FakeDevice::touchpad());
    let (camera, zoom) = (f.state().camera(), f.state().zoom());
    pointer_to(&mut f, &mouse, Point::from((150.0, 150.0)));
    wheel_notch_down(&mut f, &mouse);
    trackpad_scroll(&mut f, &pad);
    assert_eq!((f.state().camera(), f.state().zoom()), (camera, zoom));
    let frame = bounds_of(&mut f, 0);
    type_at(&mut f, (frame.x + 8.0, frame.y + 12.0), Keysym::Y);
    pointer_to(&mut f, &pad, Point::from((900.0, 700.0)));
    trackpad_scroll(&mut f, &pad);
    assert_ne!(f.state().camera(), camera, "off the note the canvas pans");
    let typed = finish(&mut f);
    assert!(line_with(&typed, 'Y').unwrap() >= 3, "{typed}");
}

#[test]
fn a_pan_that_slides_onto_the_note_being_typed_in_keeps_panning() {
    use super::input_backend::{FakeDevice, pointer_to, trackpad_scroll};

    let item = sized(1, &numbered(40), Some(200.0), Some(120.0));
    let (mut f, _server, _events) = editing_item(item);
    f.state().set_camera(Point::from((0.0, 0.0)));
    let pad = FakeDevice::touchpad();
    pointer_to(&mut f, &pad, Point::from((900.0, 700.0)));
    trackpad_scroll(&mut f, &pad);
    let frame = bounds_of(&mut f, 0);
    pointer_to(&mut f, &pad, Point::from((frame.x + 50.0, frame.y + 50.0)));
    let camera = f.state().camera();
    trackpad_scroll(&mut f, &pad);
    assert_ne!(f.state().camera(), camera, "the pan goes on over the note");
    type_at(&mut f, (frame.x + 8.0, frame.y + 12.0), Keysym::Y);
    assert_eq!(line_with(&finish(&mut f), 'Y'), Some(0));
}

#[test]
fn front_matter_folding_above_the_window_leaves_the_rows_in_view_where_they_are() {
    use super::input_backend::{FakeDevice, pointer_to, wheel_notch_down};

    let text = format!("---\nname: a\nkind: b\nmore: c\n---\n{}", numbered(40));
    let (mut f, _server, _events) = editing_item(sized(1, &text, Some(200.0), Some(200.0)));
    f.state().set_camera(Point::from((0.0, 0.0)));
    let mouse = FakeDevice::mouse();
    let frame = bounds_of(&mut f, 0);
    let at = (frame.x + 8.0, frame.y + 90.0);
    pointer_to(&mut f, &mouse, Point::from(at));
    wheel_notch_down(&mut f, &mouse);
    wheel_notch_down(&mut f, &mouse);
    type_at(&mut f, at, Keysym::Y);
    type_at(&mut f, at, Keysym::Z);
    let typed = finish(&mut f);
    let clicked = line_with(&typed, 'Y').unwrap();
    assert!(clicked > 6, "{typed}");
    assert_eq!(line_with(&typed, 'Z'), Some(clicked), "{typed}");
}

const SCROLLED: &str = "- [ ] first";

fn scrolled_board() -> (Fixture, UnixStream, BufReader<UnixStream>) {
    let text = format!("{SCROLLED}\n{}\n- [ ] task\n```sh\necho hi", numbered(30));
    let (mut f, server, events) = editing_item(sized(1, &text, Some(200.0), Some(120.0)));
    press(&mut f, ctrl(), Keysym::End);
    (f, server, events)
}

#[test]
fn a_code_row_and_a_box_take_their_clicks_where_they_are_drawn_when_scrolled() {
    let (mut f, _server, mut events) = scrolled_board();
    let frame = bounds_of(&mut f, 0);
    type_at(&mut f, (frame.x + 40.0, frame.bottom() - 6.0), Keysym::Z);
    let typed = finish(&mut f);
    assert_eq!(typed.lines().count(), 34, "{typed}");
    assert!(typed.lines().last().unwrap().contains('Z'), "{typed}");
    events.get_ref().set_nonblocking(true).unwrap();
    received(&mut events);
    let task = box_on(&mut f, 31).expect("the scrolled box is drawn");
    assert!(click(&mut f, task));
    assert_eq!(
        received(&mut events),
        [Event::ToggleWanted {
            id: 1,
            line: 31,
            index: 2,
        }]
    );
}

#[test]
fn rows_scrolled_out_of_the_window_take_no_clicks() {
    let (mut f, _server, _events) = scrolled_board();
    finish(&mut f);
    assert_eq!(box_on(&mut f, 0), None);
    assert!(box_on(&mut f, 31).is_some());
}

fn retexted(f: &mut Fixture, text: &str) {
    let base = f.state().annotations.revision;
    let mut item = f.state().annotations.items[0].clone();
    item.shape.set_text(text.into());
    f.state()
        .annotations
        .patch(
            base,
            Patch {
                put: vec![item],
                remove: Vec::new(),
                order: None,
            },
        )
        .unwrap();
}

#[test]
fn a_note_keeps_its_scroll_after_typing_and_clamps_it_when_the_text_shrinks() {
    let (mut f, _server, _events) = scrolled_board();
    finish(&mut f);
    assert!(box_on(&mut f, 31).is_some(), "the scroll outlives typing");
    retexted(&mut f, &format!("{SCROLLED}\nshort"));
    assert!(
        box_on(&mut f, 0).is_some(),
        "the scroll is clamped to the text"
    );
    assert!(bounds_of(&mut f, 0).h < 120.0);
}

#[test]
fn a_note_scrolled_to_its_bottom_stays_there_when_text_is_appended() {
    let (mut f, _server, _events) = scrolled_board();
    let text = finish(&mut f);
    retexted(
        &mut f,
        &format!("{text}\n```\n{}\n- [ ] appended", numbered(8)),
    );
    assert!(box_on(&mut f, 43).is_some(), "the appended end is in view");
    assert!(box_on(&mut f, 31).is_none());
}

#[test]
fn an_auto_note_taller_than_the_largest_cap_scrolls_instead_of_being_cut() {
    let (mut f, _server, _events) = editing(&numbered(400));
    let frame = bounds_of(&mut f, 0);
    assert_eq!(frame.h, driftly_core::model::MAX_NOTE);
    press(&mut f, ctrl(), Keysym::End);
    assert!(press(&mut f, ModifiersState::default(), Keysym::Z));
    type_at(&mut f, (frame.x + 8.0, frame.bottom() - 6.0), Keysym::Y);
    let typed = finish(&mut f);
    assert_eq!(line_with(&typed, 'Z'), Some(399), "{typed}");
    assert_eq!(line_with(&typed, 'Y'), Some(399), "{typed}");
}

#[test]
fn dragging_note_handles_sets_wrap_and_cap_in_one_change_each() {
    fonts();
    let text = format!("{PARAGRAPH}\n{PARAGRAPH}");
    let (mut f, _server, mut events) = board(vec![note(1, &text)]);
    f.state().annotations.select(vec![1]).unwrap();
    let right = handle_at(&mut f, Handle::Right);
    drag(&mut f, &[], right, Some((300.0, right.1)));
    let changes = last_change(&mut events);
    assert_eq!(
        changes,
        vec![Change {
            id: 1,
            shape: sized(1, &text, Some(200.0), None).shape,
        }]
    );
    let corner = handle_at(&mut f, Handle::BottomRight);
    assert_eq!(corner.0, 300.0);
    drag(&mut f, &[], corner, Some((350.0, 180.0)));
    assert_eq!(
        last_change(&mut events),
        vec![Change {
            id: 1,
            shape: sized(1, &text, Some(250.0), Some(80.0)).shape,
        }]
    );
    assert_eq!(bounds_of(&mut f, 0), Rect::new(100.0, 100.0, 250.0, 80.0));
    let bottom = handle_at(&mut f, Handle::Bottom);
    drag(&mut f, &[], bottom, Some((bottom.0, 120.0)));
    assert_eq!(
        last_change(&mut events),
        vec![Change {
            id: 1,
            shape: sized(1, &text, Some(250.0), Some(48.0)).shape,
        }]
    );
}

#[test]
fn double_clicking_a_note_handle_returns_it_to_auto_and_double_clicking_text_still_edits() {
    fonts();
    let (mut f, _server, mut events) = board(vec![sized(1, PARAGRAPH, Some(200.0), Some(48.0))]);
    f.state().annotations.select(vec![1]).unwrap();
    let right = handle_at(&mut f, Handle::Right);
    assert!(click(&mut f, right));
    assert!(click(&mut f, right));
    assert!(f.state().swallowed_buttons.contains(&BTN_LEFT));
    assert_eq!(
        last_change(&mut events),
        vec![Change {
            id: 1,
            shape: sized(1, PARAGRAPH, None, Some(48.0)).shape,
        }]
    );
    assert!(f.state().annotations.editing.is_none());
    let bottom = handle_at(&mut f, Handle::Bottom);
    assert!(click(&mut f, bottom));
    assert!(click(&mut f, right));
    assert!(
        received(&mut events)
            .iter()
            .all(|event| !matches!(event, Event::Changed { .. })),
        "two clicks on different handles are not a double click"
    );
    assert!(click(&mut f, (130.0, 110.0)));
    assert!(click(&mut f, (130.0, 110.0)));
    assert!(
        received(&mut events).contains(&Event::EditWanted {
            id: 1,
            at: Some([130.0, 110.0])
        }),
        "a double click on the text asks the daemon to start typing"
    );
    assert!(f.state().annotations.editing.is_none());
}

#[test]
fn only_a_single_selected_note_offers_its_handles() {
    fonts();
    let (mut f, _server, _events) = board(vec![note(1, "plan"), note(2, "later")]);
    let right = Point::<f64, Logical>::from(handle_at(&mut f, Handle::Right));
    let grabbed = |f: &mut Fixture| {
        let state = f.state();
        let screen = canvas_to_screen(CanvasPos(right), state.camera(), state.zoom()).0;
        state
            .annotation_handle_under(screen, right)
            .map(|(id, handle, _)| (id, handle))
    };
    assert_eq!(grabbed(&mut f), None);
    f.state().annotations.select(vec![1]).unwrap();
    assert_eq!(grabbed(&mut f), Some((1, Handle::Right)));
    f.state().annotations.select(vec![1, 2]).unwrap();
    assert_eq!(grabbed(&mut f), None);
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_capped_note_fades_toward_its_cap_and_draws_nothing_below() {
    use smithay::utils::{Physical, Scale, Size};

    fonts();
    let _gl = super::gl::lock();
    let Some(renderer) = super::gl::surfaceless_renderer("capped note") else {
        return;
    };
    let mut f = Fixture::new();
    let output = f.add_output(1, (1920, 1080));
    super::gl::install(&mut f, renderer);
    f.state().set_camera(Point::from((0.0, 0.0)));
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
    let ink = |shown: &[u8], empty: &[u8], rows: std::ops::Range<usize>| {
        rows.flat_map(|y| (100..300).map(move |x| (y * 1920 + x) * 4))
            .map(|at| {
                (0..3)
                    .map(|channel| shown[at + channel].abs_diff(empty[at + channel]) as u64)
                    .sum::<u64>()
            })
            .sum::<u64>()
    };
    let text = ["MWMWMWMW MWMWMWMW MWMWMWMW"; 12].join("\n");
    f.state().annotations.set(Vec::new()).unwrap();
    let empty = render(&mut f);
    f.state()
        .annotations
        .set(vec![sized(1, &text, Some(200.0), Some(120.0))])
        .unwrap();
    let capped = render(&mut f);
    let top = ink(&capped, &empty, 105..131) / 26;
    let bottom = ink(&capped, &empty, 208..220) / 12;
    assert!(top > 0, "the note is drawn");
    assert!(
        bottom * 3 < top,
        "the last rows fade out: {bottom} against {top} per row"
    );
    assert_eq!(ink(&capped, &empty, 222..400), 0, "nothing below the cap");
    let output_name = output.name();
    f.state().render.remove_output(&output_name);
    super::gl::uninstall(&mut f);
}

fn linked(id: u64, text: &str, broken: bool) -> Item {
    let mut item = note(id, text);
    if let Shape::Note { file, .. } = &mut item.shape {
        *file = Some("/notes/plan.md".into());
    }
    item.broken = broken;
    item
}

#[test]
fn double_clicking_a_note_asks_the_daemon_and_typing_starts_only_when_it_answers() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, PARAGRAPH)]);
    assert!(click(&mut f, (130.0, 110.0)));
    assert!(click(&mut f, (130.0, 110.0)));
    assert_eq!(
        received(&mut events),
        [
            Event::Clicked { id: 1 },
            Event::Clicked { id: 1 },
            Event::EditWanted {
                id: 1,
                at: Some([130.0, 110.0])
            },
        ]
    );
    assert!(f.state().annotations.editing.is_none());
    assert_eq!(
        reply(
            &mut f,
            Request::Edit {
                id: Some(1),
                at: None,
            }
        ),
        Ok(Response::Done)
    );
    assert!(f.state().annotations.is_editing(1));
    assert!(
        received(&mut events)
            .iter()
            .all(|event| !matches!(event, Event::Changed { .. })),
        "the double click moved nothing"
    );
}

#[test]
fn typing_starts_at_the_character_the_double_click_landed_on() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, PARAGRAPH)]);
    assert!(click(&mut f, (130.0, 110.0)));
    assert!(click(&mut f, (130.0, 110.0)));
    let at = received(&mut events)
        .into_iter()
        .find_map(|event| match event {
            Event::EditWanted { at, .. } => at,
            _ => None,
        })
        .expect("the double click sends where it landed");
    assert_eq!(
        reply(
            &mut f,
            Request::Edit {
                id: Some(1),
                at: Some(at)
            }
        ),
        Ok(Response::Done)
    );
    let cursor = f.state().annotation_typing().unwrap().cursor;
    assert!(
        cursor > 0 && cursor < "alpha bravo".len(),
        "the cursor sits in the first words, not at the end: {cursor}"
    );
    assert!(press(&mut f, ModifiersState::default(), Keysym::X));
    let typed = f.state().annotation_typing().unwrap().text;
    assert_eq!(typed.find('X'), Some(cursor));
}

#[test]
fn ctrl_z_undoes_typing_a_word_at_a_time_and_ctrl_shift_z_redoes_it() {
    let (mut f, _server, _events) = editing("ab");
    let plain = ModifiersState::default();
    let ctrl = ModifiersState {
        ctrl: true,
        ..plain
    };
    let ctrl_shift = ModifiersState {
        shift: true,
        ..ctrl
    };
    for sym in [Keysym::space, Keysym::c, Keysym::d, Keysym::BackSpace] {
        assert!(press(&mut f, plain, sym));
    }
    let typed = |f: &mut Fixture| f.state().annotation_typing().unwrap().text;
    assert_eq!(typed(&mut f), "ab c");
    assert!(press(&mut f, ctrl, Keysym::z));
    assert_eq!(typed(&mut f), "ab cd", "the backspace comes back first");
    assert!(press(&mut f, ctrl, Keysym::z));
    assert_eq!(typed(&mut f), "ab ", "the typed word goes in one step");
    assert!(press(&mut f, ctrl, Keysym::z));
    assert_eq!(typed(&mut f), "ab");
    assert!(press(&mut f, ctrl, Keysym::z));
    assert_eq!(
        typed(&mut f),
        "ab",
        "nothing older than the start of typing"
    );
    assert!(press(&mut f, ctrl_shift, Keysym::Z));
    assert_eq!(typed(&mut f), "ab ");
    assert!(press(&mut f, ctrl_shift, Keysym::Z));
    assert_eq!(typed(&mut f), "ab cd");
    assert!(press(&mut f, plain, Keysym::e));
    assert!(press(&mut f, ctrl_shift, Keysym::Z));
    assert_eq!(typed(&mut f), "ab cde", "new typing drops what was undone");
    assert_eq!(
        text_of(&mut f),
        "ab",
        "the item keeps its text until typing ends"
    );
}

#[test]
fn a_patch_to_the_note_being_typed_never_reaches_the_typed_text() {
    let (mut f, _server, mut events) = editing("typed");
    let base = f.state().annotations.revision;
    let mut refreshed = note(1, "from disk");
    refreshed.style = f.state().annotations.items[0].style;
    f.state()
        .annotations
        .patch(
            base,
            Patch {
                put: vec![refreshed],
                remove: Vec::new(),
                order: None,
            },
        )
        .unwrap();
    assert!(f.state().annotations.is_editing(1), "typing goes on");
    press(&mut f, ModifiersState::default(), Keysym::Escape);
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    assert!(line.contains("\"text\":\"typed\""), "{line}");
}

#[test]
fn a_note_file_must_be_an_absolute_path() {
    let mut item = linked(1, "plan", false);
    if let Shape::Note { file, .. } = &mut item.shape {
        *file = Some("notes/plan.md".into());
    }
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let error = reply(&mut f, Request::Set { items: vec![item] }).unwrap_err();
    assert!(error.contains("absolute"), "{error}");
}

#[test]
#[ignore = "needs Mesa surfaceless EGL; run with --include-ignored"]
fn a_linked_note_wears_its_chip_only_when_selected_a_broken_one_always_in_red_and_an_unlinked_one_never()
 {
    fonts();
    let _gl = super::gl::lock();
    let Some((mut f, output)) = gl_scene() else {
        return;
    };
    let chip = |image: &[u8], rgb: [u8; 3]| {
        (40..100)
            .flat_map(|y| (60..700).map(move |x| (y * 1920 + x) * 4))
            .filter(|&at| {
                (0..3).all(|channel| {
                    (i32::from(image[at + channel]) - i32::from(rgb[channel])).abs() < 12
                })
            })
            .count()
    };
    let (gray, red) = ([72, 72, 74], [255, 69, 58]);
    f.state()
        .annotations
        .set(vec![linked(1, PARAGRAPH, false)])
        .unwrap();
    let plain = composed(&mut f, &output, true).1.unwrap();
    assert_eq!(
        chip(&plain, gray),
        0,
        "no chip on an unselected linked note"
    );
    f.state().annotations.select(vec![1]).unwrap();
    let selected = composed(&mut f, &output, true).1.unwrap();
    assert!(
        chip(&selected, gray) > 100,
        "a selected linked note shows its file"
    );
    f.state().annotations.select(Vec::new()).unwrap();
    f.state()
        .annotations
        .set(vec![linked(1, PARAGRAPH, true)])
        .unwrap();
    let broken = composed(&mut f, &output, true).1.unwrap();
    assert!(
        chip(&broken, red) > 100,
        "a broken note always shows a red chip"
    );
    f.state().annotations.set(vec![note(1, PARAGRAPH)]).unwrap();
    f.state().annotations.select(vec![1]).unwrap();
    let unlinked = composed(&mut f, &output, true).1.unwrap();
    assert_eq!(
        chip(&unlinked, gray) + chip(&unlinked, red),
        0,
        "an unlinked note wears no chip, selected or not"
    );
    end_gl_scene(f, &output);
}

#[test]
fn a_note_with_frontmatter_is_as_tall_as_the_same_note_without_it() {
    fonts();
    let body = "# Plan\nfirst\nsecond";
    let mut fronted = note(1, &format!("---\ntitle: Plan\n\ntags: [a, b]\n---\n{body}"));
    if let Shape::Note { at, .. } = &mut fronted.shape {
        *at = [100.0, 600.0];
    }
    let (mut f, _server, _events) = board(vec![fronted, note(2, body)]);
    let [with, without] = [0, 1].map(|index| bounds_of(&mut f, index));
    assert!(
        (with.h - without.h).abs() <= 1.0,
        "{} {}",
        with.h,
        without.h
    );
}

fn glyph_on(f: &mut Fixture, wanted: std::ops::Range<usize>) -> Option<(f64, f64)> {
    let bounds = f.state().annotation_query()[0].bounds.unwrap();
    let state = f.state();
    let mut texts = state.annotations.texts.borrow_mut();
    let view = texts.get_mut(1)?;
    (0..bounds.h as i32)
        .flat_map(|y| (0..bounds.w as i32).map(move |x| (x, y)))
        .find(|(x, y)| {
            view.glyph_at(f64::from(*x), f64::from(*y))
                .is_some_and(|(line, index)| line == 0 && wanted.contains(&index))
        })
        .map(|(x, y)| (bounds.x + f64::from(x), bounds.y + f64::from(y)))
}

#[test]
fn releasing_a_click_on_a_note_link_asks_the_daemon_to_open_it_and_a_drag_does_not() {
    fonts();
    let text = "see [[Other]] now";
    let (mut f, _server, mut events) = board(vec![note(1, text)]);
    let link = glyph_on(&mut f, 6..11).expect("the link label is drawn");
    let plain = glyph_on(&mut f, 0..3).expect("the plain word is drawn");
    assert!(click(&mut f, link));
    let seen = received(&mut events);
    assert!(
        matches!(
            seen[..],
            [
                Event::Clicked { id: 1 },
                Event::LinkWanted {
                    id: 1,
                    line: 0,
                    index: 6..11
                }
            ]
        ),
        "{seen:?}"
    );
    assert!(click(&mut f, plain));
    assert_eq!(
        received(&mut events),
        [Event::Clicked { id: 1 }],
        "a link click never starts a double click"
    );
    assert!(click(&mut f, plain));
    assert_eq!(
        received(&mut events),
        [
            Event::Clicked { id: 1 },
            Event::EditWanted {
                id: 1,
                at: Some([plain.0, plain.1])
            }
        ]
    );
    drag(&mut f, &[], link, Some((link.0 + 200.0, link.1 + 80.0)));
    let seen = received(&mut events);
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::LinkWanted { .. })),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|event| matches!(event, Event::Changed { .. })),
        "{seen:?}"
    );
}

#[test]
fn a_link_to_something_other_than_a_markdown_file_is_an_ordinary_click() {
    fonts();
    let (mut f, _server, mut events) = board(vec![note(1, "see [web](https://example.com)")]);
    let link = glyph_on(&mut f, 5..8).expect("the link label is drawn");
    assert!(click(&mut f, link));
    assert_eq!(received(&mut events), [Event::Clicked { id: 1 }]);
}

const KEY_ESC: u32 = 1;
const KEY_N: u32 = 49;
const KEY_SLASH: u32 = 53;
const KEY_Q: u32 = 16;

fn mode_keys(f: &mut Fixture, keys: &[&str]) {
    let ui = Request::Ui {
        scale: 1.0,
        code_theme: CodeTheme::default(),
        runners: Vec::new(),
        keys: keys.iter().map(|key| key.to_string()).collect(),
    };
    assert_eq!(reply(f, ui), Ok(Response::Done));
}

fn tap(f: &mut Fixture, held: &[u32], key: u32) {
    for modifier in held {
        key_press(f, *modifier);
    }
    key_press(f, key);
    key_release(f, key);
    for modifier in held.iter().rev() {
        key_release(f, *modifier);
    }
}

fn client_keys(f: &mut Fixture, client: super::client::ClientId) -> Vec<u32> {
    f.roundtrip(client);
    f.client(client)
        .drain_keyboard_events()
        .into_iter()
        .filter_map(|event| match event {
            super::client::KeyboardEvent::Key { key, state: 1 } => Some(key),
            _ => None,
        })
        .collect()
}

#[test]
fn in_the_mode_plain_keys_reach_the_daemon_and_never_the_focused_window() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let client = f.add_client();
    map_window(&mut f, client, "term", (400, 300));
    let (_server, mut events) = subscribed(&mut f);
    mode_keys(&mut f, &["n", "Shift+n", "?"]);
    tap(&mut f, &[], KEY_N);
    assert_eq!(
        client_keys(&mut f, client),
        [KEY_N],
        "outside the mode the window types"
    );
    mode_on(&mut f);
    tap(&mut f, &[], KEY_N);
    tap(&mut f, &[KEY_LEFTSHIFT], KEY_N);
    tap(&mut f, &[KEY_LEFTSHIFT], KEY_SLASH);
    tap(&mut f, &[], KEY_Q);
    assert_eq!(
        received(&mut events),
        [
            Event::ModeKey { key: "n".into() },
            Event::ModeKey {
                key: "Shift+n".into()
            },
            Event::ModeKey { key: "?".into() },
        ],
        "an unbound key is swallowed"
    );
    assert_eq!(
        client_keys(&mut f, client),
        [KEY_LEFTSHIFT, KEY_LEFTSHIFT],
        "only the modifiers reach the window"
    );
    tap(&mut f, &[], KEY_ESC);
    assert_eq!(received(&mut events), [Event::ModeEnded]);
    assert!(f.state().annotations.mode.is_none());
    tap(&mut f, &[], KEY_N);
    assert_eq!(client_keys(&mut f, client), [KEY_N]);
}

#[test]
fn escape_in_the_mode_cancels_the_pick_then_clears_the_selection_then_ends_the_mode() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    mode_on(&mut f);
    let pick = Request::Pick {
        pick: Pick {
            token: 2,
            mode: PickMode::Draw {
                tool: driftly_core::tools::Tool::Rect,
                style: Style {
                    color: Color([255, 214, 10, 255]),
                    width: 4.0,
                    font_size: 16.0,
                },
                fill: false,
            },
            hint: "drag".into(),
            tool: "Box".into(),
        },
    };
    assert_eq!(reply(&mut f, pick), Ok(Response::Done));
    f.state().annotations.select(vec![2]).unwrap();
    let plain = ModifiersState::default();
    assert!(press(&mut f, plain, Keysym::Escape));
    assert!(f.state().annotations.pick.is_none());
    assert!(f.state().annotations.mode.is_some());
    assert!(press(&mut f, plain, Keysym::Escape));
    assert!(f.state().annotations.mode.is_some());
    assert!(
        f.state().annotations.selected.is_empty(),
        "the selection clears before the daemon answers"
    );
    assert!(press(&mut f, plain, Keysym::Escape));
    assert!(f.state().annotations.mode.is_none());
    assert!(
        !press(&mut f, plain, Keysym::Escape),
        "outside the mode Escape is the app's"
    );
    assert_eq!(
        received(&mut events),
        [
            Event::PickCancelled { token: 2 },
            Event::Selected {
                ids: vec![],
                mode: SelectMode::Replace
            },
            Event::ModeEnded,
        ]
    );
}

#[test]
fn keys_with_super_pass_and_turning_the_mode_off_drops_the_armed_tool() {
    let (mut f, _server, mut events) = board(Vec::new());
    mode_keys(&mut f, &["n"]);
    mode_on(&mut f);
    let logo = ModifiersState {
        logo: true,
        ..ModifiersState::default()
    };
    assert!(!press(&mut f, logo, Keysym::n));
    let pick = Request::Pick {
        pick: Pick {
            token: 4,
            mode: PickMode::Target {
                items: false,
                windows: true,
            },
            hint: String::new(),
            tool: "Frame".into(),
        },
    };
    assert_eq!(reply(&mut f, pick), Ok(Response::Done));
    let off = Request::Mode {
        on: false,
        pen: String::new(),
    };
    assert_eq!(reply(&mut f, off), Ok(Response::Done));
    assert!(f.state().annotations.pick.is_none());
    assert_eq!(received(&mut events), [Event::PickCancelled { token: 4 }]);
}

#[test]
fn the_mode_needs_a_daemon_and_ends_when_it_leaves() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let on = Request::Mode {
        on: true,
        pen: String::new(),
    };
    assert!(reply(&mut f, on).is_err());
    let (server, _events) = subscribed(&mut f);
    mode_on(&mut f);
    f.state().annotation_client_gone(server.as_raw_fd());
    assert!(f.state().annotations.mode.is_none());
}

#[test]
fn the_mode_ends_with_its_chip_when_any_subscriber_leaves_or_stops_reading() {
    let (mut f, server, _first) = board(Vec::new());
    let (_other, mut others) = subscribed(&mut f);
    mode_keys(&mut f, &["n"]);
    mode_on(&mut f);
    let output = f.state().active_output().unwrap();
    f.state().active_outputs.insert(output);
    f.state().redraws_needed.clear();
    f.state().annotation_client_gone(server.as_raw_fd());
    assert!(f.state().annotations.mode.is_none());
    assert!(
        !f.state().redraws_needed.is_empty(),
        "the chip goes on the next frame"
    );
    assert_eq!(received(&mut others), [Event::ModeEnded]);

    let (mut f, _server, first) = board(Vec::new());
    let (_other, mut others) = subscribed(&mut f);
    mode_keys(&mut f, &["n"]);
    mode_on(&mut f);
    drop(first);
    let output = f.state().active_output().unwrap();
    f.state().active_outputs.insert(output);
    f.state().redraws_needed.clear();
    assert!(press(&mut f, ModifiersState::default(), Keysym::n));
    assert!(f.state().annotations.mode.is_none());
    assert!(!f.state().redraws_needed.is_empty());
    assert_eq!(
        received(&mut others),
        [Event::ModeKey { key: "n".into() }, Event::ModeEnded]
    );
}

#[test]
fn the_mode_chip_shows_on_every_output() {
    let (mut f, _server, _events) = board(Vec::new());
    let second = f.add_output(2, (1920, 1080));
    mode_on(&mut f);
    let first = f
        .state()
        .active_output()
        .filter(|output| *output != second)
        .expect("the first output is active");
    for output in [&first, &second] {
        assert_eq!(
            f.state().annotation_top_chip(output).as_deref(),
            Some("Whiteboard  ·  default pen"),
            "{}",
            output.name()
        );
    }
}

#[test]
fn the_mode_ends_when_a_window_opens() {
    let (mut f, _server, mut events) = board(Vec::new());
    mode_on(&mut f);
    window(&mut f, "fresh", (0, 0));
    assert!(f.state().annotations.mode.is_none());
    assert_eq!(received(&mut events), [Event::ModeEnded]);
}

#[test]
fn a_mode_key_table_with_an_unknown_key_is_refused_whole() {
    let (mut f, _server, _events) = board(Vec::new());
    mode_keys(&mut f, &["n"]);
    let ui = Request::Ui {
        scale: 2.0,
        code_theme: CodeTheme::default(),
        runners: Vec::new(),
        keys: vec!["b".into(), "Ctrl+Nope".into()],
    };
    let error = reply(&mut f, ui).unwrap_err();
    assert!(error.contains("Ctrl+Nope"), "{error}");
    assert_eq!(f.state().annotations.ui_scale, 1.0);
    assert_eq!(f.state().annotations.keys.len(), 1);
    let ui = Request::Ui {
        scale: 1.0,
        code_theme: CodeTheme::default(),
        runners: Vec::new(),
        keys: vec!["Super+x".into()],
    };
    assert!(reply(&mut f, ui).is_err());
}

#[test]
fn shifted_symbols_and_shifted_keys_both_find_their_mode_key() {
    use crate::driftly::annotations::mode::{lookup, parse};
    let specs: Vec<String> = [
        "?",
        "Shift+minus",
        "Ctrl+1",
        "Shift+n",
        "n",
        "b",
        "+",
        "Ctrl++",
        "slash",
        "Ctrl+c",
        "Ctrl+v",
    ]
    .iter()
    .map(|spec| spec.to_string())
    .collect();
    let keys = parse(&specs).unwrap();
    let shift = ModifiersState {
        shift: true,
        ..ModifiersState::default()
    };
    let ctrl = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    let found = |modifiers: &ModifiersState, sym, raw| lookup(&keys, modifiers, sym, raw);
    assert_eq!(
        found(&shift, Keysym::question, Some(Keysym::slash)),
        Some("?")
    );
    assert_eq!(
        found(&shift, Keysym::underscore, Some(Keysym::minus)),
        Some("Shift+minus")
    );
    assert_eq!(found(&ctrl, Keysym::_1, Some(Keysym::_1)), Some("Ctrl+1"));
    assert_eq!(found(&shift, Keysym::N, Some(Keysym::n)), Some("Shift+n"));
    assert_eq!(
        found(&ModifiersState::default(), Keysym::n, Some(Keysym::n)),
        Some("n")
    );
    assert_eq!(found(&shift, Keysym::exclam, Some(Keysym::_1)), None);
    assert_eq!(
        found(&shift, Keysym::B, Some(Keysym::b)),
        None,
        "shift and a letter is not the plain letter"
    );
    assert_eq!(found(&shift, Keysym::plus, Some(Keysym::equal)), Some("+"));
    assert_eq!(
        found(&ctrl, Keysym::plus, Some(Keysym::plus)),
        Some("Ctrl++")
    );
    assert_eq!(
        found(
            &ModifiersState::default(),
            Keysym::slash,
            Some(Keysym::slash)
        ),
        Some("slash"),
        "slash and question mark share a key and each finds its own"
    );
    assert_eq!(found(&ctrl, Keysym::c, Some(Keysym::c)), Some("Ctrl+c"));
    assert_eq!(found(&ctrl, Keysym::v, Some(Keysym::v)), Some("Ctrl+v"));
}

#[test]
fn the_mode_chip_names_the_tool_the_pen_and_the_flags() {
    let (mut f, _server, _events) = board(Vec::new());
    assert_eq!(f.state().annotation_mode_chip(), None);
    let on = Request::Mode {
        on: true,
        pen: "pen yellow m".into(),
    };
    assert_eq!(reply(&mut f, on), Ok(Response::Done));
    assert_eq!(
        f.state().annotation_mode_chip().as_deref(),
        Some("Whiteboard  ·  pen yellow m")
    );
    let pick = Request::Pick {
        pick: Pick {
            token: 1,
            mode: PickMode::Target {
                items: false,
                windows: true,
            },
            hint: "click".into(),
            tool: "Frame".into(),
        },
    };
    assert_eq!(reply(&mut f, pick), Ok(Response::Done));
    f.state().annotations.locked = true;
    f.state().annotations.hidden = true;
    assert_eq!(
        f.state().annotation_mode_chip().as_deref(),
        Some("Whiteboard  ·  Frame  ·  pen yellow m  ·  locked  ·  hidden")
    );
}

#[test]
fn a_click_on_a_window_with_the_frame_tool_picks_that_window() {
    let (mut f, _server, mut events) = board(Vec::new());
    let (_, id) = window(&mut f, "framed", (600, 300));
    received(&mut events);
    let pick = Request::Pick {
        pick: Pick {
            token: 6,
            mode: PickMode::Draw {
                tool: driftly_core::tools::Tool::Frame,
                style: Style {
                    color: Color([142, 142, 147, 255]),
                    width: 2.0,
                    font_size: 16.0,
                },
                fill: false,
            },
            hint: String::new(),
            tool: "Frame".into(),
        },
    };
    assert_eq!(reply(&mut f, pick), Ok(Response::Done));
    let rect = f.state().annotation_window_ref(id).unwrap().rect;
    let center = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    motion(&mut f, Point::from(center));
    f.state()
        .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0));
    f.state()
        .annotation_button(BTN_LEFT, ButtonState::Released, InputTime::from_millis(0));
    let seen = received(&mut events);
    assert!(
        matches!(
            &seen[..],
            [Event::Picked { token: 6, picked: driftly_core::protocol::Picked::Window { window } }] if window.id == id
        ),
        "{seen:?}"
    );
}

#[test]
fn ctrl_return_runs_the_block_the_cursor_is_in_and_elsewhere_ends_typing() {
    let (mut f, _server, mut events) = editing("```sh run\necho a\n```\nafter");
    events.get_ref().set_nonblocking(true).unwrap();
    let plain = ModifiersState::default();
    let ctrl = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    press(&mut f, plain, Keysym::Up);
    press(&mut f, plain, Keysym::Up);
    assert!(press(&mut f, ctrl, Keysym::Return));
    assert!(f.state().annotations.editing.is_some(), "typing goes on");
    assert_eq!(
        received(&mut events),
        [Event::RunWanted { id: 1, block: 0 }]
    );
    press(&mut f, plain, Keysym::Down);
    press(&mut f, plain, Keysym::Down);
    assert!(press(&mut f, ctrl, Keysym::Return));
    assert!(f.state().annotations.editing.is_none());
}

#[test]
fn an_action_row_shows_its_mode_key_on_the_right() {
    let (mut f, _server, _events) = menu_board();
    let rows = vec![
        MenuRow::Action {
            id: 0,
            label: "Duplicate".into(),
            key: "d".into(),
        },
        MenuRow::Action {
            id: 1,
            label: "Link to file...".into(),
            key: String::new(),
        },
    ];
    let around = Rect::new(100.0, 100.0, 200.0, 100.0);
    assert_eq!(open_menu(&mut f, around, rows), Ok(Response::Done));
    let menu = f.state().annotations.menu.as_ref().unwrap();
    let label = menu
        .texts
        .iter()
        .find(|text| text.text == "Duplicate")
        .unwrap();
    let key = menu.texts.iter().find(|text| text.text == "d").unwrap();
    let cell = &menu.cells[0].rect;
    assert!(
        key.at[0] > label.at[0] + 60.0,
        "{:?} {:?}",
        key.at,
        label.at
    );
    assert!(key.at[0] < cell.right() && key.at[1] == label.at[1]);
    assert_eq!(menu.texts.len(), 3);
}

fn framed_item(id: u64, rect: Rect, fill: bool) -> Item {
    let mut item = super::annotations::rect(id, Layer::Below, rect.x, rect.y);
    item.shape = Shape::Frame {
        rect,
        title: "work".into(),
        fill,
        slot: None,
    };
    item
}

const FRAMED: Rect = Rect {
    x: 0.0,
    y: 400.0,
    w: 600.0,
    h: 400.0,
};
const FRAMED_TAB: Rect = Rect {
    x: 0.0,
    y: 370.0,
    w: 120.0,
    h: 26.0,
};

#[test]
fn an_arrow_end_inside_a_frame_is_a_free_point_and_attaches_only_on_its_edge_or_tab() {
    let (mut f, left, _) = side_by_side();
    f.state()
        .annotations
        .set(vec![framed_item(1, FRAMED, false)])
        .unwrap();
    f.state().annotations.label_rects.insert(1, FRAMED_TAB);
    let mut drop = |x: f64, y: f64| {
        f.state()
            .anchor_under(Point::<f64, Logical>::from((x, y)), u64::MAX)
    };
    assert_eq!(drop(300.0, 600.0), Anchor::Point([300.0, 600.0]));
    assert_eq!(drop(1.0, 600.0), Anchor::Item(1), "on its edge");
    assert_eq!(drop(60.0, 383.0), Anchor::Item(1), "on its title tab");
    assert_eq!(drop(200.0, 150.0), Anchor::Window(left));
}

#[test]
fn a_filled_frame_takes_the_pointer_only_on_its_edge_and_tab() {
    let (mut f, _server, mut events) = board(vec![framed_item(1, FRAMED, true)]);
    f.state().annotations.label_rects.insert(1, FRAMED_TAB);
    assert_eq!(
        under(&mut f, 300.0, 600.0),
        None,
        "the inside is not the frame"
    );
    assert_eq!(under(&mut f, 1.0, 600.0), Some(1));
    assert_eq!(under(&mut f, 60.0, 383.0), Some(1));
    motion(&mut f, Point::from((300.0, 600.0)));
    assert!(
        !f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0)),
        "a press inside reaches what is under it"
    );
    assert_eq!(received(&mut events), vec![]);
}

#[test]
fn the_cursor_shows_what_a_press_would_do() {
    fonts();
    let mut items = three_in_a_row();
    items.push(note(4, "hello"));
    let (mut f, _server, _events) = board(items);
    let icon = |f: &mut Fixture, at: (f64, f64)| {
        motion(f, Point::from(at));
        f.state().update_decoration_cursor(Point::from(at));
        f.state().cursor.cursor_status.clone()
    };
    let named = smithay::input::pointer::CursorImageStatus::Named;
    use smithay::input::pointer::CursorIcon;
    assert_eq!(icon(&mut f, (450.0, 250.0)), named(CursorIcon::Grab));
    assert_eq!(
        icon(&mut f, (50.0, 900.0)),
        smithay::input::pointer::CursorImageStatus::default_named()
    );
    assert!(!f.state().cursor.decoration_cursor, "the latch is let go");
    f.state().annotations.select(vec![2]).unwrap();
    assert_eq!(icon(&mut f, (600.0, 300.0)), named(CursorIcon::Crosshair));
    assert_eq!(
        reply(
            &mut f,
            Request::Edit {
                id: Some(4),
                at: None
            }
        ),
        Ok(Response::Done)
    );
    assert_eq!(icon(&mut f, (110.0, 110.0)), named(CursorIcon::Text));
    f.state().annotations.locked = true;
    f.state().finish_annotation_edit();
    assert_eq!(
        icon(&mut f, (450.0, 250.0)),
        smithay::input::pointer::CursorImageStatus::default_named(),
        "locked annotations take no press"
    );
}

#[test]
fn a_new_pick_for_the_armed_tool_keeps_the_stroke_being_drawn() {
    let (mut f, _server, mut events) = board(Vec::new());
    let pick = |token: u64, width: f64| Request::Pick {
        pick: Pick {
            token,
            mode: PickMode::Draw {
                tool: driftly_core::tools::Tool::Rect,
                style: Style {
                    color: Color([255, 214, 10, 255]),
                    width,
                    font_size: 16.0,
                },
                fill: false,
            },
            hint: "drag".into(),
            tool: "Box".into(),
        },
    };
    motion(&mut f, Point::from((100.0, 100.0)));
    assert_eq!(reply(&mut f, pick(2, 4.0)), Ok(Response::Done));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((200.0, 160.0)));
    assert_eq!(reply(&mut f, pick(3, 9.0)), Ok(Response::Done));
    let armed = f.state().annotations.pick.as_ref().unwrap();
    assert_eq!(armed.pick.token, 3);
    assert_eq!(armed.press, Some([100.0, 100.0]), "the drag goes on");
    assert_eq!(received(&mut events), [Event::PickCancelled { token: 2 }]);
    motion(&mut f, Point::from((300.0, 200.0)));
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
    assert!(matches!(
        &received(&mut events)[..],
        [Event::Picked { token: 3, .. }]
    ));
}

#[test]
fn a_box_takes_a_label_typed_after_a_double_click() {
    fonts();
    let (mut f, _server, mut events) = board(three_in_a_row());
    assert!(click(&mut f, (450.0, 250.0)));
    assert!(click(&mut f, (450.0, 250.0)));
    assert!(
        received(&mut events)
            .iter()
            .any(|event| matches!(event, Event::EditWanted { id: 2, .. })),
        "a double click on a box asks to type its label"
    );
    let edit = Request::Edit {
        id: Some(2),
        at: None,
    };
    assert_eq!(reply(&mut f, edit), Ok(Response::Done));
    for sym in [Keysym::d, Keysym::b] {
        assert!(press(&mut f, ModifiersState::default(), sym));
    }
    f.state().finish_annotation_edit();
    assert!(
        received(&mut events).iter().any(|event| matches!(
            event,
            Event::Edited { id: 2, text, .. } if text == "db"
        )),
        "the label goes to the daemon like a title"
    );
}

#[test]
fn paste_text_sends_the_clipboard_and_the_pointer_and_a_copy_tells_the_daemon() {
    let (mut f, _server, mut events) = editing("ab");
    events.get_ref().set_nonblocking(true).unwrap();
    let ctrl = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    assert!(press(&mut f, ctrl, Keysym::a));
    assert!(press(&mut f, ctrl, Keysym::c));
    f.state().finish_annotation_edit();
    assert!(
        received(&mut events).contains(&Event::ClipboardChanged),
        "text copied out of a note is newer clipboard text"
    );
    motion(&mut f, Point::from((300.0, 700.0)));
    assert_eq!(reply(&mut f, Request::PasteText), Ok(Response::Done));
    assert_eq!(
        received(&mut events),
        vec![Event::ClipboardText {
            text: "ab".into(),
            at: [300.0, 700.0],
            window: None,
        }]
    );
}

#[test]
fn paste_text_with_nothing_on_the_clipboard_is_refused() {
    let (mut f, _server, _events) = board(Vec::new());
    assert_eq!(
        reply(&mut f, Request::PasteText),
        Err("the clipboard holds no text".into())
    );
}

#[test]
fn the_double_click_that_starts_typing_does_not_also_drag() {
    let (mut f, _server, mut events) = board(three_in_a_row());
    assert!(click(&mut f, (450.0, 250.0)));
    motion(&mut f, Point::from((450.0, 250.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((520.0, 320.0)));
    f.state()
        .annotation_button(BTN_LEFT, ButtonState::Released, InputTime::from_millis(0));
    let seen = received(&mut events);
    assert!(
        seen.iter()
            .any(|event| matches!(event, Event::EditWanted { id: 2, .. })),
        "{seen:?}"
    );
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Changed { .. })),
        "{seen:?}"
    );
}
