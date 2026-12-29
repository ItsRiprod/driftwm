use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use driftly_core::fence::{self, Redirect, RunBlock, Target as Out, Write};
use driftly_core::markdown::Lines;
use driftly_core::model::{
    Anchor, Id, MAX_FILE_TEXT, MAX_TEXT, NoteStyle, Point, Rect, RunMark, RunState, Shape,
};
use driftly_core::protocol::{Request, Resolved, Response, Typed};
use serde_json::{Value, json};

use super::links::Placed;
use super::{Session, respond};
use crate::command::{ArrowArgs, BlockRef, NoteArgs, Target};
use crate::daemon::Responder;
use crate::runs::{Job, Runs, Sink, Status, Update};

const ARMED: Duration = Duration::from_secs(3);
const GAP: f64 = 48.0;

type Key = (Id, usize);

pub(super) struct Wanted {
    pub id: Id,
    pub block: usize,
    pub term: bool,
    pub yes: bool,
}

pub(super) struct Page {
    file: Option<String>,
    title: Option<String>,
    write: Write,
    cap: usize,
    temp: bool,
}

impl Page {
    fn text(&self, previous: &str, shown: &str) -> String {
        let title = self.title.as_deref();
        let entry = crate::runs::entry(shown, crate::runs::room(title, self.cap));
        crate::runs::written(self.write, title, previous, &entry, self.cap)
    }
}

struct Output {
    note: Id,
    page: Page,
    previous: String,
    shown: String,
    seen: HashSet<u64>,
}

impl Output {
    fn text(&self, shown: &str) -> String {
        self.page.text(&self.previous, shown)
    }
}

struct Active {
    run: u64,
    key: Key,
    started: SystemTime,
    pid: Option<u32>,
    target: Option<String>,
    output: Option<Output>,
    stopped: bool,
    error: Option<String>,
    gone: bool,
    orphan: bool,
}

impl Active {
    fn live(&self) -> bool {
        !self.gone && !self.orphan
    }
}

struct Seen {
    info: String,
    body: String,
    count: usize,
    text: u64,
}

impl Seen {
    fn of(block: &RunBlock, count: usize, text: u64) -> Self {
        Self {
            info: block.info.clone(),
            body: block.body.clone(),
            count,
            text,
        }
    }

    fn found(&self, ordinal: usize, blocks: &[RunBlock]) -> Option<usize> {
        if blocks.len() == self.count {
            return (ordinal < blocks.len()).then_some(ordinal);
        }
        let same = |block: &&RunBlock| block.info == self.info && block.body == self.body;
        blocks
            .get(ordinal)
            .filter(same)
            .or_else(|| blocks.iter().find(same))
            .map(|block| block.ordinal)
    }
}

struct Last {
    state: RunState,
    started: SystemTime,
    target: Option<String>,
    status: Option<Status>,
    error: Option<String>,
}

struct Waiting {
    text: String,
    file: Option<String>,
    seen: Option<HashSet<u64>>,
}

pub(super) struct Launch {
    key: Key,
    job: Job,
    page: Page,
    reply: Option<Responder>,
}

impl Launch {
    pub(super) fn reply(&self) -> Option<&Responder> {
        self.reply.as_ref()
    }
}

pub(super) struct Ledger {
    runner: Runs,
    active: Vec<Active>,
    last: HashMap<Key, Last>,
    armed: HashMap<Key, Instant>,
    temps: HashMap<Key, Id>,
    seen: HashMap<Key, Seen>,
    waiting: HashMap<Id, Waiting>,
    pub(super) closing: bool,
}

