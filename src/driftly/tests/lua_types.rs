use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use driftwm::config::{ACTION_NAMES, Config};

const REFERENCE: &str = include_str!("../../../config.reference.toml");
const TYPES_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/driftly/types/dl.lua");
const REGENERATE: &str = "UPDATE_LUA_TYPES=1 cargo test lua_types_are_up_to_date";
const BOGUS: &str = "zz_probe";
const FREE_FORM: [&str; 9] = [
    BOGUS,
    "1",
    "1x1",
    "1x1@60",
    "#000000",
    "/zz_probe",
    "ctrl+a",
    "alt+left",
    "exec zz_probe",
];
const BARE_ACTION: &str = "close-window";
const PRELUDE_ALIASES: [(&str, &str); 1] = [("exec_cmd", "exec")];
const UNBIND: &str = "none";
const OUTPUTS_HEADING: &str = "# ## Outputs";
const RULES_HEADING: &str = "# ## Window rules";

const HEADER: &str = r#"---@meta

---@class driftly.dl
---@field dsp driftly.Dispatchers driftwm's actions for dl.bind and dl.gesture, named with dashes as underscores
dl = {}

---Sets options: driftwm's, as config.reference.toml documents them, and the whiteboard's. Calls merge.
---@param options driftly.Config
function dl.config(options) end

---Sets an environment variable for the session.
---@param name string
---@param value string
function dl.env(name, value) end

---Runs the handler when the event fires.
---@param event driftly.Event
---@param handler fun()
function dl.on(event, handler) end

---Starts a program at login; call it inside dl.on("driftly.start", function() ... end).
---@param command string
function dl.exec_cmd(command) end

---Binds a key or a mouse button: modifiers and a key joined by +, such as "SUPER + Q", or "ALT + mouse:left".
---@param keys string
---@param dispatcher driftly.Dispatcher
---@param opts? driftly.BindOptions
function dl.bind(keys, dispatcher, opts) end

---Removes a binding, also one of driftwm's defaults: keys as for dl.bind, or a gesture without its action.
---@param keys string|driftly.GestureTrigger
---@param opts? driftly.UnbindOptions
function dl.unbind(keys, opts) end

---Binds a trackpad gesture, or a touchscreen gesture with touch = true.
---@param spec driftly.Gesture
function dl.gesture(spec) end

---Configures an output.
---@param spec driftly.Monitor
function dl.monitor(spec) end

---Adds a window rule; every matching rule applies, later ones win.
---@param spec driftly.WindowRule
function dl.window_rule(spec) end

---@class driftly.BindOptions
---@field on? driftly.Context Where a mouse binding applies (default "anywhere"); keys take none
---@field description? string Shown in the cheatsheet
---@field desc? string Same as description

---@class driftly.UnbindOptions
---@field on? driftly.Context Where the mouse binding applied

---@class driftly.GestureTrigger
---@field fingers integer
---@field direction driftly.GestureType|driftly.TouchGestureType
---@field mods? string Modifiers joined by +, such as "SUPER"; touch gestures take none
---@field on? driftly.Context
---@field touch? boolean A touchscreen gesture instead of a trackpad one
---@field description? string Shown in the cheatsheet
---@field desc? string Same as description

---@class driftly.Gesture: driftly.GestureTrigger
---@field action driftly.Dispatcher

---@class driftly.WindowMatch
---@field class? string The app id: exact, a glob with *, or a /regex/
---@field title? string The window title: exact, a glob with *, or a /regex/

---@class driftly.Dispatcher
"#;

#[test]
fn lua_types_are_up_to_date() {
    let rendered = Generator::new().render();
    if std::env::var_os("UPDATE_LUA_TYPES").is_some() {
        std::fs::write(TYPES_PATH, &rendered).expect("write driftly/types/dl.lua");
        return;
    }
    let current = std::fs::read_to_string(TYPES_PATH).unwrap_or_default();
    assert!(
        rendered == current,
        "driftly/types/dl.lua is out of date with config.reference.toml, driftwm's config \
         parser or its actions.\nRegenerate with:\n    {REGENERATE}"
    );
}

#[derive(Clone, PartialEq)]
enum Outcome {
    Clean,
    Warned(Vec<String>),
    Rejected(String),
}

