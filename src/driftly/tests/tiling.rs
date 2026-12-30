use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use driftly_core::model::{Color, Item, Layer, Rect, Shape, Style};
use driftly_core::patch::Patch;
use driftly_core::protocol::{MAX_NOTICE_SECONDS, Request, Response, SizeLock};
use smithay::backend::input::{ButtonState, InputTime};
use smithay::desktop::Window;
use smithay::input::pointer::{ButtonEvent, Focus, GrabStartData, MotionEvent};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use wayland_client::protocol::wl_surface::WlSurface as ClientSurface;

use crate::driftly::annotations::ipc::serve;
use crate::driftly::annotations::notice::notice_duration;
use crate::ipc::dispatch;
use crate::ipc::protocol::{Request as Msg, WindowSelector};
use crate::state::StageWindow;
use driftwm::canvas::CanvasLoc;
use driftwm::config::{BTN_LEFT, Direction};
use driftwm::session;

use super::client::ClientId;
use super::input_backend::{self, FakeDevice, key_press, key_release, pointer_to};
use super::real::TempDir;
use super::relaunch::inject_cache;
use super::{
    Fixture, adopt_last_configure, client_sees_maximized, config, last_configured, map_window,
    map_window_with_limits, motion, settle, tick_until_settled, window_by_app_id,
};

const FRAME: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1012.0,
    h: 612.0,
};
const LEFT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 500.0,
    h: 612.0,
};
const RIGHT: Rect = Rect {
    x: 512.0,
    y: 0.0,
    w: 500.0,
    h: 612.0,
};

struct Client {
    id: ClientId,
    surface: ClientSurface,
    window: Window,
    element: u64,
}

fn frame(id: u64, rect: Rect) -> Item {
    Item {
        id,
        layer: Layer::Below,
        shape: Shape::Frame {
            rect,
            title: String::new(),
            fill: false,
            slot: None,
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

fn found(f: &mut Fixture, id: ClientId, surface: ClientSurface, app_id: &str) -> Client {
    let window = window_by_app_id(f, app_id).unwrap();
    let element = f.state().stage.id_of(&window).unwrap().0;
    Client {
        id,
        surface,
        window,
        element,
    }
}

fn begin(f: &mut Fixture, app_id: &str) -> (ClientId, ClientSurface) {
    let id = f.add_client();
    let window = f.client(id).create_window();
    let surface = window.surface.clone();
    window.set_app_id(app_id);
    window.commit();
    f.roundtrip(id);
    let window = f.client(id).window(&surface);
    window.set_size(400, 300);
    window.attach_new_buffer();
    window.ack_last_and_commit();
    f.double_roundtrip(id);
    (id, surface)
}

fn open(f: &mut Fixture, app_id: &str) -> Client {
    let (id, surface) = begin(f, app_id);
    if last_configured(f, id, &surface) != (0, 0) {
        adopt_last_configure(f, id, &surface);
    }
    found(f, id, surface, app_id)
}

fn adopt(f: &mut Fixture, clients: &[&Client]) {
    for client in clients {
        f.double_roundtrip(client.id);
        adopt_last_configure(f, client.id, &client.surface);
    }
    settle(f);
    tick_until_settled(f);
}

fn rect(f: &mut Fixture, client: &Client) -> Rect {
    let state = f.state();
    let chrome = state.element_chrome(&client.window);
    let at = chrome.frame_loc(state.stage.position_of(&client.window).unwrap());
    let size = chrome.frame_size(client.window.geometry().size);
    Rect::new(at.x(), at.y(), f64::from(size.w), f64::from(size.h))
}

fn asked(f: &mut Fixture, client: &Client) -> (i32, i32) {
    let chrome = f.state().element_chrome(&client.window);
    let (w, h) = last_configured(f, client.id, &client.surface);
    let size = chrome.frame_size((w, h).into());
    (size.w, size.h)
}

fn point_at(f: &mut Fixture, at: Point<f64, Logical>) {
    pointer_to(f, &FakeDevice::mouse(), at);
}

fn middle(rect: &Rect) -> Point<f64, Logical> {
    Point::from((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
}

fn view_middle(f: &mut Fixture) -> Point<f64, Logical> {
    f.state().viewport_center_canvas()
}

fn cursor_mode() -> Fixture {
    let mut f = Fixture::with_config(config(r#"window_placement = "cursor""#));
    f.add_output(1, (1920, 1080));
    f.state().tiling.configure(true, 12.0, 0.0).unwrap();
    f
}

fn put(f: &mut Fixture, client: &Client, at: Point<f64, Logical>) {
    f.state().map_window(
        StageWindow::Client(client.window.clone()),
        CanvasLoc::rounded(at),
        false,
    );
}

fn off_frame(f: &mut Fixture) -> Point<f64, Logical> {
    let view = view_middle(f);
    [
        (-900.0, -500.0),
        (900.0, -500.0),
        (-900.0, 500.0),
        (900.0, 500.0),
    ]
    .map(|(dx, dy)| Point::from((view.x + dx, view.y + dy)))
    .into_iter()
    .find(|at| !FRAME.contains([at.x, at.y]))
    .unwrap()
}

fn framed() -> (Fixture, Client) {
    framed_in(Fixture::new())
}

fn framed_in(f: Fixture) -> (Fixture, Client) {
    framed_at(f, FRAME)
}

fn framed_at(mut f: Fixture, around: Rect) -> (Fixture, Client) {
    f.add_output(1, (1920, 1080));
    f.state().tiling.configure(true, 12.0, 0.0).unwrap();
    f.state().annotations.set(vec![frame(1, around)]).unwrap();
    let off = off_frame(&mut f);
    point_at(&mut f, off);
    let id = f.add_client();
    let surface = map_window(&mut f, id, "a", (400, 300));
    let a = found(&mut f, id, surface, "a");
    f.state().tile_send(a.element, 1).unwrap();
    f.state().tile_grid(1).unwrap();
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), around, "one window fills its frame");
    point_at(&mut f, middle(&around));
    (f, a)
}

fn pair() -> (Fixture, Client, Client) {
    pair_in(Fixture::new())
}

fn pair_in(f: Fixture) -> (Fixture, Client, Client) {
    let (mut f, a) = framed_in(f);
    let b = open(&mut f, "b");
    adopt(&mut f, &[&a, &b]);
    (f, a, b)
}

fn close(f: &mut Fixture, client: &Client) {
    f.client(client.id).window(&client.surface).destroy();
    f.double_roundtrip(client.id);
}

#[test]
fn a_window_opened_beside_a_framed_one_takes_half_of_it_without_moving_the_view() {
    let (mut f, a) = framed();
    settle(&mut f);
    let view = (f.state().camera(), f.state().zoom());
    let (id, surface) = begin(&mut f, "b");
    assert_eq!(
        asked(&mut f, &a),
        (500, 612),
        "the focused window is asked for its half as soon as the new one is sized"
    );
    assert!(
        f.state().camera_target().is_none(),
        "nothing flies the camera to a spot the window never takes"
    );
    adopt_last_configure(&mut f, id, &surface);
    let b = found(&mut f, id, surface, "b");
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert_eq!((f.state().camera(), f.state().zoom()), view);
    assert_eq!(
        f.state().focused_window().as_ref(),
        Some(&b.window),
        "the new window still takes the keyboard"
    );
}

#[test]
fn a_window_that_keeps_its_own_size_sits_in_the_middle_of_its_half() {
    let (mut f, a) = framed();
    let (id, surface) = begin(&mut f, "b");
    let window = f.client(id).window(&surface);
    window.attach_new_buffer();
    window.ack_last_and_commit();
    f.double_roundtrip(id);
    let b = found(&mut f, id, surface, "b");
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &b), Rect::new(562.0, 156.0, 400.0, 300.0));
}

#[test]
fn closing_a_window_gives_its_half_back() {
    let (mut f, a, b) = pair();
    close(&mut f, &b);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
}

#[test]
fn a_window_that_dies_before_it_is_shown_gives_its_half_back() {
    let (mut f, a) = framed();
    let (id, surface) = begin(&mut f, "b");
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), LEFT);
    f.client(id).window(&surface).destroy();
    f.double_roundtrip(id);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
}

#[test]
fn a_dialog_and_a_window_opened_outside_a_frame_are_left_alone() {
    let (mut f, a) = framed();
    let id = f.add_client();
    map_window_with_limits(&mut f, id, "fixed", (300, 200), (300, 200), (300, 200));
    assert_eq!(asked(&mut f, &a), (1012, 612), "a fixed size never tiles");

    f.state().annotations.set(Vec::new()).unwrap();
    point_at(&mut f, middle(&FRAME));
    let b = open(&mut f, "b");
    assert_eq!(asked(&mut f, &a), (1012, 612), "there is no frame to share");
    let kept = rect(&mut f, &b);
    assert_eq!((kept.w, kept.h), (400.0, 300.0));
}

#[test]
fn a_window_opens_into_the_window_under_the_pointer_not_the_focused_one() {
    let (mut f, a, b) = pair();
    point_at(&mut f, middle(&RIGHT));
    let serial = smithay::utils::SERIAL_COUNTER.next_serial();
    f.state().raise_and_focus(&a.window, serial);
    let c = open(&mut f, "c");
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(rect(&mut f, &a), LEFT, "the focused window keeps its half");
    assert_eq!(rect(&mut f, &b), Rect::new(512.0, 0.0, 500.0, 300.0));
    assert_eq!(rect(&mut f, &c), Rect::new(512.0, 312.0, 500.0, 300.0));
}

#[test]
fn a_window_opened_with_the_pointer_off_every_window_splits_nothing() {
    let (mut f, a) = framed();
    let off = off_frame(&mut f);
    point_at(&mut f, off);
    let serial = smithay::utils::SERIAL_COUNTER.next_serial();
    f.state().raise_and_focus(&a.window, serial);
    let b = open(&mut f, "b");
    assert_eq!(asked(&mut f, &a), (1012, 612));
    let kept = rect(&mut f, &b);
    assert_eq!((kept.w, kept.h), (400.0, 300.0));
}

#[test]
fn a_pinned_window_under_the_pointer_shields_the_window_beneath() {
    let (mut f, a) = framed();
    f.state().tiling.configure(false, 12.0, 0.0).unwrap();
    let pin = open(&mut f, "pin");
    put(&mut f, &pin, Point::from((300.0, 150.0)));
    f.state().pin_window(&pin.window).unwrap();
    f.state().tiling.configure(true, 12.0, 0.0).unwrap();
    point_at(&mut f, Point::from((500.0, 300.0)));
    open(&mut f, "b");
    assert_eq!(asked(&mut f, &a), (1012, 612));
}

#[test]
fn a_window_under_an_interactive_move_is_not_split() {
    let (mut f, a) = framed();
    f.state().arm_interactive_move(&a.window);
    open(&mut f, "b");
    assert_eq!(asked(&mut f, &a), (1012, 612));
}

#[test]
fn a_window_opened_at_the_pointer_slides_beside_the_window_there() {
    let mut f = cursor_mode();
    let a = open(&mut f, "a");
    let view = view_middle(&mut f);
    put(&mut f, &a, Point::from((view.x - 200.0, view.y - 150.0)));
    let held = rect(&mut f, &a);
    let at = middle(&held);
    point_at(&mut f, Point::from((at.x + 150.0, at.y)));
    let b = open(&mut f, "b");
    assert_eq!(
        rect(&mut f, &b),
        Rect::new(held.right() + 12.0, at.y - 150.0, 400.0, 300.0),
        "flush against the nearer side, level with the pointer"
    );
    assert_eq!(rect(&mut f, &a), held);
}

#[test]
fn the_first_window_opened_in_a_frame_fills_it_and_the_next_one_halves_it() {
    let mut f = cursor_mode();
    let view = view_middle(&mut f);
    let big = Rect::new(view.x - 700.0, view.y - 400.0, 1400.0, 800.0);
    f.state().annotations.set(vec![frame(1, big)]).unwrap();
    point_at(&mut f, Point::from((big.right() - 100.0, view.y)));
    let a = open(&mut f, "a");
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), big, "the empty frame's whole tile area");
    let b = open(&mut f, "b");
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(big.x, big.y, 694.0, 800.0));
    assert_eq!(
        rect(&mut f, &b),
        Rect::new(big.x + 706.0, big.y, 694.0, 800.0)
    );

    let small = Rect::new(view.x + 720.0, view.y - 60.0, 200.0, 120.0);
    f.state()
        .annotations
        .set(vec![frame(1, big), frame(2, small)])
        .unwrap();
    point_at(&mut f, middle(&small));
    let c = open(&mut f, "c");
    adopt(&mut f, &[&c]);
    assert_eq!(
        rect(&mut f, &c),
        small,
        "a window bigger than the frame shrinks to it"
    );
}

