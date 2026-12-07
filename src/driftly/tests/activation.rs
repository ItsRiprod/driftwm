use driftwm::protocols::foreign_toplevel::ForeignToplevelHandler;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Point, SERIAL_COUNTER};

use crate::state::{StageWindow, output_state};

use super::{Fixture, map_window, server_surface, settle, window_by_app_id};

fn park_output(output: &Output, camera: (f64, f64)) {
    let mut os = output_state(output);
    os.camera = Point::from(camera);
    os.camera_target = None;
    os.zoom = 1.0;
    os.zoom_target = None;
    os.zoom_animation_anchor = None;
}

fn window_at(f: &mut Fixture, app_id: &str, pos: (i32, i32)) -> Window {
    let id = f.add_client();
    map_window(f, id, app_id, (400, 300));
    let window = window_by_app_id(f, app_id).unwrap();
    f.state()
        .map_window(StageWindow::Client(window.clone()), Point::from(pos), false);
    window
}

fn two_outputs() -> (Fixture, Output, Output) {
    let mut f = Fixture::new();
    f.skip_baseline_check();
    let first = f.add_output(1, (1920, 1080));
    let second = f.add_output(2, (1920, 1080));
    (f, first, second)
}

fn camera(output: &Output) -> Point<f64, smithay::utils::Logical> {
    output_state(output).camera
}

#[test]
fn a_switcher_pick_shown_on_another_monitor_pulls_the_current_one_to_it() {
    let (mut f, first, second) = two_outputs();
    let window = window_at(&mut f, "target", (100, 100));
    park_output(&first, (50_000.0, 50_000.0));
    park_output(&second, (0.0, 0.0));
    f.state().focused_output = Some(first.clone());
    assert!(
        f.state().window_visible_at_least_on(&window, &second, 0.99),
        "precondition: the other monitor shows the window"
    );

    f.state().activate(server_surface(&window));
    settle(&mut f);

    assert!(
        f.state().window_visible_at_least_on(&window, &first, 0.99),
        "the current monitor moved to the window"
    );
    assert_eq!(f.state().focused_window().as_ref(), Some(&window));
    assert_eq!(camera(&second), Point::from((0.0, 0.0)));
}

#[test]
fn a_switcher_pick_fullscreen_on_another_monitor_is_focused_there() {
    let (mut f, first, second) = two_outputs();
    let id = f.add_client();
    f.state().focused_output = Some(second.clone());
    let surface = map_window(&mut f, id, "fs", (400, 300));
    let fullscreen = window_by_app_id(&mut f, "fs").unwrap();
    f.client(id).window(&surface).set_fullscreen(None);
    f.double_roundtrip(id);
    assert_eq!(
        f.state().stage.fullscreen_output_of(&fullscreen),
        Some("HEADLESS-2")
    );

    let other = window_at(&mut f, "other", (50_000, 50_000));
    park_output(&first, (49_900.0, 49_900.0));
    f.state().focused_output = Some(first.clone());
    f.state()
        .raise_and_focus(&other, SERIAL_COUNTER.next_serial());

    f.state().activate(server_surface(&fullscreen));
    settle(&mut f);

    assert_eq!(f.state().focused_window().as_ref(), Some(&fullscreen));
    assert_eq!(camera(&first), Point::from((49_900.0, 49_900.0)));
    assert_eq!(
        f.state().stage.fullscreen_output_of(&fullscreen),
        Some("HEADLESS-2")
    );
}
