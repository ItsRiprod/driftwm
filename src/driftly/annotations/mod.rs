pub mod code;
pub mod editing;
pub mod editor;
pub mod highlight;
pub mod input;
pub mod ipc;
pub mod lists;
pub mod markdown;
pub mod marks;
pub mod menu;
pub mod mode;
pub mod notice;
pub mod rewrite;
pub mod standins;
pub mod text;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::time::Instant;

use driftly_core::edit::{self, Handle};
use driftly_core::fence;
use driftly_core::model::{
    Anchor, Id, Item, Layer, MAX_ITEMS, Point, Rect, Shape, bounds_of, validate_items,
};
use driftly_core::outline::{Path, distance_to_path};
use driftly_core::patch::Patch;
use driftly_core::protocol::{Pick, Resolved, WindowRef};
use driftly_core::route::{self, End, Obstacle, Plan, Routed, Target};
use smithay::backend::renderer::gles::GlesPixelProgram;
use smithay::backend::renderer::gles::element::PixelShaderElement;
use smithay::utils::{Logical, Point as SmithayPoint};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::Layer as WlrLayer;

use crate::decorations::DecorationHit;
use crate::input::{HitKind, PinnedChrome};
use crate::state::{DriftWm, StageWindow};
use driftwm::stage::ElementId;
use driftwm::window_ext::WindowExt;

pub const RESERVED_IDS: u64 = u64::MAX - 16;
pub const SELECTION_ID: u64 = u64::MAX;
pub const PICK_ID: u64 = u64::MAX - 1;
pub const LASER_ID: u64 = u64::MAX - 2;
pub const ACCENT: [u8; 4] = [10, 132, 255, 255];
const HIT_REACH: f64 = 4.0;
const HANDLE_REACH: f64 = 9.0;
const OVERDRAW: f64 = 8.0;
const ANTIALIAS_PX: f64 = 2.0;

pub type ElementKey = (Id, u8, u32);

pub fn placed(size: [f64; 2], at: Point) -> Rect {
    Rect::new(
        at[0] - size[0] / 2.0,
        at[1] - size[1] / 2.0,
        size[0],
        size[1],
    )
}

pub(crate) fn shows_at(_: &StageWindow, hit: HitKind) -> bool {
    !matches!(hit, HitKind::Decoration(DecorationHit::ResizeBorder(_)))
}

pub struct Shaders {
    pub stroke: GlesPixelProgram,
    pub fill: GlesPixelProgram,
    pub head: GlesPixelProgram,
}

#[derive(Default)]
pub struct OutputCache {
    pub elements: HashMap<ElementKey, (PixelShaderElement, Vec<u32>)>,
    pub counts: HashMap<(Id, u8), u32>,
}

impl OutputCache {
    fn retain(&mut self, keep: &impl Fn(Id) -> bool) {
        self.elements.retain(|(id, ..), _| keep(*id));
        self.counts.retain(|(id, _), _| keep(*id));
    }
}

#[derive(Default)]
pub struct RenderCache {
    pub shaders: Option<Option<Shaders>>,
    pub outputs: HashMap<String, OutputCache>,
    pub labels: text::Labels,
}

impl RenderCache {
    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        for output in self.outputs.values_mut() {
            output.retain(&keep);
        }
    }

    pub fn parts(
        &mut self,
        output: &str,
    ) -> (Option<&Shaders>, &mut OutputCache, &mut text::Labels) {
        if !self.outputs.contains_key(output) {
            self.outputs
                .insert(output.to_string(), OutputCache::default());
        }
        let drawn = self
            .outputs
            .get_mut(output)
            .expect("the output cache was just made");
        (
            self.shaders.as_ref().and_then(Option::as_ref),
            drawn,
            &mut self.labels,
        )
    }
}

pub struct Painted {
    pub id: Id,
    pub label: Option<Rect>,
    pub chip_reach: [f64; 2],
}

