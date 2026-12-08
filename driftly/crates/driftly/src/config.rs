use std::collections::BTreeMap;
use std::path::PathBuf;

use driftly_core::model::{Color, MAX_NOTE, MIN_NOTE, Route};
use driftly_core::protocol::CodeTheme;
use serde::Deserialize;
use serde_json::Value;

const PALETTE: [(&str, &str); 10] = [
    ("white", "#ffffff"),
    ("yellow", "#ffd60a"),
    ("orange", "#ff9f0a"),
    ("red", "#ff453a"),
    ("pink", "#ff375f"),
    ("purple", "#bf5af2"),
    ("blue", "#0a84ff"),
    ("teal", "#40c8e0"),
    ("green", "#30d158"),
    ("gray", "#8e8e93"),
];
const WIDTHS: [(&str, f64); 4] = [("s", 2.0), ("m", 4.0), ("l", 6.0), ("xl", 10.0)];
const SIZES: [(&str, f64); 4] = [("s", 14.0), ("m", 18.0), ("l", 24.0), ("xl", 32.0)];

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Defaults {
    pub mark: String,
    pub frame: String,
    pub arrow: String,
    pub note: String,
    pub sticky: String,
    pub note_size: String,
    pub route: Route,
    pub width: String,
    pub highlighter_width: f64,
    pub highlighter_opacity: f64,
    pub title_size: f64,
    pub frame_padding: f64,
    pub space_gap: f64,
    pub auto_tile: bool,
    pub file_note_wrap: f64,
    pub file_note_max_height: f64,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            mark: "yellow".into(),
            frame: "gray".into(),
            arrow: "blue".into(),
            note: "white".into(),
            sticky: "yellow".into(),
            note_size: "m".into(),
            route: Route::Straight,
            width: "m".into(),
            highlighter_width: 18.0,
            highlighter_opacity: 0.45,
            title_size: 16.0,
            frame_padding: 32.0,
            space_gap: 12.0,
            auto_tile: true,
            file_note_wrap: 560.0,
            file_note_max_height: 700.0,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Terminal {
    pub cmd: Vec<String>,
    pub exec: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
struct File {
    scale: f64,
    code_theme: CodeTheme,
    palette: BTreeMap<String, String>,
    widths: BTreeMap<String, f64>,
    sizes: BTreeMap<String, f64>,
    defaults: Defaults,
    terminal: Terminal,
    runners: BTreeMap<String, Vec<String>>,
    output_dir: String,
}

impl Default for File {
    fn default() -> Self {
        Self {
            scale: 1.0,
            code_theme: CodeTheme::default(),
            palette: BTreeMap::new(),
            widths: BTreeMap::new(),
            sizes: BTreeMap::new(),
            defaults: Defaults::default(),
            terminal: Terminal::default(),
            runners: BTreeMap::new(),
            output_dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub scale: f64,
    pub code_theme: CodeTheme,
    pub palette: BTreeMap<String, Color>,
    pub widths: BTreeMap<String, f64>,
    pub sizes: BTreeMap<String, f64>,
    pub defaults: Defaults,
    pub terminal: Option<Terminal>,
    pub runners: BTreeMap<String, Vec<String>>,
    pub output_dir: PathBuf,
}

fn file_note_extent(value: f64) -> Option<f64> {
    (value != 0.0).then_some(value)
}

fn program(argv: &[String]) -> bool {
    argv.first()
        .is_none_or(|program| !program.trim().is_empty())
}

fn output_dir(dir: &str) -> Result<PathBuf, String> {
    if dir.is_empty() {
        return Ok(crate::paths::output_dir());
    }
    if !dir.starts_with('/') && !dir.starts_with('~') {
        return Err("output_dir: use an absolute path or one starting with ~".into());
    }
    crate::paths::expand(dir)
        .map(PathBuf::from)
        .map_err(|e| format!("output_dir: {e}"))
}

impl Config {
    pub fn parse(value: Value) -> Result<Self, String> {
        let file: File = serde_path_to_error::deserialize(value)
            .map_err(|e| format!("{}: {}", e.path(), e.inner()))?;
        let mut palette: BTreeMap<String, Color> = PALETTE
            .iter()
            .map(|(name, hex)| ((*name).to_string(), hex.parse().expect("built-in color")))
            .collect();
        for (name, hex) in &file.palette {
            palette.insert(
                name.clone(),
                hex.parse().map_err(|e| format!("palette.{name}: {e}"))?,
            );
        }
        let mut widths: BTreeMap<String, f64> = WIDTHS
            .iter()
            .map(|(name, value)| ((*name).to_string(), *value))
            .collect();
        for (name, value) in &file.widths {
            if !(0.5..=64.0).contains(value) {
                return Err(format!("widths.{name}: a width is 0.5 to 64"));
            }
            widths.insert(name.clone(), *value);
        }
        let mut sizes: BTreeMap<String, f64> = SIZES
            .iter()
            .map(|(name, value)| ((*name).to_string(), *value))
            .collect();
        for (name, value) in &file.sizes {
            if !(6.0..=100.0).contains(value) {
                return Err(format!("sizes.{name}: a text size is 6 to 100"));
            }
            sizes.insert(name.clone(), *value);
        }
        if !(0.25..=8.0).contains(&file.scale) {
            return Err("scale: must be 0.25 to 8".into());
        }
        let terminal = file.terminal;
        if !program(&terminal.cmd) || terminal.cmd.is_empty() && !terminal.exec.is_empty() {
            return Err("terminal.cmd: the first entry is the program to run".into());
        }
        let mut runners = BTreeMap::new();
        for (lang, argv) in file.runners {
            if !program(&argv) {
                return Err(format!(
                    "runners.{lang}: the first entry is the program to run"
                ));
            }
            runners.insert(lang.to_ascii_lowercase(), argv);
        }
        let config = Self {
            scale: file.scale,
            code_theme: file.code_theme,
            palette,
            widths,
            sizes,
            defaults: file.defaults,
            terminal: (!terminal.cmd.is_empty()).then_some(terminal),
            runners,
            output_dir: output_dir(&file.output_dir)?,
        };
        config
            .color(&config.defaults.mark)
            .map_err(|e| format!("defaults.mark: {e}"))?;
        config
            .color(&config.defaults.frame)
            .map_err(|e| format!("defaults.frame: {e}"))?;
        config
            .color(&config.defaults.arrow)
            .map_err(|e| format!("defaults.arrow: {e}"))?;
        config
            .color(&config.defaults.note)
            .map_err(|e| format!("defaults.note: {e}"))?;
        config
            .color(&config.defaults.sticky)
            .map_err(|e| format!("defaults.sticky: {e}"))?;
        config
            .size(&config.defaults.note_size)
            .map_err(|e| format!("defaults.note_size: {e}"))?;
        config
            .width(&config.defaults.width)
            .map_err(|e| format!("defaults.width: {e}"))?;
        let defaults = &config.defaults;
        if !(0.5..=64.0).contains(&defaults.highlighter_width)
            || !(0.05..=1.0).contains(&defaults.highlighter_opacity)
            || !(6.0..=100.0).contains(&defaults.title_size)
            || !(0.0..=1000.0).contains(&defaults.frame_padding)
            || !(0.0..=1000.0).contains(&defaults.space_gap)
        {
            return Err("defaults: a value is out of range".into());
        }
        for (name, value) in [
            ("file_note_wrap", defaults.file_note_wrap),
            ("file_note_max_height", defaults.file_note_max_height),
        ] {
            if value != 0.0 && !(MIN_NOTE..=MAX_NOTE).contains(&value) {
                return Err(format!(
                    "defaults.{name}: 0 for none, or {MIN_NOTE} to {MAX_NOTE}"
                ));
            }
        }
        Ok(config)
    }

    pub fn builtin() -> Self {
        Self::parse(Value::Object(Default::default())).expect("built-in config")
    }

    pub fn read() -> Result<Self, String> {
        match driftly_config::load(&driftly_config::default_path()) {
            Err(driftly_config::Error::Missing) => Ok(Self::builtin()),
            Err(driftly_config::Error::Invalid { message, .. }) => Err(message),
            Ok(loaded) => Self::parse(loaded.whiteboard()).map_err(|e| {
                let site = loaded.site_of("whiteboard").unwrap_or("config");
                format!("{site}: whiteboard.{e}")
            }),
        }
    }

    pub fn file_note_fit(&self) -> (Option<f64>, Option<f64>) {
        (
            file_note_extent(self.defaults.file_note_wrap),
            file_note_extent(self.defaults.file_note_max_height),
        )
    }

    pub fn palette_names(&self) -> impl Iterator<Item = &str> {
        let builtin = PALETTE.map(|(name, _)| name);
        builtin.into_iter().chain(
            self.palette
                .keys()
                .map(String::as_str)
                .filter(move |name| !builtin.contains(name)),
        )
    }

    pub fn color(&self, text: &str) -> Result<Color, String> {
        if let Some(color) = self.palette.get(text) {
            return Ok(*color);
        }
        text.parse().map_err(|_| {
            let names: Vec<&str> = self.palette.keys().map(String::as_str).collect();
            format!(
                "'{text}' is not a color: use {} or a hex value like #ff8800",
                names.join(", ")
            )
        })
    }

    pub fn size(&self, text: &str) -> Result<f64, String> {
        if let Some(size) = self.sizes.get(text) {
            return Ok(*size);
        }
        match text.parse::<f64>() {
            Ok(size) if (6.0..=100.0).contains(&size) => Ok(size),
            _ => {
                let names: Vec<&str> = self.sizes.keys().map(String::as_str).collect();
                Err(format!(
                    "'{text}' is not a text size: use {} or a number from 6 to 100",
                    names.join(", ")
                ))
            }
        }
    }

    pub fn width(&self, text: &str) -> Result<f64, String> {
        if let Some(width) = self.widths.get(text) {
            return Ok(*width);
        }
        match text.parse::<f64>() {
            Ok(width) if (0.5..=64.0).contains(&width) => Ok(width),
            _ => {
                let names: Vec<&str> = self.widths.keys().map(String::as_str).collect();
                Err(format!(
                    "'{text}' is not a width: use {} or a number from 0.5 to 64",
                    names.join(", ")
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    const TYPES_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../types/whiteboard.lua");
    const REGENERATE: &str = "UPDATE_LUA_TYPES=1 cargo test lua_types_are_up_to_date";
    const BOGUS: &str = "zz_probe";
    const DOCS: [(&str, &str); 27] = [
        ("code_theme", "Colors fenced code blocks, panel included"),
        (
            "defaults",
            "What new marks, notes, arrows and frames start with",
        ),
        ("defaults.arrow", "An arrow's color"),
        (
            "defaults.auto_tile",
            "Tile windows into a frame they are sent to",
        ),
        (
            "defaults.file_note_max_height",
            "Height cap of a note made from a file with note --file: 0 for none, or 48 to 4000",
        ),
        (
            "defaults.file_note_wrap",
            "Wrap width of a note made from a file with note --file: 0 for none, or 48 to 4000",
        ),
        ("defaults.frame", "A frame's color"),
        (
            "defaults.frame_padding",
            "Space inside a frame when tiling: 0 to 1000",
        ),
        ("defaults.highlighter_opacity", "0.05 to 1"),
        ("defaults.highlighter_width", "0.5 to 64"),
        ("defaults.mark", "A box, ellipse or underline's color"),
        ("defaults.note", "A note's color"),
        ("defaults.note_size", "A note's text size"),
        ("defaults.route", "An arrow's path"),
        ("defaults.space_gap", "Gap between tiled windows: 0 to 1000"),
        ("defaults.sticky", "A sticky note's color"),
        ("defaults.title_size", "A frame title's text size: 6 to 100"),
        ("defaults.width", "A stroke's width"),
        (
            "output_dir",
            "Folder where a run block's relative file: target starts when its note has no file; empty for $XDG_DATA_HOME/driftly/output, ~ is expanded",
        ),
        (
            "palette",
            "Color names to \"#rrggbb\" or \"#rrggbbaa\"; renames, overrides or adds entries",
        ),
        (
            "scale",
            "Multiplies every font, stroke and handle: 0.25 to 8",
        ),
        (
            "runners",
            "Run block languages to the program and arguments that run the block's script, its path added last; adds to or overrides sh, bash, zsh, fish, python, lua, node, ruby and perl; an empty list turns a language off",
        ),
        ("sizes", "Text size names to 6 to 100"),
        (
            "terminal",
            "The terminal for a linked note's Open terminal here and for run blocks in a terminal; unset hides both",
        ),
        (
            "terminal.cmd",
            "The program, then its arguments; {dir} is the folder it opens in",
        ),
        (
            "terminal.exec",
            "Arguments after cmd that make the terminal run a command, like -e",
        ),
        ("widths", "Stroke width names to 0.5 to 64"),
    ];

    #[test]
    fn lua_types_are_up_to_date() {
        let rendered = lua_types();
        if std::env::var_os("UPDATE_LUA_TYPES").is_some() {
            std::fs::write(TYPES_PATH, &rendered).expect("write driftly/types/whiteboard.lua");
            return;
        }
        let current = std::fs::read_to_string(TYPES_PATH).unwrap_or_default();
        assert!(
            rendered == current,
            "driftly/types/whiteboard.lua is out of date with the whiteboard config.\n\
             Regenerate with:\n    {REGENERATE}"
        );
    }

    fn lua_types() -> String {
        let mut aliases = vec![
            alias(
                "driftly.Color",
                "A palette name or \"#rrggbb\" / \"#rrggbbaa\"",
                PALETTE
                    .iter()
                    .map(|(name, hex)| (name.to_string(), hex.to_string())),
            ),
            alias(
                "driftly.Width",
                "A width name or a number from 0.5 to 64, as text",
                WIDTHS
                    .iter()
                    .map(|(name, px)| (name.to_string(), px.to_string())),
            ),
            alias(
                "driftly.TextSize",
                "A size name or a number from 6 to 100, as text",
                SIZES
                    .iter()
                    .map(|(name, px)| (name.to_string(), px.to_string())),
            ),
        ];
        let mut classes = Vec::new();
        let root = serde_json::to_value(File::default()).unwrap();
        class(
            "driftly.Whiteboard",
            &[],
            root.as_object().unwrap(),
            &mut classes,
            &mut aliases,
        );
        let mut documented: Vec<&str> = DOCS.iter().map(|(key, _)| *key).collect();
        documented.retain(|key| at_path(&root, key).is_none());
        assert!(
            documented.is_empty(),
            "DOCS names fields that do not exist: {documented:?}"
        );
        let mut out = String::from("---@meta\n\n");
        for block in aliases.iter().chain(classes.iter().rev()) {
            out.push_str(block);
            out.push('\n');
        }
        format!("{}\n", out.trim_end())
    }

    fn class(
        name: &str,
        path: &[&str],
        fields: &Map<String, Value>,
        classes: &mut Vec<String>,
        aliases: &mut Vec<String>,
    ) {
        let mut lines = format!("---@class {name}\n");
        for (key, default) in fields {
            let here: Vec<&str> = path.iter().copied().chain([key.as_str()]).collect();
            let dotted = here.join(".");
            let doc = DOCS
                .iter()
                .find(|(k, _)| *k == dotted)
                .unwrap_or_else(|| panic!("whiteboard.{dotted} has no entry in DOCS"))
                .1;
            let (ty, shown) = match default {
                Value::Object(map) if !map.is_empty() => {
                    let nested = format!("{name}{}", pascal(key));
                    class(&nested, &here, map, classes, aliases);
                    (nested, None)
                }
                Value::Object(_) => (map_type(&here), None),
                Value::Array(_) => ("string[]".into(), None),
                Value::Bool(_) => ("boolean".into(), Some(default.to_string())),
                Value::Number(n) if n.is_f64() => ("number".into(), Some(default.to_string())),
                Value::Number(_) => ("integer".into(), Some(default.to_string())),
                Value::String(text) => (
                    string_type(&here, key, text, aliases),
                    Some(default.to_string()),
                ),
                other => panic!("whiteboard.{dotted} has no Lua type for {other}"),
            };
            let doc = match shown {
                Some(shown) => format!("{doc} (default {shown})"),
                None => doc.to_string(),
            };
            lines.push_str(&format!("---@field {key}? {ty} {doc}\n"));
        }
        classes.push(lines);
    }

    fn at_path<'a>(value: &'a Value, dotted: &str) -> Option<&'a Value> {
        dotted
            .split('.')
            .try_fold(value, |value, key| value.get(key))
    }

    fn string_type(path: &[&str], key: &str, default: &str, aliases: &mut Vec<String>) -> String {
        let error = Config::parse(at(path, json!(BOGUS)))
            .err()
            .unwrap_or_default();
        if let Some((_, expected)) = error
            .split_once(&format!("unknown variant `{BOGUS}`"))
            .and_then(|(_, tail)| tail.split_once("expected"))
        {
            let name = format!("driftly.{}", pascal(key));
            let variants = expected.split('`').skip(1).step_by(2).map(|variant| {
                let note = if variant == default {
                    "the default"
                } else {
                    ""
                };
                (variant.to_string(), note.to_string())
            });
            aliases.push(alias(&name, "", variants));
            return name;
        }
        let accepts = |text: &str| Config::parse(at(path, json!(text))).is_ok();
        if accepts("#000000") {
            "driftly.Color".into()
        } else if accepts("100") {
            "driftly.TextSize".into()
        } else if accepts("0.5") {
            "driftly.Width".into()
        } else {
            "string".into()
        }
    }

    fn map_type(path: &[&str]) -> String {
        let value = [
            (json!(8.0), "number"),
            (json!("#000000"), "string"),
            (json!(["x"]), "string[]"),
        ]
        .into_iter()
        .find(|(sample, _)| Config::parse(at(path, json!({ BOGUS: sample }))).is_ok())
        .map(|(_, ty)| ty)
        .unwrap_or_else(|| panic!("whiteboard.{} takes no known value", path.join(".")));
        format!("table<string, {value}>")
    }

    fn at(path: &[&str], value: Value) -> Value {
        path.iter()
            .rev()
            .fold(value, |inner, key| json!({ *key: inner }))
    }

    fn alias(name: &str, open: &str, choices: impl Iterator<Item = (String, String)>) -> String {
        let mut out = format!("---@alias {name}\n");
        for (choice, note) in choices {
            out.push_str(&format!("---| '\"{choice}\"'"));
            if !note.is_empty() {
                out.push_str(&format!(" # {note}"));
            }
            out.push('\n');
        }
        if !open.is_empty() {
            out.push_str(&format!("---| string # {open}\n"));
        }
        out
    }

    fn pascal(name: &str) -> String {
        name.split('_')
            .map(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn file_notes_wrap_and_cap_by_default_and_zero_turns_either_off() {
        let config = Config::builtin();
        assert_eq!(config.file_note_fit(), (Some(560.0), Some(700.0)));
        let config = Config::parse(json!({
            "defaults": { "file_note_wrap": 0, "file_note_max_height": 480 },
        }))
        .unwrap();
        assert_eq!(config.file_note_fit(), (None, Some(480.0)));
        let error = Config::parse(json!({ "defaults": { "file_note_wrap": 20 } })).unwrap_err();
        assert!(error.contains("file_note_wrap"), "{error}");
    }

    #[test]
    fn the_terminal_setting_takes_cmd_and_exec() {
        assert_eq!(Config::builtin().terminal, None);
        let config = Config::parse(json!({
            "terminal": { "cmd": ["ghostty", "--working-directory={dir}"], "exec": ["-e"] },
        }))
        .unwrap();
        assert_eq!(
            config.terminal,
            Some(Terminal {
                cmd: vec!["ghostty".into(), "--working-directory={dir}".into()],
                exec: vec!["-e".into()],
            })
        );
        let only_cmd = Config::parse(json!({ "terminal": { "cmd": ["foot"] } })).unwrap();
        assert_eq!(
            only_cmd.terminal.map(|terminal| terminal.exec),
            Some(Vec::new())
        );
        for bad in [
            json!({ "terminal": ["ghostty", "--working-directory={dir}"] }),
            json!({ "terminal": { "cmd": [""] } }),
            json!({ "terminal": { "exec": ["-e"] } }),
            json!({ "terminal": { "cmd": ["foot"], "args": [] } }),
        ] {
            assert!(Config::parse(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn runners_are_keyed_by_lowercase_language_and_the_output_folder_expands() {
        let config = Config::parse(json!({
            "runners": { "Python": ["uv", "run"], "sh": [] },
            "output_dir": "~/runs",
        }))
        .unwrap();
        assert_eq!(
            config.runners,
            BTreeMap::from([
                (
                    "python".to_string(),
                    vec!["uv".to_string(), "run".to_string()]
                ),
                ("sh".to_string(), Vec::new()),
            ])
        );
        assert_eq!(
            config.output_dir,
            PathBuf::from(crate::paths::expand("~/runs").unwrap())
        );
        assert_eq!(Config::builtin().output_dir, crate::paths::output_dir());
        assert!(Config::parse(json!({ "runners": { "py": [" "] } })).is_err());
        assert!(Config::parse(json!({ "output_dir": "relative/runs" })).is_err());
    }

    #[test]
    fn the_built_in_config_has_nine_keyed_colors_and_gray() {
        let config = Config::parse(json!({})).unwrap();
        assert_eq!(config.palette.len(), 10);
        assert_eq!(config.color("blue").unwrap(), Color([10, 132, 255, 255]));
        assert_eq!(config.color("#11223380").unwrap(), Color([17, 34, 51, 128]));
        assert!(config.color("mauve").unwrap_err().contains("yellow"));
        assert_eq!(config.width("xl").unwrap(), 10.0);
        assert_eq!(config.width("7.5").unwrap(), 7.5);
        assert!(config.width("900").is_err());
    }

    #[test]
    fn a_config_can_add_colors_and_change_defaults() {
        let config = Config::parse(json!({
            "scale": 1.5,
            "code_theme": "solarized_light",
            "palette": { "mauve": "#40c8e0", "yellow": "#ffee00" },
            "defaults": { "mark": "mauve" },
        }))
        .unwrap();
        assert_eq!(config.scale, 1.5);
        assert_eq!(config.code_theme, CodeTheme::SolarizedLight);
        assert_eq!(config.color("mauve").unwrap(), Color([64, 200, 224, 255]));
        assert_eq!(config.color("yellow").unwrap(), Color([255, 238, 0, 255]));
        assert_eq!(config.defaults.mark, "mauve");
    }

    #[test]
    fn mistakes_are_named() {
        assert!(
            Config::parse(json!({ "scal": 2 }))
                .unwrap_err()
                .contains("scal")
        );
        assert!(
            Config::parse(json!({ "palette": { "x": "nope" } }))
                .unwrap_err()
                .contains("palette.x")
        );
        assert!(
            Config::parse(json!({ "defaults": { "mark": "mauve" } }))
                .unwrap_err()
                .contains("defaults.mark")
        );
        let theme = Config::parse(json!({ "code_theme": "no_such_theme" })).unwrap_err();
        assert!(
            theme.contains("code_theme") && theme.contains("ocean_dark"),
            "{theme}"
        );
        assert!(
            Config::parse(json!({ "scale": 40 }))
                .unwrap_err()
                .contains("scale")
        );
    }
}
