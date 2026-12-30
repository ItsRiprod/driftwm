use std::ffi::OsString;
use std::path::{Path, PathBuf};

use driftly_core::program::{installed, programs};
use serde_json::Value;

use crate::compositor::Compositor;

const PACKAGES: [(&str, &str); 32] = [
    ("alacritty", "alacritty"),
    ("brightnessctl", "brightnessctl"),
    ("cliphist", "cliphist"),
    ("ffmpeg", "ffmpeg"),
    ("ffprobe", "ffmpeg"),
    ("foot", "foot"),
    ("fuzzel", "fuzzel"),
    ("grim", "grim"),
    ("hypridle", "hypridle"),
    ("hyprlock", "hyprlock"),
    ("hyprpicker", "hyprpicker"),
    ("jq", "jq"),
    ("kitty", "kitty"),
    ("loginctl", "systemd"),
    ("mako", "mako"),
    ("makoctl", "mako"),
    ("mpv", "mpv"),
    ("networkmanager_dmenu", "networkmanager-dmenu"),
    ("notify-send", "libnotify"),
    ("pkill", "procps-ng"),
    ("playerctl", "playerctl"),
    ("rofi", "rofi"),
    ("satty", "satty"),
    ("slurp", "slurp"),
    ("swayosd-client", "swayosd"),
    ("waybar", "waybar"),
    ("wf-recorder", "wf-recorder"),
    ("wl-copy", "wl-clipboard"),
    ("wl-paste", "wl-clipboard"),
    ("wpctl", "wireplumber"),
    ("xdg-open", "xdg-utils"),
    ("xwayland-satellite", "xwayland-satellite"),
];

const NEEDS: [(&str, &[&str]); 3] = [
    (
        "driftly-capture",
        &["grim", "slurp", "satty", "wf-recorder", "wl-copy", "jq"],
    ),
    ("driftly-clipboard", &["cliphist", "rofi", "wl-copy"]),
    ("driftly-power", &["rofi"]),
];

const POLKIT_AGENTS: [&str; 6] = [
    "/usr/lib/systemd/user/hyprpolkitagent.service",
    "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1",
    "/usr/lib/polkit-kde-authentication-agent-1",
    "/usr/lib/mate-polkit/polkit-mate-authentication-agent-1",
    "/usr/bin/lxqt-policykit-agent",
    "/usr/bin/lxpolkit",
];

const LOCK_LOOK: &str = "open the welcome note 4-look and click its lock button";

const PREFIXES: [&str; 3] = ["exec ", "spawn ", "spawn-locked "];

#[derive(Debug, PartialEq)]
pub struct Problem {
    pub what: String,
    pub fix: String,
}

pub struct System {
    pub root: PathBuf,
    pub path: OsString,
    pub config_home: PathBuf,
    pub helpers: PathBuf,
}

impl System {
    fn has(&self, path: &str) -> bool {
        self.root.join(path.trim_start_matches('/')).exists()
    }

    fn has_program(&self, name: &str) -> bool {
        installed(name, &self.path)
    }

