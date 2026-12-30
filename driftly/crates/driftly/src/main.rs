mod board;
mod command;
mod compositor;
mod config;
mod daemon;
mod desktop;
mod doctor;
mod frame;
mod history;
mod linked;
mod paths;
mod published;
mod runs;
mod session;
mod snapshot;
mod wallpaper;
mod window;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use driftly_core::model::{Anchor, Heads, NoteStyle, Point, Route};
use driftly_core::protocol::{Request, Response};
use driftly_core::tiling::Direction;
use driftly_core::tools::Tool;
use serde_json::Value;

use command::{
    ArrowArgs, BlockRef, BoardAction, Bound, Command, FitTarget, Flag, FrameAction, FrameTarget,
    Geometry, LayerArg, MarkArgs, NoteArgs, OpenPlace, Reply, SetArgs, Switch, Target, flip_point,
};

#[derive(Parser)]
#[command(
    name = "driftly",
    version,
    about = "Annotations around windows on the driftwm canvas"
)]
struct Cli {
    /// Also show a failure on screen: in the chip at the top, or as a desktop notification when driftwm cannot show it
    #[arg(long, global = true)]
    notify: bool,
    #[command(subcommand)]
    command: Sub,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Rect,
    Ellipse,
    Underline,
    Freehand,
    Frame,
}

#[derive(Clone, Copy, ValueEnum)]
enum RouteOpt {
    Straight,
    Elbow,
    Curve,
}

#[derive(Clone, Copy, ValueEnum)]
enum HeadsOpt {
    End,
    Both,
}

#[derive(Clone, Copy, ValueEnum)]
enum OpenOpt {
    File,
    Folder,
    Terminal,
}

#[derive(Clone, Copy, ValueEnum)]
enum StyleOpt {
    Plain,
    Sticky,
}

#[derive(Clone, Copy, ValueEnum)]
enum FlagOpt {
    Lock,
    Hide,
    Laser,
}

#[derive(Clone, Copy, ValueEnum)]
enum SwitchOpt {
    On,
    Off,
    Toggle,
}

#[derive(Clone, Copy, ValueEnum)]
enum LayerOpt {
    Below,
    Attached,
    Above,
}

#[derive(Args)]
struct NotePlace {
    /// Canvas X,Y of the top-left corner instead of the pointer
    #[arg(long, allow_hyphen_values = true)]
    at: Option<String>,
    /// Attach to this window id
    #[arg(long)]
    window: Option<u64>,
    /// The text; with it the note is not opened for typing
    #[arg(long, conflicts_with = "file")]
    text: Option<String>,
    /// Show this existing Markdown file in the note and keep the two in step
    #[arg(long)]
    file: Option<String>,
    /// s, m, l, xl or a number
    #[arg(long)]
    size: Option<String>,
    #[arg(long)]
    color: Option<String>,
    #[arg(long, value_enum)]
    layer: Option<LayerOpt>,
    /// Wrap width in canvas units, or auto to be as wide as the longest line
    #[arg(long)]
    wrap: Option<String>,
    /// Height cap in canvas units, or auto to show all of it
    #[arg(long)]
    max_height: Option<String>,
}

#[derive(Subcommand)]
enum WindowSub {
    /// Kill the focused window's process with SIGKILL, for a window that ignores close
    Kill,
    /// Give the focused window this content size (WxH, or 720p, 1080p, square, vertical), set the zoom to 1 and center it
    Size { size: String },
    /// Lock the focused window's size or aspect ratio until it closes, or unlock it; with nothing, print its lock
    Lock {
        #[arg(value_enum)]
        lock: Option<window::LockArg>,
    },
}

#[derive(Subcommand)]
enum BoardSub {
    /// List the saved boards
    List,
    /// Open another board
    Switch { name: String },
    /// Start a new, empty board
    New { name: String },
    /// Save a copy of the open board under another name
    Save {
        name: String,
        #[arg(long)]
        force: bool,
    },
    /// Delete a saved board
    Delete { name: String },
}

