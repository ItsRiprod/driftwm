use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use driftly_core::markdown::note_link;
use driftly_core::model::{Id, NoteStyle, Point, Shape};
use driftly_core::protocol::{Request, Response};
use serde_json::{Value, json};

use super::runs::{Launch, Wanted, answer_run};
use super::{Session, respond};
use crate::board::Object;
use crate::command::{FitTarget, NoteArgs, OpenPlace, Target};
use crate::daemon::{Msg, Responder};
use crate::linked::{self, Links, Outcome};

const EDIT_WAIT: Duration = Duration::from_secs(1);
const REPLY_WAIT: Duration = Duration::from_secs(5);

pub(super) enum Placed {
    Reply(Responder),
    Output(Box<Launch>),
    Link(Id),
}

enum Then {
    Nothing,
    Reply(Vec<Id>, Responder),
    Edit(Id, Option<Point>, Responder),
    Toggle(Id, usize, usize),
    Run(Wanted, Option<Responder>),
    Link(Id, String, Responder),
    Place(Box<NoteArgs>, Placed),
}

struct Waiter {
    paths: Vec<String>,
    then: Then,
    step: bool,
    deadline: Option<Instant>,
    mark: Option<u64>,
    changed: Vec<Id>,
}

pub(super) struct Files {
    links: Links,
    tx: Sender<Msg>,
    waiters: Vec<Waiter>,
    choosing: Option<(u64, Id, Responder)>,
    selected: Vec<Id>,
}

impl Files {
    pub(super) fn new(tx: Sender<Msg>, unsaved: BTreeMap<String, String>) -> Self {
        let mut links = Links::default();
        links.restore(unsaved);
        Self {
            links,
            tx,
            waiters: Vec::new(),
            choosing: None,
            selected: Vec::new(),
        }
    }

    pub(super) fn unsaved(&self) -> BTreeMap<String, String> {
        self.links.unsaved()
    }

    pub(super) fn broken(&self, shape: &Shape) -> Option<&str> {
        self.links.broken(shape.file()?)
    }

    fn await_dialog(&mut self, token: u64, id: Id, reply: &Responder) -> Result<(), String> {
        if self.choosing.is_some() {
            return Err("a file dialog is already open".into());
        }
        self.choosing = Some((token, id, reply.clone()));
        Ok(())
    }

    fn dialog_answered(
        &mut self,
        token: u64,
        chosen: Result<Option<String>, String>,
    ) -> Option<(Id, String, Responder)> {
        let (_, id, reply) = self.choosing.take_if(|(open, ..)| *open == token)?;
        match chosen {
            Ok(Some(path)) => return Some((id, path, reply)),
            Ok(None) => respond(&reply, Ok(super::cancelled())),
            Err(error) => respond(&reply, Err(error)),
        }
        None
    }
}

enum Policy {
    Step(usize),
    Retext,
    Fresh,
}

fn linked_paths<'a>(objects: impl Iterator<Item = &'a Object>) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for path in objects.filter_map(|object| object.shape.file()) {
        if !paths.iter().any(|known| known == path) {
            paths.push(path.to_string());
        }
    }
    paths
}

fn absorb(objects: &mut [Object], links: &mut Links, ids: Option<&[Id]>, typing: Option<Id>) {
    for object in objects {
        if ids.is_some_and(|ids| !ids.contains(&object.id)) || Some(object.id) == typing {
            continue;
        }
        let Some(path) = object.shape.file().map(str::to_string) else {
            continue;
        };
        match links.known(&path) {
            Some(known) => {
                if object.shape.text() != Some(known) {
                    object.shape.set_text(known.to_string());
                }
            }
            None => links.adopt(&path, object.shape.text().unwrap_or_default()),
        }
    }
}

fn reconcile(
    objects: &mut [Object],
    links: &mut Links,
    typing: Option<Id>,
    ids: Option<&[Id]>,
    quick: &[String],
) -> (Vec<linked::Job>, bool) {
    let mut jobs = Vec::new();
    let mut changed = false;
    let paths = linked_paths(
        objects
            .iter()
            .filter(|object| ids.is_none_or(|ids| ids.contains(&object.id))),
    );
    for path in paths {
        if links.unusable(&path) {
            continue;
        }
        let on_path = |object: &Object| {
            object.shape.file() == Some(path.as_str()) && Some(object.id) != typing
        };
        let texts: Vec<String> = objects
            .iter()
            .filter(|object| on_path(object))
            .filter_map(|object| object.shape.text().map(str::to_string))
            .collect();
        let Some(known) = links.known(&path).map(str::to_string) else {
            if let Some(text) = texts.first() {
                links.adopt(&path, text);
            }
            continue;
        };
        let Some(new) = texts.into_iter().find(|text| *text != known) else {
            continue;
        };
        jobs.extend(links.write(&path, new.clone(), !quick.contains(&path)));
        for object in objects.iter_mut().filter(|object| on_path(object)) {
            if object.shape.text() != Some(new.as_str()) {
                object.shape.set_text(new.clone());
                changed = true;
            }
        }
    }
    (jobs, changed)
}

fn stale(objects: &[Object], path: &str, text: &str, typing: Option<Id>) -> Vec<(Id, String)> {
    objects
        .iter()
        .filter(|object| object.shape.file() == Some(path) && Some(object.id) != typing)
        .filter_map(|object| Some((object.id, object.shape.text()?.to_string())))
        .filter(|(_, old)| old != text)
        .collect()
}

