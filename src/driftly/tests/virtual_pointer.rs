use driftwm::canvas::{CanvasPos, canvas_to_screen};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Logical, Point, Transform};
use wayland_client::protocol::wl_pointer;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use crate::state::{StageWindow, output_state};

use super::client::ClientId;
use super::{Fixture, map_window, pointer_focus, server_surface, window_by_app_id};

const BTN_LEFT: u32 = 0x110;

fn cursor_on(f: &mut Fixture, output: &Output) -> Point<f64, Logical> {
    let canvas = f.state().seat.get_pointer().unwrap().current_location();
    let os = output_state(output);
    canvas_to_screen(CanvasPos(canvas), os.camera, os.zoom).0
}

fn window_at_origin_view(f: &mut Fixture, id: ClientId) -> Window {
    map_window(f, id, "app", (400, 300));
    let window = window_by_app_id(f, "app").unwrap();
    f.state().map_window(
        StageWindow::Client(window.clone()),
        Point::from((200, 100)),
        false,
    );
    f.state().with_output_state(|os| {
        os.camera = Point::from((0.0, 0.0));
        os.camera_target = None;
        os.zoom = 1.0;
        os.zoom_target = None;
        os.zoom_animation_anchor = None;
    });
    f.pump(1);
    window
}

fn pointer_over_window(
    f: &mut Fixture,
    a: ClientId,
    b: ClientId,
) -> (Window, ZwlrVirtualPointerV1) {
    let window = window_at_origin_view(f, a);
    f.double_roundtrip(b);
    let output = f.client(b).output("HEADLESS-1");
    let vp = f.client(b).create_virtual_pointer(Some(&output));
    vp.motion_absolute(1, 400, 250, 1920, 1080);
    vp.frame();
    f.roundtrip(b);
    f.double_roundtrip(a);
    f.client(a).state.pointer_buttons.clear();
    f.client(a).state.pointer_axes.clear();
    f.client(a).state.pointer_axes_h.clear();
    (window, vp)
}

#[test]
fn absolute_motion_of_a_pointer_made_for_an_output_spans_that_output() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let second = f.add_output(2, (1280, 720));
    let id = f.add_client();
    f.double_roundtrip(id);

    let output = f.client(id).output("HEADLESS-2");
    let vp = f.client(id).create_virtual_pointer(Some(&output));
    vp.motion_absolute(1, 1280, 720, 2560, 1440);
    vp.frame();
    f.roundtrip(id);

    assert_eq!(f.state().focused_output.as_ref(), Some(&second));
    assert_eq!(cursor_on(&mut f, &second), Point::from((640.0, 360.0)));
}

#[test]
fn absolute_motion_arrives_in_the_orientation_the_output_advertises() {
    let mut f = Fixture::new();
    let output = f.add_output(1, (1920, 1080));
    output.change_current_state(None, Some(Transform::Flipped180), None, None);
    let id = f.add_client();
    f.double_roundtrip(id);

    let wl_output = f.client(id).output("HEADLESS-1");
    let vp = f.client(id).create_virtual_pointer(Some(&wl_output));
    vp.motion_absolute(1, 480, 270, 1920, 1080);
    vp.frame();
    f.roundtrip(id);

    assert_eq!(cursor_on(&mut f, &output), Point::from((480.0, 810.0)));
}

#[test]
fn absolute_motion_of_a_pointer_without_an_output_spans_the_whole_layout() {
    let mut f = Fixture::new();
    let first = f.add_output(1, (1920, 1080));
    let second = f.add_output(2, (1280, 720));
    let id = f.add_client();
    f.double_roundtrip(id);

    let a = output_state(&first).layout_position;
    let b = output_state(&second).layout_position;
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + 1920).max(b.x + 1280);
    let bottom = (a.y + 1080).max(b.y + 720);
    let x = b.x + 100 - left;
    let y = b.y + 50 - top;

    let vp = f.client(id).create_virtual_pointer(None);
    vp.motion_absolute(
        1,
        x as u32,
        y as u32,
        (right - left) as u32,
        (bottom - top) as u32,
    );
    vp.frame();
    f.roundtrip(id);

    assert_eq!(f.state().focused_output.as_ref(), Some(&second));
    assert_eq!(cursor_on(&mut f, &second), Point::from((100.0, 50.0)));
}

#[test]
fn a_virtual_click_reaches_the_window_under_the_pointer() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let a = f.add_client();
    let b = f.add_client();
    let (window, vp) = pointer_over_window(&mut f, a, b);

    assert_eq!(pointer_focus(&mut f), Some(server_surface(&window)));

    vp.button(2, BTN_LEFT, wl_pointer::ButtonState::Pressed);
    vp.frame();
    vp.button(3, BTN_LEFT, wl_pointer::ButtonState::Released);
    vp.frame();
    f.roundtrip(b);
    f.double_roundtrip(a);

    assert_eq!(
        f.client(a).state.pointer_buttons,
        vec![(BTN_LEFT, 1), (BTN_LEFT, 0)]
    );
}

#[test]
fn a_virtual_scroll_waits_for_its_frame_and_reaches_the_window() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let a = f.add_client();
    let b = f.add_client();
    let (_window, vp) = pointer_over_window(&mut f, a, b);

    vp.axis_source(wl_pointer::AxisSource::Wheel);
    vp.axis_discrete(2, wl_pointer::Axis::VerticalScroll, 15.0, 1);
    f.roundtrip(b);
    f.double_roundtrip(a);
    assert!(f.client(a).state.pointer_axes.is_empty());

    vp.frame();
    f.roundtrip(b);
    f.double_roundtrip(a);

    let axes = f.client(a).state.pointer_axes.clone();
    assert_eq!(axes.len(), 1, "{axes:?}");
    assert!(axes[0] > 0.0, "{axes:?}");
    assert!(f.client(a).state.pointer_axes_h.is_empty());
}

#[test]
fn destroying_a_virtual_pointer_releases_the_buttons_it_held() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let a = f.add_client();
    let b = f.add_client();
    let (_window, vp) = pointer_over_window(&mut f, a, b);

    vp.button(2, BTN_LEFT, wl_pointer::ButtonState::Pressed);
    vp.frame();
    f.roundtrip(b);
    vp.destroy();
    f.roundtrip(b);
    f.double_roundtrip(a);

    assert_eq!(
        f.client(a).state.pointer_buttons,
        vec![(BTN_LEFT, 1), (BTN_LEFT, 0)]
    );
}

#[test]
fn a_sandboxed_client_cannot_create_a_virtual_pointer() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let id = f.add_restricted_client();
    f.double_roundtrip(id);

    assert!(f.client(id).state.virtual_pointer_manager.is_none());
}