struct Probe {
    dir: PathBuf,
    file: PathBuf,
    seen: RefCell<HashMap<String, Outcome>>,
}

impl Probe {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("driftly-lua-types-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("probe dir");
        let file = dir.join("driftly.lua");
        Self {
            dir,
            file,
            seen: RefCell::default(),
        }
    }

    fn run(&self, source: &str) -> Outcome {
        if let Some(outcome) = self.seen.borrow().get(source) {
            return outcome.clone();
        }
        std::fs::write(&self.file, source).expect("probe file");
        let outcome = match Config::check_from(&self.file) {
            Err(message) => Outcome::Rejected(message),
            Ok(warnings) if warnings.is_empty() => Outcome::Clean,
            Ok(warnings) => Outcome::Warned(warnings),
        };
        self.seen
            .borrow_mut()
            .insert(source.to_string(), outcome.clone());
        outcome
    }

    fn clean(&self, source: &str) -> bool {
        self.run(source) == Outcome::Clean
    }

    fn accepts(&self, source: &dyn Fn(&str) -> String, value: &str) -> bool {
        match self.run(&source(&lua_string(value))) {
            Outcome::Clean => true,
            Outcome::Rejected(_) => false,
            Outcome::Warned(warnings) => match self.run(&source(&lua_string(BOGUS))) {
                Outcome::Warned(bogus) => {
                    let unknown: Vec<String> =
                        bogus.iter().map(|w| w.replace(BOGUS, value)).collect();
                    warnings != unknown
                }
                _ => true,
            },
        }
    }

    fn admits(&self, source: &str, kind: &str) -> bool {
        !matches!(self.run(source), Outcome::Rejected(m) if m.contains(&format!("invalid type: {kind}")))
    }

    fn rejection(&self, source: &str) -> String {
        match self.run(source) {
            Outcome::Rejected(message) => message,
            _ => panic!("expected driftly.lua to reject:\n{source}"),
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Clone, Copy)]
enum Api {
    Config,
    WindowRule,
    Monitor,
}

#[derive(Clone)]
struct Place {
    api: Api,
    path: Vec<String>,
    siblings: Vec<(String, String)>,
}

impl Place {
    fn root(api: Api) -> Self {
        Self {
            api,
            path: Vec::new(),
            siblings: Vec::new(),
        }
    }

    fn child(&self, key: &str) -> Self {
        let mut path = self.path.clone();
        path.push(key.to_string());
        Self {
            api: self.api,
            path,
            siblings: Vec::new(),
        }
    }

    fn source(&self, value: &str) -> String {
        let (last, parents) = self.path.split_last().expect("a place names a field");
        let entry = std::iter::once(format!("[{}] = {value}", lua_string(last)))
            .chain(
                self.siblings
                    .iter()
                    .map(|(key, value)| format!("[{}] = {value}", lua_string(key))),
            )
            .collect::<Vec<_>>()
            .join(", ");
        let entry = parents.iter().rev().fold(entry, |inner, key| {
            format!("[{}] = {{ {inner} }}", lua_string(key))
        });
        match self.api {
            Api::Config => format!("dl.config({{ {entry} }})"),
            Api::WindowRule => {
                format!("dl.window_rule({{ match = {{ class = \"probe\" }}, {entry} }})")
            }
            Api::Monitor => format!("dl.monitor({{ output = \"PROBE-1\", {entry} }})"),
        }
    }

    fn key(&self) -> String {
        self.path.join(".")
    }
}

struct Field {
    name: String,
    ty: String,
    doc: String,
}

struct Root {
    api: Api,
    class: &'static str,
    docs: HashMap<String, Option<String>>,
    skip: &'static [&'static str],
    extra: Vec<Field>,
}

struct Generator {
    probe: Probe,
    options: HashMap<String, (String, String)>,
    sections: HashMap<String, String>,
    examples: Vec<(String, toml::Table)>,
    classes: Vec<String>,
    actions: Vec<String>,
}