#[test]
fn a_window_opened_in_a_frame_bigger_than_the_screen_takes_the_screen_size_in_its_middle() {
    let mut f = cursor_mode();
    let view = view_middle(&mut f);
    let huge = Rect::new(view.x - 2000.0, view.y - 1500.0, 4000.0, 3000.0);
    f.state().annotations.set(vec![frame(1, huge)]).unwrap();
    point_at(&mut f, Point::from((view.x + 500.0, view.y + 300.0)));
    let a = open(&mut f, "a");
    adopt(&mut f, &[&a]);
    assert_eq!(
        rect(&mut f, &a),
        Rect::new(view.x - 960.0, view.y - 540.0, 1920.0, 1080.0)
    );
}

#[test]
fn a_dialog_opened_in_an_empty_frame_keeps_its_size() {
    let mut f = cursor_mode();
    let view = view_middle(&mut f);
    let big = Rect::new(view.x - 700.0, view.y - 400.0, 1400.0, 800.0);
    f.state().annotations.set(vec![frame(1, big)]).unwrap();
    point_at(&mut f, view);
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "fixed", (300, 200), (300, 200), (300, 200));
    let dialog = found(&mut f, id, surface, "fixed");
    let kept = rect(&mut f, &dialog);
    assert_eq!((kept.w, kept.h), (300.0, 200.0));
}

#[test]
fn nothing_tiles_on_its_own_with_auto_tiling_off() {
    let (mut f, a) = framed();
    f.state().tiling.configure(false, 12.0, 0.0).unwrap();
    let b = open(&mut f, "b");
    assert_eq!(asked(&mut f, &a), (1012, 612));
    close(&mut f, &b);
    assert_eq!(asked(&mut f, &a), (1012, 612));
}

#[test]
fn sending_a_window_to_another_frame_splits_there_and_frees_its_half_here() {
    let (mut f, a, b) = pair();
    let other = Rect::new(2000.0, 0.0, 1012.0, 612.0);
    f.state()
        .annotations
        .set(vec![frame(1, FRAME), frame(2, other)])
        .unwrap();
    let placed = f.state().tile_send(b.element, 2).unwrap();
    let Response::Placed { rect: spot } = placed else {
        panic!("{placed:?}");
    };
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), FRAME, "the window left behind grows back");
    assert_eq!(rect(&mut f, &b), spot);
    assert_eq!(
        spot,
        Rect::new(2256.0, 0.0, 500.0, 612.0),
        "an empty frame keeps the window's size and centers it"
    );

    let again = f.state().tile_send(a.element, 2).unwrap();
    adopt(&mut f, &[&a, &b]);
    assert_eq!(
        again,
        Response::Placed {
            rect: Rect::new(2256.0, 312.0, 500.0, 300.0)
        },
        "a second window halves the one already there"
    );
    assert_eq!(rect(&mut f, &b), Rect::new(2256.0, 0.0, 500.0, 300.0));
    assert!(f.state().tile_send(a.element, 7).is_err());
}

#[test]
fn a_grid_makes_room_for_a_third() {
    let (mut f, a, b) = pair();
    f.state().tiling.configure(false, 12.0, 0.0).unwrap();
    let c = open(&mut f, "c");
    f.state()
        .map_window(StageWindow::Client(c.window.clone()), (300, 300), false);
    let gridded = f.state().tile_grid(1).unwrap();
    adopt(&mut f, &[&a, &b, &c]);
    let Response::Gridded { windows, columns } = gridded else {
        panic!("{gridded:?}");
    };
    assert_eq!(columns, 2);
    assert_eq!(windows.len(), 3);
    let cells = [
        Rect::new(0.0, 0.0, 500.0, 300.0),
        Rect::new(512.0, 0.0, 500.0, 300.0),
        Rect::new(0.0, 312.0, 500.0, 300.0),
    ];
    for (id, cell) in windows.iter().zip(cells) {
        let client = [&a, &b, &c]
            .into_iter()
            .find(|client| client.element == *id)
            .unwrap();
        assert_eq!(rect(&mut f, client), cell);
    }
}

fn reply(f: &mut Fixture, request: Request) -> serde_json::Value {
    let (server, client) = UnixStream::pair().unwrap();
    serve(&server, request, f.state()).unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn a_hidden_board_keeps_its_frames_for_tiling_and_shows_nothing() {
    let (mut f, a, b) = pair();
    let hide = Request::Flags {
        locked: false,
        hidden: true,
    };
    assert_eq!(reply(&mut f, hide)["Ok"]["Annotations"], "done");
    assert!(f.state().annotations.shown().is_empty());
    assert_eq!(f.state().annotations.items.len(), 1);

    let bad = Request::Tiling {
        auto: true,
        gap: -1.0,
        padding: 0.0,
    };
    assert!(reply(&mut f, bad)["Err"].is_string());
    let padded = Request::Tiling {
        auto: true,
        gap: 12.0,
        padding: 32.0,
    };
    assert_eq!(reply(&mut f, padded)["Ok"]["Annotations"], "done");
    let gridded = reply(&mut f, Request::Grid { frame: 1 });
    assert_eq!(gridded["Ok"]["Annotations"]["gridded"]["columns"], 2);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(32.0, 32.0, 468.0, 548.0));
    assert_eq!(rect(&mut f, &b), Rect::new(512.0, 32.0, 468.0, 548.0));
}

fn two_frames() -> (Fixture, Client, Client) {
    let (mut f, a, b) = pair();
    let other = Rect::new(2000.0, 0.0, 1012.0, 612.0);
    f.state()
        .annotations
        .set(vec![frame(1, FRAME), frame(2, other)])
        .unwrap();
    (f, a, b)
}

#[test]
fn undo_puts_sent_windows_back_with_the_view_and_redo_sends_them_again() {
    let (mut f, a, b) = two_frames();
    let send = Request::Send {
        window: b.element,
        frame: 2,
        follow: true,
    };
    assert!(reply(&mut f, send)["Ok"]["Annotations"]["placed"].is_object());
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), FRAME);
    let sent = rect(&mut f, &b);

    let undone = reply(&mut f, Request::LayoutUndo);
    let restored = &undone["Ok"]["Annotations"]["restored"];
    assert_eq!(restored["windows"].as_array().unwrap().len(), 2);
    assert!(
        restored["view"]["zoom"].is_number(),
        "a send that followed the window brings the view back"
    );
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);

    let redone = reply(&mut f, Request::LayoutRedo);
    assert!(redone["Ok"]["Annotations"]["restored"]["view"]["zoom"].is_number());
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), FRAME);
    assert_eq!(rect(&mut f, &b), sent);

    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    let again = Request::Send {
        window: b.element,
        frame: 2,
        follow: false,
    };
    reply(&mut f, again);
    let empty = reply(&mut f, Request::LayoutRedo);
    assert_eq!(
        empty["Ok"]["Annotations"]["notice"]["text"], "Nothing to redo",
        "a new tiling command clears redo"
    );
}

