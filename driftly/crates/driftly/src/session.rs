mod actions;
mod links;
mod runs;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use driftly_core::model::{
    Anchor, Color, Heads, Id, Item, Layer, MAX_NOTE, MIN_NOTE, NoteStyle, Point, Rect, Route,
    SLOTS, Shape, Style,
};
use driftly_core::protocol::{
    Change, Event, Menu, Pick, PickMode, Picked, Request, Resolved, Response, SelectMode, WindowRef,
};
use driftly_core::tiling::{self, Direction};
use driftly_core::tools::Tool;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{Binding, Board, Object, Placement, SavedWindow, Snapshot, Store, valid_name};
use crate::command::{
    ArrowArgs, BoardAction, Command, FitTarget, Flag, FrameAction, FrameTarget, Geometry, LayerArg,
    MarkArgs, NoteArgs, Reply, SetArgs, Switch, Target, flip,
};
use crate::compositor::{Compositor, StateInfo, WindowInfo};
use crate::config::Config;
use crate::daemon::{Msg, Responder};
use crate::frame::{self, Frame, View};
use crate::history::{History, Placeholder};
use crate::paths::Places;
use crate::published::Published;
use crate::snapshot::{self, Resolution};

const DUPLICATE_OFFSET: f64 = 24.0;
const FIT_MARGIN: f64 = 80.0;
const DEFAULT_BOARD: &str = "default";
const FRAME_SPACING: f64 = 200.0;

#[derive(Default)]
struct Pen {
    color: Option<Color>,
    width: Option<f64>,
    route: Option<Route>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    board: Option<String>,
    scale: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unsaved: BTreeMap<String, String>,
}

struct NewMark {
    tool: Tool,
    layer: Option<LayerArg>,
    fill: bool,
    title: String,
    color: Color,
    width: f64,
}

struct NewArrow {
    route: Route,
    heads: Heads,
    dashed: bool,
    label: String,
    color: Color,
    width: f64,
    above: bool,
}

enum Action {
    Draw(NewMark),
    Connect(NewArrow),
    Around(NewMark),
    Select,
    Remove,
    Attach(Vec<Id>),
    Paste(Box<Snapshot>),
    Actions,
}

struct Pending {
    token: u64,
    action: Action,
    reply: Responder,
}

#[derive(Clone, Copy)]
struct Jump {
    frame: Id,
    before: (Point, f64),
    landed: (Point, f64),
}

pub struct Session {
    config: Config,
    config_error: Option<String>,
    warnings: Vec<String>,
    compositor: Compositor,
    published: Published,
    store: Store<Board>,
    saved: Store<Snapshot>,
    board: Board,
    name: String,
    selection: Vec<Id>,
    pen: Pen,
    history: History,
    pending: Option<Pending>,
    naming: Option<(Id, Responder)>,
    actions: Option<(u64, Vec<Command>)>,
    typing: Option<Id>,
    files: links::Files,
    runs: runs::Ledger,
    state: PathBuf,
    next_token: u64,
    windows: Vec<WindowInfo>,
    dirty: bool,
    chosen_scale: Option<f64>,
    fresh: Option<Id>,
    locked: bool,
    hide: bool,
    laser: bool,
    jumps: HashMap<String, Jump>,
    mirrored: [Option<[i64; 2]>; SLOTS as usize],
    pub quit: bool,
}

fn respond(reply: &Responder, result: Result<Value, String>) {
    reply.send(&match result {
        Ok(value) => Reply::Ok(value),
        Err(error) => Reply::Err(error),
    });
}

fn recolor(object: &mut Object, color: Color, highlighter: f64) {
    let freehand = matches!(object.shape, Shape::Freehand { .. });
    object.color = if freehand && color.0[3] == 255 {
        color.with_alpha(highlighter)
    } else {
        color
    };
}

#[derive(Clone, Copy)]
enum Setting {
    Color,
    Width,
    Fill,
    Size,
    Style,
    Wrap,
    MaxHeight,
    Line,
    Attach,
}

impl Setting {
    fn fits(self, shape: &Shape) -> bool {
        match self {
            Setting::Color => true,
            Setting::Width => !matches!(shape, Shape::Note { .. }),
            Setting::Fill => shape.clone().set_fill(true),
            Setting::Size | Setting::Style | Setting::Wrap | Setting::MaxHeight => {
                matches!(shape, Shape::Note { .. })
            }
            Setting::Line => matches!(shape, Shape::Connector { .. }),
            Setting::Attach => !matches!(shape, Shape::Connector { .. }),
        }
    }
}

#[derive(Default)]
struct Restyle {
    color: Option<Color>,
    width: Option<f64>,
    fill: Option<bool>,
    font: Option<f64>,
    style: Option<NoteStyle>,
    wrap: Option<Option<f64>>,
    max_height: Option<Option<f64>>,
    route: Option<Route>,
    heads: Option<Heads>,
    dashed: Option<bool>,
}

impl Restyle {
    fn rerouted(&self) -> bool {
        self.route.is_some() || self.heads.is_some() || self.dashed.is_some()
    }

    fn settings(&self) -> impl Iterator<Item = Setting> {
        [
            (self.color.is_some(), Setting::Color),
            (self.width.is_some(), Setting::Width),
            (self.fill.is_some(), Setting::Fill),
            (self.font.is_some(), Setting::Size),
            (self.style.is_some(), Setting::Style),
            (self.wrap.is_some(), Setting::Wrap),
            (self.max_height.is_some(), Setting::MaxHeight),
            (self.rerouted(), Setting::Line),
        ]
        .into_iter()
        .filter_map(|(given, setting)| given.then_some(setting))
    }

    fn fits(&self, shape: &Shape) -> bool {
        self.settings().any(|setting| setting.fits(shape))
    }

    fn apply(&self, object: &mut Object, highlighter: f64) {
        if let Some(color) = self.color {
            recolor(object, color, highlighter);
        }
        if let Some(width) = self.width
            && Setting::Width.fits(&object.shape)
        {
            object.width = width;
        }
        if let Some(fill) = self.fill {
            object.shape.set_fill(fill);
        }
        match &mut object.shape {
            Shape::Note {
                style,
                wrap,
                max_height,
                ..
            } => {
                object.font = self.font.or(object.font);
                *style = self.style.unwrap_or(*style);
                *wrap = self.wrap.unwrap_or(*wrap);
                *max_height = self.max_height.unwrap_or(*max_height);
            }
            Shape::Connector {
                route,
                heads,
                dashed,
                ..
            } => {
                *route = self.route.unwrap_or(*route);
                *heads = self.heads.unwrap_or(*heads);
                *dashed = self.dashed.unwrap_or(*dashed);
            }
            _ => {}
        }
    }
}

fn note_extent(text: &str, what: &str) -> Result<Option<f64>, String> {
    if text == "auto" {
        return Ok(None);
    }
    match text.parse::<f64>() {
        Ok(value) if (MIN_NOTE..=MAX_NOTE).contains(&value) => Ok(Some(value)),
        _ => Err(format!(
            "'{text}' is not a {what}: use auto or a number from {MIN_NOTE} to {MAX_NOTE}"
        )),
    }
}

fn reselect(current: &[Id], ids: &[Id], mode: SelectMode) -> Vec<Id> {
    let mut selection = match mode {
        SelectMode::Replace => Vec::new(),
        SelectMode::Add | SelectMode::Toggle => current.to_vec(),
    };
    for id in ids {
        match selection.iter().position(|kept| kept == id) {
            Some(index) if mode == SelectMode::Toggle => {
                selection.remove(index);
            }
            Some(_) => {}
            None => selection.push(*id),
        }
    }
    selection
}

fn attach_to(object: &mut Object, from: Point, window: &WindowRef) {
    object
        .shape
        .translate(from[0] - window.rect.x, from[1] - window.rect.y);
    object.placement = Placement::Attached(binding_of(window));
    object.around.clear();
    if let Shape::Frame { pad, .. } = &mut object.shape {
        *pad = 0.0;
    }
}

fn binding_of(window: &WindowRef) -> Binding {
    Binding {
        app_id: window.app_id.clone(),
        title: window.title.clone(),
        at: None,
        saved: None,
        window: Some(window.id),
    }
}

fn follow(binding: &mut Binding, window: &WindowInfo) -> bool {
    let mut touched = false;
    let (app_id, title) = (
        window.app_id.clone().unwrap_or_default(),
        window.title.clone().unwrap_or_default(),
    );
    if !window.suspended && (binding.app_id != app_id || binding.title != title) {
        binding.app_id = app_id;
        binding.title = title;
        touched = true;
    }
    let at = Some(tiling::center(&window.rect()));
    if binding.at != at {
        binding.at = at;
        touched = true;
    }
    touched
}

fn bound_window(windows: &[WindowInfo], binding: &Binding) -> Option<u64> {
    let app = |window: &&WindowInfo| window.app_id.as_deref().unwrap_or_default() == binding.app_id;
    let away = |window: &WindowInfo| {
        binding.at.map_or(0.0, |at| {
            let middle = tiling::center(&window.rect());
            (middle[0] - at[0]).hypot(middle[1] - at[1])
        })
    };
    windows
        .iter()
        .filter(app)
        .find(|window| {
            !window.suspended && window.title.as_deref().unwrap_or_default() == binding.title
        })
        .or_else(|| {
            windows
                .iter()
                .filter(app)
                .filter(|window| window.suspended)
                .min_by(|a, b| away(a).total_cmp(&away(b)).then(a.id.cmp(&b.id)))
        })
        .map(|window| window.id)
}

fn hint(action: &Action) -> &'static str {
    match action {
        Action::Draw(mark) => match mark.tool {
            Tool::Rect => "Drag over what to box  ·  Esc cancels",
            Tool::Ellipse => "Drag over what to circle  ·  Esc cancels",
            Tool::Underline => "Drag along what to underline  ·  Esc cancels",
            Tool::Freehand => "Hold the button and draw  ·  Esc cancels",
            Tool::Frame => "Drag out the frame  ·  Esc cancels",
        },
        Action::Connect(_) => "Click or drag from the start to the end  ·  Esc cancels",
        Action::Around(_) => "Click each window to frame, then press Enter  ·  Esc cancels",
        Action::Select => "Click an annotation to select it  ·  Esc cancels",
        Action::Remove => "Click an annotation to delete it  ·  Esc cancels",
        Action::Attach(_) => "Click the window to attach to  ·  Esc cancels",
        Action::Paste(_) => "Click where the frame goes, or press Enter  ·  Esc cancels",
        Action::Actions => "Click an annotation for its actions  ·  Esc cancels",
    }
}

impl Session {
    pub fn start(
        config: Config,
        config_error: Option<String>,
        tx: Sender<Msg>,
    ) -> Result<Self, String> {
        let mut compositor = Compositor::connect()?;
        let places = Places::user()?;
        let saved: Saved = std::fs::read_to_string(&places.state)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let name = saved
            .board
            .clone()
            .filter(|name| valid_name(name, "board").is_ok())
            .unwrap_or_else(|| DEFAULT_BOARD.to_string());
        let mirrored = bookmarks(&mut compositor)?;
        let mut session = Self::new(config, config_error, tx, compositor, places, saved);
        session.mirrored = mirrored;
        session.present(session.scale())?;
        session.open(&name);
        session.sync()?;
        Ok(session)
    }

    fn new(
        config: Config,
        config_error: Option<String>,
        tx: Sender<Msg>,
        compositor: Compositor,
        places: Places,
        saved: Saved,
    ) -> Self {
        let chosen_scale = saved.scale.filter(|scale| (0.25..=8.0).contains(scale));
        Self {
            config,
            config_error,
            warnings: Vec::new(),
            compositor,
            published: Published::default(),
            store: Store::new(places.boards),
            saved: Store::new(places.frames),
            board: Board::default(),
            name: String::new(),
            selection: Vec::new(),
            pen: Pen::default(),
            history: History::default(),
            pending: None,
            naming: None,
            actions: None,
            typing: None,
            runs: runs::Ledger::new(crate::runs::Runs::new(places.runs, tx.clone())),
            state: places.state,
            files: links::Files::new(tx, saved.unsaved),
            next_token: 1,
            windows: Vec::new(),
            dirty: false,
            chosen_scale,
            fresh: None,
            locked: false,
            hide: false,
            laser: false,
            jumps: HashMap::new(),
            mirrored: [None; SLOTS as usize],
            quit: false,
        }
    }