#[derive(Subcommand)]
enum FrameSub {
    /// Number a frame: the id given, the selected frame, or with nothing selected the frame the view is in
    Number {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        number: u8,
        id: Option<u64>,
        /// Number the current view instead: a new frame around it, or the "Frame N" frame moved to it
        #[arg(long, conflicts_with = "id")]
        view: bool,
    },
    /// Take the number off its frame
    Unnumber {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        number: u8,
    },
    /// Move the view to a frame (a number, a title, item:ID, here, next, prev, left, right, up or down); a number or title again returns to the view before
    Go {
        target: String,
        /// Make a frame with that title if there is none
        #[arg(long)]
        create: bool,
    },
    /// Move the focused window into a frame
    Send {
        target: String,
        /// Then go there
        #[arg(long)]
        follow: bool,
        /// Make a frame with that title if there is none
        #[arg(long)]
        create: bool,
    },
    /// Go to the next frame
    Next,
    /// Go to the previous frame
    Prev,
    /// Arrange the windows in a frame in a grid (the current frame unless one is named)
    Tile { target: Option<String> },
    /// Undo the last change frame send or frame tile made to where windows sit
    Undo,
    /// Redo the last undone frame layout change
    Redo,
    /// List the frames on the board and the saved frames that are not on it, as JSON
    List,
    /// Save a frame with the marks and the windows inside it under its title, replacing a saved frame of that title (the id given, the selected frame, or the frame the view is in); an untitled frame is named first
    Save { id: Option<u64> },
    /// Put a saved frame on the canvas, its windows as placeholders; without --at click where it goes
    Paste {
        name: String,
        /// Canvas X,Y of the frame's top-left corner (Y grows upward)
        #[arg(long, allow_hyphen_values = true)]
        at: Option<String>,
    },
    /// Launch every placeholder in a frame (the current frame unless one is named)
    Launch { target: Option<String> },
    /// Rename a saved frame
    Rename { from: String, to: String },
    /// Delete a saved frame; the frame on the board stays
    Forget { name: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum MenuTab {
    Frames,
    Hotkeys,
    Mode,
    Notes,
    Wallpaper,
}

#[derive(Subcommand)]
enum Sub {
    /// Run the daemon that owns the board
    Daemon,
    /// Open the menu in rofi on its frames, hotkeys, whiteboard mode, notes or wallpaper tab
    Menu {
        #[arg(value_enum, default_value = "frames")]
        tab: MenuTab,
    },
    /// List the key, mouse, gesture and touch bindings of driftly.lua as JSON
    Binds,
    /// Act on the focused window
    Window {
        #[command(subcommand)]
        action: WindowSub,
    },
    /// Show the daemon's state as JSON
    Status,
    /// Put the welcome notes in a frame titled Welcome at home, leaving out those already on the board
    Welcome,
    /// List what is missing for the desktop (bound programs, portals, password prompts, notifications, X11 apps) with the fix for each; changes nothing
    Doctor,
    /// Print a dl.monitor line for each connected monitor, ready to paste into driftly.lua
    Monitors,
    /// Set the background to a picture or a .glsl shader; without a path, choose from a menu
    Wallpaper {
        path: Option<String>,
        /// Choose a picture in a file dialog
        #[arg(long, conflicts_with_all = ["path", "list"])]
        choose: bool,
        /// List the shaders that come with driftly as JSON
        #[arg(long, conflicts_with = "path")]
        list: bool,
    },
    /// Stop the daemon
    Quit,
    /// List the annotations on the open board as JSON
    List,
    /// Draw a mark; without coordinates, drag it out with the pointer
    Mark {
        kind: Kind,
        /// One corner or end, as canvas X,Y (Y grows upward)
        #[arg(long, allow_hyphen_values = true, requires = "to")]
        from: Option<String>,
        /// The opposite corner or end, as canvas X,Y
        #[arg(long, allow_hyphen_values = true, requires = "from")]
        to: Option<String>,
        /// A freehand stroke as "X,Y X,Y ..."
        #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["from", "to"])]
        points: Option<String>,
        /// Attach to this window id
        #[arg(long)]
        window: Option<u64>,
        #[arg(long, value_enum)]
        layer: Option<LayerOpt>,
        #[arg(long)]
        fill: bool,
        /// A frame's title
        #[arg(long)]
        title: Option<String>,
        /// A palette name or #rrggbb / #rrggbbaa
        #[arg(long)]
        color: Option<String>,
        /// s, m, l, xl or a number
        #[arg(long)]
        width: Option<String>,
    },
    /// Draw an arrow; without ends, click or drag from the start to the end
    Arrow {
        /// X,Y, window:ID or item:ID
        #[arg(long, allow_hyphen_values = true, requires = "to")]
        from: Option<String>,
        /// X,Y, window:ID or item:ID
        #[arg(long, allow_hyphen_values = true, requires = "from")]
        to: Option<String>,
        #[arg(long, value_enum)]
        route: Option<RouteOpt>,
        #[arg(long, value_enum)]
        heads: Option<HeadsOpt>,
        #[arg(long)]
        dashed: bool,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        width: Option<String>,
        /// below or above
        #[arg(long, value_enum)]
        layer: Option<LayerOpt>,
    },
    /// Put a note at the pointer and start typing; Escape finishes
    Note {
        /// A paper card instead of plain text
        #[arg(long)]
        sticky: bool,
        #[command(flatten)]
        place: NotePlace,
    },
    /// Type into a note, a frame's title or the label of an arrow, a box or an ellipse (the selection unless an id is given)
    Edit {
        target: Option<String>,
    },
    /// Annotations ignore the pointer
    Lock,
    Unlock,
    /// Stop drawing annotations
    Hide,
    Show,
    /// Flip lock, hide or laser
    Toggle {
        #[arg(value_enum)]
        what: FlagOpt,
    },
    /// A pointer trail for pointing at things
    Laser {
        /// on or off; without it the laser is flipped
        state: Option<String>,
    },
    /// Move the view to show the whole board, the selection or one annotation
    Fit {
        /// board, selected or an annotation id
        #[arg(default_value = "board")]
        what: String,
    },
    /// Frames: numbered desktops, and saved frames pasted back with their windows as placeholders
    Frame {
        #[command(subcommand)]
        action: FrameSub,
    },
    /// Select annotations; without ids, click the one to select; 'none' clears the selection
    Select {
        /// annotation id, or 'none'
        #[arg(value_name = "ID")]
        targets: Vec<String>,
    },
    /// Delete annotations; without ids, click the one to delete
    Rm {
        /// annotation id, or 'selected'
        #[arg(value_name = "ID")]
        targets: Vec<String>,
    },
    /// Change an annotation (the selection unless an id is given)
    Set {
        target: Option<String>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        width: Option<String>,
        #[arg(long, conflicts_with = "no_fill")]
        fill: bool,
        #[arg(long)]
        no_fill: bool,
        /// below or above; attached takes --window ID or lets you click the window
        #[arg(long, value_enum)]
        layer: Option<LayerOpt>,
        #[arg(long)]
        window: Option<u64>,
        /// An arrow's route
        #[arg(long, value_enum)]
        route: Option<RouteOpt>,
        /// An arrow's heads
        #[arg(long, value_enum)]
        heads: Option<HeadsOpt>,
        #[arg(long, conflicts_with = "solid")]
        dashed: bool,
        #[arg(long)]
        solid: bool,
        /// A note's text size: s, m, l, xl or a number
        #[arg(long)]
        size: Option<String>,
        /// A note's look: plain text or a paper card
        #[arg(long, value_enum)]
        style: Option<StyleOpt>,
        /// A note's wrap width in canvas units, or auto
        #[arg(long)]
        wrap: Option<String>,
        /// A note's height cap in canvas units, or auto
        #[arg(long)]
        max_height: Option<String>,
    },
    /// Set a frame's title or the label of an arrow, a box or an ellipse (the selection unless --id is given)
    Label {
        text: String,
        #[arg(long)]
        id: Option<String>,
    },
    /// Duplicate an annotation (the selection unless an id is given)
    Dup {
        target: Option<String>,
    },
    /// Copy annotations (the selection unless an id is given) to paste them on any board
    Copy {
        target: Option<String>,
    },
    /// Paste at the pointer: the copied annotations, or the clipboard's text as a note when it was copied after them
    Paste,
    /// Open the actions menu for the selection, the annotation given, or one you click when nothing is selected
    Actions {
        target: Option<String>,
    },
    /// Link a note (the selection unless an id is given) to an existing file; the file's text replaces the note's
    Link {
        /// The file, or with --choose the note's id
        path: Option<String>,
        id: Option<String>,
        /// Choose the file in a file dialog
        #[arg(long)]
        choose: bool,
    },
    /// Stop syncing a linked note (the selection unless an id is given) with its file; the note keeps its text and the file is untouched
    Unlink {
        target: Option<String>,
    },
    /// Read linked notes again from their files: these ids, or every linked note on the board
    Refresh {
        ids: Vec<String>,
    },
    /// Open a linked note's file, its folder in the file manager, or a terminal there
    Open {
        #[arg(value_enum)]
        place: OpenOpt,
        target: Option<String>,
    },
    Undo,
    Redo,
    /// Remove every annotation from the open board
    Clear,
    /// Set what new marks look like; with no tool armed, restyles the selection instead
    Pen {
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        width: Option<String>,
        /// The route of new arrows
        #[arg(long, value_enum)]
        route: Option<RouteOpt>,
        #[arg(long)]
        reset: bool,
    },
    /// Show or set the size multiplier for strokes and titles
    Scale {
        value: Option<f64>,
    },
    /// Saved boards
    Board {
        #[command(subcommand)]
        action: BoardSub,
    },
    /// Run a note's run block: ID, or ID:N for its Nth run block; without it the block the cursor is in while typing, else the selected note's only run block
    Run {
        /// note id, or ID:N for its Nth run block
        #[arg(value_name = "ID[:N]")]
        block: Option<String>,
        /// Run it in whiteboard.terminal
        #[arg(long)]
        term: bool,
        /// Start a confirm block without the second click
        #[arg(long)]
        yes: bool,
    },
    /// Stop runs: ID stops every run of that note, ID:N one block; without it the selected note's runs
    Stop {
        /// note id, or ID:N for its Nth run block
        #[arg(value_name = "ID[:N]", conflicts_with = "all")]
        block: Option<String>,
        /// Stop every run
        #[arg(long)]
        all: bool,
    },
    /// List the running blocks and each block's last result as JSON
    Runs,
    /// Whiteboard mode: plain keys run whiteboard commands and the focused window gets none of them
    Mode {
        #[arg(value_enum)]
        state: SwitchOpt,
    },
}

fn point(text: &str) -> Result<Point, String> {
    let error = || format!("'{text}' is not a point like 120,-40");
    let (x, y) = text.split_once(',').ok_or_else(error)?;
    let parse = |part: &str| part.trim().parse::<f64>().map_err(|_| error());
    Ok(flip_point([parse(x)?, parse(y)?]))
}

fn note(place: NotePlace, style: NoteStyle) -> Result<Command, String> {
    Ok(Command::Note(NoteArgs {
        at: place.at.as_deref().map(point).transpose()?,
        window: place.window,
        text: place.text,
        style,
        size: place.size,
        color: place.color,
        layer: place.layer.map(layer),
        wrap: place.wrap,
        max_height: place.max_height,
        file: place.file.as_deref().map(paths::expand).transpose()?,
    }))
}

fn link(path: Option<String>, id: Option<String>, choose: bool) -> Result<Command, String> {
    let (file, id) = match (choose, path, id) {
        (true, id, None) => (None, id),
        (true, _, Some(_)) => return Err("--choose takes only a note id".into()),
        (false, Some(path), id) => (Some(paths::expand(&path)?), id),
        (false, None, _) => return Err("give the file to link, or --choose".into()),
    };
    Ok(Command::Link {
        file,
        target: target(id.as_deref(), Target::Selected)?,
    })
}

fn block_ref(text: &str) -> Result<BlockRef, String> {
    let error = || format!("'{text}' is not a run block like 12 or 12:2");
    let (id, block) = match text.split_once(':') {
        Some((id, block)) => (id, Some(block)),
        None => (text, None),
    };
    let block = match block.map(str::parse::<usize>) {
        None => None,
        Some(Ok(block)) if block > 0 => Some(block - 1),
        Some(_) => return Err(error()),
    };
    Ok(BlockRef {
        id: id.parse().map_err(|_| error())?,
        block,
    })
}

fn anchor(text: &str) -> Result<Anchor, String> {
    let id = |digits: &str, what: &str| {
        digits
            .parse::<u64>()
            .map_err(|_| format!("'{text}' is not {what} like {what}:12"))
    };
    match text.split_once(':') {
        Some(("window", digits)) => id(digits, "window").map(Anchor::Window),
        Some(("item", digits)) => id(digits, "item").map(Anchor::Item),
        Some(("point", rest)) => point(rest).map(Anchor::Point),
        _ => point(text)
            .map(Anchor::Point)
            .map_err(|_| format!("'{text}' is not an end: use X,Y, window:ID or item:ID")),
    }
}

fn flag(flag: Flag, switch: Switch) -> Command {
    Command::Flag { flag, switch }
}

fn route(route: RouteOpt) -> Route {
    match route {
        RouteOpt::Straight => Route::Straight,
        RouteOpt::Elbow => Route::Elbow,
        RouteOpt::Curve => Route::Curve,
    }
}

fn heads(heads: HeadsOpt) -> Heads {
    match heads {
        HeadsOpt::End => Heads::End,
        HeadsOpt::Both => Heads::Both,
    }
}

fn target(text: Option<&str>, absent: Target) -> Result<Target, String> {
    match text {
        None => Ok(absent),
        Some("selected") => Ok(Target::Selected),
        Some("none") => Ok(Target::Nothing),
        Some(id) => id
            .parse()
            .map(|id| Target::Ids(vec![id]))
            .map_err(|_| format!("'{id}' is not an annotation id, 'selected' or 'none'")),
    }
}

fn targets(texts: &[String]) -> Result<Option<Target>, String> {
    match texts {
        [] => Ok(None),
        [text] => target(Some(text), Target::Nothing).map(Some),
        many => many
            .iter()
            .map(|text| match target(Some(text), Target::Nothing)? {
                Target::Ids(ids) => Ok(ids),
                Target::Selected | Target::Nothing => {
                    Err(format!("'{text}' stands alone, not among ids"))
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|ids| Some(Target::Ids(ids.concat()))),
    }
}

fn frame_target(text: &str, create: bool) -> Result<FrameTarget, String> {
    let target = match text.trim() {
        "next" => FrameTarget::Next,
        "prev" => FrameTarget::Prev,
        "here" => FrameTarget::Here,
        "left" => FrameTarget::Toward(Direction::Left),
        "right" => FrameTarget::Toward(Direction::Right),
        "up" => FrameTarget::Toward(Direction::Up),
        "down" => FrameTarget::Toward(Direction::Down),
        "" => return Err("name a frame by its number or its title".into()),
        name if name.starts_with("item:") => FrameTarget::Item(
            name["item:".len()..]
                .parse()
                .map_err(|_| format!("'{name}' is not a frame like item:12"))?,
        ),
        name => match name.parse::<u8>() {
            Ok(number) if (1..=9).contains(&number) => FrameTarget::Number(number),
            _ if name.chars().count() > driftly_core::model::MAX_TITLE => {
                return Err("that frame title is too long".into());
            }
            _ => FrameTarget::Name(name.to_string()),
        },
    };
    if create && !matches!(target, FrameTarget::Name(_)) {
        return Err("--create makes a frame with a title, not a number or a direction".into());
    }
    Ok(target)
}

fn optional_target(text: Option<&str>) -> Result<Option<FrameTarget>, String> {
    text.map(|text| frame_target(text, false)).transpose()
}

fn layer(layer: LayerOpt) -> LayerArg {
    match layer {
        LayerOpt::Below => LayerArg::Below,
        LayerOpt::Attached => LayerArg::Attached,
        LayerOpt::Above => LayerArg::Above,
    }
}

fn command(sub: Sub) -> Result<Command, String> {
    Ok(match sub {
        Sub::Daemon
        | Sub::Menu { .. }
        | Sub::Binds
        | Sub::Window { .. }
        | Sub::Doctor
        | Sub::Monitors
        | Sub::Wallpaper { .. } => {
            unreachable!("commands that run outside the daemon start before commands are built")
        }
        Sub::Status => Command::Status,
        Sub::Welcome => Command::Welcome,
        Sub::Quit => Command::Quit,
        Sub::List => Command::List,
        Sub::Mark {
            kind,
            from,
            to,
            points,
            window,
            layer: layer_opt,
            fill,
            title,
            color,
            width,
        } => {
            let geometry = match (from, to, points) {
                (Some(from), Some(to), _) => Some(Geometry::Drag {
                    from: point(&from)?,
                    to: point(&to)?,
                }),
                (_, _, Some(points)) => Some(Geometry::Points(
                    points
                        .split_whitespace()
                        .map(point)
                        .collect::<Result<_, _>>()?,
                )),
                _ => None,
            };
            Command::Mark(MarkArgs {
                tool: match kind {
                    Kind::Rect => Tool::Rect,
                    Kind::Ellipse => Tool::Ellipse,
                    Kind::Underline => Tool::Underline,
                    Kind::Freehand => Tool::Freehand,
                    Kind::Frame => Tool::Frame,
                },
                geometry,
                window,
                layer: layer_opt.map(layer),
                fill,
                title,
                color,
                width,
            })
        }
        Sub::Arrow {
            from,
            to,
            route: route_opt,
            heads: heads_opt,
            dashed,
            label,
            color,
            width,
            layer: layer_opt,
        } => Command::Arrow(ArrowArgs {
            ends: match (from, to) {
                (Some(from), Some(to)) => Some((anchor(&from)?, anchor(&to)?)),
                _ => None,
            },
            route: route_opt.map(route),
            heads: heads_opt.map(heads),
            dashed,
            label,
            color,
            width,
            layer: layer_opt.map(layer),
        }),
        Sub::Note { sticky, place } => note(
            place,
            if sticky {
                NoteStyle::Sticky
            } else {
                NoteStyle::Plain
            },
        )?,
        Sub::Edit { target: text } => Command::Edit {
            target: target(text.as_deref(), Target::Selected)?,
        },
        Sub::Lock => flag(Flag::Lock, Switch::On),
        Sub::Unlock => flag(Flag::Lock, Switch::Off),
        Sub::Hide => flag(Flag::Hide, Switch::On),
        Sub::Show => flag(Flag::Hide, Switch::Off),
        Sub::Toggle { what } => flag(
            match what {
                FlagOpt::Lock => Flag::Lock,
                FlagOpt::Hide => Flag::Hide,
                FlagOpt::Laser => Flag::Laser,
            },
            Switch::Toggle,
        ),
        Sub::Laser { state } => flag(
            Flag::Laser,
            match state.as_deref() {
                None => Switch::Toggle,
                Some("on") => Switch::On,
                Some("off") => Switch::Off,
                Some(other) => return Err(format!("'{other}' is not on or off")),
            },
        ),
        Sub::Fit { what } => {
            Command::Fit {
                what: match what.as_str() {
                    "board" => FitTarget::Board,
                    "selected" => FitTarget::Selected,
                    id => FitTarget::Id(id.parse().map_err(|_| {
                        format!("'{id}' is not board, selected or an annotation id")
                    })?),
                },
            }
        }
        Sub::Frame { action } => Command::Frame {
            action: match action {
                FrameSub::Number { number, id, view } => FrameAction::Number { number, id, view },
                FrameSub::Unnumber { number } => FrameAction::Unnumber { number },
                FrameSub::Go { target, create } => FrameAction::Go {
                    target: frame_target(&target, create)?,
                    create,
                },
                FrameSub::Send {
                    target,
                    follow,
                    create,
                } => FrameAction::Send {
                    target: frame_target(&target, create)?,
                    follow,
                    create,
                },
                FrameSub::Next => FrameAction::Go {
                    target: FrameTarget::Next,
                    create: false,
                },
                FrameSub::Prev => FrameAction::Go {
                    target: FrameTarget::Prev,
                    create: false,
                },
                FrameSub::Tile { target } => FrameAction::Tile {
                    target: optional_target(target.as_deref())?,
                },
                FrameSub::Undo => FrameAction::Undo,
                FrameSub::Redo => FrameAction::Redo,
                FrameSub::List => FrameAction::List,
                FrameSub::Save { id } => FrameAction::Save { id },
                FrameSub::Paste { name, at } => FrameAction::Paste {
                    name,
                    at: at.as_deref().map(point).transpose()?,
                },
                FrameSub::Launch { target } => FrameAction::Launch {
                    target: optional_target(target.as_deref())?,
                },
                FrameSub::Rename { from, to } => FrameAction::Rename { from, to },
                FrameSub::Forget { name } => FrameAction::Forget { name },
            },
        },
        Sub::Select { targets: texts } => Command::Select {
            target: targets(&texts)?,
        },
        Sub::Rm { targets: texts } => Command::Remove {
            target: targets(&texts)?,
        },
        Sub::Set {
            target: text,
            color,
            width,
            fill,
            no_fill,
            layer: layer_opt,
            window,
            route: route_opt,
            heads: heads_opt,
            dashed,
            solid,
            size,
            style,
            wrap,
            max_height,
        } => Command::Set(SetArgs {
            target: target(text.as_deref(), Target::Selected)?,
            color,
            width,
            fill: match (fill, no_fill) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            },
            layer: layer_opt.map(layer),
            window,
            route: route_opt.map(route),
            heads: heads_opt.map(heads),
            dashed: match (dashed, solid) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            },
            size,
            style: style.map(|style| match style {
                StyleOpt::Plain => NoteStyle::Plain,
                StyleOpt::Sticky => NoteStyle::Sticky,
            }),
            wrap,
            max_height,
        }),
        Sub::Label { text, id } => Command::Label {
            target: target(id.as_deref(), Target::Selected)?,
            text,
        },
        Sub::Dup { target: text } => Command::Duplicate {
            target: target(text.as_deref(), Target::Selected)?,
        },
        Sub::Copy { target: text } => Command::Copy {
            target: target(text.as_deref(), Target::Selected)?,
        },
        Sub::Paste => Command::Paste,
        Sub::Actions { target: text } => Command::Actions {
            target: text
                .as_deref()
                .map(|text| target(Some(text), Target::Nothing))
                .transpose()?,
        },
        Sub::Link { path, id, choose } => link(path, id, choose)?,
        Sub::Unlink { target: text } => Command::Unlink {
            target: target(text.as_deref(), Target::Selected)?,
        },
        Sub::Refresh { ids } => Command::Refresh {
            ids: ids
                .iter()
                .map(|id| {
                    id.parse()
                        .map_err(|_| format!("'{id}' is not an annotation id"))
                })
                .collect::<Result<_, _>>()?,
        },
        Sub::Open {
            place,
            target: text,
        } => Command::Open {
            place: match place {
                OpenOpt::File => OpenPlace::File,
                OpenOpt::Folder => OpenPlace::Folder,
                OpenOpt::Terminal => OpenPlace::Terminal,
            },
            target: target(text.as_deref(), Target::Selected)?,
        },
        Sub::Undo => Command::Undo,
        Sub::Redo => Command::Redo,
        Sub::Clear => Command::Clear,
        Sub::Pen {
            color,
            width,
            route: route_opt,
            reset,
        } => Command::Pen {
            color,
            width,
            route: route_opt.map(route),
            reset,
        },
        Sub::Scale { value } => Command::Scale { value },
        Sub::Board { action } => Command::Board {
            action: match action {
                BoardSub::List => BoardAction::List,
                BoardSub::Switch { name } => BoardAction::Switch { name },
                BoardSub::New { name } => BoardAction::New { name },
                BoardSub::Save { name, force } => BoardAction::Save { name, force },
                BoardSub::Delete { name } => BoardAction::Delete { name },
            },
        },
        Sub::Run { block, term, yes } => Command::Run {
            block: block.as_deref().map(block_ref).transpose()?,
            term,
            yes,
        },
        Sub::Stop { block, all } => Command::Stop {
            block: block.as_deref().map(block_ref).transpose()?,
            all,
        },
        Sub::Runs => Command::Runs,
        Sub::Mode { state } => Command::Mode {
            switch: match state {
                SwitchOpt::On => Switch::On,
                SwitchOpt::Off => Switch::Off,
                SwitchOpt::Toggle => Switch::Toggle,
            },
        },
    })
}

pub fn bound(text: &str) -> Result<Bound, String> {
    let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let cli = Cli::try_parse_from(std::iter::once("driftly".to_string()).chain(words.clone()))
        .map_err(|e| {
            let message = e.to_string();
            let first = message.lines().next().unwrap_or_default();
            format!("'{text}': {}", first.trim_start_matches("error: "))
        })?;
    match cli.command {
        Sub::Daemon => Err(format!("'{text}': the daemon cannot be bound to a key")),
        Sub::Menu { .. }
        | Sub::Binds
        | Sub::Window { .. }
        | Sub::Doctor
        | Sub::Monitors
        | Sub::Wallpaper { .. } => Ok(Bound::Program(words)),
        sub => command(sub).map(Bound::Command),
    }
}

fn send(command: &Command) -> Result<Value, String> {
    let socket = paths::control_socket()?;
    let mut stream = UnixStream::connect(&socket).map_err(|_| {
        "the driftly daemon is not running; start it with: driftly daemon".to_string()
    })?;
    let mut line = serde_json::to_vec(command).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| format!("the daemon stopped answering: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("the daemon stopped answering: {e}"))?;
    match serde_json::from_str::<Reply>(&reply) {
        Ok(Reply::Ok(value)) => Ok(value),
        Ok(Reply::Err(error)) => Err(error),
        Err(_) => Err("the daemon stopped before answering".into()),
    }
}

fn menu(tab: MenuTab) -> Result<Value, String> {
    let script = paths::menu_script()
        .ok_or("rofi-driftly is not installed: put it on PATH or in ~/.local/bin")?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    if !driftly_core::program::installed("rofi", &path) {
        return Err("rofi is not installed".into());
    }
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let tab = match tab {
        MenuTab::Frames => "frames",
        MenuTab::Hotkeys => "hotkeys",
        MenuTab::Mode => "mode",
        MenuTab::Notes => "notes",
        MenuTab::Wallpaper => "wallpaper",
    };
    let error = std::process::Command::new(&script)
        .arg("--open")
        .arg(tab)
        .env("DRIFTLY", own)
        .exec();
    Err(format!("could not start {}: {error}", script.display()))
}

fn mode_listing(config: &config::Config) -> Value {
    config
        .keys
        .iter()
        .map(|(key, bound)| {
            serde_json::json!({
                "key": key,
                "command": bound.command,
                "description": bound.description,
            })
        })
        .collect()
}

fn binds() -> Result<Value, String> {
    match driftly_config::load(&driftly_config::default_path()) {
        Ok(loaded) => {
            let config = config::Config::parse(loaded.whiteboard())
                .unwrap_or_else(|_| config::Config::builtin());
            Ok(serde_json::json!({
                "mod_key": loaded.mod_key(),
                "disable_defaults": loaded.setting("bindings.disable_defaults"),
                "binds": loaded.binds,
                "mode": mode_listing(&config),
            }))
        }
        Err(driftly_config::Error::Missing) => Ok(serde_json::json!({
            "mod_key": "super",
            "binds": [],
            "mode": mode_listing(&config::Config::builtin()),
        })),
        Err(driftly_config::Error::Invalid { message, .. }) => Err(message),
    }
}

fn monitors() -> Result<Value, String> {
    let Response::Outputs { outputs } =
        compositor::Compositor::connect()?.request(&Request::Outputs)?
    else {
        return Err("bad reply from driftwm".into());
    };
    for monitor in &outputs {
        println!("{}", monitor.line());
    }
    Ok(Value::Null)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Sub::Daemon => daemon::run().map(|()| Value::Null),
        Sub::Menu { tab } => menu(tab),
        Sub::Binds => binds(),
        Sub::Doctor => doctor::run(),
        Sub::Monitors => monitors(),
        Sub::Wallpaper {
            path: Some(path), ..
        } => wallpaper::set(&path),
        Sub::Wallpaper { choose: true, .. } => wallpaper::choose(),
        Sub::Wallpaper { list: true, .. } => wallpaper::list(),
        Sub::Wallpaper { .. } => menu(MenuTab::Wallpaper),
        Sub::Window {
            action: WindowSub::Kill,
        } => window::kill().map(|()| Value::Null),
        Sub::Window {
            action: WindowSub::Size { size },
        } => window::size(&size),
        Sub::Window {
            action: WindowSub::Lock { lock },
        } => window::lock(lock),
        sub => command(sub).and_then(|command| send(&command)),
    };
    match result {
        Ok(Value::Null) => ExitCode::SUCCESS,
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("driftly: {error}");
            if cli.notify {
                daemon::report(&error);
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    fn rm_and_select_take_several_ids_or_one_word() {
        assert_eq!(targets(&[]), Ok(None));
        assert_eq!(
            targets(&words(&["3", "7", "3"])),
            Ok(Some(Target::Ids(vec![3, 7, 3])))
        );
        assert_eq!(targets(&words(&["selected"])), Ok(Some(Target::Selected)));
        assert_eq!(targets(&words(&["none"])), Ok(Some(Target::Nothing)));
        assert!(targets(&words(&["3", "selected"])).is_err());
        assert!(targets(&words(&["3", "x"])).is_err());
    }

    #[test]
    fn actions_takes_an_optional_id() {
        let built = |args: &[&str]| command(Cli::try_parse_from(args).unwrap().command);
        assert_eq!(
            built(&["driftly", "actions"]),
            Ok(Command::Actions { target: None })
        );
        assert_eq!(
            built(&["driftly", "actions", "12"]),
            Ok(Command::Actions {
                target: Some(Target::Ids(vec![12]))
            })
        );
        assert!(built(&["driftly", "actions", "x"]).is_err());
    }

    #[test]
    fn link_unlink_refresh_and_open_parse_their_files_and_ids() {
        let built = |args: &[&str]| command(Cli::try_parse_from(args).unwrap().command);
        assert_eq!(
            built(&["driftly", "link", "/notes/plan.md", "4"]),
            Ok(Command::Link {
                file: Some("/notes/plan.md".into()),
                target: Target::Ids(vec![4]),
            })
        );
        assert_eq!(
            built(&["driftly", "link", "--choose"]),
            Ok(Command::Link {
                file: None,
                target: Target::Selected,
            })
        );
        assert!(built(&["driftly", "link"]).is_err());
        assert!(built(&["driftly", "link", "--choose", "a.md", "4"]).is_err());
        let Ok(Command::Link {
            file: Some(relative),
            ..
        }) = built(&["driftly", "link", "plan.md"])
        else {
            panic!("a relative path links");
        };
        assert!(relative.starts_with('/') && relative.ends_with("/plan.md"));
        assert_eq!(
            built(&["driftly", "unlink"]),
            Ok(Command::Unlink {
                target: Target::Selected
            })
        );
        assert_eq!(
            built(&["driftly", "unlink", "4"]),
            Ok(Command::Unlink {
                target: Target::Ids(vec![4])
            })
        );
        assert_eq!(
            built(&["driftly", "refresh"]),
            Ok(Command::Refresh { ids: Vec::new() })
        );
        assert_eq!(
            built(&["driftly", "refresh", "3", "9"]),
            Ok(Command::Refresh { ids: vec![3, 9] })
        );
        assert!(built(&["driftly", "refresh", "x"]).is_err());
        assert_eq!(
            built(&["driftly", "open", "folder"]),
            Ok(Command::Open {
                place: OpenPlace::Folder,
                target: Target::Selected,
            })
        );
        let Ok(Command::Note(note)) = built(&["driftly", "note", "--file", "/notes/plan.md"])
        else {
            panic!("note --file parses");
        };
        assert_eq!(note.file.as_deref(), Some("/notes/plan.md"));
        assert!(Cli::try_parse_from(["driftly", "note", "--file", "a.md", "--text", "x"]).is_err());
    }

    #[test]
    fn run_and_stop_take_an_id_and_a_block_counted_from_one() {
        let built = |args: &[&str]| command(Cli::try_parse_from(args).unwrap().command);
        assert_eq!(
            built(&["driftly", "run"]),
            Ok(Command::Run {
                block: None,
                term: false,
                yes: false,
            })
        );
        assert_eq!(
            built(&["driftly", "run", "12:2", "--term", "--yes"]),
            Ok(Command::Run {
                block: Some(BlockRef {
                    id: 12,
                    block: Some(1)
                }),
                term: true,
                yes: true,
            })
        );
        assert_eq!(
            built(&["driftly", "stop", "12"]),
            Ok(Command::Stop {
                block: Some(BlockRef {
                    id: 12,
                    block: None
                }),
                all: false,
            })
        );
        assert_eq!(
            built(&["driftly", "stop", "--all"]),
            Ok(Command::Stop {
                block: None,
                all: true,
            })
        );
        for bad in ["12:0", "12:x", "x", "12:"] {
            assert!(built(&["driftly", "run", bad]).is_err(), "{bad}");
        }
        assert!(Cli::try_parse_from(["driftly", "stop", "3", "--all"]).is_err());
        assert_eq!(built(&["driftly", "runs"]), Ok(Command::Runs));
    }

    #[test]
    fn note_and_set_pass_wrap_and_max_height_on() {
        let built = |args: &[&str]| command(Cli::try_parse_from(args).unwrap().command);
        let Ok(Command::Set(set)) =
            built(&["driftly", "set", "--wrap", "320", "--max-height", "auto"])
        else {
            panic!("set parses");
        };
        assert_eq!(
            (set.wrap.as_deref(), set.max_height.as_deref()),
            (Some("320"), Some("auto"))
        );
        let Ok(Command::Note(note)) = built(&["driftly", "note", "--wrap", "auto"]) else {
            panic!("note parses");
        };
        assert_eq!(
            (note.wrap.as_deref(), note.max_height),
            (Some("auto"), None)
        );
    }

    #[test]
    fn a_frame_is_named_by_number_title_or_direction() {
        assert_eq!(frame_target("3", false), Ok(FrameTarget::Number(3)));
        assert_eq!(
            frame_target(" Scratchpad ", true),
            Ok(FrameTarget::Name("Scratchpad".into()))
        );
        assert_eq!(
            frame_target("12", false),
            Ok(FrameTarget::Name("12".into())),
            "only 1 to 9 are numbers"
        );
        assert_eq!(frame_target("next", false), Ok(FrameTarget::Next));
        assert!(frame_target("4", true).is_err(), "--create needs a name");
        assert!(frame_target("", false).is_err());
        assert_eq!(frame_target("item:12", false), Ok(FrameTarget::Item(12)));
        assert!(frame_target("item:x", false).is_err());
        assert!(
            frame_target("item:12", true).is_err(),
            "--create needs a name"
        );
    }

    #[test]
    fn notify_is_accepted_before_or_after_the_subcommand() {
        let before = Cli::try_parse_from(["driftly", "--notify", "label", "Intro"]).unwrap();
        let after = Cli::try_parse_from(["driftly", "frame", "save", "--notify"]).unwrap();
        let plain = Cli::try_parse_from(["driftly", "undo"]).unwrap();
        assert!(before.notify && after.notify && !plain.notify);
        assert!(matches!(
            Cli::try_parse_from(["driftly", "menu"]).unwrap().command,
            Sub::Menu {
                tab: MenuTab::Frames
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["driftly", "menu", "hotkeys"])
                .unwrap()
                .command,
            Sub::Menu {
                tab: MenuTab::Hotkeys
            }
        ));
    }

    #[test]
    fn the_setup_commands_parse_and_bind_as_programs_except_welcome() {
        let built = |args: &[&str]| command(Cli::try_parse_from(args).unwrap().command);
        assert_eq!(built(&["driftly", "welcome"]), Ok(Command::Welcome));
        for text in [
            "doctor",
            "monitors",
            "wallpaper",
            "wallpaper --choose",
            "wallpaper ~/a.png",
        ] {
            assert!(matches!(bound(text), Ok(Bound::Program(_))), "{text}");
        }
        assert!(Cli::try_parse_from(["driftly", "wallpaper", "a.png", "--choose"]).is_err());
        assert!(matches!(
            Cli::try_parse_from(["driftly", "menu", "wallpaper"])
                .unwrap()
                .command,
            Sub::Menu {
                tab: MenuTab::Wallpaper
            }
        ));
    }

    #[test]
    fn the_welcome_notes_have_valid_run_blocks_that_call_real_commands_and_links_that_resolve() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extras/welcome");
        let mut notes: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        notes.sort();
        assert_eq!(notes.len(), 7);
        let names: Vec<String> = notes
            .iter()
            .map(|note| note.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        for note in &notes {
            let text = std::fs::read_to_string(note).unwrap();
            for block in driftly_core::fence::run_blocks(&text) {
                assert!(block.spec.is_ok(), "{}: {}", note.display(), block.info);
                for line in block.body.lines().map(str::trim) {
                    if let Some(rest) = line.strip_prefix("driftly ") {
                        let words = std::iter::once("driftly").chain(rest.split_whitespace());
                        assert!(
                            Cli::try_parse_from(words).is_ok(),
                            "{}: {line}",
                            note.display()
                        );
                    }
                }
            }
            for link in text
                .split("[[")
                .skip(1)
                .filter_map(|rest| rest.split_once("]]"))
            {
                assert!(
                    names.contains(&link.0.to_string()),
                    "{}: [[{}]]",
                    note.display(),
                    link.0
                );
            }
        }
    }
}
