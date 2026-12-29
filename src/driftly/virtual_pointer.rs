use std::any::Any;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisRelativeDirection, AxisSource, ButtonState, Device,
    DeviceCapability, Event, InputBackend, InputEvent, InputTime, PointerAxisEvent,
    PointerButtonEvent, PointerMotionAbsoluteEvent, PointerMotionEvent, UnusedEvent,
};
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::virtual_pointer::v1::server::{
    zwlr_virtual_pointer_manager_v1::{self, ZwlrVirtualPointerManagerV1},
    zwlr_virtual_pointer_v1::{self, ZwlrVirtualPointerV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_pointer;
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource, WEnum};
use smithay::utils::{Logical, Point, Raw, Rectangle};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use crate::input::native_screen_pos;
use crate::state::{DriftWm, client_is_unrestricted, output_logical_size, output_state};

const MANAGER_VERSION: u32 = 2;

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<DriftWm, ZwlrVirtualPointerManagerV1, _>(
        MANAGER_VERSION,
        VirtualPointerManagerGlobal,
    );
}
#[derive(Debug, Clone)]
pub struct VirtualPointer {
    id: u64,
    output: Option<Output>,
}

impl PartialEq for VirtualPointer {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for VirtualPointer {}

impl Hash for VirtualPointer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Device for VirtualPointer {
    fn id(&self) -> String {
        format!("virtual-pointer-{}", self.id)
    }

    fn name(&self) -> String {
        "virtual pointer".to_string()
    }

    fn has_capability(&self, capability: DeviceCapability) -> bool {
        capability == DeviceCapability::Pointer
    }

    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }

    fn syspath(&self) -> Option<std::path::PathBuf> {
        None
    }
}

pub(crate) fn as_virtual_pointer<I: InputBackend>(device: &I::Device) -> Option<&VirtualPointer>
where
    I::Device: 'static,
{
    (device as &dyn Any).downcast_ref::<VirtualPointer>()
}

#[derive(Debug)]
pub struct VirtualPointerBackend;

impl InputBackend for VirtualPointerBackend {
    type Device = VirtualPointer;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = VirtualAxis;
    type PointerButtonEvent = VirtualButton;
    type PointerMotionEvent = VirtualMotion;
    type PointerMotionAbsoluteEvent = VirtualMotionAbsolute;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = UnusedEvent;
}

#[derive(Debug)]
pub struct VirtualMotion {
    device: VirtualPointer,
    time: u32,
    delta: Point<f64, Logical>,
}
#[derive(Debug)]
pub struct VirtualMotionAbsolute {
    device: VirtualPointer,
    time: u32,
    position: Point<f64, Raw>,
}

#[derive(Debug)]
pub struct VirtualButton {
    device: VirtualPointer,
    time: u32,
    button: u32,
    state: ButtonState,
}

#[derive(Debug)]
pub struct VirtualAxis {
    device: VirtualPointer,
    time: u32,
    source: AxisSource,
    amount: AxisPair,
    v120: AxisPair,
}

macro_rules! virtual_event {
    ($($event:ty),*) => {$(
        impl Event<VirtualPointerBackend> for $event {
            fn time(&self) -> InputTime {
                InputTime::from_millis(self.time)
            }

            fn device(&self) -> VirtualPointer {
                self.device.clone()
            }
        }
    )*};
}

virtual_event!(
    VirtualMotion,
    VirtualMotionAbsolute,
    VirtualButton,
    VirtualAxis
);

impl PointerMotionEvent<VirtualPointerBackend> for VirtualMotion {
    fn delta_x(&self) -> f64 {
        self.delta.x
    }

    fn delta_y(&self) -> f64 {
        self.delta.y
    }

    fn delta_x_unaccel(&self) -> f64 {
        self.delta.x
    }

    fn delta_y_unaccel(&self) -> f64 {
        self.delta.y
    }
}

impl AbsolutePositionEvent<VirtualPointerBackend> for VirtualMotionAbsolute {
    fn x(&self) -> f64 {
        self.position.x
    }

    fn y(&self) -> f64 {
        self.position.y
    }

    fn x_transformed(&self, width: i32) -> f64 {
        self.position.x * f64::from(width)
    }

    fn y_transformed(&self, height: i32) -> f64 {
        self.position.y * f64::from(height)
    }
}

impl PointerMotionAbsoluteEvent<VirtualPointerBackend> for VirtualMotionAbsolute {}

impl PointerButtonEvent<VirtualPointerBackend> for VirtualButton {
    fn button_code(&self) -> u32 {
        self.button
    }

    fn state(&self) -> ButtonState {
        self.state
    }
}

