use std::collections::BTreeMap;

use driftly_core::model::{Color, Route};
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
        }
    }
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
        let config = Self {
            scale: file.scale,
            code_theme: file.code_theme,
            palette,
            widths,
            sizes,
            defaults: file.defaults,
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
        Ok(config)
    }

    pub fn load() -> (Self, Option<String>) {
        let builtin = || Self::parse(Value::Object(Default::default())).expect("built-in config");
        match driftly_config::load(&driftly_config::default_path()) {
            Err(driftly_config::Error::Missing) => (builtin(), None),
            Err(driftly_config::Error::Invalid { message, .. }) => (builtin(), Some(message)),
            Ok(loaded) => match Self::parse(loaded.whiteboard()) {
                Ok(config) => (config, None),
                Err(e) => {
                    let site = loaded.site_of("whiteboard").unwrap_or("config");
                    (builtin(), Some(format!("{site}: whiteboard.{e}")))
                }
            },
        }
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
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    const TYPES: &str = include_str!("../../../types/dl.lua");

    fn annotated(tag: &str, prefix: &str) -> Vec<&'static str> {
        TYPES
            .lines()
            .skip_while(|line| *line != tag)
            .skip(1)
            .map_while(|line| line.strip_prefix(prefix))
            .collect()
    }

    fn fields(class: &str) -> Vec<String> {
        let mut names: Vec<String> = annotated(&format!("---@class {class}"), "---@field ")
            .into_iter()
            .filter_map(|field| field.split_whitespace().next())
            .map(|name| name.trim_end_matches('?').to_string())
            .collect();
        names.sort();
        names
    }

    fn literals(alias: &str) -> Vec<String> {
        let mut names: Vec<String> = annotated(&format!("---@alias {alias}"), "---| '\"")
            .into_iter()
            .filter_map(|literal| literal.split('"').next())
            .map(str::to_string)
            .collect();
        names.sort();
        names
    }

    fn keys(value: impl Serialize) -> Vec<String> {
        let mut names: Vec<String> = serde_json::to_value(value)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    fn variants<T: DeserializeOwned>() -> Vec<String> {
        let error = serde_json::from_value::<T>(json!(""))
            .err()
            .unwrap()
            .to_string();
        let (_, expected) = error.split_once("expected").unwrap();
        let mut names: Vec<String> = expected
            .split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_lua_types_name_every_whiteboard_option_and_choice() {
        assert_eq!(fields("driftly.Whiteboard"), keys(File::default()));
        assert_eq!(
            fields("driftly.WhiteboardDefaults"),
            keys(Defaults::default())
        );
        assert_eq!(literals("driftly.CodeTheme"), variants::<CodeTheme>());
        assert_eq!(literals("driftly.Route"), variants::<Route>());
        assert!(variants::<CodeTheme>().len() > 1);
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
        let theme = Config::parse(json!({ "code_theme": "dracula" })).unwrap_err();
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
