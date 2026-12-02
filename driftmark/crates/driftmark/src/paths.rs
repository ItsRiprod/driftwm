use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const NAME: &str = "driftmark-native";

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn xdg(variable: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(variable) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => home().join(fallback),
    }
}

const MENU_SCRIPT: &str = "rofi-driftmark";

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

fn find_executable(name: &str, search: Option<&OsStr>, home: &Path) -> Option<PathBuf> {
    search
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .chain([home.join(".local/bin")])
        .map(|dir| dir.join(name))
        .find(|path| executable(path))
}

pub fn menu_script() -> Option<PathBuf> {
    find_executable(MENU_SCRIPT, std::env::var_os("PATH").as_deref(), &home())
}

pub fn config_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
        .join(NAME)
        .join("config.toml")
}

fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join(NAME)
}

pub fn boards_dir() -> PathBuf {
    data_dir().join("boards")
}

pub fn sessions_dir() -> PathBuf {
    data_dir().join("sessions")
}

pub fn state_file() -> PathBuf {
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

pub fn compositor_socket() -> Result<PathBuf, String> {
    Ok(runtime_dir()?
        .join("driftwm")
        .join(format!("ipc-{}.sock", display()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::scratch;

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
