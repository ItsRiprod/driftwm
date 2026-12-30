use std::cell::RefCell;
use std::path::{Path, PathBuf};

use driftly_config::{Bind, Error, Loaded};

use crate::canvas::ZOOM_MAX_LIMIT;

use super::toml::ConfigFile;
use super::{
    ModKey, parse_action, parse_gesture_binding, parse_gesture_config_entry, parse_key_combo,
    parse_mouse_action, parse_mouse_binding, parse_tap_combo, parse_touch_config_entry,
    parse_touch_trigger,
};

thread_local! {
    static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

pub fn default_path() -> PathBuf {
    driftly_config::default_path()
}

pub fn files() -> Vec<PathBuf> {
    FILES.with_borrow(Vec::clone)
}

pub(super) fn load(path: &Path) -> Result<Option<ConfigFile>, String> {
    let loaded = match driftly_config::load(path) {
        Ok(loaded) => loaded,
        Err(Error::Missing) => {
            remember(vec![path.to_owned()]);
            return Ok(None);
        }
        Err(Error::Invalid { message, files }) => {
            remember(files);
            return Err(message);
        }
    };
    remember(loaded.files.clone());
    compositor(&loaded).map(Some)
}

/// The config for a session whose `driftly.lua` is missing or broken.
pub(super) fn defaults() -> ConfigFile {
    driftly_config::defaults()
        .ok()
        .and_then(|loaded| compositor(&loaded).ok())
        .unwrap_or_default()
}

fn compositor(loaded: &Loaded) -> Result<ConfigFile, String> {
    let mod_key = match loaded.mod_key() {
        "alt" => ModKey::Alt,
        "mod3" => ModKey::Mod3,
        _ => ModKey::Super,
    };
    for bind in &loaded.binds {
        validate(bind, mod_key).map_err(|e| format!("{}: {}: {e}", bind.site, bind.trigger))?;
    }
    let mut config: ConfigFile =
        serde_path_to_error::deserialize(loaded.compositor()).map_err(|e| describe(loaded, e))?;
    config.zoom.max.get_or_insert(ZOOM_MAX_LIMIT);
    Ok(config)
}

fn remember(files: Vec<PathBuf>) {
    FILES.set(files);
}

fn describe(loaded: &Loaded, error: serde_path_to_error::Error<serde_json::Error>) -> String {
    let path = error.path().to_string();
    match loaded.site_of(&path) {
        Some(site) => format!("{site}: {path}: {}", error.inner()),
        None => format!("{path}: {}", error.inner()),
    }
}

fn validate(bind: &Bind, mod_key: ModKey) -> Result<(), String> {
    let unbind = bind.action == "none";
    match bind.section.as_str() {
        "keybindings" => {
            match parse_tap_combo(&bind.trigger, mod_key) {
                Some(tap) => tap.map(drop)?,
                None => parse_key_combo(&bind.trigger, mod_key).map(drop)?,
            }
            if !unbind {
                parse_action(&bind.action)?;
            }
        }
        "mouse" => {
            parse_mouse_binding(&bind.trigger, mod_key)?;
            if !unbind {
                parse_mouse_action(&bind.action)?;
            }
        }
        "gestures" => {
            let binding = parse_gesture_binding(&bind.trigger, mod_key)?;
            if !unbind {
                parse_gesture_config_entry(&binding.trigger, &bind.action)?;
            }
        }
        "touch" => {
            let trigger = parse_touch_trigger(&bind.trigger)?;
            if !unbind {
                parse_touch_config_entry(&trigger, &bind.action)?;
            }
        }
        other => return Err(format!("unknown binding section {other}")),
    }
    Ok(())
}
