use driftly_core::fence;
use driftly_core::model::{Color, Heads, NoteStyle, Route, Shape};
use driftly_core::protocol::{MAX_MENU_CHOICES, MAX_MENU_LABEL, MenuChoice, MenuRow};

use super::Setting;
use crate::board::{Object, Placement};
use crate::command::{
    BlockRef, Command, FitTarget, FrameAction, LayerArg, OpenPlace, SetArgs, Target,
};
use crate::config::Config;

struct Choice<T> {
    label: String,
    swatch: Option<Color>,
    value: T,
    command: Command,
}

struct Rows<'a> {
    rows: Vec<MenuRow>,
    commands: Vec<Command>,
    config: &'a Config,
}

impl Rows<'_> {
    fn entry(&mut self, command: Command) -> u32 {
        self.commands.push(command);
        (self.commands.len() - 1) as u32
    }

    fn action(&mut self, label: &str, command: Command) {
        let key = self
            .config
            .key_for(&command)
            .unwrap_or_default()
            .to_string();
        let id = self.entry(command);
        self.rows.push(MenuRow::Action {
            id,
            label: label.into(),
            key,
        });
    }

    fn choices<T: PartialEq>(
        &mut self,
        label: &str,
        current: Option<T>,
        choices: impl IntoIterator<Item = Choice<T>>,
    ) {
        let choices = choices
            .into_iter()
            .take(MAX_MENU_CHOICES)
            .map(|choice| MenuChoice {
                current: current.as_ref() == Some(&choice.value),
                id: self.entry(choice.command),
                label: choice.label,
                swatch: choice.swatch,
            })
            .collect();
        self.rows.push(MenuRow::Choices {
            label: label.into(),
            choices,
        });
    }
}

fn shared<T: PartialEq>(members: &[&Object], value: impl Fn(&Object) -> Option<T>) -> Option<T> {
    let mut values = members.iter().filter_map(|object| value(object));
    let first = values.next()?;
    values.all(|other| other == first).then_some(first)
}

fn set(change: impl FnOnce(&mut SetArgs)) -> Command {
    let mut args = SetArgs::new(Target::Selected);
    change(&mut args);
    Command::Set(args)
}

fn text<T>(label: &str, value: T, change: impl FnOnce(&mut SetArgs)) -> Choice<T> {
    Choice {
        label: label.into(),
        swatch: None,
        value,
        command: set(change),
    }
}

fn rgb(color: Color) -> [u8; 3] {
    let [r, g, b, _] = color.0;
    [r, g, b]
}

fn by_value(names: &std::collections::BTreeMap<String, f64>) -> Vec<(&str, f64)> {
    let mut ordered: Vec<(&str, f64)> = names
        .iter()
        .map(|(name, value)| (name.as_str(), *value))
        .collect();
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
    ordered
}

fn line(object: &Object) -> Option<(Route, Heads, bool)> {
    match object.shape {
        Shape::Connector {
            route,
            heads,
            dashed,
            ..
        } => Some((route, heads, dashed)),
        _ => None,
    }
}

fn note_style(object: &Object) -> Option<NoteStyle> {
    match object.shape {
        Shape::Note { style, .. } => Some(style),
        _ => None,
    }
}

fn layer(placement: &Placement) -> LayerArg {
    match placement {
        Placement::Below => LayerArg::Below,
        Placement::Above => LayerArg::Above,
        Placement::Attached(_) => LayerArg::Attached,
    }
}

fn shortened(verb: &str, body: &str) -> String {
    let label = format!("{verb}: {}", super::runs::first_line(body));
    match label.chars().count() > MAX_MENU_LABEL {
        true => format!(
            "{}...",
            label.chars().take(MAX_MENU_LABEL - 3).collect::<String>()
        ),
        false => label,
    }
}

fn run_rows(rows: &mut Rows<'_>, note: &Object, config: &Config, running: &[usize]) {
    let Some(text) = note.shape.text() else {
        return;
    };
    let languages = crate::runs::languages(&config.runners);
    for run in fence::run_blocks(text) {
        let Ok(spec) = &run.spec else {
            continue;
        };
        if !fence::runnable(spec, &run.body, &languages) {
            continue;
        }
        let block = Some(BlockRef {
            id: note.id,
            block: Some(run.ordinal),
        });
        if running.contains(&run.ordinal) {
            let stop = Command::Stop { block, all: false };
            rows.action(&shortened("Stop", &run.body), stop);
            continue;
        }
        let start = |term| Command::Run {
            block,
            term,
            yes: true,
        };
        rows.action(&shortened("Run", &run.body), start(false));
        if config.terminal.is_some() && !spec.term && spec.redirect.is_none() {
            rows.action(&shortened("Run in terminal", &run.body), start(true));
        }
    }
}