fn refuse(links: &Links, objects: &[Object], id: Id, doing: &str) -> Result<(), String> {
    let broken = objects
        .iter()
        .find(|object| object.id == id)
        .and_then(|object| object.shape.file())
        .and_then(|path| links.broken(path));
    match broken {
        Some(reason) => Err(format!("cannot {doing}: {reason}")),
        None => Ok(()),
    }
}

fn set_file(shape: &mut Shape, path: Option<&str>) {
    if let Shape::Note { file, .. } = shape {
        *file = path.map(str::to_string);
    }
}

fn relinked(before: &[Object], after: &[Object]) -> Vec<Id> {
    after
        .iter()
        .filter(|object| {
            object.shape.file().is_some_and(|path| {
                before
                    .iter()
                    .find(|old| old.id == object.id)
                    .is_none_or(|old| old.shape.file() != Some(path))
            })
        })
        .map(|object| object.id)
        .collect()
}

fn released(before: &[Object], after: &[Object]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for object in after {
        let Some(path) = before
            .iter()
            .find(|old| old.id == object.id)
            .and_then(|old| old.shape.file())
        else {
            continue;
        };
        if object.shape.file() != Some(path) && !paths.iter().any(|known| known == path) {
            paths.push(path.to_string());
        }
    }
    paths
}

fn release(objects: &[Object], links: &mut Links, path: &str) {
    if !objects
        .iter()
        .any(|object| object.shape.file() == Some(path))
    {
        links.forget(path);
    }
}

fn detach(objects: &mut [Object], links: &mut Links, id: Id) -> Option<String> {
    let object = objects.iter_mut().find(|object| object.id == id)?;
    let path = object.shape.file()?.to_string();
    set_file(&mut object.shape, None);
    release(objects, links, &path);
    Some(path)
}

impl Session {
    pub fn writing(&self) -> bool {
        self.files.links.writing()
    }

    pub fn patience(&self, longest: Duration) -> Duration {
        let now = Instant::now();
        self.files
            .waiters
            .iter()
            .filter_map(|waiter| waiter.deadline)
            .chain(self.runs.due())
            .map(|deadline| deadline.saturating_duration_since(now))
            .fold(longest, Duration::min)
    }

    pub fn expire(&mut self, now: Instant) {
        self.runs.stop_due(now);
        self.disarm_due(now);
        while let Some(index) = self
            .files
            .waiters
            .iter()
            .position(|waiter| waiter.deadline.is_some_and(|deadline| deadline <= now))
        {
            let waiter = self.files.waiters.remove(index);
            self.answer(waiter);
        }
    }

    fn spawn(&self, job: Option<linked::Job>) {
        if let Some(job) = job {
            linked::spawn(job, self.files.tx.clone());
        }
    }

    fn wait_for(&mut self, paths: Vec<String>, then: Then, step: bool, wait: Option<Duration>) {
        for path in &paths {
            let job = self.files.links.refresh(path);
            self.spawn(job);
        }
        let waiter = Waiter {
            paths,
            then,
            step,
            deadline: wait.map(|wait| Instant::now() + wait),
            mark: None,
            changed: Vec::new(),
        };
        match waiter.paths.is_empty() {
            true => self.answer(waiter),
            false => self.files.waiters.push(waiter),
        }
    }

    pub(super) fn absorb_links(&mut self, ids: Option<&[Id]>) {
        absorb(
            &mut self.board.objects,
            &mut self.files.links,
            ids,
            self.typing,
        );
    }

    fn cancel_waiters(&mut self, reason: &str) {
        if let Some((_, _, reply)) = self.files.choosing.take() {
            respond(&reply, Err(reason.into()));
        }
        for waiter in std::mem::take(&mut self.files.waiters) {
            match waiter.then {
                Then::Reply(..) => self.answer(waiter),
                Then::Edit(_, _, reply)
                | Then::Link(_, _, reply)
                | Then::Place(_, Placed::Reply(reply)) => respond(&reply, Err(reason.into())),
                Then::Run(_, reply) => answer_run(reply.as_ref(), Err(reason.into())),
                Then::Place(_, Placed::Output(launch)) => {
                    answer_run(launch.reply(), Err(reason.into()))
                }
                Then::Place(_, Placed::Link(_)) => respond(&Responder::Notify, Err(reason.into())),
                Then::Toggle(..) | Then::Nothing => {}
            }
        }
    }

    pub(super) fn load_links(&mut self) {
        self.cancel_waiters("the board changed");
        self.files.selected.clear();
        self.absorb_links(None);
        let paths = linked_paths(self.board.objects.iter());
        if !paths.is_empty() {
            self.wait_for(paths, Then::Nothing, false, None);
        }
    }

    pub(super) fn join_links(&mut self, ids: &[Id]) {
        self.absorb_links(Some(ids));
        let paths = linked_paths(
            self.board
                .objects
                .iter()
                .filter(|object| ids.contains(&object.id)),
        );
        if !paths.is_empty() {
            self.wait_for(paths, Then::Nothing, false, None);
        }
    }

    pub(super) fn follow_links(&mut self, before: &[Object]) {
        let unsaved = self.files.links.unsaved();
        for path in released(before, &self.board.objects) {
            release(&self.board.objects, &mut self.files.links, &path);
        }
        self.keep_unsaved(&unsaved);
        let relinked = relinked(before, &self.board.objects);
        self.join_links(&relinked);
    }

