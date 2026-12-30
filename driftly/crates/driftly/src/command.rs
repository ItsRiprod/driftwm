use driftly_core::model::{Anchor, Heads, Id, NoteStyle, Point, Route};
use driftly_core::tiling::Direction;
use driftly_core::tools::Tool;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Ids(Vec<Id>),
    Selected,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerArg {
    Below,
    Attached,
    Above,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Geometry {
    Drag { from: Point, to: Point },
    Points(Vec<Point>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardAction {
    List,
    Switch { name: String },
    New { name: String },
    Save { name: String, force: bool },
    Delete { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitTarget {
    Board,
    Selected,
    Id(Id),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameTarget {
    Number(u8),
    Name(String),
    Item(Id),
    Next,
    Prev,
    Here,
    Toward(Direction),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameAction {
    Number {
        number: u8,
        id: Option<Id>,
        view: bool,
    },
    Unnumber {
        number: u8,
    },
    Go {
        target: FrameTarget,
        create: bool,
    },
    Send {
        target: FrameTarget,
        follow: bool,
        create: bool,
    },
    Undo,
    Redo,
    Tile {
        target: Option<FrameTarget>,
    },
    List,
    Save {
        id: Option<Id>,
    },
    Paste {
        name: String,
        at: Option<Point>,
    },
    Launch {
        target: Option<FrameTarget>,
    },
    Rename {
        from: String,
        to: String,
    },
    Forget {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkArgs {
    pub tool: Tool,
    pub geometry: Option<Geometry>,
    pub window: Option<u64>,
    pub layer: Option<LayerArg>,
    pub fill: bool,
    pub title: Option<String>,
    pub color: Option<String>,
    pub width: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrowArgs {
    pub ends: Option<(Anchor, Anchor)>,
    pub route: Option<Route>,
    pub heads: Option<Heads>,
    pub dashed: bool,
    pub label: Option<String>,
    pub color: Option<String>,
    pub width: Option<String>,
    pub layer: Option<LayerArg>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteArgs {
    pub at: Option<Point>,
    pub window: Option<u64>,
    pub text: Option<String>,
    pub style: NoteStyle,
    pub size: Option<String>,
    pub color: Option<String>,
    pub layer: Option<LayerArg>,
    pub wrap: Option<String>,
    pub max_height: Option<String>,
    pub file: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockRef {
    pub id: Id,
    pub block: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenPlace {
    File,
    Folder,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Switch {
    On,
    Off,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    Lock,
    Hide,
    Laser,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetArgs {
    pub target: Target,
    pub color: Option<String>,
    pub width: Option<String>,
    pub fill: Option<bool>,
    pub layer: Option<LayerArg>,
    pub window: Option<u64>,
    pub route: Option<Route>,
    pub heads: Option<Heads>,
    pub dashed: Option<bool>,
    pub size: Option<String>,
    pub style: Option<NoteStyle>,
    pub wrap: Option<String>,
    pub max_height: Option<String>,
}

impl SetArgs {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            color: None,
            width: None,
            fill: None,
            layer: None,
            window: None,
            route: None,
            heads: None,
            dashed: None,
            size: None,
            style: None,
            wrap: None,
            max_height: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Status,
    Welcome,
    Quit,
    List,
    Mark(MarkArgs),
    Arrow(ArrowArgs),
    Note(NoteArgs),
    Edit {
        target: Target,
    },
    Flag {
        flag: Flag,
        switch: Switch,
    },
    Fit {
        what: FitTarget,
    },
    Frame {
        action: FrameAction,
    },
    Select {
        target: Option<Target>,
    },
    Remove {
        target: Option<Target>,
    },
    Set(SetArgs),
    Label {
        target: Target,
        text: String,
    },
    Duplicate {
        target: Target,
    },
    Copy {
        target: Target,
    },
    Paste,
    Actions {
        target: Option<Target>,
    },
    Link {
        file: Option<String>,
        target: Target,
    },
    Unlink {
        target: Target,
    },
    Refresh {
        ids: Vec<Id>,
    },
    Open {
        place: OpenPlace,
        target: Target,
    },
    Undo,
    Redo,
    Clear,
    Pen {
        color: Option<String>,
        width: Option<String>,
        route: Option<Route>,
        reset: bool,
    },
    Scale {
        value: Option<f64>,
    },
    Board {
        action: BoardAction,
    },
    Run {
        block: Option<BlockRef>,
        term: bool,
        yes: bool,
    },
    Stop {
        block: Option<BlockRef>,
        all: bool,
    },
    Runs,
    Mode {
        switch: Switch,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bound {
    Command(Command),
    Program(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Ok(Value),
    Err(String),
}

pub fn flip_point(point: Point) -> Point {
    [point[0], -point[1]]
}

pub fn flip(shape: &driftly_core::model::Shape) -> driftly_core::model::Shape {
    use driftly_core::model::Shape;
    let mut flipped = shape.clone();
    match &mut flipped {
        Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Frame { rect, .. } => {
            rect.y = -rect.y;
        }
        Shape::Underline { from, to } => {
            *from = flip_point(*from);
            *to = flip_point(*to);
        }
        Shape::Freehand { points } => {
            for point in points {
                *point = flip_point(*point);
            }
        }
        Shape::Connector { from, to, .. } => {
            for anchor in [from, to] {
                if let Anchor::Point(point) = anchor {
                    *point = flip_point(*point);
                }
            }
        }
        Shape::Note { at, .. } => *at = flip_point(*at),
    }
    flipped
}