pub struct Drag {
    pub id: Id,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Candidate {
    Item(Id),
    Window(WindowRef),
}

pub struct PickState {
    pub pick: Pick,
    pub cursor: Point,
    pub press: Option<Point>,
    pub press_window: Option<WindowRef>,
    pub stroke: Vec<Point>,
    pub from: Option<Anchor>,
    pub candidate: Option<Candidate>,
}

pub struct Editing {
    pub id: Id,
    pub repeat: Option<smithay::reexports::calloop::RegistrationToken>,
    pub drag: Option<smithay::reexports::calloop::RegistrationToken>,
}

pub struct Laser {
    pub trail: VecDeque<(Point, Instant)>,
    pub timer: smithay::reexports::calloop::RegistrationToken,
}

pub struct Annotations {
    pub items: Vec<Item>,
    pub selected: Vec<Id>,
    pub ui_scale: f64,
    pub locked: bool,
    pub hidden: bool,
    pub drag: Vec<Drag>,
    pub marquee: Option<Rect>,
    pub pick: Option<PickState>,
    pub editing: Option<Editing>,
    pub laser: Option<Laser>,
    pub menu: Option<menu::MenuState>,
    pub notice: Option<notice::Notice>,
    pub quit_asked: Option<Instant>,
    pub mode: Option<String>,
    pub keys: Vec<mode::ModeKey>,
    pub grab_active: bool,
    pub hovering: bool,
    pub last_click: Option<(Id, Option<Handle>, Instant)>,
    pub clipboard: String,
    pub label_rects: HashMap<Id, Rect>,
    pub chip_reach: HashMap<Id, [f64; 2]>,
    pub texts: RefCell<editor::Texts>,
    pub render: RenderCache,
    pub revision: u64,
    runnable: HashSet<Id>,
    subscribers: Vec<(RawFd, UnixStream)>,
}

impl Default for Annotations {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            selected: Vec::new(),
            ui_scale: 1.0,
            locked: false,
            hidden: false,
            drag: Vec::new(),
            marquee: None,
            pick: None,
            editing: None,
            laser: None,
            menu: None,
            notice: None,
            quit_asked: None,
            mode: None,
            keys: Vec::new(),
            grab_active: false,
            hovering: false,
            last_click: None,
            clipboard: String::new(),
            label_rects: HashMap::new(),
            chip_reach: HashMap::new(),
            texts: RefCell::new(editor::Texts::default()),
            render: RenderCache::default(),
            revision: 0,
            runnable: HashSet::new(),
            subscribers: Vec::new(),
        }
    }
}

fn unreserved(items: &[Item]) -> Result<(), String> {
    if items.iter().any(|item| item.id >= RESERVED_IDS) {
        return Err(format!("item ids must be below {RESERVED_IDS}"));
    }
    Ok(())
}

impl Annotations {
    pub fn set(&mut self, items: Vec<Item>) -> Result<u64, String> {
        validate_items(&items)?;
        unreserved(&items)?;
        let before: HashMap<Id, &Item> = self.items.iter().map(|item| (item.id, item)).collect();
        let changed: HashSet<Id> = items
            .iter()
            .filter(|item| before.get(&item.id) != Some(item))
            .map(|item| item.id)
            .collect();
        Ok(self.replace(items, &changed))
    }

    pub fn patch(&mut self, base: u64, patch: Patch) -> Result<u64, String> {
        if base != self.revision {
            return Err(format!(
                "the items are at revision {}, not {base}",
                self.revision
            ));
        }
        unreserved(&patch.put)?;
        let mut items = std::mem::take(&mut self.items);
        match patch.apply(&mut items) {
            Ok(changed) => Ok(self.replace(items, &changed)),
            Err(error) => {
                self.items = items;
                Err(error)
            }
        }
    }