    fn polkit_agent(&self) -> bool {
        POLKIT_AGENTS.iter().any(|agent| self.has(agent))
            || std::fs::read_dir(self.root.join("proc"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok())
                .map(|command| String::from_utf8_lossy(&command).to_lowercase())
                .any(|command| {
                    command.contains("polkit")
                        && (command.contains("agent") || command.contains("policykit"))
                })
    }

    fn lock_problem(&self) -> Option<(&'static str, String)> {
        if !self.has_program("hypridle") {
            return Some((
                "hypridle, which turns lock-session into the lock screen, is not installed",
                format!("{}, then {LOCK_LOOK}", install("hyprlock hypridle")),
            ));
        }
        if !self.has_program("hyprlock") {
            return Some((
                "hyprlock, the lock screen hypridle starts, is not installed",
                install("hyprlock"),
            ));
        }
        let configured = self.config_home.join("hypr/hypridle.conf").exists()
            || self.has("/etc/xdg/hypr/hypridle.conf");
        (!configured).then(|| ("hypridle has no config", LOCK_LOOK.to_string()))
    }

    fn notifications(&self) -> bool {
        let services = self.root.join("usr/share/dbus-1/services");
        std::fs::read_dir(services)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .any(|text| {
                text.lines()
                    .any(|line| line.trim() == "Name=org.freedesktop.Notifications")
            })
    }
}

fn install(package: &str) -> String {
    format!("sudo pacman -S --needed {package}")
}

fn fix_for(program: &str, system: &System) -> String {
    if system.helpers.join(program).is_file() {
        return format!(
            "log in to the driftly session from the login screen: it puts {} on PATH",
            system.helpers.display()
        );
    }
    match PACKAGES.iter().find(|(name, _)| *name == program) {
        Some((_, package)) => install(package),
        None => format!(
            "install the package that has {program}, or change the key in ~/.config/driftly/driftly.lua"
        ),
    }
}

fn command(action: &str) -> Option<&str> {
    PREFIXES
        .iter()
        .find_map(|prefix| action.strip_prefix(prefix))
}

pub fn problems(binds: &[(String, String)], system: &System) -> Vec<Problem> {
    let mut missing: Vec<(String, Vec<String>)> = Vec::new();
    let mut note =
        |name: &str, trigger: &str| match missing.iter_mut().find(|(known, _)| known == name) {
            Some((_, triggers)) if triggers.iter().any(|known| known == trigger) => {}
            Some((_, triggers)) => triggers.push(trigger.to_string()),
            None => missing.push((name.to_string(), vec![trigger.to_string()])),
        };
    for (trigger, action) in binds {
        for name in command(action).map(programs).unwrap_or_default() {
            if !system.has_program(name) {
                note(name, trigger);
                continue;
            }
            let needs = NEEDS
                .iter()
                .find(|(script, _)| *script == name)
                .map_or(&[][..], |(_, needs)| needs);
            for need in needs.iter().filter(|need| !system.has_program(need)) {
                note(need, trigger);
            }
        }
    }
    let mut found: Vec<Problem> = missing
        .into_iter()
        .map(|(name, triggers)| Problem {
            what: format!("{name} is not installed ({})", triggers.join(", ")),
            fix: fix_for(&name, system),
        })
        .collect();
    let checks = [
        (
            system.has("/usr/share/xdg-desktop-portal/portals/gtk.portal"),
            "no file dialogs or dark mode for apps: the GTK portal is missing",
            install("xdg-desktop-portal-gtk"),
        ),
        (
            system.has("/usr/share/xdg-desktop-portal/portals/wlr.portal"),
            "no screen sharing: the wlr portal is missing",
            install("xdg-desktop-portal-wlr"),
        ),
        (
            system.polkit_agent(),
            "no password prompts for apps that need admin rights: no polkit agent is installed",
            install("hyprpolkitagent"),
        ),
        (
            system.notifications(),
            "no notifications from apps: no notification daemon is installed",
            install("mako"),
        ),
        (
            system.has_program("xwayland-satellite"),
            "older X11 apps cannot open: xwayland-satellite is missing",
            format!(
                "{}, then log out and back in",
                install("xwayland-satellite")
            ),
        ),
    ];
    let locks: Vec<&str> = binds
        .iter()
        .filter(|(_, action)| command(action).is_some_and(|line| line.contains("lock-session")))
        .map(|(trigger, _)| trigger.as_str())
        .collect();
    if !locks.is_empty()
        && let Some((why, fix)) = system.lock_problem()
    {
        found.push(Problem {
            what: format!("{} does nothing: {why}", locks.join(", ")),
            fix,
        });
    }
    found.extend(
        checks
            .into_iter()
            .filter(|(fine, ..)| !fine)
            .map(|(_, what, fix)| Problem {
                what: what.to_string(),
                fix,
            }),
    );
    found
}

fn pairs(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|bind| {
            Some((
                bind["trigger"].as_str()?.to_string(),
                bind["action"].as_str()?.to_string(),
            ))
        })
        .collect()
}