    pub(super) fn reconcile_links(&mut self, ids: Option<&[Id]>) {
        let unsaved = self.files.links.unsaved();
        let quick = self.runs.quick();
        let (jobs, changed) = reconcile(
            &mut self.board.objects,
            &mut self.files.links,
            self.typing,
            ids,
            &quick,
        );
        for job in jobs {
            self.spawn(Some(job));
        }
        self.dirty |= changed;
        self.keep_unsaved(&unsaved);
    }

    fn keep_unsaved(&mut self, before: &BTreeMap<String, String>) {
        if *before != self.files.links.unsaved() {
            self.remember();
        }
    }

    pub(super) fn refresh_newly_selected(&mut self) {
        let fresh: Vec<Id> = self
            .selection
            .iter()
            .copied()
            .filter(|id| !self.files.selected.contains(id))
            .collect();
        self.files.selected = self.selection.clone();
        let paths = linked_paths(
            self.board
                .objects
                .iter()
                .filter(|object| fresh.contains(&object.id)),
        );
        if !paths.is_empty() {
            self.wait_for(paths, Then::Nothing, true, None);
        }
    }

    pub(super) fn refresh_clicked(&mut self, id: Id) {
        if let Some(path) = self.board.object(id).and_then(|object| object.shape.file()) {
            let paths = vec![path.to_string()];
            self.wait_for(paths, Then::Nothing, true, None);
        }
    }

    pub(super) fn type_into(&mut self, id: Id, at: Option<Point>) -> Result<(), String> {
        self.compositor
            .request(&Request::Edit { id: Some(id), at })?;
        self.typing = Some(id);
        Ok(())
    }

    pub(super) fn begin_edit(
        &mut self,
        id: Id,
        at: Option<Point>,
        reply: Responder,
    ) -> Result<Option<Value>, String> {
        let object = self.board.object(id).ok_or("the annotation is gone")?;
        if object.shape.text().is_none() {
            return Err(format!(
                "{} has no text to edit",
                super::article_of(&object.shape)
            ));
        }
        match object.shape.file().map(str::to_string) {
            Some(path) => {
                self.wait_for(vec![path], Then::Edit(id, at, reply), true, Some(EDIT_WAIT));
                Ok(None)
            }
            None => {
                self.type_into(id, at)?;
                Ok(Some(json!({ "id": id })))
            }
        }
    }

    pub(super) fn toggle(&mut self, id: Id, line: usize, index: usize) -> Result<(), String> {
        match self.board.object(id).and_then(|object| object.shape.file()) {
            Some(path) => {
                let paths = vec![path.to_string()];
                self.wait_for(paths, Then::Toggle(id, line, index), true, Some(EDIT_WAIT));
                Ok(())
            }
            None => self.apply_toggle(id, line, index),
        }
    }

    pub(super) fn run_block(
        &mut self,
        wanted: Wanted,
        reply: Option<Responder>,
    ) -> Result<Option<Value>, String> {
        match self
            .board
            .object(wanted.id)
            .and_then(|object| object.shape.file())
        {
            Some(path) => {
                let paths = vec![path.to_string()];
                self.wait_for(paths, Then::Run(wanted, reply), true, Some(EDIT_WAIT));
                Ok(None)
            }
            None => self.start_block(wanted, None, reply),
        }
    }

    pub(super) fn follow_link(&mut self, id: Id, line: usize, index: usize) {
        if let Err(error) = self.open_link(id, line, index) {
            respond(&Responder::Notify, Err(error));
        }
    }

    pub(super) fn open_link(&mut self, id: Id, line: usize, index: usize) -> Result<(), String> {
        let object = self.board.object(id).ok_or("the annotation is gone")?;
        let Some(target) = object
            .shape
            .text()
            .and_then(|text| note_link(text, line, index))
        else {
            return Ok(());
        };
        let sticky = matches!(
            object.shape,
            Shape::Note {
                style: NoteStyle::Sticky,
                ..
            }
        );
        let folder = object
            .shape
            .file()
            .and_then(|file| Path::new(file).parent())
            .and_then(|folder| folder.to_str());
        let path = match folder {
            Some(folder) => crate::runs::output_path(&target, folder)?,
            None if target.starts_with(['/', '~']) => crate::paths::expand(&target)?,
            None => {
                return Err(format!(
                    "note {id} is not linked to a file, so {target} has no folder to be found in"
                ));
            }
        };
        driftly_core::model::valid_file(&path)?;
        let known = self
            .board
            .objects
            .iter()
            .find(|object| object.shape.file() == Some(path.as_str()))
            .map(|object| object.id);
        if let Some(known) = known {
            self.selection = vec![known];
            self.sync()?;
            return self.fit(FitTarget::Id(known)).map(drop);
        }
        let shown = self.query()?;
        let bounds = self.bounds_in(&shown, id)?;
        let at = self.column(id, Some(bounds), &shown)?;
        let mut args = self.output_note(id, at, Some(path), None);
        args.style = NoteStyle::Sticky;
        if !sticky {
            args.color = None;
        }
        self.note_file(args, Placed::Link(id)).map(drop)
    }

    fn link_placed(&mut self, source: Id, placed: &Value) -> Result<(), String> {
        let note = placed["id"]
            .as_u64()
            .ok_or("the linked note was not placed")?;
        self.join_output(source, note, vec![note])?;
        self.fit(FitTarget::Id(note)).map(drop)
    }