    fn scale(&self) -> f64 {
        self.chosen_scale.unwrap_or(self.config.scale)
    }

    fn present(&mut self, scale: f64) -> Result<(), String> {
        self.compositor.request(&Request::Ui {
            scale,
            code_theme: self.config.code_theme,
            runners: crate::runs::languages(&self.config.runners),
        })?;
        let defaults = &self.config.defaults;
        self.compositor.request(&Request::Tiling {
            auto: defaults.auto_tile,
            gap: defaults.space_gap,
            padding: defaults.frame_padding,
        })?;
        Ok(())
    }

    fn reload_config(&mut self) -> Result<(), String> {
        match Config::read() {
            Ok(config) => {
                self.config = config;
                self.config_error = None;
            }
            Err(error) => {
                self.config_error = Some(error);
                return Ok(());
            }
        }
        self.present(self.scale())?;
        self.sync()
    }

    fn open(&mut self, name: &str) {
        let (board, warning) = self.store.load(name);
        self.warnings.extend(warning);
        self.board = board;
        self.name = name.to_string();
        self.selection.clear();
        self.history.clear();
        self.dirty = false;
        self.jumps.clear();
        self.typing = None;
        self.rebind();
        self.load_links();
    }

    fn remember(&mut self) {
        let path = self.state.clone();
        let saved = Saved {
            board: Some(self.name.clone()),
            scale: self.chosen_scale,
            unsaved: self.files.unsaved(),
        };
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                std::fs::write(&path, serde_json::to_string(&saved).unwrap_or_default())
            });
        if let Err(e) = written {
            self.warnings
                .push(format!("cannot write {}: {e}", path.display()));
        }
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        match self.store.save(&self.name, &self.board) {
            Ok(()) => self.dirty = false,
            Err(error) => {
                if !self.warnings.contains(&error) {
                    self.warnings.push(error);
                }
            }
        }
    }

    fn checkpoint(&mut self) {
        self.history.record(&self.board.objects);
        self.dirty = true;
    }

    fn rebind(&mut self) -> bool {
        let windows = std::mem::take(&mut self.windows);
        let mut changed = false;
        let mut touched = false;
        for binding in self.board.objects.iter_mut().flat_map(Object::bindings_mut) {
            let before = binding.window;
            let open = before.and_then(|id| windows.iter().find(|window| window.id == id));
            match open {
                Some(window) => touched |= follow(binding, window),
                None => binding.window = bound_window(&windows, binding),
            }
            changed |= binding.window != before;
        }
        self.windows = windows;
        self.dirty |= touched;
        changed
    }

    fn item(&self, object: &Object) -> Option<Item> {
        let layer = match &object.placement {
            Placement::Below => Layer::Below,
            Placement::Above => Layer::Above,
            Placement::Attached(binding) => Layer::Attached(binding.window?),
        };
        let mut shape = object.shape.clone();
        if !object.around.is_empty() {
            let bound: Vec<u64> = object
                .around
                .iter()
                .filter_map(|binding| binding.window)
                .collect();
            if bound.is_empty() {
                return None;
            }
            if let Shape::Frame { around, .. } = &mut shape {
                *around = bound;
            }
        }
        if let Shape::Connector { from, to, .. } = &mut shape {
            for (anchor, binding) in [from, to].into_iter().zip(&object.anchors) {
                if let Anchor::Window(window) = anchor {
                    *window = binding.as_ref()?.window?;
                }
            }
        }
        Some(Item {
            id: object.id,
            layer,
            shape,
            style: Style {
                color: object.color,
                width: (object.width * self.scale()).clamp(0.5, 64.0),
                font_size: (object.font.unwrap_or(self.config.defaults.title_size) * self.scale())
                    .clamp(6.0, 200.0),
            },
            broken: self.files.broken(&object.shape).is_some(),
            runs: self.runs.marks(object.id),
            tail: self.runs.tail(object.id),
        })
    }

    fn sync(&mut self) -> Result<(), String> {
        let board = &self.board;
        self.typing = self.typing.filter(|id| board.object(*id).is_some());
        if self.runs.watching() {
            self.follow_blocks();
        }
        self.reconcile_links(None);
        let items: Vec<Item> = self
            .board
            .objects
            .iter()
            .filter_map(|object| self.item(object))
            .collect();
        let (locked, board) = (self.locked, &self.board);
        self.selection
            .retain(|id| !locked && board.object(*id).is_some());
        self.refresh_newly_selected();
        let shown = self
            .selection
            .iter()
            .copied()
            .filter(|id| items.iter().any(|item| item.id == *id))
            .collect();
        self.published.publish(&mut self.compositor, items)?;
        self.compositor.request(&Request::Select { ids: shown })?;
        self.mirror();
        Ok(())
    }

    fn publish_only(&mut self, ids: &[Id]) -> Result<(), String> {
        let items = ids
            .iter()
            .filter_map(|id| self.board.object(*id))
            .filter_map(|object| self.item(object))
            .collect();
        match self.published.publish_only(&mut self.compositor, items)? {
            true => Ok(()),
            false => self.sync(),
        }
    }

    fn mirror(&mut self) {
        for slot in 1..=SLOTS {
            let wanted = match self.board.numbered(slot).map(|object| object.id) {
                Some(id) => match self.frame_rect(id) {
                    Ok(rect) => Some(tiling::center(&rect).map(|v| v.round() as i64)),
                    Err(_) => continue,
                },
                None => None,
            };
            let known = &mut self.mirrored[usize::from(slot - 1)];
            if *known == wanted {
                continue;
            }
            let name = slot.to_string();
            let request = match wanted {
                Some([x, y]) => json!({ "Bookmark": { "name": name, "to": [x, -y] } }),
                None => json!({ "Bookmark": { "name": name, "delete": true } }),
            };
            match self.compositor.driftwm(&request) {
                Ok(_) => *known = wanted,
                Err(error) => {
                    let warning = format!("cannot sync bookmark {slot} with its frame: {error}");
                    if !self.warnings.contains(&warning) {
                        self.warnings.push(warning);
                    }
                }
            }
        }
    }

    fn targets(&self, target: Target) -> Result<Vec<Id>, String> {
        match target {
            Target::Ids(ids) => {
                let mut unique = Vec::new();
                for id in ids {
                    if self.board.object(id).is_none() {
                        return Err(format!("there is no annotation {id}"));
                    }
                    if !unique.contains(&id) {
                        unique.push(id);
                    }
                }
                if unique.is_empty() {
                    return Err("name an annotation by its id or 'selected'".into());
                }
                Ok(unique)
            }
            Target::Selected if self.selection.is_empty() => {
                self.unlocked()?;
                Err("nothing is selected".into())
            }
            Target::Selected => Ok(self.selection.clone()),
            Target::Nothing => Err("name an annotation by its id or 'selected'".into()),
        }
    }

    fn single(&self, target: Target, command: &str) -> Result<Id, String> {
        match self.targets(target)?[..] {
            [id] => Ok(id),
            ref many => Err(format!(
                "{command} works on one annotation at a time; {} are selected",
                many.len()
            )),
        }
    }

    fn color_for(&self, tool: Tool, explicit: Option<&str>) -> Result<Color, String> {
        let defaults = &self.config.defaults;
        let color = match explicit {
            Some(text) => self.config.color(text)?,
            None => match self.pen.color {
                Some(color) => color,
                None if tool == Tool::Frame => self.config.color(&defaults.frame)?,
                None => self.config.color(&defaults.mark)?,
            },
        };
        Ok(if tool == Tool::Freehand && color.0[3] == 255 {
            color.with_alpha(defaults.highlighter_opacity)
        } else {
            color
        })
    }

    fn width_for(&self, tool: Tool, explicit: Option<&str>) -> Result<f64, String> {
        match (explicit, self.pen.width) {
            (Some(text), _) => self.config.width(text),
            (None, Some(width)) => Ok(width),
            (None, None) if tool == Tool::Freehand => Ok(self.config.defaults.highlighter_width),
            (None, None) => self.config.width(&self.config.defaults.width),
        }
    }

    fn window(&mut self, id: u64) -> Result<WindowRef, String> {
        match self.compositor.request(&Request::Window { id })? {
            Response::Window {
                window: Some(window),
            } => Ok(window),
            _ => Err(format!(
                "there is no window {id} that annotations can attach to"
            )),
        }
    }

    fn origins(&mut self, ids: &[Id]) -> Result<Vec<Point>, String> {
        let attached = |board: &Board, id: &Id| {
            matches!(
                board.object(*id).map(|object| &object.placement),
                Some(Placement::Attached(_))
            )
        };
        if !ids.iter().any(|id| attached(&self.board, id)) {
            return Ok(vec![[0.0, 0.0]; ids.len()]);
        }
        let items = self.query()?;
        ids.iter()
            .map(|id| {
                if !attached(&self.board, id) {
                    return Ok([0.0, 0.0]);
                }
                items
                    .iter()
                    .find(|item| item.id == *id)
                    .and_then(|item| item.origin)
                    .ok_or_else(|| format!("annotation {id} is not shown: its window is closed"))
            })
            .collect()
    }

    fn check(&self, object: &Object) -> Result<(), String> {
        let probe = Object {
            id: self.board.next_id,
            around: Vec::new(),
            placement: match object.placement {
                Placement::Above => Placement::Above,
                Placement::Below | Placement::Attached(_) => Placement::Below,
            },
            ..object.clone()
        };
        self.item(&probe)
            .ok_or_else(|| "the annotation cannot be shown".to_string())?
            .validate()
            .map_err(|error| error.replacen(&format!("item {}: ", probe.id), "", 1))
    }

    fn insert(&mut self, mut object: Object) -> Result<Id, String> {
        self.check(&object)?;
        object.id = self.board.next_id;
        self.checkpoint();
        self.board.next_id += 1;
        let id = object.id;
        self.board.objects.push(object);
        self.board.claim(id);
        Ok(id)
    }

    fn add(&mut self, object: Object) -> Result<Id, String> {
        let id = self.insert(object)?;
        self.selection = vec![id];
        self.sync()?;
        Ok(id)
    }

    fn pick(&mut self, action: Action, mode: PickMode, reply: Responder) {
        if let Some(old) = self.pending.take() {
            respond(&old.reply, Err("cancelled".into()));
        }
        let token = self.next_token;
        self.next_token += 1;
        let pick = Pick {
            token,
            mode,
            hint: hint(&action).to_string(),
        };
        match self.compositor.request(&Request::Pick { pick }) {
            Ok(_) => {
                self.pending = Some(Pending {
                    token,
                    action,
                    reply,
                })
            }
            Err(error) => respond(&reply, Err(error)),
        }
    }

    fn mark(&mut self, args: MarkArgs, reply: Responder) -> Result<Option<Value>, String> {
        let new = NewMark {
            tool: args.tool,
            layer: args.layer,
            fill: args.fill,
            title: args.title.unwrap_or_default(),
            color: self.color_for(args.tool, args.color.as_deref())?,
            width: self.width_for(args.tool, args.width.as_deref())?,
        };
        if !new.title.is_empty() && new.tool != Tool::Frame {
            return Err("only a frame has a title".into());
        }
        if new.fill && matches!(new.tool, Tool::Underline | Tool::Freehand) {
            return Err(format!("{} cannot be filled", article(new.tool)));
        }
        let shape = match (args.geometry, new.tool) {
            (None, tool) => {
                let style = Style {
                    color: new.color,
                    width: (new.width * self.scale()).clamp(0.5, 64.0),
                    font_size: 16.0,
                };
                let fill = new.fill;
                self.pick(
                    Action::Draw(new),
                    PickMode::Draw { tool, style, fill },
                    reply,
                );
                return Ok(None);
            }
            (Some(Geometry::Around(ids)), Tool::Frame) if ids.is_empty() => {
                self.pick(Action::Around(new), PickMode::Windows, reply);
                return Ok(None);
            }
            (Some(Geometry::Around(ids)), Tool::Frame) => {
                let windows = ids
                    .into_iter()
                    .map(|id| self.window(id))
                    .collect::<Result<Vec<_>, _>>()?;
                return self.frame_around(new, &windows).map(Some);
            }
            (Some(Geometry::Around(_)), _) => return Err("only a frame fits around windows".into()),
            (Some(Geometry::Points(points)), Tool::Freehand) => Shape::Freehand { points },
            (Some(Geometry::Points(_)), _) => return Err("only freehand takes --points".into()),
            (Some(Geometry::Drag { .. }), Tool::Freehand) => {
                return Err("freehand takes --points, not --from and --to".into());
            }
            (Some(Geometry::Drag { from, to }), Tool::Underline) => Shape::Underline { from, to },
            (Some(Geometry::Drag { from, to }), tool) => {
                let rect = Rect::from_points(from, to);
                match tool {
                    Tool::Ellipse => Shape::Ellipse {
                        rect,
                        fill: new.fill,
                    },
                    Tool::Frame => Shape::Frame {
                        rect,
                        title: new.title.clone(),
                        fill: new.fill,
                        around: Vec::new(),
                        pad: 0.0,
                        slot: None,
                    },
                    _ => Shape::Rect {
                        rect,
                        fill: new.fill,
                    },
                }
            }
        };
        let window = match (args.window, new.layer) {
            (Some(id), None | Some(LayerArg::Attached)) => Some(self.window(id)?),
            (Some(_), Some(_)) => return Err("--window goes with --layer attached".into()),
            (None, Some(LayerArg::Attached)) => {
                return Err("--layer attached needs --window".into());
            }
            (None, _) => None,
        };
        self.place(new, shape, window).map(Some)
    }

    fn place(
        &mut self,
        new: NewMark,
        mut shape: Shape,
        window: Option<WindowRef>,
    ) -> Result<Value, String> {
        let placement = match (new.layer, window) {
            (Some(LayerArg::Above), _) => Placement::Above,
            (Some(LayerArg::Below), _) => Placement::Below,
            (Some(LayerArg::Attached), None) => {
                return Err("start the drag over the window to attach to".into());
            }
            (None, Some(_)) if new.tool == Tool::Frame => Placement::Below,
            (_, Some(window)) => {
                shape.translate(-window.rect.x, -window.rect.y);
                Placement::Attached(binding_of(&window))
            }
            (None, None) => Placement::Below,
        };
        if let Shape::Frame { title, .. } = &mut shape {
            title.clone_from(&new.title);
        }
        let id = self.add(Object {
            id: 0,
            shape,
            color: new.color,
            width: new.width,
            placement,
            around: Vec::new(),
            anchors: [None, None],
            font: None,
        })?;
        Ok(json!({ "id": id }))
    }

    fn frame_around(&mut self, new: NewMark, windows: &[WindowRef]) -> Result<Value, String> {
        let pad = self.config.defaults.frame_padding;
        let rect = windows
            .iter()
            .map(|window| window.rect)
            .reduce(|a, b| a.union(&b))
            .ok_or_else(|| "a frame needs at least one window".to_string())?
            .inflate(pad, pad);
        let id = self.add(Object {
            id: 0,
            shape: Shape::Frame {
                rect,
                title: new.title,
                fill: new.fill,
                around: Vec::new(),
                pad,
                slot: None,
            },
            color: new.color,
            width: new.width,
            placement: Placement::Below,
            around: windows.iter().map(binding_of).collect(),
            anchors: [None, None],
            font: None,
        })?;
        Ok(json!({ "id": id }))
    }

    fn remove(&mut self, ids: Vec<Id>) -> Result<Value, String> {
        self.checkpoint();
        let arrows = self.board.remove(&ids);
        self.sync()?;
        Ok(if arrows.is_empty() {
            json!({ "removed": ids })
        } else {
            json!({ "removed": ids, "arrows": arrows })
        })
    }

    fn duplicate(&mut self, ids: Vec<Id>) -> Result<Value, String> {
        let mut copies = Vec::new();
        for id in ids {
            let mut copy = self
                .board
                .object(id)
                .cloned()
                .ok_or("the annotation is gone")?;
            if !copy.around.is_empty() {
                let origin_rect = self.bounds(id)?;
                copy.around.clear();
                if let Shape::Frame { rect, pad, .. } = &mut copy.shape {
                    *rect = origin_rect;
                    *pad = 0.0;
                }
            }
            copy.shape.translate(DUPLICATE_OFFSET, DUPLICATE_OFFSET);
            self.check(&copy)?;
            copies.push(copy);
        }
        self.checkpoint();
        self.selection = self.board.insert_copies(copies);
        self.sync()?;
        Ok(json!({ "ids": self.selection }))
    }

    fn anchors(
        &mut self,
        shape: &Shape,
        known: &[Option<Binding>; 2],
    ) -> Result<[Option<Binding>; 2], String> {
        let Shape::Connector { from, to, .. } = shape else {
            return Ok([None, None]);
        };
        let mut anchors = [None, None];
        for ((slot, anchor), known) in anchors.iter_mut().zip([from, to]).zip(known) {
            match anchor {
                Anchor::Point(_) => {}
                Anchor::Window(id) => {
                    let kept = known.as_ref().filter(|binding| binding.window == Some(*id));
                    *slot = Some(match kept {
                        Some(binding) => binding.clone(),
                        None => binding_of(&self.window(*id)?),
                    });
                }
                Anchor::Item(id) => match self.board.object(*id).map(|object| &object.shape) {
                    None => return Err(format!("there is no annotation {id}")),
                    Some(Shape::Connector { .. }) => {
                        return Err("an arrow cannot be anchored to another arrow".into());
                    }
                    Some(_) => {}
                },
            }
        }
        Ok(anchors)
    }

    fn connect(&mut self, new: NewArrow, from: Anchor, to: Anchor) -> Result<Value, String> {
        let shape = Shape::Connector {
            from,
            to,
            route: new.route,
            heads: new.heads,
            dashed: new.dashed,
            label: new.label,
        };
        let anchors = self.anchors(&shape, &[None, None])?;
        let id = self.add(Object {
            id: 0,
            shape,
            color: new.color,
            width: new.width,
            placement: if new.above {
                Placement::Above
            } else {
                Placement::Below
            },
            around: Vec::new(),
            anchors,
            font: None,
        })?;
        Ok(json!({ "id": id }))
    }

    fn note(&mut self, args: NoteArgs) -> Result<Value, String> {
        let defaults = &self.config.defaults;
        let role = match args.style {
            NoteStyle::Plain => &defaults.note,
            NoteStyle::Sticky => &defaults.sticky,
        };
        let color = match (args.color.as_deref(), self.pen.color) {
            (Some(text), _) => self.config.color(text)?,
            (None, Some(color)) => color,
            (None, None) => self.config.color(role)?,
        };
        let font = self
            .config
            .size(args.size.as_deref().unwrap_or(&defaults.note_size))?;
        let width = self.config.width(&defaults.width)?;
        let (at, under) = match args.at {
            Some(at) => (at, None),
            None => match self.compositor.request(&Request::Pointer)? {
                Response::Pointer { at, window } => (at, window),
                _ => return Err("bad reply from driftwm".into()),
            },
        };
        let window = match args.window {
            Some(id) => Some(self.window(id)?),
            None => under,
        };
        let (placement, origin) = match (args.layer, window) {
            (Some(LayerArg::Below), _) => (Placement::Below, [0.0, 0.0]),
            (Some(LayerArg::Above), _) => (Placement::Above, [0.0, 0.0]),
            (Some(LayerArg::Attached), None) => {
                return Err("there is no window here to attach the note to".into());
            }
            (_, Some(window)) => (
                Placement::Attached(binding_of(&window)),
                [window.rect.x, window.rect.y],
            ),
            (None, None) => (Placement::Below, [0.0, 0.0]),
        };

        let edit = args.text.is_none();
        let (wrap, max_height) = match args.file {
            Some(_) => self.config.file_note_fit(),
            None => (None, None),
        };
        let mut shape = Shape::Note {
            at: [at[0] - origin[0], at[1] - origin[1]],
            text: String::new(),
            style: args.style,
            wrap: match args.wrap.as_deref() {
                Some(text) => note_extent(text, "wrap width")?,
                None => wrap,
            },
            max_height: match args.max_height.as_deref() {
                Some(text) => note_extent(text, "height cap")?,
                None => max_height,
            },
            file: args.file,
        };
        if let Some(text) = args.text {
            shape.set_text(text);
        }
        let id = self.add(Object {
            id: 0,
            shape,
            color,
            width,
            placement,
            around: Vec::new(),
            anchors: [None, None],
            font: Some(font),
        })?;
        if edit {
            self.fresh = Some(id);
            self.type_into(id)?;
        }
        Ok(json!({ "id": id }))
    }

    fn edited(&mut self, id: Id, text: String) -> Result<(), String> {
        let applied = self.apply_edit(id, text);
        if let Some((_, reply)) = self.naming.take_if(|(naming, _)| *naming == id) {
            let saved = applied
                .clone()
                .and_then(|()| self.refresh())
                .and_then(|()| self.store_frame(id));
            respond(&reply, saved);
        }
        applied
    }

    fn apply_edit(&mut self, id: Id, text: String) -> Result<(), String> {
        let fresh = self.fresh.take_if(|fresh| *fresh == id).is_some();
        let Some(object) = self.board.object(id) else {
            return Ok(());
        };
        let fleeting = matches!(object.shape, Shape::Note { file: None, .. });
        let mut after = object.shape.clone();
        after.set_text(text);
        if fleeting && after.text().unwrap_or_default().trim().is_empty() {
            if fresh {
                self.history.forget();
            } else {
                self.checkpoint();
            }
            self.board.objects.retain(|object| object.id != id);
            self.dirty = true;
            return self.sync();
        }
        if after == object.shape {
            return Ok(());
        }
        if !fresh {
            self.checkpoint();
        }
        if let Some(object) = self.board.object_mut(id) {
            object.shape = after;
        }
        self.dirty = true;
        self.sync()
    }

    fn unlocked(&self) -> Result<(), String> {
        if self.locked {
            return Err("annotations are locked; unlock them to select".into());
        }
        Ok(())
    }

    fn flag(&mut self, flag: Flag, switch: Switch) -> Result<Value, String> {
        let current = match flag {
            Flag::Lock => self.locked,
            Flag::Hide => self.hide,
            Flag::Laser => self.laser,
        };
        let on = match switch {
            Switch::On => true,
            Switch::Off => false,
            Switch::Toggle => !current,
        };
        match flag {
            Flag::Lock => {
                self.compositor.request(&Request::Flags {
                    locked: on,
                    hidden: self.hide,
                })?;
                self.locked = on;
                self.sync()?;
                Ok(json!({ "locked": on }))
            }
            Flag::Hide => {
                self.compositor.request(&Request::Flags {
                    locked: self.locked,
                    hidden: on,
                })?;
                self.hide = on;
                Ok(json!({ "hide": on }))
            }
            Flag::Laser => {
                self.compositor.request(&Request::Laser { on })?;
                self.laser = on;
                Ok(json!({ "laser": on }))
            }
        }
    }

    fn shown_bounds(&mut self, wanted: Option<&[Id]>) -> Result<Rect, String> {
        let items = self.query()?;
        items
            .iter()
            .filter(|item| wanted.is_none_or(|ids| ids.contains(&item.id)))
            .filter_map(|item| item.bounds)
            .reduce(|a, b| a.union(&b))
            .ok_or_else(|| "there is nothing shown to fit the view to".to_string())
    }

    fn view(&mut self) -> Result<View, String> {
        match self.compositor.request(&Request::View)? {
            Response::View {
                output,
                size,
                zoom,
                usable,
                area,
            } => Ok(View {
                output,
                size,
                zoom,
                usable,
                area,
            }),
            _ => Err("bad reply from driftwm".into()),
        }
    }

    fn look(&mut self, view: &View, at: Point, zoom: f64) -> Result<f64, String> {
        let applied = self.compositor.driftwm(&json!({ "Zoom": zoom }))?["Zoom"]
            .as_f64()
            .unwrap_or(zoom);
        let camera = view.camera(at, applied);
        self.compositor
            .driftwm(&json!({ "Camera": [camera[0], -camera[1]] }))?;
        Ok(applied)
    }

    fn fit_to(&mut self, view: &View, bounds: &Rect, margin: f64) -> Result<Value, String> {
        let zoom = view.zoom_to_fit(bounds, margin);
        let at = tiling::center(bounds);
        let applied = self.look(view, at, zoom)?;
        Ok(json!({ "center": [at[0], -at[1]], "zoom": applied, "whole": applied <= zoom + 1e-9 }))
    }

    fn fit(&mut self, what: FitTarget) -> Result<Value, String> {
        let (bounds, margin) = match what {
            FitTarget::Board => (self.shown_bounds(None)?, FIT_MARGIN),
            FitTarget::Selected => {
                let ids = self.targets(Target::Selected)?;
                (self.shown_bounds(Some(&ids))?, FIT_MARGIN)
            }
            FitTarget::Id(id) => match self.board.object(id).map(|object| &object.shape) {
                None => return Err(format!("there is no annotation {id}")),
                Some(Shape::Frame { .. }) => {
                    self.refresh()?;
                    (self.frame_rect(id)?, 0.0)
                }
                Some(_) => (self.shown_bounds(Some(&[id]))?, FIT_MARGIN),
            },
        };
        let view = self.view()?;
        self.fit_to(&view, &bounds, margin)
    }

    fn arrow(&mut self, args: ArrowArgs, reply: Responder) -> Result<Option<Value>, String> {
        let defaults = &self.config.defaults;
        let color = match (args.color.as_deref(), self.pen.color) {
            (Some(text), _) => self.config.color(text)?,
            (None, Some(color)) => color,
            (None, None) => self.config.color(&defaults.arrow)?,
        };
        let width = match (args.width.as_deref(), self.pen.width) {
            (Some(text), _) => self.config.width(text)?,
            (None, Some(width)) => width,
            (None, None) => self.config.width(&defaults.width)?,
        };
        let label = args.label.unwrap_or_default();
        if label.chars().count() > driftly_core::model::MAX_TITLE {
            return Err("that label is too long".into());
        }
        let new = NewArrow {
            route: args.route.or(self.pen.route).unwrap_or(defaults.route),
            heads: args.heads.unwrap_or(Heads::End),
            dashed: args.dashed,
            label,
            color,
            width,
            above: match args.layer {
                None | Some(LayerArg::Below) => false,
                Some(LayerArg::Above) => true,
                Some(LayerArg::Attached) => {
                    return Err("an arrow is below or above windows, not attached".into());
                }
            },
        };
        match args.ends {
            Some((from, to)) => self.connect(new, from, to).map(Some),
            None => {
                let mode = PickMode::Connect {
                    style: Style {
                        color: new.color,
                        width: (new.width * self.scale()).clamp(0.5, 64.0),
                        font_size: 16.0,
                    },
                    route: new.route,
                    heads: new.heads,
                    dashed: new.dashed,
                };
                self.pick(Action::Connect(new), mode, reply);
                Ok(None)
            }
        }
    }

    fn attach(&mut self, ids: Vec<Id>, window: &WindowRef) -> Result<Value, String> {
        let origins = self.origins(&ids)?;
        self.checkpoint();
        for (id, from) in ids.iter().zip(origins) {
            if let Some(object) = self.board.object_mut(*id)
                && Setting::Attach.fits(&object.shape)
            {
                attach_to(object, from, window);
            }
        }
        self.sync()?;
        Ok(json!({ "ids": ids, "window": window.id }))
    }

    fn unfit(&self, ids: &[Id], setting: Setting) -> bool {
        !ids.iter()
            .filter_map(|id| self.board.object(*id))
            .any(|object| setting.fits(&object.shape))
    }

    fn set(&mut self, args: SetArgs, reply: Responder) -> Result<Option<Value>, String> {
        let ids = self.targets(args.target)?;
        let restyle = Restyle {
            color: args
                .color
                .as_deref()
                .map(|text| self.config.color(text))
                .transpose()?,
            width: args
                .width
                .as_deref()
                .map(|text| self.config.width(text))
                .transpose()?,
            fill: args.fill,
            font: args
                .size
                .as_deref()
                .map(|text| self.config.size(text))
                .transpose()?,
            style: args.style,
            wrap: args
                .wrap
                .as_deref()
                .map(|text| note_extent(text, "wrap width"))
                .transpose()?,
            max_height: args
                .max_height
                .as_deref()
                .map(|text| note_extent(text, "height cap"))
                .transpose()?,
            route: args.route,
            heads: args.heads,
            dashed: args.dashed,
        };
        if restyle.fill.is_some() && self.unfit(&ids, Setting::Fill) {
            return Err(match (&ids[..], self.board.object(ids[0])) {
                ([_], Some(object)) => format!("this {} cannot be filled", object.shape.kind()),
                _ => "no selected annotation can be filled".into(),
            });
        }
        if args.window.is_some() && args.layer != Some(LayerArg::Attached) {
            return Err("--window goes with --layer attached".into());
        }
        if restyle.width.is_some() && self.unfit(&ids, Setting::Width) {
            return Err("a note has no line width".into());
        }
        if restyle.font.is_some() && self.unfit(&ids, Setting::Size) {
            return Err("only a note has a text size".into());
        }
        if restyle.style.is_some() && self.unfit(&ids, Setting::Style) {
            return Err("only a note is plain or sticky".into());
        }
        if restyle.wrap.is_some() && self.unfit(&ids, Setting::Wrap) {
            return Err("only a note has a wrap width".into());
        }
        if restyle.max_height.is_some() && self.unfit(&ids, Setting::MaxHeight) {
            return Err("only a note has a height cap".into());
        }
        if restyle.rerouted() && self.unfit(&ids, Setting::Line) {
            return Err("only an arrow has a route, heads and dashes".into());
        }
        let attachable: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| {
                self.board
                    .object(*id)
                    .is_some_and(|object| Setting::Attach.fits(&object.shape))
            })
            .collect();
        let attaching = args.layer == Some(LayerArg::Attached);
        if attaching && attachable.is_empty() {
            return Err("an arrow is below or above windows, not attached".into());
        }
        let window = match args.window {
            Some(id) if attaching => Some(self.window(id)?),
            _ => None,
        };
        let relayer = match args.layer {
            Some(LayerArg::Below) => Some(Placement::Below),
            Some(LayerArg::Above) => Some(Placement::Above),
            Some(LayerArg::Attached) | None => None,
        };
        let moving = relayer.is_some() || window.is_some();
        let origins = if moving {
            self.origins(&ids)?
        } else {
            vec![[0.0, 0.0]; ids.len()]
        };
        let changed: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| {
                self.board.object(*id).is_some_and(|object| {
                    restyle.fits(&object.shape)
                        || relayer.is_some()
                        || window.is_some() && Setting::Attach.fits(&object.shape)
                })
            })
            .collect();
        if !changed.is_empty() {
            self.checkpoint();
            let highlighter = self.config.defaults.highlighter_opacity;
            for (id, from) in ids.iter().zip(origins) {
                let Some(object) = self.board.object_mut(*id) else {
                    continue;
                };
                if restyle.fits(&object.shape) {
                    restyle.apply(object, highlighter);
                }
                if let Some(placement) = &relayer {
                    object.shape.translate(from[0], from[1]);
                    object.placement = placement.clone();
                }
                if let Some(window) = &window
                    && Setting::Attach.fits(&object.shape)
                {
                    attach_to(object, from, window);
                }
            }
            self.sync()?;
        }
        if attaching && window.is_none() {
            let mode = PickMode::Target {
                items: false,
                windows: true,
            };
            self.pick(Action::Attach(attachable), mode, reply);
            return Ok(None);
        }
        let mut answer = json!({ "changed": changed.len(), "ids": changed });
        if let Some(window) = window {
            answer["window"] = json!(window.id);
        }
        Ok(Some(answer))
    }

    fn pen(
        &mut self,
        color: Option<String>,
        width: Option<String>,
        route: Option<Route>,
        reset: bool,
    ) -> Result<Value, String> {
        let color = color
            .as_deref()
            .map(|text| self.config.color(text))
            .transpose()?;
        let width = width
            .as_deref()
            .map(|text| self.config.width(text))
            .transpose()?;
        if reset {
            self.pen = Pen::default();
        }
        self.pen.color = color.or(self.pen.color);
        self.pen.width = width.or(self.pen.width);
        self.pen.route = route.or(self.pen.route);
        let restyle = Restyle {
            color,
            width,
            route,
            ..Restyle::default()
        };
        let fitting: Vec<Id> = self
            .selection
            .iter()
            .copied()
            .filter(|id| {
                self.board
                    .object(*id)
                    .is_some_and(|object| restyle.fits(&object.shape))
            })
            .collect();
        if !fitting.is_empty() {
            self.checkpoint();
            let highlighter = self.config.defaults.highlighter_opacity;
            for id in &fitting {
                if let Some(object) = self.board.object_mut(*id) {
                    restyle.apply(object, highlighter);
                }
            }
            self.sync()?;
        }
        let mut answer = self.pen_json();
        answer["restyled"] = json!(fitting.len());
        Ok(answer)
    }

    fn pen_json(&self) -> Value {
        json!({
            "color": self.pen.color.map(|color| color.to_string()),
            "width": self.pen.width,
            "route": self.pen.route,
        })
    }

    fn restore(&mut self, objects: Vec<Object>) -> Result<(), String> {
        let before = std::mem::replace(&mut self.board.objects, objects);
        self.dirty = true;
        self.rebind();
        self.follow_links(&before);
        self.sync()
    }

    fn board_command(&mut self, action: BoardAction) -> Result<Value, String> {
        match action {
            BoardAction::List => Ok(json!({ "current": self.name, "boards": self.board_names() })),
            BoardAction::Switch { name } | BoardAction::New { name } if name == self.name => {
                Err(format!("'{name}' is already the open board"))
            }
            BoardAction::Switch { name } => {
                valid_name(&name, "board")?;
                if !self.store.exists(&name) {
                    return Err(format!(
                        "there is no board '{name}'; create it with: board new {name}"
                    ));
                }
                self.switch(&name)
            }
            BoardAction::New { name } => {
                valid_name(&name, "board")?;
                if self.store.exists(&name) {
                    return Err(format!("the board '{name}' already exists"));
                }
                self.switch(&name)?;
                self.dirty = true;
                self.save();
                Ok(json!({ "board": name }))
            }
            BoardAction::Save { name, force } => {
                valid_name(&name, "board")?;
                if name != self.name && self.store.exists(&name) && !force {
                    return Err(format!(
                        "the board '{name}' already exists; add --force to overwrite it"
                    ));
                }
                self.store.save(&name, &self.board)?;
                Ok(json!({ "saved": name }))
            }
            BoardAction::Delete { name } => {
                valid_name(&name, "board")?;
                if name == self.name {
                    return Err("the open board cannot be deleted; switch to another first".into());
                }
                self.store.delete(&name)?;
                Ok(json!({ "deleted": name }))
            }
        }
    }

    fn board_names(&self) -> Vec<String> {
        let mut names = self.store.list();
        if !names.contains(&self.name) {
            names.push(self.name.clone());
            names.sort();
        }
        names
    }

    fn switch(&mut self, name: &str) -> Result<Value, String> {
        self.dirty |= !self.store.exists(&self.name) && !self.board.objects.is_empty();
        self.leave_runs();
        self.save();
        self.open(name);
        self.remember();
        self.sync()?;
        Ok(json!({ "board": name }))
    }

    fn list(&self) -> Value {
        let objects: Vec<Value> = self
            .board
            .objects
            .iter()
            .map(|object| {
                let (layer, window, shape) = match &object.placement {
                    Placement::Below => ("below", Value::Null, flip(&object.shape)),
                    Placement::Above => ("above", Value::Null, flip(&object.shape)),
                    Placement::Attached(binding) => (
                        "attached",
                        json!({ "id": binding.window, "app_id": binding.app_id, "title": binding.title }),
                        object.shape.clone(),
                    ),
                };
                json!({
                    "id": object.id,
                    "kind": object.shape.kind(),
                    "layer": layer,
                    "window": window,
                    "around": object.around.iter().map(|binding| binding.window).collect::<Vec<_>>(),
                    "color": object.color.to_string(),
                    "width": object.width,
                    "size": object.font,
                    "shape": shape,
                    "shown": self.item(object).is_some(),
                    "selected": self.selection.contains(&object.id),
                    "broken": self.files.broken(&object.shape),
                })
            })
            .collect();
        json!({ "board": self.name, "objects": objects })
    }

    fn status(&self) -> Value {
        json!({
            "board": self.name,
            "objects": self.board.objects.len(),
            "hidden": self.board.objects.iter().filter(|object| self.item(object).is_none()).map(|object| object.id).collect::<Vec<_>>(),
            "selection": self.selection,
            "pen": self.pen_json(),
            "scale": self.scale(),
            "picking": self.pending.is_some(),
            "locked": self.locked,
            "hide": self.hide,
            "laser": self.laser,
            "undo": self.history.depth().0,
            "redo": self.history.depth().1,
            "unsaved": self.dirty,
            "warnings": self.config_error.iter().chain(&self.warnings).collect::<Vec<_>>(),
        })
    }

    fn run(&mut self, command: Command, reply: &Responder) -> Result<Option<Value>, String> {
        match command {
            Command::Status => Ok(Some(self.status())),
            Command::List => Ok(Some(self.list())),
            Command::Quit => {
                self.quit = true;
                Ok(Some(Value::Null))
            }
            Command::Mark(args) => self.mark(args, reply.clone()),
            Command::Arrow(args) => self.arrow(args, reply.clone()),
            Command::Note(args) if args.file.is_some() => {
                self.note_file(args, links::Placed::Reply(reply.clone()))
            }
            Command::Note(args) => self.note(args).map(Some),
            Command::Edit { target } => {
                let id = self.single(target, "edit")?;
                self.begin_edit(id, reply.clone())
            }
            Command::Link { file, target } => self.link(file, target, reply),
            Command::Unlink { target } => self.unlink(target).map(Some),
            Command::Refresh { ids } => self.refresh_files(ids, reply),
            Command::Open { place, target } => self.open_file(place, target, reply),
            Command::Flag { flag, switch } => self.flag(flag, switch).map(Some),
            Command::Fit { what } => self.fit(what).map(Some),
            Command::Frame { action } => self.frame(action, reply),
            Command::Select { target: None } => {
                self.unlocked()?;
                let mode = PickMode::Target {
                    items: true,
                    windows: false,
                };
                self.pick(Action::Select, mode, reply.clone());
                Ok(None)
            }
            Command::Select {
                target: Some(Target::Nothing),
            } => {
                self.selection.clear();
                self.sync()?;
                Ok(Some(json!({ "selection": self.selection })))
            }
            Command::Select {
                target: Some(target),
            } => {
                self.unlocked()?;
                self.selection = self.targets(target)?;
                self.sync()?;
                Ok(Some(json!({ "selection": self.selection })))
            }
            Command::Remove { target: None } => {
                let mode = PickMode::Target {
                    items: true,
                    windows: false,
                };
                self.pick(Action::Remove, mode, reply.clone());
                Ok(None)
            }
            Command::Remove {
                target: Some(target),
            } => {
                let ids = self.targets(target)?;
                self.remove(ids).map(Some)
            }
            Command::Set(args) => self.set(args, reply.clone()),
            Command::Label { target, text } => {
                let id = self.single(target, "label")?;
                if text.chars().count() > driftly_core::model::MAX_TITLE {
                    return Err("that text is too long".into());
                }
                let labelled = matches!(
                    self.board.object(id).map(|object| &object.shape),
                    Some(Shape::Frame { .. } | Shape::Connector { .. })
                );
                if !labelled {
                    return Err("only a frame or an arrow has a label".into());
                }
                self.checkpoint();
                match self.board.object_mut(id).map(|object| &mut object.shape) {
                    Some(Shape::Frame { title, .. }) => *title = text,
                    Some(Shape::Connector { label, .. }) => *label = text,
                    _ => {}
                }
                self.sync()?;
                Ok(Some(json!({ "id": id })))
            }
            Command::Duplicate { target } => {
                let ids = self.targets(target)?;
                self.duplicate(ids).map(Some)
            }
            Command::Actions { target } => self.actions(target, reply.clone()),
            Command::Undo => self.undo().map(Some),
            Command::Redo => self.redo().map(Some),
            Command::Clear => {
                if self.board.objects.is_empty() {
                    return Ok(Some(json!({ "removed": 0 })));
                }
                let count = self.board.objects.len();
                self.checkpoint();
                self.board.objects.clear();
                self.sync()?;
                Ok(Some(json!({ "removed": count })))
            }
            Command::Pen {
                color,
                width,
                route,
                reset,
            } => self.pen(color, width, route, reset).map(Some),
            Command::Scale { value: None } => Ok(Some(json!({ "scale": self.scale() }))),
            Command::Scale { value: Some(scale) } => {
                if !(scale.is_finite() && (0.25..=8.0).contains(&scale)) {
                    return Err("the scale must be 0.25 to 8".into());
                }
                self.present(scale)?;
                self.chosen_scale = Some(scale);
                self.remember();
                self.sync()?;
                Ok(Some(json!({ "scale": scale })))
            }
            Command::Board { action } => self.board_command(action).map(Some),
            Command::Run { block, term, yes } => self.run_command(block, term, yes, reply),
            Command::Stop { block, all } => self.stop_command(block, all).map(Some),
            Command::Runs => Ok(Some(self.runs_list())),
        }
    }

    fn undo(&mut self) -> Result<Value, String> {
        let compositor = &mut self.compositor;
        let (objects, closed) = self.history.undo(&self.board.objects, |ids| {
            match compositor.request(&Request::Dismiss { ids: ids.to_vec() })? {
                Response::Dismissed { ids } => Ok(ids),
                _ => Err("bad reply from driftwm".into()),
            }
        })?;
        self.restore(objects)?;
        let mut answer = json!({ "undo": self.history.depth().0 });
        if !closed.is_empty() {
            answer["closed"] = json!(closed);
        }
        Ok(answer)
    }

    fn redo(&mut self) -> Result<Value, String> {
        let compositor = &mut self.compositor;
        let redone = self.history.redo(&self.board.objects, |placeholder| {
            match compositor.request(&Request::Standin {
                app_id: placeholder.app_id.clone(),
                rect: placeholder.rect,
                csd: placeholder.csd,
            })? {
                Response::Standin { id } => Ok(id),
                _ => Err("bad reply from driftwm".into()),
            }
        })?;
        if !redone.reopened.is_empty() {
            self.windows = self.fetch_windows()?;
        }
        self.restore(redone.objects)?;
        let mut answer = json!({ "redo": self.history.depth().1 });
        if !redone.reopened.is_empty() {
            answer["reopened"] = json!(redone.reopened);
        }
        if !redone.missing.is_empty() {
            let missing: Vec<Value> = redone
                .missing
                .iter()
                .map(|(app_id, reason)| json!({ "app_id": app_id, "reason": reason }))
                .collect();
            answer["missing"] = json!(missing);
        }
        Ok(answer)
    }

    fn fetch_windows(&mut self) -> Result<Vec<WindowInfo>, String> {
        Ok(self.compositor.state()?.windows)
    }

    fn refresh(&mut self) -> Result<(), String> {
        let state = self.compositor.state()?;
        self.windows(state);
        Ok(())
    }

    fn saved_name(&self, name: &str) -> Result<(), String> {
        valid_name(name, "saved frame")?;
        if !self.saved.exists(name) {
            return Err(format!("there is no saved frame '{name}'"));
        }
        Ok(())
    }

    fn saved_frame(&self, name: &str) -> Result<Snapshot, String> {
        self.saved_name(name)?;
        match self.saved.load(name) {
            (snapshot, None) => Ok(snapshot),
            (_, Some(warning)) => Err(warning),
        }
    }

    fn chosen_frame(&mut self, id: Option<Id>) -> Result<Id, String> {
        let id = match (id, &self.selection[..]) {
            (Some(id), _) | (None, &[id]) => id,
            (None, []) => {
                let view = self.view()?;
                self.home(&view, None)
                    .filter(|frame| frame.rect.contains(view.center()))
                    .map(|frame| frame.id)
                    .ok_or("select a frame or go into one first")?
            }
            (None, many) => {
                return Err(format!(
                    "{} annotations are selected; select one frame",
                    many.len()
                ));
            }
        };
        match self.board.object(id).map(|object| &object.shape) {
            None => Err(format!("there is no annotation {id}")),
            Some(Shape::Frame { .. }) => Ok(id),
            Some(shape) => Err(format!("{} is not a frame", article_of(shape))),
        }
    }

    fn save_frame(&mut self, id: Option<Id>, reply: &Responder) -> Result<Option<Value>, String> {
        let id = self.chosen_frame(id)?;
        if self.frame_title(id).trim().is_empty() {
            self.type_into(id)?;
            if let Some((_, waiting)) = self.naming.replace((id, reply.clone())) {
                respond(&waiting, Err("cancelled".into()));
            }
            return Ok(None);
        }
        self.store_frame(id).map(Some)
    }

    fn frame_title(&self, id: Id) -> String {
        self.board
            .object(id)
            .and_then(|object| object.shape.text())
            .unwrap_or_default()
            .to_string()
    }

    fn store_frame(&mut self, id: Id) -> Result<Value, String> {
        let name = self.frame_title(id);
        if name.trim().is_empty() {
            return Err("the frame was not saved: it has no title".into());
        }
        valid_name(&name, "saved frame")?;
        let area = self.frame_rect(id)?;
        let windows = self.members(id, &area)?;
        let resolution = self.resolution()?;
        let snapshot = snapshot::capture(&self.board, id, area, &resolution, &windows);
        self.saved.save(&name, &snapshot)?;
        Ok(json!({
            "saved": name,
            "size": snapshot.size,
            "marks": snapshot.board.objects.len().saturating_sub(1),
            "windows": snapshot.windows.iter().map(|window| &window.app_id).collect::<Vec<_>>(),
        }))
    }

    fn paste_saved(
        &mut self,
        name: &str,
        at: Option<Point>,
        reply: &Responder,
    ) -> Result<Option<Value>, String> {
        let snapshot = self.saved_frame(name)?;
        if let Some(at) = at {
            return self.paste(&snapshot, at).map(Some);
        }
        let mode = PickMode::Place {
            size: snapshot.size,
        };
        self.pick(Action::Paste(Box::new(snapshot)), mode, reply.clone());
        Ok(None)
    }

    fn rename_saved(&mut self, from: &str, to: &str) -> Result<Value, String> {
        let mut snapshot = self.saved_frame(from)?;
        valid_name(to, "saved frame")?;
        if self.saved.exists(to) {
            return Err(format!("a saved frame is already titled '{to}'"));
        }
        if let Some(Shape::Frame { title, .. }) = snapshot
            .board
            .objects
            .iter_mut()
            .map(|object| &mut object.shape)
            .find(|shape| matches!(shape, Shape::Frame { .. }))
        {
            *title = to.to_string();
        }
        self.saved.save(to, &snapshot)?;
        self.saved.delete(from)?;
        Ok(json!({ "renamed": from, "to": to }))
    }

    fn members(&mut self, id: Id, area: &Rect) -> Result<Vec<SavedWindow>, String> {
        let mut ids: Vec<u64> = self
            .inside_of(area)
            .iter()
            .map(|window| window.id)
            .collect();
        let around: Vec<u64> = self
            .board
            .object(id)
            .map(|object| {
                object
                    .around
                    .iter()
                    .filter_map(|binding| binding.window)
                    .collect()
            })
            .unwrap_or_default();
        for window in around {
            if !ids.contains(&window) {
                ids.push(window);
            }
        }
        let mut saved = Vec::new();
        for id in ids {
            let Some(info) = self
                .windows
                .iter()
                .find(|window| window.id == id && !window.suspended && !window.is_widget)
                .cloned()
            else {
                continue;
            };
            let Response::Window {
                window: Some(window),
            } = self.compositor.request(&Request::Window { id })?
            else {
                continue;
            };
            saved.push(SavedWindow {
                id,
                app_id: window.app_id,
                title: window.title,
                frame: info.rect(),
                content: window.rect,
                csd: window.csd,
            });
        }
        Ok(saved)
    }

    fn resolution(&mut self) -> Result<Resolution, String> {
        let mut resolution = Resolution::default();
        let around: Vec<Id> = self
            .board
            .objects
            .iter()
            .filter(|object| !object.around.is_empty())
            .map(|object| object.id)
            .collect();
        for id in around {
            if let Ok(rect) = self.frame_rect(id) {
                resolution.frames.insert(id, rect);
            }
        }
        let items = self.query()?;
        for item in items {
            if let Some(bounds) = item.bounds {
                resolution.bounds.insert(item.id, bounds);
            }
            if let Some(origin) = item.origin {
                resolution.origins.insert(item.id, origin);
            }
            if let Some(ends) = item.ends {
                resolution.ends.insert(item.id, ends);
            }
        }
        Ok(resolution)
    }

    fn dismiss(&mut self, placeholders: &[Placeholder]) -> Result<(), String> {
        if placeholders.is_empty() {
            return Ok(());
        }
        let ids = placeholders
            .iter()
            .map(|placeholder| placeholder.window)
            .collect();
        self.compositor
            .request(&Request::Dismiss { ids })
            .map(|_| ())
    }

    fn paste(&mut self, snapshot: &Snapshot, at: Point) -> Result<Value, String> {
        let at = [at[0].round(), at[1].round()];
        let mut created = HashMap::new();
        let mut placeholders = Vec::new();
        let mut skipped = Vec::new();
        for window in &snapshot.windows {
            let rect = window.frame.translate(at[0], at[1]);
            let request = Request::Standin {
                app_id: window.app_id.clone(),
                rect,
                csd: window.csd,
            };
            let reason = match self.compositor.request(&request) {
                Ok(Response::Standin { id }) => {
                    created.insert(window.id, id);
                    placeholders.push(Placeholder {
                        app_id: window.app_id.clone(),
                        rect,
                        csd: window.csd,
                        window: id,
                    });
                    continue;
                }
                Ok(_) => "bad reply from driftwm".to_string(),
                Err(reason) => reason,
            };
            skipped
                .push(json!({ "app_id": window.app_id, "title": window.title, "reason": reason }));
        }
        let mut board = self.board.clone();
        let ids = board.insert_copies(snapshot::copies(snapshot, at, &created));
        let invalid = ids
            .iter()
            .filter_map(|id| board.object(*id).and_then(|object| self.item(object)))
            .find_map(|item| item.validate().err());
        if let Some(error) = invalid {
            self.dismiss(&placeholders)?;
            return Err(format!("the frame does not fit there: {error}"));
        }
        self.checkpoint();
        self.history.created(placeholders.clone());
        self.board = board;
        self.selection = ids.first().copied().into_iter().collect();
        self.windows = self.fetch_windows()?;
        self.rebind();
        self.join_links(&ids);
        self.sync()?;
        let opened: Vec<Value> = placeholders
            .iter()
            .map(
                |placeholder| json!({ "window": placeholder.window, "app_id": placeholder.app_id }),
            )
            .collect();
        Ok(json!({
            "frame": ids.first(),
            "ids": ids,
            "placeholders": opened,
            "skipped": skipped,
        }))
    }

    fn launch(&mut self, target: Option<FrameTarget>) -> Result<Value, String> {
        self.refresh()?;
        let frame = self.target_frame(target)?;
        let dormant: Vec<u64> = self
            .windows
            .iter()
            .filter(|window| window.suspended)
            .filter(|window| frame.rect.contains(tiling::center(&window.rect())))
            .map(|window| window.id)
            .collect();
        let mut launched = Vec::new();
        let mut failed = Vec::new();
        for id in dormant {
            match self.compositor.driftwm(&json!({ "Relaunch": id })) {
                Ok(_) => launched.push(id),
                Err(reason) => failed.push(json!({ "window": id, "reason": reason })),
            }
        }
        Ok(json!({
            "frame": frame.id,
            "title": frame.title,
            "launched": launched,
            "failed": failed,
        }))
    }

    fn frame_rect(&mut self, id: Id) -> Result<Rect, String> {
        let object = self
            .board
            .object(id)
            .ok_or_else(|| format!("there is no annotation {id}"))?;
        let Shape::Frame { rect, pad, .. } = &object.shape else {
            return Err(format!("annotation {id} is not a frame"));
        };
        let (rect, pad) = (*rect, *pad);
        if !object.around.is_empty() {
            return object
                .around
                .iter()
                .filter_map(|binding| binding.window)
                .filter_map(|window| self.windows.iter().find(|open| open.id == window))
                .map(WindowInfo::rect)
                .reduce(|a, b| a.union(&b))
                .map(|union| union.inflate(pad, pad))
                .ok_or_else(|| format!("frame {id} is not shown: its windows are closed"));
        }
        match &object.placement {
            Placement::Below | Placement::Above => Ok(rect),
            Placement::Attached(binding) => {
                let window = binding
                    .window
                    .ok_or_else(|| format!("frame {id} is not shown: its window is closed"))?;
                let window = self.window(window)?;
                Ok(rect.translate(window.rect.x, window.rect.y))
            }
        }
    }

    fn frames(&mut self) -> Vec<Frame> {
        let frames: Vec<(Id, Option<u8>, String)> = self
            .board
            .objects
            .iter()
            .filter_map(|object| match &object.shape {
                Shape::Frame { slot, title, .. } => Some((object.id, *slot, title.clone())),
                _ => None,
            })
            .collect();
        let frames = frames
            .into_iter()
            .filter_map(|(id, number, title)| {
                Some(Frame {
                    id,
                    number,
                    title,
                    rect: self.frame_rect(id).ok()?,
                })
            })
            .collect();
        frame::ordered(frames)
    }

    fn frame_by_id(&mut self, id: Id) -> Result<Frame, String> {
        let rect = self.frame_rect(id)?;
        let shape = &self.board.object(id).ok_or("the frame is gone")?.shape;
        Ok(Frame {
            id,
            number: shape.slot(),
            title: shape.text().unwrap_or_default().to_string(),
            rect,
        })
    }

    fn home(&mut self, view: &View, window: Option<&Rect>) -> Option<Frame> {
        if let Some(frame) = window.and_then(|rect| self.frame_of(rect)) {
            return Some(frame);
        }
        let mut frames = self.frames();
        let last = self.jumps.get(&view.output).map(|jump| jump.frame);
        let index = frame::current(&frames, last, view.center())?;
        Some(frames.swap_remove(index))
    }

    fn frame_of(&mut self, rect: &Rect) -> Option<Frame> {
        self.frames()
            .into_iter()
            .filter(|frame| tiling::majority(&frame.rect, rect))
            .min_by(|a, b| (a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h)))
    }

    fn find(
        &mut self,
        target: &FrameTarget,
        view: &View,
        window: Option<&Rect>,
        create: bool,
    ) -> Result<Frame, String> {
        match target {
            FrameTarget::Here => self.home(view, window).ok_or_else(|| {
                "there are no frames; draw one or run: frame number N --view".into()
            }),
            FrameTarget::Toward(direction) => {
                let home = self.home(view, window);
                let from = home
                    .as_ref()
                    .map_or(view.center(), |frame| tiling::center(&frame.rect));
                let mut others = self.frames();
                others.retain(|frame| Some(frame.id) != home.as_ref().map(|home| home.id));
                let rects: Vec<Rect> = others.iter().map(|frame| frame.rect).collect();
                let index = frame::toward(from, *direction, &rects)
                    .ok_or_else(|| format!("there is no frame {} this one", beside(*direction)))?;
                Ok(others.swap_remove(index))
            }
            FrameTarget::Number(number) => {
                match self.board.numbered(*number).map(|object| object.id) {
                    Some(id) => self.frame_by_id(id),
                    None => Err(format!(
                        "no frame is number {number}; make one with: frame number {number}"
                    )),
                }
            }
            FrameTarget::Item(id) => self.frame_by_id(*id),
            FrameTarget::Name(name) => {
                let wanted = name.to_lowercase();
                let known = self
                    .frames()
                    .into_iter()
                    .find(|frame| frame.title.to_lowercase() == wanted);
                match known {
                    Some(frame) => Ok(frame),
                    None if create => self.create_frame(name, view),
                    None => Err(format!(
                        "there is no frame titled '{name}'; add --create to make one"
                    )),
                }
            }
            FrameTarget::Next | FrameTarget::Prev => {
                let mut frames = self.frames();
                let last = self.jumps.get(&view.output).map(|jump| jump.frame);
                let here = frame::current(&frames, last, view.center());
                let forward = *target == FrameTarget::Next;
                let index = frame::step(frames.len(), here, forward)
                    .ok_or("there are no frames; draw one or run: frame number N --view")?;
                Ok(frames.swap_remove(index))
            }
        }
    }

    fn occupied(&self) -> Vec<Rect> {
        let windows = self.windows.iter().map(WindowInfo::rect);
        let objects = self
            .board
            .objects
            .iter()
            .filter(|object| {
                object.around.is_empty() && !matches!(object.placement, Placement::Attached(_))
            })
            .map(|object| object.shape.bounds());
        windows.chain(objects).collect()
    }

    fn frame_object(&self, rect: Rect, title: String, slot: Option<u8>) -> Result<Object, String> {
        Ok(Object {
            id: 0,
            shape: Shape::Frame {
                rect,
                title,
                fill: false,
                around: Vec::new(),
                pad: 0.0,
                slot,
            },
            color: self.color_for(Tool::Frame, None)?,
            width: self.width_for(Tool::Frame, None)?,
            placement: Placement::Below,
            around: Vec::new(),
            anchors: [None, None],
            font: None,
        })
    }

    fn create_frame(&mut self, name: &str, view: &View) -> Result<Frame, String> {
        let right = self
            .occupied()
            .iter()
            .map(Rect::right)
            .fold(f64::NEG_INFINITY, f64::max);
        let x = if right.is_finite() {
            right + FRAME_SPACING
        } else {
            view.area.x
        };
        let rect = Rect::new(x.round(), view.area.y.round(), view.usable.w, view.usable.h);
        let id = self.insert(self.frame_object(rect, name.to_string(), None)?)?;
        self.sync()?;
        self.frame_by_id(id)
    }

    fn visit(&mut self, view: &View, frame: &Frame, toggle: bool) -> Result<Value, String> {
        let mut answer = json!({ "frame": frame.id, "number": frame.number, "title": frame.title });
        let here = self
            .jumps
            .get(&view.output)
            .copied()
            .filter(|jump| jump.frame == frame.id && view.shows(jump.landed.0, jump.landed.1));
        if let Some(jump) = here {
            answer["returned"] = json!(toggle);
            if toggle {
                let (at, zoom) = jump.before;
                answer["zoom"] = json!(self.look(view, at, zoom)?);
                answer["center"] = json!([at[0], -at[1]]);
                self.jumps.remove(&view.output);
            }
            return Ok(answer);
        }
        let fitted = self.fit_to(view, &frame.rect, 0.0)?;
        let landed = (
            tiling::center(&frame.rect),
            fitted["zoom"].as_f64().unwrap_or(view.zoom),
        );
        self.jumps.insert(
            view.output.clone(),
            Jump {
                frame: frame.id,
                before: (view.center(), view.zoom),
                landed,
            },
        );
        answer["returned"] = json!(false);
        answer["zoom"] = fitted["zoom"].clone();
        answer["center"] = fitted["center"].clone();
        Ok(answer)
    }

    fn workspace(&mut self, name: &str) -> Result<(), String> {
        let frame = name
            .parse()
            .ok()
            .and_then(|slot| self.board.numbered(slot))
            .map(|object| object.id);
        let Some(id) = frame else {
            let action = json!({ "Action": format!("go-to-bookmark {name}") });
            return self.compositor.driftwm(&action).map(|_| ());
        };
        self.refresh()?;
        let view = self.view()?;
        let frame = self.frame_by_id(id)?;
        self.visit(&view, &frame, false).map(|_| ())
    }

    fn inside_of(&self, rect: &Rect) -> Vec<WindowInfo> {
        self.windows
            .iter()
            .filter(|window| !window.is_widget)
            .filter(|window| tiling::majority(rect, &window.rect()))
            .cloned()
            .collect()
    }

    fn send(&mut self, target: FrameTarget, follow: bool, create: bool) -> Result<Value, String> {
        let view = self.view()?;
        let window = self
            .windows
            .iter()
            .find(|window| window.is_focused && !window.is_widget)
            .cloned()
            .ok_or("no window that can move is focused; a fullscreen, pinned or widget window cannot go into a frame")?;
        let frame = self.find(&target, &view, Some(&window.rect()), create)?;
        let request = Request::Send {
            window: window.id,
            frame: frame.id,
        };
        let Response::Placed { rect } = self.compositor.request(&request)? else {
            return Err("bad reply from driftwm".into());
        };
        let mut answer = json!({
            "frame": frame.id,
            "window": window.id,
            "rect": [rect.x, -rect.y, rect.w, rect.h],
        });
        if follow {
            answer["view"] = self.visit(&view, &frame, false)?;
        }
        Ok(answer)
    }

    fn target_frame(&mut self, target: Option<FrameTarget>) -> Result<Frame, String> {
        let view = self.view()?;
        self.find(&target.unwrap_or(FrameTarget::Here), &view, None, false)
    }

    fn shift(&mut self, direction: Direction) -> Result<Value, String> {
        let window = self
            .windows
            .iter()
            .find(|window| window.is_focused && window.tiles())
            .map(|window| window.id)
            .ok_or("no window that can move is focused")?;
        let request = Request::Shove { window, direction };
        let Response::Shoved { rect, others } = self.compositor.request(&request)? else {
            return Err("bad reply from driftwm".into());
        };
        Ok(json!({
            "window": window,
            "rect": [rect.x, -rect.y, rect.w, rect.h],
            "others": others,
        }))
    }

    fn tile(&mut self, target: Option<FrameTarget>) -> Result<Value, String> {
        let frame = self.target_frame(target)?;
        let request = Request::Grid { frame: frame.id };
        let Response::Gridded { windows, columns } = self.compositor.request(&request)? else {
            return Err("bad reply from driftwm".into());
        };
        Ok(json!({ "frame": frame.id, "windows": windows, "columns": columns }))
    }

    fn frame_here(&mut self, number: u8) -> Result<Id, String> {
        let view = self.view()?;
        let title = format!("Frame {number}");
        let kept = self
            .board
            .numbered(number)
            .and_then(|object| match &object.shape {
                Shape::Frame {
                    title: known,
                    around,
                    ..
                } if *known == title && around.is_empty() => Some(object.id),
                _ => None,
            });
        let Some(id) = kept else {
            return self.insert(self.frame_object(view.area, title, Some(number))?);
        };
        self.checkpoint();
        if let Some(Shape::Frame { rect, .. }) =
            self.board.object_mut(id).map(|object| &mut object.shape)
        {
            *rect = view.area;
        }
        Ok(id)
    }

    fn number_frame(&mut self, number: u8, id: Option<Id>, view: bool) -> Result<Value, String> {
        let id = if view {
            self.frame_here(number)?
        } else {
            let id = self.chosen_frame(id)?;
            self.checkpoint();
            self.board.number(id, Some(number))?;
            id
        };
        self.sync()?;
        Ok(json!({ "frame": id, "number": number }))
    }

    fn unnumber_frame(&mut self, number: u8) -> Result<Value, String> {
        let id = self
            .board
            .numbered(number)
            .map(|object| object.id)
            .ok_or_else(|| format!("no frame is number {number}"))?;
        self.checkpoint();
        self.board.number(id, None)?;
        self.sync()?;
        Ok(json!({ "frame": id, "number": Value::Null }))
    }

    fn frame_list(&mut self) -> Value {
        let frames = self.frames();
        let saved = self.saved.list();
        let mut listed: Vec<Value> = frames
            .iter()
            .map(|frame| {
                let rect = frame.rect;
                let windows: Vec<u64> = self
                    .inside_of(&rect)
                    .iter()
                    .map(|window| window.id)
                    .collect();
                json!({
                    "id": frame.id,
                    "number": frame.number,
                    "title": frame.title,
                    "rect": [rect.x, -rect.y, rect.w, rect.h],
                    "windows": windows,
                    "saved": saved.contains(&frame.title),
                })
            })
            .collect();
        listed.extend(
            saved
                .iter()
                .filter(|name| !frames.iter().any(|frame| frame.title == **name))
                .map(|name| {
                    json!({
                        "id": Value::Null,
                        "number": Value::Null,
                        "title": name,
                        "rect": Value::Null,
                        "windows": Value::Null,
                        "saved": true,
                    })
                }),
        );
        json!(listed)
    }

    fn frame(&mut self, action: FrameAction, reply: &Responder) -> Result<Option<Value>, String> {
        self.refresh()?;
        let value = match action {
            FrameAction::Number { number, id, view } => self.number_frame(number, id, view),
            FrameAction::Unnumber { number } => self.unnumber_frame(number),
            FrameAction::Go { target, create } => {
                let view = self.view()?;
                let toggle = matches!(
                    target,
                    FrameTarget::Number(_) | FrameTarget::Name(_) | FrameTarget::Item(_)
                );
                let frame = self.find(&target, &view, None, create)?;
                self.visit(&view, &frame, toggle)
            }
            FrameAction::Move { direction } => self.shift(direction),
            FrameAction::Send {
                target,
                follow,
                create,
            } => self.send(target, follow, create),
            FrameAction::Tile { target } => self.tile(target),
            FrameAction::List => Ok(self.frame_list()),
            FrameAction::Save { id } => return self.save_frame(id, reply),
            FrameAction::Paste { name, at } => return self.paste_saved(&name, at, reply),
            FrameAction::Launch { target } => self.launch(target),
            FrameAction::Rename { from, to } => self.rename_saved(&from, &to),
            FrameAction::Forget { name } => {
                self.saved_name(&name)?;
                self.saved.delete(&name)?;
                Ok(json!({ "forgot": name }))
            }
        };
        value.map(Some)
    }

    fn query(&mut self) -> Result<Vec<Resolved>, String> {
        match self.compositor.request(&Request::Query)? {
            Response::Items { items } => Ok(items),
            _ => Err("bad reply from driftwm".into()),
        }
    }

    fn bounds(&mut self, id: Id) -> Result<Rect, String> {
        let items = self.query()?;
        self.bounds_in(&items, id)
    }

    fn bounds_in(&self, items: &[Resolved], id: Id) -> Result<Rect, String> {
        let half = self
            .board
            .object(id)
            .map_or(0.0, |object| object.width * self.scale() / 2.0);
        items
            .iter()
            .find(|item| item.id == id)
            .and_then(|item| item.bounds)
            .map(|bounds| bounds.inflate(-half, -half))
            .ok_or_else(|| format!("annotation {id} is not shown: its windows are closed"))
    }

    pub fn command(&mut self, command: Command, reply: Responder) {
        match self.run(command, &reply) {
            Ok(Some(value)) => respond(&reply, Ok(value)),
            Ok(None) => {}
            Err(error) => respond(&reply, Err(error)),
        }
    }

    fn picked(&mut self, action: Action, picked: Picked) -> Result<Value, String> {
        match (action, picked) {
            (Action::Draw(new), Picked::Drawn { shape, window }) => self.place(new, shape, window),
            (Action::Around(new), Picked::Windows { windows }) => self.frame_around(new, &windows),
            (Action::Connect(new), Picked::Connected { from, to }) => self.connect(new, from, to),
            (Action::Select, Picked::Item { id }) => {
                self.selection = vec![id];
                self.sync()?;
                Ok(json!({ "selection": self.selection }))
            }
            (Action::Remove, Picked::Item { id }) => self.remove(vec![id]),
            (Action::Attach(ids), Picked::Window { window }) => self.attach(ids, &window),
            (Action::Paste(snapshot), Picked::Placed { at }) => self.paste(&snapshot, at),
            (Action::Actions, Picked::Item { id }) => {
                self.selection = vec![id];
                self.sync()?;
                let around = self.shown_bounds(Some(&[id]))?;
                self.open_actions(around)
            }
            _ => Err("driftwm answered the pick with something else".into()),
        }
    }

    pub fn event(&mut self, event: Event) {
        let result = match event {
            Event::Clicked { id } => self.clicked(id),
            Event::EditWanted { id } => self.begin_edit(id, Responder::Notify).map(drop),
            Event::ToggleWanted { id, line, index } => self.toggle(id, line, index),
            Event::RunWanted { id, block } => self.run_wanted(id, block),
            Event::LinkWanted { id, line, index } => {
                self.follow_link(id, line, index);
                Ok(())
            }
            Event::Context { id, at } => self
                .clicked(id)
                .and_then(|()| self.open_actions(Rect::new(at[0], at[1], 0.0, 0.0)))
                .map(drop),
            Event::Chosen { token, id } => {
                if let Some((_, commands)) = self.actions.take_if(|(open, _)| *open == token)
                    && let Some(command) = commands.into_iter().nth(id as usize)
                {
                    self.command(command, Responder::Notify);
                }
                Ok(())
            }
            Event::Selected { ids, mode } => {
                self.selection = reselect(&self.selection, &ids, mode);
                self.sync()
            }
            Event::Deleted { ids } => self.remove(ids).map(drop),
            Event::Edited { id, text, revision } => {
                self.published.edited(id, &text, revision);
                self.typing = self.typing.filter(|typing| *typing != id);
                let changed = self.board.object(id).and_then(|object| object.shape.text())
                    != Some(text.as_str());
                let edited = self.edited(id, text);
                self.typed_out(id, changed);
                edited
            }
            Event::Workspace { name } => self.workspace(&name),
            Event::ConfigReloaded => self.reload_config(),
            Event::Changed { changes, revision } => {
                self.published.changed(&changes, revision);
                self.changed(changes)
            }
            Event::Picked { token, picked } => {
                if let Some(pending) = self.pending.take_if(|pending| pending.token == token) {
                    let result = self.picked(pending.action, picked);
                    respond(&pending.reply, result);
                }
                Ok(())
            }
            Event::PickCancelled { token } => {
                if let Some(pending) = self.pending.take_if(|pending| pending.token == token) {
                    respond(&pending.reply, Err("cancelled".into()));
                }
                Ok(())
            }
        };
        if let Err(error) = result {
            self.warnings.push(error);
        }
    }

    fn clicked(&mut self, id: Id) -> Result<(), String> {
        if self.selection.contains(&id) {
            self.refresh_clicked(id);
            return Ok(());
        }
        self.selection = vec![id];
        self.sync()
    }

    fn actions(
        &mut self,
        target: Option<Target>,
        reply: Responder,
    ) -> Result<Option<Value>, String> {
        self.unlocked()?;
        if self.hide {
            return Err("annotations are hidden; show them first".into());
        }
        match target {
            Some(target) => {
                self.selection = self.targets(target)?;
                self.sync()?;
            }
            None if self.selection.is_empty() => {
                let mode = PickMode::Target {
                    items: true,
                    windows: false,
                };
                self.pick(Action::Actions, mode, reply);
                return Ok(None);
            }
            None => {}
        }
        let selection = self.selection.clone();
        let around = self.shown_bounds(Some(&selection))?;
        self.open_actions(around).map(Some)
    }

    fn open_actions(&mut self, around: Rect) -> Result<Value, String> {
        let selected: Vec<&Object> = self
            .selection
            .iter()
            .filter_map(|id| self.board.object(*id))
            .collect();
        if selected.is_empty() {
            return Err("nothing is selected".into());
        }
        let running = match &selected[..] {
            [only] => self.runs.running_blocks(only.id),
            _ => Vec::new(),
        };
        let (rows, commands) = actions::build(&selected, &self.config, &running);
        let token = self.next_token;
        self.next_token += 1;
        self.compositor.request(&Request::Menu {
            menu: Some(Menu {
                token,
                around,
                rows,
            }),
        })?;
        self.actions = Some((token, commands));
        Ok(json!({ "selection": self.selection }))
    }

    fn changed(&mut self, changes: Vec<Change>) -> Result<(), String> {
        if !changes
            .iter()
            .any(|change| self.board.object(change.id).is_some())
        {
            return Ok(());
        }
        self.checkpoint();
        for Change { id, mut shape } in changes {
            if let Shape::Frame { around, pad, .. } = &mut shape {
                around.clear();
                *pad = 0.0;
            }
            let Some((known, slot, text, file)) = self.board.object(id).map(|object| {
                (
                    object.anchors.clone(),
                    object.shape.slot(),
                    object.shape.text().map(str::to_string),
                    object.shape.file().map(str::to_string),
                )
            }) else {
                continue;
            };
            shape.set_slot(slot);
            if let (Some(text), Shape::Note { file: linked, .. }) = (text, &mut shape) {
                *linked = file;
                shape.set_text(text);
            }
            let anchors = self.anchors(&shape, &known).unwrap_or_default();
            if let Some(object) = self.board.object_mut(id) {
                object.around.clear();
                object.anchors = anchors;
                object.shape = shape;
            }
        }
        self.sync()
    }

    pub fn windows(&mut self, state: StateInfo) {
        self.windows = state.windows;
        if !self.rebind() {
            self.mirror();
        } else if let Err(error) = self.sync() {
            self.warnings.push(error);
        }
    }

    pub fn running(&self) -> bool {
        self.runs.busy()
    }

    pub fn shutdown(&mut self) {
        self.runs.closing = true;
        self.leave_runs();
        if let Some(pending) = self.pending.take() {
            respond(&pending.reply, Err("the daemon is stopping".into()));
            let _ = self.compositor.request(&Request::CancelPick);
        }
        let _ = self.compositor.request(&Request::Edit { id: None });
        let _ = self.compositor.request(&Request::Menu { menu: None });
        let _ = self.compositor.request(&Request::Laser { on: false });
        let _ = self.compositor.request(&Request::Flags {
            locked: false,
            hidden: false,
        });
    }

    pub fn finish(&mut self) {
        self.finish_links();
        self.save();
        self.remember();
        let _ = self.published.publish(&mut self.compositor, Vec::new());
    }
}

