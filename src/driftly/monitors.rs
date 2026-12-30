use driftly_core::monitor::Monitor;
use smithay::output::{Mode, Output};
use smithay::utils::Transform;

use crate::state::DriftWm;

fn mode(output: &Output) -> String {
    let Some(current) = output.current_mode() else {
        return "preferred".into();
    };
    if output.preferred_mode() == Some(current) {
        return "preferred".into();
    }
    let (w, h) = (current.size.w, current.size.h);
    let fastest = output
        .modes()
        .into_iter()
        .filter(|mode: &Mode| mode.size == current.size)
        .map(|mode| mode.refresh)
        .max();
    match fastest {
        Some(refresh) if refresh <= current.refresh => format!("{w}x{h}"),
        _ => format!("{w}x{h}@{}", (current.refresh + 500) / 1000),
    }
}

fn transform(output: &Output) -> Option<String> {
    let name = match output.current_transform() {
        Transform::Normal => return None,
        Transform::_90 => "90",
        Transform::_180 => "180",
        Transform::_270 => "270",
        Transform::Flipped => "flipped",
        Transform::Flipped90 => "flipped-90",
        Transform::Flipped180 => "flipped-180",
        Transform::Flipped270 => "flipped-270",
    };
    Some(name.into())
}

impl DriftWm {
    pub(crate) fn driftly_monitors(&self) -> Vec<Monitor> {
        let mut monitors: Vec<Monitor> = self
            .space
            .outputs()
            .map(|output| {
                let location = output.current_location();
                let render_only = crate::state::output_state(output).render_only_transform;
                Monitor {
                    output: output.name(),
                    mode: mode(output),
                    position: [location.x, location.y],
                    scale: output.current_scale().fractional_scale(),
                    transform: transform(output).filter(|_| !render_only),
                }
            })
            .collect();
        monitors.sort_by_key(|monitor| (monitor.position[0], monitor.position[1]));
        monitors
    }
}
