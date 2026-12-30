use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

use driftly_core::edit;
use driftly_core::model::{
    Anchor, Color, Heads, Id, Item, Layer, NoteStyle, Point as CorePoint, Rect, RunMark, Shape,
    Style, bounds_of,
};
use driftly_core::outline::{self, Fill, Outline, Path};
use driftly_core::protocol::PickMode;
use driftly_core::route::{self, Routed};
use driftly_core::tools;
use smithay::backend::renderer::{
    element::{
        Kind,
        memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
        utils::RescaleRenderElement,
    },
    gles::{
        GlesPixelProgram, GlesRenderer, Uniform, UniformName, UniformType,
        element::PixelShaderElement,
    },
};
use smithay::output::Output;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};

use super::bridge::GlesBridge;
use super::elements::PixelSnapRescaleElement;
use super::{
    DriftRenderer, Nudged, OutputRenderElements, WindowRenderAnimation, WindowTransformElement,
};
use crate::driftly::annotations::editor::{Fit, Look, TextKind, Texts, Typeset, dimmed};
use crate::driftly::annotations::menu::{MENU_ID, MenuState};
use crate::driftly::annotations::text::Labels;
use crate::driftly::annotations::{
    ACCENT, Annotations, Candidate, ElementKey, LASER_ID, OutputCache, PICK_ID, Painted,
    SELECTION_ID, Shaders,
};
use crate::state::{DriftWm, output_logical_size};

const STROKE_SRC: &str = include_str!("shaders/annotation_stroke.glsl");
const FILL_SRC: &str = include_str!("shaders/annotation_fill.glsl");
const HEAD_SRC: &str = include_str!("shaders/annotation_head.glsl");
const LABEL_BACK: [u8; 4] = [28, 28, 30, 235];
const LABEL_PAD: [f64; 2] = [7.0, 2.0];
const LIVE_PAD: [f64; 2] = [2.0, 0.0];
const NOTE_INK: [u8; 4] = [28, 28, 30, 255];
const NOTE_BACKING: [u8; 4] = [0, 0, 0, 120];
const CARD_RADIUS: f64 = 4.0;
const LINK_BACK: [u8; 4] = [72, 72, 74, 255];
const BROKEN_BACK: [u8; 4] = [255, 69, 58, 255];
const LINK_SIZE: f64 = 0.7;
const LASER: [u8; 3] = [255, 59, 48];
const FILL_OPACITY: f64 = 0.16;
const TITLE_TEXT: [u8; 4] = [28, 28, 30, 255];
const TITLE_PAD: [f64; 2] = [8.0, 3.0];
const TITLE_GAP: f64 = 4.0;
const HINT_TEXT: [u8; 4] = [255, 255, 255, 255];
const HINT_BACK: [u8; 4] = [28, 28, 30, 225];
const HINT_PAD: [f64; 2] = [14.0, 8.0];
const HINT_TOP: f64 = 40.0;
const DIM: [u8; 4] = [0, 0, 0, 70];
const HANDLE: f64 = 8.0;
const MENU_BACK: [u8; 4] = [28, 28, 30, 255];
const MENU_HOVER: [u8; 4] = [255, 255, 255, 40];
const MENU_RADIUS: f64 = 4.0;
const MENU_PANEL_RADIUS: f64 = 8.0;
const MENU_SWATCH_INSET: f64 = 3.0;

const PART_STROKE: u8 = 0;
const PART_FILL: u8 = 1;
const PART_TITLE: u8 = 2;
const PART_OUTLINE: u8 = 3;
const PART_HANDLE: u8 = 4;
const PART_DIM: u8 = 5;
const PART_HINT: u8 = 6;
const PART_PREVIEW: u8 = 7;
const PART_HEAD: u8 = 8;
const PART_LABEL: u8 = 9;
const PART_BADGE: u8 = 10;
const PART_RING: u8 = 11;

const OUTLINE_SELECTION: u32 = 0;
const OUTLINE_CANDIDATE: u32 = 1;
const OUTLINE_GROUP: u32 = 2;
const OUTLINE_MARQUEE: u32 = 3;

type Layout = &'static [(&'static str, usize)];

const STROKE_UNIFORMS: Layout = &[
    ("u_seg", 4),
    ("u_prev", 4),
    ("u_has_prev", 1),
    ("u_half_width", 1),
    ("u_aa_scale", 1),
    ("u_color", 4),
    ("u_dash", 3),
];
const FILL_UNIFORMS: Layout = &[
    ("u_rect", 4),
    ("u_ring", 1),
    ("u_radius", 1),
    ("u_ellipse", 1),
    ("u_aa_scale", 1),
    ("u_color", 4),
];
const HEAD_UNIFORMS: Layout = &[("u_ab", 4), ("u_c", 2), ("u_aa_scale", 1), ("u_color", 4)];

fn declared(layout: Layout) -> Vec<UniformName<'static>> {
    layout
        .iter()
        .map(|&(name, size)| UniformName {
            name: Cow::Borrowed(name),
            type_: match size {
                1 => UniformType::_1f,
                2 => UniformType::_2f,
                3 => UniformType::_3f,
                _ => UniformType::_4f,
            },
        })
        .collect()
}

