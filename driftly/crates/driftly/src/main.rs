mod board;
mod command;
mod compositor;
mod config;
mod daemon;
mod history;
mod paths;
mod session;
mod snapshot;
mod space;
mod window;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{ExitCode, Stdio};

use clap::{Args, Parser, Subcommand, ValueEnum};
use driftly_core::model::{Anchor, Heads, NoteStyle, Point, Route};
use driftly_core::tiling::Direction;
use driftly_core::tools::Tool;
use serde_json::Value;

use command::{
    ArrowArgs, BoardAction, Command, FitTarget, Flag, Geometry, LayerArg, MarkArgs, NoteArgs,
    Reply, SessionAction, SetArgs, SpaceAction, SpaceTarget, Switch, Target, flip_point,
};

#[derive(Parser)]
#[command(
    name = "driftly",
    version,
    about = "Annotations around windows on the driftwm canvas"
)]
struct Cli {
    /// Also show a failure as a desktop notification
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
enum DirectionOpt {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, ValueEnum)]
enum HeadsOpt {
    End,
    Both,
}

#[derive(Clone, Copy, ValueEnum)]
enum FlagOpt {
    Lock,
    Hide,
    Laser,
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
    #[arg(long)]
    text: Option<String>,
    /// s, m, l, xl or a number
    #[arg(long)]
    size: Option<String>,
    #[arg(long)]
    color: Option<String>,
    #[arg(long, value_enum)]
    layer: Option<LayerOpt>,
}

