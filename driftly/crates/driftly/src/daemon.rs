use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use driftly_core::protocol::Event;

use crate::command::{Command, Reply};
use crate::compositor::{self, StateInfo};
use crate::config::Config;
use crate::session::Session;

const AUTOSAVE: Duration = Duration::from_millis(300);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_COMMAND: u64 = 1 << 20;

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Clone)]
pub struct Responder(Arc<UnixStream>);

impl Responder {
    pub fn send(&self, reply: &Reply) {
        let Ok(mut line) = serde_json::to_vec(reply) else {
            return;
        };
        line.push(b'\n');
        let mut stream: &UnixStream = &self.0;
        let _ = stream.write_all(&line);
    }
}

pub enum Msg {
    Command(Command, Responder),
    Event(Event),
    Windows(StateInfo),
    CompositorGone(String),
}

fn serve(stream: UnixStream, tx: &Sender<Msg>) {
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let responder = Responder(Arc::new(stream));
    let mut line = String::new();
    let limited = std::io::Read::take(&*responder.0, MAX_COMMAND);
    if BufReader::new(limited).read_line(&mut line).is_err() {
        return;
    }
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
    let mut session = Session::start(config, config_error)?;
    let (tx, rx) = channel();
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
        match rx.recv_timeout(AUTOSAVE) {
            Ok(Msg::Command(command, responder)) => session.command(command, responder),
            Ok(Msg::Event(event)) => session.event(event),
            Ok(Msg::Windows(state)) => session.windows(state),
            Ok(Msg::CompositorGone(reason)) => {
                failure = Some(reason);
                break;
            }
            Err(RecvTimeoutError::Timeout) => session.save(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    session.shutdown();
    let _ = std::fs::remove_file(&socket);
    failure.map_or(Ok(()), Err)
}
