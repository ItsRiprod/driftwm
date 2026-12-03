use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::time::Instant;

use smithay::backend::renderer::{
    element::{Kind, memory::MemoryRenderBufferRenderElement, utils::RescaleRenderElement},
    gles::{
        GlesPixelProgram, GlesRenderer, Uniform, UniformName, UniformType,
        element::PixelShaderElement,
    },
};
use smithay::output::Output;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};

use super::elements::PixelSnapRescaleElement;
use super::shaders::push_border_element;
use super::{OutputRenderElements, WindowRenderAnimation, WindowTransformElement};
use crate::annotations::notes::NoteView;
use crate::annotations::{Annotations, Item, Layer, Shape, StrokeKey};
use crate::state::{DriftWm, StageWindow};
use driftwm::stage::ElementId;

const STROKE_SHADER_SRC: &str = include_str!("../shaders/annotation_stroke.glsl");
const CHUNK: f64 = 128.0;

fn uniform(name: &'static str, type_: UniformType) -> UniformName<'static> {
    UniformName {
        name: Cow::Borrowed(name),
        type_,
    }
}

pub(super) fn prepare(state: &mut DriftWm, renderer: &mut GlesRenderer) {
    if state.annotations.stroke_shader.is_some() {
        return;
    }
    let uniforms = [
        uniform("u_seg", UniformType::_4f),
        uniform("u_prev", UniformType::_4f),
        uniform("u_prev_arc", UniformType::_2f),
        uniform("u_half_width", UniformType::_1f),
        uniform("u_aa_scale", UniformType::_1f),
        uniform("u_color", UniformType::_4f),
        uniform("u_arc", UniformType::_4f),
    ];
    let shader = renderer
        .compile_custom_pixel_shader(STROKE_SHADER_SRC, &uniforms)
        .inspect_err(|e| tracing::error!("Failed to compile annotation stroke shader: {e}"))
        .ok();
    state.annotations.stroke_shader = Some(shader);
}

pub(super) struct Placement {
    pub origin: Point<f64, Logical>,
    pub zoom: f64,
    pub animation: Option<WindowRenderAnimation>,
}

pub(super) struct View<'a> {
    pub renderer: &'a mut GlesRenderer,
    pub border_shader: &'a GlesPixelProgram,
    pub output_name: &'a str,
    pub scale: Scale<f64>,
    pub now: Instant,
}

#[derive(Clone, Copy)]
struct Piece {
    a: [f64; 2],
    b: [f64; 2],
    start: f64,
}

fn pieces(points: &[[f64; 2]]) -> (Vec<Piece>, f64) {
    let mut out = Vec::new();
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        let count = (dx.abs().min(dy.abs()) / CHUNK).ceil().max(1.0) as usize;
        for index in 0..count {
            let (t0, t1) = (
                index as f64 / count as f64,
                (index + 1) as f64 / count as f64,
            );
            out.push(Piece {
                a: [a[0] + dx * t0, a[1] + dy * t0],
                b: [a[0] + dx * t1, a[1] + dy * t1],
                start: travelled + length * t0,
            });
        }
        travelled += length;
    }
    (out, travelled)
}

