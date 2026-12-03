use crate::compositor::Compositor;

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
