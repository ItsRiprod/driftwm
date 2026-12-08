use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, OsString};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, ErrorKind, PipeReader, Read, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use driftly_core::code::blocks;
use driftly_core::fence::Write;
use driftly_core::markdown::Lines;

use crate::daemon::Msg;

pub(crate) const GRACE: Duration = Duration::from_secs(2);
const EVERY: Duration = Duration::from_millis(250);
const WORKER_STACK: usize = 256 * 1024;
const CHUNK: usize = 8192;
const ROOM: usize = 80;
const BUSY_TRIES: u32 = 5;
const BUSY_WAIT: Duration = Duration::from_millis(10);

const WRAPPER: &str = r#"fifo=$1 dir=$2
shift 2
[ -p "$fifo" ] || exit 1
exec 3>"$fifo"
set -m
cd -- "$dir" && sh -c 'echo "pid $$" >&3; exec 3>&-; exec "$@"' driftly-run "$@"
code=$?
echo "exit $code" >&3
exec 3>&-
printf '\nexited %s, press Enter to close' "$code"
read -r _
"#;

const RUNNERS: [(&[&str], &str); 9] = [
    (&["sh"], "sh"),
    (&["bash"], "bash"),
    (&["zsh"], "zsh"),
    (&["fish"], "fish"),
    (&["python", "py"], "python3"),
    (&["lua"], "lua"),
    (&["node", "js"], "node"),
    (&["ruby", "rb"], "ruby"),
    (&["perl", "pl"], "perl"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Runner {
    Shebang,
    Interpreter { program: String, args: Vec<String> },
}

pub fn runner(
    lang: &str,
    body: &str,
    runners: &BTreeMap<String, Vec<String>>,
) -> Result<Runner, String> {
    if body.starts_with("#!") {
        return Ok(Runner::Shebang);
    }
    let lang = lang.to_ascii_lowercase();
    let built_in = || {
        RUNNERS
            .iter()
            .find(|(names, _)| names.contains(&lang.as_str()))
            .map(|(_, program)| vec![program.to_string()])
    };
    let argv = runners.get(&lang).cloned().or_else(built_in);
    match argv.as_deref().and_then(<[String]>::split_first) {
        Some((program, args)) => Ok(Runner::Interpreter {
            program: program.clone(),
            args: args.to_vec(),
        }),
        None => Err(format!(
            "no runner for '{lang}': set whiteboard.runners.{lang} or start the block with a #! line"
        )),
    }
}

pub struct Job {
    pub runner: Runner,
    pub body: String,
    pub dir: String,
    pub env: Vec<(String, String)>,
}

pub fn languages(runners: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let built_in = RUNNERS
        .iter()
        .flat_map(|(names, _)| names.iter().map(|name| name.to_string()));
    let mut languages: Vec<String> = built_in
        .chain(runners.keys().cloned())
        .filter(|lang| runners.get(lang).is_none_or(|argv| !argv.is_empty()))
        .collect();
    languages.sort();
    languages.dedup();
    languages
}

pub enum Sink {
    Note { cap: usize },
    File { path: String, write: Write },
}

pub fn output_path(target: &str, dir: &str) -> Result<String, String> {
    match target.starts_with('~') {
        true => crate::paths::expand(target),
        false => crate::paths::expand(&Path::new(dir).join(target).to_string_lossy()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Code(i32),
    Signal(i32),
    Ended,
    Stopped,
}

impl Status {
    fn of(status: ExitStatus) -> Self {
        status
            .code()
            .map(Self::Code)
            .or(status.signal().map(Self::Signal))
            .unwrap_or(Self::Ended)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    pub status: Status,
    pub took: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Started(u32),
    Failed(String),
    Output(String),
    WriteFailed(String),
    Exited(Exit, String),
}

#[derive(Default)]
struct Group {
    pid: Option<u32>,
    stopping: bool,
    ended: bool,
}

fn lock(group: &Mutex<Group>) -> MutexGuard<'_, Group> {
    group.lock().unwrap_or_else(PoisonError::into_inner)
}

fn signal(pid: u32, signal: libc::c_int) {
    if let Ok(pid) = libc::pid_t::try_from(pid)
        && pid > 1
    {
        unsafe { libc::kill(-pid, signal) };
    }
}

struct Live {
    group: Arc<Mutex<Group>>,
    kill_at: Option<Instant>,
}

pub struct Runs {
    dir: PathBuf,
    tx: Sender<Msg>,
    next: u64,
    live: HashMap<u64, Live>,
}

impl Runs {
    pub fn new(dir: PathBuf, tx: Sender<Msg>) -> Self {
        Self {
            dir,
            tx,
            next: 1,
            live: HashMap::new(),
        }
    }

    pub fn start(&mut self, job: Job, sink: Sink) -> u64 {
        self.begin(move |context| plain(context, job, &sink))
    }

    pub fn start_in_terminal(
        &mut self,
        job: Job,
        cmd: &[String],
        exec: &[String],
    ) -> Result<u64, String> {
        let mut terminal = crate::desktop::terminal_command(cmd, &job.dir)
            .ok_or("set whiteboard.terminal.cmd to run a block in a terminal")?;
        terminal.args(exec);
        Ok(self.begin(move |context| in_terminal(context, &job, terminal)))
    }

    fn begin(&mut self, work: impl FnOnce(&Context) + Send + 'static) -> u64 {
        self.live
            .retain(|_, live| live.kill_at.is_some() || !lock(&live.group).ended);
        let run = self.next;
        self.next += 1;
        let group = Arc::new(Mutex::new(Group::default()));
        let context = Context {
            run,
            dir: self.dir.clone(),
            tx: self.tx.clone(),
            group: Arc::clone(&group),
        };
        let worker = std::thread::Builder::new()
            .name("driftly-run".into())
            .stack_size(WORKER_STACK)
            .spawn(move || work(&context));
        if let Err(e) = worker {
            lock(&group).ended = true;
            let failed = Update::Failed(format!("cannot start a run worker: {e}"));
            let _ = self.tx.send(Msg::Run(run, failed));
        }
        self.live.insert(
            run,
            Live {
                group,
                kill_at: None,
            },
        );
        run
    }

    pub fn stop(&mut self, run: u64, now: Instant) {
        let Some(live) = self.live.get_mut(&run) else {
            return;
        };
        let mut group = lock(&live.group);
        if group.ended {
            return;
        }
        group.stopping = true;
        if let Some(pid) = group.pid {
            signal(pid, libc::SIGTERM);
        }
        live.kill_at.get_or_insert(now + GRACE);
    }

    pub fn stop_all(&mut self, now: Instant) {
        let runs: Vec<u64> = self.live.keys().copied().collect();
        for run in runs {
            self.stop(run, now);
        }
    }

    pub fn due(&self) -> Option<Instant> {
        self.live.values().filter_map(|live| live.kill_at).min()
    }

    pub fn stop_due(&mut self, now: Instant) {
        for live in self.live.values_mut() {
            if live.kill_at.is_some_and(|at| at <= now) {
                live.kill_at = None;
                let group = lock(&live.group);
                if let (Some(pid), false) = (group.pid, group.ended) {
                    signal(pid, libc::SIGKILL);
                }
            }
        }
    }
}

struct Context {
    run: u64,
    dir: PathBuf,
    tx: Sender<Msg>,
    group: Arc<Mutex<Group>>,
}

impl Context {
    fn post(&self, update: Update) {
        let _ = self.tx.send(Msg::Run(self.run, update));
    }

    fn file(&self, suffix: &str) -> PathBuf {
        self.dir
            .join(format!("{}-{}{suffix}", std::process::id(), self.run))
    }

    fn started(&self, pid: u32) {
        let stopping = {
            let mut group = lock(&self.group);
            group.pid = Some(pid);
            group.stopping
        };
        if stopping {
            signal(pid, libc::SIGTERM);
        }
        self.post(Update::Started(pid));
    }

    fn ended(&self, exit: Exit, output: String) {
        lock(&self.group).ended = true;
        self.post(Update::Exited(exit, output));
    }

    fn failed(&self, error: String) {
        lock(&self.group).ended = true;
        self.post(Update::Failed(error));
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn script(context: &Context, body: &str) -> Result<Scratch, String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&context.dir)
        .map_err(|e| format!("cannot create {}: {e}", context.dir.display()))?;
    let script = Scratch(context.file(""));
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o700)
        .open(&script.0)
        .and_then(|mut file| file.write_all(format!("{body}\n").as_bytes()))
        .map_err(|e| format!("cannot write the script {}: {e}", script.0.display()))?;
    Ok(script)
}

fn argv(runner: &Runner, script: &Path) -> Vec<OsString> {
    let mut argv: Vec<OsString> = match runner {
        Runner::Shebang => Vec::new(),
        Runner::Interpreter { program, args } => std::iter::once(program)
            .chain(args)
            .map(OsString::from)
            .collect(),
    };
    argv.push(script.into());
    argv
}

fn working_dir(dir: &str) -> Result<(), String> {
    match Path::new(dir).is_dir() {
        true => Ok(()),
        false => Err(format!("the working folder {dir} is missing")),
    }
}

fn spawn(command: &mut Command) -> std::io::Result<Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                tries += 1;
                std::thread::sleep(BUSY_WAIT);
            }
            spawned => return spawned,
        }
    }
}