fn article(tool: Tool) -> &'static str {
    match tool {
        Tool::Underline => "an underline",
        Tool::Freehand => "a freehand stroke",
        Tool::Rect => "a rectangle",
        Tool::Ellipse => "an ellipse",
        Tool::Frame => "a frame",
    }
}

fn beside(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "to the left of",
        Direction::Right => "to the right of",
        Direction::Up => "above",
        Direction::Down => "below",
    }
}

fn bookmarks(compositor: &mut Compositor) -> Result<[Option<[i64; 2]>; SLOTS as usize], String> {
    let listed = compositor.driftwm(&json!({ "Bookmark": {} }))?;
    let mut known = [None; SLOTS as usize];
    for slot in 1..=SLOTS {
        let at = &listed["Bookmarks"][slot.to_string()];
        if let (Some(x), Some(y)) = (at[0].as_f64(), at[1].as_f64()) {
            known[usize::from(slot - 1)] = Some([x.round() as i64, -y.round() as i64]);
        }
    }
    Ok(known)
}

fn article_of(shape: &Shape) -> &'static str {
    match shape {
        Shape::Rect { .. } => "a rectangle",
        Shape::Ellipse { .. } => "an ellipse",
        Shape::Underline { .. } => "an underline",
        Shape::Freehand { .. } => "a freehand stroke",
        Shape::Frame { .. } => "a frame",
        Shape::Connector { .. } => "an arrow",
        Shape::Note { .. } => "a note",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Binding;

    #[test]
    fn a_marquee_replaces_or_adds_and_a_click_toggles() {
        let current = [1, 2];
        assert_eq!(
            reselect(&current, &[3, 2, 3], SelectMode::Replace),
            vec![3, 2]
        );
        assert_eq!(
            reselect(&current, &[], SelectMode::Replace),
            Vec::<Id>::new()
        );
        assert_eq!(reselect(&current, &[2, 4], SelectMode::Add), vec![1, 2, 4]);
        assert_eq!(reselect(&current, &[2], SelectMode::Toggle), vec![1]);
        assert_eq!(reselect(&current, &[5], SelectMode::Toggle), vec![1, 2, 5]);
    }

    fn object(shape: Shape) -> Object {
        Object {
            id: 1,
            shape,
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            placement: Placement::Below,
            around: Vec::new(),
            anchors: [None, None],
            font: None,
        }
    }

    fn shapes() -> [Shape; 3] {
        [
            Shape::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: false,
            },
            Shape::Connector {
                from: Anchor::Point([0.0, 0.0]),
                to: Anchor::Point([9.0, 9.0]),
                route: Route::Straight,
                heads: Heads::End,
                dashed: false,
                label: String::new(),
            },
            Shape::Note {
                at: [0.0, 0.0],
                text: "hi".into(),
                style: NoteStyle::Plain,
                wrap: None,
                max_height: None,
                file: None,
            },
        ]
    }

    #[test]
    fn a_restyle_fits_only_what_has_the_option() {
        let [rect, arrow, note] = shapes();
        let heads = Restyle {
            heads: Some(Heads::Both),
            ..Restyle::default()
        };
        assert_eq!(
            [&rect, &arrow, &note].map(|shape| heads.fits(shape)),
            [false, true, false]
        );
        let fill = Restyle {
            fill: Some(true),
            ..Restyle::default()
        };
        assert_eq!(
            [&rect, &arrow, &note].map(|shape| fill.fits(shape)),
            [true, false, false]
        );
        let size = Restyle {
            font: Some(30.0),
            ..Restyle::default()
        };
        assert_eq!(
            [&rect, &arrow, &note].map(|shape| size.fits(shape)),
            [false, false, true]
        );
        let color = Restyle {
            color: Some(Color([255, 69, 58, 255])),
            ..Restyle::default()
        };
        assert!([&rect, &arrow, &note].iter().all(|shape| color.fits(shape)));
    }

    #[test]
    fn applying_a_restyle_leaves_options_that_do_not_fit_alone() {
        let [rect, arrow, note] = shapes();
        let restyle = Restyle {
            color: Some(Color([255, 69, 58, 255])),
            width: Some(10.0),
            fill: Some(true),
            font: Some(30.0),
            style: Some(NoteStyle::Sticky),
            heads: Some(Heads::Both),
            ..Restyle::default()
        };
        let mut objects = [object(rect), object(arrow), object(note)];
        for object in &mut objects {
            restyle.apply(object, 0.45);
        }
        assert!(
            objects
                .iter()
                .all(|object| object.color == Color([255, 69, 58, 255]))
        );
        assert!(objects[0].shape.fill());
        assert_eq!(objects[0].font, None, "a rectangle has no text size");
        assert!(matches!(
            objects[1].shape,
            Shape::Connector {
                heads: Heads::Both,
                ..
            }
        ));
        assert_eq!(objects[2].font, Some(30.0));
        assert!(matches!(
            objects[2].shape,
            Shape::Note {
                style: NoteStyle::Sticky,
                ..
            }
        ));
        assert_eq!(
            objects.map(|object| object.width),
            [10.0, 10.0, 4.0],
            "a note draws no line"
        );
    }

    #[test]
    fn width_skips_notes_attaching_skips_arrows_and_style_is_for_notes() {
        let [rect, arrow, note] = shapes();
        let fits = |setting: Setting| [&rect, &arrow, &note].map(|shape| setting.fits(shape));
        assert_eq!(fits(Setting::Width), [true, true, false]);
        assert_eq!(fits(Setting::Attach), [true, false, true]);
        assert_eq!(fits(Setting::Style), [false, false, true]);
        assert_eq!(fits(Setting::Line), [false, true, false]);
    }

    #[test]
    fn wrap_and_max_height_size_only_notes_and_auto_clears_each_alone() {
        let [rect, arrow, note] = shapes();
        let fits = |setting: Setting| [&rect, &arrow, &note].map(|shape| setting.fits(shape));
        assert_eq!(fits(Setting::Wrap), [false, false, true]);
        assert_eq!(fits(Setting::MaxHeight), [false, false, true]);
        let sized = Restyle {
            wrap: Some(Some(320.0)),
            max_height: Some(Some(200.0)),
            ..Restyle::default()
        };
        assert_eq!(
            [&rect, &arrow, &note].map(|shape| sized.fits(shape)),
            [false, false, true]
        );
        let mut object = object(note);
        sized.apply(&mut object, 0.45);
        let extents = |object: &Object| match object.shape {
            Shape::Note {
                wrap, max_height, ..
            } => (wrap, max_height),
            _ => unreachable!("a note stays a note"),
        };
        assert_eq!(extents(&object), (Some(320.0), Some(200.0)));
        let auto = Restyle {
            wrap: Some(None),
            ..Restyle::default()
        };
        auto.apply(&mut object, 0.45);
        assert_eq!(extents(&object), (None, Some(200.0)));
    }

    #[test]
    fn a_note_extent_is_auto_or_a_number_in_range() {
        assert_eq!(note_extent("auto", "wrap width"), Ok(None));
        assert_eq!(note_extent("320", "wrap width"), Ok(Some(320.0)));
        for bad in ["10", "5000", "wide", "NaN"] {
            let error = note_extent(bad, "height cap").unwrap_err();
            assert!(
                error.contains("height cap") && error.contains("auto"),
                "{error}"
            );
        }
    }

    #[test]
    fn attaching_keeps_the_mark_where_it_was_on_the_canvas() {
        let mut mark = object(shapes()[0].clone());
        let window = WindowRef {
            id: 7,
            app_id: "code".into(),
            title: "main.rs".into(),
            rect: Rect::new(100.0, 50.0, 800.0, 600.0),
            csd: false,
        };
        attach_to(&mut mark, [0.0, 0.0], &window);
        assert_eq!(mark.shape.bounds(), Rect::new(-100.0, -50.0, 10.0, 10.0));
        assert_eq!(
            mark.placement,
            Placement::Attached(Binding {
                app_id: "code".into(),
                title: "main.rs".into(),
                at: None,
                saved: None,
                window: Some(7),
            })
        );
    }

    fn info(id: u64, app_id: &str, title: &str, center: [i64; 2], suspended: bool) -> WindowInfo {
        WindowInfo {
            id,
            app_id: Some(app_id.into()),
            title: Some(if suspended {
                String::new()
            } else {
                title.into()
            }),
            position: [center[0], -center[1]],
            size: [400, 300],
            is_focused: false,
            is_widget: false,
            suspended,
            is_dialog: false,
            pid: None,
        }
    }

    fn wanted(at: Option<Point>) -> Binding {
        Binding {
            app_id: "editor".into(),
            title: "notes.txt".into(),
            at,
            saved: None,
            window: None,
        }
    }

    #[test]
    fn a_mark_rebinds_to_its_open_window_first_then_to_the_nearest_placeholder_of_its_app() {
        let windows = vec![
            info(1, "editor", "notes.txt", [3000, 0], true),
            info(2, "editor", "notes.txt", [100, 100], true),
            info(3, "other", "notes.txt", [0, 0], true),
            info(4, "editor", "todo.txt", [0, 0], false),
        ];
        assert_eq!(bound_window(&windows, &wanted(Some([0.0, 0.0]))), Some(2));
        assert_eq!(
            bound_window(&windows, &wanted(Some([2900.0, 0.0]))),
            Some(1),
            "the nearest placeholder to where the mark's window was"
        );
        assert_eq!(
            bound_window(&windows, &wanted(None)),
            Some(1),
            "without a saved position the lowest id, so the choice never flips"
        );
        let mut live = windows.clone();
        live.push(info(5, "editor", "notes.txt", [9000, 9000], false));
        assert_eq!(
            bound_window(&live, &wanted(Some([0.0, 0.0]))),
            Some(5),
            "an open window with the same title wins over any placeholder"
        );
        assert_eq!(bound_window(&windows[2..], &wanted(None)), None);
    }

    #[test]
    fn a_placeholder_never_wipes_the_title_a_mark_remembers() {
        let mut binding = wanted(None);
        assert!(follow(&mut binding, &info(2, "editor", "", [50, 60], true)));
        assert_eq!(binding.title, "notes.txt");
        assert_eq!(binding.at, Some([50.0, 60.0]));
        assert!(!follow(
            &mut binding,
            &info(2, "editor", "", [50, 60], true)
        ));
        assert!(follow(
            &mut binding,
            &info(2, "editor", "draft.txt", [50, 60], false)
        ));
        assert_eq!(
            binding.title, "draft.txt",
            "the launched window's title is kept"
        );
    }
}