#[test]
fn undo_skips_a_window_moved_since_and_an_empty_stack_says_so_on_screen() {
    let (mut f, a, b) = two_frames();
    let send = Request::Send {
        window: b.element,
        frame: 2,
        follow: false,
    };
    reply(&mut f, send);
    adopt(&mut f, &[&a, &b]);
    put(&mut f, &b, Point::from((4000.0, 0.0)));
    let moved = rect(&mut f, &b);

    let undone = reply(&mut f, Request::LayoutUndo);
    let restored = &undone["Ok"]["Annotations"]["restored"];
    assert_eq!(restored["windows"], serde_json::json!([a.element]));
    assert!(restored["view"].is_null(), "the view stays without follow");
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), moved);

    let empty = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        empty["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo"
    );
    let notice = f
        .state()
        .annotations
        .notice
        .as_ref()
        .map(|n| n.text.clone());
    assert_eq!(notice.as_deref(), Some("Nothing to undo"));
}

#[test]
fn the_daemon_can_show_a_notice_and_an_empty_one_is_refused() {
    let (mut f, _) = framed();
    let shown = Request::Notice {
        text: "No frame in view".into(),
        seconds: None,
    };
    assert_eq!(reply(&mut f, shown)["Ok"]["Annotations"], "done");
    let notice = f
        .state()
        .annotations
        .notice
        .as_ref()
        .map(|n| n.text.clone());
    assert_eq!(notice.as_deref(), Some("No frame in view"));
    let empty = Request::Notice {
        text: String::new(),
        seconds: None,
    };
    assert!(reply(&mut f, empty)["Err"].is_string());
    let held = Request::Notice {
        text: "Build 2 could not start".into(),
        seconds: Some(12),
    };
    assert_eq!(reply(&mut f, held)["Ok"]["Annotations"], "done");
    assert_eq!(notice_duration(Some(12)), Ok(Duration::from_secs(12)));
    assert_eq!(notice_duration(None), Ok(Duration::from_millis(2500)));
    assert!(notice_duration(Some(MAX_NOTICE_SECONDS + 1)).is_err());
    let endless = Request::Notice {
        text: "forever".into(),
        seconds: Some(0),
    };
    assert!(reply(&mut f, endless)["Err"].is_string());
}

fn focus(f: &mut Fixture, client: &Client) {
    let serial = smithay::utils::SERIAL_COUNTER.next_serial();
    f.state().raise_and_focus(&client.window, serial);
}

#[test]
fn moving_a_tiled_window_toward_its_neighbor_swaps_them_and_undo_swaps_back() {
    let (mut f, a, b) = pair();
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Right);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), RIGHT);
    assert_eq!(rect(&mut f, &b), LEFT);

    let undone = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        undone["Ok"]["Annotations"]["restored"]["windows"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "one undo step swaps both back"
    );
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
}

fn notice(f: &mut Fixture) -> Option<String> {
    f.state()
        .annotations
        .notice
        .as_ref()
        .map(|n| n.text.clone())
}

#[test]
fn a_tiled_window_with_no_neighbor_on_that_side_takes_that_side_of_the_frame() {
    let (mut f, a) = framed_at(Fixture::new(), TALL);
    let b = open(&mut f, "b");
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 612.0, 500.0));
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Left);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(
        rect(&mut f, &a),
        Rect::new(0.0, 0.0, 300.0, 1012.0),
        "a stacked pair ends side by side"
    );
    assert_eq!(rect(&mut f, &b), Rect::new(312.0, 0.0, 300.0, 1012.0));
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 612.0, 500.0));
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 512.0, 612.0, 500.0));

    let (mut f, a, b) = pair();
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Left);
    f.state().move_to_snap_focused(&Direction::Up);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 1012.0, 300.0));
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 312.0, 1012.0, 300.0));
    f.state().move_to_snap_focused(&Direction::Up);
    settle(&mut f);
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert_eq!(
        reply(&mut f, Request::LayoutUndo)["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo",
        "presses that changed nothing are no steps"
    );
}

#[test]
fn a_window_slotted_in_beside_two_others_takes_a_third_and_their_hole_reflows() {
    let (mut f, a, b, c) = column_beside_b();
    focus(&mut f, &b);
    f.state().move_to_snap_focused(&Direction::Up);
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 0.0, 1012.0, 196.0));
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 208.0, 1012.0, 196.0));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 416.0, 1012.0, 196.0));
    assert_eq!(partner(&mut f, &b), None);
}

#[test]
fn a_loose_window_slots_in_and_a_window_alone_in_its_frame_stays() {
    let (mut f, a) = framed();
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Left);
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), FRAME);

    let (mut f, a, b) = pair();
    let off = off_frame(&mut f);
    point_at(&mut f, off);
    let c = open(&mut f, "c");
    put(&mut f, &c, Point::from((300.0, 150.0)));
    settle(&mut f);
    focus(&mut f, &c);
    f.state().move_to_snap_focused(&Direction::Down);
    adopt(&mut f, &[&a, &b, &c]);
    let mut all = [rect(&mut f, &a), rect(&mut f, &b), rect(&mut f, &c)];
    all.sort_by(|x, y| x.y.total_cmp(&y.y).then(x.x.total_cmp(&y.x)));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 416.0, 1012.0, 196.0));
    assert_eq!(all[0].y, 0.0);
    assert_eq!(
        all[0].bottom(),
        404.0,
        "the others keep their columns above it"
    );
}

#[test]
fn a_slot_in_that_breaks_a_minimum_size_moves_nothing_and_says_so() {
    let (mut f, a) = framed();
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "tallish", (400, 300), (100, 500), (0, 0));
    let tallish = found(&mut f, id, surface, "tallish");
    adopt(&mut f, &[&a, &tallish]);
    let (held, other) = (rect(&mut f, &a), rect(&mut f, &tallish));
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Up);
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), held);
    assert_eq!(rect(&mut f, &tallish), other);
    assert_eq!(
        notice(&mut f).as_deref(),
        Some("These windows do not fit that way")
    );
}

#[test]
fn a_swap_that_breaks_a_minimum_size_moves_nothing_and_says_so() {
    let (mut f, a) = framed();
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "wide", (400, 300), (600, 100), (0, 0));
    let wide = found(&mut f, id, surface, "wide");
    adopt(&mut f, &[&a, &wide]);
    let (held, other) = (rect(&mut f, &a), rect(&mut f, &wide));
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Right);
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), held);
    assert_eq!(rect(&mut f, &wide), other);
    let notice = f
        .state()
        .annotations
        .notice
        .as_ref()
        .map(|n| n.text.clone());
    assert_eq!(
        notice.as_deref(),
        Some("These windows do not fit in each other's place")
    );
}

#[test]
fn a_dialog_in_a_frame_and_a_window_outside_one_keep_move_to_snap() {
    let (mut f, a) = framed();
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "fixed", (300, 200), (300, 200), (300, 200));
    let dialog = found(&mut f, id, surface, "fixed");
    put(&mut f, &dialog, Point::from((100.0, 100.0)));
    focus(&mut f, &dialog);
    let before = rect(&mut f, &dialog);
    f.state().move_to_snap_focused(&Direction::Right);
    settle(&mut f);
    assert!(rect(&mut f, &dialog).x > before.x, "upstream's move ran");
    assert_eq!(rect(&mut f, &a), FRAME);

    f.state().annotations.set(Vec::new()).unwrap();
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Right);
    settle(&mut f);
    assert!(
        rect(&mut f, &a).x > FRAME.x,
        "outside a frame the window moves"
    );
}

#[test]
fn closing_a_fullscreen_tiled_window_gives_its_half_back() {
    let (mut f, a, b) = pair();
    f.state().enter_fullscreen(&b.window, None);
    adopt(&mut f, &[&b]);
    close(&mut f, &b);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
}

#[test]
fn a_tiled_window_moved_out_of_its_frame_by_keyboard_leaves_no_hole() {
    let (mut f, a, b) = pair();
    let element = StageWindow::Client(b.window.clone());
    let at = f.state().stage.position_of(&element).unwrap();
    f.state()
        .keyboard_move_element(&element, at, at + Point::from((2000, 0)));
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
}