    pub(super) fn refuse_broken(&self, id: Id, doing: &str) -> Result<(), String> {
        refuse(&self.files.links, &self.board.objects, id, doing)
    }

    pub(super) fn unusable_file(&self, path: &str) -> Option<String> {
        self.files.links.unusable(path).then(|| {
            self.files
                .links
                .broken(path)
                .unwrap_or_default()
                .to_string()
        })
    }

    fn apply_toggle(&mut self, id: Id, line: usize, index: usize) -> Result<(), String> {
        let Some(text) = self
            .board
            .object(id)
            .and_then(|object| object.shape.text())
            .and_then(|text| driftly_core::edit::toggle_task(text, line, index))
        else {
            return Ok(());
        };
        self.checkpoint();
        if let Some(object) = self.board.object_mut(id) {
            object.shape.set_text(text);
        }
        self.sync()
    }

    pub(super) fn note_file(
        &mut self,
        mut args: NoteArgs,
        placed: Placed,
    ) -> Result<Option<Value>, String> {
        let path = args.file.clone().unwrap_or_default();
        driftly_core::model::valid_file(&path)?;
        if args.at.is_none() {
            let Response::Pointer { at, window } = self.compositor.request(&Request::Pointer)?
            else {
                return Err("bad reply from driftwm".into());
            };
            args.at = Some(at);
            args.window = args.window.or(window.map(|window| window.id));
        }
        let then = Then::Place(Box::new(args), placed);
        self.wait_for(vec![path], then, true, Some(REPLY_WAIT));
        Ok(None)
    }

    fn linkable(&self, target: Target, doing: &str) -> Result<(Id, Option<String>), String> {
        let id = self.single(target, doing)?;
        let object = self.board.object(id).ok_or("the annotation is gone")?;
        if !matches!(object.shape, Shape::Note { .. }) {
            return Err("only a note can be linked to a file".into());
        }
        if self.typing == Some(id) {
            return Err("finish typing in the note first".into());
        }
        Ok((id, object.shape.file().map(str::to_string)))
    }

    pub(super) fn link(
        &mut self,
        file: Option<String>,
        target: Target,
        reply: &Responder,
    ) -> Result<Option<Value>, String> {
        let (id, current) = self.linkable(target, "link")?;
        let Some(path) = file else {
            let token = self.next_token;
            self.files.await_dialog(token, id, reply)?;
            self.next_token += 1;
            let folder = current.and_then(|path| {
                std::path::Path::new(&path)
                    .parent()
                    .and_then(|folder| folder.to_str())
                    .map(str::to_string)
            });
            crate::desktop::choose_markdown(token, folder, self.files.tx.clone());
            return Ok(None);
        };
        driftly_core::model::valid_file(&path)?;
        let then = Then::Link(id, path.clone(), reply.clone());
        self.wait_for(vec![path], then, true, Some(REPLY_WAIT));
        Ok(None)
    }

    pub(super) fn unlink(&mut self, target: Target) -> Result<Value, String> {
        let (id, current) = self.linkable(target, "unlink")?;
        if current.is_none() {
            return Err(format!("annotation {id} is not linked to a file"));
        }
        let unsaved = self.files.links.unsaved();
        self.checkpoint();
        let path = detach(&mut self.board.objects, &mut self.files.links, id);
        self.keep_unsaved(&unsaved);
        self.sync()?;
        Ok(json!({ "id": id, "file": path }))
    }

    pub fn portal(&mut self, token: u64, chosen: Result<Option<String>, String>) {
        let Some((id, path, reply)) = self.files.dialog_answered(token, chosen) else {
            return;
        };
        match self.link(Some(path), Target::Ids(vec![id]), &reply) {
            Ok(Some(value)) => respond(&reply, Ok(value)),
            Ok(None) => {}
            Err(error) => respond(&reply, Err(error)),
        }
    }

    pub(super) fn refresh_files(
        &mut self,
        ids: Vec<Id>,
        reply: &Responder,
    ) -> Result<Option<Value>, String> {
        let ids = match ids.is_empty() {
            true => self
                .board
                .objects
                .iter()
                .filter(|object| object.shape.file().is_some())
                .map(|object| object.id)
                .collect(),
            false => ids,
        };
        for id in &ids {
            let object = self
                .board
                .object(*id)
                .ok_or_else(|| format!("there is no annotation {id}"))?;
            if object.shape.file().is_none() {
                return Err(format!("annotation {id} is not linked to a file"));
            }
        }
        let paths = linked_paths(
            self.board
                .objects
                .iter()
                .filter(|object| ids.contains(&object.id)),
        );
        let then = Then::Reply(ids, reply.clone());
        self.wait_for(paths, then, true, Some(REPLY_WAIT));
        Ok(None)
    }

    pub(super) fn open_file(
        &mut self,
        place: OpenPlace,
        target: Target,
        reply: &Responder,
    ) -> Result<Option<Value>, String> {
        let id = self.single(target, "open")?;
        let path = self
            .board
            .object(id)
            .and_then(|object| object.shape.file())
            .ok_or_else(|| format!("annotation {id} is not linked to a file"))?
            .to_string();
        if place == OpenPlace::File
            && let Some(reason) = self.files.links.broken(&path)
        {
            return Err(format!("cannot open {path}: {reason}"));
        }
        if place == OpenPlace::Terminal && self.config.terminal.is_none() {
            return Err("set whiteboard.terminal to open a terminal".into());
        }
        let terminal = self
            .config
            .terminal
            .as_ref()
            .map(|terminal| terminal.cmd.clone());
        crate::desktop::open(place, path, terminal, reply.clone());
        Ok(None)
    }

