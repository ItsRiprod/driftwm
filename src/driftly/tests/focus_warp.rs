use driftwm::config::{Action, BTN_LEFT, Direction};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use crate::state::{StageWindow, output_state};

use super::client::ClientId;
use super::input_backend::{
    FakeDevice, click, pointer_relative_motion, pointer_to, pointer_to_screen,
};
use super::{
    Fixture, MAX_TICKS, TICK, config, keyboard_focus, map_window, map_window_with_limits,
    server_surface, settle, window_by_app_id,
};

const WARP: &str = "focus_warps_pointer = true\n";

fn window_at(f: &mut Fixture, id: ClientId, app_id: &str, pos: (i32, i32)) -> Window {
    map_window(f, id, app_id, (300, 200));
    let window = window_by_app_id(f, app_id).unwrap();
    f.state()
        .map_window(StageWindow::Client(window.clone()), Point::from(pos), false);
    window
}

fn origin_view(f: &mut Fixture) {
    f.state().with_output_state(|os| {
        os.camera = Point::from((0.0, 0.0));
        os.camera_target = None;
        os.zoom = 1.0;
        os.zoom_target = None;
        os.zoom_animation_anchor = None;
    });
}

fn focus(f: &mut Fixture, window: &Window) {
    let serial = SERIAL_COUNTER.next_serial();
    f.state().raise_and_focus(window, serial);
    f.pump(1);
}

fn cursor(f: &mut Fixture) -> Point<f64, Logical> {
    f.state().seat.get_pointer().unwrap().current_location()
}

fn frame_center(f: &mut Fixture, window: &Window) -> Point<f64, Logical> {
    let rect = f
        .state()
        .visual_frame_rect(&StageWindow::Client(window.clone()))
        .unwrap();
    Point::from((
        (rect.x_low + rect.x_high) / 2.0,
        (rect.y_low + rect.y_high) / 2.0,
    ))
}

fn assert_cursor_at(f: &mut Fixture, expected: Point<f64, Logical>, why: &str) {
    let actual = cursor(f);
    assert!(
        (actual.x - expected.x).abs() < 0.5 && (actual.y - expected.y).abs() < 0.5,
        "{why}: cursor at {actual:?}, expected {expected:?}"
    );
}

fn row_of_two(f: &mut Fixture, b_pos: (i32, i32)) -> (Window, Window) {
    let id = f.add_client();
    let a = window_at(f, id, "a", (100, 400));
    let b = window_at(f, id, "b", b_pos);
    origin_view(f);
    focus(f, &a);
    (a, b)
}

#[test]
fn focus_nearest_warps_the_pointer_to_the_window_it_focuses() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (_a, b) = row_of_two(&mut f, (700, 400));
    pointer_to(&mut f, &FakeDevice::mouse(), Point::from((150.0, 450.0)));

    f.state()
        .execute_action(&Action::FocusNearest(Direction::Right));
    f.pump(1);

    let center = frame_center(&mut f, &b);
    assert_cursor_at(&mut f, center, "focus-nearest moved the cursor onto b");
}

#[test]
fn nothing_warps_with_the_option_off() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (_a, b) = row_of_two(&mut f, (700, 400));
    let rest = Point::from((150.0, 450.0));
    pointer_to(&mut f, &FakeDevice::mouse(), rest);

    f.state()
        .execute_action(&Action::FocusNearest(Direction::Right));
    f.pump(1);

    assert_eq!(f.state().focused_window(), Some(b));
    assert_cursor_at(&mut f, rest, "focus_warps_pointer defaults off");
}

#[test]
fn a_cursor_already_on_the_target_stays_put() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (_a, b) = row_of_two(&mut f, (700, 400));
    let rest = Point::from((710.0, 410.0));
    pointer_to(&mut f, &FakeDevice::mouse(), rest);

    f.state()
        .execute_action(&Action::FocusNearest(Direction::Right));
    f.pump(1);

    assert_eq!(f.state().focused_window(), Some(b));
    assert_cursor_at(&mut f, rest, "the cursor was already inside b");
}