fn push_path(
    target: &mut Vec<OutputRenderElements>,
    annotations: &mut Annotations,
    item: &Item,
    points: &[[f64; 2]],
    dash: Option<[f64; 2]>,
    placement: &Placement,
    view: &View,
) {
    let Some(Some(shader)) = annotations.stroke_shader.clone() else {
        return;
    };
    let (pieces, total) = pieces(points);
    let progress = annotations.progress(item, view.now);
    let reveal = if progress >= 1.0 {
        -1.0
    } else {
        total * progress
    };
    let total_scale = view.scale.x * placement.zoom;
    let half_width = f64::from(item.width) / 2.0;
    let pad = half_width + 2.0 / total_scale;
    let alpha = f32::from(item.color[3]) / 255.0;
    let color = [
        f32::from(item.color[0]) / 255.0 * alpha,
        f32::from(item.color[1]) / 255.0 * alpha,
        f32::from(item.color[2]) / 255.0 * alpha,
        alpha,
    ];
    let origin = placement.origin;

    for (index, piece) in pieces.iter().enumerate() {
        let a = [origin.x + piece.a[0], origin.y + piece.a[1]];
        let b = [origin.x + piece.b[0], origin.y + piece.b[1]];
        let min = [
            (a[0].min(b[0]) - pad).floor(),
            (a[1].min(b[1]) - pad).floor(),
        ];
        let max = [(a[0].max(b[0]) + pad).ceil(), (a[1].max(b[1]) + pad).ceil()];
        let area = Rectangle::<i32, Logical>::new(
            Point::from((min[0] as i32, min[1] as i32)),
            Size::from(((max[0] - min[0]) as i32, (max[1] - min[1]) as i32)),
        );
        let pre: Rectangle<i32, Physical> = area.to_physical_precise_round(view.scale);
        let post: Rectangle<i32, Physical> = pre
            .to_f64()
            .upscale(Scale::from(placement.zoom))
            .to_i32_round();
        let px = f64::from(post.size.w.max(1)) / f64::from(area.size.w.max(1));
        let py = f64::from(post.size.h.max(1)) / f64::from(area.size.h.max(1));
        let local = |p: [f64; 2]| {
            [
                ((p[0] * total_scale - f64::from(post.loc.x)) / px) as f32,
                ((p[1] * total_scale - f64::from(post.loc.y)) / py) as f32,
            ]
        };
        let length = |v: f64| (v * total_scale / px) as f32;
        let (la, lb) = (local(a), local(b));
        let (prev, prev_arc) = match index.checked_sub(1).map(|i| pieces[i]) {
            Some(prev) if alpha < 1.0 => {
                let pa = local([origin.x + prev.a[0], origin.y + prev.a[1]]);
                let pb = local([origin.x + prev.b[0], origin.y + prev.b[1]]);
                ([pa[0], pa[1], pb[0], pb[1]], [1.0, length(prev.start)])
            }
            _ => ([0.0; 4], [0.0; 2]),
        };
        let (dash_on, dash_off) = dash.map_or((0.0, 0.0), |d| (length(d[0]), length(d[1])));
        let arc = [
            length(piece.start),
            dash_on,
            dash_off,
            if reveal < 0.0 { -1.0 } else { length(reveal) },
        ];
        let values = [
            la[0],
            la[1],
            lb[0],
            lb[1],
            prev[0],
            prev[1],
            prev[2],
            prev[3],
            prev_arc[0],
            prev_arc[1],
            length(half_width),
            px as f32,
            color[0],
            color[1],
            color[2],
            color[3],
            arc[0],
            arc[1],
            arc[2],
        ];
        let mut bits = [0u32; 19];
        for (slot, value) in bits.iter_mut().zip(values) {
            *slot = value.to_bits();
        }
        bits[18] ^= arc[3].to_bits().rotate_left(7);
        let key: StrokeKey = ([area.loc.x, area.loc.y, area.size.w, area.size.h], bits);
        let uniforms = || {
            vec![
                Uniform::new("u_seg", (la[0], la[1], lb[0], lb[1])),
                Uniform::new("u_prev", (prev[0], prev[1], prev[2], prev[3])),
                Uniform::new("u_prev_arc", (prev_arc[0], prev_arc[1])),
                Uniform::new("u_half_width", length(half_width)),
                Uniform::new("u_aa_scale", px as f32),
                Uniform::new("u_color", (color[0], color[1], color[2], color[3])),
                Uniform::new("u_arc", (arc[0], arc[1], arc[2], arc[3])),
            ]
        };
        let entry = annotations
            .strokes
            .entry((view.output_name.to_string(), item.id, index))
            .or_insert_with(|| {
                (
                    PixelShaderElement::new(
                        shader.clone(),
                        area,
                        None,
                        1.0,
                        uniforms(),
                        Kind::Unspecified,
                    ),
                    key,
                )
            });
        if entry.1 != key {
            entry.1 = key;
            entry.0.update_uniforms(uniforms());
        }
        entry.0.resize(area, None);
        let element = RescaleRenderElement::from_element(
            entry.0.clone(),
            Point::<i32, Physical>::from((0, 0)),
            placement.zoom,
        );
        target.push(match placement.animation {
            Some(animation) => OutputRenderElements::AnimatedChrome(WindowTransformElement::new(
                element,
                animation.origin,
                animation.offset,
                animation.scale,
            )),
            None => OutputRenderElements::Background(element),
        });
    }
}