    pub fn linked(&mut self, path: String, outcome: Outcome) {
        let unsaved = self.files.links.unsaved();
        let settled = self.files.links.done(&path, outcome);
        let next = settled.next.is_some();
        self.spawn(settled.next);
        if let Some(text) = settled.read {
            let changed = self.take_text(&path, &text);
            for waiter in self
                .files
                .waiters
                .iter_mut()
                .filter(|waiter| waiter.paths.contains(&path))
            {
                waiter.changed.extend(&changed);
            }
        }
        self.keep_unsaved(&unsaved);
        if let Err(error) = self.sync() {
            self.warnings.push(error);
        }
        if next || self.files.links.busy(&path) {
            return;
        }
        for waiter in &mut self.files.waiters {
            waiter.paths.retain(|pending| *pending != path);
        }
        while let Some(index) = self
            .files
            .waiters
            .iter()
            .position(|waiter| waiter.paths.is_empty())
        {
            let waiter = self.files.waiters.remove(index);
            self.answer(waiter);
        }
    }

    fn policy(&self, path: &str) -> Policy {
        let waiting = |waiter: &Waiter| waiter.paths.iter().any(|pending| pending == path);
        if let Some(index) = self
            .files
            .waiters
            .iter()
            .position(|waiter| waiting(waiter) && waiter.step)
        {
            return Policy::Step(index);
        }
        match self.files.waiters.iter().any(waiting) {
            true => Policy::Retext,
            false => Policy::Fresh,
        }
    }

    fn take_text(&mut self, path: &str, text: &str) -> Vec<Id> {
        let stale = stale(&self.board.objects, path, text, self.typing);
        if stale.is_empty() {
            return Vec::new();
        }
        match self.policy(path) {
            Policy::Step(index) => {
                if self.files.waiters[index].mark != Some(self.history.mark()) {
                    self.checkpoint();
                    self.files.waiters[index].mark = Some(self.history.mark());
                }
            }
            Policy::Retext => {
                for (_, old) in &stale {
                    self.history.retext(
                        |object| {
                            object.shape.file() == Some(path) && object.shape.text() == Some(old)
                        },
                        text,
                    );
                }
            }
            Policy::Fresh => self.checkpoint(),
        }
        for (id, _) in &stale {
            if let Some(object) = self.board.object_mut(*id) {
                object.shape.set_text(text.to_string());
            }
        }
        self.dirty = true;
        stale.into_iter().map(|(id, _)| id).collect()
    }

    fn answer(&mut self, waiter: Waiter) {
        let failed = |path: &str, links: &Links| {
            links
                .broken(path)
                .map(|reason| format!("cannot read {path}: {reason}"))
        };
        let pending = |path: &str| waiter.paths.iter().any(|left| left == path);
        let result: Result<(), String> = match waiter.then {
            Then::Nothing => Ok(()),
            Then::Reply(ids, reply) => {
                let mut answer =
                    json!({ "changed": [], "unchanged": [], "broken": [], "pending": [] });
                for id in ids {
                    let Some(path) = self.board.object(id).and_then(|object| object.shape.file())
                    else {
                        continue;
                    };
                    let entry = json!({ "id": id, "file": path });
                    let (list, entry) = match self.files.links.broken(path) {
                        Some(reason) => (
                            "broken",
                            json!({ "id": id, "file": path, "reason": reason }),
                        ),
                        None if pending(path) => ("pending", entry),
                        None if waiter.changed.contains(&id) => ("changed", entry),
                        None => ("unchanged", entry),
                    };
                    if let Some(list) = answer[list].as_array_mut() {
                        list.push(entry);
                    }
                }
                respond(&reply, Ok(answer));
                Ok(())
            }
            Then::Edit(id, at, reply) => {
                let started = match self.board.object(id) {
                    Some(_) => refuse(&self.files.links, &self.board.objects, id, "edit")
                        .and_then(|()| self.type_into(id, at))
                        .map(|()| json!({ "id": id })),
                    None => Err("the annotation is gone".to_string()),
                };
                respond(&reply, started);
                Ok(())
            }
            Then::Toggle(id, line, index) if !waiter.changed.contains(&id) => {
                match refuse(&self.files.links, &self.board.objects, id, "tick a box") {
                    Ok(()) => self.apply_toggle(id, line, index),
                    Err(error) => {
                        respond(&Responder::Notify, Err(error));
                        Ok(())
                    }
                }
            }
            Then::Toggle(..) => Ok(()),
            Then::Run(wanted, reply) if !waiter.changed.contains(&wanted.id) => {
                let launched = refuse(&self.files.links, &self.board.objects, wanted.id, "run it")
                    .and_then(|()| self.start_block(wanted, None, reply.clone()));
                answer_run(reply.as_ref(), launched);
                Ok(())
            }
            Then::Run(_, reply) => {
                if let Some(reply) = reply {
                    respond(
                        &reply,
                        Err("the note changed on disk before it ran; run it again".into()),
                    );
                }
                Ok(())
            }
            Then::Link(id, path, reply) => {
                let linked = match (pending(&path), failed(&path, &self.files.links)) {
                    (true, _) => Err(format!("{path} did not answer in time")),
                    (false, Some(error)) => Err(error),
                    (false, None) => self.link_known(id, &path),
                };
                respond(&reply, linked);
                Ok(())
            }
            Then::Place(mut args, then) => {
                let selected = self.selection.clone();
                let path = args.file.clone().unwrap_or_default();
                let placed = match (pending(&path), failed(&path, &self.files.links)) {
                    (true, _) => Err(format!("{path} did not answer in time")),
                    (false, Some(error)) => Err(error),
                    (false, None) => {
                        args.text = Some(
                            self.files
                                .links
                                .known(&path)
                                .unwrap_or_default()
                                .to_string(),
                        );
                        self.note(*args)
                    }
                };
                match then {
                    Placed::Reply(reply) => respond(
                        &reply,
                        placed.map(|value| json!({ "id": value["id"], "file": path })),
                    ),
                    Placed::Output(launch) => {
                        let reply = launch.reply().cloned();
                        let started =
                            placed.and_then(|value| self.output_placed(*launch, &value, selected));
                        answer_run(reply.as_ref(), started);
                    }
                    Placed::Link(source) => {
                        if let Err(error) =
                            placed.and_then(|value| self.link_placed(source, &value))
                        {
                            respond(&Responder::Notify, Err(error));
                        }
                    }
                }
                Ok(())
            }
        };
        if let Err(error) = result {
            self.warnings.push(error);
        }
    }