fn live_binds() -> Result<Vec<(String, String)>, String> {
    let reply = Compositor::connect()?.driftwm(&serde_json::json!("Bindings"))?;
    let bindings = &reply["Bindings"];
    Ok(["keys", "taps", "mouse", "gestures", "touch"]
        .iter()
        .flat_map(|list| pairs(&bindings[list]))
        .collect())
}

fn file_binds() -> Result<Vec<(String, String)>, String> {
    match driftly_config::load(&driftly_config::default_path()) {
        Ok(loaded) => Ok(loaded
            .binds
            .into_iter()
            .map(|bind| (bind.trigger, bind.action))
            .collect()),
        Err(driftly_config::Error::Missing) => Ok(Vec::new()),
        Err(driftly_config::Error::Invalid { message, .. }) => Err(message),
    }
}

pub fn report(found: &[Problem]) -> String {
    if found.is_empty() {
        return "Everything driftly needs is in place.\n".into();
    }
    let mut text = String::new();
    for problem in found {
        text.push_str(&format!("{}\n    fix: {}\n", problem.what, problem.fix));
    }
    text.push_str(&format!(
        "\n{} to fix. The welcome note 3-packages installs the programs by group.\n",
        match found.len() {
            1 => "1 thing".to_string(),
            count => format!("{count} things"),
        }
    ));
    text
}