impl PointerAxisEvent<VirtualPointerBackend> for VirtualAxis {
    fn amount(&self, axis: Axis) -> Option<f64> {
        self.amount.get(axis)
    }

    fn amount_v120(&self, axis: Axis) -> Option<f64> {
        self.v120.get(axis)
    }

    fn source(&self) -> AxisSource {
        self.source
    }

    fn relative_direction(&self, _axis: Axis) -> AxisRelativeDirection {
        AxisRelativeDirection::Identical
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct AxisPair {
    horizontal: Option<f64>,
    vertical: Option<f64>,
}

impl AxisPair {
    fn get(&self, axis: Axis) -> Option<f64> {
        match axis {
            Axis::Horizontal => self.horizontal,
            Axis::Vertical => self.vertical,
        }
    }

    fn slot(&mut self, axis: Axis) -> &mut Option<f64> {
        match axis {
            Axis::Horizontal => &mut self.horizontal,
            Axis::Vertical => &mut self.vertical,
        }
    }

    fn add(&mut self, axis: Axis, value: f64) {
        *self.slot(axis) = Some(self.get(axis).unwrap_or(0.0) + value);
    }
}
#[derive(Debug, Default)]
struct Pending {
    time: u32,
    source: Option<AxisSource>,
    amount: AxisPair,
    v120: AxisPair,
    scrolled: bool,
    held: HashSet<u32>,
}

impl Pending {
    fn take_axis(&mut self, device: &VirtualPointer) -> Option<VirtualAxis> {
        if !std::mem::take(&mut self.scrolled) {
            return None;
        }
        Some(VirtualAxis {
            device: device.clone(),
            time: self.time,
            source: self.source.take().unwrap_or(AxisSource::Wheel),
            amount: std::mem::take(&mut self.amount),
            v120: std::mem::take(&mut self.v120),
        })
    }
}

pub struct VirtualPointerManagerGlobal;

impl GlobalDispatch2<ZwlrVirtualPointerManagerV1, DriftWm> for VirtualPointerManagerGlobal {
    fn bind(
        &self,
        _state: &mut DriftWm,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrVirtualPointerManagerV1>,
        data_init: &mut DataInit<'_, DriftWm>,
    ) {
        data_init.init(resource, VirtualPointerManager);
    }

    fn can_view(&self, client: &Client) -> bool {
        client_is_unrestricted(client)
    }
}

pub struct VirtualPointerManager;

impl Dispatch2<ZwlrVirtualPointerManagerV1, DriftWm> for VirtualPointerManager {
    fn request(
        &self,
        _state: &mut DriftWm,
        _client: &Client,
        _resource: &ZwlrVirtualPointerManagerV1,
        request: zwlr_virtual_pointer_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, DriftWm>,
    ) {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let (id, output) = match request {
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointer { id, .. } => (id, None),
            zwlr_virtual_pointer_manager_v1::Request::CreateVirtualPointerWithOutput {
                id,
                output,
                ..
            } => (id, output.as_ref().and_then(Output::from_resource)),
            _ => return,
        };
        data_init.init(
            id,
            VirtualPointerData {
                device: VirtualPointer {
                    id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                    output,
                },
                pending: Mutex::new(Pending::default()),
            },
        );
    }
}

pub struct VirtualPointerData {
    device: VirtualPointer,
    pending: Mutex<Pending>,
}

impl VirtualPointerData {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap()
    }

    fn button(&self, state: &mut DriftWm, time: u32, button: u32, pressed: ButtonState) {
        state.process_input_event(InputEvent::<VirtualPointerBackend>::PointerButton {
            event: VirtualButton {
                device: self.device.clone(),
                time,
                button,
                state: pressed,
            },
        });
    }
}

fn axis(resource: &ZwlrVirtualPointerV1, axis: WEnum<wl_pointer::Axis>) -> Option<Axis> {
    match axis {
        WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Some(Axis::Horizontal),
        WEnum::Value(wl_pointer::Axis::VerticalScroll) => Some(Axis::Vertical),
        _ => {
            resource.post_error(
                zwlr_virtual_pointer_v1::Error::InvalidAxis,
                "invalid axis".to_string(),
            );
            None
        }
    }
}

impl Dispatch2<ZwlrVirtualPointerV1, DriftWm> for VirtualPointerData {
    fn request(
        &self,
        state: &mut DriftWm,
        _client: &Client,
        resource: &ZwlrVirtualPointerV1,
        request: zwlr_virtual_pointer_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, DriftWm>,
    ) {
        match request {
            zwlr_virtual_pointer_v1::Request::Motion { time, dx, dy } => {
                state.process_input_event(InputEvent::<VirtualPointerBackend>::PointerMotion {
                    event: VirtualMotion {
                        device: self.device.clone(),
                        time,
                        delta: (dx, dy).into(),
                    },
                });
            }
            zwlr_virtual_pointer_v1::Request::MotionAbsolute {
                time,
                x,
                y,
                x_extent,
                y_extent,
            } => {
                if x_extent == 0 || y_extent == 0 {
                    return;
                }
                state.process_input_event(
                    InputEvent::<VirtualPointerBackend>::PointerMotionAbsolute {
                        event: VirtualMotionAbsolute {
                            device: self.device.clone(),
                            time,
                            position: (
                                f64::from(x) / f64::from(x_extent),
                                f64::from(y) / f64::from(y_extent),
                            )
                                .into(),
                        },
                    },
                );
            }
            zwlr_virtual_pointer_v1::Request::Button {
                time,
                button,
                state: button_state,
            } => {
                let pressed = match button_state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => ButtonState::Pressed,
                    WEnum::Value(wl_pointer::ButtonState::Released) => ButtonState::Released,
                    _ => return,
                };
                let changed = {
                    let mut pending = self.pending();
                    match pressed {
                        ButtonState::Pressed => pending.held.insert(button),
                        ButtonState::Released => pending.held.remove(&button),
                    }
                };
                if changed {
                    self.button(state, time, button, pressed);
                }
            }
            zwlr_virtual_pointer_v1::Request::Axis {
                time,
                axis: a,
                value,
            } => {
                let Some(a) = axis(resource, a) else {
                    return;
                };
                let mut pending = self.pending();
                pending.time = time;
                pending.amount.add(a, value);
                pending.scrolled = true;
            }
            zwlr_virtual_pointer_v1::Request::AxisDiscrete {
                time,
                axis: a,
                value,
                discrete,
            } => {
                let Some(a) = axis(resource, a) else {
                    return;
                };
                let mut pending = self.pending();
                pending.time = time;
                pending.amount.add(a, value);
                pending.v120.add(a, f64::from(discrete) * 120.0);
                pending.scrolled = true;
            }
            zwlr_virtual_pointer_v1::Request::AxisStop { time, axis: a } => {
                let Some(a) = axis(resource, a) else {
                    return;
                };
                let mut pending = self.pending();
                pending.time = time;
                pending.amount.add(a, 0.0);
                pending.scrolled = true;
            }
            zwlr_virtual_pointer_v1::Request::AxisSource { axis_source } => {
                let source = match axis_source {
                    WEnum::Value(wl_pointer::AxisSource::Wheel) => AxisSource::Wheel,
                    WEnum::Value(wl_pointer::AxisSource::Finger) => AxisSource::Finger,
                    WEnum::Value(wl_pointer::AxisSource::Continuous) => AxisSource::Continuous,
                    WEnum::Value(wl_pointer::AxisSource::WheelTilt) => AxisSource::WheelTilt,
                    _ => {
                        resource.post_error(
                            zwlr_virtual_pointer_v1::Error::InvalidAxisSource,
                            "invalid axis source".to_string(),
                        );
                        return;
                    }
                };
                self.pending().source = Some(source);
            }
            zwlr_virtual_pointer_v1::Request::Frame => {
                let event = self.pending().take_axis(&self.device);
                if let Some(event) = event {
                    state.process_input_event(InputEvent::<VirtualPointerBackend>::PointerAxis {
                        event,
                    });
                }
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut DriftWm, _client: ClientId, _resource: &ZwlrVirtualPointerV1) {
        let (time, held) = {
            let mut pending = self.pending();
            (pending.time, std::mem::take(&mut pending.held))
        };
        for button in held {
            self.button(state, time, button, ButtonState::Released);
        }
    }
}

impl DriftWm {
    pub(crate) fn virtual_pointer_target(
        &self,
        pointer: &VirtualPointer,
        position: Point<f64, Raw>,
    ) -> Option<(Output, Point<f64, Logical>)> {
        if let Some(output) = &pointer.output
            && let Some(geometry) = self.space.output_geometry(output)
        {
            let screen = native_screen_pos(output.current_transform(), geometry.size, |size| {
                (
                    position.x * f64::from(size.w),
                    position.y * f64::from(size.h),
                )
                    .into()
            });
            return Some((output.clone(), screen));
        }
        let layout = self
            .space
            .outputs()
            .map(|o| Rectangle::new(output_state(o).layout_position, output_logical_size(o)))
            .reduce(|a, b| a.merge(b))?
            .to_f64();
        let at: Point<f64, Logical> = (
            layout.loc.x + position.x * layout.size.w,
            layout.loc.y + position.y * layout.size.h,
        )
            .into();
        let output = self.output_at_layout_pos(at)?;
        let origin = output_state(&output).layout_position.to_f64();
        Some((output, at - origin))
    }
}
