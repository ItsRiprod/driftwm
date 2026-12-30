use std::ffi::OsString;
use std::time::{Duration, Instant};

use driftwm::config::Action;

use crate::input::actions::{detect_launcher, detect_terminal};
use crate::state::DriftWm;

pub const QUIT_WINDOW: Duration = Duration::from_secs(3);
pub const QUIT_ASK: &str = "Press again to log out";

impl DriftWm {
    pub(crate) fn driftly_key_confirmed(&mut self, action: &Action) -> bool {
        if !matches!(action, Action::Quit) || !self.annotations.daemon_connected() {
            return true;
        }
        let now = Instant::now();
        let asked = self.annotations.quit_asked.take();
        if asked.is_some_and(|asked| now.duration_since(asked) <= QUIT_WINDOW) {
            return true;
        }
        self.annotations.quit_asked = Some(now);
        let _ = self.annotation_notice(QUIT_ASK);
        false
    }

    pub(crate) fn driftly_report_missing(&mut self, action: &Action) {
        let env = &self.config.child_env;
        let command = match action {
            Action::Exec(command) | Action::Spawn(command) | Action::SpawnLocked(command) => {
                command.clone()
            }
            Action::ExecTerminal => detect_terminal(env),
            Action::ExecLauncher => detect_launcher(env),
            _ => return,
        };
        let path = env
            .get("PATH")
            .map(OsString::from)
            .or_else(|| std::env::var_os("PATH"))
            .unwrap_or_default();
        if let Some(name) = driftly_core::program::missing(&command, &path) {
            let _ = self.annotation_notice(&format!("{name} is not installed"));
        }
    }
}
