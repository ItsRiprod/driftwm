use clap::ValueEnum;
use driftly_core::protocol::{Request, Response, SizeLock};
use serde_json::{Value, json};

use crate::compositor::Compositor;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LockArg {
    Size,
    Ratio,
    Off,
}

const PRESETS: [(&str, i32, i32); 4] = [
    ("720p", 1280, 720),
    ("1080p", 1920, 1080),
    ("square", 1080, 1080),
    ("vertical", 1080, 1920),
];

fn parsed(text: &str) -> Result<(i32, i32), String> {
    if let Some((_, w, h)) = PRESETS.iter().find(|(name, ..)| *name == text) {
        return Ok((*w, *h));
    }
    let wrong =
        || format!("'{text}' is not WxH (like 1280x720) nor 720p, 1080p, square or vertical");
    let (w, h) = text.split_once(['x', 'X']).ok_or_else(wrong)?;
    let (w, h) = (w.parse::<i32>(), h.parse::<i32>());
    match (w, h) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(wrong()),
    }
}

fn answer(response: Response) -> Result<Value, String> {
    match response {
        Response::WindowSize { window, size } => Ok(json!({ "window": window, "size": size })),
        Response::WindowLock { window, lock } => Ok(json!({
            "window": window,
            "lock": match lock {
                Some(SizeLock::Size) => "size",
                Some(SizeLock::Ratio) => "ratio",
                None => "off",
            },
        })),
        Response::Notice { text } => Ok(json!({ "cancelled": true, "notice": text })),
        _ => Err("bad reply from driftwm".into()),
    }
}

pub fn size(text: &str) -> Result<Value, String> {
    let (width, height) = parsed(text)?;
    answer(Compositor::connect()?.request(&Request::WindowSize { width, height })?)
}

pub fn lock(lock: Option<LockArg>) -> Result<Value, String> {
    let request = Request::WindowLock {
        set: lock.is_some(),
        lock: match lock {
            Some(LockArg::Size) => Some(SizeLock::Size),
            Some(LockArg::Ratio) => Some(SizeLock::Ratio),
            Some(LockArg::Off) | None => None,
        },
    };
    answer(Compositor::connect()?.request(&request)?)
}

pub fn kill() -> Result<(), String> {
    let mut compositor = Compositor::connect()?;
    let Some(id) = compositor.focused()? else {
        return Ok(());
    };
    let Some(pid) = compositor.state()?.pid_of(id) else {
        return Ok(());
    };
    if pid == compositor.pid()? || pid == std::process::id() {
        return Ok(());
    }
    let Ok(name) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
        return Ok(());
    };
    if name.starts_with("xwayland-satel") {
        return Err(
            "the focused window is an X11 window; its pid is xwayland-satellite, which hosts every X11 window"
                .into(),
        );
    }
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            return Err(format!("cannot kill process {pid}: {error}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_wxh_or_a_preset() {
        assert_eq!(parsed("1280x720"), Ok((1280, 720)));
        assert_eq!(parsed("800X600"), Ok((800, 600)));
        assert_eq!(parsed("1080p"), Ok((1920, 1080)));
        assert_eq!(parsed("square"), Ok((1080, 1080)));
        assert_eq!(parsed("vertical"), Ok((1080, 1920)));
        assert!(parsed("0x720").is_err());
        assert!(parsed("big").is_err());
        assert!(parsed("12x").is_err());
    }
}