    pub fn revise(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn replace(&mut self, items: Vec<Item>, changed: &HashSet<Id>) -> u64 {
        let exists: HashSet<Id> = items.iter().map(|item| item.id).collect();
        let unchanged = |id: Id| exists.contains(&id) && !changed.contains(&id);
        self.render.retain(|id| id >= RESERVED_IDS || unchanged(id));
        self.label_rects.retain(|id, _| unchanged(*id));
        self.chip_reach.retain(|id, _| unchanged(*id));
        self.selected.retain(|id| exists.contains(id));
        self.drag.retain(|drag| exists.contains(&drag.id));
        if self
            .editing
            .as_ref()
            .is_some_and(|editing| !exists.contains(&editing.id))
        {
            self.editing = None;
        }
        self.texts.borrow_mut().retain(|id| exists.contains(&id));
        self.runnable.retain(|id| exists.contains(id));
        self.render
            .labels
            .retain(|id| id >= RESERVED_IDS || exists.contains(&id));
        self.items = items;
        self.arrived(|id| changed.contains(&id));
        self.drop_chrome();
        self.revise()
    }

    fn runners(&mut self, runners: Vec<String>) {
        if self.texts.get_mut().set_runners(runners) {
            self.arrived(|_| true);
        }
    }

    fn arrived(&mut self, changed: impl Fn(Id) -> bool) {
        let typing = self.editing.as_ref().map(|editing| editing.id);
        let mut texts = self.texts.borrow_mut();
        for item in self.items.iter().filter(|item| changed(item.id)) {
            texts.arrived(item.id, item.tail && typing != Some(item.id));
            let runs = match &item.shape {
                Shape::Note { text, .. } => fence::run_blocks(text).iter().any(|run| {
                    run.spec
                        .as_ref()
                        .is_ok_and(|spec| fence::runnable(spec, &run.body, texts.runners()))
                }),
                _ => false,
            };
            match runs {
                true => self.runnable.insert(item.id),
                false => self.runnable.remove(&item.id),
            };
        }
    }

    pub fn daemon_connected(&self) -> bool {
        !self.subscribers.is_empty()
    }

    fn runs_shown(&self) -> bool {
        !self.hidden && !self.runnable.is_empty()
    }

    pub fn select(&mut self, ids: Vec<Id>) -> Result<(), String> {
        if ids.len() > MAX_ITEMS {
            return Err(format!("at most {MAX_ITEMS} items can be selected"));
        }
        if let Some(missing) = ids.iter().find(|id| self.item(**id).is_none()) {
            return Err(format!("there is no item {missing}"));
        }
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("an item is selected twice".into());
        }
        self.selected = ids;
        self.drop_chrome();
        Ok(())
    }

    pub fn chrome(&self) -> &[Id] {
        if self.locked || self.hidden {
            &[]
        } else {
            &self.selected
        }
    }

    pub fn shown(&self) -> &[Item] {
        if self.hidden { &[] } else { &self.items }
    }

    pub fn remember(&mut self, painted: Vec<Painted>) {
        for Painted {
            id,
            label,
            chip_reach,
        } in painted
        {
            match label {
                Some(rect) => self.label_rects.insert(id, rect),
                None => self.label_rects.remove(&id),
            };
            self.chip_reach.insert(id, chip_reach);
        }
    }

    pub fn drop_chrome(&mut self) {
        self.render.retain(|id| id < RESERVED_IDS);
    }

    pub fn item(&self, id: Id) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn is_editing(&self, id: Id) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.id == id)
    }

    pub fn local_shape<'a>(&'a self, item: &'a Item) -> &'a Shape {
        self.drag
            .iter()
            .find(|drag| drag.id == item.id)
            .map_or(&item.shape, |drag| &drag.shape)
    }
}

impl DriftWm {
    pub(crate) fn annotation_window(&self, id: u64) -> Option<(&StageWindow, Rect, f64)> {
        let element = self.stage.window_by_id(ElementId(id))?;
        let position = self.stage.position_of(element)?;
        let (x, y) = (position.x(), position.y());
        match element {
            StageWindow::Client(window) => {
                if self.is_pinned(window) {
                    return None;
                }
                let size = window.geometry().size;
                let rect = Rect::new(x, y, f64::from(size.w), f64::from(size.h));
                Some((element, rect, f64::from(self.window_ssd_bar(element))))
            }
            StageWindow::Suspended(standin) => {
                let size = standin.size.get();
                let bar = f64::from(self.window_ssd_bar(element));
                let body = Rect::new(x, y, f64::from(size.w), f64::from(size.h));
                Some(if standin.csd {
                    (element, Rect::new(x, y - bar, body.w, body.h + bar), 0.0)
                } else {
                    (element, body, bar)
                })
            }
        }
    }

    pub(crate) fn annotation_window_ref(&self, id: u64) -> Option<WindowRef> {
        let (element, rect, _) = self.annotation_window(id)?;
        let csd = match element {
            StageWindow::Client(window) => window
                .wl_surface()
                .is_some_and(|surface| self.surface_is_csd(&surface)),
            StageWindow::Suspended(standin) => standin.csd,
        };
        Some(WindowRef {
            id,
            app_id: element.app_id_or_class().unwrap_or_default(),
            title: element.window_title().unwrap_or_default(),
            rect,
            csd,
        })
    }

    fn annotation_window_frame(&self, id: u64) -> Option<Rect> {
        let (_, rect, bar) = self.annotation_window(id)?;
        let visual = self.animated_visual(
            ElementId(id),
            SmithayPoint::<f64, Logical>::from((rect.x, rect.y)),
            (rect.w, rect.h).into(),
        );
        Some(Rect::new(
            visual.loc.x,
            visual.loc.y - bar,
            visual.size.w,
            visual.size.h + bar,
        ))
    }

