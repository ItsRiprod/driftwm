use smithay::desktop::Window;
use smithay::utils::Point;

use crate::state::{NavZoom, StageWindow};

use super::{Fixture, give_ssd, map_window, settle, window_by_app_id};

fn window_far_away(f: &mut Fixture, app_id: &str, size: (u16, u16)) -> Window {
    let id = f.add_client();
    map_window(f, id, app_id, size);
    let window = window_by_app_id(f, app_id).unwrap();
    give_ssd(f, &window);
    f.state().map_window(
        StageWindow::Client(window.clone()),
        Point::from((4000, 3000)),
        false,
    );
    window
}

fn park_view(f: &mut Fixture, zoom: f64) {
    f.state().with_output_state(|os| {
        os.camera = Point::from((0.0, 0.0));
        os.camera_target = None;
        os.zoom = zoom;
        os.zoom_target = None;
        os.zoom_animation_anchor = None;
    });
}

fn navigate(f: &mut Fixture, window: &Window) {
    f.state().navigate_to_window(window, NavZoom::Reset);
    settle(f);
}

#[test]
fn a_window_taller_than_the_screen_lands_whole() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let window = window_far_away(&mut f, "tall", (600, 1900));
    park_view(&mut f, 1.0);

    navigate(&mut f, &window);

    let chrome = f.state().element_chrome(&window);
    assert!(chrome.bar > 0, "precondition: the window wears a title bar");
    let zoom = f.state().zoom();
    let expected = 1080.0 / f64::from(1900 + chrome.bar);
    assert!(
        (zoom - expected).abs() < 1e-9,
        "the bar and content fill the usable height: {zoom} vs {expected}"
    );

    let rect = f
        .state()
        .visual_frame_rect(&StageWindow::Client(window.clone()))
        .unwrap();
    let border = f64::from(chrome.border);
    let camera = f.state().camera();
    let top = (rect.y_low + border - camera.y) * zoom;
    let bottom = (rect.y_high - border - camera.y) * zoom;
    assert!(
        top > -1e-6 && bottom < 1080.0 + 1e-6,
        "no part of the window is cut off: {top}..{bottom}"
    );
}

#[test]
fn a_window_that_fits_lands_at_native_zoom() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let window = window_far_away(&mut f, "small", (300, 200));
    park_view(&mut f, 0.3);

    navigate(&mut f, &window);

    assert_eq!(f.state().zoom(), 1.0, "a fit never magnifies");
}

#[test]
fn the_fit_never_lands_below_interact_min() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f.skip_baseline_check();
    let window = window_far_away(&mut f, "huge", (600, 6000));
    park_view(&mut f, 1.0);

    navigate(&mut f, &window);

    let floor = f.state().config.zoom_interact_min;
    assert!(floor > 0.0, "precondition: pick mode is on by default");
    assert!(
        (f.state().zoom() - floor).abs() < 1e-9,
        "the window landed on takes input: {} vs {floor}",
        f.state().zoom()
    );
}