fn push_note(
    target: &mut Vec<OutputRenderElements>,
    annotations: &mut Annotations,
    item: &Item,
    placement: &Placement,
    view: &mut View,
) {
    let Shape::Note { pos, text, size } = &item.shape else {
        return;
    };
    let editing = annotations.editing == Some(item.id);
    let note = match annotations.notes.entry(item.id) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => {
            let Some(note) = NoteView::new(text, *size) else {
                return;
            };
            entry.insert(note)
        }
    };
    note.raster(item.color, editing);
    let Some(buffer) = note.buffer.as_ref() else {
        return;
    };
    let loc: Point<f64, Physical> =
        Point::<f64, Logical>::from((placement.origin.x + pos[0], placement.origin.y + pos[1]))
            .to_physical(view.scale);
    let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
        view.renderer,
        loc,
        buffer,
        None,
        None,
        None,
        Kind::Unspecified,
    ) else {
        return;
    };
    let element = PixelSnapRescaleElement::from_element(
        element,
        Point::<i32, Physical>::from((0, 0)),
        placement.zoom,
    );
    target.push(match placement.animation {
        Some(animation) => OutputRenderElements::AnimatedDecoration(WindowTransformElement::new(
            element,
            animation.origin,
            animation.offset,
            animation.scale,
        )),
        None => OutputRenderElements::Decoration(element),
    });
}

fn push_item(
    target: &mut Vec<OutputRenderElements>,
    annotations: &mut Annotations,
    item: &Item,
    placement: &Placement,
    view: &mut View,
) {
    match &item.shape {
        Shape::Rect { rect, radius } => {
            let [x, y, w, h] = *rect;
            let inner = Rectangle::new(
                Point::from((placement.origin.x + x, placement.origin.y + y)),
                (w, h).into(),
            );
            push_border_element(
                target,
                &mut annotations.borders,
                (view.output_name.to_string(), item.id),
                view.border_shader,
                inner,
                *radius,
                item.width,
                item.color,
                false,
                1.0,
                view.scale,
                placement.zoom,
                placement.animation,
            );
        }
        Shape::Path { points, dash } => {
            push_path(target, annotations, item, points, *dash, placement, view);
        }
        Shape::Note { .. } => push_note(target, annotations, item, placement, view),
    }
}

pub(super) fn push_attached(
    target: &mut Vec<OutputRenderElements>,
    annotations: &mut Annotations,
    window: ElementId,
    placement: &Placement,
    view: &mut View,
) {
    let items: Vec<Item> = annotations
        .items
        .iter()
        .filter(|item| item.layer == Layer::Attached && item.window == Some(window.0))
        .cloned()
        .collect();
    for item in &items {
        push_item(target, annotations, item, placement, view);
    }
}

fn placement_of(
    state: &DriftWm,
    output: &Output,
    item: &Item,
    camera: Point<f64, Logical>,
    zoom: f64,
) -> Option<Placement> {
    let Some(id) = item.window else {
        return Some(Placement {
            origin: Point::from((-camera.x, -camera.y)),
            zoom,
            animation: None,
        });
    };
    let StageWindow::Client(window) = state.stage.window_by_id(ElementId(id))? else {
        return None;
    };
    let (render_loc, zoom) = state.window_render_transform(window, Some(output), camera, zoom)?;
    Some(Placement {
        origin: render_loc + window.geometry().loc.to_f64(),
        zoom,
        animation: None,
    })
}

pub(super) fn layer_elements(
    state: &mut DriftWm,
    renderer: &mut GlesRenderer,
    output: &Output,
    layer: Layer,
    camera: Point<f64, Logical>,
    zoom: f64,
    scale: Scale<f64>,
) -> Vec<OutputRenderElements> {
    let Some(border_shader) = state.render.border_shader.clone() else {
        return Vec::new();
    };
    let placed: Vec<(Item, Placement)> = state
        .annotations
        .items
        .iter()
        .filter(|item| item.layer == layer)
        .filter_map(|item| {
            placement_of(state, output, item, camera, zoom).map(|p| (item.clone(), p))
        })
        .collect();
    let output_name = output.name();
    let mut view = View {
        renderer,
        border_shader: &border_shader,
        output_name: &output_name,
        scale,
        now: Instant::now(),
    };
    let mut elements = Vec::new();
    for (item, placement) in &placed {
        push_item(
            &mut elements,
            &mut state.annotations,
            item,
            placement,
            &mut view,
        );
    }
    elements
}