#[test]
fn a_tiled_window_dragged_out_of_its_frame_leaves_no_hole() {
    let (mut f, a, b) = pair();
    let element = StageWindow::Client(b.window.clone());
    let output = f.state().active_output();
    let start = GrabStartData {
        focus: None,
        button: BTN_LEFT,
        location: middle(&RIGHT),
    };
    let grab = f
        .state()
        .begin_move(&element, start, output, false)
        .unwrap();
    let pointer = f.state().seat.get_pointer().unwrap();
    pointer.set_grab(f.state(), grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    put(&mut f, &b, Point::from((3000.0, 0.0)));
    settle(&mut f);
    assert_eq!(
        rect(&mut f, &a),
        LEFT,
        "nothing reflows while the drag lasts"
    );
    release(&mut f);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
}

fn maximized(f: &mut Fixture, client: &Client) -> bool {
    client_sees_maximized(f, client.id, &client.surface)
}

fn on_top(f: &mut Fixture, client: &Client) -> bool {
    f.state().stage.windows().last() == Some(&StageWindow::Client(client.window.clone()))
}

fn fill(f: &mut Fixture, client: &Client) {
    f.state().toggle_fit_window_snapped(&client.window);
    adopt(f, &[client]);
}

fn drag(f: &mut Fixture, client: &Client, from: Point<f64, Logical>, to: Point<f64, Logical>) {
    let element = StageWindow::Client(client.window.clone());
    let output = f.state().active_output();
    let start = GrabStartData {
        focus: None,
        button: BTN_LEFT,
        location: from,
    };
    let grab = f
        .state()
        .begin_move(&element, start, output, false)
        .unwrap();
    let pointer = f.state().seat.get_pointer().unwrap();
    pointer.set_grab(f.state(), grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    put(f, client, to);
    release(f);
}

fn release(f: &mut Fixture) {
    let pointer = f.state().seat.get_pointer().unwrap();
    pointer.button(
        f.state(),
        &ButtonEvent {
            button: BTN_LEFT,
            state: ButtonState::Released,
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::from_millis(0),
        },
    );
}

#[test]
fn filling_a_tiled_window_covers_its_frame_and_again_gives_its_cell_back() {
    let (mut f, a, b) = pair();
    focus(&mut f, &b);
    settle(&mut f);
    let view = (f.state().camera(), f.state().zoom());
    fill(&mut f, &a);
    assert_eq!(rect(&mut f, &a), FRAME);
    assert_eq!(rect(&mut f, &b), RIGHT, "the neighbor keeps its place");
    assert!(on_top(&mut f, &a), "the filled window is raised over it");
    assert!(maximized(&mut f, &a), "the client is told, as for a fit");
    assert!(
        !f.state().stage.is_fit(&a.window),
        "the monitor fit never ran"
    );
    settle(&mut f);
    assert_eq!((f.state().camera(), f.state().zoom()), view);

    fill(&mut f, &a);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert!(!maximized(&mut f, &a));
    assert_eq!(
        reply(&mut f, Request::LayoutUndo)["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo",
        "the fill is no layout step"
    );
}

#[test]
fn the_maximize_button_of_a_tiled_window_fills_its_frame_and_restore_gives_the_cell_back() {
    let (mut f, a, _) = pair();
    f.client(a.id).window(&a.surface).set_maximized();
    f.double_roundtrip(a.id);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
    assert!(maximized(&mut f, &a));
    f.client(a.id).window(&a.surface).unset_maximized();
    f.double_roundtrip(a.id);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert!(!maximized(&mut f, &a));
}

#[test]
fn a_window_opening_over_a_filled_one_ends_the_fill_before_it_splits_the_cell() {
    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    point_at(&mut f, middle(&LEFT));
    let c = open(&mut f, "c");
    adopt(&mut f, &[&a, &c]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 500.0, 300.0));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 312.0, 500.0, 300.0));
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert!(!maximized(&mut f, &a));
}

#[test]
fn a_filled_window_that_closes_leaves_its_cell_and_a_closing_neighbor_ends_the_fill() {
    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    close(&mut f, &a);
    adopt(&mut f, &[&b]);
    assert_eq!(rect(&mut f, &b), FRAME);

    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    close(&mut f, &b);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME);
    assert!(!maximized(&mut f, &a), "it took the hole, it is not filled");
}

#[test]
fn a_swap_and_an_undo_end_the_fill_first() {
    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Right);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), RIGHT);
    assert_eq!(rect(&mut f, &b), LEFT);
    assert!(!maximized(&mut f, &a));

    fill(&mut f, &a);
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert!(!maximized(&mut f, &a));
}

#[test]
fn a_hand_move_ends_the_fill_and_a_hand_resize_ends_it_in_place_and_resizes() {
    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    drag(&mut f, &a, middle(&FRAME), Point::from((40.0, 20.0)));
    adopt(&mut f, &[&a]);
    assert_eq!(
        rect(&mut f, &a),
        LEFT,
        "moved inside the frame it goes back"
    );
    assert!(!maximized(&mut f, &a));

    fill(&mut f, &a);
    drag(&mut f, &a, middle(&FRAME), Point::from((3000.0, 0.0)));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &b), FRAME, "its cell is the hole");
    let out = rect(&mut f, &a);
    assert_eq!((out.w, out.h), (FRAME.w, FRAME.h));
    assert!(!maximized(&mut f, &a));

    let (mut f, a, _) = pair();
    fill(&mut f, &a);
    resize_by(&mut f, &a, ResizeEdge::Right, (-100.0, 0.0));
    adopt(&mut f, &[&a]);
    assert!(f.state().tile_filled_rect(&a.window).is_none());
    assert_eq!(
        rect(&mut f, &a),
        Rect::new(0.0, 0.0, 912.0, 612.0),
        "the resize goes on from the frame-size rect"
    );
    assert!(!maximized(&mut f, &a));
}

#[test]
fn a_filled_window_is_saved_at_its_cell() {
    let tmp = TempDir::new();
    let (mut f, a, _) = pair_in(Fixture::with_config(config(
        "[session]\nrestore_windows = true\n",
    )));
    inject_cache(&mut f, &tmp, &["a", "b"]);
    let path = tmp.path().join("session.json");
    f.state().session_store.path = Some(path.clone());
    let saved = |f: &mut Fixture| {
        f.state().session_store_write_now();
        session::read(&path)
            .entries
            .into_iter()
            .find(|entry| entry.app_id == "a")
            .map(|entry| (entry.position, entry.size))
    };
    let tiled = saved(&mut f);
    assert!(tiled.is_some());
    fill(&mut f, &a);
    assert_eq!(saved(&mut f), tiled);
}

#[test]
fn outside_a_frame_the_action_still_fits_the_monitor() {
    let (mut f, a) = framed();
    f.state().annotations.set(Vec::new()).unwrap();
    f.state().toggle_fit_window_snapped(&a.window);
    assert!(f.state().stage.is_fit(&a.window));
    assert!(f.state().tile_filled_rect(&a.window).is_none());
}

const TALL: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 612.0,
    h: 1012.0,
};

fn start_resize(f: &mut Fixture, client: &Client, edge: ResizeEdge) -> Point<f64, Logical> {
    let at = view_middle(f);
    let pointer = f.state().seat.get_pointer().unwrap();
    let serial = SERIAL_COUNTER.next_serial();
    assert!(f.state().start_compositor_resize_with_edge(
        &pointer,
        &client.window,
        at,
        BTN_LEFT,
        serial,
        Some(edge),
        false,
    ));
    at
}

fn resize_to(f: &mut Fixture, at: Point<f64, Logical>) {
    let pointer = f.state().seat.get_pointer().unwrap();
    let event = MotionEvent {
        location: at,
        serial: SERIAL_COUNTER.next_serial(),
        time: InputTime::from_millis(0),
    };
    pointer.motion(f.state(), None, &event);
}

fn resize_by(f: &mut Fixture, client: &Client, edge: ResizeEdge, by: (f64, f64)) {
    let at = start_resize(f, client, edge);
    resize_to(f, at + Point::from(by));
    release(f);
}

#[test]
fn dragging_a_shared_edge_from_either_side_resizes_the_neighbor_on_every_step() {
    let (mut f, a, b) = pair();
    let at = start_resize(&mut f, &a, ResizeEdge::Right);
    resize_to(&mut f, at + Point::from((50.0, 0.0)));
    f.roundtrip(b.id);
    assert_eq!(asked(&mut f, &b), (450, 612), "the neighbor follows live");
    resize_to(&mut f, at + Point::from((100.0, 0.0)));
    release(&mut f);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 600.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(612.0, 0.0, 400.0, 612.0));
    assert_eq!(
        reply(&mut f, Request::LayoutUndo)["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo",
        "a hand resize is no layout step"
    );

    let (mut f, a, b) = pair();
    resize_by(&mut f, &b, ResizeEdge::Left, (-100.0, 0.0));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 400.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(412.0, 0.0, 600.0, 612.0));
}

#[test]
fn dragging_the_shared_edge_of_stacked_windows_resizes_both() {
    let (mut f, a) = framed_at(Fixture::new(), TALL);
    let b = open(&mut f, "b");
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 612.0, 500.0));
    resize_by(&mut f, &a, ResizeEdge::Bottom, (0.0, 100.0));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 612.0, 600.0));
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 612.0, 612.0, 400.0));

    resize_by(&mut f, &b, ResizeEdge::Top, (0.0, -200.0));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 612.0, 400.0));
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 412.0, 612.0, 600.0));
}

#[test]
fn windows_bordering_the_edge_only_partly_all_follow_it() {
    let (mut f, a, b) = pair();
    point_at(&mut f, middle(&LEFT));
    let c = open(&mut f, "c");
    adopt(&mut f, &[&a, &c]);
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 312.0, 500.0, 300.0));
    resize_by(&mut f, &b, ResizeEdge::Left, (-100.0, 0.0));
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 400.0, 300.0));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 312.0, 400.0, 300.0));
    assert_eq!(rect(&mut f, &b), Rect::new(412.0, 0.0, 600.0, 612.0));

    resize_by(&mut f, &a, ResizeEdge::Right, (150.0, 0.0));
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 550.0, 300.0));
    assert_eq!(
        rect(&mut f, &c),
        Rect::new(0.0, 312.0, 550.0, 300.0),
        "the window under it keeps the edge straight"
    );
    assert_eq!(rect(&mut f, &b), Rect::new(562.0, 0.0, 450.0, 612.0));
}

#[test]
fn a_neighbors_minimum_size_stops_the_edge() {
    let (mut f, a) = framed();
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "held", (400, 300), (450, 100), (0, 0));
    let held = found(&mut f, id, surface, "held");
    adopt(&mut f, &[&a, &held]);
    assert_eq!(rect(&mut f, &held), RIGHT);
    resize_by(&mut f, &a, ResizeEdge::Right, (100.0, 0.0));
    adopt(&mut f, &[&a, &held]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 550.0, 612.0));
    assert_eq!(rect(&mut f, &held), Rect::new(562.0, 0.0, 450.0, 612.0));
}

