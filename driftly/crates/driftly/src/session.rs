mod actions;
mod clipboard;
mod links;
mod runs;
mod welcome;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use driftly_core::model::{
    Anchor, Color, Heads, Id, Item, Layer, MAX_NOTE, MIN_NOTE, NoteStyle, Point, Rect, Route,
    SLOTS, Shape, Style,
};
use driftly_core::protocol::{
    Carried, Change, Event, Menu, Pick, PickMode, Picked, Request, Resolved, Response, SelectMode,
    WindowRef,
};
use driftly_core::tiling::{self, Direction};
use driftly_core::tools::Tool;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{Binding, Board, Object, Placement, SavedWindow, Snapshot, Store, valid_name};
use crate::command::{
    ArrowArgs, BoardAction, Bound, Command, FitTarget, Flag, FrameAction, FrameTarget, Geometry,
    LayerArg, MarkArgs, NoteArgs, Reply, SetArgs, Switch, Target, flip,
};
use crate::compositor::{Compositor, StateInfo, WindowInfo};
use crate::config::Config;
use crate::daemon::{Msg, Responder};
use crate::frame::{self, Frame, View};
use crate::history::{History, Placeholder};
use crate::paths::{Places, Welcome};
use crate::published::Published;
use crate::snapshot::{self, Resolution};

const DUPLICATE_OFFSET: f64 = 24.0;
const FIT_MARGIN: f64 = 80.0;
const DEFAULT_BOARD: &str = "default";
const FRAME_SPACING: f64 = 200.0;
const NO_FRAME: &str = "No frame in view";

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
    select: bool,
    tool: Tool,
    layer: Option<LayerArg>,
    fill: bool,
    title: String,
    color: Color,
    width: f64,
}

struct NewArrow {
    select: bool,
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
    Select,
    Remove,
    Attach(Vec<Id>),
    Paste(Box<Snapshot>),
    Actions,
}

impl Action {
    fn chosen(mut self, select: bool) -> Self {
        match &mut self {
            Action::Draw(mark) => mark.select = select,
            Action::Connect(arrow) => arrow.select = select,
            _ => {}
        }
        self
    }
}

struct Pending {
    token: u64,
    action: Action,
    reply: Responder,
    again: Option<Command>,
    stay: bool,
}

impl Pending {
    fn armed(&self) -> bool {
        matches!(self.action, Action::Draw(_) | Action::Connect(_))
    }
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
    welcome: Welcome,
    message: PathBuf,
    next_token: u64,
    windows: Vec<WindowInfo>,
    dirty: bool,
    chosen_scale: Option<f64>,
    fresh: Option<Id>,
    locked: bool,
    hide: bool,
    laser: bool,
    mode: bool,
    jumps: HashMap<String, Jump>,
    mirrored: [Option<[i64; 2]>; SLOTS as usize],
    clipboard: clipboard::Clipboard,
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
            Tool::Frame => "Drag out the frame, or click a window to frame it  ·  Esc cancels",
        },
        Action::Connect(_) => "Click or drag from the start to the end  ·  Esc cancels",
        Action::Select => "Click an annotation to select it  ·  Esc cancels",
        Action::Remove => "Click an annotation to delete it  ·  Esc cancels",
        Action::Attach(_) => "Click the window to attach to  ·  Esc cancels",
        Action::Paste(_) => "Click where the frame goes, or press Enter  ·  Esc cancels",
        Action::Actions => "Click an annotation for its actions  ·  Esc cancels",
    }
}

