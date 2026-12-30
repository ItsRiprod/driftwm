use serde::{Deserialize, Serialize};

use crate::model::{Anchor, Color, Heads, Id, Item, Point, Rect, Route, Shape, Style};
use crate::monitor::Monitor;
use crate::patch::Patch;
use crate::tools::Tool;

pub const MAX_HINT: usize = 200;
pub const MAX_NOTICE_SECONDS: u32 = 60;
pub const MAX_MENU_ROWS: usize = 16;
pub const MAX_MENU_CHOICES: usize = 12;
pub const MAX_MENU_LABEL: usize = 64;
pub const MAX_REQUEST: usize = 1 << 20;

pub fn split_mode_key(spec: &str) -> (&str, &str) {
    match spec.strip_suffix('+') {
        Some("") => ("", "+"),
        Some(held) if held.ends_with('+') => (&held[..held.len() - 1], "+"),
        _ => spec.rsplit_once('+').unwrap_or(("", spec)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeTheme {
    #[default]
    OceanDark,
    EightiesDark,
    MochaDark,
    OceanLight,
    InspiredGithub,
    SolarizedDark,
    SolarizedLight,
    Carbonfox,
    ColdarkDark,
    TokyoNight,
    RosePine,
    GruvboxDarkHard,
    CatppuccinMocha,
    Kanagawa,
    Monokai,
    Dracula,
    OneHalfDark,
    Nord,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Set {
        items: Vec<Item>,
    },
    Patch {
        base: u64,
        #[serde(flatten)]
        patch: Patch,
    },
    Select {
        ids: Vec<Id>,
    },
    Ui {
        scale: f64,
        code_theme: CodeTheme,
        #[serde(default)]
        runners: Vec<String>,
        #[serde(default)]
        keys: Vec<String>,
    },
    Pick {
        pick: Pick,
    },
    CancelPick,
    Edit {
        id: Option<Id>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
    },
    Flags {
        locked: bool,
        #[serde(default)]
        hidden: bool,
    },
    Laser {
        on: bool,
    },
    Query,
    Window {
        id: u64,
    },
    Pointer,
    PasteText,
    View,
    Standin {
        app_id: String,
        rect: Rect,
        #[serde(default)]
        csd: bool,
    },
    Dismiss {
        ids: Vec<u64>,
    },
    Tiling {
        auto: bool,
        gap: f64,
        padding: f64,
    },
    Send {
        window: u64,
        frame: Id,
        #[serde(default)]
        follow: bool,
    },
    Grid {
        frame: Id,
    },
    LayoutUndo,
    LayoutRedo,
    Carry {
        carried: Carried,
    },
    Notice {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<u32>,
    },
    Menu {
        menu: Option<Menu>,
    },
    Mode {
        on: bool,
        #[serde(default)]
        pen: String,
    },
    Typing,
    Outputs,
    WindowSize {
        width: i32,
        height: i32,
    },
    WindowLock {
        #[serde(default)]
        set: bool,
        #[serde(default)]
        lock: Option<SizeLock>,
    },
    Subscribe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeLock {
    Size,
    Ratio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    pub token: u64,
    pub around: Rect,
    pub rows: Vec<MenuRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuRow {
    Action {
        id: u32,
        label: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        key: String,
    },
    Choices {
        label: String,
        choices: Vec<MenuChoice>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuChoice {
    pub id: u32,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<Color>,
    #[serde(default)]
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub token: u64,
    pub mode: PickMode,
    pub hint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickMode {
    Draw {
        tool: Tool,
        style: Style,
        #[serde(default)]
        fill: bool,
    },
    Connect {
        style: Style,
        route: Route,
        heads: Heads,
        #[serde(default)]
        dashed: bool,
    },
    Target {
        items: bool,
        windows: bool,
    },
    Place {
        size: [f64; 2],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Done,
    Revision {
        revision: u64,
    },
    Items {
        items: Vec<Resolved>,
    },
    Window {
        window: Option<WindowRef>,
    },
    Pointer {
        at: Point,
        window: Option<WindowRef>,
    },
    View {
        output: String,
        size: [f64; 2],
        zoom: f64,
        usable: Rect,
        area: Rect,
    },
    Standin {
        id: u64,
    },
    Dismissed {
        ids: Vec<u64>,
    },
    Placed {
        rect: Rect,
    },
    Gridded {
        windows: Vec<u64>,
        columns: usize,
    },
    Typing {
        typing: Option<Typed>,
    },
    Restored {
        windows: Vec<u64>,
        view: Option<ViewAt>,
    },
    Notice {
        text: String,
    },
    Outputs {
        outputs: Vec<Monitor>,
    },
    WindowSize {
        window: u64,
        size: [i32; 2],
    },
    WindowLock {
        window: u64,
        lock: Option<SizeLock>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewAt {
    pub center: Point,
    pub zoom: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Typed {
    pub id: Id,
    pub text: String,
    pub cursor: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub id: Id,
    pub origin: Option<Point>,
    pub bounds: Option<Rect>,
    pub ends: Option<[Point; 2]>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowRef {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub rect: Rect,
    #[serde(default)]
    pub csd: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picked {
    Drawn {
        shape: Shape,
        window: Option<WindowRef>,
    },
    Connected {
        from: Anchor,
        to: Anchor,
    },
    Item {
        id: Id,
    },
    Window {
        window: WindowRef,
    },
    Placed {
        at: Point,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectMode {
    Replace,
    Add,
    Toggle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: Id,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Carried {
    pub windows: Vec<CarriedWindow>,
    pub by: Point,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarriedWindow {
    pub id: u64,
    pub at: Point,
}

impl Carried {
    pub fn ids(&self) -> Vec<u64> {
        self.windows.iter().map(|window| window.id).collect()
    }

    pub fn reversed(&self) -> Carried {
        Carried {
            windows: self
                .windows
                .iter()
                .map(|window| CarriedWindow {
                    id: window.id,
                    at: [window.at[0] + self.by[0], window.at[1] + self.by[1]],
                })
                .collect(),
            by: self.by.map(|value| -value),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Picked {
        token: u64,
        picked: Picked,
    },
    PickCancelled {
        token: u64,
    },
    Clicked {
        id: Id,
    },
    Selected {
        ids: Vec<Id>,
        mode: SelectMode,
    },
    Deleted {
        ids: Vec<Id>,
    },
    Changed {
        changes: Vec<Change>,
        revision: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        carried: Option<Carried>,
    },
    Edited {
        id: Id,
        text: String,
        revision: u64,
    },
    Workspace {
        name: String,
    },
    ConfigReloaded,
    Context {
        id: Id,
        at: Point,
    },
    Chosen {
        token: u64,
        id: u32,
    },
    EditWanted {
        id: Id,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
    },
    ToggleWanted {
        id: Id,
        line: usize,
        index: usize,
    },
    RunWanted {
        id: Id,
        block: usize,
    },
    LinkWanted {
        id: Id,
        line: usize,
        index: usize,
    },
    ModeKey {
        key: String,
    },
    ModeEnded,
    ClipboardChanged,
    ClipboardText {
        text: String,
        at: Point,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<WindowRef>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Color, Layer, NoteStyle};

    #[test]
    fn requests_have_a_stable_wire_form() {
        let request = Request::Set {
            items: vec![Item {
                id: 3,
                layer: Layer::Attached(12),
                shape: Shape::Underline {
                    from: [0.0, 1.0],
                    to: [5.0, 1.0],
                },
                style: Style {
                    color: Color([255, 214, 10, 255]),
                    width: 4.0,
                    font_size: 16.0,
                },
                broken: false,
                runs: Vec::new(),
                tail: false,
            }],
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(
            text,
            "{\"set\":{\"items\":[{\"id\":3,\"layer\":{\"attached\":12},\"shape\":{\"underline\":{\"from\":[0.0,1.0],\"to\":[5.0,1.0]}},\"style\":{\"color\":\"#ffd60a\",\"width\":4.0,\"font_size\":16.0}}]}}"
        );
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        assert_eq!(serde_json::to_string(&Request::Query).unwrap(), "\"query\"");
        let patch = Request::Patch {
            base: 4,
            patch: Patch {
                remove: vec![2],
                ..Patch::default()
            },
        };
        let text = serde_json::to_string(&patch).unwrap();
        assert_eq!(text, "{\"patch\":{\"base\":4,\"put\":[],\"remove\":[2]}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), patch);
        assert_eq!(
            serde_json::to_string(&Response::Revision { revision: 5 }).unwrap(),
            "{\"revision\":{\"revision\":5}}"
        );
        assert_eq!(serde_json::to_string(&Request::View).unwrap(), "\"view\"");
    }

    #[test]
    fn placeholder_requests_and_the_place_pick_have_a_stable_wire_form() {
        let request = Request::Standin {
            app_id: "org.gnome.TextEditor".into(),
            rect: Rect::new(10.0, -20.0, 800.0, 600.0),
            csd: true,
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(
            text,
            "{\"standin\":{\"app_id\":\"org.gnome.TextEditor\",\"rect\":{\"x\":10.0,\"y\":-20.0,\"w\":800.0,\"h\":600.0},\"csd\":true}}"
        );
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), request);
        let place = PickMode::Place {
            size: [640.0, 480.0],
        };
        let text = serde_json::to_string(&place).unwrap();
        assert_eq!(text, "{\"place\":{\"size\":[640.0,480.0]}}");
        let placed = Event::Picked {
            token: 2,
            picked: Picked::Placed { at: [5.0, 6.0] },
        };
        let text = serde_json::to_string(&placed).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), placed);
        let old = "{\"id\":4,\"app_id\":\"code\",\"title\":\"x\",\"rect\":{\"x\":0.0,\"y\":0.0,\"w\":1.0,\"h\":1.0}}";
        assert!(!serde_json::from_str::<WindowRef>(old).unwrap().csd);
    }

    #[test]
    fn window_size_and_lock_requests_have_a_stable_wire_form() {
        let size = Request::WindowSize {
            width: 1280,
            height: 720,
        };
        assert_eq!(
            serde_json::to_string(&size).unwrap(),
            "{\"window_size\":{\"width\":1280,\"height\":720}}"
        );
        assert_eq!(
            serde_json::from_str::<Request>("{\"window_lock\":{}}").unwrap(),
            Request::WindowLock {
                set: false,
                lock: None
            },
            "no fields asks for the lock"
        );
        let lock = Request::WindowLock {
            set: true,
            lock: Some(SizeLock::Ratio),
        };
        let text = serde_json::to_string(&lock).unwrap();
        assert_eq!(text, "{\"window_lock\":{\"set\":true,\"lock\":\"ratio\"}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), lock);
    }

    #[test]
    fn tiling_requests_have_a_stable_wire_form() {
        let flags = Request::Flags {
            locked: false,
            hidden: true,
        };
        let text = serde_json::to_string(&flags).unwrap();
        assert_eq!(text, "{\"flags\":{\"locked\":false,\"hidden\":true}}");
        assert_eq!(
            serde_json::from_str::<Request>("{\"flags\":{\"locked\":true}}").unwrap(),
            Request::Flags {
                locked: true,
                hidden: false,
            },
            "a daemon from before the flag still locks"
        );
        let send = Request::Send {
            window: 4,
            frame: 9,
            follow: true,
        };
        let text = serde_json::to_string(&send).unwrap();
        assert_eq!(
            text,
            "{\"send\":{\"window\":4,\"frame\":9,\"follow\":true}}"
        );
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), send);
        assert_eq!(
            serde_json::from_str::<Request>("{\"send\":{\"window\":4,\"frame\":9}}").unwrap(),
            Request::Send {
                window: 4,
                frame: 9,
                follow: false,
            },
            "a daemon from before follow still sends"
        );
        assert_eq!(
            serde_json::to_string(&Request::LayoutUndo).unwrap(),
            "\"layout_undo\""
        );
        let notice = Request::Notice {
            text: "No frame in view".into(),
            seconds: None,
        };
        let text = serde_json::to_string(&notice).unwrap();
        assert_eq!(text, "{\"notice\":{\"text\":\"No frame in view\"}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), notice);
        let held = Request::Notice {
            text: "Build 2 could not start".into(),
            seconds: Some(12),
        };
        let text = serde_json::to_string(&held).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), held);
        let restored = Response::Restored {
            windows: vec![3],
            view: Some(ViewAt {
                center: [1.0, 2.0],
                zoom: 0.5,
            }),
        };
        let text = serde_json::to_string(&restored).unwrap();
        assert_eq!(
            text,
            "{\"restored\":{\"windows\":[3],\"view\":{\"center\":[1.0,2.0],\"zoom\":0.5}}}"
        );
        assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), restored);
        let gridded = Response::Gridded {
            windows: vec![3, 1],
            columns: 2,
        };
        let text = serde_json::to_string(&gridded).unwrap();
        assert_eq!(text, "{\"gridded\":{\"windows\":[3,1],\"columns\":2}}");
        assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), gridded);
    }

    #[test]
    fn menu_requests_and_events_have_a_stable_wire_form() {
        let menu = Request::Menu {
            menu: Some(Menu {
                token: 3,
                around: Rect::new(1.0, 2.0, 0.0, 0.0),
                rows: vec![
                    MenuRow::Action {
                        id: 0,
                        label: "Delete".into(),
                        key: String::new(),
                    },
                    MenuRow::Choices {
                        label: "Color".into(),
                        choices: vec![MenuChoice {
                            id: 1,
                            label: String::new(),
                            swatch: Some(Color([255, 69, 58, 255])),
                            current: true,
                        }],
                    },
                ],
            }),
        };
        let text = serde_json::to_string(&menu).unwrap();
        assert_eq!(
            text,
            "{\"menu\":{\"menu\":{\"token\":3,\"around\":{\"x\":1.0,\"y\":2.0,\"w\":0.0,\"h\":0.0},\"rows\":[{\"action\":{\"id\":0,\"label\":\"Delete\"}},{\"choices\":{\"label\":\"Color\",\"choices\":[{\"id\":1,\"label\":\"\",\"swatch\":\"#ff453a\",\"current\":true}]}}]}}}"
        );
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), menu);
        assert_eq!(
            serde_json::to_string(&Request::Menu { menu: None }).unwrap(),
            "{\"menu\":{\"menu\":null}}"
        );
        let context = Event::Context {
            id: 4,
            at: [5.0, 6.0],
        };
        let text = serde_json::to_string(&context).unwrap();
        assert_eq!(text, "{\"context\":{\"id\":4,\"at\":[5.0,6.0]}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), context);
        let chosen = Event::Chosen { token: 3, id: 1 };
        let text = serde_json::to_string(&chosen).unwrap();
        assert_eq!(text, "{\"chosen\":{\"token\":3,\"id\":1}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), chosen);
    }

    #[test]
    fn events_round_trip() {
        let event = Event::Picked {
            token: 7,
            picked: Picked::Window {
                window: WindowRef {
                    id: 4,
                    app_id: "code".into(),
                    title: "main.java".into(),
                    rect: Rect::new(0.0, 0.0, 800.0, 600.0),
                    csd: true,
                },
            },
        };
        let text = serde_json::to_string(&event).unwrap();
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), event);
    }

    #[test]
    fn typing_and_box_clicks_are_asked_of_the_daemon_in_a_stable_wire_form() {
        let edit = Event::EditWanted { id: 4, at: None };
        let text = serde_json::to_string(&edit).unwrap();
        assert_eq!(text, "{\"edit_wanted\":{\"id\":4}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), edit);
        let toggle = Event::ToggleWanted {
            id: 4,
            line: 2,
            index: 6,
        };
        let text = serde_json::to_string(&toggle).unwrap();
        assert_eq!(
            text,
            "{\"toggle_wanted\":{\"id\":4,\"line\":2,\"index\":6}}"
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), toggle);
        let link = Event::LinkWanted {
            id: 4,
            line: 0,
            index: 3,
        };
        let text = serde_json::to_string(&link).unwrap();
        assert_eq!(text, "{\"link_wanted\":{\"id\":4,\"line\":0,\"index\":3}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), link);
    }

    #[test]
    fn run_clicks_and_the_typing_question_have_a_stable_wire_form() {
        let run = Event::RunWanted { id: 4, block: 1 };
        let text = serde_json::to_string(&run).unwrap();
        assert_eq!(text, "{\"run_wanted\":{\"id\":4,\"block\":1}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), run);
        assert_eq!(
            serde_json::to_string(&Request::Typing).unwrap(),
            "\"typing\""
        );
        assert_eq!(
            serde_json::from_str::<Request>("\"typing\"").unwrap(),
            Request::Typing
        );
        let typing = Response::Typing {
            typing: Some(Typed {
                id: 4,
                text: "a\nb".into(),
                cursor: 2,
            }),
        };
        let text = serde_json::to_string(&typing).unwrap();
        assert_eq!(
            text,
            "{\"typing\":{\"typing\":{\"id\":4,\"text\":\"a\\nb\",\"cursor\":2}}}"
        );
        assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), typing);
        let idle = Response::Typing { typing: None };
        let text = serde_json::to_string(&idle).unwrap();
        assert_eq!(text, "{\"typing\":{\"typing\":null}}");
        assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), idle);
    }

    #[test]
    fn selection_requests_and_events_carry_lists() {
        let select = Request::Select { ids: vec![2, 5] };
        let text = serde_json::to_string(&select).unwrap();
        assert_eq!(text, "{\"select\":{\"ids\":[2,5]}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), select);
        assert!(serde_json::from_str::<Request>("{\"select\":{\"id\":5}}").is_err());

        let selected = Event::Selected {
            ids: vec![3],
            mode: SelectMode::Toggle,
        };
        let text = serde_json::to_string(&selected).unwrap();
        assert_eq!(text, "{\"selected\":{\"ids\":[3],\"mode\":\"toggle\"}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), selected);

        let deleted = Event::Deleted { ids: vec![4] };
        let text = serde_json::to_string(&deleted).unwrap();
        assert_eq!(text, "{\"deleted\":{\"ids\":[4]}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), deleted);

        let workspace = Event::Workspace { name: "3".into() };
        let text = serde_json::to_string(&workspace).unwrap();
        assert_eq!(text, "{\"workspace\":{\"name\":\"3\"}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), workspace);

        let changed = Event::Changed {
            changes: vec![
                Change {
                    id: 1,
                    shape: Shape::Note {
                        at: [4.0, 8.0],
                        text: "hi".into(),
                        style: NoteStyle::Sticky,
                        wrap: None,
                        max_height: None,
                        file: None,
                    },
                },
                Change {
                    id: 2,
                    shape: Shape::Underline {
                        from: [0.0, 0.0],
                        to: [9.0, 0.0],
                    },
                },
            ],
            revision: 6,
            carried: None,
        };
        let text = serde_json::to_string(&changed).unwrap();
        assert!(
            text.starts_with("{\"changed\":{\"changes\":[{\"id\":1,"),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), changed);
    }

    #[test]
    fn a_carried_frame_names_its_windows_and_the_shift_on_the_wire() {
        let carried = Carried {
            windows: vec![CarriedWindow {
                id: 3,
                at: [10.0, 0.0],
            }],
            by: [40.0, -20.0],
        };
        let changed = Event::Changed {
            changes: Vec::new(),
            revision: 2,
            carried: Some(carried.clone()),
        };
        let text = serde_json::to_string(&changed).unwrap();
        assert_eq!(
            text,
            "{\"changed\":{\"changes\":[],\"revision\":2,\"carried\":{\"windows\":[{\"id\":3,\"at\":[10.0,0.0]}],\"by\":[40.0,-20.0]}}}"
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), changed);
        let carry = Request::Carry { carried };
        let text = serde_json::to_string(&carry).unwrap();
        assert_eq!(
            text,
            "{\"carry\":{\"carried\":{\"windows\":[{\"id\":3,\"at\":[10.0,0.0]}],\"by\":[40.0,-20.0]}}}"
        );
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), carry);
        let edit = Request::Edit {
            id: Some(4),
            at: Some([10.0, 20.0]),
        };
        let text = serde_json::to_string(&edit).unwrap();
        assert_eq!(text, "{\"edit\":{\"id\":4,\"at\":[10.0,20.0]}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), edit);
    }
    #[test]
    fn the_whiteboard_mode_has_a_stable_wire_form() {
        let on = Request::Mode {
            on: true,
            pen: "pen yellow".into(),
        };
        let text = serde_json::to_string(&on).unwrap();
        assert_eq!(text, "{\"mode\":{\"on\":true,\"pen\":\"pen yellow\"}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), on);
        let ui: Request = serde_json::from_str(
            "{\"ui\":{\"scale\":1.0,\"code_theme\":\"nord\",\"keys\":[\"n\",\"Shift+n\"]}}",
        )
        .unwrap();
        assert!(matches!(ui, Request::Ui { keys, .. } if keys == ["n", "Shift+n"]));
        let key = Event::ModeKey {
            key: "Ctrl+1".into(),
        };
        let text = serde_json::to_string(&key).unwrap();
        assert_eq!(text, "{\"mode_key\":{\"key\":\"Ctrl+1\"}}");
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), key);
        assert_eq!(
            serde_json::to_string(&Event::ModeEnded).unwrap(),
            "\"mode_ended\""
        );
        assert_eq!(
            serde_json::to_string(&Request::PasteText).unwrap(),
            "\"paste_text\""
        );
        assert_eq!(
            serde_json::to_string(&Event::ClipboardChanged).unwrap(),
            "\"clipboard_changed\""
        );
        let pasted = Event::ClipboardText {
            text: "hi".into(),
            at: [1.0, 2.0],
            window: None,
        };
        let text = serde_json::to_string(&pasted).unwrap();
        assert_eq!(
            text,
            "{\"clipboard_text\":{\"text\":\"hi\",\"at\":[1.0,2.0]}}"
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), pasted);
        let hinted = MenuRow::Action {
            id: 2,
            label: "Duplicate".into(),
            key: "d".into(),
        };
        let text = serde_json::to_string(&hinted).unwrap();
        assert_eq!(
            text,
            "{\"action\":{\"id\":2,\"label\":\"Duplicate\",\"key\":\"d\"}}"
        );
        assert_eq!(serde_json::from_str::<MenuRow>(&text).unwrap(), hinted);
    }
}