fn stamp(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn named(key: Key) -> String {
    format!("{}:{}", key.0, key.1 + 1)
}

fn rekey<V>(map: &mut HashMap<Key, V>, moved: &impl Fn(Key) -> Option<Option<Key>>) {
    *map = std::mem::take(map)
        .into_iter()
        .filter_map(|(key, value)| match moved(key) {
            None => Some((key, value)),
            Some(new) => new.map(|new| (new, value)),
        })
        .collect();
}

fn unix(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub(super) fn first_line(body: &str) -> &str {
    body.lines()
        .skip_while(|line| line.starts_with("#!"))
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}

pub(super) fn answer_run(reply: Option<&Responder>, result: Result<Option<Value>, String>) {
    match (result, reply) {
        (Ok(Some(value)), Some(reply)) => respond(reply, Ok(value)),
        (Ok(_), _) => {}
        (Err(error), Some(reply)) => respond(reply, Err(error)),
        (Err(error), None) => respond(&Responder::Notify, Err(error)),
    }
}

impl Ledger {
    pub(super) fn new(runner: Runs) -> Self {
        Self {
            runner,
            active: Vec::new(),
            last: HashMap::new(),
            armed: HashMap::new(),
            temps: HashMap::new(),
            seen: HashMap::new(),
            waiting: HashMap::new(),
            closing: false,
        }
    }

    fn index(&self, key: Key) -> Option<usize> {
        self.active
            .iter()
            .position(|active| active.key == key && active.live())
    }

    fn state(&self, key: Key) -> Option<RunState> {
        if self.index(key).is_some() {
            return Some(RunState::Running);
        }
        if self.armed.contains_key(&key) {
            return Some(RunState::Armed);
        }
        self.last.get(&key).map(|last| last.state)
    }

    fn keys(&self) -> Vec<Key> {
        let mut keys: Vec<Key> = self
            .active
            .iter()
            .filter(|active| active.live())
            .map(|active| active.key)
            .chain(self.armed.keys().copied())
            .chain(self.last.keys().copied())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    pub(super) fn marks(&self, id: Id) -> Vec<RunMark> {
        self.keys()
            .into_iter()
            .filter(|key| key.0 == id)
            .filter_map(|key| {
                Some(RunMark {
                    block: key.1,
                    state: self.state(key)?,
                })
            })
            .collect()
    }

    pub(super) fn tail(&self, id: Id) -> bool {
        self.active.iter().any(|active| {
            !active.gone
                && active
                    .output
                    .as_ref()
                    .is_some_and(|output| output.note == id)
        })
    }

    pub(super) fn quick(&self) -> Vec<String> {
        self.active
            .iter()
            .filter(|active| !active.gone)
            .filter_map(|active| active.output.as_ref()?.page.file.clone())
            .collect()
    }

    pub(super) fn running_blocks(&self, id: Id) -> Vec<usize> {
        self.active
            .iter()
            .filter(|active| active.live() && active.key.0 == id)
            .map(|active| active.key.1)
            .collect()
    }

    pub(super) fn watching(&self) -> bool {
        !self.seen.is_empty()
    }

    pub(super) fn busy(&self) -> bool {
        !self.active.is_empty()
    }

    pub(super) fn due(&self) -> impl Iterator<Item = Instant> {
        self.runner
            .due()
            .into_iter()
            .chain(self.armed.values().copied())
    }

    pub(super) fn stop_due(&mut self, now: Instant) {
        self.runner.stop_due(now);
    }

    fn stop(&mut self, index: usize, now: Instant) {
        let active = &mut self.active[index];
        active.stopped = true;
        self.runner.stop(active.run, now);
    }

    pub(super) fn leave(&mut self, now: Instant) {
        for active in &mut self.active {
            active.gone = true;
            active.stopped = true;
        }
        self.runner.stop_all(now);
        self.last.clear();
        self.armed.clear();
        self.temps.clear();
        self.seen.clear();
        self.waiting.clear();
    }

    fn forget_output(&mut self, note: Id) -> bool {
        let mut writing = self.waiting.remove(&note).is_some();
        for active in &mut self.active {
            if active
                .output
                .as_ref()
                .is_some_and(|output| output.note == note)
            {
                active.output = None;
                writing = true;
            }
        }
        self.temps.retain(|_, temp| *temp != note);
        writing
    }

    fn remap(
        &mut self,
        moves: &[(Key, Option<usize>)],
        blocks: &[RunBlock],
        text: u64,
        now: Instant,
    ) {
        let moved = |key: Key| {
            moves
                .iter()
                .find(|(old, _)| *old == key)
                .map(|(_, new)| new.map(|new| (key.0, new)))
        };
        let mut lost = Vec::new();
        for (index, active) in self.active.iter_mut().enumerate() {
            match moved(active.key).filter(|_| active.live()) {
                None => {}
                Some(Some(new)) => active.key = new,
                Some(None) => {
                    active.orphan = true;
                    lost.push(index);
                }
            }
        }
        for index in lost {
            self.stop(index, now);
        }
        rekey(&mut self.last, &moved);
        rekey(&mut self.armed, &moved);
        rekey(&mut self.temps, &moved);
        rekey(&mut self.seen, &moved);
        for (old, new) in moves {
            if let Some(block) = new.and_then(|new| blocks.get(new)) {
                self.seen
                    .insert((old.0, block.ordinal), Seen::of(block, blocks.len(), text));
            }
        }
        self.unused();
    }

    fn unused(&mut self) {
        let used: HashSet<Key> = self
            .active
            .iter()
            .filter(|active| active.live())
            .map(|active| active.key)
            .chain(self.last.keys().copied())
            .chain(self.armed.keys().copied())
            .chain(self.temps.keys().copied())
            .collect();
        self.seen.retain(|key, _| used.contains(key));
    }
}

impl Session {
    pub(super) fn run_wanted(&mut self, id: Id, block: usize) -> Result<(), String> {
        if let Some(index) = self.runs.index((id, block)) {
            self.runs.stop(index, Instant::now());
            return Ok(());
        }
        let started = match self.typing == Some(id) {
            true => match self.typed(id)? {
                Some(typed) => self.start_typed(typed, block, false, false, None),
                None => Err(format!(
                    "note {id} is no longer being typed in; run it again"
                )),
            },
            false => {
                let wanted = Wanted {
                    id,
                    block,
                    term: false,
                    yes: false,
                };
                self.run_block(wanted, None)
            }
        };
        answer_run(None, started);
        Ok(())
    }

    fn typed(&mut self, id: Id) -> Result<Option<Typed>, String> {
        match self.compositor.request(&Request::Typing)? {
            Response::Typing { typing } => Ok(typing.filter(|typed| typed.id == id)),
            _ => Err("bad reply from driftwm".into()),
        }
    }

    fn start_typed(
        &mut self,
        typed: Typed,
        block: usize,
        term: bool,
        yes: bool,
        reply: Option<Responder>,
    ) -> Result<Option<Value>, String> {
        self.refuse_broken(typed.id, "run it")?;
        let wanted = Wanted {
            id: typed.id,
            block,
            term,
            yes,
        };
        self.start_block(wanted, Some(typed.text), reply)
    }

    pub(super) fn run_command(
        &mut self,
        block: Option<BlockRef>,
        term: bool,
        yes: bool,
        reply: &Responder,
    ) -> Result<Option<Value>, String> {
        if block.is_none()
            && let Some(id) = self.typing
            && let Some(typed) = self.typed(id)?
        {
            let line = Lines::of(&typed.text).line(typed.cursor.min(typed.text.len()));
            let found = fence::run_blocks(&typed.text)
                .into_iter()
                .find(|run| run.lines.contains(&line))
                .ok_or("the cursor is not in a run block")?;
            return self.start_typed(typed, found.ordinal, term, yes, Some(reply.clone()));
        }
        let id = match block {
            Some(block) => block.id,
            None => self.single(Target::Selected, "run")?,
        };
        let block = match block.and_then(|block| block.block) {
            Some(block) => block,
            None => self.only_block(id)?,
        };
        let wanted = Wanted {
            id,
            block,
            term,
            yes,
        };
        self.run_block(wanted, Some(reply.clone()))
    }

    fn only_block(&self, id: Id) -> Result<usize, String> {
        let text = self
            .board
            .object(id)
            .and_then(|object| object.shape.text())
            .ok_or_else(|| format!("there is no annotation {id}"))?;
        match &fence::run_blocks(text)[..] {
            [] => Err(format!("annotation {id} has no run block")),
            [only] => Ok(only.ordinal),
            many => {
                let listed: Vec<String> = many
                    .iter()
                    .map(|run| format!("{} ({})", named((id, run.ordinal)), first_line(&run.body)))
                    .collect();
                Err(format!(
                    "note {id} has {} run blocks; name one: {}",
                    many.len(),
                    listed.join(", ")
                ))
            }
        }
    }

    pub(super) fn stop_command(
        &mut self,
        block: Option<BlockRef>,
        all: bool,
    ) -> Result<Value, String> {
        let only = match (all, block) {
            (true, _) => None,
            (false, Some(block)) => Some(block),
            (false, None) => Some(BlockRef {
                id: self.single(Target::Selected, "stop")?,
                block: None,
            }),
        };
        let picked = |key: Key| {
            only.is_none_or(|only| only.id == key.0 && only.block.is_none_or(|n| n == key.1))
        };
        let indices: Vec<usize> = (0..self.runs.active.len())
            .filter(|index| {
                let active = &self.runs.active[*index];
                !active.gone && picked(active.key)
            })
            .collect();
        if indices.is_empty() {
            return Err(match only {
                None => "nothing is running".into(),
                Some(BlockRef { id, block: None }) => format!("note {id} has nothing running"),
                Some(BlockRef {
                    id,
                    block: Some(block),
                }) => format!("{} is not running", named((id, block))),
            });
        }
        let now = Instant::now();
        let stopped: Vec<String> = indices
            .iter()
            .map(|index| named(self.runs.active[*index].key))
            .collect();
        for index in indices {
            self.runs.stop(index, now);
        }
        Ok(json!({ "stopped": stopped }))
    }

    pub(super) fn runs_list(&self) -> Value {
        let listed: Vec<Value> = self
            .runs
            .keys()
            .into_iter()
            .map(|key| {
                let active = self.runs.index(key).map(|index| &self.runs.active[index]);
                let last = self.runs.last.get(&key);
                let (code, signal) = match last.and_then(|last| last.status) {
                    Some(Status::Code(code)) => (Some(code), None),
                    Some(Status::Signal(signal)) => (None, Some(signal)),
                    Some(Status::Ended) | None => (None, None),
                };
                json!({
                    "id": key.0,
                    "block": key.1 + 1,
                    "state": self.runs.state(key),
                    "pid": active.and_then(|active| active.pid),
                    "started": active.map(|active| active.started).or(last.map(|last| last.started)).map(unix),
                    "target": active.map(|active| &active.target).or(last.map(|last| &last.target)),
                    "exit": code,
                    "signal": signal,
                    "error": active.and_then(|active| active.error.as_ref()).or(last.and_then(|last| last.error.as_ref())),
                })
            })
            .collect();
        Value::Array(listed)
    }

    pub(super) fn start_block(
        &mut self,
        wanted: Wanted,
        typed: Option<String>,
        reply: Option<Responder>,
    ) -> Result<Option<Value>, String> {
        if self.runs.closing {
            return Err("the daemon is stopping".into());
        }
        let key = (wanted.id, wanted.block);
        let object = self
            .board
            .object(wanted.id)
            .ok_or_else(|| format!("there is no annotation {}", wanted.id))?;
        let file = object.shape.file().map(str::to_string);
        let text = match (&object.shape, typed) {
            (Shape::Note { .. }, Some(typed)) => typed,
            (Shape::Note { text, .. }, None) => text.clone(),
            _ => return Err(format!("annotation {} is not a note", wanted.id)),
        };
        let blocks = fence::run_blocks(&text);
        let count = blocks.len();
        let found = blocks
            .into_iter()
            .find(|run| run.ordinal == wanted.block)
            .ok_or_else(|| format!("{} is not a run block", named(key)))?;
        let seen = Seen::of(&found, count, stamp(&text));
        let spec = found
            .spec
            .map_err(|error| format!("run block {}: {error}", named(key)))?;
        let runner = crate::runs::runner(&spec.lang, &found.body, &self.config.runners)?;
        if self.runs.index(key).is_some() {
            return Err(format!(
                "{} is already running; stop it with: driftly stop {}",
                named(key),
                named(key)
            ));
        }
        self.runs.seen.insert(key, seen);
        let now = Instant::now();
        if spec.confirm
            && !wanted.yes
            && self
                .runs
                .armed
                .remove(&key)
                .is_none_or(|until| until <= now)
        {
            self.runs.armed.insert(key, now + ARMED);
            self.sync()?;
            return Ok(Some(json!({
                "id": key.0,
                "block": key.1 + 1,
                "armed": format!("run it again within {} s to start it", ARMED.as_secs()),
            })));
        }
        let terminal = match wanted.term || spec.term {
            false => None,
            true if spec.redirect.is_some() => {
                return Err("a block that writes to a target cannot run in a terminal".into());
            }
            true => Some(
                self.config
                    .terminal
                    .clone()
                    .ok_or("set whiteboard.terminal to run a block in a terminal")?,
            ),
        };
        let dir = match file
            .as_deref()
            .and_then(|file| Path::new(file).parent())
            .and_then(Path::to_str)
        {
            Some(dir) => dir.to_string(),
            None => crate::paths::expand("~")?,
        };
        let shown = self.query().unwrap_or_default();
        let bounds = self.bounds_in(&shown, wanted.id).ok();
        let env = self.run_env(wanted.id, file.as_deref(), bounds);
        let mut job = Job {
            runner,
            body: found.body,
            dir,
            env,
        };
        if let Some(terminal) = terminal {
            let run = self
                .runs
                .runner
                .start_in_terminal(job, &terminal.cmd, &terminal.exec)?;
            return self.began(key, run, Some("terminal".into()), None);
        }
        let Some(Redirect { write, target }) = spec.redirect else {
            let sink = Sink::File {
                path: "/dev/null".into(),
                write: Write::Append,
            };
            let run = self.runs.runner.start(job, sink);
            return self.began(key, run, None, None);
        };
        let (name, temp, label) = match target {
            Out::Path(raw) => {
                let path = crate::runs::output_path(&raw, &job.dir)?;
                job.env.push(("DRIFTLY_OUTPUT".into(), path.clone()));
                let sink = Sink::File {
                    path: path.clone(),
                    write,
                };
                let run = self.runs.runner.start(job, sink);
                return self.began(key, run, Some(path), None);
            }
            Out::File(name) => {
                let folder = match file.as_deref().and_then(|file| Path::new(file).parent()) {
                    Some(folder) => folder.to_path_buf(),
                    None => self.config.output_dir.clone(),
                };
                let folder = folder.to_str().ok_or("the output path is not UTF-8")?;
                let name = match name.ends_with(".md") {
                    true => name,
                    false => format!("{name}.md"),
                };
                let path = crate::runs::output_path(&name, folder)?;
                driftly_core::model::valid_file(&path)?;
                job.env.push(("DRIFTLY_OUTPUT".into(), path.clone()));
                if let Some(reason) = self.unusable_file(&path) {
                    return Err(format!("cannot write {path}: {reason}"));
                }
                let stem = Path::new(&path)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or_default();
                let page = Page {
                    file: Some(path.clone()),
                    title: Some(crate::runs::title(stem)),
                    write,
                    cap: MAX_FILE_TEXT,
                    temp: false,
                };
                let known = self
                    .board
                    .objects
                    .iter()
                    .find(|object| object.shape.file() == Some(path.as_str()))
                    .map(|object| object.id);
                if let Some(note) = known {
                    let output = self.output(note, page, false);
                    let run = self
                        .runs
                        .runner
                        .start(job, Sink::Note { cap: MAX_FILE_TEXT });
                    return self.began(key, run, Some(path), Some(output));
                }
                let made = |e: std::io::Error| format!("cannot create {path}: {e}");
                if let Some(folder) = Path::new(&path).parent() {
                    std::fs::create_dir_all(folder).map_err(made)?;
                }
                if !Path::new(&path).exists() {
                    crate::board::write_atomically(Path::new(&path), b"", true).map_err(made)?;
                }
                let at = self.column(wanted.id, bounds, &shown)?;
                let args = self.output_note(wanted.id, at, Some(path), None);
                let launch = Launch {
                    key,
                    job,
                    page,
                    reply,
                };
                return self.note_file(args, Placed::Output(Box::new(launch)));
            }
            Out::Temp(None) => (None, true, "temp".to_string()),
            Out::Temp(Some(name)) => {
                let label = format!("temp:{name}");
                (Some(name), true, label)
            }
            Out::Note(name) => {
                let label = format!("note:{name}");
                (Some(name), false, label)
            }
        };
        let page = Page {
            file: None,
            title: name.as_deref().map(crate::runs::title),
            write,
            cap: MAX_TEXT,
            temp,
        };
        let kept = match &page.title {
            None => self.runs.temps.get(&key).copied().filter(|note| {
                self.board
                    .object(*note)
                    .is_some_and(|object| matches!(object.shape, Shape::Note { file: None, .. }))
            }),
            Some(title) => self.titled(title, wanted.id),
        };
        let (note, fresh) = match kept {
            Some(note) => (note, false),
            None => {
                let at = self.column(wanted.id, bounds, &shown)?;
                let text = page.text("", "");
                let args = self.output_note(wanted.id, at, None, Some(text));
                (self.place_output(wanted.id, args)?, true)
            }
        };
        if page.title.is_none() {
            self.runs.temps.insert(key, note);
        }
        let output = self.output(note, page, fresh);
        let run = self.runs.runner.start(job, Sink::Note { cap: MAX_TEXT });
        self.began(key, run, Some(label), Some(output))
    }

    fn titled(&self, title: &str, source: Id) -> Option<Id> {
        self.board
            .objects
            .iter()
            .filter(|object| object.id != source && object.shape.file().is_none())
            .filter(|object| match &object.shape {
                Shape::Note { text, .. } => crate::runs::below(text, title).is_some(),
                _ => false,
            })
            .map(|object| object.id)
            .min()
    }

    pub(super) fn column(
        &self,
        source: Id,
        bounds: Option<Rect>,
        shown: &[Resolved],
    ) -> Result<Point, String> {
        let bounds = bounds
            .ok_or_else(|| format!("note {source} is not shown, so its output has no place"))?;
        let (wrap, max_height) = self.config.file_note_fit();
        let size = [wrap.unwrap_or(bounds.w), max_height.unwrap_or(bounds.h)];
        let obstacles: Vec<Rect> = shown
            .iter()
            .filter(|item| {
                self.board
                    .object(item.id)
                    .is_none_or(|object| !matches!(object.shape, Shape::Connector { .. }))
            })
            .filter_map(|item| item.bounds)
            .filter(|obstacle| !obstacle.contains_rect(&bounds))
            .collect();
        Ok(column(bounds, size, &obstacles))
    }

    pub(super) fn output_placed(
        &mut self,
        launch: Launch,
        placed: &Value,
        selected: Vec<Id>,
    ) -> Result<Option<Value>, String> {
        let note = placed["id"]
            .as_u64()
            .ok_or("the output note was not placed")?;
        self.join_output(launch.key.0, note, selected)?;
        if self.runs.index(launch.key).is_some() {
            return Err(format!("{} is already running", named(launch.key)));
        }
        let target = launch.page.file.clone();
        let output = self.output(note, launch.page, false);
        let sink = Sink::Note { cap: MAX_FILE_TEXT };
        let run = self.runs.runner.start(launch.job, sink);
        self.began(launch.key, run, target, Some(output))
    }

    pub(super) fn output_note(
        &self,
        source: Id,
        at: Point,
        file: Option<String>,
        text: Option<String>,
    ) -> NoteArgs {
        let source = self.board.object(source);
        let (wrap, max_height) = self.config.file_note_fit();
        let extent =
            |extent: Option<f64>| extent.map_or("auto".into(), |extent| extent.to_string());
        NoteArgs {
            at: Some(at),
            window: None,
            text,
            style: match source.map(|object| &object.shape) {
                Some(Shape::Note { style, .. }) => *style,
                _ => NoteStyle::Plain,
            },
            size: source
                .and_then(|object| object.font)
                .map(|font| font.to_string()),
            color: source.map(|object| object.color.to_string()),
            layer: None,
            wrap: Some(extent(wrap)),
            max_height: Some(extent(max_height)),
            file,
        }
    }

    fn place_output(&mut self, source: Id, args: NoteArgs) -> Result<Id, String> {
        let selected = self.selection.clone();
        let placed = self.note(args)?;
        let note = placed["id"]
            .as_u64()
            .ok_or("the output note was not placed")?;
        self.join_output(source, note, selected)?;
        Ok(note)
    }

    pub(super) fn join_output(
        &mut self,
        source: Id,
        note: Id,
        selected: Vec<Id>,
    ) -> Result<(), String> {
        let arrow = ArrowArgs {
            ends: Some((Anchor::Item(source), Anchor::Item(note))),
            route: None,
            heads: None,
            dashed: false,
            label: None,
            color: self
                .board
                .object(source)
                .map(|object| object.color.to_string()),
            width: None,
            layer: None,
        };
        self.arrow(arrow, Responder::Notify)?;
        self.history.forget();
        self.selection = selected;
        self.sync()
    }

    fn output(&self, note: Id, page: Page, fresh: bool) -> Output {
        let text = self
            .board
            .object(note)
            .and_then(|object| object.shape.text())
            .unwrap_or_default()
            .to_string();
        Output {
            note,
            page,
            seen: HashSet::from([stamp(&text)]),
            previous: match fresh {
                true => String::new(),
                false => text,
            },
            shown: String::new(),
        }
    }

    fn run_env(
        &mut self,
        id: Id,
        file: Option<&str>,
        bounds: Option<Rect>,
    ) -> Vec<(String, String)> {
        let mut env = vec![
            ("DRIFTLY_NOTE".to_string(), id.to_string()),
            ("DRIFTLY_BOARD".to_string(), self.name.clone()),
        ];
        if let Some(file) = file {
            env.push(("DRIFTLY_NOTE_FILE".into(), file.to_string()));
        }
        if let Some(frame) = bounds.and_then(|bounds| self.frame_of(&bounds)) {
            env.push(("DRIFTLY_FRAME".into(), frame.title));
            if let Some(number) = frame.number {
                env.push(("DRIFTLY_FRAME_NUMBER".into(), number.to_string()));
            }
        }
        env
    }

    fn began(
        &mut self,
        key: Key,
        run: u64,
        target: Option<String>,
        output: Option<Output>,
    ) -> Result<Option<Value>, String> {
        self.runs.last.remove(&key);
        let note = output.as_ref().map(|output| output.note);
        self.runs.active.push(Active {
            run,
            key,
            started: SystemTime::now(),
            pid: None,
            target: target.clone(),
            output,
            stopped: false,
            error: None,
            gone: false,
            orphan: false,
        });
        self.show_output(self.runs.active.len() - 1, "");
        self.sync()?;
        Ok(Some(json!({
            "id": key.0,
            "block": key.1 + 1,
            "target": target,
            "note": note,
        })))
    }

    pub fn run_update(&mut self, run: u64, update: Update) {
        let Some(index) = self.runs.active.iter().position(|active| active.run == run) else {
            return;
        };
        match update {
            Update::Started(pid) => self.runs.active[index].pid = Some(pid),
            Update::Output(shown) => self.show_output(index, &shown),
            Update::WriteFailed(error) => {
                self.runs.active[index].error.get_or_insert(error);
                self.runs.runner.stop(run, Instant::now());
            }
            Update::Failed(error) => {
                self.runs.active[index].error.get_or_insert(error.clone());
                self.end_run(index, None, &format!("{error}\n"));
            }
            Update::Exited(status, shown) => self.end_run(index, Some(status), &shown),
        }
    }

    fn holds(&self, output: &Output) -> bool {
        self.board.object(output.note).is_some_and(|object| {
            matches!(object.shape, Shape::Note { .. })
                && object.shape.file() == output.page.file.as_deref()
        })
    }

    fn show_output(&mut self, index: usize, shown: &str) {
        let active = &self.runs.active[index];
        let Some(output) = active.output.as_ref().filter(|_| !active.gone) else {
            return;
        };
        if !self.holds(output) {
            self.runs.forget_output(output.note);
            return;
        }
        let text = output.text(shown);
        let (note, file) = (output.note, output.page.file.clone());
        if let Some(output) = self.runs.active[index].output.as_mut() {
            output.seen.insert(stamp(&text));
            output.shown = shown.to_string();
        }
        if self.typing == Some(note) {
            let waiting = Waiting {
                text,
                file,
                seen: None,
            };
            self.runs.waiting.insert(note, waiting);
            return;
        }
        self.put_output(note, file.as_deref(), text);
    }

    fn put_output(&mut self, note: Id, file: Option<&str>, text: String) {
        let Some(object) = self.board.object_mut(note) else {
            return;
        };
        if object.shape.text() == Some(text.as_str()) {
            return;
        }
        object.shape.set_text(text);
        self.dirty = true;
        let ids: Vec<Id> = self
            .board
            .objects
            .iter()
            .filter(|object| object.id == note || file.is_some() && object.shape.file() == file)
            .map(|object| object.id)
            .collect();
        self.reconcile_links(Some(&ids));
        if let Err(error) = self.publish_only(&ids) {
            self.warnings.push(error);
        }
    }

    fn settle_output(&mut self, note: Id, file: Option<&str>, seen: &HashSet<u64>, text: &str) {
        self.put_output(note, file, text.to_string());
        self.history.retext(
            |object| {
                (object.id == note || file.is_some() && object.shape.file() == file)
                    && object
                        .shape
                        .text()
                        .is_some_and(|text| seen.contains(&stamp(text)))
            },
            text,
        );
    }

    fn end_run(&mut self, index: usize, status: Option<Status>, shown: &str) {
        let active = self.runs.active.remove(index);
        if active.gone {
            return;
        }
        let passed = !active.stopped && active.error.is_none() && status == Some(Status::Code(0));
        if !active.orphan {
            self.runs.last.insert(
                active.key,
                Last {
                    state: match passed {
                        true => RunState::Passed,
                        false => RunState::Failed,
                    },
                    started: active.started,
                    target: active.target,
                    status,
                    error: active.error,
                },
            );
        }
        if let Some(mut output) = active.output.filter(|output| self.holds(output)) {
            let text = output.text(shown);
            let typing = self.typing == Some(output.note);
            if output.page.temp && active.stopped {
                self.runs.waiting.remove(&output.note);
                if !typing {
                    self.settle_output(output.note, None, &output.seen, &text);
                }
                if let Err(error) = self.remove(vec![output.note]) {
                    self.warnings.push(error);
                }
                return;
            }
            match typing {
                true => {
                    output.seen.insert(stamp(&text));
                    let waiting = Waiting {
                        text,
                        file: output.page.file,
                        seen: Some(output.seen),
                    };
                    self.runs.waiting.insert(output.note, waiting);
                }
                false => self.settle_output(
                    output.note,
                    output.page.file.as_deref(),
                    &output.seen,
                    &text,
                ),
            }
        }
        if let Err(error) = self.sync() {
            self.warnings.push(error);
        }
    }

    pub(super) fn typed_out(&mut self, id: Id, changed: bool) {
        if changed {
            if self.runs.forget_output(id)
                && let Err(error) = self.publish_only(&[id])
            {
                self.warnings.push(error);
            }
            return;
        }
        let Some(waiting) = self.runs.waiting.remove(&id) else {
            return;
        };
        let file = waiting.file.as_deref();
        if self
            .board
            .object(id)
            .is_none_or(|object| object.shape.file() != file)
        {
            return;
        }
        match &waiting.seen {
            Some(seen) => self.settle_output(id, file, seen, &waiting.text),
            None => self.put_output(id, file, waiting.text.clone()),
        }
    }

    pub(super) fn follow_blocks(&mut self) {
        let mut ids: Vec<Id> = self.runs.seen.keys().map(|key| key.0).collect();
        ids.sort_unstable();
        ids.dedup();
        let now = Instant::now();
        for id in ids.into_iter().filter(|id| self.typing != Some(*id)) {
            let mut keys: Vec<Key> = self
                .runs
                .seen
                .keys()
                .copied()
                .filter(|key| key.0 == id)
                .collect();
            keys.sort_unstable();
            let text = self
                .board
                .object(id)
                .and_then(|object| match &object.shape {
                    Shape::Note { text, .. } => Some(text.as_str()),
                    _ => None,
                });
            let stamped = text.map(stamp);
            if keys
                .iter()
                .all(|key| Some(self.runs.seen[key].text) == stamped)
            {
                continue;
            }
            let blocks = text.map(fence::run_blocks).unwrap_or_default();
            let moves: Vec<(Key, Option<usize>)> = keys
                .iter()
                .map(|key| (*key, self.runs.seen[key].found(key.1, &blocks)))
                .collect();
            self.runs
                .remap(&moves, &blocks, stamped.unwrap_or_default(), now);
        }
    }

    pub(super) fn leave_runs(&mut self) {
        let finals: Vec<(Id, Option<String>, HashSet<u64>, String)> = self
            .runs
            .active
            .iter()
            .filter(|active| !active.gone)
            .filter_map(|active| {
                let output = active.output.as_ref().filter(|output| self.holds(output))?;
                let text = output.text(&output.shown);
                Some((
                    output.note,
                    output.page.file.clone(),
                    output.seen.clone(),
                    text,
                ))
            })
            .collect();
        self.runs.leave(Instant::now());
        for (note, file, seen, text) in finals {
            self.settle_output(note, file.as_deref(), &seen, &text);
        }
    }

    pub(super) fn disarm_due(&mut self, now: Instant) {
        let before = self.runs.armed.len();
        self.runs.armed.retain(|_, until| *until > now);
        if self.runs.armed.len() != before
            && let Err(error) = self.sync()
        {
            self.warnings.push(error);
        }
    }
}

fn column(source: Rect, size: [f64; 2], obstacles: &[Rect]) -> Point {
    let mut slot = Rect::new(source.right() + GAP, source.y, size[0], size[1]);
    while let Some(bottom) = obstacles
        .iter()
        .filter(|obstacle| obstacle.overlaps(&slot))
        .map(Rect::bottom)
        .reduce(f64::max)
    {
        slot.y = bottom + GAP;
    }
    [slot.x, slot.y]
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex};

    use driftly_core::model::Item;
    use driftly_core::protocol::Event;

    use super::*;
    use driftly_core::model::{Color, Heads, Route};

    use crate::board::{Object, Placement};
    use crate::command::{BoardAction, Command, Reply};
    use crate::compositor::fake::{Held, fake};
    use crate::config::Config;
    use crate::daemon::Msg;
    use crate::paths::Places;
    use crate::runs::tests::gone;
    use crate::session::{DEFAULT_BOARD, Saved};

    const WAIT: Duration = Duration::from_secs(10);

    fn plain(at: Point, file: Option<String>, text: Option<String>) -> NoteArgs {
        NoteArgs {
            at: Some(at),
            window: None,
            text,
            style: NoteStyle::Plain,
            size: None,
            color: None,
            layer: None,
            wrap: None,
            max_height: None,
            file,
        }
    }

    struct Desk {
        session: Session,
        rx: Receiver<Msg>,
        held: Arc<Mutex<Held>>,
        root: PathBuf,
    }

    impl Desk {
        fn new(tag: &str) -> Self {
            let root = crate::board::tests::scratch(&format!("session-runs-{tag}"));
            std::fs::create_dir_all(root.join("notes")).unwrap();
            let (tx, rx) = channel();
            let (compositor, held) = fake();
            let places = Places {
                boards: root.join("boards"),
                frames: root.join("frames"),
                runs: root.join("runs"),
                state: root.join("state.json"),
            };
            let mut config = Config::builtin();
            config.output_dir = root.join("output");
            let mut session = Session::new(config, None, tx, compositor, places, Saved::default());
            session.open(DEFAULT_BOARD);
            session.sync().unwrap();
            Self {
                session,
                rx,
                held,
                root,
            }
        }

        fn path(&self, name: &str) -> String {
            self.root
                .join("notes")
                .join(name)
                .to_string_lossy()
                .into_owned()
        }

        fn note(&mut self, text: &str) -> Id {
            let args = plain([0.0, 0.0], None, Some(text.into()));
            self.session.note(args).unwrap()["id"].as_u64().unwrap()
        }

        fn linked(&mut self, name: &str, text: &str, at: Point) -> Id {
            let path = self.path(name);
            std::fs::write(&path, text).unwrap();
            let placed = self.ask(Command::Note(plain(at, Some(path), None)));
            placed.unwrap()["id"].as_u64().unwrap()
        }

        fn pump(&mut self) {
            match self.rx.recv_timeout(Duration::from_millis(20)) {
                Ok(Msg::Linked(path, outcome)) => self.session.linked(path, outcome),
                Ok(Msg::Run(run, update)) => self.session.run_update(run, update),
                Ok(Msg::Event(event)) => self.session.event(event),
                _ => {}
            }
            self.session.expire(Instant::now());
        }

        fn settle(&mut self, what: &str, done: impl Fn(&Session) -> bool) {
            let deadline = Instant::now() + WAIT;
            while !done(&self.session) {
                assert!(Instant::now() < deadline, "never {what}");
                self.pump();
            }
        }

        fn ask(&mut self, command: Command) -> Result<Value, String> {
            let (server, client) = UnixStream::pair().unwrap();
            client.set_nonblocking(true).unwrap();
            self.session
                .command(command, Responder::Client(Arc::new(server)));
            let mut reader = BufReader::new(client);
            let mut line = String::new();
            let deadline = Instant::now() + WAIT;
            while !line.ends_with('\n') {
                let read = reader.read_line(&mut line);
                assert!(
                    !matches!(read, Ok(0)) || line.ends_with('\n'),
                    "closed without an answer"
                );
                assert!(Instant::now() < deadline, "no answer");
                self.pump();
            }
            match serde_json::from_str(&line).unwrap() {
                Reply::Ok(value) => Ok(value),
                Reply::Err(error) => Err(error),
            }
        }

        fn run(&mut self, id: Id, block: usize) -> Result<Value, String> {
            self.ask(Command::Run {
                block: Some(BlockRef {
                    id,
                    block: Some(block),
                }),
                term: false,
                yes: false,
            })
        }

        fn stop(&mut self) {
            self.ask(Command::Stop {
                block: None,
                all: true,
            })
            .unwrap();
            self.ended();
        }

        fn click(&mut self, id: Id, block: usize) {
            self.session.event(Event::RunWanted { id, block });
        }

        fn edit(&mut self, id: Id, text: &str) {
            let revision = {
                let mut held = self.held.lock().unwrap();
                let mut shape = held
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .unwrap()
                    .shape
                    .clone();
                shape.set_text(text.into());
                held.local(id, shape)
            };
            self.session.event(Event::Edited {
                id,
                text: text.into(),
                revision,
            });
        }

        fn ended(&mut self) {
            self.settle("ended", |session| !session.runs.busy());
        }

        fn pid(&mut self) -> u32 {
            self.settle("started", |session| {
                session
                    .runs
                    .active
                    .iter()
                    .any(|active| active.pid.is_some())
            });
            self.session.runs.active[0].pid.unwrap()
        }

        fn text(&self, id: Id) -> String {
            self.session
                .board
                .object(id)
                .and_then(|object| object.shape.text())
                .unwrap_or_default()
                .to_string()
        }

        fn state(&self, id: Id, block: usize) -> Option<RunState> {
            self.session.runs.state((id, block))
        }

        fn shown(&self, id: Id) -> Item {
            let held = self.held.lock().unwrap();
            held.items
                .iter()
                .find(|item| item.id == id)
                .unwrap()
                .clone()
        }

        fn depth(&self) -> usize {
            self.session.history.depth().0
        }

        fn arrows(&self) -> Vec<(Anchor, Anchor)> {
            self.session
                .board
                .objects
                .iter()
                .filter_map(|object| match object.shape {
                    Shape::Connector { from, to, .. } => Some((from, to)),
                    _ => None,
                })
                .collect()
        }

        fn undo(&mut self) {
            self.ask(Command::Undo).unwrap();
        }

        fn switch(&mut self) {
            let action = BoardAction::New {
                name: "other".into(),
            };
            self.ask(Command::Board { action }).unwrap();
        }

        fn back(&mut self) {
            let action = BoardAction::Switch {
                name: DEFAULT_BOARD.into(),
            };
            self.ask(Command::Board { action }).unwrap();
        }

        fn at(&self, id: Id) -> Point {
            match self.session.board.object(id).unwrap().shape {
                Shape::Note { at, .. } => at,
                _ => panic!("annotation {id} is not a note"),
            }
        }

        fn add(&mut self, shape: Shape) -> Id {
            let object = Object {
                id: 0,
                shape,
                color: Color([0, 0, 0, 255]),
                width: 2.0,
                placement: Placement::Below,
                around: Vec::new(),
                anchors: [None, None],
                font: None,
            };
            self.session.add(object).unwrap()
        }

        fn written(&mut self, id: Id, part: &str) {
            self.settle(part, |session| {
                session
                    .board
                    .object(id)
                    .and_then(|object| object.shape.text())
                    .is_some_and(|text| text.contains(part))
            });
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            self.session.runs.leave(Instant::now());
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const LOOP: &str = "```sh run\nsleep 30\n```";

    #[test]
    fn a_changed_refresh_drops_the_run() {
        let mut desk = Desk::new("changed");
        let id = desk.linked("plan.md", "```sh run\necho hi\n```", [0.0, 0.0]);
        let changed = "```sh run\necho a longer greeting\n```";
        std::fs::write(desk.path("plan.md"), changed).unwrap();
        let error = desk.run(id, 0).unwrap_err();
        assert!(error.contains("changed on disk"), "{error}");
        assert_eq!(desk.state(id, 0), None);
        assert_eq!(desk.text(id), changed);
    }

    #[test]
    fn running_a_broken_linked_note_is_refused() {
        let mut desk = Desk::new("broken");
        let id = desk.linked("plan.md", "```sh run\necho hi\n```", [0.0, 0.0]);
        std::fs::write(desk.path("plan.md"), "x".repeat(MAX_FILE_TEXT + 1)).unwrap();
        let error = desk.run(id, 0).unwrap_err();
        assert!(error.starts_with("cannot run it: "), "{error}");
        assert_eq!(desk.state(id, 0), None);
    }

    #[test]
    fn confirm_needs_a_second_click_in_time() {
        let mut desk = Desk::new("confirm");
        let id = desk.note("```sh run confirm\nsleep 30\n```");
        desk.click(id, 0);
        assert_eq!(desk.state(id, 0), Some(RunState::Armed));
        assert_eq!(
            desk.shown(id).runs,
            [RunMark {
                block: 0,
                state: RunState::Armed
            }]
        );
        assert!(desk.session.patience(WAIT) <= ARMED);
        desk.session.expire(Instant::now() + ARMED);
        assert_eq!(desk.state(id, 0), None);
        assert!(desk.shown(id).runs.is_empty());
        desk.click(id, 0);
        assert!(!desk.session.runs.busy());
        desk.click(id, 0);
        assert_eq!(desk.state(id, 0), Some(RunState::Running));
        desk.click(id, 0);
        desk.ended();
        assert_eq!(desk.state(id, 0), Some(RunState::Failed));
    }

    fn logged(desk: &mut Desk, body: &str) -> (Id, Id) {
        let source = desk.linked(
            "code.md",
            &format!("```sh run >> file:log\n{body}\n```"),
            [0.0, 0.0],
        );
        let log = desk.linked("log.md", "old\n", [0.0, 300.0]);
        (source, log)
    }

    #[test]
    fn an_existing_output_note_is_reused() {
        let mut desk = Desk::new("reused");
        let (source, log) = logged(&mut desk, "echo hi");
        let started = desk.run(source, 0).unwrap();
        assert_eq!(started["note"], log);
        desk.ended();
        let text = desk.text(log);
        assert!(
            text.starts_with("# log\n\nold\n") && text.contains("hi"),
            "{text}"
        );
        assert_eq!(desk.session.board.objects.len(), 2);
        assert!(desk.arrows().is_empty());
        assert_eq!(desk.state(source, 0), Some(RunState::Passed));
        desk.settle("written", |session| !session.writing());
        assert_eq!(
            std::fs::read_to_string(desk.path("log.md")).unwrap(),
            format!("{text}\n")
        );
    }

    #[test]
    fn output_records_no_undo_step() {
        let mut desk = Desk::new("undo");
        let (source, log) = logged(&mut desk, "echo hi");
        let depth = desk.depth();
        desk.run(source, 0).unwrap();
        desk.ended();
        assert!(desk.text(log).contains("hi"));
        assert_eq!(desk.depth(), depth);
    }

    #[test]
    fn retext_runs_once_when_a_run_ends() {
        let mut desk = Desk::new("retext");
        let (source, log) = logged(&mut desk, "echo hi");
        let other = desk.note("other");
        desk.run(source, 0).unwrap();
        desk.ended();
        let written = desk.text(log);
        desk.undo();
        assert!(desk.session.board.object(other).is_none());
        assert_eq!(desk.text(log), written, "undo never brings back old output");
    }

    #[test]
    fn deleting_the_note_stops_its_run() {
        let mut desk = Desk::new("deleted");
        let id = desk.note(LOOP);
        desk.run(id, 0).unwrap();
        let pid = desk.pid();
        desk.session.remove(vec![id]).unwrap();
        desk.ended();
        assert!(gone(pid));
        assert_eq!(desk.session.runs_list(), json!([]));
    }

    #[test]
    fn editing_the_block_away_stops_its_run_and_editing_its_code_does_not() {
        let mut desk = Desk::new("edited");
        let id = desk.note(LOOP);
        desk.run(id, 0).unwrap();
        let pid = desk.pid();
        desk.edit(id, "```sh run\nsleep 31\n```");
        assert!(!desk.session.runs.active[0].stopped);
        assert_eq!(desk.state(id, 0), Some(RunState::Running));
        desk.edit(id, "no code left");
        desk.ended();
        assert!(gone(pid));
    }

    #[test]
    fn switching_boards_stops_every_run() {
        let mut desk = Desk::new("switch");
        let first = desk.note(LOOP);
        let second = desk.note(LOOP);
        desk.run(first, 0).unwrap();
        desk.run(second, 0).unwrap();
        desk.settle("started", |session| {
            session
                .runs
                .active
                .iter()
                .all(|active| active.pid.is_some())
        });
        let pids: Vec<u32> = desk
            .session
            .runs
            .active
            .iter()
            .filter_map(|active| active.pid)
            .collect();
        desk.switch();
        desk.ended();
        assert!(pids.into_iter().all(gone));
        assert_eq!(desk.session.runs_list(), json!([]));
    }

    #[test]
    fn a_new_output_note_gets_an_arrow_in_one_undo_step() {
        let mut desk = Desk::new("arrow");
        let source = desk.linked(
            "code.md",
            "```sh run > file:result\necho hi\n```",
            [0.0, 0.0],
        );
        let depth = desk.depth();
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let path = desk.path("result.md");
        let object = desk.session.board.object(note).unwrap();
        assert_eq!(object.shape.file(), Some(path.as_str()));
        assert!(matches!(object.shape, Shape::Note { at, .. } if at[0] > 200.0));
        assert!(desk.text(note).contains("hi"));
        assert_eq!(desk.arrows(), [(Anchor::Item(source), Anchor::Item(note))]);
        assert_eq!(desk.depth(), depth + 1);
        desk.undo();
        assert!(desk.session.board.object(note).is_none());
        assert!(desk.arrows().is_empty());
    }

    #[test]
    fn an_unusable_target_file_refuses_the_run() {
        let mut desk = Desk::new("unusable");
        let source = desk.linked("code.md", "```sh run > file:big\necho hi\n```", [0.0, 0.0]);
        std::fs::write(desk.path("big.md"), "x".repeat(MAX_FILE_TEXT + 1)).unwrap();
        let first = desk.run(source, 0).unwrap_err();
        let again = desk.run(source, 0).unwrap_err();
        for error in [first, again] {
            assert!(error.contains(&desk.path("big.md")), "{error}");
            assert!(error.ends_with("longer than 65536 characters"), "{error}");
        }
        assert_eq!(desk.session.board.objects.len(), 1);
        assert_eq!(desk.state(source, 0), None);
    }

    #[test]
    fn temp_output_never_writes_a_file() {
        let mut desk = Desk::new("temp");
        let id = desk.note("```sh run > temp\necho hi\n```");
        let note = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        assert!(desk.text(note).contains("hi"));
        assert_eq!(desk.session.board.object(note).unwrap().shape.file(), None);
        assert!(!desk.root.join("output").exists());
        assert_eq!(
            std::fs::read_dir(desk.root.join("notes")).unwrap().count(),
            0
        );
    }

    #[test]
    fn temp_stop_removes_the_note_and_arrow_in_one_step_and_undo_brings_back_a_reusable_note() {
        let mut desk = Desk::new("temp-stop");
        let id = desk.note("```sh run > temp\nsleep 30\n```");
        let depth = desk.depth();
        let note = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        assert_eq!(desk.arrows().len(), 1);
        desk.stop();
        assert!(desk.session.board.object(note).is_none());
        assert!(desk.arrows().is_empty());
        assert_eq!(desk.depth(), depth + 2);
        desk.undo();
        assert!(desk.session.board.object(note).is_some());
        assert_eq!(desk.arrows().len(), 1);
        let again = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        assert_eq!(again, note);
        assert_eq!(desk.arrows().len(), 1);
        desk.stop();
    }

    #[test]
    fn switching_boards_finishes_the_running_entry() {
        let mut desk = Desk::new("finish");
        let (source, log) = logged(&mut desk, "echo first\nsleep 30");
        let temp = desk.note("```sh run > temp\necho second\nsleep 30\n```");
        desk.run(source, 0).unwrap();
        let note = desk.run(temp, 0).unwrap()["note"].as_u64().unwrap();
        desk.written(log, "first");
        desk.written(note, "second");
        desk.switch();
        desk.settle("written", |session| !session.writing());
        let (saved, _) = desk.session.store.load(DEFAULT_BOARD);
        let text = |id: Id| {
            saved
                .object(id)
                .and_then(|object| object.shape.text())
                .unwrap()
                .to_string()
        };
        for (written, line) in [(text(log), "first"), (text(note), "second")] {
            assert!(written.ends_with(&format!("{line}\n```")), "{written}");
        }
        assert_eq!(
            std::fs::read_to_string(desk.path("log.md")).unwrap(),
            format!("{}\n", text(log))
        );
        desk.ended();
    }

    #[test]
    fn clicking_a_button_while_typing_runs_the_typed_block() {
        let mut desk = Desk::new("typed-click");
        let id = desk.note("```sh run\necho saved\n```");
        desk.session.type_into(id).unwrap();
        let typed = "```sh run\necho saved\n```\n\n```sh run > temp\necho typed\n```";
        desk.held.lock().unwrap().typing = Some(Typed {
            id,
            text: typed.into(),
            cursor: 0,
        });
        desk.click(id, 1);
        assert_eq!(desk.state(id, 1), Some(RunState::Running));
        desk.ended();
        let note = desk.session.runs.temps[&(id, 1)];
        assert!(desk.text(note).contains("typed"));
        assert!(!desk.text(note).contains("saved"));
    }

    #[test]
    fn editing_an_output_note_mid_run_keeps_the_edit_and_detaches_the_output() {
        let mut desk = Desk::new("detach");
        let id = desk.note("```sh run > temp\necho first\nsleep 30\n```");
        let note = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        desk.written(note, "first");
        assert!(desk.shown(note).tail);
        desk.session.type_into(note).unwrap();
        desk.edit(note, "mine");
        assert_eq!(desk.text(note), "mine");
        assert!(!desk.shown(note).tail);
        assert_eq!(desk.state(id, 0), Some(RunState::Running));
        desk.stop();
        assert_eq!(desk.text(note), "mine");
        assert!(
            desk.session.board.object(note).is_some(),
            "a detached temp note is kept"
        );
    }

    #[test]
    fn removing_an_earlier_block_keeps_a_later_run_on_its_block() {
        let mut desk = Desk::new("remap");
        let id = desk.note("```sh run\necho a\n```\n\n```sh run\nsleep 30\n```");
        desk.run(id, 0).unwrap();
        desk.ended();
        desk.run(id, 1).unwrap();
        let pid = desk.pid();
        desk.edit(id, "```sh run\nsleep 30\n```");
        assert_eq!(desk.state(id, 0), Some(RunState::Running));
        assert_eq!(desk.state(id, 1), None);
        assert_eq!(
            desk.shown(id).runs,
            [RunMark {
                block: 0,
                state: RunState::Running
            }]
        );
        desk.click(id, 0);
        desk.ended();
        assert!(gone(pid));
        assert_eq!(desk.state(id, 0), Some(RunState::Failed));
    }

    #[test]
    fn output_waits_while_its_note_is_typed_in() {
        let mut desk = Desk::new("typing");
        let id = desk.note("```sh run >> temp\necho hi\n```");
        let note = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let first = desk.text(note);
        desk.session.type_into(note).unwrap();
        desk.run(id, 0).unwrap();
        desk.ended();
        assert_eq!(desk.text(note), first);
        desk.edit(note, &first);
        let both = desk.text(note);
        assert_eq!(both.matches("hi").count(), 2, "{both}");
        assert_eq!(desk.shown(note).shape.text(), Some(both.as_str()));
    }

    #[test]
    fn an_unlinked_output_note_is_left_alone() {
        let mut desk = Desk::new("unlinked");
        let (source, log) = logged(&mut desk, "echo first\nsleep 30");
        desk.run(source, 0).unwrap();
        desk.settle("written", |session| {
            session
                .board
                .object(log)
                .and_then(|object| object.shape.text())
                .is_some_and(|text| text.contains("first"))
        });
        assert!(desk.shown(log).tail);
        desk.ask(Command::Unlink {
            target: Target::Ids(vec![log]),
        })
        .unwrap();
        desk.settle("written", |session| !session.writing());
        let (kept, on_disk) = (
            desk.text(log),
            std::fs::read_to_string(desk.path("log.md")).unwrap(),
        );
        desk.stop();
        assert_eq!(desk.text(log), kept);
        assert!(!desk.shown(log).tail);
        assert_eq!(
            std::fs::read_to_string(desk.path("log.md")).unwrap(),
            on_disk
        );
    }

    #[test]
    fn a_failed_file_write_fails_the_run() {
        let mut desk = Desk::new("full");
        let id = desk.note("```sh run > path:/dev/full\nhead -c 100000 /dev/zero\nsleep 30\n```");
        desk.run(id, 0).unwrap();
        desk.ended();
        assert_eq!(desk.state(id, 0), Some(RunState::Failed));
        let listed = desk.session.runs_list();
        let error = listed[0]["error"].as_str().unwrap();
        assert!(error.starts_with("cannot write the output"), "{error}");
    }

    #[test]
    fn running_with_no_target_takes_the_typed_block_or_the_selected_notes_only_one() {
        let mut desk = Desk::new("chosen");
        let run = |desk: &mut Desk| {
            desk.ask(Command::Run {
                block: None,
                term: false,
                yes: false,
            })
        };
        let two = desk.note("```sh run\necho one\n```\n\n```sh run\necho two\n```");
        desk.session.selection = vec![two];
        let error = run(&mut desk).unwrap_err();
        assert!(
            error.contains(&format!("{two}:1 (echo one), {two}:2 (echo two)")),
            "{error}"
        );
        let plain = desk.note("plain");
        desk.session.selection = vec![plain];
        assert!(run(&mut desk).unwrap_err().contains("no run block"));
        let one = desk.note(LOOP);
        desk.session.selection = vec![one];
        run(&mut desk).unwrap();
        assert_eq!(desk.state(one, 0), Some(RunState::Running));
        desk.stop();
        desk.session.type_into(two).unwrap();
        let typed = "```sh run\necho one\n```\n\n```sh run > temp\necho typed\n```";
        desk.held.lock().unwrap().typing = Some(Typed {
            id: two,
            text: typed.into(),
            cursor: typed.find("typed").unwrap(),
        });
        let started = run(&mut desk).unwrap();
        assert_eq!(
            (started["id"].as_u64(), started["block"].as_u64()),
            (Some(two), Some(2))
        );
        desk.ended();
        let note = started["note"].as_u64().unwrap();
        assert!(desk.text(note).contains("typed"));
    }

    #[test]
    fn shutdown_leaves_no_process_behind() {
        let mut desk = Desk::new("shutdown");
        let id = desk.note("```sh run > temp\ntrap '' TERM\necho ready\nsleep 30\n```");
        let note = desk.run(id, 0).unwrap()["note"].as_u64().unwrap();
        let pid = desk.pid();
        desk.settle("ready", |session| {
            session
                .board
                .object(note)
                .and_then(|object| object.shape.text())
                .is_some_and(|text| text.contains("ready"))
        });
        let asked = Instant::now();
        desk.session.shutdown();
        crate::daemon::flush(&mut desk.session, &desk.rx);
        assert!(
            asked.elapsed() >= crate::runs::GRACE,
            "only the kill after the grace ends a group that ignores SIGTERM"
        );
        assert!(!desk.session.running());
        assert!(gone(pid));
    }

    #[test]
    fn a_named_note_is_found_by_its_title_and_gets_it_on_top() {
        let mut desk = Desk::new("named");
        let source = desk.note("```sh run >> note:log\necho hi\n```");
        let titled = desk.note("# log  \nold");
        desk.note("# log\nlater");
        desk.note("log\nuntitled");
        desk.linked("log.md", "# log\nlinked", [0.0, 600.0]);
        let started = desk.run(source, 0).unwrap();
        assert_eq!(started["note"], titled);
        assert_eq!(started["target"], "note:log");
        desk.ended();
        let text = desk.text(titled);
        assert!(text.starts_with("# log\n\nold\n\n```text\n"), "{text}");
        assert!(desk.arrows().is_empty());
    }

    #[test]
    fn a_missing_named_note_is_created_titled_and_kept_when_stopped() {
        let mut desk = Desk::new("named-new");
        let source = desk.note("```sh run >> note:\"build log\"\necho hi\nsleep 30\n```");
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.written(note, "hi");
        desk.stop();
        let text = desk.text(note);
        assert!(text.starts_with("# build log\n\n```text\n"), "{text}");
        assert_eq!(text.matches("```text").count(), 1, "{text}");
        assert_eq!(desk.arrows(), [(Anchor::Item(source), Anchor::Item(note))]);
        assert_eq!(desk.run(source, 0).unwrap()["note"], note);
        desk.stop();
        assert_eq!(desk.text(note).matches("```text").count(), 2);
    }

    #[test]
    fn a_named_temp_is_found_again_after_switching_away_and_back_and_stop_deletes_it() {
        let mut desk = Desk::new("named-temp");
        let source = desk.note("```sh run > temp:scratch\necho hi\nsleep 30\n```");
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.written(note, "hi");
        desk.switch();
        desk.ended();
        desk.back();
        assert!(desk.session.runs.temps.is_empty());
        assert!(desk.text(note).starts_with("# scratch\n\n"));
        assert_eq!(desk.run(source, 0).unwrap()["note"], note);
        desk.stop();
        assert!(desk.session.board.object(note).is_none());
    }

    #[test]
    fn a_file_target_is_titled_with_its_stem() {
        let mut desk = Desk::new("file-title");
        std::fs::write(desk.path("day.md"), "kept\n").unwrap();
        let source = desk.linked(
            "code.md",
            "```sh run >> file:day.md\necho hi\n```",
            [0.0, 0.0],
        );
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let text = desk.text(note);
        assert!(text.starts_with("# day\n\nkept\n\n```text\n"), "{text}");
        desk.settle("written", |session| !session.writing());
        assert_eq!(
            std::fs::read_to_string(desk.path("day.md")).unwrap(),
            format!("{text}\n")
        );
    }

    #[test]
    fn a_second_created_note_goes_below_the_first() {
        let mut desk = Desk::new("column");
        let source = desk.note("```sh run > temp\necho a\n```\n\n```sh run > note:b\necho b\n```");
        let first = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let second = desk.run(source, 1).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let (first, second) = (desk.at(first), desk.at(second));
        assert!(first[0] > 200.0 && first[1] < 10.0, "{first:?}");
        assert_eq!(second, [first[0], first[1] + 100.0 + GAP]);
    }

    #[test]
    fn a_note_inside_a_frame_stays_beside_its_source_and_arrows_are_not_obstacles() {
        let mut desk = Desk::new("framed");
        let source = desk.note("```sh run > temp\necho a\n```");
        desk.add(Shape::Frame {
            rect: Rect::new(-100.0, -100.0, 2000.0, 1000.0),
            title: String::new(),
            fill: false,
            around: Vec::new(),
            pad: 0.0,
            slot: None,
        });
        desk.add(Shape::Connector {
            from: Anchor::Point([300.0, 0.0]),
            to: Anchor::Point([900.0, 600.0]),
            route: Route::Straight,
            heads: Heads::End,
            dashed: false,
            label: String::new(),
        });
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let at = desk.at(note);
        assert!(at[0] > 200.0 && at[0] < 300.0 && at[1] < 10.0, "{at:?}");
    }

    #[test]
    fn a_created_note_and_its_arrow_take_the_source_look() {
        let mut desk = Desk::new("look");
        let args = NoteArgs {
            style: NoteStyle::Sticky,
            color: Some("#ff8800".into()),
            size: Some("20".into()),
            ..plain(
                [0.0, 0.0],
                None,
                Some("```sh run > temp\necho a\n```".into()),
            )
        };
        let source = desk.session.note(args).unwrap()["id"].as_u64().unwrap();
        let note = desk.run(source, 0).unwrap()["note"].as_u64().unwrap();
        desk.ended();
        let made = desk.session.board.object(note).unwrap();
        assert!(matches!(
            made.shape,
            Shape::Note {
                style: NoteStyle::Sticky,
                wrap: Some(560.0),
                max_height: Some(700.0),
                ..
            }
        ));
        assert_eq!(
            (made.color.to_string(), made.font),
            ("#ff8800".into(), Some(20.0))
        );
        let arrow = desk
            .session
            .board
            .objects
            .iter()
            .find(|object| matches!(object.shape, Shape::Connector { .. }))
            .unwrap();
        assert_eq!(arrow.color.to_string(), "#ff8800");
    }

    fn linked_to(desk: &Desk, path: &str) -> Vec<Id> {
        desk.session
            .board
            .objects
            .iter()
            .filter(|object| object.shape.file() == Some(path))
            .map(|object| object.id)
            .collect()
    }

    #[test]
    fn a_link_click_opens_its_file_as_a_joined_sticky_note_once_and_undoes_in_one_step() {
        let mut desk = Desk::new("link-open");
        let other = desk.path("Other.md");
        std::fs::write(&other, "# Other\nbody").unwrap();
        let source = desk.linked("plan.md", "see [[Other]]", [10.0, 20.0]);
        let (objects, depth) = (desk.session.board.objects.len(), desk.depth());
        let click = Event::LinkWanted {
            id: source,
            line: 0,
            index: 6,
        };
        desk.session.event(click.clone());
        desk.settle("placed", |session| {
            session.board.objects.len() == objects + 2
        });
        let [note] = linked_to(&desk, &other)[..] else {
            panic!("no single note on {other}");
        };
        let made = desk.session.board.object(note).unwrap();
        assert!(matches!(
            made.shape,
            Shape::Note {
                style: NoteStyle::Sticky,
                ..
            }
        ));
        assert_eq!(desk.text(note), "# Other\nbody");
        assert!(desk.at(note)[0] > 10.0 + 200.0, "{:?}", desk.at(note));
        assert_eq!(desk.arrows(), [(Anchor::Item(source), Anchor::Item(note))]);
        assert_eq!(desk.session.selection, [note]);
        assert_eq!(desk.depth(), depth + 1);
        let cameras = |desk: &Desk| {
            let held = desk.held.lock().unwrap();
            held.asked
                .iter()
                .filter(|asked| asked.get("Camera").is_some())
                .count()
        };
        assert_eq!(cameras(&desk), 1);

        desk.session.selection = vec![source];
        desk.session.event(click);
        assert_eq!(desk.session.board.objects.len(), objects + 2);
        assert_eq!(linked_to(&desk, &other), [note]);
        assert_eq!(desk.session.selection, [note]);
        assert_eq!(desk.depth(), depth + 1);
        assert_eq!(cameras(&desk), 2);

        desk.undo();
        assert_eq!(desk.session.board.objects.len(), objects);
        assert!(desk.arrows().is_empty());
    }

    #[test]
    fn a_markdown_link_is_found_from_the_folder_of_the_note_file() {
        let mut desk = Desk::new("link-folder");
        std::fs::create_dir_all(desk.root.join("notes/sub")).unwrap();
        let other = desk.path("sub/other.md");
        std::fs::write(&other, "inside").unwrap();
        let source = desk.linked("plan.md", "[x](sub/other.md#top)", [0.0, 0.0]);
        desk.session.event(Event::LinkWanted {
            id: source,
            line: 0,
            index: 1,
        });
        desk.settle("placed", |session| {
            session
                .board
                .objects
                .iter()
                .any(|object| object.shape.file() == Some(other.as_str()))
        });
        let [note] = linked_to(&desk, &other)[..] else {
            panic!("no single note on {other}");
        };
        assert_eq!(desk.text(note), "inside");
    }

    #[test]
    fn a_relative_link_in_a_note_without_a_file_has_no_folder() {
        let mut desk = Desk::new("link-unlinked");
        let source = desk.note("see [[Other]] or [[/abs/Elsewhere]]");
        let error = desk.session.open_link(source, 0, 6).unwrap_err();
        assert!(error.contains("has no folder"), "{error}");
        assert!(desk.session.open_link(source, 0, 0).is_ok());
        assert_eq!(desk.session.board.objects.len(), 1);
    }
}