#[test]
fn an_outer_edge_moves_past_the_frame_and_a_corner_moves_both_edges() {
    let (mut f, a, b) = pair();
    resize_by(&mut f, &a, ResizeEdge::Left, (-100.0, 0.0));
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), Rect::new(-100.0, 0.0, 600.0, 612.0));
    assert_eq!(rect(&mut f, &b), RIGHT);

    let (mut f, a, b) = pair();
    resize_by(&mut f, &a, ResizeEdge::BottomRight, (100.0, 100.0));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 600.0, 712.0));
    assert_eq!(rect(&mut f, &b), Rect::new(612.0, 0.0, 400.0, 612.0));
}

#[test]
fn growing_and_shrinking_a_tiled_window_by_key_moves_the_shared_edge() {
    let (mut f, a, b) = pair();
    focus(&mut f, &a);
    f.state().step_resize_focused(&Direction::Right, 100);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 600.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(612.0, 0.0, 400.0, 612.0));
    f.state().step_resize_focused(&Direction::Right, -50);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 550.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(562.0, 0.0, 450.0, 612.0));
}

#[test]
fn msg_resize_of_a_tiled_window_moves_the_shared_edge_and_keeps_its_center() {
    let (mut f, a, b) = pair();
    let resize = Msg::Resize {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((700, 612)),
    };
    assert!(dispatch(resize, f.state()).is_ok());
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(-100.0, 0.0, 700.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(612.0, 0.0, 400.0, 612.0));
}

#[test]
fn a_filled_window_moved_or_resized_by_message_forgets_its_cell() {
    let (mut f, a, _) = pair();
    fill(&mut f, &a);
    let away = Msg::Move {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((600, -400)),
    };
    assert!(dispatch(away, f.state()).is_ok());
    settle(&mut f);
    let moved = rect(&mut f, &a);
    assert!(f.state().tile_filled_rect(&a.window).is_none());
    f.client(a.id).window(&a.surface).unset_maximized();
    f.double_roundtrip(a.id);
    adopt(&mut f, &[&a]);
    assert_eq!(
        rect(&mut f, &a),
        moved,
        "restore has no stale cell to go back to"
    );
    assert!(!maximized(&mut f, &a));

    let (mut f, a, _) = pair();
    fill(&mut f, &a);
    let smaller = Msg::Resize {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((800, 600)),
    };
    assert!(dispatch(smaller, f.state()).is_ok());
    adopt(&mut f, &[&a]);
    assert!(f.state().tile_filled_rect(&a.window).is_none());
    assert!(!maximized(&mut f, &a));
    assert_eq!(rect(&mut f, &a), Rect::new(106.0, 6.0, 800.0, 600.0));
}

fn column_beside_b() -> (Fixture, Client, Client, Client) {
    let (mut f, a, b) = pair();
    point_at(&mut f, middle(&LEFT));
    let c = open(&mut f, "c");
    adopt(&mut f, &[&a, &c]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 500.0, 300.0));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 312.0, 500.0, 300.0));
    (f, a, b, c)
}

fn partner(f: &mut Fixture, client: &Client) -> Option<u64> {
    f.state().tiling.partner(client.element)
}

#[test]
fn a_neighbor_holds_the_edges_the_drag_does_not_move() {
    let (mut f, a, b, c) = column_beside_b();
    resize_by(&mut f, &a, ResizeEdge::Right, (50.0, 0.0));
    adopt(&mut f, &[&a, &b]);
    let (w, h) = last_configured(&mut f, c.id, &c.surface);
    super::ack_with_size(&mut f, c.id, &c.surface, (w as u16, h as u16 - 10));
    settle(&mut f);
    assert_eq!(
        rect(&mut f, &c),
        Rect::new(0.0, 312.0, 550.0, 290.0),
        "a client that keeps a shorter height keeps its top where it was"
    );
}

#[test]
fn an_edge_with_no_neighbor_moves_freely_in_every_resize_path() {
    let (mut f, a, b) = pair();
    resize_by(&mut f, &a, ResizeEdge::Left, (100.0, 0.0));
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), Rect::new(100.0, 0.0, 400.0, 612.0));
    assert_eq!(rect(&mut f, &b), RIGHT);

    let (mut f, a, b) = pair();
    focus(&mut f, &b);
    f.state().step_resize_focused(&Direction::Right, -50);
    adopt(&mut f, &[&b]);
    assert_eq!(rect(&mut f, &b), Rect::new(512.0, 0.0, 450.0, 612.0));
    f.state().step_resize_focused(&Direction::Right, 100);
    adopt(&mut f, &[&b]);
    assert_eq!(rect(&mut f, &b), Rect::new(512.0, 0.0, 550.0, 612.0));
    assert_eq!(rect(&mut f, &a), LEFT);

    let (mut f, a) = framed();
    let resize = Msg::Resize {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((800, 600)),
    };
    assert!(dispatch(resize, f.state()).is_ok());
    adopt(&mut f, &[&a]);
    assert_eq!(
        rect(&mut f, &a),
        Rect::new(106.0, 6.0, 800.0, 600.0),
        "a lone window that fills its frame resizes"
    );
}

#[test]
fn a_fill_ends_where_it_is_when_its_frame_is_deleted_or_moved() {
    for frames in [
        Vec::new(),
        vec![frame(1, Rect::new(60.0, 0.0, 1012.0, 612.0))],
    ] {
        let (mut f, a, _) = pair();
        fill(&mut f, &a);
        reply(&mut f, Request::Set { items: frames });
        f.double_roundtrip(a.id);
        assert!(!maximized(&mut f, &a), "the client is told at once");
        assert!(f.state().tile_filled_rect(&a.window).is_none());
        assert_eq!(rect(&mut f, &a), FRAME, "it keeps the size it has");
    }
}

#[test]
fn undo_drops_a_step_with_nothing_left_to_restore_and_tries_the_one_before() {
    let (mut f, a, b, c) = column_beside_b();
    focus(&mut f, &c);
    f.state().move_to_snap_focused(&Direction::Right);
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Down);
    adopt(&mut f, &[&a, &b, &c]);
    put(&mut f, &a, Point::from((3000.0, 0.0)));
    put(&mut f, &b, Point::from((3000.0, 1000.0)));
    let undone = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        undone["Ok"]["Annotations"]["restored"]["windows"],
        serde_json::json!([c.element])
    );
    let empty = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        empty["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo"
    );
}

#[test]
fn a_swap_exchanges_partners_and_undo_restores_them_only_for_windows_it_put_back() {
    let (mut f, a, b, c) = column_beside_b();
    assert_eq!(partner(&mut f, &c), Some(a.element));
    focus(&mut f, &a);
    f.state().move_to_snap_focused(&Direction::Right);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(partner(&mut f, &c), Some(b.element));
    assert_eq!(partner(&mut f, &b), Some(c.element));
    put(&mut f, &b, Point::from((40.0, 40.0)));
    let undone = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        undone["Ok"]["Annotations"]["restored"]["windows"],
        serde_json::json!([a.element])
    );
    assert_eq!(partner(&mut f, &a), Some(c.element));
    assert_eq!(partner(&mut f, &c), Some(a.element));
    assert_eq!(
        partner(&mut f, &b),
        Some(c.element),
        "the skipped window keeps its entry"
    );
}

#[test]
fn layout_undo_keeps_twenty_steps() {
    let (mut f, a, b) = pair();
    focus(&mut f, &a);
    for i in 0..21 {
        let key = if i % 2 == 0 {
            Direction::Right
        } else {
            Direction::Left
        };
        f.state().move_to_snap_focused(&key);
    }
    adopt(&mut f, &[&a, &b]);
    for _ in 0..20 {
        let undone = reply(&mut f, Request::LayoutUndo);
        assert!(undone["Ok"]["Annotations"]["restored"].is_object());
    }
    let empty = reply(&mut f, Request::LayoutUndo);
    assert_eq!(
        empty["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo"
    );
}

#[test]
fn a_second_notice_replaces_the_first_and_a_pick_clears_it() {
    let (mut f, _) = framed();
    f.state().annotation_notice("first").unwrap();
    f.state().annotation_notice("second").unwrap();
    let shown = |f: &mut Fixture| {
        f.state()
            .annotations
            .notice
            .as_ref()
            .map(|n| n.text.clone())
    };
    assert_eq!(shown(&mut f).as_deref(), Some("second"));
    let pick = driftly_core::protocol::Pick {
        token: 1,
        mode: driftly_core::protocol::PickMode::Target {
            items: false,
            windows: true,
        },
        hint: "choose".into(),
        tool: String::new(),
    };
    f.state().begin_annotation_pick(pick).unwrap();
    f.state().cancel_annotation_pick();
    assert_eq!(shown(&mut f), None, "the notice does not come back");
}

#[test]
fn a_neighbor_closed_in_the_middle_of_a_drag_stops_following() {
    let (mut f, a, b) = pair();
    let at = start_resize(&mut f, &a, ResizeEdge::Right);
    resize_to(&mut f, at + Point::from((50.0, 0.0)));
    close(&mut f, &b);
    resize_to(&mut f, at + Point::from((100.0, 0.0)));
    release(&mut f);
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 600.0, 612.0));
}