fn readable(fd: &impl AsRawFd, wait: Option<Duration>) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let timeout = wait.map_or(-1, |wait| {
        i32::try_from(wait.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
    });
    unsafe { libc::poll(&mut poll, 1, timeout) > 0 }
}

enum Output {
    Note(Tail),
    File(BufWriter<File>, bool),
}

impl Output {
    fn open(sink: &Sink) -> Result<Self, String> {
        match sink {
            Sink::Note { cap } => Ok(Self::Note(Tail::new(cap.saturating_sub(ROOM)))),
            Sink::File { path, write } => {
                let mut options = OpenOptions::new();
                match write {
                    Write::Replace => options.write(true).truncate(true),
                    Write::Append => options.append(true),
                };
                options
                    .create(true)
                    .open(path)
                    .map(|file| Self::File(BufWriter::new(file), false))
                    .map_err(|e| format!("cannot write {path}: {e}"))
            }
        }
    }

    fn take(&mut self, bytes: &[u8]) -> Option<String> {
        match self {
            Self::Note(tail) => {
                tail.take(bytes);
                None
            }
            Self::File(_, true) => None,
            Self::File(file, failed) => file.write_all(bytes).err().map(|e| {
                *failed = true;
                format!("cannot write the output: {e}")
            }),
        }
    }

