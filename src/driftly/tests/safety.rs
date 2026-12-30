use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use driftly_core::monitor::Monitor;
use driftly_core::protocol::Request;
use smithay::output::Mode;
use smithay::utils::Size;

use crate::driftly::annotations::ipc::serve;
use crate::driftly::safety::{QUIT_ASK, QUIT_WINDOW};
use driftwm::config::{Action, BackgroundKind, Config, OutputMode, OutputPosition};

use super::Fixture;
use super::input_backend::{KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_Q, combo};
use super::real::TempDir;

fn notice(f: &mut Fixture) -> Option<String> {
    f.state()
        .annotations
        .notice
        .as_ref()
        .map(|notice| notice.text.clone())
}

fn seated() -> Fixture {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));
    f
}

fn with_daemon(f: &mut Fixture) -> UnixStream {
    let (server, client) = UnixStream::pair().unwrap();
    serve(&server, Request::Subscribe, f.state()).unwrap();
    client
}

#[test]
fn a_plain_driftwm_quits_at_once_without_a_daemon() {
    let mut f = seated();
    assert!(f.state().driftly_key_confirmed(&Action::Quit));
    assert_eq!(notice(&mut f), None);
}

#[test]
fn the_quit_key_asks_first_and_quits_on_a_second_press() {
    let mut f = seated();
    let _daemon = with_daemon(&mut f);
    let quit = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_Q];
    combo(&mut f, &quit);
    assert_eq!(notice(&mut f).as_deref(), Some(QUIT_ASK));
    assert!(f.state().annotations.quit_asked.is_some());
    combo(&mut f, &quit);
    assert!(
        f.state().annotations.quit_asked.is_none(),
        "the second press went on to quit"
    );
}

#[test]
fn a_second_press_after_the_window_asks_again() {
    let mut f = seated();
    let _daemon = with_daemon(&mut f);
    assert!(!f.state().driftly_key_confirmed(&Action::Quit));
    let stale = Instant::now().checked_sub(QUIT_WINDOW + Duration::from_millis(100));
    f.state().annotations.quit_asked = stale;
    assert!(!f.state().driftly_key_confirmed(&Action::Quit));
    assert!(f.state().driftly_key_confirmed(&Action::Quit));
    assert!(
        f.state().driftly_key_confirmed(&Action::CloseWindow),
        "other keys never ask"
    );
}

#[test]
fn a_bound_program_that_is_not_installed_says_so_in_the_chip() {
    let mut f = seated();
    let _spawns = crate::state::capture_spawns();
    f.state()
        .execute_action(&Action::Spawn("sh -c true".into()));
    assert_eq!(notice(&mut f), None);
    f.state().execute_action(&Action::Spawn(
        "pkill -x surely-missing-launcher || surely-missing-launcher -show drun".into(),
    ));
    assert_eq!(
        notice(&mut f).as_deref(),
        Some("surely-missing-launcher is not installed")
    );
    f.state()
        .execute_action(&Action::Exec("surely-missing-terminal".into()));
    assert_eq!(
        notice(&mut f).as_deref(),
        Some("surely-missing-terminal is not installed")
    );
}

fn loaded(dir: &Path, source: &str) -> Config {
    let file = dir.join("driftly.lua");
    std::fs::write(&file, source).unwrap();
    assert_eq!(Config::check_from(&file), Ok(Vec::new()), "{source}");
    Config::load_from(&file)
}

#[test]
fn the_monitor_lines_load_back_as_the_monitors_they_describe() {
    let mut f = seated();
    let second = f.add_output_scaled(2, (2560, 1440), 1.5);
    let slow = Mode {
        size: Size::from((2560, 1440)),
        refresh: 59_951,
    };
    second.add_mode(slow);
    second.add_mode(Mode {
        size: Size::from((2560, 1440)),
        refresh: 144_000,
    });
    second.change_current_state(Some(slow), None, None, None);
    let monitors = f.state().driftly_monitors();
    assert_eq!(
        monitors,
        [
            Monitor {
                output: "HEADLESS-1".into(),
                mode: "preferred".into(),
                position: [0, 0],
                scale: 1.0,
                transform: None,
            },
            Monitor {
                output: "HEADLESS-2".into(),
                mode: "2560x1440@60".into(),
                position: [1920, 0],
                scale: 1.5,
                transform: None,
            },
        ]
    );
    let dir = TempDir::new();
    let lines: Vec<String> = monitors.iter().map(Monitor::line).collect();
    let config = loaded(dir.path(), &lines.join("\n"));
    let outputs: Vec<_> = config
        .output_configs
        .iter()
        .map(|output| {
            (
                output.name.clone(),
                output.mode.clone(),
                output.position.clone(),
                output.scale,
            )
        })
        .collect();
    assert_eq!(
        outputs,
        [
            (
                "HEADLESS-1".to_string(),
                OutputMode::Preferred,
                OutputPosition::Fixed(0, 0),
                Some(1.0)
            ),
            (
                "HEADLESS-2".to_string(),
                OutputMode::SizeRefresh(2560, 1440, 60),
                OutputPosition::Fixed(1920, 0),
                Some(1.5)
            ),
        ]
    );
}

fn starter() -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("driftly/dev/driftly.lua"),
    )
    .unwrap()
}

fn with_config_home(home: &Path) -> String {
    format!(
        "local getenv = os.getenv\nos.getenv = function(name) if name == \"XDG_CONFIG_HOME\" then return \"{}\" end return getenv(name) end\n{}",
        home.display(),
        starter()
    )
}

#[test]
fn the_starter_config_loads_clean_and_takes_its_background_from_the_wallpaper_file() {
    let dir = TempDir::new();
    let plain = loaded(dir.path(), &with_config_home(&dir.path().join("config")));
    assert!(!matches!(
        plain.background.kind,
        BackgroundKind::Shader { .. } | BackgroundKind::Wallpaper(_)
    ));
    let shader = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("extras/wallpapers/static/dark_sea.glsl")
        .to_string_lossy()
        .into_owned();
    let config_home = dir.path().join("config");
    std::fs::create_dir_all(config_home.join("driftly")).unwrap();
    std::fs::write(config_home.join("driftly/wallpaper"), format!("{shader}\n")).unwrap();
    let shaded = loaded(dir.path(), &with_config_home(&config_home));
    assert!(
        matches!(&shaded.background.kind, BackgroundKind::Shader { path, .. } if *path == shader)
    );
}