fn drop_on(f: &mut Fixture, client: &Client, from: Point<f64, Logical>, at: Point<f64, Logical>) {
    let element = StageWindow::Client(client.window.clone());
    let output = f.state().active_output();
    point_at(f, from);
    let start = GrabStartData {
        focus: None,
        button: BTN_LEFT,
        location: from,
    };
    let grab = f
        .state()
        .begin_move(&element, start, output, false)
        .unwrap();
    let pointer = f.state().seat.get_pointer().unwrap();
    pointer.set_grab(f.state(), grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    resize_to(f, at);
    release(f);
}

#[test]
fn a_window_dropped_on_a_tiled_window_takes_its_half_on_the_side_nearest_the_pointer() {
    let (mut f, a, b) = pair();
    drop_on(&mut f, &b, middle(&RIGHT), Point::from((250.0, 580.0)));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(
        rect(&mut f, &a),
        Rect::new(0.0, 0.0, 1012.0, 300.0),
        "its old cell reflowed first"
    );
    assert_eq!(rect(&mut f, &b), Rect::new(0.0, 312.0, 1012.0, 300.0));
    assert_eq!(partner(&mut f, &a), Some(b.element));
    assert_eq!(partner(&mut f, &b), Some(a.element));
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);

    let (mut f, a, b, c) = column_beside_b();
    drop_on(
        &mut f,
        &a,
        middle(&Rect::new(0.0, 0.0, 500.0, 300.0)),
        Point::from((980.0, 300.0)),
    );
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(rect(&mut f, &c), LEFT);
    assert_eq!(rect(&mut f, &b), Rect::new(512.0, 0.0, 244.0, 612.0));
    assert_eq!(rect(&mut f, &a), Rect::new(768.0, 0.0, 244.0, 612.0));
}

#[test]
fn a_drop_with_auto_tiling_off_or_over_no_window_keeps_the_old_behavior() {
    let (mut f, a, b) = pair();
    f.state().tiling.configure(false, 12.0, 0.0).unwrap();
    drop_on(&mut f, &b, middle(&RIGHT), Point::from((250.0, 580.0)));
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_ne!(rect(&mut f, &b), RIGHT);

    let (mut f, a, b) = pair();
    drop_on(&mut f, &b, middle(&RIGHT), Point::from((3000.0, 306.0)));
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME, "dragged out it leaves a hole");
}

fn reshape(f: &mut Fixture, to: Rect) {
    let base = f.state().annotations.revision;
    let patch = Patch {
        put: vec![frame(1, to)],
        remove: Vec::new(),
        order: None,
    };
    reply(f, Request::Patch { base, patch });
}

#[test]
fn replacing_every_item_is_no_reshape_even_when_a_frame_keeps_its_id() {
    let (mut f, a, b) = pair();
    reply(
        &mut f,
        Request::Set {
            items: vec![frame(1, Rect::new(0.0, 0.0, 2024.0, 612.0))],
        },
    );
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
}

#[test]
fn reshaping_a_frame_maps_its_tidy_layout_onto_the_new_inside_in_one_undo_step() {
    let (mut f, a, b) = pair();
    reshape(&mut f, Rect::new(0.0, 0.0, 2024.0, 612.0));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 1006.0, 612.0));
    assert_eq!(rect(&mut f, &b), Rect::new(1018.0, 0.0, 1006.0, 612.0));
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);

    let (mut f, a, b) = pair();
    f.state().annotations.select(vec![1]).unwrap();
    point_at(&mut f, Point::from((FRAME.x - 6.0, FRAME.y - 6.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    point_at(&mut f, Point::from((FRAME.x - 156.0, FRAME.y - 6.0)));
    point_at(&mut f, Point::from((FRAME.x - 306.0, FRAME.y - 6.0)));
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
    adopt(&mut f, &[&a, &b]);
    assert_eq!(
        rect(&mut f, &b),
        Rect::new(362.0, 0.0, 650.0, 612.0),
        "a corner drag does the same at its end"
    );
}

#[test]
fn a_reshape_that_breaks_a_minimum_size_leaves_the_windows_and_says_so() {
    let (mut f, a) = framed();
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "tallish", (400, 300), (100, 500), (0, 0));
    let tallish = found(&mut f, id, surface, "tallish");
    adopt(&mut f, &[&a, &tallish]);
    let (held, other) = (rect(&mut f, &a), rect(&mut f, &tallish));
    reshape(&mut f, Rect::new(0.0, 0.0, 1012.0, 400.0));
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), held);
    assert_eq!(rect(&mut f, &tallish), other);
    assert_eq!(
        notice(&mut f).as_deref(),
        Some("These windows do not fit in the frame")
    );
}

#[test]
fn a_drop_whose_half_breaks_a_minimum_size_changes_nothing_and_says_so() {
    let (mut f, a, b, c) = column_beside_b();
    let id = f.add_client();
    let off = off_frame(&mut f);
    point_at(&mut f, off);
    let surface = map_window_with_limits(&mut f, id, "wide", (400, 300), (450, 100), (0, 0));
    let wide = found(&mut f, id, surface, "wide");
    put(&mut f, &wide, Point::from((-3000.0, 0.0)));
    settle(&mut f);
    let start = view_middle(&mut f);
    drop_on(&mut f, &wide, start, Point::from((980.0, 300.0)));
    settle(&mut f);
    assert_eq!(asked(&mut f, &b), (500, 612));
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert_eq!(rect(&mut f, &a), Rect::new(0.0, 0.0, 500.0, 300.0));
    assert_eq!(rect(&mut f, &c), Rect::new(0.0, 312.0, 500.0, 300.0));
    assert_eq!(
        notice(&mut f).as_deref(),
        Some("These windows do not fit that way")
    );
    assert_eq!(partner(&mut f, &wide), None);
}

#[test]
fn reshaping_an_outer_frame_leaves_the_windows_of_a_frame_inside_it() {
    let (mut f, a, b) = pair();
    let outer = frame(2, Rect::new(-200.0, -200.0, 1412.0, 1012.0));
    let mut items = vec![frame(1, FRAME), outer];
    items[1].id = 2;
    reply(&mut f, Request::Set { items });
    let base = f.state().annotations.revision;
    let patch = Patch {
        put: vec![frame(2, Rect::new(-200.0, -200.0, 2412.0, 1012.0))],
        remove: Vec::new(),
        order: None,
    };
    reply(&mut f, Request::Patch { base, patch });
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
}

#[test]
fn pressing_the_same_slot_in_again_changes_nothing_and_records_nothing() {
    let (mut f, a, b) = pair();
    point_at(&mut f, middle(&RIGHT));
    let c = open(&mut f, "c");
    adopt(&mut f, &[&b, &c]);
    let before = [rect(&mut f, &a), rect(&mut f, &b), rect(&mut f, &c)];
    focus(&mut f, &b);
    f.state().move_to_snap_focused(&Direction::Right);
    adopt(&mut f, &[&a, &b, &c]);
    let after = [rect(&mut f, &a), rect(&mut f, &b), rect(&mut f, &c)];
    f.state().move_to_snap_focused(&Direction::Right);
    settle(&mut f);
    assert_eq!(asked(&mut f, &a), (after[0].w as i32, after[0].h as i32));
    assert_eq!(asked(&mut f, &c), (after[2].w as i32, after[2].h as i32));
    reply(&mut f, Request::LayoutUndo);
    adopt(&mut f, &[&a, &b, &c]);
    assert_eq!(
        [rect(&mut f, &a), rect(&mut f, &b), rect(&mut f, &c)],
        before,
        "the one step undone was the first press"
    );
    assert_eq!(
        reply(&mut f, Request::LayoutUndo)["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo"
    );
}

const TAB: Rect = Rect {
    x: 0.0,
    y: -30.0,
    w: 120.0,
    h: 26.0,
};
const KEY_LEFTALT: u32 = 56;

fn mark(id: u64, rect: Rect) -> Item {
    let mut item = frame(id, rect);
    item.shape = Shape::Rect {
        rect,
        fill: false,
        label: String::new(),
    };
    item
}

fn tabbed(f: &mut Fixture, inside: Vec<Item>) -> (UnixStream, BufReader<UnixStream>) {
    let mut titled = frame(1, FRAME);
    if let Shape::Frame { title, .. } = &mut titled.shape {
        *title = "work".into();
    }
    let items = std::iter::once(titled).chain(inside).collect();
    f.state().annotations.set(items).unwrap();
    f.state().annotations.label_rects.insert(1, TAB);
    let (server, client) = UnixStream::pair().unwrap();
    let mut events = BufReader::new(client);
    serve(&server, Request::Subscribe, f.state()).unwrap();
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    events.get_ref().set_nonblocking(true).unwrap();
    (server, events)
}

fn changed(events: &mut BufReader<UnixStream>) -> Vec<serde_json::Value> {
    let mut seen = Vec::new();
    let mut line = String::new();
    while events.read_line(&mut line).is_ok_and(|read| read > 0) {
        let event: serde_json::Value = serde_json::from_str(&line).unwrap();
        if let Some(changed) = event["Annotation"].get("changed") {
            seen.push(changed.clone());
        }
        line.clear();
    }
    seen
}

fn drag_tab(f: &mut Fixture, by: (f64, f64)) {
    drag_from(f, Point::from((TAB.x + 60.0, TAB.y + 13.0)), by);
}

fn drag_from(f: &mut Fixture, from: Point<f64, Logical>, by: (f64, f64)) {
    motion(f, from);
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(f, Point::from((from.x + by.0 / 2.0, from.y + by.1 / 2.0)));
    motion(f, Point::from((from.x + by.0, from.y + by.1)));
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
}

fn frame_rect(f: &mut Fixture, id: u64) -> Rect {
    f.state().annotations.item(id).unwrap().shape.bounds()
}

#[test]
fn dragging_a_frame_by_its_title_tab_carries_its_windows_and_marks_and_a_carry_back_restores_them()
{
    let (mut f, a, b) = pair();
    let inside = Rect::new(100.0, 100.0, 200.0, 100.0);
    let outside = Rect::new(2000.0, 100.0, 200.0, 100.0);
    let (_server, mut events) = tabbed(&mut f, vec![mark(2, inside), mark(3, outside)]);
    let partner = f.state().tiling.partner(a.element);
    drag_tab(&mut f, (200.0, 100.0));
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT.translate(200.0, 100.0));
    assert_eq!(rect(&mut f, &b), RIGHT.translate(200.0, 100.0));
    assert_eq!(f.state().tiling.partner(a.element), partner);
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(200.0, 100.0));
    assert_eq!(frame_rect(&mut f, 2), inside.translate(200.0, 100.0));
    assert_eq!(frame_rect(&mut f, 3), outside, "a mark outside stays");
    let seen = changed(&mut events);
    assert_eq!(seen.len(), 1, "{seen:?}");
    let carried: driftly_core::protocol::Carried =
        serde_json::from_value(seen[0]["carried"].clone()).unwrap();
    let mut windows = carried.ids();
    windows.sort_unstable();
    let mut both = vec![a.element, b.element];
    both.sort_unstable();
    assert_eq!(windows, both);
    assert_eq!(seen[0]["carried"]["by"], serde_json::json!([200.0, 100.0]));
    assert_eq!(seen[0]["changes"].as_array().unwrap().len(), 2);

    reply(
        &mut f,
        Request::Carry {
            carried: carried.reversed(),
        },
    );
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert_eq!(f.state().tiling.partner(a.element), partner);
    assert_eq!(
        reply(&mut f, Request::LayoutUndo)["Ok"]["Annotations"]["notice"]["text"],
        "Nothing to undo",
        "the board's undo owns the carry, not the layout's"
    );
}