    fn shown(&mut self) -> Option<String> {
        match self {
            Self::Note(tail) => Some(tail.text()),
            Self::File(..) => None,
        }
    }

    fn finish(self) -> (String, Option<String>) {
        match self {
            Self::Note(mut tail) => (tail.text(), None),
            Self::File(_, true) => (String::new(), None),
            Self::File(mut file, false) => (
                String::new(),
                file.flush()
                    .err()
                    .map(|e| format!("cannot write the output: {e}")),
            ),
        }
    }
}

fn launch(
    context: &Context,
    job: Job,
    sink: &Sink,
) -> Result<(Child, PipeReader, Output, Scratch), String> {
    working_dir(&job.dir)?;
    let script = script(context, &job.body)?;
    let output = Output::open(sink)?;
    let pipe = |e: std::io::Error| format!("cannot make an output pipe: {e}");
    let (reader, writer) = std::io::pipe().map_err(pipe)?;
    let both = writer.try_clone().map_err(pipe)?;
    let argv = argv(&job.runner, &script.0);
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(both)
        .stderr(writer)
        .envs(job.env)
        .current_dir(&job.dir);
    let child = spawn(&mut command)
        .map_err(|e| format!("cannot start {}: {e}", argv[0].to_string_lossy()))?;
    Ok((child, reader, output, script))
}

fn plain(context: &Context, job: Job, sink: &Sink) {
    let started = Instant::now();
    let (mut child, mut reader, mut output, script) = match launch(context, job, sink) {
        Ok(launched) => launched,
        Err(error) => return context.failed(error),
    };
    context.started(child.id());
    let mut buffer = vec![0; CHUNK];
    let mut shown = String::new();
    let mut next = started;
    let mut dirty = false;
    loop {
        if dirty {
            let now = Instant::now();
            if now >= next {
                if let Some(text) = output.shown()
                    && text != shown
                {
                    context.post(Update::Output(text.clone()));
                    shown = text;
                }
                dirty = false;
                next = now + EVERY;
            } else if !readable(&reader, Some(next - now)) {
                continue;
            }
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if let Some(error) = output.take(&buffer[..read]) {
                    context.post(Update::WriteFailed(error));
                }
                dirty = true;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    drop(reader);
    let status = child.wait().map_or(Status::Ended, Status::of);
    lock(&context.group).ended = true;
    drop(script);
    let exit = Exit {
        status,
        took: started.elapsed(),
    };
    let (shown, failed) = output.finish();
    if let Some(error) = failed {
        context.post(Update::WriteFailed(error));
    }
    context.ended(exit, shown);
}

fn fifo(context: &Context) -> Result<(Scratch, File), String> {
    let fifo = Scratch(context.file(".fifo"));
    let failed = |e: std::io::Error| format!("cannot make {}: {e}", fifo.0.display());
    let path = CString::new(fifo.0.as_os_str().as_bytes())
        .map_err(|_| format!("{} has a nul byte", fifo.0.display()))?;
    if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } != 0 {
        return Err(failed(std::io::Error::last_os_error()));
    }
    let reader = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&fifo.0)
        .map_err(failed)?;
    Ok((fifo, reader))
}