    fn link_known(&mut self, id: Id, path: &str) -> Result<Value, String> {
        let text = self
            .files
            .links
            .known(path)
            .ok_or_else(|| format!("{path} could not be read"))?
            .to_string();
        let (id, _) = self.linkable(Target::Ids(vec![id]), "link")?;
        let mut linked = self.board.object(id).ok_or("the note is gone")?.clone();
        set_file(&mut linked.shape, Some(path));
        linked.shape.set_text(text);
        self.check(&linked)?;
        self.checkpoint();
        if let Some(object) = self.board.object_mut(id) {
            *object = linked;
        }
        self.sync()?;
        Ok(json!({ "id": id, "file": path }))
    }

    pub(super) fn finish_links(&mut self) {
        self.cancel_waiters("the daemon is stopping");
    }
}

#[cfg(test)]
mod tests {
    use driftly_core::model::{Color, NoteStyle};

    use super::*;
    use crate::board::Placement;
    use crate::linked::Job;

    fn note(id: Id, text: &str, file: Option<&str>) -> Object {
        Object {
            id,
            shape: Shape::Note {
                at: [0.0, 0.0],
                text: text.into(),
                style: NoteStyle::Plain,
                wrap: None,
                max_height: None,
                file: file.map(str::to_string),
            },
            color: Color([255, 255, 255, 255]),
            width: 4.0,
            placement: Placement::Below,
            anchors: [None, None],
            font: None,
        }
    }

    fn texts(objects: &[Object]) -> Vec<&str> {
        objects
            .iter()
            .map(|object| object.shape.text().unwrap())
            .collect()
    }

    const PLAN: &str = "/notes/plan.md";

    fn answers(client: &std::os::unix::net::UnixStream) -> Vec<String> {
        use std::io::BufRead;
        client.set_nonblocking(true).unwrap();
        std::io::BufReader::new(client)
            .lines()
            .map_while(Result::ok)
            .collect()
    }