#[test]
fn a_carried_fill_stays_filled_and_alt_moves_the_frame_alone() {
    let (mut f, a, _) = pair();
    fill(&mut f, &a);
    let (_server, mut events) = tabbed(&mut f, Vec::new());
    drag_tab(&mut f, (100.0, 0.0));
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), FRAME.translate(100.0, 0.0));
    assert!(maximized(&mut f, &a), "the fill survives the move");
    fill(&mut f, &a);
    assert_eq!(
        rect(&mut f, &a),
        LEFT.translate(100.0, 0.0),
        "and ends into its moved cell"
    );
    changed(&mut events);

    let tab = TAB.translate(100.0, 0.0);
    f.state().annotations.label_rects.insert(1, tab);
    key_press(&mut f, KEY_LEFTALT);
    motion(&mut f, Point::from((tab.x + 60.0, tab.y + 13.0)));
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((tab.x + 60.0, tab.y + 313.0)));
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
    key_release(&mut f, KEY_LEFTALT);
    settle(&mut f);
    assert_eq!(
        rect(&mut f, &a),
        LEFT.translate(100.0, 0.0),
        "Alt leaves the windows"
    );
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(100.0, 300.0));
    let seen = changed(&mut events);
    assert!(seen[0].get("carried").is_none(), "{seen:?}");
}

#[test]
fn dragging_a_frame_by_its_border_carries_its_windows_and_marks_like_the_tab() {
    let (mut f, a, b) = pair();
    let inside = Rect::new(100.0, 100.0, 200.0, 100.0);
    f.state()
        .annotations
        .set(vec![frame(1, FRAME), mark(2, inside)])
        .unwrap();
    let (server, client) = UnixStream::pair().unwrap();
    let mut events = BufReader::new(client);
    serve(&server, Request::Subscribe, f.state()).unwrap();
    let mut line = String::new();
    events.read_line(&mut line).unwrap();
    events.get_ref().set_nonblocking(true).unwrap();
    drag_from(&mut f, Point::from((506.0, 0.0)), (200.0, 100.0));
    settle(&mut f);
    assert_eq!(rect(&mut f, &a), LEFT.translate(200.0, 100.0));
    assert_eq!(rect(&mut f, &b), RIGHT.translate(200.0, 100.0));
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(200.0, 100.0));
    assert_eq!(frame_rect(&mut f, 2), inside.translate(200.0, 100.0));
    let seen = changed(&mut events);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["carried"]["by"], serde_json::json!([200.0, 100.0]));
}

fn alt_drag(f: &mut Fixture, from: Point<f64, Logical>, by: (f64, f64)) {
    let mouse = FakeDevice::mouse();
    key_press(f, KEY_LEFTALT);
    pointer_to(f, &mouse, from);
    input_backend::press(f, &mouse, BTN_LEFT);
    pointer_to(
        f,
        &mouse,
        Point::from((from.x + by.0 / 2.0, from.y + by.1 / 2.0)),
    );
    pointer_to(f, &mouse, Point::from((from.x + by.0, from.y + by.1)));
    input_backend::release(f, &mouse, BTN_LEFT);
    key_release(f, KEY_LEFTALT);
    settle(f);
}

#[test]
fn alt_on_a_frames_tab_or_border_moves_the_frame_alone_even_over_a_window() {
    let (mut f, a, _) = pair();
    let over = open(&mut f, "over");
    put(&mut f, &over, Point::from((-300.0, -200.0)));
    settle(&mut f);
    let (_server, mut events) = tabbed(&mut f, Vec::new());
    let tab = Point::from((TAB.x + 60.0, TAB.y + 13.0));
    assert!(rect(&mut f, &over).contains([tab.x, tab.y]));
    let (at_a, at_over) = (rect(&mut f, &a), rect(&mut f, &over));
    alt_drag(&mut f, tab, (0.0, 100.0));
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(0.0, 100.0));
    assert_eq!(
        rect(&mut f, &over),
        at_over,
        "the window under the tab stays"
    );
    assert_eq!(rect(&mut f, &a), at_a, "the windows inside stay");
    assert!(changed(&mut events)[0].get("carried").is_none());

    let border = Point::from((250.0, 100.0));
    assert!(at_a.contains([border.x, border.y]));
    alt_drag(&mut f, border, (0.0, 100.0));
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(0.0, 200.0));
    assert_eq!(rect(&mut f, &a), at_a, "the window under the border stays");

    alt_drag(&mut f, Point::from((250.0, 50.0)), (100.0, 0.0));
    assert!(
        rect(&mut f, &a).x >= at_a.x + 100.0,
        "away from a frame's border Alt+drag still moves the window"
    );
    assert_eq!(frame_rect(&mut f, 1), FRAME.translate(0.0, 200.0));
}

#[test]
fn windows_follow_the_tab_while_it_is_dragged_and_go_back_if_the_drag_is_dropped() {
    let (mut f, a, b) = pair();
    let (_server, mut events) = tabbed(&mut f, Vec::new());
    let from = Point::from((TAB.x + 60.0, TAB.y + 13.0));
    motion(&mut f, from);
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((from.x + 25.4, from.y)));
    motion(&mut f, Point::from((from.x + 50.4, from.y + 10.0)));
    assert_eq!(rect(&mut f, &a), LEFT.translate(50.0, 10.0));
    assert_eq!(rect(&mut f, &b), RIGHT.translate(50.0, 10.0));
    let pointer = f.state().seat.get_pointer().unwrap();
    pointer.unset_grab(
        f.state(),
        SERIAL_COUNTER.next_serial(),
        InputTime::from_millis(0),
    );
    assert_eq!(rect(&mut f, &a), LEFT);
    assert_eq!(rect(&mut f, &b), RIGHT);
    assert_eq!(frame_rect(&mut f, 1), FRAME);
    assert!(changed(&mut events).is_empty());
}

#[test]
fn a_window_still_opening_when_its_frame_is_carried_opens_in_the_carried_half() {
    let (mut f, a) = framed();
    let (id, surface) = begin(&mut f, "b");
    let (_server, _events) = tabbed(&mut f, Vec::new());
    drag_tab(&mut f, (100.0, 0.0));
    adopt_last_configure(&mut f, id, &surface);
    let b = found(&mut f, id, surface, "b");
    adopt(&mut f, &[&a, &b]);
    assert_eq!(rect(&mut f, &a), LEFT.translate(100.0, 0.0));
    assert_eq!(rect(&mut f, &b), RIGHT.translate(100.0, 0.0));
}

#[test]
fn a_window_that_goes_fullscreen_or_fit_during_a_tab_drag_is_left_where_it_went() {
    let (mut f, a) = framed();
    let id = f.add_client();
    map_window_with_limits(&mut f, id, "fixed", (300, 200), (300, 200), (300, 200));
    let fixed = window_by_app_id(&mut f, "fixed").unwrap();
    f.state().map_window(
        StageWindow::Client(fixed.clone()),
        CanvasLoc::rounded(Point::from((600.0, 300.0))),
        false,
    );
    let (_server, _events) = tabbed(&mut f, Vec::new());
    assert!(
        f.state()
            .tile_inside(&FRAME)
            .iter()
            .any(|window| window.id == f.state().stage.id_of(&fixed).unwrap().0),
        "the never-tiled window is carried too"
    );
    let from = Point::from((TAB.x + 60.0, TAB.y + 13.0));
    motion(&mut f, from);
    assert!(
        f.state()
            .annotation_button(BTN_LEFT, ButtonState::Pressed, InputTime::from_millis(0))
    );
    motion(&mut f, Point::from((from.x + 50.0, from.y)));
    let output = f.state().active_output().unwrap();
    f.state().enter_fullscreen(&a.window, Some(output));
    f.state().toggle_fit_window(&fixed);
    assert!(f.state().stage.is_fit(&fixed));
    let placed = |f: &mut Fixture, window: &Window| f.state().stage.position_of(window).unwrap();
    let (full, fit) = (placed(&mut f, &a.window), placed(&mut f, &fixed));
    motion(&mut f, Point::from((from.x + 100.0, from.y)));
    assert!(f.state().annotation_button(
        BTN_LEFT,
        ButtonState::Released,
        InputTime::from_millis(0)
    ));
    assert_eq!(
        placed(&mut f, &a.window),
        full,
        "a fullscreen window stays put"
    );
    assert_eq!(placed(&mut f, &fixed), fit, "a fit window stays fit");
}

