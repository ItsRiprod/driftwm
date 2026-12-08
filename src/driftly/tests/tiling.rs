use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;

use driftly_core::model::{Color, Item, Layer, Rect, Shape, Style};
use driftly_core::protocol::{Request, Response};
use driftly_core::tiling::Direction;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point};
use wayland_client::protocol::wl_surface::WlSurface as ClientSurface;

use crate::driftly::annotations::ipc::serve;
use crate::state::StageWindow;

use super::client::ClientId;
use super::input_backend::{FakeDevice, pointer_to};
use super::{
    Fixture, adopt_last_configure, config, last_configured, map_window, map_window_with_limits,
    settle, tick_until_settled, window_by_app_id,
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
            around: Vec::new(),
            pad: 0.0,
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
    Rect::new(
        f64::from(at.x),
        f64::from(at.y),
        f64::from(size.w),
        f64::from(size.h),
    )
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
        at.to_i32_round(),
        false,
    );
}

fn framed() -> (Fixture, Client) {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.state().tiling.configure(true, 12.0, 0.0).unwrap();
    f.state().annotations.set(vec![frame(1, FRAME)]).unwrap();
    let id = f.add_client();
    let surface = map_window(&mut f, id, "a", (400, 300));
    let a = found(&mut f, id, surface, "a");
    f.state().tile_send(a.element, 1).unwrap();
    f.state().tile_grid(1).unwrap();
    adopt(&mut f, &[&a]);
    assert_eq!(rect(&mut f, &a), FRAME, "one window fills its frame");
    point_at(&mut f, middle(&FRAME));
    (f, a)
}

fn pair() -> (Fixture, Client, Client) {
    let (mut f, a) = framed();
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
    let view = view_middle(&mut f);
    let off = [
        (-900.0, -500.0),
        (900.0, -500.0),
        (-900.0, 500.0),
        (900.0, 500.0),
    ]
    .map(|(dx, dy)| Point::from((view.x + dx, view.y + dy)))
    .into_iter()
    .find(|at| !FRAME.contains([at.x, at.y]))
    .unwrap();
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
fn a_window_opened_in_an_empty_part_of_a_frame_stays_inside_it() {
    let mut f = cursor_mode();
    let view = view_middle(&mut f);
    let big = Rect::new(view.x - 700.0, view.y - 400.0, 1400.0, 800.0);
    f.state().annotations.set(vec![frame(1, big)]).unwrap();
    let a = open(&mut f, "a");
    put(&mut f, &a, Point::from((big.x + 20.0, big.y + 20.0)));
    point_at(&mut f, Point::from((big.right() - 100.0, view.y)));
    let b = open(&mut f, "b");
    assert_eq!(
        rect(&mut f, &b),
        Rect::new(big.right() - 400.0, view.y - 150.0, 400.0, 300.0),
        "pulled in from the frame's edge rather than hanging over it"
    );
}

#[test]
fn a_window_too_big_for_the_frame_under_the_pointer_opens_in_the_view() {
    let mut f = cursor_mode();
    let view = view_middle(&mut f);
    let small = Rect::new(view.x - 150.0, view.y - 100.0, 300.0, 200.0);
    f.state().annotations.set(vec![frame(1, small)]).unwrap();
    point_at(&mut f, view);
    let b = open(&mut f, "b");
    assert_eq!(
        rect(&mut f, &b),
        Rect::new(view.x - 200.0, view.y - 150.0, 400.0, 300.0)
    );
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
fn a_shove_swaps_the_halves_and_a_grid_makes_room_for_a_third() {
    let (mut f, a, b) = pair();
    let shoved = f.state().tile_shove(a.element, Direction::Right).unwrap();
    adopt(&mut f, &[&a, &b]);
    assert_eq!(
        shoved,
        Response::Shoved {
            rect: RIGHT,
            others: vec![b.element],
        }
    );
    assert_eq!(rect(&mut f, &a), RIGHT);
    assert_eq!(rect(&mut f, &b), LEFT);

    f.state().tiling.configure(false, 12.0, 0.0).unwrap();
    let c = open(&mut f, "c");
    f.state().map_window(
        StageWindow::Client(c.window.clone()),
        (300, 300).into(),
        false,
    );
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
