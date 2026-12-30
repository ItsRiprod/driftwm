use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mlua::{Lua, LuaSerdeExt, Table};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const PRELUDE: &str = include_str!("prelude.lua");
const PRELUDE_NAME: &str = "=driftly";
const DEFAULTS: &str = include_str!("../lua/defaults.lua");
const DEFAULTS_NAME: &str = "=driftly.defaults";
const MODULES: [(&str, &str); 2] = [
    ("driftly.whiteboard", include_str!("../lua/whiteboard.lua")),
    ("driftly.frames", include_str!("../lua/frames.lua")),
];
const WHITEBOARD: &str = "whiteboard";
const MODIFIERS: [&str; 7] = ["mod", "super", "logo", "alt", "ctrl", "control", "shift"];

#[derive(Debug, Clone, Serialize)]
pub struct Bind {
    pub section: String,
    pub context: Option<String>,
    pub trigger: String,
    pub action: String,
    pub description: Option<String>,
    pub site: String,
}

#[derive(Debug)]
pub struct Loaded {
    pub binds: Vec<Bind>,
    pub files: Vec<PathBuf>,
    settings: Map<String, Value>,
    sites: HashMap<String, String>,
    defaults: usize,
}

#[derive(Debug)]
pub enum Error {
    Missing,
    Invalid {
        message: String,
        files: Vec<PathBuf>,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Missing => f.write_str("driftly.lua does not exist"),
            Error::Invalid { message, .. } => f.write_str(message),
        }
    }
}

#[derive(Deserialize)]
struct Op {
    kind: String,
    section: String,
    context: Option<String>,
    trigger: String,
    action: Option<String>,
    description: Option<String>,
    site: String,
}

pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("DRIFTLY_CONFIG").filter(|p| !p.is_empty()) {
        return PathBuf::from(expand_home(&path.to_string_lossy()));
    }
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"));
    config_home.join("driftly").join("driftly.lua")
}

pub fn load(path: &Path) -> Result<Loaded, Error> {
    match std::fs::read(path) {
        Ok(source) => run(path, &source),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::Missing),
        Err(e) => Err(Error::Invalid {
            message: format!("{}: {e}", pretty(&path.to_string_lossy())),
            files: vec![path.to_owned()],
        }),
    }
}

/// What a `driftly.lua` with nothing in it gives: driftly's own defaults.
pub fn defaults() -> Result<Loaded, Error> {
    run(&default_path(), b"")
}

fn run(path: &Path, source: &[u8]) -> Result<Loaded, Error> {
    let lua = Lua::new();
    let state = match lua.create_table() {
        Ok(state) => state,
        Err(e) => return Err(invalid(e, vec![path.to_owned()])),
    };
    match evaluate(&lua, &state, path, source).and_then(|()| collect(&lua, &state)) {
        Ok(loaded) => loaded.resolve(),
        Err(e) => Err(invalid(e, files(&state, path))),
    }
}

fn evaluate(lua: &Lua, state: &Table, path: &Path, source: &[u8]) -> mlua::Result<()> {
    for name in [
        "settings",
        "ops",
        "files",
        "autostart",
        "env",
        "outputs",
        "rules",
        "sites",
    ] {
        state.set(name, lua.create_table()?)?;
    }
    state.get::<Table>("files")?.push(path.to_string_lossy())?;
    let package: Table = lua.globals().get("package")?;
    let dir = path.parent().unwrap_or(Path::new("."));
    package.set(
        "path",
        format!("{0}/?.lua;{0}/?/init.lua", dir.to_string_lossy()),
    )?;
    let preload: Table = package.get("preload")?;
    for (name, module) in MODULES {
        preload.set(
            name,
            lua.load(module)
                .set_name(format!("={name}"))
                .into_function()?,
        )?;
    }
    let site = lua.create_function(|lua, ()| Ok(site(lua)))?;
    lua.load(PRELUDE)
        .set_name(PRELUDE_NAME)
        .call::<()>((site, state.clone()))?;
    lua.load(DEFAULTS).set_name(DEFAULTS_NAME).exec()?;
    state.set("defaults", state.get::<Table>("ops")?.raw_len())?;
    lua.load(source)
        .set_name(format!("@{}", path.to_string_lossy()))
        .exec()
}