#[test]
fn a_carry_back_leaves_a_window_that_was_moved_since() {
    let (mut f, a, b) = pair();
    let (_server, mut events) = tabbed(&mut f, Vec::new());
    drag_tab(&mut f, (200.0, 100.0));
    settle(&mut f);
    let seen = changed(&mut events);
    let carried: driftly_core::protocol::Carried =
        serde_json::from_value(seen[0]["carried"].clone()).unwrap();
    let moved = Point::from((3000.0, 3000.0));
    put(&mut f, &a, moved);
    let at_a = f.state().stage.position_of(&a.window).unwrap();
    reply(
        &mut f,
        Request::Carry {
            carried: carried.reversed(),
        },
    );
    settle(&mut f);
    assert_eq!(
        f.state().stage.position_of(&a.window).unwrap(),
        at_a,
        "a window moved since the carry stays where it was put"
    );
    assert_eq!(rect(&mut f, &b), RIGHT);
}

#[test]
fn a_carry_with_a_shift_out_of_range_is_refused() {
    let (mut f, a, _) = pair();
    fill(&mut f, &a);
    let at = f.state().stage.position_of(&a.window).unwrap();
    let carried = driftly_core::protocol::Carried {
        windows: vec![driftly_core::protocol::CarriedWindow {
            id: a.element,
            at: [at.x(), at.y()],
        }],
        by: [3.0e9, 0.0],
    };
    let answer = reply(&mut f, Request::Carry { carried });
    assert_eq!(answer["Err"], "the shift is out of range");
    assert_eq!(f.state().stage.position_of(&a.window).unwrap(), at);
}

fn loose(f: &mut Fixture, app_id: &str) -> Client {
    let client = open(f, app_id);
    settle(f);
    focus(f, &client);
    client
}

fn lock(f: &mut Fixture, client: &Client, lock: Option<SizeLock>) {
    focus(f, client);
    let answer = f.state().driftly_window_lock(true, lock).unwrap();
    assert_eq!(
        answer,
        Response::WindowLock {
            window: client.element,
            lock
        }
    );
}

fn content(f: &mut Fixture, client: &Client) -> (i32, i32) {
    let size = client.window.geometry().size;
    let asked = last_configured(f, client.id, &client.surface);
    assert!(
        asked == (0, 0) || asked == (size.w, size.h),
        "the client took the size it was asked"
    );
    (size.w, size.h)
}

#[test]
fn window_size_gives_the_content_that_size_at_zoom_one_in_the_middle_of_the_view() {
    let mut f = Fixture::with_config(config(
        r#"
[decorations]
border_width = 4

[[window_rules]]
app_id = "ssd"
decoration = "server"
"#,
    ));
    f.add_output(1, (1920, 1080));
    for app_id in ["csd", "ssd"] {
        let client = loose(&mut f, app_id);
        let bar = f.state().window_ssd_bar(&client.window);
        assert_eq!(bar, if app_id == "ssd" { 25 } else { 0 });
        f.state().set_zoom(0.5);
        let answer = f.state().driftly_window_size(1280, 720).unwrap();
        assert_eq!(
            answer,
            Response::WindowSize {
                window: client.element,
                size: [1280, 720]
            }
        );
        adopt(&mut f, &[&client]);
        assert_eq!(content(&mut f, &client), (1280, 720), "{app_id}");
        assert_eq!(f.state().zoom(), 1.0, "{app_id}");
        let shown = middle(&rect(&mut f, &client));
        let view = view_middle(&mut f);
        assert!(
            (shown.x - view.x).abs() <= 1.0 && (shown.y - view.y).abs() <= 1.0,
            "{app_id}: the window sits in the middle of the view, {shown:?} against {view:?}"
        );
    }
}

#[test]
fn a_size_lock_refuses_every_compositor_resize_and_says_so() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let a = loose(&mut f, "a");
    lock(&mut f, &a, Some(SizeLock::Size));
    let before = content(&mut f, &a);
    let framed = rect(&mut f, &a);
    let refused = |f: &mut Fixture, what: &str| {
        assert_eq!(notice(f).as_deref(), Some("Size locked"), "{what}");
        f.state().annotation_notice_clear();
        settle(f);
        let asked = f
            .state()
            .requested_element_size(&StageWindow::Client(a.window.clone()));
        assert_eq!((asked.w, asked.h), before, "{what}");
        assert_eq!(content(f, &a), before, "{what}");
        assert_eq!(rect(f, &a), framed, "{what}");
    };

    let bigger = Msg::Resize {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((900, 700)),
    };
    assert!(dispatch(bigger, f.state()).is_ok());
    refused(&mut f, "msg resize");
    f.state().step_resize_focused(&Direction::Right, 100);
    refused(&mut f, "grow");
    f.state().toggle_fit_window(&a.window);
    assert!(!f.state().stage.is_fit(&a.window));
    refused(&mut f, "fit");
    f.state().toggle_fill_window(&a.window);
    assert!(!f.state().stage.is_fill(&a.window));
    refused(&mut f, "fill");
    resize_by(&mut f, &a, ResizeEdge::BottomRight, (100.0, 100.0));
    f.double_roundtrip(a.id);
    f.client(a.id).window(&a.surface).ack_last_and_commit();
    f.double_roundtrip(a.id);
    refused(&mut f, "border drag");
    assert_eq!(
        f.state().driftly_window_size(1280, 720).unwrap(),
        Response::Notice {
            text: "Size locked".into()
        }
    );
    refused(&mut f, "window size");

    assert_eq!(
        f.state().driftly_window_lock(false, None).unwrap(),
        Response::WindowLock {
            window: a.element,
            lock: Some(SizeLock::Size)
        },
        "no argument reads the lock"
    );
    lock(&mut f, &a, None);
    f.state().step_resize_focused(&Direction::Right, 100);
    adopt(&mut f, &[&a]);
    assert_eq!(content(&mut f, &a), (before.0 + 100, before.1));
    assert_eq!(notice(&mut f), None);
}

#[test]
fn a_ratio_lock_keeps_the_shape_through_key_message_and_hand_resizes() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let a = loose(&mut f, "a");
    assert_eq!(content(&mut f, &a), (400, 300));
    lock(&mut f, &a, Some(SizeLock::Ratio));

    f.state().step_resize_focused(&Direction::Right, 100);
    adopt(&mut f, &[&a]);
    assert_eq!(content(&mut f, &a), (500, 375), "a key step keeps 4:3");

    let chrome = f.state().element_chrome(&a.window);
    let wide = chrome.frame_size((800, 375).into());
    let resize = Msg::Resize {
        window: Some(WindowSelector::Id(a.element)),
        to: Some((wide.w, wide.h)),
    };
    assert!(dispatch(resize, f.state()).is_ok());
    adopt(&mut f, &[&a]);
    assert_eq!(content(&mut f, &a), (800, 600), "msg resize keeps 4:3");

    resize_by(&mut f, &a, ResizeEdge::Right, (-200.0, 0.0));
    f.double_roundtrip(a.id);
    adopt_last_configure(&mut f, a.id, &a.surface);
    settle(&mut f);
    assert_eq!(content(&mut f, &a), (600, 450), "a border drag keeps 4:3");

    f.state().toggle_fit_window(&a.window);
    assert!(!f.state().stage.is_fit(&a.window));
    assert_eq!(notice(&mut f).as_deref(), Some("Ratio locked"));
}

#[test]
fn a_locked_window_leaves_its_layout_in_place_and_tiling_passes_it_by() {
    let (mut f, a, b) = pair();
    lock(&mut f, &a, Some(SizeLock::Size));
    assert_eq!(partner(&mut f, &b), None);
    assert_eq!(rect(&mut f, &a), LEFT, "it stays loose where it was");
    assert_eq!(rect(&mut f, &b), RIGHT);

    resize_by(&mut f, &b, ResizeEdge::Left, (-100.0, 0.0));
    adopt(&mut f, &[&b]);
    assert_eq!(rect(&mut f, &a), LEFT, "it is no neighbor of a shared edge");

    let gridded = f.state().tile_grid(1).unwrap();
    assert_eq!(
        gridded,
        Response::Gridded {
            windows: vec![b.element],
            columns: 1
        },
        "frame tile skips it"
    );
    assert_eq!(rect(&mut f, &a), LEFT);
}

#[test]
fn locking_a_filled_tiled_window_gives_its_cell_back_first() {
    let (mut f, a, b) = pair();
    fill(&mut f, &a);
    assert_eq!(rect(&mut f, &a), FRAME);
    lock(&mut f, &a, Some(SizeLock::Ratio));
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), LEFT);
    assert!(!maximized(&mut f, &a));
    assert_eq!(rect(&mut f, &b), RIGHT);
}

#[test]
fn window_size_answers_the_size_a_capped_client_allows() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let id = f.add_client();
    let surface = map_window_with_limits(&mut f, id, "capped", (400, 300), (0, 0), (800, 600));
    let capped = found(&mut f, id, surface, "capped");
    focus(&mut f, &capped);
    assert_eq!(
        f.state().driftly_window_size(1280, 720).unwrap(),
        Response::WindowSize {
            window: capped.element,
            size: [800, 600]
        }
    );
}
