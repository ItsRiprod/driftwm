use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use driftly_core::protocol::{Event, MAX_HINT, Request};

use crate::command::{Command, Reply};
use crate::compositor::{self, StateInfo};
use crate::config::Config;
use crate::session::Session;

const AUTOSAVE: Duration = Duration::from_millis(300);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_COMMAND: u64 = 1 << 20;
const FLUSH: Duration = Duration::from_secs(3);
const SETTLE: Duration = Duration::from_millis(150);

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Clone)]
pub enum Responder {
    Client(Arc<UnixStream>),
    Notify,
}

impl Responder {
    pub fn send(&self, reply: &Reply) {
        match self {
            Self::Client(stream) => {
                let Ok(mut line) = serde_json::to_vec(reply) else {
                    return;
                };
                line.push(b'\n');
                let mut stream: &UnixStream = stream;
                let _ = stream.write_all(&line);
            }
            Self::Notify => {
                if let Reply::Err(error) = reply {
                    report(error);
                }
            }
        }
    }
}

pub fn report(error: &str) {
    if cfg!(test) {
        return;
    }
    let text = error.chars().take(MAX_HINT).collect();
    let shown = compositor::Compositor::connect().and_then(|mut compositor| {
        compositor.request(&Request::Notice {
            text,
            seconds: None,
        })
    });
    if shown.is_err() {
        let _ = crate::desktop::launch(notification(error));
    }
}

pub fn notification(error: &str) -> std::process::Command {
    let mut command = std::process::Command::new("notify-send");
    command
        .args(["-a", "driftly", "--", "driftly", error])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub(crate) fn flush(session: &mut Session, rx: &Receiver<Msg>) {
    let deadline = Instant::now() + FLUSH;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let busy = session.writing() || session.running();
        let wait = match busy {
            true => session.patience(left),
            false => left.min(SETTLE),
        };
        match rx.recv_timeout(wait) {
            Ok(Msg::Linked(path, outcome)) => session.linked(path, outcome),
            Ok(Msg::Event(event @ Event::Edited { .. })) => session.event(event),
            Ok(Msg::Run(run, update)) => session.run_update(run, update),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) if busy => {}
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
        session.expire(Instant::now());
    }
}

pub enum Msg {
    Command(Command, Responder),
    Event(Event),
    Windows(StateInfo),
    CompositorGone(String),
    Linked(String, crate::linked::Outcome),
    Portal(u64, Result<Option<String>, String>),
    Run(u64, crate::runs::Update),
}

fn serve(stream: UnixStream, tx: &Sender<Msg>) {
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let stream = Arc::new(stream);
    let mut line = String::new();
    let limited = std::io::Read::take(&*stream, MAX_COMMAND);
    if BufReader::new(limited).read_line(&mut line).is_err() {
        return;
    }
    let responder = Responder::Client(stream);
    match serde_json::from_str::<Command>(&line) {
        Ok(command) => {
            let _ = tx.send(Msg::Command(command, responder));
        }
        Err(error) => responder.send(&Reply::Err(format!("bad command: {error}"))),
    }
}

pub fn run() -> Result<(), String> {
    let socket = crate::paths::control_socket()?;
    if UnixStream::connect(&socket).is_ok() {
        return Err("a driftly daemon is already running on this display".into());
    }
    if let Some(dir) = socket.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let _ = std::fs::remove_file(&socket);
    let (config, config_error) = match Config::read() {
        Ok(config) => (config, None),
        Err(error) => (Config::builtin(), Some(error)),
    };
    let (tx, rx) = channel();
    let mut session = Session::start(config, config_error, tx.clone())?;
    compositor::subscribe_events(tx.clone())?;
    compositor::subscribe_windows(tx.clone())?;
    let listener = UnixListener::bind(&socket)
        .map_err(|e| format!("cannot listen on {}: {e}", socket.display()))?;
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || serve(stream, &tx));
        }
    });
    let mut failure = None;
    while !session.quit && !STOP.load(Ordering::SeqCst) {
        match rx.recv_timeout(session.patience(AUTOSAVE)) {
            Ok(Msg::Command(command, responder)) => session.command(command, responder),
            Ok(Msg::Event(event)) => session.event(event),
            Ok(Msg::Windows(state)) => session.windows(state),
            Ok(Msg::Linked(path, outcome)) => session.linked(path, outcome),
            Ok(Msg::Portal(token, chosen)) => session.portal(token, chosen),
            Ok(Msg::Run(run, update)) => session.run_update(run, update),
            Ok(Msg::CompositorGone(reason)) => {
                failure = Some(reason);
                break;
            }
            Err(RecvTimeoutError::Timeout) => session.save(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
        session.expire(Instant::now());
    }
    session.shutdown();
    flush(&mut session, &rx);
    session.finish();
    let _ = std::fs::remove_file(&socket);
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_notified_under_the_driftly_name() {
        let command = notification("2 are selected");
        assert_eq!(command.get_program(), "notify-send");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-a", "driftly", "--", "driftly", "2 are selected"]
        );
    }
}