fn follow(context: &Context, fifo: &File) -> Status {
    let mut said = Vec::new();
    let mut buffer = [0; 64];
    let mut status = Status::Ended;
    let mut reported = false;
    loop {
        if !reported && lock(&context.group).stopping {
            return status;
        }
        if !readable(fifo, (!reported).then_some(EVERY)) {
            continue;
        }
        match (&*fifo).read(&mut buffer) {
            Ok(0) => return status,
            Ok(read) => said.extend_from_slice(&buffer[..read]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => return status,
        }
        while let Some(end) = said.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = said.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let (word, value) = line.trim().split_once(' ').unwrap_or_default();
            match (word, reported) {
                ("pid", false) => {
                    if let Ok(pid) = value.parse() {
                        reported = true;
                        context.started(pid);
                    }
                }
                ("exit", _) => {
                    if let Ok(code) = value.parse() {
                        status = Status::Code(code);
                    }
                }
                _ => {}
            }
        }
    }
}

fn watch(context: &Context, job: &Job, mut terminal: Command) -> Result<Status, String> {
    let script = script(context, &job.body)?;
    let (fifo, reader) = fifo(context)?;
    let env = job.env.iter().map(|(key, value)| format!("{key}={value}"));
    terminal
        .args(["sh", "-c", WRAPPER, "driftly-run"])
        .arg(&fifo.0)
        .arg(&job.dir)
        .args(["env", "--"])
        .args(env)
        .args(argv(&job.runner, &script.0));
    crate::desktop::launch(terminal).map_err(|e| format!("cannot start the terminal: {e}"))?;
    Ok(follow(context, &reader))
}

fn in_terminal(context: &Context, job: &Job, terminal: Command) {
    let started = Instant::now();
    match watch(context, job, terminal) {
        Ok(status) => context.ended(
            Exit {
                status,
                took: started.elapsed(),
            },
            String::new(),
        ),
        Err(error) => context.failed(error),
    }
}

#[derive(Debug, Clone, Copy, Default)]
enum Escape {
    #[default]
    None,
    Start,
    Csi,
    Text,
    TextEnd,
}

struct Tail {
    limit: usize,
    escape: Escape,
    cr: bool,
    line: Vec<u8>,
    done: String,
    chars: usize,
}

impl Tail {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            escape: Escape::None,
            cr: false,
            line: Vec::new(),
            done: String::new(),
            chars: 0,
        }
    }

    fn take(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.escape = match (self.escape, byte) {
                (Escape::None, 0x1b) => Escape::Start,
                (Escape::None, _) => {
                    self.byte(byte);
                    Escape::None
                }
                (Escape::Start, b'[') => Escape::Csi,
                (Escape::Start, b']' | b'P' | b'X' | b'^' | b'_') => Escape::Text,
                (Escape::Start, 0x20..=0x2f) => Escape::Start,
                (Escape::Csi, 0x20..=0x3f) => Escape::Csi,
                (Escape::Text, 0x07)
                | (Escape::TextEnd, b'\\')
                | (Escape::Start | Escape::Csi, _) => Escape::None,
                (Escape::Text | Escape::TextEnd, 0x1b) => Escape::TextEnd,
                (Escape::Text | Escape::TextEnd, _) => Escape::Text,
            };
        }
        let most = 4 * self.limit;
        if self.line.len() > most {
            let mut from = self.line.len() - most;
            while self.line.get(from).is_some_and(|byte| byte & 0xc0 == 0x80) {
                from += 1;
            }
            self.line.drain(..from);
        }
    }

    fn byte(&mut self, byte: u8) {
        if std::mem::take(&mut self.cr) && byte != b'\n' {
            self.line.clear();
        }
        match byte {
            b'\n' => self.end_line(),
            b'\r' => self.cr = true,
            b'\t' => self.line.push(byte),
            0..=0x1f | 0x7f => {}
            _ => self.line.push(byte),
        }
    }

    fn end_line(&mut self) {
        let line = String::from_utf8_lossy(&self.line);
        self.chars += line.chars().count() + 1;
        self.done.push_str(&line);
        self.done.push('\n');
        self.line.clear();
        self.fit(0);
    }

    fn fit(&mut self, extra: usize) {
        let (at, dropped) = cut(&self.done, self.chars + extra, self.limit, |_| true);
        self.done.drain(..at);
        self.chars -= dropped;
    }

    fn text(&mut self) -> String {
        let partial = String::from_utf8_lossy(&self.line).into_owned();
        let count = partial.chars().count();
        self.fit(count);
        let skip = count.saturating_sub(self.limit.saturating_sub(self.chars));
        let partial: String = partial.chars().skip(skip).collect();
        format!("{}{partial}", self.done)
    }
}

