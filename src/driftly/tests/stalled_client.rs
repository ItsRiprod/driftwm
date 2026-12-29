use smithay::utils::Point;

use crate::state::StageWindow;

use super::input_backend::{FakeDevice, pointer_to};
use super::{Fixture, map_window, pointer_focus, server_surface, window_by_app_id};

const TWO_SECONDS_OF_A_1000_HZ_MOUSE: usize = 2000;

#[test]
fn a_window_that_stops_reading_for_two_seconds_keeps_every_mouse_move() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    let id = f.add_client();
    let device = FakeDevice::mouse();

    map_window(&mut f, id, "game", (400, 300));
    let window = window_by_app_id(&mut f, "game").unwrap();
    f.state()
        .map_window(StageWindow::Client(window.clone()), (600, 400), false);
    f.state().with_output_state(|os| {
        os.zoom = 1.0;
        os.camera = Point::from((0.0, 0.0));
    });
    pointer_to(&mut f, &device, Point::from((700.0, 500.0)));
    f.roundtrip(id);
    assert_eq!(pointer_focus(&mut f), Some(server_surface(&window)));
    let before = f.client(id).state.pointer_positions.len();

    for i in 0..TWO_SECONDS_OF_A_1000_HZ_MOUSE {
        let x = 700.0 + (i % 2 + 1) as f64;
        pointer_to(&mut f, &device, Point::from((x, 500.0)));
        f.pump(1);
    }

    f.roundtrip(id);
    assert_eq!(
        f.client(id).state.pointer_positions.len() - before,
        TWO_SECONDS_OF_A_1000_HZ_MOUSE
    );
}