fn tool(action: &Action) -> &'static str {
    match action {
        Action::Draw(mark) => match mark.tool {
            Tool::Rect => "Box",
            Tool::Ellipse => "Ellipse",
            Tool::Underline => "Underline",
            Tool::Freehand => "Highlighter",
            Tool::Frame => "Frame",
        },
        Action::Connect(arrow) => match arrow.route {
            Route::Straight => "Arrow",
            Route::Elbow => "Right-angle arrow",
            Route::Curve => "Curved arrow",
        },
        Action::Select => "Select",
        Action::Remove => "Delete",
        Action::Attach(_) => "Attach",
        Action::Paste(_) => "Paste frame",
        Action::Actions => "Actions",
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
        let no_board = session.store.list().is_empty();
        session.mirrored = mirrored;
        session.present(session.scale())?;
        session.open(&name);
        session.sync()?;
        session.greet(no_board);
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
            welcome: places.welcome,
            message: places.message,
            files: links::Files::new(tx, saved.unsaved),
            next_token: 1,
            windows: Vec::new(),
            dirty: false,
            chosen_scale,
            fresh: None,
            locked: false,
            hide: false,
            laser: false,
            mode: false,
            jumps: HashMap::new(),
            mirrored: [None; SLOTS as usize],
            clipboard: clipboard::Clipboard::default(),
            quit: false,
        }
    }

    fn scale(&self) -> f64 {
        self.chosen_scale.unwrap_or(self.config.scale)
    }

    fn present(&mut self, scale: f64) -> Result<(), String> {
        let ui = |config: &Config| Request::Ui {
            scale,
            code_theme: config.code_theme,
            runners: crate::runs::languages(&config.runners),
            keys: config.keys.keys().cloned().collect(),
        };
        if let Err(error) = self.compositor.request(&ui(&self.config)) {
            let builtin = Config::builtin().keys;
            if self.config.keys == builtin {
                return Err(error);
            }
            self.config.keys = builtin;
            self.config_error = Some(format!("whiteboard.{error}"));
            self.compositor.request(&ui(&self.config))?;
        }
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
        self.published = Published::default();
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
        object.id = self.board.next_id;
        self.check(&object)?;
        self.checkpoint();
        self.board.next_id += 1;
        let id = object.id;
        self.board.objects.push(object);
        self.board.claim(id);
        Ok(id)
    }

    fn add(&mut self, object: Object, select: bool) -> Result<Id, String> {
        let id = self.insert(object)?;
        if select {
            self.selection = vec![id];
        }
        self.sync()?;
        Ok(id)
    }

    fn pick(&mut self, action: Action, mode: PickMode, reply: Responder) {
        if let Some(old) = self.pending.take() {
            respond(&old.reply, Ok(cancelled()));
        }
        let token = self.next_token;
        self.next_token += 1;
        let pick = Pick {
            token,
            mode,
            hint: hint(&action).to_string(),
            tool: tool(&action).to_string(),
        };
        match self.compositor.request(&Request::Pick { pick }) {
            Ok(_) => {
                self.pending = Some(Pending {
                    token,
                    action,
                    reply,
                    again: None,
                    stay: false,
                })
            }
            Err(error) => respond(&reply, Err(error)),
        }
    }

    fn mark(&mut self, args: MarkArgs, reply: Responder) -> Result<Option<Value>, String> {
        let new = NewMark {
            select: true,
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
                        label: String::new(),
                    },
                    Tool::Frame => Shape::Frame {
                        rect,
                        title: new.title.clone(),
                        fill: new.fill,
                        slot: None,
                    },
                    _ => Shape::Rect {
                        rect,
                        fill: new.fill,
                        label: String::new(),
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
        let id = self.add(
            Object {
                id: 0,
                shape,
                color: new.color,
                width: new.width,
                placement,
                anchors: [None, None],
                font: None,
            },
            new.select,
        )?;
        Ok(json!({ "id": id }))
    }

    fn frame_around(&mut self, new: NewMark, window: &WindowRef) -> Result<Value, String> {
        let pad = self.config.defaults.frame_padding;
        let rect = window.rect.inflate(pad, pad);
        let id = self.add(
            Object {
                id: 0,
                shape: Shape::Frame {
                    rect,
                    title: new.title,
                    fill: new.fill,
                    slot: None,
                },
                color: new.color,
                width: new.width,
                placement: Placement::Below,
                anchors: [None, None],
                font: None,
            },
            new.select,
        )?;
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
            let mut copy = self.cloned(id)?;
            copy.shape.translate(DUPLICATE_OFFSET, DUPLICATE_OFFSET);
            copies.push(copy);
        }
        self.insert_group(copies)
    }

    fn cloned(&self, id: Id) -> Result<Object, String> {
        self.board
            .object(id)
            .cloned()
            .ok_or_else(|| "the annotation is gone".to_string())
    }

    fn insert_group(&mut self, copies: Vec<Object>) -> Result<Value, String> {
        let copies = self.board.renumbered(copies);
        for copy in &copies {
            self.check(copy)?;
        }
        self.checkpoint();
        self.selection = self.board.push_renumbered(copies);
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
        let id = self.add(
            Object {
                id: 0,
                shape,
                color: new.color,
                width: new.width,
                placement: if new.above {
                    Placement::Above
                } else {
                    Placement::Below
                },
                anchors,
                font: None,
            },
            new.select,
        )?;
        Ok(json!({ "id": id }))
    }

    fn note(&mut self, args: NoteArgs) -> Result<Value, String> {
        let edit = args.text.is_none();
        let note = self.note_object(args)?;
        let id = self.add(note, true)?;
        if edit {
            self.fresh = Some(id);
            self.type_into(id, None)?;
        }
        Ok(json!({ "id": id }))
    }

    fn note_object(&mut self, args: NoteArgs) -> Result<Object, String> {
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
        Ok(Object {
            id: 0,
            shape,
            color,
            width,
            placement,
            anchors: [None, None],
            font: Some(font),
        })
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
            select: true,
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
        let armed = self.pending.as_ref().is_some_and(Pending::armed);
        let restyle = Restyle {
            color,
            width,
            route,
            ..Restyle::default()
        };
        let restyling = !armed && !reset && !self.selection.is_empty();
        if !restyling {
            if reset {
                self.pen = Pen::default();
            }
            self.pen.color = color.or(self.pen.color);
            self.pen.width = width.or(self.pen.width);
            self.pen.route = route.or(self.pen.route);
            if self.mode {
                self.show_mode(true)?;
            }
            if armed {
                self.rearm();
            }
        }
        let fitting: Vec<Id> = self
            .selection
            .iter()
            .copied()
            .filter(|id| {
                restyling
                    && self
                        .board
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

    fn armed_with(&mut self, command: Command, answer: Option<Value>) -> Option<Value> {
        if answer.is_none()
            && let Some(pending) = self.pending.as_mut().filter(|pending| pending.armed())
        {
            pending.again = Some(command);
        }
        answer
    }

    fn rearm(&mut self) {
        if let Some(Pending {
            reply,
            again: Some(again),
            stay,
            ..
        }) = self.pending.take_if(|pending| pending.again.is_some())
        {
            self.arm(again, reply, stay);
            if self.pending.is_none() {
                let _ = self.compositor.request(&Request::CancelPick);
            }
        }
    }

    fn arm(&mut self, again: Command, reply: Responder, stay: bool) {
        self.command(again, reply);
        if let Some(pending) = &mut self.pending {
            pending.stay = stay;
        }
    }

    fn pen_label(&self) -> String {
        let config = &self.config;
        let color = self.pen.color.map(|color| {
            config
                .palette_names()
                .find(|name| config.palette.get(*name) == Some(&color))
                .map_or_else(|| color.to_string(), str::to_string)
        });
        let width = self.pen.width.map(|width| {
            config
                .widths
                .iter()
                .find(|(_, value)| **value == width)
                .map_or_else(|| width.to_string(), |(name, _)| name.clone())
        });
        match [color, width] {
            [None, None] => "default pen".into(),
            parts => format!(
                "pen {}",
                parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
            ),
        }
    }

    fn show_mode(&mut self, on: bool) -> Result<(), String> {
        let pen = self.pen_label();
        self.compositor.request(&Request::Mode { on, pen })?;
        self.mode = on;
        Ok(())
    }

    fn mode_key(&mut self, key: &str) -> Result<(), String> {
        let Some(bound) = self.config.keys.get(key).map(|key| key.bound.clone()) else {
            return Ok(());
        };
        match bound {
            Bound::Command(command) => {
                let first = self.next_token;
                self.command(command, Responder::Notify);
                if let Some(pending) = self
                    .pending
                    .as_mut()
                    .filter(|pending| self.mode && pending.token >= first)
                {
                    pending.stay = pending.again.is_some();
                }
            }
            Bound::Program(words) => {
                let own = std::env::current_exe().map_err(|e| e.to_string())?;
                let mut program = std::process::Command::new(own);
                program.args(words);
                crate::desktop::launch(program).map_err(|e| format!("cannot run driftly: {e}"))?;
            }
        }
        Ok(())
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
            "mode": self.mode,
            "undo": self.history.depth().0,
            "redo": self.history.depth().1,
            "unsaved": self.dirty,
            "warnings": self.config_error.iter().chain(&self.warnings).collect::<Vec<_>>(),
        })
    }

    fn run(&mut self, command: Command, reply: &Responder) -> Result<Option<Value>, String> {
        match command {
            Command::Status => Ok(Some(self.status())),
            Command::Welcome => self.welcome().map(Some),
            Command::List => Ok(Some(self.list())),
            Command::Quit => {
                self.quit = true;
                Ok(Some(Value::Null))
            }
            Command::Mark(ref args) => {
                let picking = self.mark(args.clone(), reply.clone())?;
                Ok(self.armed_with(command, picking))
            }
            Command::Arrow(ref args) => {
                let picking = self.arrow(args.clone(), reply.clone())?;
                Ok(self.armed_with(command, picking))
            }
            Command::Note(args) if args.file.is_some() => {
                self.note_file(args, links::Placed::Reply(reply.clone()))
            }
            Command::Note(args) => self.note(args).map(Some),
            Command::Edit { target } => {
                let id = self.single(target, "edit")?;
                self.begin_edit(id, None, reply.clone())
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
                let labelled = self.board.object(id).is_some_and(|object| {
                    !matches!(object.shape, Shape::Note { .. }) && object.shape.text().is_some()
                });
                if !labelled {
                    return Err("only a frame, an arrow, a box or an ellipse has a label".into());
                }
                self.checkpoint();
                if let Some(object) = self.board.object_mut(id) {
                    object.shape.set_text(text);
                }
                self.sync()?;
                Ok(Some(json!({ "id": id })))
            }
            Command::Duplicate { target } => {
                let ids = self.targets(target)?;
                self.duplicate(ids).map(Some)
            }
            Command::Copy { target } => {
                let ids = self.targets(target)?;
                self.copy(ids).map(Some)
            }
            Command::Paste => self.paste_at_pointer(reply.clone()),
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
            Command::Mode { switch } => {
                let on = match switch {
                    Switch::On => true,
                    Switch::Off => false,
                    Switch::Toggle => !self.mode,
                };
                self.show_mode(on)?;
                Ok(Some(json!({ "mode": on })))
            }
        }
    }

    fn undo(&mut self) -> Result<Value, String> {
        let carry = self.history.next_carry(false);
        let compositor = &mut self.compositor;
        let (objects, closed) = self.history.undo(&self.board.objects, |ids| {
            match compositor.request(&Request::Dismiss { ids: ids.to_vec() })? {
                Response::Dismissed { ids } => Ok(ids),
                _ => Err("bad reply from driftwm".into()),
            }
        })?;
        self.carry(carry)?;
        self.restore(objects)?;
        let mut answer = json!({ "undo": self.history.depth().0 });
        if !closed.is_empty() {
            answer["closed"] = json!(closed);
        }
        Ok(answer)
    }

    fn carry(&mut self, carried: Option<Carried>) -> Result<(), String> {
        match carried {
            Some(carried) => self
                .compositor
                .request(&Request::Carry { carried })
                .map(drop),
            None => Ok(()),
        }
    }

    fn redo(&mut self) -> Result<Value, String> {
        let carry = self.history.next_carry(true);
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
        self.carry(carry)?;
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
            self.type_into(id, None)?;
            if let Some((_, waiting)) = self.naming.replace((id, reply.clone())) {
                respond(&waiting, Ok(cancelled()));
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
        let windows = self.members(&area)?;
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

    fn members(&mut self, area: &Rect) -> Result<Vec<SavedWindow>, String> {
        let ids: Vec<u64> = self
            .inside_of(area)
            .iter()
            .map(|window| window.id)
            .collect();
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
        let Some(frame) = self.target_frame(target)? else {
            return self.notice(NO_FRAME);
        };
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
        let Shape::Frame { rect, .. } = &object.shape else {
            return Err(format!("annotation {id} is not a frame"));
        };
        let rect = *rect;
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
        let index = frame::current(&frames, last, &view.area)?;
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
    ) -> Result<Option<Frame>, String> {
        match target {
            FrameTarget::Here => return Ok(self.home(view, window)),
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
                let here = frame::current(&frames, last, &view.area);
                let forward = *target == FrameTarget::Next;
                let index = frame::step(frames.len(), here, forward)
                    .ok_or("there are no frames; draw one or run: frame number N --view")?;
                Ok(frames.swap_remove(index))
            }
        }
        .map(Some)
    }

    fn occupied(&self) -> Vec<Rect> {
        let windows = self.windows.iter().map(WindowInfo::rect);
        let objects = self
            .board
            .objects
            .iter()
            .filter(|object| !matches!(object.placement, Placement::Attached(_)))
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
                slot,
            },
            color: self.color_for(Tool::Frame, None)?,
            width: self.width_for(Tool::Frame, None)?,
            placement: Placement::Below,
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
        let frame = self
            .find(&target, &view, Some(&window.rect()), create)?
            .ok_or(NO_FRAME)?;
        let request = Request::Send {
            window: window.id,
            frame: frame.id,
            follow,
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

    fn target_frame(&mut self, target: Option<FrameTarget>) -> Result<Option<Frame>, String> {
        let view = self.view()?;
        self.find(&target.unwrap_or(FrameTarget::Here), &view, None, false)
    }

    fn notice(&mut self, text: &str) -> Result<Value, String> {
        self.compositor.request(&Request::Notice {
            text: text.into(),
            seconds: None,
        })?;
        Ok(noticed(text))
    }

    fn tile(&mut self, target: Option<FrameTarget>) -> Result<Value, String> {
        let Some(frame) = self.target_frame(target)? else {
            return self.notice(NO_FRAME);
        };
        let request = Request::Grid { frame: frame.id };
        let Response::Gridded { windows, columns } = self.compositor.request(&request)? else {
            return Err("bad reply from driftwm".into());
        };
        Ok(json!({ "frame": frame.id, "windows": windows, "columns": columns }))
    }

    fn relayout(&mut self, redo: bool) -> Result<Value, String> {
        let request = if redo {
            Request::LayoutRedo
        } else {
            Request::LayoutUndo
        };
        match self.compositor.request(&request)? {
            Response::Notice { text } => Ok(noticed(&text)),
            Response::Restored { windows, view } => {
                let mut answer = json!({ "windows": windows });
                if let Some(back) = view {
                    let now = self.view()?;
                    answer["zoom"] = json!(self.look(&now, back.center, back.zoom)?);
                    answer["center"] = json!([back.center[0], -back.center[1]]);
                }
                Ok(answer)
            }
            _ => Err("bad reply from driftwm".into()),
        }
    }

    fn frame_here(&mut self, number: u8) -> Result<Id, String> {
        let view = self.view()?;
        let title = format!("Frame {number}");
        let kept = self
            .board
            .numbered(number)
            .and_then(|object| match &object.shape {
                Shape::Frame { title: known, .. } if *known == title => Some(object.id),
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
                match self.find(&target, &view, None, create)? {
                    Some(frame) => self.visit(&view, &frame, toggle),
                    None => self.notice(NO_FRAME),
                }
            }
            FrameAction::Undo => self.relayout(false),
            FrameAction::Redo => self.relayout(true),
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

    fn picked(&mut self, action: Action, picked: Picked, select: bool) -> Result<Value, String> {
        match (action.chosen(select), picked) {
            (Action::Draw(new), Picked::Drawn { shape, window }) => self.place(new, shape, window),
            (Action::Draw(new), Picked::Window { window }) if new.tool == Tool::Frame => {
                self.frame_around(new, &window)
            }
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
            Event::EditWanted { id, at } => self.begin_edit(id, at, Responder::Notify).map(drop),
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
            Event::Changed {
                changes,
                revision,
                carried,
            } => {
                self.published.changed(&changes, revision);
                self.changed(changes, carried)
            }
            Event::Picked { token, picked } => {
                if let Some(pending) = self.pending.take_if(|pending| pending.token == token) {
                    let stay = pending.stay && self.mode;
                    let result = self.picked(pending.action, picked, !stay);
                    respond(&pending.reply, result);
                    if let Some(again) = pending.again.filter(|_| stay) {
                        self.arm(again, Responder::Notify, true);
                    }
                }
                Ok(())
            }
            Event::ModeKey { key } => self.mode_key(&key),
            Event::ModeEnded => {
                self.mode = false;
                Ok(())
            }
            Event::ClipboardChanged => {
                self.clipboard.changed();
                Ok(())
            }
            Event::ClipboardText { text, at, window } => {
                self.pasted(text, at, window);
                Ok(())
            }
            Event::PickCancelled { token } => {
                if let Some(pending) = self.pending.take_if(|pending| pending.token == token) {
                    respond(&pending.reply, Ok(cancelled()));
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

    fn changed(&mut self, changes: Vec<Change>, carried: Option<Carried>) -> Result<(), String> {
        if !changes
            .iter()
            .any(|change| self.board.object(change.id).is_some())
        {
            return Ok(());
        }
        self.checkpoint();
        if let Some(carried) = carried {
            self.history.carried(carried);
        }
        for Change { id, mut shape } in changes {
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
        let _ = self
            .compositor
            .request(&Request::Edit { id: None, at: None });
        let _ = self.compositor.request(&Request::Menu { menu: None });
        let _ = self.compositor.request(&Request::Laser { on: false });
        let _ = self.compositor.request(&Request::Mode {
            on: false,
            pen: String::new(),
        });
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

fn cancelled() -> Value {
    json!({ "cancelled": true })
}

fn noticed(text: &str) -> Value {
    json!({ "cancelled": true, "notice": text })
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
    use driftly_core::protocol::CarriedWindow;

    #[test]
    fn frame_tile_with_no_frame_in_view_shows_a_notice_instead_of_failing() {
        let root = crate::board::tests::scratch("session-no-frame-in-view");
        let (tx, _rx) = std::sync::mpsc::channel();
        let (compositor, held) = crate::compositor::fake::fake();
        let places = crate::paths::Places::scratch(&root);
        let config = crate::config::Config::builtin();
        let mut session = Session::new(config, None, tx, compositor, places, Saved::default());
        session.open(DEFAULT_BOARD);
        let far = Rect::new(5000.0, 0.0, 800.0, 600.0);
        let far = session.frame_object(far, "far".into(), None).unwrap();
        session.insert(far).unwrap();
        assert_eq!(
            session.tile(None),
            Ok(json!({ "cancelled": true, "notice": "No frame in view" }))
        );
        assert!(held.lock().unwrap().heard.contains(&"notice"));
        let near = Rect::new(1700.0, 0.0, 800.0, 600.0);
        let near = session.frame_object(near, "near".into(), None).unwrap();
        let near = session.insert(near).unwrap();
        assert_eq!(
            session.tile(None).unwrap()["frame"],
            json!(near),
            "a frame partly in view is the current one"
        );
    }

    #[test]
    fn switching_boards_replaces_the_items_instead_of_patching_them() {
        let root = crate::board::tests::scratch("session-switch-sets");
        let (tx, _rx) = std::sync::mpsc::channel();
        let (compositor, held) = crate::compositor::fake::fake();
        let places = crate::paths::Places::scratch(&root);
        let config = crate::config::Config::builtin();
        let mut session = Session::new(config, None, tx, compositor, places, Saved::default());
        session.open(DEFAULT_BOARD);
        let frame = Rect::new(0.0, 0.0, 800.0, 600.0);
        let frame = session.frame_object(frame, "here".into(), None).unwrap();
        session.insert(frame).unwrap();
        session.sync().unwrap();
        session.switch("other").unwrap();
        assert_eq!(
            held.lock().unwrap().heard.last(),
            Some(&"set"),
            "a frame on the new board that shares an id is no reshape of the old one"
        );
    }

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
            anchors: [None, None],
            font: None,
        }
    }

    fn shapes() -> [Shape; 3] {
        [
            Shape::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: false,
                label: String::new(),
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
    fn mode_session(
        name: &str,
        config: Config,
    ) -> (
        Session,
        std::sync::Arc<std::sync::Mutex<crate::compositor::fake::Held>>,
    ) {
        let root = crate::board::tests::scratch(name);
        let (tx, _rx) = std::sync::mpsc::channel();
        let (compositor, held) = crate::compositor::fake::fake();
        let places = crate::paths::Places::scratch(&root);
        let mut session = Session::new(config, None, tx, compositor, places, Saved::default());
        session.open(DEFAULT_BOARD);
        (session, held)
    }

    #[test]
    fn a_board_saved_with_a_frame_that_followed_windows_loads_as_a_plain_frame_at_its_rect() {
        let root = crate::board::tests::scratch("session-following-frame");
        let places = crate::paths::Places::scratch(&root);
        std::fs::create_dir_all(&places.boards).unwrap();
        let path = places.boards.join(format!("{DEFAULT_BOARD}.json"));
        std::fs::write(
            &path,
            r##"{"version":2,"next_id":2,"objects":[{"id":1,"shape":{"frame":{"rect":{"x":10.0,"y":20.0,"w":300.0,"h":200.0},"title":"Old","fill":false,"around":[7],"pad":32.0}},"color":"#8e8e93","width":4.0,"placement":"below","around":[{"app_id":"foot","title":"t"}]}]}"##,
        )
        .unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let (compositor, _held) = crate::compositor::fake::fake();
        let mut session = Session::new(
            Config::builtin(),
            None,
            tx,
            compositor,
            places,
            Saved::default(),
        );
        session.open(DEFAULT_BOARD);
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
        let object = session.board.object(1).unwrap();
        assert_eq!(
            object.shape,
            Shape::Frame {
                rect: Rect::new(10.0, 20.0, 300.0, 200.0),
                title: "Old".into(),
                fill: false,
                slot: None,
            }
        );
        assert!(
            session.item(object).is_some(),
            "shown with none of its windows open"
        );
        session.dirty = true;
        session.save();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            !saved.contains("around") && !saved.contains("pad"),
            "{saved}"
        );
    }

    #[test]
    fn the_mode_toggles_shows_the_pen_and_ends_when_the_compositor_says_so() {
        let (mut session, held) = mode_session("session-mode-toggle", Config::builtin());
        let toggle = || Command::Mode {
            switch: Switch::Toggle,
        };
        assert_eq!(
            session.run(toggle(), &Responder::Notify),
            Ok(Some(json!({ "mode": true })))
        );
        assert_eq!(held.lock().unwrap().mode.as_deref(), Some("default pen"));
        session
            .pen(Some("yellow".into()), Some("l".into()), None, false)
            .unwrap();
        assert_eq!(held.lock().unwrap().mode.as_deref(), Some("pen yellow l"));
        session.event(Event::ModeEnded);
        assert_eq!(session.status()["mode"], json!(false));
        assert_eq!(
            session.run(toggle(), &Responder::Notify),
            Ok(Some(json!({ "mode": true })))
        );
        session
            .run(
                Command::Mode {
                    switch: Switch::Off,
                },
                &Responder::Notify,
            )
            .unwrap();
        assert_eq!(held.lock().unwrap().mode, None);
        session.pen(Some("red".into()), None, None, false).unwrap();
        assert_eq!(
            held.lock().unwrap().mode,
            None,
            "the pen redraws no marker outside the mode"
        );
    }

    #[test]
    fn a_mode_key_runs_its_command_inside_the_daemon_and_an_unknown_one_does_nothing() {
        let (mut session, held) = mode_session("session-mode-key", Config::builtin());
        session.event(Event::ModeKey { key: "b".into() });
        let picks = held.lock().unwrap().picks.clone();
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].tool, "Box");
        assert!(matches!(
            picks[0].mode,
            PickMode::Draw {
                tool: Tool::Rect,
                ..
            }
        ));
        session.event(Event::ModeKey {
            key: "Ctrl+F13".into(),
        });
        assert_eq!(held.lock().unwrap().picks.len(), 1);
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn mode_keys_the_compositor_refuses_fall_back_to_the_built_in_table() {
        let config = Config::parse(json!({ "keys": { "Ctrl+Nope": "undo" } })).unwrap();
        let (mut session, held) = mode_session("session-mode-bad-key", config);
        held.lock().unwrap().unknown_key = Some("Ctrl+Nope".into());
        session.present(1.0).unwrap();
        let sent = held.lock().unwrap().keys.clone();
        assert_eq!(sent.len(), crate::config::Config::builtin().keys.len());
        assert!(!sent.contains(&"Ctrl+Nope".to_string()));
        assert!(
            session
                .config_error
                .as_deref()
                .is_some_and(|error| error.contains("Ctrl+Nope")),
            "{:?}",
            session.config_error
        );
    }

    #[test]
    fn a_frame_drawn_by_clicking_a_window_is_padded() {
        let (mut session, _held) = mode_session("session-frame-click", Config::builtin());
        let new = NewMark {
            select: true,
            tool: Tool::Frame,
            layer: None,
            fill: false,
            title: String::new(),
            color: session.config.color("gray").unwrap(),
            width: 2.0,
        };
        let window = WindowRef {
            id: 7,
            app_id: "foot".into(),
            title: "t".into(),
            rect: Rect::new(100.0, 50.0, 400.0, 300.0),
            csd: false,
        };
        let id = session
            .picked(Action::Draw(new), Picked::Window { window }, true)
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let object = session.board.object(id).unwrap();
        let pad = session.config.defaults.frame_padding;
        assert_eq!(
            object.shape,
            Shape::Frame {
                rect: Rect::new(
                    100.0 - pad,
                    50.0 - pad,
                    400.0 + 2.0 * pad,
                    300.0 + 2.0 * pad
                ),
                title: String::new(),
                fill: false,
                slot: None,
            }
        );
    }

    fn listening() -> (Responder, std::os::unix::net::UnixStream) {
        let (server, client) = std::os::unix::net::UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        (Responder::Client(std::sync::Arc::new(server)), client)
    }

    fn heard_back(client: &std::os::unix::net::UnixStream) -> Vec<String> {
        use std::io::BufRead;
        std::io::BufReader::new(client)
            .lines()
            .map_while(Result::ok)
            .collect()
    }

    fn box_tool() -> Command {
        Command::Mark(MarkArgs {
            tool: Tool::Rect,
            geometry: None,
            window: None,
            layer: None,
            fill: false,
            title: None,
            color: None,
            width: None,
        })
    }

    fn drawn() -> Picked {
        Picked::Drawn {
            shape: Shape::Rect {
                rect: Rect::new(0.0, 0.0, 50.0, 40.0),
                fill: false,
                label: String::new(),
            },
            window: None,
        }
    }

    #[test]
    fn a_cancelled_pick_answers_quietly_however_it_ends() {
        let (mut session, held) = mode_session("session-quiet-cancel", Config::builtin());
        let (first, client) = listening();
        session.command(box_tool(), first);
        let (second, later) = listening();
        session.command(box_tool(), second);
        assert_eq!(heard_back(&client), ["{\"ok\":{\"cancelled\":true}}"]);
        let token = held.lock().unwrap().picks.last().unwrap().token;
        session.event(Event::PickCancelled { token });
        assert_eq!(heard_back(&later), ["{\"ok\":{\"cancelled\":true}}"]);
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn a_tool_from_a_mode_key_stays_armed_and_leaves_what_it_drew_unselected() {
        let (mut session, held) = mode_session("session-armed-tool", Config::builtin());
        session.show_mode(true).unwrap();
        session.event(Event::ModeKey { key: "b".into() });
        for drawn_so_far in 1..=2 {
            let token = held.lock().unwrap().picks.last().unwrap().token;
            session.event(Event::Picked {
                token,
                picked: drawn(),
            });
            assert_eq!(session.board.objects.len(), drawn_so_far);
            assert!(session.selection.is_empty(), "the new box is not selected");
            assert_eq!(held.lock().unwrap().picks.len(), drawn_so_far + 1);
            assert!(session.pending.as_ref().is_some_and(|pending| pending.stay));
        }
        session.event(Event::ModeKey { key: "s".into() });
        assert!(
            session
                .pending
                .as_ref()
                .is_some_and(|pending| !pending.stay),
            "select drops the armed tool"
        );
        session.event(Event::ModeKey { key: "a".into() });
        let token = held.lock().unwrap().picks.last().unwrap().token;
        session.event(Event::PickCancelled { token });
        assert!(session.pending.is_none(), "Escape ends the armed tool");
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn a_tool_started_outside_the_mode_is_one_shot_and_selects_what_it_drew() {
        let (mut session, held) = mode_session("session-one-shot", Config::builtin());
        session.command(box_tool(), Responder::Notify);
        let token = held.lock().unwrap().picks[0].token;
        session.event(Event::Picked {
            token,
            picked: drawn(),
        });
        assert!(session.pending.is_none());
        assert_eq!(held.lock().unwrap().picks.len(), 1);
        assert_eq!(session.selection.len(), 1);
    }

    #[test]
    fn color_keys_change_the_pen_while_armed_the_selection_without_a_tool_else_the_pen() {
        let (mut session, held) = mode_session("session-pen-keys", Config::builtin());
        session.show_mode(true).unwrap();
        let yellow = session.config.color("yellow").unwrap();
        let red = session.config.color("red").unwrap();
        let id = session
            .insert(object(shapes()[0].clone()))
            .expect("a box goes in");
        session.selection = vec![id];
        let color = |session: &Session| session.board.object(id).unwrap().color;
        let before = color(&session);

        session.event(Event::ModeKey { key: "b".into() });
        session.event(Event::ModeKey { key: "4".into() });
        assert_eq!(session.pen.color, Some(red), "an armed tool takes the pen");
        assert_eq!(color(&session), before, "the selection keeps its color");
        let picks = held.lock().unwrap().picks.clone();
        assert!(
            matches!(&picks.last().unwrap().mode, PickMode::Draw { style, .. } if style.color == red),
            "the armed tool draws in the new color"
        );
        assert!(session.pending.as_ref().is_some_and(|pending| pending.stay));

        let token = picks.last().unwrap().token;
        session.event(Event::PickCancelled { token });
        session.event(Event::ModeKey { key: "2".into() });
        assert_eq!(color(&session), yellow, "no tool: the selection changes");
        assert_eq!(session.pen.color, Some(red), "and the pen stays");

        session.selection.clear();
        session.event(Event::ModeKey { key: "2".into() });
        assert_eq!(session.pen.color, Some(yellow), "neither: the pen changes");
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn undoing_a_carried_frame_moves_its_windows_back_before_the_frame() {
        let (mut session, held) = mode_session("session-carry-undo", Config::builtin());
        let frame = Rect::new(0.0, 0.0, 800.0, 600.0);
        let frame = session.frame_object(frame, "here".into(), None).unwrap();
        let id = session.insert(frame).unwrap();
        session.sync().unwrap();
        let mut moved = session.board.object(id).unwrap().shape.clone();
        moved.translate(100.0, 50.0);
        let revision = held.lock().unwrap().local(id, moved.clone());
        session.event(Event::Changed {
            changes: vec![Change { id, shape: moved }],
            revision,
            carried: Some(Carried {
                windows: vec![CarriedWindow {
                    id: 9,
                    at: [0.0, 0.0],
                }],
                by: [100.0, 50.0],
            }),
        });
        held.lock().unwrap().heard.clear();
        session.undo().unwrap();
        let (heard, carried) = {
            let held = held.lock().unwrap();
            (held.heard.clone(), held.carried.clone())
        };
        assert_eq!(heard.first(), Some(&"carry"), "{heard:?}");
        assert!(heard.contains(&"patch"), "{heard:?}");
        assert_eq!(
            carried,
            vec![Carried {
                windows: vec![CarriedWindow {
                    id: 9,
                    at: [100.0, 50.0],
                }],
                by: [-100.0, -50.0],
            }]
        );
        session.redo().unwrap();
        assert_eq!(held.lock().unwrap().carried[1].by, [100.0, 50.0]);
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    fn boxed(rect: Rect) -> Object {
        Object {
            id: 0,
            shape: Shape::Rect {
                rect,
                fill: false,
                label: String::new(),
            },
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            placement: Placement::Below,
            anchors: [None, None],
            font: None,
        }
    }

    fn joining(from: Anchor, to: Anchor) -> Object {
        Object {
            shape: Shape::Connector {
                from,
                to,
                route: Route::Straight,
                heads: Heads::End,
                dashed: false,
                label: String::new(),
            },
            ..boxed(Rect::new(0.0, 0.0, 1.0, 1.0))
        }
    }

    fn copy_of(ids: &[Id]) -> Command {
        Command::Copy {
            target: Target::Ids(ids.to_vec()),
        }
    }

    #[test]
    fn a_tool_that_cannot_rearm_ends_the_compositor_pick_instead_of_orphaning_it() {
        let config = Config::parse(json!({
            "palette": { "mine": "#123456" },
            "keys": { "x": "mark rect --color mine" },
        }))
        .unwrap();
        let (mut session, held) = mode_session("session-rearm-fails", config);
        session.show_mode(true).unwrap();
        session.event(Event::ModeKey { key: "x".into() });
        assert!(session.pending.is_some());
        session.config = Config::builtin();
        held.lock().unwrap().heard.clear();
        session.event(Event::ModeKey { key: "4".into() });
        assert!(session.pending.is_none());
        assert!(
            held.lock().unwrap().heard.contains(&"cancel_pick"),
            "the pick the daemon no longer tracks is ended"
        );
    }

    #[test]
    fn a_copy_pastes_at_the_pointer_on_another_board_with_arrows_joining_the_copies() {
        let (mut session, held) = mode_session("session-copy-paste", Config::builtin());
        let a = session
            .insert(boxed(Rect::new(0.0, 0.0, 100.0, 50.0)))
            .unwrap();
        let b = session
            .insert(boxed(Rect::new(300.0, 0.0, 100.0, 50.0)))
            .unwrap();
        let c = session
            .insert(boxed(Rect::new(600.0, 0.0, 100.0, 50.0)))
            .unwrap();
        let inside = session
            .insert(joining(Anchor::Item(a), Anchor::Item(b)))
            .unwrap();
        let outward = session
            .insert(joining(Anchor::Item(b), Anchor::Item(c)))
            .unwrap();
        session.sync().unwrap();
        let (reply, client) = listening();
        session.command(copy_of(&[a, b, inside, outward]), reply);
        assert_eq!(heard_back(&client).len(), 1);
        session.open("elsewhere");
        held.lock().unwrap().pointer = [2000.0, 1000.0];
        let (reply, client) = listening();
        session.command(Command::Paste, reply);
        let answer = heard_back(&client);
        assert!(answer[0].contains("\"ids\""), "{answer:?}");
        let pasted: Vec<&Object> = session.board.objects.iter().collect();
        assert_eq!(pasted.len(), 4, "the copy outlives the board switch");
        let ids: Vec<Id> = pasted.iter().map(|object| object.id).collect();
        assert_eq!(session.selection, ids);
        assert_eq!(
            pasted[0].shape.bounds(),
            Rect::new(1800.0, 975.0, 100.0, 50.0),
            "the group is centered on the pointer"
        );
        assert_eq!(
            pasted[1].shape.bounds(),
            Rect::new(2100.0, 975.0, 100.0, 50.0)
        );
        let ends = |object: &Object| match &object.shape {
            Shape::Connector { from, to, .. } => (*from, *to),
            _ => panic!("an arrow"),
        };
        assert_eq!(
            ends(pasted[2]),
            (Anchor::Item(ids[0]), Anchor::Item(ids[1])),
            "an arrow between copies joins the copies"
        );
        assert_eq!(
            ends(pasted[3]),
            (Anchor::Item(ids[1]), Anchor::Point([2450.0, 1000.0])),
            "an end on something left behind stays where it was drawn, moved with the group"
        );
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn paste_takes_whichever_came_last_the_copy_or_the_clipboard_text() {
        let (mut session, held) = mode_session("session-paste-newer", Config::builtin());
        let a = session
            .insert(boxed(Rect::new(0.0, 0.0, 100.0, 50.0)))
            .unwrap();
        session.sync().unwrap();
        held.lock().unwrap().clipboard = true;
        session.command(copy_of(&[a]), Responder::Notify);
        session.event(Event::ClipboardChanged);
        let (reply, client) = listening();
        session.command(Command::Paste, reply);
        assert!(
            heard_back(&client).is_empty(),
            "the answer waits for the text"
        );
        assert!(held.lock().unwrap().heard.contains(&"paste_text"));
        session.event(Event::ClipboardText {
            text: "from a browser\r\n".into(),
            at: [40.0, 60.0],
            window: None,
        });
        assert_eq!(heard_back(&client).len(), 1);
        let note = session.board.objects.last().unwrap();
        assert_eq!(note.shape.text(), Some("from a browser"));
        assert_eq!(note.shape.bounds().x, 40.0);

        session.command(copy_of(&[a]), Responder::Notify);
        held.lock().unwrap().heard.clear();
        let before = session.board.objects.len();
        session.command(Command::Paste, Responder::Notify);
        assert!(!held.lock().unwrap().heard.contains(&"paste_text"));
        assert_eq!(session.board.objects.len(), before + 1, "a newer copy wins");
        assert!(session.warnings.is_empty(), "{:?}", session.warnings);
    }

    #[test]
    fn clipboard_text_that_cannot_be_read_falls_back_to_the_copy() {
        let (mut session, held) = mode_session("session-paste-unreadable", Config::builtin());
        let a = session
            .insert(boxed(Rect::new(0.0, 0.0, 100.0, 50.0)))
            .unwrap();
        session.sync().unwrap();
        held.lock().unwrap().clipboard = true;
        session.command(copy_of(&[a]), Responder::Notify);
        session.event(Event::ClipboardChanged);
        let (reply, client) = listening();
        session.command(Command::Paste, reply);
        session.event(Event::ClipboardText {
            text: "  \n".into(),
            at: [40.0, 60.0],
            window: None,
        });
        let answer = heard_back(&client);
        assert!(answer[0].contains("\"ids\""), "{answer:?}");
        assert_eq!(session.board.objects.len(), 2);
        held.lock().unwrap().heard.clear();
        session.command(Command::Paste, Responder::Notify);
        assert!(
            !held.lock().unwrap().heard.contains(&"paste_text"),
            "the unreadable text is no longer the newer one"
        );
    }

    #[test]
    fn a_frame_save_waiting_for_a_title_that_is_replaced_answers_quietly() {
        let (mut session, _held) = mode_session("session-naming-replaced", Config::builtin());
        let untitled = |session: &mut Session, x: f64| {
            let frame = Rect::new(x, 0.0, 400.0, 300.0);
            let frame = session.frame_object(frame, String::new(), None).unwrap();
            session.insert(frame).unwrap()
        };
        let first = untitled(&mut session, 0.0);
        let second = untitled(&mut session, 1000.0);
        session.sync().unwrap();
        let save = |id| Command::Frame {
            action: FrameAction::Save { id: Some(id) },
        };
        let (reply, client) = listening();
        session.command(save(first), reply);
        session.command(save(second), Responder::Notify);
        assert_eq!(heard_back(&client), ["{\"ok\":{\"cancelled\":true}}"]);
    }

    #[test]
    fn with_no_copy_paste_reads_the_clipboard_and_says_when_it_holds_no_text() {
        let (mut session, _held) = mode_session("session-paste-empty", Config::builtin());
        let (reply, client) = listening();
        session.command(Command::Paste, reply);
        assert_eq!(
            heard_back(&client),
            ["{\"err\":\"the clipboard holds no text\"}"]
        );
    }
}