fn cut(
    text: &str,
    mut chars: usize,
    room: usize,
    allowed: impl Fn(usize) -> bool,
) -> (usize, usize) {
    let quarter = room.div_ceil(4).max(1);
    let (mut at, mut dropped) = (0, 0);
    while chars > room && at < text.len() {
        let from = text[at..]
            .char_indices()
            .nth(quarter)
            .map_or(text.len(), |(index, _)| at + index);
        let next = text.as_bytes()[from - 1..]
            .iter()
            .enumerate()
            .filter(|(_, byte)| **byte == b'\n')
            .map(|(index, _)| from + index)
            .find(|&index| allowed(index))
            .unwrap_or(text.len());
        let gone = text[at..next].chars().count();
        chars -= gone;
        dropped += gone;
        at = next;
    }
    (at, dropped)
}

fn clock(at: SystemTime) -> String {
    let seconds = at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let seconds = libc::time_t::try_from(seconds).unwrap_or_default();
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&seconds, &mut local) };
    format!(
        "{:02}:{:02}:{:02}",
        local.tm_hour, local.tm_min, local.tm_sec
    )
}

fn took(took: Duration) -> String {
    let seconds = took.as_secs();
    match seconds {
        0..60 => format!("{:.1} s", took.as_secs_f64()),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

pub fn entry(at: SystemTime, exit: Option<&Exit>, output: &str, cap: usize) -> String {
    let state = match exit {
        None => "running".to_string(),
        Some(exit) => {
            let status = match exit.status {
                Status::Code(code) => format!("exit {code}"),
                Status::Signal(signal) => format!("signal {signal}"),
                Status::Ended => "ended".to_string(),
                Status::Stopped => "stopped".to_string(),
            };
            format!("{status} after {}", took(exit.took))
        }
    };
    let output = output.strip_suffix('\n').unwrap_or(output);
    let longest = output
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    let header = format!("**{}** {state}\n{fence}text\n", clock(at));
    let room = cap.saturating_sub(header.chars().count() + fence.len() + 1);
    let (at, _) = cut(output, output.chars().count(), room, |_| true);
    match &output[at..] {
        "" => format!("{header}{fence}"),
        output => format!("{header}{output}\n{fence}"),
    }
}

pub fn title(name: &str) -> String {
    format!("# {name}")
}

pub fn below<'a>(text: &'a str, title: &str) -> Option<&'a str> {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    (first.trim_end() == title).then_some(rest)
}

pub fn room(title: Option<&str>, cap: usize) -> usize {
    cap.saturating_sub(title.map_or(0, |title| title.chars().count() + 2))
}