#[derive(Subcommand)]
enum WindowSub {
    /// Kill the focused window's process with SIGKILL, for a window that ignores close
    Kill,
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
enum SpaceSub {
    /// Number a frame: the id given, the selected frame, or with nothing selected the frame the view is in
    Assign {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        slot: u8,
        id: Option<u64>,
        /// Number the current view instead: a new frame around it, or the "Space N" frame moved to it
        #[arg(long, conflicts_with = "id")]
        view: bool,
    },
    /// Take the number off its frame
    Unassign {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        slot: u8,
    },
    /// Move the view to a space (a number, a frame's title, item:ID, here, next, prev, left, right, up or down); a number or title again returns to the view before
    Go {
        target: String,
        /// Make a frame with that title if there is none
        #[arg(long)]
        create: bool,
    },
    /// Move the focused window into a space
    Send {
        target: String,
        /// Then go there
        #[arg(long)]
        follow: bool,
        /// Make a frame with that title if there is none
        #[arg(long)]
        create: bool,
    },
    /// Go to the next space
    Next,
    /// Go to the previous space
    Prev,
    /// Give the focused window the half of its frame (or of the screen) on that side and stack the other windows in the rest
    Move { direction: DirectionOpt },
    /// Arrange the windows in a space in a grid (the current space unless one is named)
    Tile { target: Option<String> },
    /// List the spaces as JSON
    List,
}

#[derive(Subcommand)]
enum SessionSub {
    /// Save a frame with the marks and the windows inside it (the id given or the selected frame)
    Save {
        id: Option<u64>,
        /// The session's name; without it the frame's title
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// List the saved sessions as JSON
    List,
    /// Delete a saved session
    Delete { name: String },
    /// Rename a saved session
    Rename { from: String, to: String },
    /// Put a session on the canvas, its windows as placeholders; without --at click where it goes
    Paste {
        name: String,
        /// Canvas X,Y of the frame's top-left corner (Y grows upward)
        #[arg(long, allow_hyphen_values = true)]
        at: Option<String>,
    },
    /// Launch every placeholder in a space (the current space unless one is named)
    Launch { target: Option<String> },
}

#[derive(Subcommand)]
enum Sub {
    /// Run the daemon that owns the board
    Daemon,
    /// Open the whiteboard menu in rofi: tools, boards, spaces and sessions
    Menu,
    /// List the key, mouse, gesture and touch bindings of driftly.lua as JSON
    Binds,
    /// Act on the focused window
    Window {
        #[command(subcommand)]
        action: WindowSub,
    },
    /// Show the daemon's state as JSON
    Status,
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
        /// Fit a frame around windows: ids separated by commas, or nothing to click them
        #[arg(long, num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["from", "to", "points"])]
        around: Option<String>,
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
    /// Put a code block at the pointer and start typing; Escape finishes
    Code {
        /// The language to highlight; a first line like ```rust or a shebang also sets it
        #[arg(long)]
        lang: Option<String>,
        #[command(flatten)]
        place: NotePlace,
    },
    /// Type into a note, a frame's title or an arrow's label (the selection unless an id is given)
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
    /// Frames as numbered desktops
    Space {
        #[command(subcommand)]
        action: SpaceSub,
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
        /// A code block's language; without a name it is asked for in rofi
        #[arg(long, num_args = 0..=1)]
        lang: Option<Option<String>>,
    },
    /// Set a frame's title or an arrow's label (the selection unless --id is given)
    Label {
        text: String,
        #[arg(long)]
        id: Option<String>,
    },
    /// Duplicate an annotation (the selection unless an id is given)
    Dup {
        target: Option<String>,
    },
    Undo,
    Redo,
    /// Remove every annotation from the open board
    Clear,
    /// Set what new marks look like; also restyles the selection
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
    /// Saved frames with their marks and windows, pasted back as placeholders
    Session {
        #[command(subcommand)]
        action: SessionSub,
    },
}

fn point(text: &str) -> Result<Point, String> {
    let error = || format!("'{text}' is not a point like 120,-40");
    let (x, y) = text.split_once(',').ok_or_else(error)?;
    let parse = |part: &str| part.trim().parse::<f64>().map_err(|_| error());
    Ok(flip_point([parse(x)?, parse(y)?]))
}

fn note(place: NotePlace, style: NoteStyle, lang: Option<String>) -> Result<Command, String> {
    Ok(Command::Note(NoteArgs {
        at: place.at.as_deref().map(point).transpose()?,
        window: place.window,
        text: place.text,
        style,
        lang,
        size: place.size,
        color: place.color,
        layer: place.layer.map(layer),
    }))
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

fn direction(direction: DirectionOpt) -> Direction {
    match direction {
        DirectionOpt::Left => Direction::Left,
        DirectionOpt::Right => Direction::Right,
        DirectionOpt::Up => Direction::Up,
        DirectionOpt::Down => Direction::Down,
    }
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

fn space_target(text: &str, create: bool) -> Result<SpaceTarget, String> {
    let target = match text.trim() {
        "next" => SpaceTarget::Next,
        "prev" => SpaceTarget::Prev,
        "here" => SpaceTarget::Here,
        "left" => SpaceTarget::Toward(Direction::Left),
        "right" => SpaceTarget::Toward(Direction::Right),
        "up" => SpaceTarget::Toward(Direction::Up),
        "down" => SpaceTarget::Toward(Direction::Down),
        "" => return Err("name a space by its number or its title".into()),
        name if name.starts_with("item:") => SpaceTarget::Item(
            name["item:".len()..]
                .parse()
                .map_err(|_| format!("'{name}' is not a frame like item:12"))?,
        ),
        name => match name.parse::<u8>() {
            Ok(slot) if (1..=9).contains(&slot) => SpaceTarget::Slot(slot),
            _ if name.chars().count() > driftly_core::model::MAX_TITLE => {
                return Err("that space name is too long".into());
            }
            _ => SpaceTarget::Name(name.to_string()),
        },
    };
    if create && !matches!(target, SpaceTarget::Name(_)) {
        return Err("--create makes a space with a name, not a number or a direction".into());
    }
    Ok(target)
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
        Sub::Daemon | Sub::Menu | Sub::Binds | Sub::Window { .. } => {
            unreachable!(
                "the daemon, the menu, the binds listing and window actions run before commands are built"
            )
        }
        Sub::Status => Command::Status,
        Sub::Quit => Command::Quit,
        Sub::List => Command::List,
        Sub::Mark {
            kind,
            from,
            to,
            points,
            around,
            window,
            layer: layer_opt,
            fill,
            title,
            color,
            width,
        } => {
            let geometry = match (from, to, points, around) {
                (Some(from), Some(to), _, _) => Some(Geometry::Drag {
                    from: point(&from)?,
                    to: point(&to)?,
                }),
                (_, _, Some(points), _) => Some(Geometry::Points(
                    points
                        .split_whitespace()
                        .map(point)
                        .collect::<Result<_, _>>()?,
                )),
                (_, _, _, Some(ids)) => Some(Geometry::Around(
                    ids.split(',')
                        .filter(|id| !id.trim().is_empty())
                        .map(|id| {
                            id.trim()
                                .parse()
                                .map_err(|_| format!("'{id}' is not a window id"))
                        })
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
            None,
        )?,
        Sub::Code { lang, place } => note(place, NoteStyle::Code, lang)?,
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
        Sub::Space { action } => Command::Space {
            action: match action {
                SpaceSub::Assign { slot, id, view } => SpaceAction::Assign { slot, id, view },
                SpaceSub::Move { direction: side } => SpaceAction::Move {
                    direction: direction(side),
                },
                SpaceSub::Unassign { slot } => SpaceAction::Unassign { slot },
                SpaceSub::Go { target, create } => SpaceAction::Go {
                    target: space_target(&target, create)?,
                    create,
                },
                SpaceSub::Send {
                    target,
                    follow,
                    create,
                } => SpaceAction::Send {
                    target: space_target(&target, create)?,
                    follow,
                    create,
                },
                SpaceSub::Next => SpaceAction::Go {
                    target: SpaceTarget::Next,
                    create: false,
                },
                SpaceSub::Prev => SpaceAction::Go {
                    target: SpaceTarget::Prev,
                    create: false,
                },
                SpaceSub::Tile { target } => SpaceAction::Tile {
                    target: target
                        .as_deref()
                        .map(|text| space_target(text, false))
                        .transpose()?,
                },
                SpaceSub::List => SpaceAction::List,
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
            lang,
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
            lang: lang.flatten(),
        }),
        Sub::Label { text, id } => Command::Label {
            target: target(id.as_deref(), Target::Selected)?,
            text,
        },
        Sub::Dup { target: text } => Command::Duplicate {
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
        Sub::Session { action } => Command::Session {
            action: match action {
                SessionSub::Save { id, name, force } => SessionAction::Save { id, name, force },
                SessionSub::List => SessionAction::List,
                SessionSub::Delete { name } => SessionAction::Delete { name },
                SessionSub::Rename { from, to } => SessionAction::Rename { from, to },
                SessionSub::Paste { name, at } => SessionAction::Paste {
                    name,
                    at: at.as_deref().map(point).transpose()?,
                },
                SessionSub::Launch { target } => SessionAction::Launch {
                    target: target
                        .as_deref()
                        .map(|text| space_target(text, false))
                        .transpose()?,
                },
            },
        },
    })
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

fn menu() -> Result<Value, String> {
    let script = paths::menu_script()
        .ok_or("rofi-driftly is not installed: put it on PATH or in ~/.local/bin")?;
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let error = std::process::Command::new(&script)
        .env("DRIFTLY", own)
        .exec();
    Err(format!("could not start {}: {error}", script.display()))
}

fn ask(prompt: &str) -> Result<Option<String>, String> {
    let output = std::process::Command::new("rofi")
        .args(["-dmenu", "-p", prompt, "-l", "0"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not start rofi: {e}"))?;
    let answer = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((output.status.success() && !answer.is_empty()).then_some(answer))
}

fn asked(sub: Sub) -> Result<Option<Sub>, String> {
    match sub {
        Sub::Set {
            lang: Some(None),
            target,
            color,
            width,
            fill,
            no_fill,
            layer,
            window,
            route,
            heads,
            dashed,
            solid,
            size,
        } => Ok(ask("language")?.map(|lang| Sub::Set {
            lang: Some(Some(lang)),
            target,
            color,
            width,
            fill,
            no_fill,
            layer,
            window,
            route,
            heads,
            dashed,
            solid,
            size,
        })),
        sub => Ok(Some(sub)),
    }
}

fn notification(error: &str) -> std::process::Command {
    let mut command = std::process::Command::new("notify-send");
    command
        .args(["-a", "driftly", "--", "driftly", error])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn binds() -> Result<Value, String> {
    match driftly_config::load(&driftly_config::default_path()) {
        Ok(loaded) => Ok(serde_json::json!({
            "mod_key": loaded.mod_key(),
            "disable_defaults": loaded.setting("bindings.disable_defaults"),
            "binds": loaded.binds,
        })),
        Err(driftly_config::Error::Missing) => {
            Ok(serde_json::json!({ "mod_key": "super", "binds": [] }))
        }
        Err(driftly_config::Error::Invalid { message, .. }) => Err(message),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Sub::Daemon => daemon::run().map(|()| Value::Null),
        Sub::Menu => menu(),
        Sub::Binds => binds(),
        Sub::Window {
            action: WindowSub::Kill,
        } => window::kill().map(|()| Value::Null),
        sub => asked(sub).and_then(|sub| match sub {
            Some(sub) => command(sub).and_then(|command| send(&command)),
            None => Ok(Value::Null),
        }),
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
                let _ = notification(&error).spawn();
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
    fn a_space_is_named_by_number_title_or_direction() {
        assert_eq!(space_target("3", false), Ok(SpaceTarget::Slot(3)));
        assert_eq!(
            space_target(" Scratchpad ", true),
            Ok(SpaceTarget::Name("Scratchpad".into()))
        );
        assert_eq!(
            space_target("12", false),
            Ok(SpaceTarget::Name("12".into())),
            "only 1 to 9 are numbers"
        );
        assert_eq!(space_target("next", false), Ok(SpaceTarget::Next));
        assert!(space_target("4", true).is_err(), "--create needs a name");
        assert!(space_target("", false).is_err());
        assert_eq!(space_target("item:12", false), Ok(SpaceTarget::Item(12)));
        assert!(space_target("item:x", false).is_err());
        assert!(
            space_target("item:12", true).is_err(),
            "--create needs a name"
        );
    }

    #[test]
    fn notify_is_accepted_before_or_after_the_subcommand() {
        let before = Cli::try_parse_from(["driftly", "--notify", "label", "Intro"]).unwrap();
        let after = Cli::try_parse_from(["driftly", "session", "save", "--notify"]).unwrap();
        let plain = Cli::try_parse_from(["driftly", "undo"]).unwrap();
        assert!(before.notify && after.notify && !plain.notify);
        assert!(matches!(
            Cli::try_parse_from(["driftly", "menu"]).unwrap().command,
            Sub::Menu
        ));
    }

    #[test]
    fn code_takes_a_language_and_set_lang_may_leave_it_to_be_asked() {
        let Sub::Code { lang, place } =
            Cli::try_parse_from(["driftly", "code", "--lang", "rust", "--at", "-5,10"])
                .unwrap()
                .command
        else {
            panic!("not a code command");
        };
        assert_eq!(
            (lang.as_deref(), place.at.as_deref()),
            (Some("rust"), Some("-5,10"))
        );
        let lang_of = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Sub::Set { lang, .. } => lang,
            _ => panic!("not a set command"),
        };
        assert_eq!(lang_of(&["driftly", "set", "--lang"]), Some(None));
        assert_eq!(
            lang_of(&["driftly", "set", "4", "--lang", "go"]),
            Some(Some("go".into()))
        );
        assert_eq!(lang_of(&["driftly", "set", "--fill"]), None);
    }

    #[test]
    fn a_failure_is_notified_under_the_driftly_name() {
        let command = notification("2 are selected");
        assert_eq!(command.get_program(), "notify-send");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-a", "driftly", "--", "driftly", "2 are selected"]
        );
    }
}