pub(super) fn build(
    selected: &[&Object],
    config: &Config,
    running: &[usize],
) -> (Vec<MenuRow>, Vec<Command>) {
    let fitting = |setting: Setting| -> Vec<&Object> {
        selected
            .iter()
            .copied()
            .filter(|object| setting.fits(&object.shape))
            .collect()
    };
    let mut rows = Rows {
        rows: Vec::new(),
        commands: Vec::new(),
        config,
    };
    if let [only] = selected
        && only.shape.text().is_some()
    {
        rows.action(
            "Edit",
            Command::Edit {
                target: Target::Selected,
            },
        );
    }
    if let [only] = selected
        && matches!(only.shape, Shape::Note { .. })
    {
        run_rows(&mut rows, only, config, running);
    }
    let members = fitting(Setting::Color);
    if !members.is_empty() {
        let current = shared(&members, |object| Some(rgb(object.color)));
        let swatches = config.palette_names().filter_map(|name| {
            let color = *config.palette.get(name)?;
            Some(Choice {
                label: String::new(),
                swatch: Some(color),
                value: rgb(color),
                command: set(|args| args.color = Some(name.into())),
            })
        });
        rows.choices("Color", current, swatches);
    }
    let members = fitting(Setting::Width);
    if !members.is_empty() {
        let current = shared(&members, |object| Some(object.width));
        let widths = by_value(&config.widths)
            .into_iter()
            .map(|(name, value)| text(name, value, |args| args.width = Some(name.into())));
        rows.choices("Width", current, widths);
    }
    let members = fitting(Setting::Fill);
    if !members.is_empty() {
        let current = shared(&members, |object| Some(object.shape.fill()));
        let fills = [("on", true), ("off", false)]
            .map(|(name, fill)| text(name, fill, |args| args.fill = Some(fill)));
        rows.choices("Fill", current, fills);
    }
    let members = fitting(Setting::Size);
    if !members.is_empty() {
        let current = shared(&members, |object| {
            Some(object.font.unwrap_or(config.defaults.title_size))
        });
        let sizes = by_value(&config.sizes)
            .into_iter()
            .map(|(name, value)| text(name, value, |args| args.size = Some(name.into())));
        rows.choices("Text size", current, sizes);
    }
    let members = fitting(Setting::Style);
    if !members.is_empty() {
        let current = shared(&members, note_style);
        let styles = [("plain", NoteStyle::Plain), ("sticky", NoteStyle::Sticky)]
            .map(|(name, style)| text(name, style, |args| args.style = Some(style)));
        rows.choices("Note", current, styles);
    }
    let members = fitting(Setting::Line);
    if !members.is_empty() {
        let current = shared(&members, |object| line(object).map(|(route, ..)| route));
        let routes = [
            ("straight", Route::Straight),
            ("elbow", Route::Elbow),
            ("curve", Route::Curve),
        ]
        .map(|(name, route)| text(name, route, |args| args.route = Some(route)));
        rows.choices("Route", current, routes);
        let current = shared(&members, |object| line(object).map(|(_, heads, _)| heads));
        let heads = [("end", Heads::End), ("both", Heads::Both)]
            .map(|(name, heads)| text(name, heads, |args| args.heads = Some(heads)));
        rows.choices("Heads", current, heads);
        let current = shared(&members, |object| line(object).map(|(.., dashed)| dashed));
        let dashes = [("solid", false), ("dashed", true)]
            .map(|(name, dashed)| text(name, dashed, |args| args.dashed = Some(dashed)));
        rows.choices("Line", current, dashes);
    }
    let current = shared(selected, |object| Some(layer(&object.placement)));
    let attachable = !fitting(Setting::Attach).is_empty();
    let layers = [
        ("below", LayerArg::Below),
        ("attached", LayerArg::Attached),
        ("above", LayerArg::Above),
    ]
    .into_iter()
    .filter(|(_, layer)| attachable || *layer != LayerArg::Attached)
    .map(|(name, layer)| text(name, layer, |args| args.layer = Some(layer)));
    rows.choices("Layer", current, layers);
    if let [only] = selected
        && let Shape::Frame { slot, .. } = only.shape
    {
        let numbers = (1..=driftly_core::model::SLOTS).map(|number| Choice {
            label: number.to_string(),
            swatch: None,
            value: Some(number),
            command: Command::Frame {
                action: FrameAction::Number {
                    number,
                    id: Some(only.id),
                    view: false,
                },
            },
        });
        let unnumber = slot.map(|number| Choice {
            label: "none".into(),
            swatch: None,
            value: None,
            command: Command::Frame {
                action: FrameAction::Unnumber { number },
            },
        });
        rows.choices("Number", slot.map(Some), numbers.chain(unnumber));
        rows.action(
            "Save frame",
            Command::Frame {
                action: FrameAction::Save { id: Some(only.id) },
            },
        );
    }
    if let [only] = selected
        && matches!(only.shape, Shape::Note { .. })
    {
        let target = || Target::Ids(vec![only.id]);
        rows.action(
            "Link to file...",
            Command::Link {
                file: None,
                target: target(),
            },
        );
        if only.shape.file().is_some() {
            rows.action("Reload", Command::Refresh { ids: vec![only.id] });
            let places = [
                ("Open file", OpenPlace::File),
                ("Show in folder", OpenPlace::Folder),
                ("Open terminal here", OpenPlace::Terminal),
            ];
            for (label, place) in places {
                if place != OpenPlace::Terminal || config.terminal.is_some() {
                    rows.action(
                        label,
                        Command::Open {
                            place,
                            target: target(),
                        },
                    );
                }
            }
            rows.action("Unlink file", Command::Unlink { target: target() });
        }
    }
    rows.action(
        "Duplicate",
        Command::Duplicate {
            target: Target::Selected,
        },
    );
    rows.action(
        "Copy",
        Command::Copy {
            target: Target::Selected,
        },
    );
    rows.action(
        "Fit view",
        Command::Fit {
            what: FitTarget::Selected,
        },
    );
    rows.action(
        "Delete",
        Command::Remove {
            target: Some(Target::Selected),
        },
    );
    (rows.rows, rows.commands)
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use driftly_core::model::{Anchor, Rect};
    use serde_json::json;

    use super::*;

    fn object(id: u64, shape: Shape) -> Object {
        Object {
            id,
            shape,
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            placement: Placement::Below,
            anchors: [None, None],
            font: Some(18.0),
        }
    }

    fn rect(id: u64) -> Object {
        object(
            id,
            Shape::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                fill: false,
                label: String::new(),
            },
        )
    }

    fn arrow(id: u64) -> Object {
        object(
            id,
            Shape::Connector {
                from: Anchor::Point([0.0, 0.0]),
                to: Anchor::Point([9.0, 9.0]),
                route: Route::Elbow,
                heads: Heads::End,
                dashed: false,
                label: String::new(),
            },
        )
    }

    fn note(id: u64) -> Object {
        object(
            id,
            Shape::Note {
                at: [0.0, 0.0],
                text: "hi".into(),
                style: NoteStyle::Sticky,
                wrap: None,
                max_height: None,
                file: None,
            },
        )
    }

    fn linked(id: u64) -> Object {
        let mut linked = note(id);
        if let Shape::Note { file, .. } = &mut linked.shape {
            *file = Some("/notes/plan.md".into());
        }
        linked
    }

    fn frame(id: u64, slot: Option<u8>) -> Object {
        object(
            id,
            Shape::Frame {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                title: "Intro".into(),
                fill: false,
                slot,
            },
        )
    }

    struct Built {
        rows: Vec<MenuRow>,
        commands: Vec<Command>,
    }

    fn built(selected: &[Object], config: &Config) -> Built {
        running(selected, config, &[])
    }

    fn running(selected: &[Object], config: &Config, blocks: &[usize]) -> Built {
        let selected: Vec<&Object> = selected.iter().collect();
        let (rows, commands) = build(&selected, config, blocks);
        Built { rows, commands }
    }

    impl Built {
        fn labels(&self) -> Vec<&str> {
            self.rows
                .iter()
                .map(|row| match row {
                    MenuRow::Action { label, .. } | MenuRow::Choices { label, .. } => {
                        label.as_str()
                    }
                })
                .collect()
        }

        fn choices(&self, wanted: &str) -> &[MenuChoice] {
            self.rows
                .iter()
                .find_map(|row| match row {
                    MenuRow::Choices { label, choices } if label == wanted => {
                        Some(choices.as_slice())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no row {wanted}"))
        }

        fn current(&self, wanted: &str) -> Vec<&str> {
            self.choices(wanted)
                .iter()
                .filter(|choice| choice.current)
                .map(|choice| choice.label.as_str())
                .collect()
        }

        fn action(&self, wanted: &str) -> &Command {
            self.rows
                .iter()
                .find_map(|row| match row {
                    MenuRow::Action { id, label, .. } if label == wanted => {
                        Some(&self.commands[*id as usize])
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no action {wanted}"))
        }

        fn key(&self, wanted: &str) -> &str {
            self.rows
                .iter()
                .find_map(|row| match row {
                    MenuRow::Action { label, key, .. } if label == wanted => Some(key.as_str()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no action {wanted}"))
        }

        fn choice(&self, row: &str, wanted: &str) -> &Command {
            let choice = self
                .choices(row)
                .iter()
                .find(|choice| choice.label == wanted)
                .unwrap_or_else(|| panic!("no choice {wanted} in {row}"));
            &self.commands[choice.id as usize]
        }
    }

    #[test]
    fn action_rows_show_the_mode_key_that_runs_the_same_command() {
        let menu = built(&[note(1)], &Config::builtin());
        assert_eq!(menu.key("Edit"), "t");
        assert_eq!(menu.key("Duplicate"), "d");
        assert_eq!(menu.key("Copy"), "Ctrl+c");
        assert_eq!(menu.key("Fit view"), "Shift+Home");
        assert_eq!(menu.key("Delete"), "Delete");
        assert_eq!(menu.key("Link to file..."), "");
        let config = Config::parse(json!({ "keys": { "d": "", "x": "dup" } })).unwrap();
        assert_eq!(built(&[note(1)], &config).key("Duplicate"), "x");
    }

    #[test]
    fn an_arrow_offers_route_heads_and_line_but_no_fill_size_or_attached_layer() {
        let menu = built(&[arrow(1)], &Config::builtin());
        assert_eq!(
            menu.labels(),
            [
                "Edit",
                "Color",
                "Width",
                "Route",
                "Heads",
                "Line",
                "Layer",
                "Duplicate",
                "Copy",
                "Fit view",
                "Delete"
            ]
        );
        assert_eq!(menu.current("Route"), ["elbow"]);
        assert_eq!(menu.current("Line"), ["solid"]);
        let layers: Vec<&str> = menu
            .choices("Layer")
            .iter()
            .map(|choice| choice.label.as_str())
            .collect();
        assert_eq!(layers, ["below", "above"]);
    }

    #[test]
    fn a_note_offers_edit_text_size_and_style_but_no_width_or_route() {
        let menu = built(&[note(1)], &Config::builtin());
        assert_eq!(
            menu.labels(),
            [
                "Edit",
                "Color",
                "Text size",
                "Note",
                "Layer",
                "Link to file...",
                "Duplicate",
                "Copy",
                "Fit view",
                "Delete"
            ]
        );
        assert_eq!(menu.current("Text size"), ["m"]);
        assert_eq!(menu.current("Note"), ["sticky"]);
        assert_eq!(menu.current("Layer"), ["below"]);
    }

    #[test]
    fn a_linked_note_offers_reload_and_opening_and_a_terminal_only_when_one_is_set() {
        let labels = |config: &Config| {
            built(&[linked(1)], config)
                .labels()
                .into_iter()
                .filter(|label| {
                    ["Link to file...", "Reload", "Open file", "Show in folder"].contains(label)
                        || label.starts_with("Open terminal")
                })
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&Config::builtin()),
            ["Link to file...", "Reload", "Open file", "Show in folder"]
        );
        let config = Config::parse(
            json!({ "terminal": { "cmd": ["ghostty", "--working-directory={dir}"] } }),
        )
        .unwrap();
        assert_eq!(
            labels(&config).last().map(String::as_str),
            Some("Open terminal here")
        );
        assert!(
            !built(&[linked(1), note(2)], &config)
                .labels()
                .contains(&"Reload")
        );
    }

    #[test]
    fn the_menu_offers_unlink_only_on_a_single_linked_note() {
        let config = Config::builtin();
        let offers =
            |selected: &[Object]| built(selected, &config).labels().contains(&"Unlink file");
        assert!(offers(&[linked(1)]));
        assert!(!offers(&[note(1)]));
        assert!(!offers(&[linked(1), linked(2)]));
        assert!(!offers(&[linked(1), note(2)]));
    }

    #[test]
    fn a_box_offers_edit_for_its_label() {
        let menu = built(&[rect(1)], &Config::builtin());
        assert_eq!(menu.labels().first(), Some(&"Edit"));
        assert_eq!(menu.key("Edit"), "t");
    }

    #[test]
    fn a_mixed_selection_offers_what_fits_any_member_and_no_edit() {
        let menu = built(&[rect(1), arrow(2), note(3)], &Config::builtin());
        assert_eq!(
            menu.labels(),
            [
                "Color",
                "Width",
                "Fill",
                "Text size",
                "Note",
                "Route",
                "Heads",
                "Line",
                "Layer",
                "Duplicate",
                "Copy",
                "Fit view",
                "Delete"
            ]
        );
        assert_eq!(menu.choices("Layer").len(), 3);
    }

    #[test]
    fn a_choice_is_current_only_when_every_member_shares_it() {
        let config = Config::builtin();
        let mut wide = rect(2);
        wide.width = 10.0;
        let menu = built(&[rect(1), wide], &config);
        assert!(menu.current("Width").is_empty());
        assert_eq!(menu.current("Fill"), ["off"]);
        let mut highlighter = rect(2);
        highlighter.color = Color([255, 214, 10, 115]);
        let menu = built(&[rect(1), highlighter], &config);
        let yellow = menu
            .choices("Color")
            .iter()
            .position(|choice| choice.current);
        assert_eq!(yellow, Some(1), "yellow, alpha aside");
        let mut above = arrow(2);
        above.placement = Placement::Above;
        let menu = built(&[arrow(1), above, note(3)], &config);
        assert!(menu.current("Layer").is_empty());
        assert_eq!(menu.current("Route"), ["elbow"], "only arrows have a route");
    }

    #[test]
    fn frame_entries_appear_only_for_a_single_frame() {
        let config = Config::builtin();
        let menu = built(&[frame(7, Some(3))], &config);
        assert_eq!(menu.current("Number"), ["3"]);
        assert_eq!(menu.choices("Number").len(), 10);
        assert_eq!(
            menu.choice("Number", "none"),
            &Command::Frame {
                action: FrameAction::Unnumber { number: 3 }
            }
        );
        assert!(menu.labels().contains(&"Save frame"));
        let menu = built(&[frame(7, None)], &config);
        assert_eq!(menu.choices("Number").len(), 9);
        let menu = built(&[frame(7, None), frame(8, None)], &config);
        assert!(!menu.labels().contains(&"Number"));
        assert!(!menu.labels().contains(&"Save frame"));
    }

    #[test]
    fn the_palette_row_keeps_the_built_in_order_then_extras_up_to_twelve() {
        let config = Config::parse(json!({
            "palette": { "aqua": "#00ffff", "black": "#000000", "cream": "#fffdd0", "dusk": "#4b3d60" }
        }))
        .unwrap();
        let menu = built(&[rect(1)], &config);
        let swatches: Vec<Color> = menu
            .choices("Color")
            .iter()
            .filter_map(|choice| choice.swatch)
            .collect();
        assert_eq!(swatches.len(), MAX_MENU_CHOICES);
        assert_eq!(swatches[0], config.color("white").unwrap());
        assert_eq!(swatches[9], config.color("gray").unwrap());
        assert_eq!(swatches[10], config.color("aqua").unwrap());
        assert_eq!(swatches[11], config.color("black").unwrap());
    }

    fn parsed(args: &[&str]) -> Command {
        let cli = crate::Cli::try_parse_from(args).unwrap();
        crate::command(cli.command).unwrap()
    }

    #[test]
    fn every_entry_is_the_command_its_cli_form_parses_to() {
        let config = Config::builtin();
        let menu = built(&[arrow(1)], &config);
        let red = menu
            .choices("Color")
            .iter()
            .find(|choice| choice.swatch == Some(config.color("red").unwrap()))
            .unwrap();
        assert_eq!(
            menu.commands[red.id as usize],
            parsed(&["driftly", "set", "--color", "red"])
        );
        let cases = [
            ("Width", "xl", &["driftly", "set", "--width", "xl"][..]),
            ("Route", "curve", &["driftly", "set", "--route", "curve"]),
            ("Heads", "both", &["driftly", "set", "--heads", "both"]),
            ("Line", "dashed", &["driftly", "set", "--dashed"]),
            ("Line", "solid", &["driftly", "set", "--solid"]),
            ("Layer", "above", &["driftly", "set", "--layer", "above"]),
        ];
        for (row, choice, args) in cases {
            assert_eq!(menu.choice(row, choice), &parsed(args), "{row} {choice}");
        }
        assert_eq!(menu.action("Edit"), &parsed(&["driftly", "edit"]));
        assert_eq!(menu.action("Duplicate"), &parsed(&["driftly", "dup"]));
        assert_eq!(
            menu.action("Fit view"),
            &parsed(&["driftly", "fit", "selected"])
        );
        assert_eq!(
            menu.action("Delete"),
            &parsed(&["driftly", "rm", "selected"])
        );
        let menu = built(&[rect(1)], &config);
        assert_eq!(
            menu.choice("Fill", "on"),
            &parsed(&["driftly", "set", "--fill"])
        );
        assert_eq!(
            menu.choice("Fill", "off"),
            &parsed(&["driftly", "set", "--no-fill"])
        );
        assert_eq!(
            menu.choice("Layer", "attached"),
            &parsed(&["driftly", "set", "--layer", "attached"])
        );
        let menu = built(&[note(1)], &config);
        assert_eq!(
            menu.choice("Text size", "l"),
            &parsed(&["driftly", "set", "--size", "l"])
        );
        assert_eq!(
            menu.choice("Note", "plain"),
            &parsed(&["driftly", "set", "--style", "plain"])
        );
        let config = Config::parse(json!({ "terminal": { "cmd": ["ghostty"] } })).unwrap();
        let menu = built(&[linked(5)], &config);
        let file_cases = [
            ("Link to file...", &["driftly", "link", "--choose", "5"][..]),
            ("Reload", &["driftly", "refresh", "5"]),
            ("Open file", &["driftly", "open", "file", "5"]),
            ("Show in folder", &["driftly", "open", "folder", "5"]),
            ("Open terminal here", &["driftly", "open", "terminal", "5"]),
            ("Unlink file", &["driftly", "unlink", "5"]),
        ];
        for (label, args) in file_cases {
            assert_eq!(menu.action(label), &parsed(args), "{label}");
        }
        let script = coded(5, "```sh run\nls\n```\n```py run\nprint(1)\n```");
        let menu = running(&[script], &config, &[1]);
        let run_cases = [
            ("Run: ls", &["driftly", "run", "5:1", "--yes"][..]),
            (
                "Run in terminal: ls",
                &["driftly", "run", "5:1", "--term", "--yes"],
            ),
            ("Stop: print(1)", &["driftly", "stop", "5:2"]),
        ];
        for (label, args) in run_cases {
            assert_eq!(menu.action(label), &parsed(args), "{label}");
        }
        let menu = built(&[frame(7, None)], &config);
        assert_eq!(
            menu.choice("Number", "4"),
            &parsed(&["driftly", "frame", "number", "4", "7"])
        );
        assert_eq!(
            menu.action("Save frame"),
            &parsed(&["driftly", "frame", "save", "7"])
        );
    }

    fn coded(id: u64, text: &str) -> Object {
        let mut coded = note(id);
        coded.shape.set_text(text.into());
        coded
    }

    #[test]
    fn a_run_block_offers_run_then_stop_while_it_runs() {
        let text = "```sh run\n#!/bin/sh\n\n  echo hello\n```\n```sh run term\nmake\n```\n```cobol run\nX\n```\n```sh run >> file:log\nls\n```\n```sh run bogus\nls\n```";
        let runs = |config: &Config, blocks: &[usize]| {
            running(&[coded(1, text)], config, blocks)
                .labels()
                .into_iter()
                .filter(|label| label.starts_with("Run") || label.starts_with("Stop"))
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            runs(&Config::builtin(), &[]),
            ["Run: echo hello", "Run: make", "Run: ls"]
        );
        let config = Config::parse(json!({
            "terminal": { "cmd": ["ghostty"], "exec": ["-e"] },
            "runners": { "cobol": ["cobc", "-x"] },
        }))
        .unwrap();
        assert_eq!(
            runs(&config, &[1]),
            [
                "Run: echo hello",
                "Run in terminal: echo hello",
                "Stop: make",
                "Run: X",
                "Run in terminal: X",
                "Run: ls"
            ]
        );
        let long = coded(1, &format!("```sh run\necho {}\n```", "x".repeat(200)));
        let label = built(&[long], &Config::builtin()).labels()[1].to_string();
        assert_eq!(label.chars().count(), MAX_MENU_LABEL);
        assert!(label.starts_with("Run: echo xxx") && label.ends_with("..."));
        assert!(
            !built(&[coded(1, text), note(2)], &Config::builtin())
                .labels()
                .iter()
                .any(|label| label.starts_with("Run")),
            "only a single note offers its blocks"
        );
    }
}