fn collect(lua: &Lua, state: &Table) -> mlua::Result<Loaded> {
    let mut settings: Map<String, Value> = lua.from_value(state.get("settings")?)?;
    let autostart: Vec<String> = lua.from_value(state.get("autostart")?)?;
    let env: Map<String, Value> = lua.from_value(state.get("env")?)?;
    let outputs: Vec<Value> = lua.from_value(state.get("outputs")?)?;
    let rules: Vec<Value> = lua.from_value(state.get("rules")?)?;
    for (key, value, present) in [
        (
            "autostart",
            Value::from(autostart.clone()),
            !autostart.is_empty(),
        ),
        ("env", Value::Object(env.clone()), !env.is_empty()),
        (
            "outputs",
            Value::Array(outputs.clone()),
            !outputs.is_empty(),
        ),
        (
            "window_rules",
            Value::Array(rules.clone()),
            !rules.is_empty(),
        ),
    ] {
        if present {
            settings.insert(key.to_string(), value);
        }
    }
    let ops: Vec<Op> = lua.from_value(state.get("ops")?)?;
    let sites: HashMap<String, String> = lua.from_value(state.get("sites")?)?;
    let mut files: Vec<PathBuf> = Vec::new();
    for file in state.get::<Vec<String>>("files")? {
        let file = PathBuf::from(file);
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(Loaded {
        binds: ops.into_iter().map(Bind::from).collect(),
        files,
        settings,
        sites,
        defaults: state.get("defaults")?,
    })
}

fn files(state: &Table, path: &Path) -> Vec<PathBuf> {
    state
        .get::<Vec<String>>("files")
        .map(|files| files.into_iter().map(PathBuf::from).collect())
        .unwrap_or_else(|_| vec![path.to_owned()])
}

impl From<Op> for Bind {
    fn from(op: Op) -> Self {
        Bind {
            section: op.section,
            context: op.context,
            trigger: op.trigger,
            action: if op.kind == "unbind" {
                "none".to_string()
            } else {
                op.action.unwrap_or_default()
            },
            description: op.description,
            site: op.site,
        }
    }
}

impl Loaded {
    pub fn mod_key(&self) -> &str {
        self.setting("mod_key")
            .and_then(Value::as_str)
            .unwrap_or("super")
    }

    pub fn setting(&self, path: &str) -> Option<&Value> {
        let mut keys = path.split('.');
        let first = self.settings.get(keys.next()?)?;
        keys.try_fold(first, |value, key| value.get(key))
    }

    pub fn compositor(&self) -> Value {
        let mut settings = self.settings.clone();
        settings.remove(WHITEBOARD);
        for bind in &self.binds {
            let mut table = &mut settings;
            for key in std::iter::once(bind.section.as_str()).chain(bind.context.as_deref()) {
                let entry = table
                    .entry(key.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if !entry.is_object() {
                    *entry = Value::Object(Map::new());
                }
                table = entry.as_object_mut().expect("binding table");
            }
            table.insert(bind.trigger.clone(), Value::String(bind.action.clone()));
        }
        Value::Object(settings)
    }

    pub fn whiteboard(&self) -> Value {
        self.settings
            .get(WHITEBOARD)
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()))
    }

    pub fn site_of(&self, path: &str) -> Option<&str> {
        let mut path = path;
        loop {
            if let Some(site) = self.sites.get(path) {
                return Some(site);
            }
            path = &path[..path.rfind(['.', '['])?];
        }
    }

    fn resolve(mut self) -> Result<Loaded, Error> {
        let mod_key = self.mod_key().to_string();
        let disabled: Vec<String> = self
            .setting("bindings.disable_defaults")
            .and_then(|kinds| serde_json::from_value(kinds.clone()).ok())
            .unwrap_or_default();
        let mut binds: Vec<Bind> = Vec::new();
        let mut defaults: Vec<bool> = Vec::new();
        let mut slots: HashMap<String, usize> = HashMap::new();
        for (index, bind) in std::mem::take(&mut self.binds).into_iter().enumerate() {
            let default = index < self.defaults;
            if default && disabled.iter().any(|kind| kind == kind_of(&bind.section)) {
                continue;
            }
            let slot = format!(
                "{}|{}|{}",
                bind.section,
                bind.context.as_deref().unwrap_or(""),
                canonical(&bind.trigger, &mod_key)
            );
            match slots.get(&slot) {
                Some(&index)
                    if !defaults[index]
                        && bind.action != "none"
                        && binds[index].action != "none" =>
                {
                    return Err(Error::Invalid {
                        message: format!(
                            "{}: {} is already bound at {}; dl.unbind it first",
                            bind.site, bind.trigger, binds[index].site
                        ),
                        files: self.files,
                    });
                }
                Some(&index) => {
                    binds[index] = bind;
                    defaults[index] = default;
                }
                None => {
                    slots.insert(slot, binds.len());
                    binds.push(bind);
                    defaults.push(default);
                }
            }
        }
        self.binds = binds;
        Ok(self)
    }
}