    pub(crate) fn annotation_origin(&self, item: &Item) -> Option<Point> {
        match item.layer {
            Layer::Below | Layer::Above => Some([0.0, 0.0]),
            Layer::Attached(window) => self
                .annotation_window(window)
                .map(|(_, rect, _)| [rect.x, rect.y]),
        }
    }

    pub(crate) fn annotation_canvas_shape(&self, item: &Item) -> Option<Shape> {
        let origin = self.annotation_origin(item)?;
        let mut shape = self.annotations.local_shape(item).clone();
        shape.translate(origin[0], origin[1]);
        Some(shape)
    }

    pub(crate) fn annotation_rect(&self, item: &Item) -> Option<Rect> {
        let shape = self.annotation_canvas_shape(item)?;
        match &shape {
            Shape::Connector { .. } => None,
            Shape::Note { at, text, .. } => Some(
                self.annotations
                    .texts
                    .borrow_mut()
                    .view(
                        item.id,
                        text,
                        &editor::Typeset::of(&shape),
                        item.style.font_size,
                        self.decoration_scale,
                        self.annotations.is_editing(item.id),
                    )?
                    .frame()?
                    .translate(at[0], at[1]),
            ),
            _ => {
                let half = item.style.width / 2.0;
                Some(shape.bounds().inflate(half, half))
            }
        }
    }

    fn annotation_end(&self, anchor: &Anchor) -> Option<End> {
        match anchor {
            Anchor::Point(p) => Some(End::Point(*p)),
            Anchor::Window(id) => Some(End::Rect {
                rect: self.annotation_window_frame(*id)?,
                target: Target::Window(*id),
            }),
            Anchor::Item(id) => Some(End::Rect {
                rect: self.annotation_rect(self.annotations.item(*id)?)?,
                target: Target::Item(*id),
            }),
        }
    }

    pub(crate) fn annotation_obstacles(&self) -> Vec<Obstacle> {
        self.stage
            .entries()
            .filter(|entry| !entry.pinned)
            .filter_map(|entry| {
                let id = self.stage.id_of(entry.window)?.0;
                Some(Obstacle {
                    rect: self.annotation_window_frame(id)?,
                    target: Target::Window(id),
                })
            })
            .collect()
    }

    pub(crate) fn annotation_plan(&self, shape: &Shape, layer: Layer) -> Option<Plan> {
        let Shape::Connector {
            from, to, route, ..
        } = shape
        else {
            return None;
        };
        Some(Plan {
            from: self.annotation_end(from)?,
            to: self.annotation_end(to)?,
            route: *route,
            avoid: layer == Layer::Below,
        })
    }

    pub(crate) fn annotation_wires(&self) -> HashMap<Id, Routed> {
        self.annotation_wires_around(&self.annotation_obstacles())
    }

    pub(crate) fn annotation_wires_around(&self, obstacles: &[Obstacle]) -> HashMap<Id, Routed> {
        let planned: Vec<(Id, Plan)> = self
            .annotations
            .items
            .iter()
            .filter_map(|item| {
                let shape = self.annotations.local_shape(item);
                Some((item.id, self.annotation_plan(shape, item.layer)?))
            })
            .collect();
        if planned.is_empty() {
            return HashMap::new();
        }
        let plans: Vec<Plan> = planned.iter().map(|(_, plan)| *plan).collect();
        let routed = route::route_all(&plans, obstacles);
        planned.into_iter().map(|(id, _)| id).zip(routed).collect()
    }

    pub(crate) fn annotation_bounds(
        &self,
        item: &Item,
        wires: &HashMap<Id, Routed>,
    ) -> Option<Rect> {
        let half = item.style.width / 2.0;
        let mut bounds = match &item.shape {
            Shape::Connector { .. } => bounds_of(&wires.get(&item.id)?.points).inflate(half, half),
            _ => self.annotation_rect(item)?,
        };
        if let (Some(label), Some(origin)) = (
            self.annotations.label_rects.get(&item.id),
            self.annotation_origin(item),
        ) {
            bounds = bounds.union(&label.translate(origin[0], origin[1]));
        }
        Some(bounds)
    }