#[test]
fn the_cursor_lands_on_the_window_where_the_camera_parks_it() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (_a, b) = row_of_two(&mut f, (3000, 400));
    pointer_to(&mut f, &FakeDevice::mouse(), Point::from((150.0, 450.0)));

    f.state()
        .execute_action(&Action::CenterNearest(Direction::Right));
    f.pump(1);
    assert!(
        f.state().camera_target().is_some() || f.state().zoom_target().is_some(),
        "test setup bug: center-nearest must fly the camera to b"
    );
    settle(&mut f);

    let center = frame_center(&mut f, &b);
    assert_cursor_at(&mut f, center, "the cursor rode the flight onto b");
}

#[test]
fn a_new_window_pulls_the_cursor_onto_it() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let id = f.add_client();
    map_window(&mut f, id, "a", (300, 200));
    settle(&mut f);
    pointer_to_screen(&mut f, &FakeDevice::mouse(), Point::from((20.0, 20.0)));

    map_window(&mut f, id, "b", (400, 300));
    settle(&mut f);

    let b = window_by_app_id(&mut f, "b").unwrap();
    assert_eq!(keyboard_focus(&mut f), Some(server_surface(&b)));
    let center = frame_center(&mut f, &b);
    assert_cursor_at(&mut f, center, "the new window took focus and the cursor");
}

#[test]
fn an_ipc_move_of_the_focused_window_takes_the_cursor_along() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (a, _b) = row_of_two(&mut f, (700, 400));
    pointer_to(&mut f, &FakeDevice::mouse(), Point::from((150.0, 450.0)));
    let moved = |app_id: &str, to| crate::ipc::protocol::Request::Move {
        window: Some(crate::ipc::protocol::WindowSelector::AppId(app_id.into())),
        to: Some(to),
    };

    crate::ipc::dispatch(moved("b", (900, -300)), f.state()).unwrap();
    f.pump(1);
    assert_cursor_at(
        &mut f,
        Point::from((150.0, 450.0)),
        "moving a window that is not focused leaves the cursor",
    );

    crate::ipc::dispatch(moved("a", (1200, -700)), f.state()).unwrap();
    f.pump(1);
    let center = frame_center(&mut f, &a);
    assert_cursor_at(&mut f, center, "the cursor followed the focused window");
}

#[test]
fn hover_focus_never_warps() {
    let mut f = Fixture::with_config(config(&format!("{WARP}focus_follows_mouse = true\n")));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (_a, b) = row_of_two(&mut f, (700, 400));
    let rest = Point::from((710.0, 410.0));

    pointer_to(&mut f, &FakeDevice::mouse(), rest);
    f.pump(1);

    assert_eq!(keyboard_focus(&mut f), Some(server_surface(&b)));
    assert_cursor_at(&mut f, rest, "hover focus is the pointer's own doing");
}

#[test]
fn a_click_redirected_to_a_modal_dialog_never_warps() {
    let mut f = Fixture::with_config(config(WARP));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let id = f.add_client();
    let p_surface = map_window(&mut f, id, "parent", (600, 400));
    let parent = window_by_app_id(&mut f, "parent").unwrap();
    let p_toplevel = f.client(id).window(&p_surface).xdg_toplevel.clone();

    let child = f.client(id).create_window();
    let d_surface = child.surface.clone();
    child.set_app_id("dialog");
    child.set_parent(Some(&p_toplevel));
    child.commit();
    f.roundtrip(id);
    let child = f.client(id).window(&d_surface);
    child.set_size(300, 200);
    child.attach_new_buffer();
    child.ack_last_and_commit();
    f.double_roundtrip(id);
    let d_toplevel = f.client(id).window(&d_surface).xdg_toplevel.clone();
    let xdg_dialog = f.client(id).get_dialog(&d_toplevel);
    let dialog = window_by_app_id(&mut f, "dialog").unwrap();

    let other = window_at(&mut f, id, "other", (1200, 700));
    for (window, pos) in [(&parent, (100, 300)), (&dialog, (1200, 300))] {
        f.state()
            .map_window(StageWindow::Client(window.clone()), Point::from(pos), false);
    }
    origin_view(&mut f);
    xdg_dialog.set_modal();
    f.double_roundtrip(id);
    focus(&mut f, &other);

    let at = Point::from((150.0, 350.0));
    click(&mut f, &FakeDevice::mouse(), at, BTN_LEFT);
    f.pump(1);

    assert_eq!(keyboard_focus(&mut f), Some(server_surface(&dialog)));
    assert_cursor_at(&mut f, at, "a click focuses without moving the cursor");
}