/// The name `bindings.disable_defaults` has for a binding section.
fn kind_of(section: &str) -> &str {
    match section {
        "keybindings" => "keys",
        other => other,
    }
}

fn canonical(trigger: &str, mod_key: &str) -> String {
    let mut parts: Vec<String> = trigger
        .split('+')
        .map(|part| match part.trim().to_lowercase().as_str() {
            "mod" => mod_key.to_string(),
            "logo" => "super".to_string(),
            "control" => "ctrl".to_string(),
            other => other.to_string(),
        })
        .collect();
    let key = match parts.last() {
        Some(last) if !MODIFIERS.contains(&last.as_str()) => parts.pop(),
        _ => None,
    };
    parts.sort();
    parts.dedup();
    parts.extend(key);
    parts.join("+")
}

fn site(lua: &Lua) -> String {
    let mut level = 0;
    while let Some((source, line)) = lua.inspect_stack(level, |debug| {
        (
            debug.source().source.map(|s| s.into_owned()),
            debug.current_line(),
        )
    }) {
        level += 1;
        if let (Some(source), Some(line)) = (source, line)
            && source != PRELUDE_NAME
        {
            let name = source
                .strip_prefix('@')
                .or_else(|| source.strip_prefix('='))
                .unwrap_or(&source);
            return format!("{}:{line}", pretty(name));
        }
    }
    "config".to_string()
}

fn invalid(error: mlua::Error, files: Vec<PathBuf>) -> Error {
    Error::Invalid {
        message: pretty(&message(&error)),
        files,
    }
}

fn message(error: &mlua::Error) -> String {
    let text = match error {
        mlua::Error::CallbackError { cause, .. } => return message(cause),
        mlua::Error::SyntaxError { message, .. } | mlua::Error::RuntimeError(message) => {
            message.clone()
        }
        mlua::Error::WithContext { cause, .. } => return message(cause),
        other => other.to_string(),
    };
    text.split("\nstack traceback:")
        .next()
        .unwrap_or_default()
        .to_string()
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn expand_home(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest).to_string_lossy().into_owned(),
        None => path.to_string(),
    }
}

fn pretty(text: &str) -> String {
    let home = home();
    let home = home.to_string_lossy();
    if home.is_empty() {
        return text.to_string();
    }
    text.replace(&format!("{home}/"), "~/")
}

#[cfg(test)]
mod tests;