pub fn run() -> Result<Value, String> {
    let binds = live_binds().or_else(|_| file_binds())?;
    let system = System {
        root: Path::new("/").to_path_buf(),
        path: std::env::var_os("PATH").unwrap_or_default(),
        config_home: crate::paths::config_home(),
        helpers: crate::paths::extras()?.join("bin"),
    };
    let found = problems(&binds, &system);
    print!("{}", report(&found));
    match found.len() {
        0 => Ok(Value::Null),
        count => Err(format!("doctor found {count} to fix")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::scratch;

    fn tool(dir: &Path, name: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn file(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn bind(trigger: &str, action: &str) -> (String, String) {
        (trigger.into(), action.into())
    }

    #[test]
    fn a_bound_program_that_is_missing_is_listed_once_with_its_keys_and_package() {
        let root = scratch("doctor-programs");
        let bin = root.join("bin");
        for name in [
            "pkill",
            "driftly-capture",
            "grim",
            "slurp",
            "satty",
            "wl-copy",
            "jq",
        ] {
            tool(&bin, name);
        }
        let system = System {
            root: root.clone(),
            path: bin.clone().into_os_string(),
            config_home: root.join("config"),
            helpers: root.join("extras/bin"),
        };
        let binds = [
            bind("super+space", "spawn pkill -x rofi || rofi -show drun"),
            bind("super+tab", "spawn pkill -x rofi || rofi -show window"),
            bind("super+x", "spawn driftly-capture edit region"),
            bind("super+q", "close-window"),
            bind("super+n", "exec mystery-tool"),
            bind("super+v", "spawn driftly-clipboard"),
        ];
        tool(&root.join("extras/bin"), "driftly-clipboard");
        let found = problems(&binds, &system);
        assert_eq!(
            found[..4],
            [
                Problem {
                    what: "rofi is not installed (super+space, super+tab)".into(),
                    fix: "sudo pacman -S --needed rofi".into(),
                },
                Problem {
                    what: "wf-recorder is not installed (super+x)".into(),
                    fix: "sudo pacman -S --needed wf-recorder".into(),
                },
                Problem {
                    what: "mystery-tool is not installed (super+n)".into(),
                    fix: "install the package that has mystery-tool, or change the key in ~/.config/driftly/driftly.lua".into(),
                },
                Problem {
                    what: "driftly-clipboard is not installed (super+v)".into(),
                    fix: format!(
                        "log in to the driftly session from the login screen: it puts {} on PATH",
                        root.join("extras/bin").display()
                    ),
                },
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_desktop_services_are_checked_and_each_names_its_fix() {
        let root = scratch("doctor-services");
        let bin = root.join("bin");
        tool(&bin, "hypridle");
        let system = System {
            root: root.clone(),
            path: bin.clone().into_os_string(),
            config_home: root.join("config"),
            helpers: root.join("extras/bin"),
        };
        let fixes: Vec<String> = problems(&[], &system)
            .into_iter()
            .map(|problem| problem.fix)
            .collect();
        assert_eq!(
            fixes,
            [
                "sudo pacman -S --needed xdg-desktop-portal-gtk",
                "sudo pacman -S --needed xdg-desktop-portal-wlr",
                "sudo pacman -S --needed hyprpolkitagent",
                "sudo pacman -S --needed mako",
                "sudo pacman -S --needed xwayland-satellite, then log out and back in",
            ]
        );
        file(&root, "usr/share/xdg-desktop-portal/portals/gtk.portal", "");
        file(&root, "usr/share/xdg-desktop-portal/portals/wlr.portal", "");
        file(
            &root,
            "proc/77/cmdline",
            "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1\0",
        );
        file(
            &root,
            "usr/share/dbus-1/services/fr.emersion.mako.service",
            "[D-BUS Service]\nName=org.freedesktop.Notifications\n",
        );
        file(&root, "config/hypr/hypridle.conf", "");
        tool(&bin, "xwayland-satellite");
        assert_eq!(problems(&[], &system), []);
        assert_eq!(report(&[]), "Everything driftly needs is in place.\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_installed_polkit_agent_counts() {
        let root = scratch("doctor-polkit");
        let system = System {
            root: root.clone(),
            path: root.join("bin").into_os_string(),
            config_home: root.join("config"),
            helpers: root.join("extras/bin"),
        };
        let asks = |system: &System| {
            problems(&[], system)
                .iter()
                .any(|problem| problem.fix.ends_with("hyprpolkitagent"))
        };
        assert!(asks(&system));
        file(&root, "usr/lib/polkit-kde-authentication-agent-1", "");
        assert!(!asks(&system));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lock_key_without_its_listener_is_a_dead_key() {
        let root = scratch("doctor-lock");
        let bin = root.join("bin");
        tool(&bin, "loginctl");
        let system = System {
            root: root.clone(),
            path: bin.clone().into_os_string(),
            config_home: root.join("config"),
            helpers: root.join("extras/bin"),
        };
        let lock = [bind("super+l", "spawn loginctl lock-session")];
        let dead = |system: &System| {
            problems(&lock, system)
                .into_iter()
                .filter(|problem| problem.what.starts_with("super+l does nothing"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dead(&system),
            [Problem {
                what: "super+l does nothing: hypridle, which turns lock-session into the lock screen, is not installed".into(),
                fix: "sudo pacman -S --needed hyprlock hypridle, then open the welcome note 4-look and click its lock button".into(),
            }]
        );
        tool(&bin, "hypridle");
        assert_eq!(
            dead(&system),
            [Problem {
                what: "super+l does nothing: hyprlock, the lock screen hypridle starts, is not installed".into(),
                fix: "sudo pacman -S --needed hyprlock".into(),
            }]
        );
        tool(&bin, "hyprlock");
        assert_eq!(
            dead(&system),
            [Problem {
                what: "super+l does nothing: hypridle has no config".into(),
                fix: "open the welcome note 4-look and click its lock button".into(),
            }]
        );
        file(&root, "config/hypr/hypridle.conf", "");
        assert_eq!(dead(&system), []);
        assert!(
            problems(
                &[],
                &System {
                    path: root.join("none").into_os_string(),
                    ..system
                }
            )
            .iter()
            .all(|problem| !problem.what.contains("does nothing"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