    pub(crate) fn annotation_in_view(
        &self,
        item: &Item,
        wires: &HashMap<Id, Routed>,
        view: &Rect,
        zoom: f64,
    ) -> bool {
        if self.annotations.is_editing(item.id) || self.annotations.chrome().contains(&item.id) {
            return true;
        }
        let [width, height] = match self.annotations.chip_reach.get(&item.id) {
            Some(reach) => *reach,
            None if item.has_caption() => return true,
            None => [0.0; 2],
        };
        let slack = OVERDRAW + ANTIALIAS_PX / zoom;
        self.annotation_bounds(item, wires)
            .is_none_or(|bounds| bounds.inflate(width + slack, height + slack).overlaps(view))
    }

    pub(crate) fn annotation_query(&self) -> Vec<Resolved> {
        let wires = self.annotation_wires();
        self.annotations
            .items
            .iter()
            .map(|item| Resolved {
                id: item.id,
                origin: self.annotation_origin(item),
                bounds: self.annotation_bounds(item, &wires),
                ends: wires
                    .get(&item.id)
                    .and_then(|routed| match routed.points[..] {
                        [first, .., last] => Some([first, last]),
                        _ => None,
                    }),
                selected: self.annotations.selected.contains(&item.id),
            })
            .collect()
    }

    pub(crate) fn annotation_group_bounds(&self, wires: &HashMap<Id, Routed>) -> Option<Rect> {
        let chosen = self.annotations.chrome();
        if chosen.len() < 2 {
            return None;
        }
        chosen
            .iter()
            .filter_map(|id| self.annotation_bounds(self.annotations.item(*id)?, wires))
            .reduce(|a, b| a.union(&b))
    }

    fn stacking(&self, id: ElementId) -> Option<usize> {
        self.stage
            .entries()
            .position(|entry| self.stage.id_of(entry.window) == Some(id))
    }

    fn annotation_layer_reachable(
        &self,
        layer: Layer,
        screen: SmithayPoint<f64, Logical>,
        canvas: SmithayPoint<f64, Logical>,
    ) -> bool {
        if self
            .active_output()
            .is_none_or(|output| self.is_output_fullscreen(&output))
        {
            return false;
        }
        if self
            .layer_surface_under(screen, canvas, &[WlrLayer::Overlay, WlrLayer::Top])
            .is_some()
            || self.pinned_window_under(screen, canvas).is_some()
            || !matches!(self.pinned_decoration_under(screen), PinnedChrome::Miss)
        {
            return false;
        }
        let top = self
            .topmost_under(canvas, shows_at)
            .map(|(element, _)| self.stage.id_of(&element).and_then(|id| self.stacking(id)));
        match layer {
            Layer::Above => true,
            Layer::Attached(window) => match top {
                None => true,
                Some(top) => self.stacking(ElementId(window)) >= top && top.is_some(),
            },
            Layer::Below => {
                top.is_none()
                    && self.canvas_layer_under(canvas).is_none()
                    && self.surface_under(canvas, Some(true)).is_none()
            }
        }
    }

    fn annotation_paint_order(&self) -> Vec<&Item> {
        let items = self.annotations.shown();
        let mut attached: Vec<(usize, &Item)> = items
            .iter()
            .filter_map(|item| match item.layer {
                Layer::Attached(window) => Some((self.stacking(ElementId(window))?, item)),
                _ => None,
            })
            .collect();
        attached.sort_by_key(|(stack, _)| *stack);
        let layer = |wanted: Layer| items.iter().filter(move |item| item.layer == wanted);
        layer(Layer::Below)
            .chain(attached.into_iter().map(|(_, item)| item))
            .chain(layer(Layer::Above))
            .collect()
    }

    pub(crate) fn annotation_under(
        &self,
        screen: SmithayPoint<f64, Logical>,
        canvas: SmithayPoint<f64, Logical>,
    ) -> Option<Id> {
        let reach = HIT_REACH / self.zoom();
        let point = [canvas.x, canvas.y];
        let wires = self.annotation_wires();
        self.annotation_paint_order()
            .into_iter()
            .rev()
            .find(|item| {
                let Some(shape) = self.annotation_canvas_shape(item) else {
                    return false;
                };
                let on_wire = wires.get(&item.id).is_some_and(|routed| {
                    let path = Path {
                        points: routed.points.clone(),
                        closed: false,
                    };
                    distance_to_path(&path, point) <= item.style.width / 2.0 + reach
                });
                let on_note = matches!(item.shape, Shape::Note { .. })
                    && self
                        .annotation_rect(item)
                        .is_some_and(|rect| rect.contains(point));
                let on_ink = match shape {
                    Shape::Frame { .. } => edit::on_line(&shape, &item.style, point, reach),
                    _ => edit::hit(&shape, &item.style, point, reach),
                };
                (self.annotation_label_at(item, point) || on_note || on_wire || on_ink)
                    && self.annotation_layer_reachable(item.layer, screen, canvas)
            })
            .map(|item| item.id)
    }