pub fn written(
    write: Write,
    title: Option<&str>,
    previous: &str,
    entry: &str,
    cap: usize,
) -> String {
    let head = title.map_or(String::new(), |title| format!("{title}\n\n"));
    let previous = title
        .and_then(|title| below(previous, title))
        .unwrap_or(previous)
        .trim_matches('\n');
    if write == Write::Replace || previous.is_empty() {
        return format!("{head}{entry}");
    }
    let room = room(title, cap).saturating_sub(entry.chars().count() + 2);
    let chars = previous.chars().count();
    let at = match chars > room {
        false => 0,
        true => {
            let lines = Lines::of(previous);
            let blocks = blocks(previous);
            let outside = |at: usize| {
                let line = lines.line(at);
                blocks
                    .iter()
                    .all(|block| !block.lines.contains(&line) || *block.lines.start() == line)
            };
            cut(previous, chars, room, outside).0
        }
    };
    match previous[at..].trim_start_matches('\n') {
        "" => format!("{head}{entry}"),
        kept => format!("{head}{kept}\n\n{entry}"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::tests::scratch;
    use std::sync::mpsc::{Receiver, channel};

    fn table() -> BTreeMap<String, Vec<String>> {
        BTreeMap::new()
    }

    fn interpreter(program: &str, args: &[&str]) -> Runner {
        Runner::Interpreter {
            program: program.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
        }
    }

    #[test]
    fn the_shebang_beats_the_language() {
        assert_eq!(
            runner("python", "#!/bin/sh\necho hi", &table()),
            Ok(Runner::Shebang)
        );
        assert_eq!(
            runner("Py", "print(1)", &table()),
            Ok(interpreter("python3", &[]))
        );
        let mut bench = Bench::new("shebang");
        let mut job = bench.job("#!/bin/sh\necho direct");
        job.runner = Runner::Shebang;
        let run = bench.runs.start(job, Sink::Note { cap: 4000 });
        assert_eq!(bench.exit(run).1, "direct\n");
    }

    #[test]
    fn an_unknown_language_has_no_runner() {
        let error = runner("cobol", "DISPLAY 'HI'", &table()).unwrap_err();
        assert!(error.contains("whiteboard.runners.cobol"), "{error}");
    }

    #[test]
    fn a_configured_runner_overrides_the_table() {
        let runners = BTreeMap::from([
            ("python".to_string(), vec!["uv".into(), "run".into()]),
            ("cobol".to_string(), vec!["cobc".into(), "-x".into()]),
            ("sh".to_string(), Vec::new()),
        ]);
        assert_eq!(
            runner("python", "print(1)", &runners),
            Ok(interpreter("uv", &["run"]))
        );
        assert_eq!(
            runner("cobol", "", &runners),
            Ok(interpreter("cobc", &["-x"]))
        );
        assert!(runner("sh", "echo", &runners).is_err());
        assert_eq!(
            runner("bash", "echo", &runners),
            Ok(interpreter("bash", &[]))
        );
    }

    struct Bench {
        root: PathBuf,
        runs: Runs,
        rx: Receiver<Msg>,
    }

    impl Bench {
        fn new(tag: &str) -> Self {
            let root = scratch(&format!("runs-{tag}"));
            std::fs::create_dir_all(root.join("work")).unwrap();
            let (tx, rx) = channel();
            Self {
                runs: Runs::new(root.join("runs"), tx),
                root,
                rx,
            }
        }

        fn job(&self, body: &str) -> Job {
            Job {
                runner: interpreter("sh", &[]),
                body: body.into(),
                dir: self.work(),
                env: vec![("DRIFTLY_NOTE".into(), "7".into())],
            }
        }

        fn work(&self) -> String {
            self.root.join("work").to_string_lossy().into_owned()
        }

        fn next(&self, run: u64) -> Update {
            match self.rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Msg::Run(from, update)) if from == run => update,
                _ => panic!("no update for run {run}"),
            }
        }

        fn started(&self, run: u64) -> u32 {
            match self.next(run) {
                Update::Started(pid) => pid,
                Update::Failed(error) => panic!("{error}"),
                other => panic!("{other:?}"),
            }
        }

        fn output_with(&self, run: u64, word: &str) -> String {
            loop {
                match self.next(run) {
                    Update::Output(text) if text.contains(word) => return text,
                    Update::Output(_) => {}
                    other => panic!("{other:?}"),
                }
            }
        }

        fn exit(&self, run: u64) -> (Exit, String) {
            loop {
                match self.next(run) {
                    Update::Exited(exit, output) => return (exit, output),
                    Update::Started(_) | Update::Output(_) => {}
                    Update::Failed(error) | Update::WriteFailed(error) => panic!("{error}"),
                }
            }
        }

        fn note(&mut self, body: &str) -> (Exit, String) {
            let run = self.runs.start(self.job(body), Sink::Note { cap: 4000 });
            self.exit(run)
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    pub(crate) fn gone(pid: u32) -> bool {
        let stat = format!("/proc/{pid}/stat");
        (0..100).any(|_| {
            let state = std::fs::read_to_string(&stat).unwrap_or_default();
            let dead = state
                .rsplit_once(") ")
                .is_none_or(|(_, rest)| rest.starts_with('Z'));
            if !dead {
                std::thread::sleep(Duration::from_millis(10));
            }
            dead
        })
    }

    #[test]
    fn stderr_and_stdout_keep_their_order() {
        let mut bench = Bench::new("order");
        let (exit, output) = bench.note("echo a; echo b >&2; echo c; echo d >&2; exit 3");
        assert_eq!(exit.status, Status::Code(3));
        assert_eq!(output, "a\nb\nc\nd\n");
    }

    #[test]
    fn a_missing_working_directory_fails_to_start() {
        let mut bench = Bench::new("missing");
        let mut job = bench.job("echo");
        job.dir = bench.root.join("nowhere").to_string_lossy().into_owned();
        let run = bench.runs.start(job, Sink::Note { cap: 4000 });
        match bench.next(run) {
            Update::Failed(error) => assert!(error.contains("nowhere"), "{error}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn stopping_kills_the_whole_group() {
        let mut bench = Bench::new("group");
        let run = bench.runs.start(
            bench.job("sleep 30 &\necho \"child $!\"\nwait"),
            Sink::Note { cap: 4000 },
        );
        let leader = bench.started(run);
        let text = bench.output_with(run, "child");
        let child: u32 = text.trim().trim_start_matches("child ").parse().unwrap();
        let now = Instant::now();
        bench.runs.stop_all(now);
        assert_eq!(bench.runs.due(), Some(now + GRACE));
        let (exit, _) = bench.exit(run);
        assert_eq!(exit.status, Status::Signal(libc::SIGTERM));
        assert!(gone(leader) && gone(child));
    }

    #[test]
    fn a_process_ignoring_sigterm_is_killed_after_the_grace() {
        let mut bench = Bench::new("grace");
        let run = bench.runs.start(
            bench.job("trap '' TERM\necho ready\nsleep 30"),
            Sink::Note { cap: 4000 },
        );
        bench.started(run);
        bench.output_with(run, "ready");
        let now = Instant::now();
        bench.runs.stop(run, now);
        bench.runs.stop_due(now + GRACE / 2);
        assert_eq!(bench.runs.due(), Some(now + GRACE));
        assert!(bench.rx.recv_timeout(Duration::from_millis(200)).is_err());
        bench.runs.stop_due(now + GRACE);
        assert_eq!(bench.runs.due(), None);
        let (exit, _) = bench.exit(run);
        assert_eq!(exit.status, Status::Signal(libc::SIGKILL));
    }

    #[test]
    fn the_script_file_is_removed_when_the_run_ends() {
        let mut bench = Bench::new("script");
        let (_, output) = bench.note("ls \"$0\"; echo \"$DRIFTLY_NOTE\"; pwd");
        let script = bench.runs.dir.join(format!("{}-1", std::process::id()));
        assert_eq!(
            output,
            format!("{}\n7\n{}\n", script.display(), bench.work())
        );
        assert!(!script.exists());
        let mode = std::fs::metadata(&bench.runs.dir).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o700
        );
    }

    #[test]
    fn a_file_target_gets_raw_bytes_and_append_keeps_the_old_ones() {
        let mut bench = Bench::new("file");
        let path = output_path("out.txt", &bench.work()).unwrap();
        assert_eq!(path, format!("{}/out.txt", bench.work()));
        let mut write = |body: &str, write: Write| {
            let sink = Sink::File {
                path: path.clone(),
                write,
            };
            let run = bench.runs.start(bench.job(body), sink);
            assert_eq!(bench.exit(run).1, "");
            std::fs::read(&path).unwrap()
        };
        assert_eq!(
            write("printf '\\033[1mbold\\r\\n'", Write::Replace),
            b"\x1b[1mbold\r\n"
        );
        assert_eq!(write("echo more", Write::Append), b"\x1b[1mbold\r\nmore\n");
        assert_eq!(write("echo fresh", Write::Replace), b"fresh\n");
    }

    #[test]
    fn the_terminal_wrapper_reports_pid_and_status() {
        let mut bench = Bench::new("terminal");
        let job = bench.job("echo \"$DRIFTLY_NOTE\" > seen; exit 4");
        let cmd = ["env".to_string()];
        let run = bench.runs.start_in_terminal(job, &cmd, &[]).unwrap();
        let pid = bench.started(run);
        assert!(pid > 1);
        let (exit, output) = bench.exit(run);
        assert_eq!((exit.status, output.as_str()), (Status::Code(4), ""));
        let seen = std::fs::read_to_string(bench.root.join("work/seen")).unwrap();
        assert_eq!(seen, "7\n");
        assert_eq!(std::fs::read_dir(&bench.runs.dir).unwrap().count(), 0);
    }

    fn cleaned(chunks: &[&[u8]]) -> String {
        let mut tail = Tail::new(4000);
        for chunk in chunks {
            tail.take(chunk);
        }
        tail.text()
    }

    #[test]
    fn color_codes_are_stripped() {
        assert_eq!(
            cleaned(&[
                b"\x1b[1;31mred\x1b[0m plain\n",
                b"\x1b]0;title\x07\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\n",
                b"\x1b(Bcharset \x1b[",
                b"2Kcleared\x07\n",
            ]),
            "red plain\nlink\ncharset cleared\n"
        );
    }

    #[test]
    fn a_carriage_return_keeps_the_last_state() {
        assert_eq!(
            cleaned(&[b"10%\r50%\r", b"100%\r\ndone\r", b"\nwin\r\n"]),
            "100%\ndone\nwin\n"
        );
        assert_eq!(cleaned(&[b"a\rb\rlast"]), "last");
    }

    #[test]
    fn invalid_utf8_is_kept_lossily() {
        assert_eq!(
            cleaned(&[b"caf\xc3", b"\xa9 \xff ok\n"]),
            "caf\u{e9} \u{fffd} ok\n"
        );
    }

    #[test]
    fn the_tail_trims_a_quarter_at_a_time_on_line_boundaries() {
        let mut tail = Tail::new(40);
        for line in 0..6 {
            tail.take(format!("line {line:02}\n").as_bytes());
        }
        let trimmed = tail.text();
        assert_eq!(trimmed, "line 02\nline 03\nline 04\nline 05\n");
        tail.take(b"line 06\n");
        let appended = tail.text();
        assert!(appended.starts_with(&trimmed) && appended.ends_with("line 06\n"));
        tail.take(&[b'x'; 100]);
        assert_eq!(tail.text(), "x".repeat(40));
    }

    #[test]
    fn a_backtick_run_lengthens_the_fence() {
        let at = SystemTime::now();
        let exit = Exit {
            status: Status::Code(0),
            took: Duration::from_millis(1500),
        };
        let shown = entry(at, Some(&exit), "a ```` b\n", 4000);
        assert_eq!(
            shown,
            format!(
                "**{}** exit 0 after 1.5 s\n`````text\na ```` b\n`````",
                clock(at)
            )
        );
        assert_eq!(
            entry(at, None, "", 4000),
            format!("**{}** running\n```text\n```", clock(at))
        );
        let long = entry(at, None, &"line\n".repeat(100), 100);
        assert!(long.chars().count() <= 100 && long.ends_with("line\n```"));
    }

    #[test]
    fn appending_drops_old_entries_without_splitting_a_block() {
        assert_eq!(written(Write::Replace, None, "old", "new", 100), "new");
        assert_eq!(written(Write::Append, None, "", "new", 100), "new");
        let old = "**1** exit 0\n```text\na\nb\nc\n```\n**2** exit 0\n```text\nd\n```\n";
        assert_eq!(
            written(Write::Append, None, old, "new", 1000),
            format!("{}\n\nnew", old.trim_end())
        );
        assert_eq!(
            written(Write::Append, None, old, "new", 40),
            "**2** exit 0\n```text\nd\n```\n\nnew"
        );
    }

    #[test]
    fn the_title_stays_above_every_trim_and_counts_toward_the_cap() {
        let title = title("log");
        let old = "# log  \n\n**1** exit 0\n```text\na\nb\nc\n```\n\n**2** exit 0\n```text\nd\n```";
        assert_eq!(
            written(Write::Replace, Some(&title), old, "new", 1000),
            "# log\n\nnew"
        );
        assert_eq!(
            written(Write::Append, Some(&title), old, "new", 1000),
            format!("# log\n\n{}\n\nnew", &old[9..])
        );
        let trimmed = written(Write::Append, Some(&title), old, "new", 47);
        assert_eq!(trimmed, "# log\n\n**2** exit 0\n```text\nd\n```\n\nnew");
        assert!(trimmed.chars().count() <= 47);
        assert_eq!(
            written(Write::Append, Some(&title), old, "new", 20),
            "# log\n\nnew"
        );
        let at = SystemTime::now();
        let long = entry(at, None, &"line\n".repeat(100), room(Some(&title), 100));
        let page = written(Write::Replace, Some(&title), "", &long, 100);
        assert!(
            page.starts_with("# log\n\n**") && page.chars().count() <= 100,
            "{page}"
        );
    }

    #[test]
    fn a_target_without_its_title_gets_it_on_top() {
        let title = title("log");
        assert_eq!(
            written(Write::Append, Some(&title), "old notes\n", "new", 1000),
            "# log\n\nold notes\n\nnew"
        );
        assert_eq!(
            written(Write::Append, Some(&title), "# logs\nkept", "new", 1000),
            "# log\n\n# logs\nkept\n\nnew"
        );
        assert_eq!(
            written(Write::Append, Some(&title), "", "new", 1000),
            "# log\n\nnew"
        );
        assert_eq!(below("# log\t\nrest", "# log"), Some("rest"));
        assert_eq!(below("# log", "# log"), Some(""));
        assert_eq!(below(" # log\nrest", "# log"), None);
    }
}