fn uniforms(layout: Layout, values: &[f32]) -> Vec<Uniform<'static>> {
    let mut rest = values;
    layout
        .iter()
        .map(|&(name, size)| {
            let (value, after) = rest.split_at(size);
            rest = after;
            match *value {
                [a] => Uniform::new(name, a),
                [a, b] => Uniform::new(name, (a, b)),
                [a, b, c] => Uniform::new(name, (a, b, c)),
                [a, b, c, d] => Uniform::new(name, (a, b, c, d)),
                _ => unreachable!("uniforms have one to four components"),
            }
        })
        .collect()
}

pub(super) fn prepare(state: &mut DriftWm, renderer: &mut GlesRenderer) {
    if state.annotations.render.shaders.is_some() {
        return;
    }
    let stroke = renderer.compile_custom_pixel_shader(STROKE_SRC, &declared(STROKE_UNIFORMS));
    let fill = renderer.compile_custom_pixel_shader(FILL_SRC, &declared(FILL_UNIFORMS));
    let head = renderer.compile_custom_pixel_shader(HEAD_SRC, &declared(HEAD_UNIFORMS));
    state.annotations.render.shaders = Some(match (stroke, fill, head) {
        (Ok(stroke), Ok(fill), Ok(head)) => Some(Shaders { stroke, fill, head }),
        (stroke, fill, head) => {
            for error in [stroke.err(), fill.err(), head.err()].into_iter().flatten() {
                tracing::error!("Failed to compile an annotation shader: {error}");
            }
            None
        }
    });
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    pub origin: Point<f64, Logical>,
    pub zoom: f64,
    pub animation: Option<WindowRenderAnimation>,
}

struct Local {
    area: Rectangle<i32, Logical>,
    post: Point<i32, Physical>,
    px: f64,
    py: f64,
    total: f64,
}

impl Local {
    fn new(min: [f64; 2], max: [f64; 2], scale: Scale<f64>, zoom: f64) -> Self {
        let total = scale.x * zoom;
        let pad = 2.0 / total;
        let low = [(min[0] - pad).floor(), (min[1] - pad).floor()];
        let high = [(max[0] + pad).ceil(), (max[1] + pad).ceil()];
        let area = Rectangle::<i32, Logical>::new(
            Point::from((low[0] as i32, low[1] as i32)),
            Size::from((
                ((high[0] - low[0]) as i32).max(1),
                ((high[1] - low[1]) as i32).max(1),
            )),
        );
        let pre: Rectangle<i32, Physical> = area.to_physical_precise_round(scale);
        let post: Rectangle<i32, Physical> = pre.to_f64().upscale(Scale::from(zoom)).to_i32_round();
        Self {
            area,
            post: post.loc,
            px: f64::from(post.size.w.max(1)) / f64::from(area.size.w),
            py: f64::from(post.size.h.max(1)) / f64::from(area.size.h),
            total,
        }
    }

    fn point(&self, p: [f64; 2]) -> [f32; 2] {
        [
            ((p[0] * self.total - f64::from(self.post.x)) / self.px) as f32,
            ((p[1] * self.total - f64::from(self.post.y)) / self.py) as f32,
        ]
    }

    fn length(&self, value: f64) -> f32 {
        (value * self.total / self.px) as f32
    }
}

fn premultiplied(color: [u8; 4]) -> [f32; 4] {
    let alpha = f32::from(color[3]) / 255.0;
    [
        f32::from(color[0]) / 255.0 * alpha,
        f32::from(color[1]) / 255.0 * alpha,
        f32::from(color[2]) / 255.0 * alpha,
        alpha,
    ]
}

struct Chip<'a> {
    id: Id,
    live: bool,
    part: u8,
    text: &'a str,
    font_size: f64,
    text_color: [u8; 4],
    back: [u8; 4],
    pad: [f64; 2],
}

struct Painter<'a, R: DriftRenderer> {
    target: &'a mut Vec<OutputRenderElements<R>>,
    shaders: Option<&'a Shaders>,
    drawn: &'a mut OutputCache,
    labels: &'a mut Labels,
    texts: &'a RefCell<Texts>,
    editing: Option<Id>,
    renderer: &'a mut R,
    scale: Scale<f64>,
    text_scale: i32,
    chip_reach: [f64; 2],
}