    fn grown(dir: &str) -> (String, String, Links) {
        let dir = crate::board::tests::scratch(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan.md");
        std::fs::write(&path, "old\n").unwrap();
        let path = path.to_str().unwrap().to_string();
        let mut links = Links::default();
        let mut job = links.refresh(&path);
        while let Some(next) = job {
            job = links.done(&path, linked::run(&next)).next;
        }
        let long = "x".repeat(driftly_core::model::MAX_FILE_TEXT + 1);
        std::fs::write(&path, &long).unwrap();
        let mut job = links.refresh(&path);
        while let Some(next) = job {
            job = links.done(&path, linked::run(&next)).next;
        }
        (path, long, links)
    }

    #[test]
    fn a_file_dialog_keeps_its_responder_until_its_own_answer_and_a_cancel_is_no_error() {
        let (server, client) = std::os::unix::net::UnixStream::pair().unwrap();
        let reply = Responder::Client(std::sync::Arc::new(server));
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut files = Files::new(tx, BTreeMap::new());
        files.await_dialog(7, 3, &reply).unwrap();
        assert!(
            files.await_dialog(8, 3, &reply).is_err(),
            "one dialog at a time"
        );
        assert!(files.dialog_answered(6, Ok(None)).is_none());
        assert!(
            answers(&client).is_empty(),
            "a stale answer leaves the command waiting"
        );
        let chosen = files.dialog_answered(7, Ok(Some("/notes/plan.md".into())));
        assert!(matches!(chosen, Some((3, path, _)) if path == "/notes/plan.md"));
        files.await_dialog(9, 3, &reply).unwrap();
        assert!(files.dialog_answered(9, Ok(None)).is_none());
        assert_eq!(answers(&client), ["{\"ok\":{\"cancelled\":true}}"]);
        files.await_dialog(10, 3, &reply).unwrap();
        files.dialog_answered(10, Err("no portal".into()));
        assert_eq!(answers(&client), ["{\"err\":\"no portal\"}"]);
    }

    #[test]
    fn the_first_sight_of_a_file_adopts_the_board_text_and_writes_nothing() {
        let mut objects = vec![note(1, "copy", Some(PLAN))];
        let mut links = Links::default();
        assert_eq!(
            reconcile(&mut objects, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(links.known(PLAN), Some("copy"));
    }

    #[test]
    fn an_edited_note_writes_its_file_and_its_twins_take_the_text() {
        let mut objects = vec![
            note(1, "old", Some(PLAN)),
            note(2, "typed", Some(PLAN)),
            note(3, "old", None),
        ];
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        let (jobs, changed) = reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(changed);
        assert!(
            matches!(&jobs[..], [Job::Write { path, text, .. }] if path == PLAN && text == "typed")
        );
        assert_eq!(texts(&objects), ["typed", "typed", "old"]);
        assert_eq!(
            reconcile(&mut objects, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
    }

    #[test]
    fn the_note_being_typed_in_is_left_alone_until_typing_ends() {
        let mut objects = vec![
            note(1, "half typed", Some(PLAN)),
            note(2, "old", Some(PLAN)),
        ];
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        assert_eq!(
            reconcile(&mut objects, &mut links, Some(1), None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(
            stale(&objects, PLAN, "disk", Some(1)),
            [(2, "old".to_string())]
        );
        absorb(&mut objects, &mut links, None, Some(1));
        assert_eq!(texts(&objects), ["half typed", "old"]);
    }

    #[test]
    fn a_too_long_file_is_never_overwritten_by_its_stale_note() {
        let (path, long, mut links) = grown("links-too-long");
        let mut objects = vec![note(1, "old", Some(&path)), note(2, "old", Some(&path))];
        objects[0].shape.set_text("typed before the refresh".into());
        assert_eq!(
            reconcile(&mut objects, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(texts(&objects), ["typed before the refresh", "old"]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), long);
        assert!(links.unsaved().is_empty());
    }

    #[test]
    fn typing_into_a_broken_note_is_refused_with_its_reason() {
        let (path, _, links) = grown("links-refused");
        let objects = vec![note(1, "old", Some(&path)), note(2, "plain", None)];
        assert_eq!(
            refuse(&links, &objects, 1, "edit"),
            Err(format!(
                "cannot edit: the file is longer than {} characters",
                driftly_core::model::MAX_FILE_TEXT
            ))
        );
        assert_eq!(
            refuse(&links, &objects, 1, "tick a box"),
            Err(format!(
                "cannot tick a box: the file is longer than {} characters",
                driftly_core::model::MAX_FILE_TEXT
            ))
        );
        assert_eq!(refuse(&links, &objects, 2, "edit"), Ok(()));
        let mut missing = Links::default();
        missing.done(PLAN, Outcome::Failed(linked::Fault::Missing));
        let objects = vec![note(1, "old", Some(PLAN))];
        assert_eq!(
            refuse(&missing, &objects, 1, "edit"),
            Err("cannot edit: the file is missing".to_string())
        );
    }

    #[test]
    fn undo_on_a_broken_note_writes_nothing() {
        let (path, long, mut links) = grown("links-undo");
        let mut objects = vec![note(1, "old", Some(&path))];
        objects[0].shape.set_text("an older version".into());
        let (jobs, _) = reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(jobs.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), long);
        std::fs::write(&path, "fixed\n").unwrap();
        let mut job = links.refresh(&path);
        let mut read = None;
        while let Some(next) = job {
            let settled = links.done(&path, linked::run(&next));
            read = settled.read.or(read);
            job = settled.next;
        }
        assert_eq!(read.as_deref(), Some("fixed"));
        assert_eq!(
            stale(&objects, &path, "fixed", None),
            [(1, "an older version".to_string())]
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fixed\n");
    }

    #[test]
    fn a_change_to_a_note_whose_file_vanished_stays_unsaved_and_queues_no_write() {
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        links.done(PLAN, Outcome::Failed(linked::Fault::Missing));
        let mut objects = vec![note(1, "undone", Some(PLAN)), note(2, "old", Some(PLAN))];
        let (jobs, changed) = reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(jobs.is_empty());
        assert!(changed);
        assert_eq!(texts(&objects), ["undone", "undone"]);
        assert_eq!(
            links.unsaved(),
            BTreeMap::from([(PLAN.to_string(), "undone".to_string())])
        );
        assert!(matches!(links.refresh(PLAN), Some(Job::Write { text, .. }) if text == "undone"));
    }

    fn read_through(links: &mut Links, path: &str) -> Option<String> {
        let mut job = links.refresh(path);
        let mut read = None;
        while let Some(next) = job {
            assert!(matches!(next, Job::Check { .. }), "a read never writes");
            let settled = links.done(path, linked::run(&next));
            read = settled.read.or(read);
            job = settled.next;
        }
        read
    }

    fn on_disk(dir: &str, text: &str) -> String {
        let dir = crate::board::tests::scratch(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan.md");
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_string()
    }

    #[test]
    fn unlinking_keeps_the_text_and_never_touches_the_file() {
        let path = on_disk("links-unlink", "board text\n");
        let mut links = Links::default();
        read_through(&mut links, &path);
        std::fs::write(&path, "newer on disk\n").unwrap();
        let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
        let mut objects = vec![note(1, "board text", Some(&path))];
        let kept = objects[0].clone();
        assert_eq!(detach(&mut objects, &mut links, 1), Some(path.clone()));
        let mut unlinked = kept.clone();
        set_file(&mut unlinked.shape, None);
        assert_eq!(objects, [unlinked]);
        assert_eq!(links.known(&path), None);
        assert_eq!(
            reconcile(&mut objects, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer on disk\n");
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), stamp);
        assert_eq!(
            detach(&mut objects, &mut links, 1),
            None,
            "only a linked note unlinks"
        );
    }

    #[test]
    fn undoing_an_unlink_relinks_without_writing_the_board_copy() {
        let path = on_disk("links-undo-unlink", "v1\n");
        let mut links = Links::default();
        read_through(&mut links, &path);
        let linked_copy = vec![note(1, "v1", Some(&path))];
        let mut history = crate::history::History::default();
        history.record(&linked_copy);
        let mut objects = linked_copy.clone();
        detach(&mut objects, &mut links, 1);
        std::fs::write(&path, "v2\n").unwrap();
        let (mut undone, _) = history.undo(&objects, |_| Ok(Vec::new())).unwrap();
        assert_eq!(relinked(&objects, &undone), [1]);
        assert!(released(&objects, &undone).is_empty());
        absorb(&mut undone, &mut links, Some(&[1]), None);
        assert_eq!(
            reconcile(&mut undone, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(read_through(&mut links, &path).as_deref(), Some("v2"));
        assert_eq!(stale(&undone, &path, "v2", None), [(1, "v1".to_string())]);
        history.retext(
            |object| {
                object.shape.file() == Some(path.as_str()) && object.shape.text() == Some("v1")
            },
            "v2",
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "v2\n");
        let redone = history.redo(&undone, |_| unreachable!()).unwrap().objects;
        assert_eq!(texts(&redone), ["v1"], "the unlinked copy keeps its text");
        assert_eq!(redone[0].shape.file(), None);
        assert_eq!(released(&undone, &redone), std::slice::from_ref(&path));

        let mut twins = vec![note(1, "v2", Some(&path)), note(2, "v2", Some(&path))];
        let before = twins.clone();
        detach(&mut twins, &mut links, 1);
        std::fs::write(&path, "v3\n").unwrap();
        let read = read_through(&mut links, &path).unwrap();
        twins[1].shape.set_text(read);
        let mut relinked_copy = twins.clone();
        relinked_copy[0] = before[0].clone();
        assert_eq!(relinked(&twins, &relinked_copy), [1]);
        absorb(&mut relinked_copy, &mut links, Some(&[1]), None);
        assert_eq!(texts(&relinked_copy), ["v3", "v3"]);
        assert_eq!(
            reconcile(&mut relinked_copy, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "v3\n");
    }

    #[test]
    fn unlinking_the_last_note_on_a_path_drops_its_unsaved_write() {
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        links.done(PLAN, Outcome::Failed(linked::Fault::Missing));
        let mut objects = vec![note(1, "offline edit", Some(PLAN))];
        reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(!links.unsaved().is_empty());
        detach(&mut objects, &mut links, 1);
        assert!(links.unsaved().is_empty());
        assert_eq!(links.broken(PLAN), None);
        assert_eq!(links.known(PLAN), None);
        assert_eq!(texts(&objects), ["offline edit"]);
    }

    #[test]
    fn unlinking_one_of_two_notes_on_a_path_leaves_the_other_synced() {
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        let mut objects = vec![note(1, "old", Some(PLAN)), note(2, "old", Some(PLAN))];
        detach(&mut objects, &mut links, 1);
        assert_eq!(links.known(PLAN), Some("old"));
        objects[0].shape.set_text("mine now".into());
        objects[1].shape.set_text("typed".into());
        let (jobs, _) = reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(
            matches!(&jobs[..], [Job::Write { path, text, .. }] if path == PLAN && text == "typed")
        );
        assert_eq!(texts(&objects), ["mine now", "typed"]);
    }

    #[test]
    fn a_pasted_or_loaded_note_takes_the_text_already_known_instead_of_writing_its_copy() {
        let mut objects = vec![
            note(1, "fresh", Some(PLAN)),
            note(2, "stale copy", Some(PLAN)),
        ];
        let mut links = Links::default();
        links.adopt(PLAN, "fresh");
        absorb(&mut objects, &mut links, Some(&[2]), None);
        assert_eq!(texts(&objects), ["fresh", "fresh"]);
        assert_eq!(
            reconcile(&mut objects, &mut links, None, None, &[]),
            (Vec::new(), false)
        );
    }

    #[test]
    fn publish_only_reconciles_only_its_notes() {
        let other = "/notes/other.md";
        let mut objects = vec![
            note(1, "output", Some(PLAN)),
            note(2, "typed", Some(other)),
            note(3, "old", Some(PLAN)),
        ];
        let mut links = Links::default();
        links.adopt(PLAN, "old");
        links.adopt(other, "old");
        let quick = [PLAN.to_string()];
        let (jobs, changed) = reconcile(&mut objects, &mut links, None, Some(&[1, 3]), &quick);
        assert!(changed);
        assert!(
            matches!(&jobs[..], [Job::Write { path, text, durable: false, .. }] if path == PLAN && text == "output"),
            "{jobs:?}"
        );
        assert_eq!(texts(&objects), ["output", "typed", "output"]);
        assert_eq!(
            links.known(other),
            Some("old"),
            "a note outside the ids waits"
        );
        let (jobs, _) = reconcile(&mut objects, &mut links, None, None, &[]);
        assert!(
            matches!(&jobs[..], [Job::Write { path, durable: true, .. }] if path == other),
            "{jobs:?}"
        );
    }
}