    pub(crate) fn annotation_label_at(&self, item: &Item, point: Point) -> bool {
        self.annotation_origin(item).is_some_and(|origin| {
            self.annotations
                .label_rects
                .get(&item.id)
                .is_some_and(|rect| rect.translate(origin[0], origin[1]).contains(point))
        })
    }

    fn annotation_frame_grip(&self, item: &Item, point: Point) -> bool {
        let reach = HIT_REACH / self.zoom();
        self.annotation_label_at(item, point)
            || self
                .annotation_canvas_shape(item)
                .is_some_and(|shape| edit::on_line(&shape, &item.style, point, reach))
    }

    fn annotation_frame_grip_under(
        &self,
        screen: SmithayPoint<f64, Logical>,
        canvas: SmithayPoint<f64, Logical>,
    ) -> Option<Id> {
        let point = [canvas.x, canvas.y];
        self.annotation_paint_order()
            .into_iter()
            .rev()
            .find(|item| {
                matches!(item.shape, Shape::Frame { .. })
                    && !matches!(item.layer, Layer::Attached(_))
                    && self.annotation_frame_grip(item, point)
            })
            .filter(|_| self.annotation_layer_reachable(Layer::Above, screen, canvas))
            .map(|item| item.id)
    }

    pub(crate) fn annotation_containing(
        &self,
        screen: SmithayPoint<f64, Logical>,
        canvas: SmithayPoint<f64, Logical>,
        except: Id,
    ) -> Option<Id> {
        let reach = HIT_REACH / self.zoom();
        let point = [canvas.x, canvas.y];
        self.annotations
            .shown()
            .iter()
            .filter(|item| item.id != except)
            .filter_map(|item| Some((item, self.annotation_rect(item)?.inflate(reach, reach))))
            .filter(|(item, rect)| {
                let held = match item.shape {
                    Shape::Frame { .. } => self.annotation_frame_grip(item, point),
                    _ => rect.contains(point),
                };
                held && self.annotation_layer_reachable(item.layer, screen, canvas)
            })
            .min_by(|a, b| (a.1.w * a.1.h).total_cmp(&(b.1.w * b.1.h)))
            .map(|(item, _)| item.id)
    }

    pub(crate) fn annotation_handle_under(
        &self,
        screen: SmithayPoint<f64, Logical>,
        canvas: SmithayPoint<f64, Logical>,
    ) -> Option<(Id, Handle, Point)> {
        let [id] = self.annotations.selected[..] else {
            return None;
        };
        let item = self.annotations.item(id)?;
        let shape = self.annotation_canvas_shape(item)?;
        let reach = HANDLE_REACH * self.annotations.ui_scale / self.zoom();
        let point = [canvas.x, canvas.y];
        let handle = match self.annotation_wires().get(&item.id) {
            Some(routed) => [
                (Handle::End, routed.points.last()?),
                (Handle::Start, routed.points.first()?),
            ]
            .into_iter()
            .find(|(_, at)| (at[0] - point[0]).hypot(at[1] - point[1]) <= reach)
            .map(|(handle, at)| (handle, *at))?,
            None if matches!(shape, Shape::Note { .. }) => {
                let origin = self.annotation_origin(item)?;
                let drawn = self.annotation_rect(item)?;
                let (handle, _) = edit::nearest(edit::note_handles(&drawn), point, reach)?;
                let local = drawn.translate(-origin[0], -origin[1]);
                edit::note_handles(&local)
                    .into_iter()
                    .find(|(candidate, _)| *candidate == handle)?
            }
            None => {
                let handle = edit::handle_at(&shape, point, reach)?;
                edit::handles(self.annotations.local_shape(item))
                    .into_iter()
                    .find(|(candidate, _)| *candidate == handle)?
            }
        };
        self.annotation_layer_reachable(item.layer, screen, canvas)
            .then_some((item.id, handle.0, handle.1))
    }
}
