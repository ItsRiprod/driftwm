use serde::{Deserialize, Serialize};

use crate::model::{Anchor, Color, Heads, Id, Item, Point, Rect, Route, Shape, Style};
use crate::patch::Patch;
use crate::tiling::Direction;
use crate::tools::Tool;

pub const MAX_HINT: usize = 200;
pub const MAX_MENU_ROWS: usize = 16;
pub const MAX_MENU_CHOICES: usize = 12;
pub const MAX_MENU_LABEL: usize = 64;
pub const MAX_REQUEST: usize = 1 << 20;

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
    },
    Pick {
        pick: Pick,
    },
    CancelPick,
    Edit {
        id: Option<Id>,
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
    },
    Shove {
        window: u64,
        direction: Direction,
    },
    Grid {
        frame: Id,
    },
    Menu {
        menu: Option<Menu>,
    },
    Typing,
    Subscribe,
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
    Windows,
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
    Shoved {
        rect: Rect,
        others: Vec<u64>,
    },
    Gridded {
        windows: Vec<u64>,
        columns: usize,
    },
    Typing {
        typing: Option<Typed>,
    },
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
    Windows {
        windows: Vec<WindowRef>,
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
#[serde(rename_all = "snake_case")]
pub enum Event {
    Picked { token: u64, picked: Picked },
    PickCancelled { token: u64 },
    Clicked { id: Id },
    Selected { ids: Vec<Id>, mode: SelectMode },
    Deleted { ids: Vec<Id> },
    Changed { changes: Vec<Change>, revision: u64 },
    Edited { id: Id, text: String, revision: u64 },
    Workspace { name: String },
    ConfigReloaded,
    Context { id: Id, at: Point },
    Chosen { token: u64, id: u32 },
    EditWanted { id: Id },
    ToggleWanted { id: Id, line: usize, index: usize },
    RunWanted { id: Id, block: usize },
    LinkWanted { id: Id, line: usize, index: usize },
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
        let shove = Request::Shove {
            window: 4,
            direction: Direction::Left,
        };
        let text = serde_json::to_string(&shove).unwrap();
        assert_eq!(text, "{\"shove\":{\"window\":4,\"direction\":\"left\"}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), shove);
        let send = Request::Send {
            window: 4,
            frame: 9,
        };
        let text = serde_json::to_string(&send).unwrap();
        assert_eq!(text, "{\"send\":{\"window\":4,\"frame\":9}}");
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), send);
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
        let edit = Event::EditWanted { id: 4 };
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
        };
        let text = serde_json::to_string(&changed).unwrap();
        assert!(
            text.starts_with("{\"changed\":{\"changes\":[{\"id\":1,"),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), changed);
    }
}
