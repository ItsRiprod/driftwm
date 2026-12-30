use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const NAME: &str = "driftly";

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn expand(path: &str) -> Result<String, String> {
    let path = match path.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(&rest[1..]),
        _ => PathBuf::from(path),
    };
    let absolute = std::path::absolute(&path)
        .map_err(|e| format!("cannot make {} absolute: {e}", path.display()))?;
    absolute
        .into_os_string()
        .into_string()
        .map_err(|_| "the path is not UTF-8".to_string())
}

fn xdg(variable: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(variable) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => home().join(fallback),
    }
}

const MENU_SCRIPT: &str = "rofi-driftly";

fn find_executable(name: &str, search: Option<&OsStr>, home: &Path) -> Option<PathBuf> {
    search
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .chain([home.join(".local/bin")])
        .map(|dir| dir.join(name))
        .find(|path| driftly_core::program::executable(path))
}

pub fn menu_script() -> Option<PathBuf> {
    find_executable(MENU_SCRIPT, std::env::var_os("PATH").as_deref(), &home())
}

fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join(NAME)
}

pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

pub fn wallpaper_file() -> PathBuf {
    config_home().join(NAME).join("wallpaper")
}

pub fn extras() -> Result<PathBuf, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("cannot find the driftly binary: {e}"))?;
    Ok(exe.parent().unwrap_or(Path::new("/")).join("extras"))
}

fn boards_dir() -> PathBuf {
    data_dir().join("boards")
}

fn saved_frames_dir() -> PathBuf {
    data_dir().join("frames")
}

pub fn output_dir() -> PathBuf {
    data_dir().join("output")
}

fn state_file() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
        .join(NAME)
        .join("state.json")
}

fn runtime_dir() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "XDG_RUNTIME_DIR is not set".to_string())
}

fn display() -> Result<String, String> {
    let display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "WAYLAND_DISPLAY is not set".to_string())?;
    Ok(PathBuf::from(display)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default())
}

pub fn control_socket() -> Result<PathBuf, String> {
    Ok(runtime_dir()?
        .join(NAME)
        .join(format!("ctl-{}.sock", display()?)))
}

fn runs_dir() -> Result<PathBuf, String> {
    Ok(runtime_dir()?.join(NAME).join("runs"))
}

pub struct Welcome {
    pub shipped: PathBuf,
    pub copied: PathBuf,
}

pub struct Places {
    pub boards: PathBuf,
    pub frames: PathBuf,
    pub welcome: Welcome,
    pub message: PathBuf,
    pub runs: PathBuf,
    pub state: PathBuf,
}

impl Places {
    pub fn user() -> Result<Self, String> {
        Ok(Self {
            boards: boards_dir(),
            frames: saved_frames_dir(),
            welcome: Welcome {
                shipped: extras()?.join("welcome"),
                copied: data_dir().join("welcome"),
            },
            message: runtime_dir()?.join(NAME).join("session-message"),
            runs: runs_dir()?,
            state: state_file(),
        })
    }

    #[cfg(test)]
    pub fn scratch(root: &Path) -> Self {
        Self {
            boards: root.join("boards"),
            frames: root.join("frames"),
            welcome: Welcome {
                shipped: root.join("shipped"),
                copied: root.join("welcome"),
            },
            message: root.join("session-message"),
            runs: root.join("runs"),
            state: root.join("state.json"),
        }
    }
}

pub fn compositor_socket() -> Result<PathBuf, String> {
    Ok(runtime_dir()?
        .join("driftwm")
        .join(format!("ipc-{}.sock", display()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::scratch;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_tilde_and_a_relative_path_become_absolute() {
        let at = |path: PathBuf| path.to_str().unwrap().to_string();
        let here = std::env::current_dir().unwrap();
        assert_eq!(expand("~/notes/a.md"), Ok(at(home().join("notes/a.md"))));
        assert_eq!(expand("~"), Ok(at(home())));
        assert_eq!(expand("/tmp/a.md"), Ok("/tmp/a.md".to_string()));
        assert_eq!(expand("notes/a.md"), Ok(at(here.join("notes/a.md"))));
        assert_eq!(expand("~other/a.md"), Ok(at(here.join("~other/a.md"))));
    }

    fn script(dir: &Path, mode: u32) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(MENU_SCRIPT);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn the_menu_script_is_found_on_path_before_local_bin() {
        let root = scratch("menu-order");
        let home = root.join("home");
        let local = script(&home.join(".local/bin"), 0o755);
        let first = script(&root.join("first"), 0o755);
        let search = std::env::join_paths([root.join("empty"), root.join("first")]).unwrap();
        assert_eq!(
            find_executable(MENU_SCRIPT, Some(&search), &home),
            Some(first)
        );
        assert_eq!(find_executable(MENU_SCRIPT, None, &home), Some(local));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_menu_script_that_is_not_executable_is_skipped() {
        let root = scratch("menu-mode");
        let plain = root.join("plain");
        script(&plain, 0o644);
        let search = std::env::join_paths([&plain]).unwrap();
        assert_eq!(
            find_executable(MENU_SCRIPT, Some(&search), &root.join("home")),
            None
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