#[test]
fn warped_focus_survives_sloppy_focus_through_the_flight() {
    let mut f = Fixture::with_config(config(&format!("{WARP}focus_follows_mouse = true\n")));
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let (a, b) = row_of_two(&mut f, (3000, 400));
    let mouse = FakeDevice::mouse();
    pointer_to(&mut f, &mouse, Point::from((150.0, 450.0)));
    assert_eq!(keyboard_focus(&mut f), Some(server_surface(&a)));

    f.state()
        .execute_action(&Action::CenterNearest(Direction::Right));
    f.pump(1);
    for _ in 0..MAX_TICKS {
        if f.state().camera_target().is_none() && f.state().zoom_target().is_none() {
            break;
        }
        f.state().apply_zoom_animation(TICK);
        f.state().apply_camera_animation(TICK);
        f.state().refresh_pointer_focus();
        assert_eq!(
            keyboard_focus(&mut f),
            Some(server_surface(&b)),
            "nothing the cursor crosses mid-flight takes the keyboard"
        );
    }
    pointer_relative_motion(&mut f, &mouse, Point::from((1.0, 1.0)));
    f.pump(1);

    assert_eq!(
        keyboard_focus(&mut f),
        Some(server_surface(&b)),
        "the cursor sits on the focused window, so hover agrees with it"
    );
}

#[test]
fn only_focus_the_user_asked_for_takes_the_cursor_to_another_output() {
    let mut f = Fixture::with_config(config(WARP));
    let out1 = f.add_output(1, (1920, 1080));
    let out2 = f.add_output(2, (1920, 1080));
    f.skip_baseline_check();
    let id = f.add_client();
    let a = window_at(&mut f, id, "a", (100, 400));
    let b = window_at(&mut f, id, "b", (5500, 400));
    for (output, x) in [(&out1, 0.0), (&out2, 5000.0)] {
        let mut os = output_state(output);
        os.camera = Point::from((x, 0.0));
        os.camera_target = None;
        os.zoom = 1.0;
        os.zoom_target = None;
        os.zoom_animation_anchor = None;
    }
    f.state().focused_output = Some(out1.clone());
    focus(&mut f, &a);
    assert_eq!(f.state().focused_output, Some(out1.clone()));

    let before = cursor(&mut f);

    focus(&mut f, &b);
    assert_eq!(f.state().focused_output, Some(out1));
    assert_cursor_at(
        &mut f,
        before,
        "focus the user did not ask for keeps the cursor on its output",
    );

    focus(&mut f, &a);
    f.state().focus_warp_crosses = true;
    focus(&mut f, &b);

    assert_eq!(f.state().focused_output, Some(out2));
    let center = frame_center(&mut f, &b);
    assert_cursor_at(&mut f, center, "the cursor crossed onto b's output");
}

#[test]
fn ipc_window_info_flags_dialogs() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let id = f.add_client();
    let p_surface = map_window(&mut f, id, "parent", (600, 400));
    let p_toplevel = f.client(id).window(&p_surface).xdg_toplevel.clone();

    let child = f.client(id).create_window();
    let c_surface = child.surface.clone();
    child.set_app_id("child");
    child.set_parent(Some(&p_toplevel));
    child.commit();
    f.roundtrip(id);
    let child = f.client(id).window(&c_surface);
    child.set_size(300, 200);
    child.attach_new_buffer();
    child.ack_last_and_commit();
    f.double_roundtrip(id);

    map_window_with_limits(&mut f, id, "fixed", (400, 300), (400, 300), (400, 300));
    map_window_with_limits(&mut f, id, "bounded", (400, 300), (200, 100), (800, 600));
    map_window_with_limits(&mut f, id, "min-only", (400, 300), (400, 300), (0, 0));

    let inventory = f.state().window_inventory();
    let is_dialog = |app_id: &str| {
        inventory
            .iter()
            .find(|w| w.app_id == app_id)
            .unwrap_or_else(|| panic!("{app_id} in the inventory"))
            .is_dialog
    };
    assert!(!is_dialog("parent"), "a plain toplevel tiles");
    assert!(is_dialog("child"), "a parented toplevel floats");
    assert!(is_dialog("fixed"), "min == max is a fixed-size window");
    assert!(!is_dialog("bounded"), "a resizable range tiles");
    assert!(!is_dialog("min-only"), "an unset max is not a fixed size");
}