impl<R: DriftRenderer> Painter<'_, R> {
    #[allow(clippy::too_many_arguments)]
    fn shader(
        &mut self,
        key: ElementKey,
        program: &GlesPixelProgram,
        layout: Layout,
        area: Rectangle<i32, Logical>,
        values: &[f32],
        placement: &Placement,
    ) {
        let bits = || values.iter().map(|value| value.to_bits());
        let entry = self.drawn.elements.entry(key).or_insert_with(|| {
            (
                PixelShaderElement::new(
                    program.clone(),
                    area,
                    None,
                    1.0,
                    uniforms(layout, values),
                    Kind::Unspecified,
                ),
                bits().collect(),
            )
        });
        if !entry.1.iter().copied().eq(bits()) {
            entry.1.clear();
            entry.1.extend(bits());
            entry.0.update_uniforms(uniforms(layout, values));
        }
        entry.0.resize(area, None);
        let element = GlesBridge(RescaleRenderElement::from_element(
            entry.0.clone(),
            Point::<i32, Physical>::from((0, 0)),
            placement.zoom,
        ));
        self.target.push(match placement.animation {
            Some(animation) => OutputRenderElements::AnimatedChrome(WindowTransformElement::new(
                Nudged::new(element),
                animation.origin,
                animation.offset,
                animation.scale,
            )),
            None => OutputRenderElements::Background(element),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke(
        &mut self,
        id: Id,
        part: u8,
        path: &Path,
        color: [u8; 4],
        width: f64,
        dash: Option<[f64; 2]>,
        placement: &Placement,
    ) {
        let Some(shaders) = self.shaders else {
            return;
        };
        let half = width / 2.0;
        let color = premultiplied(color);
        let origin = placement.origin;
        let place = |p: CorePoint| [origin.x + p[0], origin.y + p[1]];
        let pieces = outline::pieces(path);
        let count = pieces.len() as u32;
        let before = self.drawn.counts.insert((id, part), count).unwrap_or(0);
        for stale in count..before {
            self.drawn.elements.remove(&(id, part, stale));
        }
        for (index, piece) in pieces.into_iter().enumerate() {
            let (a, b) = (place(piece.segment.a), place(piece.segment.b));
            let local = Local::new(
                [a[0].min(b[0]) - half, a[1].min(b[1]) - half],
                [a[0].max(b[0]) + half, a[1].max(b[1]) + half],
                self.scale,
                placement.zoom,
            );
            let (la, lb) = (local.point(a), local.point(b));
            let previous = piece.previous.map(|segment| {
                let (pa, pb) = (local.point(place(segment.a)), local.point(place(segment.b)));
                [pa[0], pa[1], pb[0], pb[1]]
            });
            let has_previous = if previous.is_some() { 1.0 } else { 0.0 };
            let previous = previous.unwrap_or([0.0; 4]);
            let dash = dash.map_or([0.0; 3], |[on, off]| {
                [
                    local.length(on),
                    local.length(off),
                    local.length(piece.segment.start),
                ]
            });
            let half_width = local.length(half);
            let aa = local.px as f32;
            let values = [
                la[0],
                la[1],
                lb[0],
                lb[1],
                previous[0],
                previous[1],
                previous[2],
                previous[3],
                has_previous,
                half_width,
                aa,
                color[0],
                color[1],
                color[2],
                color[3],
                dash[0],
                dash[1],
                dash[2],
            ];
            self.shader(
                (id, part, index as u32),
                &shaders.stroke,
                STROKE_UNIFORMS,
                local.area,
                &values,
                placement,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        id: Id,
        part: u8,
        index: u32,
        rect: Rect,
        radius: f64,
        ellipse: bool,
        color: [u8; 4],
        placement: &Placement,
    ) {
        let area = Fill {
            rect,
            radius,
            ellipse,
        };
        self.area(id, part, index, &area, 0.0, color, placement);
    }

    #[allow(clippy::too_many_arguments)]
    fn area(
        &mut self,
        id: Id,
        part: u8,
        index: u32,
        area: &Fill,
        ring: f64,
        color: [u8; 4],
        placement: &Placement,
    ) {
        let Some(shaders) = self.shaders else {
            return;
        };
        let origin = placement.origin;
        let rect = area.rect;
        let min = [origin.x + rect.x, origin.y + rect.y];
        let max = [min[0] + rect.w, min[1] + rect.h];
        let local = Local::new(
            [min[0] - ring, min[1] - ring],
            [max[0] + ring, max[1] + ring],
            self.scale,
            placement.zoom,
        );
        let (low, high) = (local.point(min), local.point(max));
        let color = premultiplied(color);
        let ellipse = if area.ellipse { 1.0 } else { 0.0 };
        let (radius, ring, aa) = (
            local.length(area.radius),
            local.length(ring),
            local.px as f32,
        );
        let values = [
            low[0],
            low[1],
            high[0] - low[0],
            high[1] - low[1],
            ring,
            radius,
            ellipse,
            aa,
            color[0],
            color[1],
            color[2],
            color[3],
        ];
        self.shader(
            (id, part, index),
            &shaders.fill,
            FILL_UNIFORMS,
            local.area,
            &values,
            placement,
        );
    }

    fn outline(
        &mut self,
        id: Id,
        stroke_part: u8,
        outline: &Outline,
        style: &Style,
        placement: &Placement,
    ) {
        match &outline.ring {
            Some(ring) => self.area(
                id,
                PART_RING,
                0,
                ring,
                style.width / 2.0,
                style.color.0,
                placement,
            ),
            None => self.stroke(
                id,
                stroke_part,
                &outline.path,
                style.color.0,
                style.width,
                None,
                placement,
            ),
        }
        if let Some(fill) = &outline.fill {
            self.area(
                id,
                PART_FILL,
                0,
                fill,
                0.0,
                style.color.with_alpha(FILL_OPACITY).0,
                placement,
            );
        }
    }

    fn buffer(
        &mut self,
        buffer: &MemoryRenderBuffer,
        at: CorePoint,
        placement: &Placement,
    ) -> Option<()> {
        let location: Point<f64, Physical> =
            Point::<f64, Logical>::from((placement.origin.x + at[0], placement.origin.y + at[1]))
                .to_physical(self.scale);
        let element = MemoryRenderBufferRenderElement::from_buffer(
            self.renderer,
            location,
            buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        )
        .ok()?;
        let element = PixelSnapRescaleElement::from_element(
            element,
            Point::<i32, Physical>::from((0, 0)),
            placement.zoom,
        );
        self.target.push(match placement.animation {
            Some(animation) => {
                OutputRenderElements::AnimatedDecoration(WindowTransformElement::new(
                    element,
                    animation.origin,
                    animation.offset,
                    animation.scale,
                ))
            }
            None => OutputRenderElements::Decoration(element),
        });
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn live(
        &self,
        id: Id,
        text: &str,
        typeset: &Typeset,
        font_size: f64,
        look: Look,
        editing: bool,
        runs: &[RunMark],
    ) -> Option<(MemoryRenderBuffer, Rect)> {
        let mut texts = self.texts.borrow_mut();
        let view = texts.view(id, text, typeset, font_size, self.text_scale, editing)?;
        let frame = view.frame()?;
        Some((view.raster(look, runs)?.clone(), frame))
    }

    fn chip(
        &mut self,
        chip: &Chip,
        at: impl FnOnce(f64, f64) -> CorePoint,
        placement: &Placement,
    ) -> Option<Rect> {
        let (buffer, width, height, pad) = if chip.live {
            let look = Look {
                color: chip.text_color,
                backing: None,
                cursor: true,
                dim: false,
            };
            let (buffer, frame) = self.live(
                chip.id,
                chip.text,
                &Typeset {
                    kind: TextKind::Prose,
                    fit: Fit::default(),
                },
                chip.font_size,
                look,
                true,
                &[],
            )?;
            (buffer, frame.w, frame.h, LIVE_PAD)
        } else {
            let label = self.labels.get(
                (chip.id, chip.part),
                chip.text,
                chip.font_size,
                chip.text_color,
                self.text_scale,
            )?;
            (label.buffer.clone(), label.width, label.height, chip.pad)
        };
        let (width, height) = (width + 2.0 * pad[0], height + 2.0 * pad[1]);
        self.chip_reach = [
            self.chip_reach[0].max(width),
            self.chip_reach[1].max(height),
        ];
        let [x, y] = at(width, height);
        let back = Rect::new(x, y, width, height);
        self.buffer(&buffer, [x + pad[0], y + pad[1]], placement)?;
        self.fill(
            chip.id, chip.part, 0, back, 6.0, false, chip.back, placement,
        );
        Some(back)
    }

    fn note(
        &mut self,
        item: &Item,
        shape: &Shape,
        outlined: Option<f64>,
        placement: &Placement,
    ) -> Option<()> {
        let Shape::Note {
            at,
            text,
            style,
            file,
            ..
        } = shape
        else {
            return None;
        };
        let editing = self.editing == Some(item.id);
        let dim = |color| dimmed(color, item.broken);
        let look = Look {
            color: dim(match style {
                NoteStyle::Plain => item.style.color.0,
                NoteStyle::Sticky => NOTE_INK,
            }),
            backing: (*style == NoteStyle::Plain).then_some(dim(NOTE_BACKING)),
            cursor: editing,
            dim: item.broken,
        };
        let (buffer, frame) = self.live(
            item.id,
            text,
            &Typeset::of(shape),
            item.style.font_size,
            look,
            editing,
            &item.runs,
        )?;
        let rect = frame.translate(at[0], at[1]);
        if let Some(file) = file
            .as_deref()
            .filter(|_| item.broken || outlined.is_some())
        {
            let name = file.rsplit('/').next().unwrap_or(file);
            self.chip(
                &Chip {
                    id: item.id,
                    live: false,
                    part: PART_BADGE,
                    text: name,
                    font_size: (item.style.font_size * LINK_SIZE).max(6.0),
                    text_color: HINT_TEXT,
                    back: if item.broken { BROKEN_BACK } else { LINK_BACK },
                    pad: TITLE_PAD,
                },
                |width, height| [rect.right() - width, rect.y - TITLE_GAP - height],
                placement,
            );
        }
        if let Some(ui) = outlined {
            if !editing {
                let at = edit::note_handles(&rect).map(|(_, at)| at);
                self.handles(&at, ui, placement);
            }
            let margin = 3.0 * ui / placement.zoom;
            self.outline_rect(
                OUTLINE_SELECTION,
                rect.inflate(margin, margin),
                true,
                ui,
                placement,
            );
        }
        self.buffer(&buffer, [rect.x, rect.y], placement);
        if *style == NoteStyle::Sticky {
            let [r, g, b, _] = item.style.color.0;
            self.card(item.id, rect, CARD_RADIUS, dim([r, g, b, 255]), placement);
        }
        Some(())
    }

    fn card(&mut self, id: Id, rect: Rect, radius: f64, color: [u8; 4], placement: &Placement) {
        self.fill(id, PART_FILL, 0, rect, radius, false, color, placement);
        for (index, drop, spread, alpha) in [(1, 2.0, 0.0, 60), (2, 5.0, 1.0, 30)] {
            self.fill(
                id,
                PART_FILL,
                index,
                rect.translate(0.0, drop).inflate(spread, spread),
                radius + spread,
                false,
                [0, 0, 0, alpha],
                placement,
            );
        }
    }

    fn laser(&mut self, trail: &[CorePoint], head: CorePoint, ui: f64, placement: &Placement) {
        let unit = ui / placement.zoom;
        let [r, g, b] = LASER;
        for (index, radius, alpha) in [(0, 5.0, 255), (1, 11.0, 70)] {
            let radius = radius * unit;
            self.fill(
                LASER_ID,
                PART_FILL,
                index,
                Rect::new(
                    head[0] - radius,
                    head[1] - radius,
                    2.0 * radius,
                    2.0 * radius,
                ),
                0.0,
                true,
                [r, g, b, alpha],
                placement,
            );
        }
        let split = trail.len() / 2;
        let mut recent: Vec<CorePoint> = trail[split..].to_vec();
        recent.push(head);
        for (part, points, alpha, width) in [
            (PART_STROKE, &recent[..], 170, 4.0),
            (
                PART_PREVIEW,
                &trail[..(split + 1).min(trail.len())],
                80,
                3.0,
            ),
        ] {
            if points.len() < 2 {
                let drawn = self.drawn.counts.remove(&(LASER_ID, part)).unwrap_or(0);
                for index in 0..drawn {
                    self.drawn.elements.remove(&(LASER_ID, part, index));
                }
                continue;
            }
            let path = Path {
                points: points.to_vec(),
                closed: false,
            };
            self.stroke(
                LASER_ID,
                part,
                &path,
                [r, g, b, alpha],
                width * unit,
                None,
                placement,
            );
        }
    }

    fn shape(
        &mut self,
        id: Id,
        shape: &Shape,
        style: &Style,
        placement: &Placement,
    ) -> Option<Rect> {
        let mut title_rect = None;
        let live = self.editing == Some(id);
        if let Shape::Frame {
            rect,
            slot: Some(slot),
            ..
        } = shape
        {
            let (right, top) = (rect.right(), rect.y);
            self.chip(
                &Chip {
                    id,
                    live: false,
                    part: PART_BADGE,
                    text: &slot.to_string(),
                    font_size: style.font_size,
                    text_color: HINT_TEXT,
                    back: ACCENT,
                    pad: TITLE_PAD,
                },
                |width, height| [right - width, top - TITLE_GAP - height],
                placement,
            );
        }
        if let Shape::Frame { rect, title, .. } = shape
            && (live || !title.is_empty())
        {
            let (x, top) = (rect.x, rect.y);
            let opaque = Color([style.color.0[0], style.color.0[1], style.color.0[2], 255]);
            title_rect = self.chip(
                &Chip {
                    id,
                    live,
                    part: PART_TITLE,
                    text: title,
                    font_size: style.font_size,
                    text_color: TITLE_TEXT,
                    back: opaque.0,
                    pad: TITLE_PAD,
                },
                |_, height| [x, top - TITLE_GAP - height],
                placement,
            );
        }
        if let Shape::Rect { rect, label, .. } | Shape::Ellipse { rect, label, .. } = shape
            && (live || !label.is_empty())
        {
            let [r, g, b, _] = style.color.0;
            let center = [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0];
            title_rect = self.chip(
                &Chip {
                    id,
                    live,
                    part: PART_LABEL,
                    text: label,
                    font_size: style.font_size,
                    text_color: [r, g, b, 255],
                    back: LABEL_BACK,
                    pad: LABEL_PAD,
                },
                |width, height| [center[0] - width / 2.0, center[1] - height / 2.0],
                placement,
            );
        }
        let outline = outline::outline(shape)?;
        self.outline(id, PART_STROKE, &outline, style, placement);
        title_rect
    }

    fn triangle(
        &mut self,
        id: Id,
        index: u32,
        corners: [CorePoint; 3],
        color: [u8; 4],
        placement: &Placement,
    ) {
        let Some(shaders) = self.shaders else {
            return;
        };
        let origin = placement.origin;
        let placed = corners.map(|p| [origin.x + p[0], origin.y + p[1]]);
        let bounds = bounds_of(&placed);
        let local = Local::new(
            [bounds.x, bounds.y],
            [bounds.right(), bounds.bottom()],
            self.scale,
            placement.zoom,
        );
        let [a, b, c] = placed.map(|p| local.point(p));
        let color = premultiplied(color);
        let aa = local.px as f32;
        let values = [
            a[0], a[1], b[0], b[1], c[0], c[1], aa, color[0], color[1], color[2], color[3],
        ];
        self.shader(
            (id, PART_HEAD, index),
            &shaders.head,
            HEAD_UNIFORMS,
            local.area,
            &values,
            placement,
        );
    }

    fn connector(
        &mut self,
        id: Id,
        routed: &Routed,
        shape: &Shape,
        style: &Style,
        covered: &[Rect],
        placement: &Placement,
    ) -> Option<Rect> {
        let Shape::Connector {
            heads,
            dashed,
            label,
            ..
        } = shape
        else {
            return None;
        };
        let size = (3.2 * style.width).max(10.0);
        let both = *heads == Heads::Both;
        let mut label_rect = None;
        let live = self.editing == Some(id);
        if live || !label.is_empty() {
            let site = route::label_site(routed, covered);
            let lift = style.width / 2.0 + 6.0;
            let [r, g, b, _] = style.color.0;
            label_rect = self.chip(
                &Chip {
                    id,
                    live,
                    part: PART_LABEL,
                    text: label,
                    font_size: style.font_size,
                    text_color: [r, g, b, 255],
                    back: LABEL_BACK,
                    pad: LABEL_PAD,
                },
                |width, height| {
                    let beside = site.horizontal && width > site.room - 12.0;
                    [
                        site.at[0] - width / 2.0,
                        if beside {
                            site.at[1] - lift - height
                        } else {
                            site.at[1] - height / 2.0
                        },
                    ]
                },
                placement,
            );
        }
        for (index, at_end) in [(0, true), (1, false)] {
            if (at_end || both)
                && let Some(corners) = route::head(&routed.points, at_end, size)
            {
                self.triangle(id, index, corners, style.color.0, placement);
            }
        }
        let inset = size * 0.8;
        let path = Path {
            points: route::trimmed(&routed.points, if both { inset } else { 0.0 }, inset),
            closed: false,
        };
        let dash = dashed.then(|| [(3.0 * style.width).max(8.0), (2.2 * style.width).max(6.0)]);
        self.stroke(
            id,
            PART_STROKE,
            &path,
            style.color.0,
            style.width,
            dash,
            placement,
        );
        label_rect
    }

    fn handles(&mut self, at: &[CorePoint], ui: f64, placement: &Placement) {
        let unit = ui / placement.zoom;
        let side = HANDLE * unit;
        for (index, at) in at.iter().enumerate() {
            self.fill(
                SELECTION_ID,
                PART_HANDLE,
                index as u32,
                Rect::new(at[0] - side / 2.0, at[1] - side / 2.0, side, side),
                2.0 * unit,
                false,
                ACCENT,
                placement,
            );
        }
    }

    fn outline_rect(
        &mut self,
        index: u32,
        rect: Rect,
        dashed: bool,
        ui: f64,
        placement: &Placement,
    ) {
        let unit = ui / placement.zoom;
        let path = Path {
            points: rect.corners().to_vec(),
            closed: true,
        };
        let key = SELECTION_ID - u64::from(index.min(OUTLINE_MARQUEE));
        self.stroke(
            key,
            PART_OUTLINE,
            &path,
            ACCENT,
            if dashed { 1.5 * unit } else { 3.0 * unit },
            dashed.then_some([6.0 * unit, 4.0 * unit]),
            placement,
        );
    }

    fn selection(&mut self, shape: &Shape, style: &Style, ui: f64, placement: &Placement) {
        let unit = ui / placement.zoom;
        let at: Vec<CorePoint> = edit::handles(shape).into_iter().map(|(_, at)| at).collect();
        self.handles(&at, ui, placement);
        let margin = style.width / 2.0 + 5.0 * unit;
        self.outline_rect(
            OUTLINE_SELECTION,
            shape.bounds().inflate(margin, margin),
            true,
            ui,
            placement,
        );
    }

    fn item(&mut self, scene: &mut Scene, item: &Item, shape: &Shape, placement: &Placement) {
        self.chip_reach = [0.0; 2];
        let selected = (scene.selected == [item.id]).then_some(scene.ui);
        let label = match (shape, scene.wires.get(&item.id)) {
            (Shape::Connector { .. }, Some(routed)) => {
                if let (Some(ui), [first, .., last]) = (selected, &routed.points[..]) {
                    self.handles(&[*first, *last], ui, placement);
                }
                self.connector(
                    item.id,
                    routed,
                    shape,
                    &item.style,
                    scene.covered,
                    placement,
                )
            }
            (Shape::Connector { .. }, None) => None,
            (Shape::Note { .. }, _) => {
                let editing = (self.editing == Some(item.id)).then_some(scene.ui);
                self.note(item, shape, selected.or(editing), placement);
                None
            }
            _ => {
                if let Some(ui) = selected {
                    self.selection(shape, &item.style, ui, placement);
                }
                self.shape(item.id, shape, &item.style, placement)
            }
        };
        scene.painted.push(Painted {
            id: item.id,
            label,
            chip_reach: self.chip_reach,
        });
    }
}

struct Scene<'a> {
    painted: Vec<Painted>,
    wires: &'a HashMap<Id, Routed>,
    covered: &'a [Rect],
    selected: &'a [Id],
    ui: f64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_attached<R: DriftRenderer>(
    target: &mut Vec<OutputRenderElements<R>>,
    annotations: &mut Annotations,
    renderer: &mut R,
    window: u64,
    placement: &Placement,
    output: &str,
    scale: Scale<f64>,
    text_scale: i32,
) {
    if !annotations
        .shown()
        .iter()
        .any(|item| item.layer == Layer::Attached(window))
    {
        return;
    }
    let mut cache = std::mem::take(&mut annotations.render);
    let items: Vec<(&Item, &Shape)> = annotations
        .shown()
        .iter()
        .rev()
        .filter(|item| item.layer == Layer::Attached(window))
        .map(|item| (item, annotations.local_shape(item)))
        .collect();
    let wires = HashMap::new();
    let mut scene = Scene {
        painted: Vec::new(),
        wires: &wires,
        covered: &[],
        selected: annotations.chrome(),
        ui: annotations.ui_scale,
    };
    let (shaders, drawn, labels) = cache.parts(output);
    let mut painter = Painter {
        target,
        shaders,
        drawn,
        labels,
        texts: &annotations.texts,
        editing: annotations.editing.as_ref().map(|editing| editing.id),
        renderer,
        scale,
        text_scale,
        chip_reach: [0.0; 2],
    };
    for (item, shape) in items {
        painter.item(&mut scene, item, shape, placement);
    }
    let painted = scene.painted;
    annotations.render = cache;
    annotations.remember(painted);
}

fn top_chip<R: DriftRenderer>(state: &DriftWm, painter: &mut Painter<R>, output: &Output) {
    let Some(text) = state.annotation_top_chip(output) else {
        return;
    };
    let text = text.as_ref();
    let screen = Placement {
        origin: Point::from((0.0, 0.0)),
        zoom: 1.0,
        animation: None,
    };
    let width = f64::from(output_logical_size(output).w);
    painter.chip(
        &Chip {
            id: PICK_ID,
            live: false,
            part: PART_HINT,
            text,
            font_size: 15.0 * state.annotations.ui_scale,
            text_color: HINT_TEXT,
            back: HINT_BACK,
            pad: HINT_PAD,
        },
        |chip_width, _| [(width - chip_width) / 2.0, HINT_TOP],
        &screen,
    );
}

fn pick_overlay<R: DriftRenderer>(
    state: &DriftWm,
    painter: &mut Painter<R>,
    output: &Output,
    canvas: &Placement,
) {
    let Some(pick) = &state.annotations.pick else {
        return;
    };
    let ui = state.annotations.ui_scale;
    let screen = Placement {
        origin: Point::from((0.0, 0.0)),
        zoom: 1.0,
        animation: None,
    };
    let size = output_logical_size(output);
    let (width, height) = (f64::from(size.w), f64::from(size.h));
    let locked = state.annotations.locked;
    match &pick.pick.mode {
        PickMode::Draw { tool, style, fill } => {
            let shape = pick.press.and_then(|from| {
                if tool.is_stroke() {
                    tools::from_stroke(&pick.stroke)
                } else {
                    tools::from_drag(*tool, from, pick.cursor, *fill)
                }
            });
            if let Some(outline) = shape.as_ref().and_then(outline::outline) {
                painter.outline(PICK_ID, PART_PREVIEW, &outline, style, canvas);
            }
        }
        PickMode::Connect {
            style,
            route: path,
            heads,
            dashed,
        } => {
            let to = match &pick.candidate {
                Some(Candidate::Item(id)) => Anchor::Item(*id),
                Some(Candidate::Window(window)) => Anchor::Window(window.id),
                None => Anchor::Point(pick.cursor),
            };
            let preview = pick
                .from
                .filter(|from| *from != to)
                .map(|from| Shape::Connector {
                    from,
                    to,
                    route: *path,
                    heads: *heads,
                    dashed: *dashed,
                    label: String::new(),
                });
            if let Some(shape) = preview
                && let Some(plan) = state.annotation_plan(&shape, Layer::Above)
            {
                let routed = route::route_all(&[plan], &[]).remove(0);
                painter.connector(PICK_ID, &routed, &shape, style, &[], canvas);
            }
        }
        PickMode::Place { size } => painter.outline_rect(
            OUTLINE_CANDIDATE,
            crate::driftly::annotations::placed(*size, pick.cursor),
            false,
            ui,
            canvas,
        ),
        PickMode::Target { .. } => {}
    }
    let candidate = match &pick.candidate {
        Some(Candidate::Window(window)) => Some(window.rect),
        Some(Candidate::Item(id)) => state
            .annotations
            .item(*id)
            .and_then(|item| state.annotation_canvas_shape(item))
            .map(|shape| shape.bounds()),
        None => None,
    };
    if let Some(rect) = candidate {
        let margin = 4.0 / canvas.zoom;
        painter.outline_rect(
            OUTLINE_CANDIDATE,
            rect.inflate(margin, margin),
            true,
            ui,
            canvas,
        );
    }
    if !locked {
        painter.fill(
            PICK_ID,
            PART_DIM,
            0,
            Rect::new(0.0, 0.0, width, height),
            0.0,
            false,
            DIM,
            &screen,
        );
    }
}

fn menu_overlay<R: DriftRenderer>(painter: &mut Painter<R>, menu: &MenuState, ui: f64) {
    let screen = Placement {
        origin: Point::from((0.0, 0.0)),
        zoom: 1.0,
        animation: None,
    };
    for text in &menu.texts {
        let Some(label) = painter.labels.get(
            (MENU_ID, text.key),
            &text.text,
            menu.font_size,
            text.color,
            painter.text_scale,
        ) else {
            continue;
        };
        let buffer = label.buffer.clone();
        painter.buffer(&buffer, text.at, &screen);
    }
    let radius = MENU_RADIUS * ui;
    let inset = MENU_SWATCH_INSET * ui;
    for (index, cell) in menu.cells.iter().enumerate() {
        let Some(color) = cell.swatch else {
            continue;
        };
        let swatch = Fill {
            rect: cell.rect.inflate(-inset, -inset),
            radius,
            ellipse: false,
        };
        if cell.current {
            painter.area(
                MENU_ID,
                PART_RING,
                index as u32,
                &swatch,
                ui,
                HINT_TEXT,
                &screen,
            );
        }
        painter.area(
            MENU_ID,
            PART_FILL,
            index as u32,
            &swatch,
            0.0,
            color,
            &screen,
        );
    }
    if let Some(cell) = menu.cells.get(menu.cursor) {
        painter.fill(
            MENU_ID,
            PART_HANDLE,
            0,
            cell.rect,
            radius,
            false,
            MENU_HOVER,
            &screen,
        );
    }
    for (index, cell) in menu.cells.iter().enumerate() {
        if cell.current && cell.swatch.is_none() {
            painter.fill(
                MENU_ID,
                PART_LABEL,
                index as u32,
                cell.rect,
                radius,
                false,
                ACCENT,
                &screen,
            );
        }
    }
    painter.fill(
        MENU_ID,
        PART_HINT,
        0,
        menu.panel,
        MENU_PANEL_RADIUS * ui,
        false,
        MENU_BACK,
        &screen,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn layers<R: DriftRenderer>(
    state: &mut DriftWm,
    renderer: &mut R,
    output: &Output,
    camera: Point<f64, Logical>,
    zoom: f64,
    scale: Scale<f64>,
) -> (Vec<OutputRenderElements<R>>, Vec<OutputRenderElements<R>>) {
    let obstacles = state.annotation_obstacles();
    let wires = if state.annotations.hidden {
        HashMap::new()
    } else {
        state.annotation_wires_around(&obstacles)
    };
    let covered: Vec<Rect> = obstacles.iter().map(|obstacle| obstacle.rect).collect();
    let view = View {
        output,
        camera,
        zoom,
        scale,
    };
    let layers = (
        layer_elements(state, renderer, &view, Layer::Above, &wires, &[]),
        layer_elements(state, renderer, &view, Layer::Below, &wires, &covered),
    );
    forget_gone_outputs(state);
    layers
}

fn forget_gone_outputs(state: &mut DriftWm) {
    if state.annotations.render.outputs.len() <= state.space.outputs().count() {
        return;
    }
    let live: Vec<String> = state.space.outputs().map(Output::name).collect();
    state
        .annotations
        .render
        .outputs
        .retain(|name, _| live.contains(name));
}

struct View<'a> {
    output: &'a Output,
    camera: Point<f64, Logical>,
    zoom: f64,
    scale: Scale<f64>,
}

fn layer_elements<R: DriftRenderer>(
    state: &mut DriftWm,
    renderer: &mut R,
    view: &View,
    layer: Layer,
    wires: &HashMap<Id, Routed>,
    covered: &[Rect],
) -> Vec<OutputRenderElements<R>> {
    let View {
        output,
        camera,
        zoom,
        scale,
    } = *view;
    let size = output_logical_size(output);
    let visible = Rect::new(
        camera.x,
        camera.y,
        f64::from(size.w) / zoom,
        f64::from(size.h) / zoom,
    );
    let mut cache = std::mem::take(&mut state.annotations.render);
    let items: Vec<(&Item, &Shape)> = state
        .annotations
        .shown()
        .iter()
        .rev()
        .filter(|item| item.layer == layer && state.annotation_in_view(item, wires, &visible, zoom))
        .map(|item| (item, state.annotations.local_shape(item)))
        .collect();
    let picking = layer == Layer::Above && state.annotations.pick.is_some();
    let noticing = layer == Layer::Above
        && (state.annotations.notice.is_some() || state.annotations.mode.is_some());
    let pointing = layer == Layer::Above && state.annotations.laser.is_some();
    let group = (layer == Layer::Above)
        .then(|| state.annotation_group_bounds(wires))
        .flatten();
    let marquee = state.annotations.marquee.filter(|_| layer == Layer::Above);
    let menu = state
        .annotations
        .menu
        .as_ref()
        .filter(|menu| layer == Layer::Above && menu.output == output.name());
    if items.is_empty()
        && !picking
        && !noticing
        && !pointing
        && group.is_none()
        && marquee.is_none()
        && menu.is_none()
    {
        state.annotations.render = cache;
        return Vec::new();
    }
    let placement = Placement {
        origin: Point::from((-camera.x, -camera.y)),
        zoom,
        animation: None,
    };
    let output_name = output.name();
    let text_scale = state.decoration_scale;
    let mut scene = Scene {
        painted: Vec::new(),
        wires,
        covered,
        selected: state.annotations.chrome(),
        ui: state.annotations.ui_scale,
    };
    let mut elements = Vec::new();
    let (shaders, drawn, labels) = cache.parts(&output_name);
    let mut painter = Painter {
        target: &mut elements,
        shaders,
        drawn,
        labels,
        texts: &state.annotations.texts,
        editing: state.annotations.editing.as_ref().map(|editing| editing.id),
        renderer,
        scale,
        text_scale,
        chip_reach: [0.0; 2],
    };
    if let Some(menu) = menu {
        menu_overlay(&mut painter, menu, state.annotations.ui_scale);
    }
    if layer == Layer::Above
        && let Some(laser) = &state.annotations.laser
        && let Some(pointer) = state.seat.get_pointer()
    {
        let trail: Vec<CorePoint> = laser.trail.iter().map(|(at, _)| *at).collect();
        let head = pointer.current_location();
        painter.laser(
            &trail,
            [head.x, head.y],
            state.annotations.ui_scale,
            &placement,
        );
    }
    if picking || noticing {
        top_chip(state, &mut painter, output);
    }
    if picking {
        pick_overlay(state, &mut painter, output, &placement);
    }
    let ui = state.annotations.ui_scale;
    if let Some(area) = marquee {
        painter.outline_rect(OUTLINE_MARQUEE, area, true, ui, &placement);
    }
    if let Some(area) = group {
        let margin = 5.0 * ui / zoom;
        painter.outline_rect(
            OUTLINE_GROUP,
            area.inflate(margin, margin),
            true,
            ui,
            &placement,
        );
    }
    for (item, shape) in &items {
        painter.item(&mut scene, item, shape, &placement);
    }
    let painted = scene.painted;
    state.annotations.render = cache;
    state.annotations.remember(painted);
    elements
}
