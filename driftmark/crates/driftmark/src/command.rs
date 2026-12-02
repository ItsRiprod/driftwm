use driftmark_core::model::{Anchor, Heads, Id, NoteStyle, Point, Route};
use driftmark_core::tools::Tool;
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
    Around(Vec<u64>),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];

    pub fn horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn unit(self) -> Point {
        match self {
            Self::Left => [-1.0, 0.0],
            Self::Right => [1.0, 0.0],
            Self::Up => [0.0, -1.0],
            Self::Down => [0.0, 1.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceTarget {
    Slot(u8),
    Name(String),
    Item(Id),
    Next,
    Prev,
    Here,
    Toward(Direction),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceAction {
    Assign {
        slot: u8,
        id: Option<Id>,
        view: bool,
    },
    Unassign {
        slot: u8,
    },
    Go {
        target: SpaceTarget,
        create: bool,
    },
    Send {
        target: SpaceTarget,
        follow: bool,
        create: bool,
    },
    Move {
        direction: Direction,
    },
    Tile {
        target: Option<SpaceTarget>,
    },
    List,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionAction {
    Save {
        id: Option<Id>,
        name: Option<String>,
        force: bool,
    },
    List,
    Delete {
        name: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Paste {
        name: String,
        at: Option<Point>,
    },
    Launch {
        target: Option<SpaceTarget>,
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
    pub lang: Option<String>,
    pub size: Option<String>,
    pub color: Option<String>,
    pub layer: Option<LayerArg>,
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
    pub lang: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Status,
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
    Space {
        action: SpaceAction,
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
    Session {
        action: SessionAction,
    },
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

pub fn flip(shape: &driftmark_core::model::Shape) -> driftmark_core::model::Shape {
    use driftmark_core::model::Shape;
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