impl Generator {
    fn new() -> Self {
        let probe = Probe::new();
        assert!(
            probe.clean(""),
            "an empty driftly.lua must load without warnings"
        );
        let (options, sections, examples) = read_options(REFERENCE);
        Self {
            probe,
            options,
            sections,
            examples,
            classes: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn render(mut self) -> String {
        let contexts = self.choices_in_rejection(
            "dl.bind(\"ALT + mouse:left\", dl.dsp.pan_viewport(), { on = \"zz_probe\" })",
            |on| format!("dl.bind(\"ALT + mouse:left\", dl.dsp.pan_viewport(), {{ on = {on} }})"),
        );
        let events = self.choices_in_rejection("dl.on(\"zz_probe\", function() end)", |event| {
            format!("dl.on({event}, function() end)")
        });
        let (gestures, touch) = self.gesture_types();
        let directions = self.directions();
        let dispatchers = self.dispatchers(&directions);
        let roots = [
            Root {
                api: Api::Config,
                class: "driftly.Config",
                docs: HashMap::new(),
                skip: &[],
                extra: vec![Field {
                    name: "whiteboard?".into(),
                    ty: "driftly.Whiteboard".into(),
                    doc: "The whiteboard's settings, applied on save".into(),
                }],
            },
            Root {
                api: Api::WindowRule,
                class: "driftly.WindowRule",
                docs: supported_fields(RULES_HEADING),
                skip: &["app_id", "title"],
                extra: vec![
                    Field {
                        name: "name?".into(),
                        ty: "string".into(),
                        doc: "A label for the rule".into(),
                    },
                    Field {
                        name: "match".into(),
                        ty: "driftly.WindowMatch".into(),
                        doc: "Every criterion given must match".into(),
                    },
                ],
            },
            Root {
                api: Api::Monitor,
                class: "driftly.Monitor",
                docs: supported_fields(OUTPUTS_HEADING),
                skip: &[],
                extra: vec![Field {
                    name: "output".into(),
                    ty: "string".into(),
                    doc: "The connector name, such as \"DP-1\", or \"*\" for every output without its own entry".into(),
                }],
            },
        ];
        for root in roots {
            self.root(root);
        }
        let mut out = String::from(HEADER);
        out.push_str(&format!("\n---@class driftly.Dispatchers\n{dispatchers}\n"));
        out.push_str(&alias("driftly.Context", &contexts));
        out.push_str(&alias("driftly.Event", &events));
        out.push_str(&alias("driftly.Direction", &directions));
        out.push_str(&alias("driftly.GestureType", &gestures));
        out.push_str(&alias("driftly.TouchGestureType", &touch));
        let mut actions = self.actions.clone();
        actions.push("string".into());
        out.push_str(&format!("---@alias driftly.Action {}\n\n", union(&actions)));
        for class in &self.classes {
            out.push_str(class);
        }
        format!("{}\n", out.trim_end())
    }

    fn choices_in_rejection(&self, bogus: &str, source: impl Fn(&str) -> String) -> Vec<String> {
        let choices: Vec<String> = quoted(&self.probe.rejection(bogus))
            .into_iter()
            .filter(|choice| self.probe.clean(&source(&lua_string(choice))))
            .collect();
        assert!(
            !choices.is_empty(),
            "no choices named when rejecting {bogus}"
        );
        choices
    }

    fn gesture_types(&self) -> (Vec<String>, Vec<String>) {
        let actions = ["zoom_in()", "zoom()", "move_window()", "pan_viewport()"];
        let accepted = |marker: &str, touch: &str| -> Vec<String> {
            let found: Vec<String> = rows(REFERENCE, marker)
                .into_iter()
                .flat_map(|(head, desc)| gesture_names(&head, &desc))
                .filter(|name| {
                    actions.iter().any(|action| {
                        self.probe.clean(&format!(
                            "dl.unbind({{ fingers = 3, direction = \"swipe\"{touch} }})\n\
                             dl.unbind({{ fingers = 3, direction = \"pinch\"{touch} }})\n\
                             dl.gesture({{ fingers = 3, direction = {}, action = dl.dsp.{action}{touch} }})",
                            lua_string(name)
                        ))
                    })
                })
                .collect();
            assert!(!found.is_empty(), "no gesture type under {marker} binds");
            dedup(found)
        };
        (
            accepted("Gesture types (2", ""),
            accepted("Gesture types (1", ", touch = true"),
        )
    }

    fn directions(&self) -> Vec<String> {
        let line = REFERENCE
            .lines()
            .find_map(|line| line.strip_prefix("# # Directions:"))
            .expect("config.reference.toml lists the directions");
        let found: Vec<String> = words(line)
            .into_iter()
            .filter(|dir| self.binds(&format!("focus_nearest({})", lua_string(dir))))
            .collect();
        assert!(found.len() >= 4, "too few directions bind: {found:?}");
        found
    }

    fn binds(&self, call: &str) -> bool {
        [
            format!("dl.bind(\"CTRL + F12\", dl.dsp.{call})"),
            format!("dl.bind(\"ALT + mouse:left\", dl.dsp.{call}, {{ on = \"anywhere\" }})"),
            format!("dl.gesture({{ fingers = 3, direction = \"swipe\", action = dl.dsp.{call} }})"),
            format!("dl.gesture({{ fingers = 3, direction = \"pinch\", action = dl.dsp.{call} }})"),
        ]
        .iter()
        .any(|source| self.probe.clean(source))
    }

    fn dispatchers(&mut self, directions: &[String]) -> String {
        let mut catalog: Vec<(String, Vec<String>, String)> = Vec::new();
        for (marker, label) in [
            ("Program actions:", ""),
            ("Window actions:", ""),
            ("View actions:", ""),
            ("Other actions:", ""),
            ("Mouse actions:", "Mouse: "),
            ("Continuous actions", "Gesture: "),
        ] {
            for (head, desc) in rows(REFERENCE, marker) {
                let mut head = head.split_whitespace().map(str::to_string);
                let name = head.next().expect("an action row names its action");
                catalog.push((name, head.collect(), format!("{label}{desc}")));
            }
        }
        let mut names: Vec<String> = Vec::new();
        for name in catalog
            .iter()
            .map(|(name, _, _)| name.as_str())
            .chain(ACTION_NAMES.iter().map(|(name, _)| *name))
        {
            if name != UNBIND && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
        names.sort();
        let mut signatures: HashMap<String, (String, String)> = HashMap::new();
        for name in &names {
            let rows: Vec<&(String, Vec<String>, String)> =
                catalog.iter().filter(|(n, _, _)| n == name).collect();
            let lua = name.replace('-', "_");
            let bare = self.binds(&format!("{lua}()"));
            if self
                .probe
                .clean(&format!("dl.bind(\"CTRL + F12\", dl.dsp.{lua}())"))
            {
                self.actions.push(name.clone());
            }
            let documented = rows.iter().any(|(_, args, _)| !args.is_empty())
                || ACTION_NAMES
                    .iter()
                    .any(|(n, sample)| n == name && sample.split_whitespace().count() > 1);
            let placeholder = |arg: &str| {
                arg.strip_prefix('<')
                    .and_then(|a| a.strip_suffix('>'))
                    .map(str::to_string)
            };
            let count = rows.iter().find_map(|(_, args, _)| match args.as_slice() {
                [mode, count] if placeholder(mode).is_none() => placeholder(count),
                _ => None,
            });
            let (sample, count) = match count {
                Some(count) => (", 300", format!(", {count}: integer")),
                None => ("", String::new()),
            };
            let param = rows
                .iter()
                .filter_map(|(_, args, _)| args.first())
                .find_map(|arg| placeholder(arg))
                .unwrap_or("arg".into());
            let literals = rows
                .iter()
                .flat_map(|(_, args, _)| args.iter().flat_map(|arg| arg.split('|')))
                .map(str::to_string);
            let described = rows.iter().flat_map(|(_, _, desc)| words(desc));
            let mut candidates: Vec<String> = literals
                .chain(directions.iter().cloned())
                .chain(described)
                .collect();
            candidates.retain(|c| !c.starts_with('<'));
            let takes = |arg: &str| self.binds(&format!("{lua}({arg}{sample})"));
            let open = documented && takes(&lua_string(BOGUS));
            let integer = documented && (takes("0") || takes("2"));
            let mut ty: Vec<String> = Vec::new();
            if documented && !open {
                let hints = dedup(
                    candidates
                        .into_iter()
                        .filter(|c| takes(&lua_string(c)))
                        .collect(),
                );
                if !hints.is_empty() && hints == directions {
                    ty.push("driftly.Direction".into());
                } else {
                    ty.extend(hints.iter().map(|h| lua_string(h)));
                }
            }
            if open || !ty.is_empty() {
                ty.push("string".into());
            }
            if integer {
                ty.push("integer".into());
            }
            assert!(
                bare || !ty.is_empty(),
                "dl.dsp.{lua} binds neither bare nor with an argument"
            );
            let params = if ty.is_empty() {
                String::new()
            } else {
                format!(
                    "{param}{}: {}{count}",
                    if bare { "?" } else { "" },
                    ty.join("|")
                )
            };
            let doc = rows
                .iter()
                .map(|(_, args, desc)| match args.as_slice() {
                    [arg, ..] if !arg.starts_with('<') => format!("{arg}: {desc}"),
                    _ => desc.clone(),
                })
                .collect::<Vec<_>>()
                .join("; ");
            signatures.insert(lua, (params, doc));
        }
        for (alias, target) in PRELUDE_ALIASES {
            let (params, _) = signatures
                .get(target)
                .unwrap_or_else(|| panic!("{alias} aliases {target}, which does not exist"))
                .clone();
            assert!(
                self.binds(&format!("{alias}({})", lua_string(BOGUS))),
                "dl.dsp.{alias} no longer binds"
            );
            signatures.insert(alias.to_string(), (params, format!("Same as {target}")));
        }
        let mut lua_names: Vec<&String> = signatures.keys().collect();
        lua_names.sort();
        lua_names
            .into_iter()
            .map(|name| {
                let (params, doc) = &signatures[name];
                field_line(name, &format!("fun({params}): driftly.Dispatcher"), doc)
            })
            .collect()
    }

    fn root(&mut self, root: Root) {
        let place = Place::root(root.api);
        let fields = self.fields(&place).expect("the root takes named fields");
        let mut lines: Vec<Field> = Vec::new();
        for name in fields {
            if root.skip.contains(&name.as_str()) {
                continue;
            }
            let child = place.child(&name);
            let documented = root.docs.get(&name).cloned();
            if let Some(field) = self.field(&child, &name, root.class, documented) {
                lines.push(field);
            }
        }
        let mut fields = root.extra;
        fields.extend(lines);
        self.push_class(root.class, fields);
    }

    fn push_class(&mut self, name: &str, fields: Vec<Field>) {
        let mut class = format!("---@class {name}\n");
        for field in fields {
            class.push_str(&field_line(&field.name, &field.ty, &field.doc));
        }
        class.push('\n');
        self.classes.push(class);
    }

    fn fields(&self, place: &Place) -> Option<Vec<String>> {
        let bogus = place.child(BOGUS).source("true");
        match self.probe.run(&bogus) {
            Outcome::Rejected(message) => fields_of(&message),
            _ => None,
        }
    }

    fn field(
        &mut self,
        place: &Place,
        name: &str,
        parent: &str,
        documented: Option<Option<String>>,
    ) -> Option<Field> {
        let key = place.key();
        let option = match place.api {
            Api::Config => self.options.get(&key),
            Api::WindowRule | Api::Monitor => None,
        };
        let (default, doc) = match (option, documented) {
            (Some((value, doc)), _) => (Some(value.clone()), doc.clone()),
            (None, Some(doc)) => (None, doc.unwrap_or_default()),
            (None, None) => match place.api {
                Api::Config => (None, self.sections.get(&key).cloned().unwrap_or_default()),
                Api::WindowRule | Api::Monitor => (None, String::new()),
            },
        };
        if let Some(fields) = self.fields(place) {
            let class = format!("{parent}{}", pascal(name));
            let mut lines = Vec::new();
            for child_name in fields {
                if let Some(field) =
                    self.field(&place.child(&child_name), &child_name, &class, None)
                {
                    lines.push(field);
                }
            }
            if lines.is_empty() {
                return None;
            }
            let section = match place.api {
                Api::Config => self.sections.get(&key).cloned(),
                Api::WindowRule | Api::Monitor => None,
            };
            self.push_class(&class, lines);
            return Some(Field {
                name: format!("{name}?"),
                ty: class,
                doc: section.unwrap_or_default(),
            });
        }
        let literal = default.as_deref().map(lua_literal);
        let mut place = place.clone();
        if let Api::Config = place.api {
            place.siblings = self.example_siblings(&place);
        }
        let place = &place;
        let ty = self.value_type(place, &doc, literal.as_deref(), true);
        let doc = match &default {
            Some(value) => format!("{doc} Default: {value}").trim().to_string(),
            None => doc,
        };
        match ty {
            Some(ty) => Some(Field {
                name: format!("{name}?"),
                ty,
                doc,
            }),
            None => {
                if let Some(literal) = &literal {
                    assert!(
                        !self.probe.clean(&place.source(literal)),
                        "{key} takes its documented default {literal} but no Lua type was found for it"
                    );
                }
                None
            }
        }
    }

    fn example_siblings(&self, place: &Place) -> Vec<(String, String)> {
        let (name, parents) = place.path.split_last().expect("a place names a field");
        let section = parents.join(".");
        self.examples
            .iter()
            .find(|(s, table)| *s == section && table.contains_key(name))
            .map(|(_, table)| {
                table
                    .iter()
                    .filter(|(key, _)| *key != name)
                    .map(|(key, value)| (key.clone(), lua_value(value)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn value_type(
        &self,
        place: &Place,
        doc: &str,
        default: Option<&str>,
        nested: bool,
    ) -> Option<String> {
        let clean = |value: &str| self.probe.clean(&place.source(value));
        let admits = |value: &str, kind: &str| self.probe.admits(&place.source(value), kind);
        let mut kinds: Vec<String> = Vec::new();
        if admits("true", "boolean") && (clean("true") || clean("false")) {
            kinds.push("boolean".into());
        }
        let floats = ["0.5", "1.5", "100.5"];
        let integers = ["0", "1", "2", "100"];
        let with_default = |samples: &[&str]| -> Vec<String> {
            samples
                .iter()
                .map(|s| s.to_string())
                .chain(default.map(str::to_string))
                .collect()
        };
        if admits("0.5", "floating point") {
            if with_default(&floats).iter().any(|s| clean(s)) {
                kinds.push("number".into());
            }
        } else if admits("2", "integer") && with_default(&integers).iter().any(|s| clean(s)) {
            kinds.push("integer".into());
        }
        let unquoted = default.and_then(|d| d.strip_prefix('"')?.strip_suffix('"'));
        if let Some(ty) = self.strings(&|v: &str| place.source(v), doc, unquoted) {
            kinds.push(ty);
        }
        if admits("{ 1, 2 }", "sequence") {
            if clean("{ 0.5, 1.5 }") {
                kinds.push("number[]".into());
            } else if clean("{ 1, 2 }") || clean("{ 0, 0 }") {
                kinds.push("integer[]".into());
            }
        }
        if admits("{ { 1, 2 } }", "sequence") && clean("{ { 0.5, 1.5 } }") {
            kinds.push("number[][]".into());
        }
        if admits(&format!("{{ {} }}", lua_string(BOGUS)), "sequence")
            && let Some(ty) =
                self.strings(&|v: &str| place.source(&format!("{{ {v} }}")), doc, None)
        {
            kinds.push(if ty.contains('|') {
                format!("({ty})[]")
            } else {
                format!("{ty}[]")
            });
        }
        if nested
            && admits(&format!("{{ [{}] = true }}", lua_string(BOGUS)), "map")
            && let Some(ty) = self.value_type(&place.child(BOGUS), "", None, false)
        {
            kinds.push(format!("table<string, {ty}>"));
        }
        (!kinds.is_empty()).then(|| kinds.join("|"))
    }

    fn strings(
        &self,
        source: &dyn Fn(&str) -> String,
        doc: &str,
        default: Option<&str>,
    ) -> Option<String> {
        if !self.probe.admits(&source(&lua_string(BOGUS)), "string") {
            return None;
        }
        let clean = |value: &str| self.probe.accepts(source, value);
        let mut hints: Vec<String> = default.into_iter().map(str::to_string).collect();
        hints.extend(quoted(doc));
        if self.probe.clean(&source(&lua_string(BARE_ACTION))) && !clean(BOGUS) {
            return Some("driftly.Action".into());
        }
        if FREE_FORM.iter().any(|shape| clean(shape)) {
            let mut kinds: Vec<String> = dedup(hints)
                .into_iter()
                .filter(|hint| clean(hint))
                .map(|hint| lua_string(&hint))
                .collect();
            kinds.push("string".into());
            return Some(kinds.join("|"));
        }
        let pick = |candidates: Vec<String>| -> Vec<String> {
            dedup(
                candidates
                    .into_iter()
                    .filter_map(|c| {
                        let lower = c.to_lowercase();
                        if clean(&lower) {
                            Some(lower)
                        } else {
                            clean(&c).then_some(c)
                        }
                    })
                    .collect(),
            )
        };
        let mut candidates = hints.clone();
        candidates.extend(words(doc));
        let mut choices = pick(candidates);
        if choices.is_empty() {
            choices = pick(quoted(REFERENCE));
        }
        if choices.is_empty() {
            return None;
        }
        Some(
            choices
                .iter()
                .map(|c| lua_string(c))
                .collect::<Vec<_>>()
                .join("|"),
        )
    }
}

type Options = HashMap<String, (String, String)>;
type Examples = Vec<(String, toml::Table)>;

fn read_options(reference: &str) -> (Options, HashMap<String, String>, Examples) {
    let mut options = HashMap::new();
    let mut sections = HashMap::new();
    let mut examples = Vec::new();
    let mut section: Vec<String> = Vec::new();
    let mut prose: Vec<String> = Vec::new();
    let mut fresh = false;
    let mut lines = reference.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim().is_empty() {
            if fresh && !prose.is_empty() {
                sections.insert(section.join("."), squash(&prose.join(" ")));
            }
            fresh = false;
            prose.clear();
            continue;
        }
        let header = line.strip_prefix("# ").unwrap_or(line);
        if header.starts_with('[') && header.ends_with(']') {
            section = header
                .trim_matches(['[', ']'])
                .split('.')
                .map(str::to_string)
                .collect();
            fresh = true;
            prose.clear();
            continue;
        }
        let Some(rest) = line.strip_prefix("# ") else {
            continue;
        };
        if let Some(text) = rest.strip_prefix('#') {
            let text = text.strip_prefix(' ').unwrap_or(text);
            if text.starts_with('#') {
                fresh = false;
                prose.clear();
            } else if text.starts_with("Example:") {
                let mut chunk = String::new();
                while let Some(next) = lines.next_if(|next| next.starts_with("# #")) {
                    let body = next.trim_start_matches("# #");
                    let body = body.strip_prefix(' ').unwrap_or(body);
                    if body.trim().is_empty() {
                        examples.extend(example(&section, &chunk));
                        chunk.clear();
                    } else {
                        chunk.push_str(body);
                        chunk.push('\n');
                    }
                }
                examples.extend(example(&section, &chunk));
                prose.clear();
            } else {
                prose.push(text.trim().to_string());
            }
            continue;
        }
        let (decl, gloss) = gloss_split(rest);
        let (key, value) = decl.split_once('=').unwrap_or((decl, ""));
        let mut doc = vec![prose.join(" "), gloss.to_string()];
        while lines.peek().is_some_and(|next| is_continuation(next)) {
            let next = lines.next().expect("peeked");
            doc.push(next.trim_start().trim_start_matches('#').trim().to_string());
        }
        let key = key.trim();
        if fresh && key.starts_with('"') && !prose.is_empty() {
            sections.insert(section.join("."), squash(&prose.join(" ")));
        }
        prose.clear();
        fresh = false;
        if key.starts_with('"') {
            continue;
        }
        let path = section
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(key))
            .collect::<Vec<_>>()
            .join(".");
        options.insert(path, (value.trim().to_string(), squash(&doc.join(" "))));
    }
    (options, sections, examples)
}

fn example(section: &[String], chunk: &str) -> Option<(String, toml::Table)> {
    let table: toml::Table = toml::from_str(chunk).ok()?;
    (!table.is_empty()).then(|| (section.join("."), table))
}

fn supported_fields(heading: &str) -> HashMap<String, Option<String>> {
    let start = REFERENCE
        .find(&format!("\n{heading}\n"))
        .map(|i| i + 1)
        .unwrap_or_else(|| panic!("config.reference.toml has no {heading:?}"));
    let body = &REFERENCE[start + heading.len()..];
    let end = body.find("\n# ## ").unwrap_or(body.len());
    rows(&body[..end], "Supported fields:")
        .into_iter()
        .map(|(name, doc)| (name, Some(squash(&doc))))
        .collect()
}

fn rows(text: &str, marker: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !line
            .strip_prefix("# #")
            .is_some_and(|rest| rest.trim().starts_with(marker))
        {
            continue;
        }
        let mut base = None;
        for line in lines.by_ref() {
            let Some(body) = line.strip_prefix("# #") else {
                break;
            };
            if body.trim().is_empty() || body.starts_with('#') {
                break;
            }
            let indent = body.len() - body.trim_start().len();
            let base = *base.get_or_insert(indent);
            match body.trim().split_once('\u{2014}') {
                Some((head, desc)) if indent == base => {
                    found.push((head.trim().to_string(), desc.trim().to_string()))
                }
                _ => {
                    if let Some((_, desc)) = found.last_mut() {
                        desc.push(' ');
                        desc.push_str(body.trim());
                    }
                }
            }
        }
    }
    found
}

fn gesture_names(head: &str, desc: &str) -> Vec<String> {
    let Some((_, name)) = head.split_once("-finger-") else {
        return Vec::new();
    };
    let mut names = vec![name.to_string()];
    if let (Some((prefix, _)), Some((endings, _))) =
        (name.rsplit_once('-'), desc.split_once(" at the end"))
    {
        names.extend(
            endings
                .split_whitespace()
                .filter_map(|word| word.strip_prefix('-'))
                .map(|ending| format!("{prefix}-{}", ending.trim_end_matches(','))),
        );
    }
    names
}

fn fields_of(message: &str) -> Option<Vec<String>> {
    let (_, tail) = message.split_once(&format!("unknown field `{BOGUS}`"))?;
    let (_, expected) = tail.split_once("expected")?;
    Some(
        expected
            .split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect(),
    )
}

fn gloss_split(decl: &str) -> (&str, &str) {
    let mut in_string = false;
    let mut escaped = false;
    for (index, c) in decl.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '#' if !in_string => return (decl[..index].trim_end(), decl[index + 1..].trim()),
            _ => {}
        }
    }
    (decl.trim_end(), "")
}

fn is_continuation(line: &str) -> bool {
    line.starts_with(char::is_whitespace) && line.trim_start().starts_with('#')
}

fn quoted(text: &str) -> Vec<String> {
    dedup(
        text.split('"')
            .skip(1)
            .step_by(2)
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
            .map(str::to_string)
            .collect(),
    )
}

fn words(text: &str) -> Vec<String> {
    dedup(
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .map(|w| w.trim_matches('-'))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

fn dedup(items: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pascal(name: &str) -> String {
    name.split(['_', '-'])
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn lua_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn lua_literal(toml_value: &str) -> String {
    let table: toml::Table = toml::from_str(&format!("v = {toml_value}"))
        .unwrap_or_else(|e| panic!("default {toml_value} is not TOML: {e}"));
    lua_value(&table["v"])
}

fn lua_value(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => lua_string(s),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => format!("{f:?}"),
        toml::Value::Boolean(b) => b.to_string(),
        toml::Value::Array(items) => format!(
            "{{ {} }}",
            items.iter().map(lua_value).collect::<Vec<_>>().join(", ")
        ),
        toml::Value::Table(table) => format!(
            "{{ {} }}",
            table
                .iter()
                .map(|(k, v)| format!("[{}] = {}", lua_string(k), lua_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        toml::Value::Datetime(d) => lua_string(&d.to_string()),
    }
}

fn union(items: &[String]) -> String {
    items
        .iter()
        .map(|item| {
            if item == "string" {
                item.clone()
            } else {
                lua_string(item)
            }
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn alias(name: &str, choices: &[String]) -> String {
    let mut out = format!("---@alias {name}\n");
    for choice in choices {
        out.push_str(&format!("---| '{}'\n", lua_string(choice)));
    }
    out.push('\n');
    out
}

fn field_line(name: &str, ty: &str, doc: &str) -> String {
    if doc.is_empty() {
        format!("---@field {name} {ty}\n")
    } else {
        format!("---@field {name} {ty} {doc}\n")
    }
}
