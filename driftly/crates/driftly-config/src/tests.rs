use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Error, Loaded, defaults, load};

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("driftly-config-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(tag: &str, text: &str) -> Result<Loaded, Error> {
    let dir = Dir::new(tag);
    load(&dir.write("driftly.lua", text))
}

fn over_defaults(own: Value) -> Value {
    let mut config = defaults().unwrap().compositor();
    layer(&mut config, own);
    config
}

fn layer(into: &mut Value, from: Value) {
    match (into, from) {
        (Value::Object(into), Value::Object(from)) => {
            for (key, value) in from {
                layer(into.entry(key).or_insert(Value::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

fn message(result: Result<Loaded, Error>) -> String {
    match result {
        Err(Error::Invalid { message, .. }) => message,
        other => panic!("expected an invalid config, got {other:?}"),
    }
}

#[test]
fn binds_become_driftwm_binding_tables() {
    let loaded = run(
        "binds",
        r#"
        local mainMod = "SUPER"
        dl.bind(mainMod .. " + Return", dl.dsp.exec("ghostty"), { description = "Terminal" })
        dl.bind(mainMod .. " + SHIFT + Q", dl.dsp.close_window())
        dl.bind("ALT + mouse:Left", dl.dsp.move_window(), { on = "window" })
        dl.gesture({ fingers = 3, direction = "swipe", mods = "ALT", on = "canvas", action = dl.dsp.pan_viewport() })
        dl.gesture({ touch = true, fingers = 3, direction = "tap", action = dl.dsp.center_window() })
        dl.unbind("SUPER + D")
        "#,
    )
    .unwrap();
    assert_eq!(
        loaded.compositor(),
        over_defaults(json!({
            "keybindings": {
                "super+Return": "exec ghostty",
                "super+shift+q": "close-window",
                "super+d": "none",
            },
            "mouse": { "on-window": { "alt+left": "move-window" } },
            "gestures": { "on-canvas": { "alt+3-finger-swipe": "pan-viewport" } },
            "touch": { "anywhere": { "3-finger-tap": "center-window" } },
        }))
    );
    let terminal = loaded
        .binds
        .iter()
        .find(|bind| bind.trigger == "super+Return")
        .unwrap();
    assert_eq!(terminal.description.as_deref(), Some("Terminal"));
    assert!(terminal.site.ends_with("driftly.lua:3"));
}

#[test]
fn a_key_bound_twice_names_both_lines() {
    let text = message(run(
        "twice",
        "dl.bind(\"MOD + q\", dl.dsp.close_window())\ndl.bind(\"SUPER + Q\", dl.dsp.quit())\n",
    ));
    assert!(
        text.contains("driftly.lua:2: super+q is already bound"),
        "{text}"
    );
    assert!(text.contains("driftly.lua:1"), "{text}");
}

#[test]
fn unbind_frees_a_key_for_a_new_bind() {
    let loaded = run(
        "rebind",
        "dl.bind(\"SUPER + q\", dl.dsp.close_window())\ndl.unbind(\"SUPER + q\")\ndl.bind(\"SUPER + q\", dl.dsp.quit())\n",
    )
    .unwrap();
    assert_eq!(
        loaded.compositor(),
        over_defaults(json!({ "keybindings": { "super+q": "quit" } }))
    );
}

#[test]
fn lists_have_their_own_functions() {
    let text = message(run("reserved", "dl.config({ autostart = { \"mako\" } })\n"));
    assert!(text.contains("dl.on(\"driftly.start\""), "{text}");
    let text = message(run(
        "reserved-mouse",
        "dl.config({ mouse = { [\"on-window\"] = {} } })\n",
    ));
    assert!(
        text.contains("mouse.on-window is set with dl.bind"),
        "{text}"
    );
}

#[test]
fn startup_programs_come_from_the_start_event() {
    let loaded = run(
        "start",
        "dl.on(\"driftly.start\", function()\n  dl.exec_cmd(\"mako\")\n  dl.exec_cmd(\"waybar\")\nend)\n",
    )
    .unwrap();
    assert_eq!(
        loaded.compositor(),
        over_defaults(json!({ "autostart": ["mako", "waybar"] }))
    );
    let text = message(run("start-outside", "dl.exec_cmd(\"mako\")\n"));
    assert!(text.contains("driftly.lua:1"), "{text}");
}

#[test]
fn settings_monitors_rules_and_env_merge_into_the_config() {
    let loaded = run(
        "settings",
        r#"
        dl.config({ input = { keyboard = { repeat_rate = 25 } }, navigation = { bookmarks = {} } })
        dl.config({ input = { keyboard = { repeat_delay = 600 } }, whiteboard = { scale = 2 } })
        dl.env("QT_QPA_PLATFORMTHEME", "kde")
        dl.monitor({ output = "DP-2", mode = "max", position = "0x2160" })
        dl.monitor({ output = "*", scale = 1.5, position = "auto" })
        dl.window_rule({ name = "bar", match = { class = "rofi" }, blur = true })
        "#,
    )
    .unwrap();
    assert_eq!(
        loaded.compositor(),
        over_defaults(json!({
            "input": { "keyboard": { "repeat_rate": 25, "repeat_delay": 600 } },
            "navigation": { "bookmarks": {} },
            "env": { "QT_QPA_PLATFORMTHEME": "kde" },
            "outputs": [
                { "name": "DP-2", "mode": "max", "position": [0, 2160] },
                { "name": "*", "scale": 1.5, "position": "auto" },
            ],
            "window_rules": [{ "app_id": "rofi", "blur": true }],
        }))
    );
    assert_eq!(loaded.whiteboard(), json!({ "scale": 2 }));
    assert!(
        loaded
            .site_of("window_rules[0].blurr")
            .unwrap()
            .ends_with("driftly.lua:7")
    );
    assert!(
        loaded
            .site_of("input.keyboard.repeat_delay")
            .unwrap()
            .ends_with("driftly.lua:3")
    );
}

#[test]
fn required_files_are_tracked_and_report_their_own_lines() {
    let dir = Dir::new("require");
    dir.write(
        "hosts/desk.lua",
        "\ndl.bind(\"SUPER + q\", dl.dsp.quit())\n",
    );
    let main = dir.write(
        "driftly.lua",
        "dl.bind(\"SUPER + q\", dl.dsp.close_window())\nrequire(\"hosts.desk\")\n",
    );
    match load(&main) {
        Err(Error::Invalid { message, files }) => {
            assert!(message.contains("hosts/desk.lua:2"), "{message}");
            assert_eq!(files, vec![main.clone(), dir.0.join("hosts/desk.lua")]);
        }
        other => panic!("expected a clash, got {other:?}"),
    }
}

#[test]
fn a_required_file_that_does_not_compile_is_still_watched() {
    let dir = Dir::new("broken-require");
    let broken = dir.write("hosts/desk.lua", "dl.bind(\"SUPER + q\" dl.dsp.quit())\n");
    let main = dir.write("driftly.lua", "require(\"hosts.desk\")\n");
    match load(&main) {
        Err(Error::Invalid { message, files }) => {
            assert!(message.contains("desk.lua:1"), "{message}");
            assert_eq!(files, vec![main, broken]);
        }
        other => panic!("expected a syntax error, got {other:?}"),
    }
}

#[test]
fn the_whiteboard_module_starts_the_daemon_and_binds_its_keys() {
    let loaded = run(
        "whiteboard",
        "require(\"driftly.whiteboard\")\nrequire(\"driftly.frames\")\n",
    )
    .unwrap();
    let config = loaded.compositor();
    assert_eq!(config["autostart"], json!(["driftly daemon"]));
    assert_eq!(
        config["keybindings"]["mod+alt+n"],
        json!("spawn driftly --notify note")
    );
    assert_eq!(
        config["keybindings"]["mod+alt+space"],
        json!("spawn driftly --notify mode toggle")
    );
    let whiteboard: Vec<&str> = loaded
        .binds
        .iter()
        .filter(|b| b.site.starts_with("driftly.whiteboard"))
        .map(|b| b.trigger.as_str())
        .collect();
    assert_eq!(
        whiteboard,
        ["mod+alt+space", "mod+alt+n", "mod+alt+shift+n", "mod+alt+f"],
        "everything else is a key of the whiteboard mode"
    );
    assert_eq!(
        config["keybindings"]["mod+1"],
        json!("spawn driftly --notify frame go 1")
    );
    assert_eq!(
        config["keybindings"]["mod+ctrl+space"],
        json!("spawn driftly --notify menu frames")
    );
    assert!(loaded.binds.iter().all(|b| b.site.starts_with("driftly.")));
}

#[test]
fn a_missing_file_is_not_an_error() {
    assert!(matches!(
        load(&std::env::temp_dir().join("driftly-config-none/driftly.lua")),
        Err(Error::Missing)
    ));
}

#[test]
fn an_empty_config_moves_the_window_mouse_buttons_from_alt_to_super_alt() {
    let loaded = run("defaults", "").unwrap();
    assert_eq!(
        loaded.compositor(),
        json!({
            "mouse": { "on-window": {
                "alt+left": "none",
                "alt+shift+left": "none",
                "alt+right": "none",
                "alt+shift+right": "none",
                "alt+middle": "none",
                "alt+shift+middle": "none",
                "super+alt+left": "move-window",
                "super+alt+shift+left": "move-snapped-windows",
                "super+alt+right": "resize-window-snapped",
                "super+alt+shift+right": "resize-window",
                "super+alt+middle": "maximize-window-snapped",
                "super+alt+shift+middle": "maximize-window",
            } },
        })
    );
    assert!(
        loaded
            .binds
            .iter()
            .all(|bind| bind.site.starts_with("driftly.defaults:"))
    );
    assert_eq!(loaded.compositor(), defaults().unwrap().compositor());
}

#[test]
fn a_bind_over_a_default_replaces_it_without_an_unbind() {
    let loaded = run(
        "over-default",
        r#"
        dl.bind("MOD + ALT + mouse:left", dl.dsp.resize_window(), { on = "window" })
        dl.bind("ALT + mouse:left", dl.dsp.move_window(), { on = "window" })
        "#,
    )
    .unwrap();
    let on_window = &loaded.compositor()["mouse"]["on-window"];
    assert_eq!(on_window["mod+alt+left"], json!("resize-window"));
    assert_eq!(on_window["alt+left"], json!("move-window"));
    assert_eq!(
        on_window.get("super+alt+left"),
        None,
        "the default this bind replaced is gone, under either spelling of the key"
    );
    assert_eq!(on_window["super+alt+right"], json!("resize-window-snapped"));
}

#[test]
fn a_second_bind_over_a_replaced_default_names_both_lines() {
    let text = message(run(
        "over-default-twice",
        "dl.bind(\"SUPER + ALT + mouse:left\", dl.dsp.resize_window(), { on = \"window\" })\ndl.bind(\"SUPER + ALT + mouse:left\", dl.dsp.move_window(), { on = \"window\" })\n",
    ));
    assert!(
        text.contains("driftly.lua:2: super+alt+left is already bound"),
        "{text}"
    );
    assert!(text.contains("driftly.lua:1"), "{text}");
}

#[test]
fn disabling_the_default_mouse_bindings_drops_the_defaults_of_driftly_too() {
    let loaded = run(
        "disabled",
        r#"
        dl.config({ bindings = { disable_defaults = { "mouse" } } })
        dl.bind("CTRL + mouse:left", dl.dsp.move_window(), { on = "window" })
        "#,
    )
    .unwrap();
    assert_eq!(
        loaded.compositor(),
        json!({
            "bindings": { "disable_defaults": ["mouse"] },
            "mouse": { "on-window": { "ctrl+left": "move-window" } },
        })
    );
}
