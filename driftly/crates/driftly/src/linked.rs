use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::SystemTime;

use driftly_core::model::MAX_FILE_TEXT;

use crate::board::write_atomically;
use crate::daemon::Msg;

const MAX_FILE_BYTES: u64 = 4 * MAX_FILE_TEXT as u64;
const WORKER_STACK: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

impl Stamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            inode: meta.ino(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Check {
        path: String,
        known: Option<Stamp>,
    },
    Write {
        path: String,
        text: String,
        newline: bool,
        durable: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    Missing,
    Unusable(String),
}

impl Fault {
    pub fn reason(&self) -> &str {
        match self {
            Self::Missing => "the file is missing",
            Self::Unusable(reason) => reason,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Same,
    Read {
        stamp: Stamp,
        text: String,
        newline: bool,
    },
    Wrote {
        stamp: Stamp,
    },
    Failed(Fault),
}

fn fault(error: &std::io::Error) -> Fault {
    match error.kind() {
        std::io::ErrorKind::NotFound => Fault::Missing,
        _ => Fault::Unusable(error.to_string()),
    }
}

fn too_long() -> Fault {
    Fault::Unusable(format!(
        "the file is longer than {MAX_FILE_TEXT} characters"
    ))
}

fn usable(path: &Path) -> Result<std::fs::Metadata, Fault> {
    let meta = std::fs::metadata(path).map_err(|e| fault(&e))?;
    if !meta.is_file() {
        return Err(Fault::Unusable("it is not a file".into()));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(too_long());
    }
    Ok(meta)
}

fn contents(path: &Path) -> Result<(String, bool), Fault> {
    let bytes = std::fs::read(path).map_err(|e| fault(&e))?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| Fault::Unusable("the file is not UTF-8 text".into()))?;
    let newline = text.ends_with('\n');
    if newline {
        text.pop();
    }
    if text.chars().count() > MAX_FILE_TEXT {
        return Err(too_long());
    }
    Ok((text, newline))
}

fn check(path: &Path, known: Option<Stamp>) -> Result<Outcome, Fault> {
    let stamp = Stamp::of(&usable(path)?);
    if known == Some(stamp) {
        return Ok(Outcome::Same);
    }
    let (text, newline) = contents(path)?;
    Ok(Outcome::Read {
        stamp,
        text,
        newline,
    })
}

fn write(path: &Path, text: &str, newline: bool, durable: bool) -> Result<Outcome, Fault> {
    usable(path)?;
    contents(path)?;
    let mut bytes = text.as_bytes().to_vec();
    if newline {
        bytes.push(b'\n');
    }
    let meta = write_atomically(path, &bytes, durable)
        .and_then(|()| std::fs::metadata(path))
        .map_err(|e| fault(&e))?;
    Ok(Outcome::Wrote {
        stamp: Stamp::of(&meta),
    })
}

pub fn run(job: &Job) -> Outcome {
    let done = match job {
        Job::Check { path, known } => check(Path::new(path), *known),
        Job::Write {
            path,
            text,
            newline,
            durable,
        } => write(Path::new(path), text, *newline, *durable),
    };
    done.unwrap_or_else(Outcome::Failed)
}

pub fn spawn(job: Job, tx: Sender<Msg>) {
    let path = match &job {
        Job::Check { path, .. } | Job::Write { path, .. } => path.clone(),
    };
    let worker = std::thread::Builder::new()
        .name("driftly-file".into())
        .stack_size(WORKER_STACK)
        .spawn({
            let tx = tx.clone();
            let path = path.clone();
            move || {
                let _ = tx.send(Msg::Linked(path, run(&job)));
            }
        });
    if let Err(e) = worker {
        let _ = tx.send(Msg::Linked(
            path,
            Outcome::Failed(Fault::Unusable(format!("cannot start a file worker: {e}"))),
        ));
    }
}

#[derive(Default)]
struct Link {
    stamp: Option<Stamp>,
    text: Option<String>,
    newline: bool,
    broken: Option<Fault>,
    busy: bool,
    sent: Option<String>,
    write: Option<String>,
    durable: bool,
    check: bool,
}

pub struct Settled {
    pub read: Option<String>,
    pub next: Option<Job>,
}

#[derive(Default)]
pub struct Links {
    links: HashMap<String, Link>,
}

impl Links {
    fn dispatch(path: &str, link: &mut Link) -> Option<Job> {
        if link.busy {
            return None;
        }
        if let Some(text) = &link.write {
            link.busy = true;
            link.check = false;
            link.sent = Some(text.clone());
            return Some(Job::Write {
                path: path.to_string(),
                text: text.clone(),
                newline: link.newline,
                durable: link.durable,
            });
        }
        if link.check {
            link.busy = true;
            link.check = false;
            return Some(Job::Check {
                path: path.to_string(),
                known: link.stamp,
            });
        }
        None
    }

    fn link(&mut self, path: &str) -> &mut Link {
        self.links.entry(path.to_string()).or_insert_with(|| Link {
            newline: true,
            durable: true,
            ..Link::default()
        })
    }

    pub fn refresh(&mut self, path: &str) -> Option<Job> {
        let link = self.link(path);
        link.check = true;
        Self::dispatch(path, link)
    }

    pub fn write(&mut self, path: &str, text: String, durable: bool) -> Option<Job> {
        if self.unusable(path) {
            return None;
        }
        let link = self.link(path);
        link.text = Some(text.clone());
        link.write = Some(text);
        link.durable = durable;
        match link.broken {
            Some(Fault::Missing) => None,
            _ => Self::dispatch(path, link),
        }
    }

    pub fn adopt(&mut self, path: &str, text: &str) {
        let link = self.link(path);
        if link.text.is_none() {
            link.text = Some(text.to_string());
        }
    }

    pub fn done(&mut self, path: &str, outcome: Outcome) -> Settled {
        let link = self.link(path);
        link.busy = false;
        let sent = link.sent.take();
        let mut read = None;
        let mut failed = false;
        match outcome {
            Outcome::Same => link.broken = None,
            Outcome::Read {
                stamp,
                text,
                newline,
            } => {
                link.stamp = Some(stamp);
                link.broken = None;
                if link.write.is_none() {
                    link.newline = newline;
                    link.text = Some(text.clone());
                    read = Some(text);
                }
            }
            Outcome::Wrote { stamp } => {
                link.stamp = Some(stamp);
                link.broken = None;
                if link.write == sent {
                    link.write = None;
                }
            }
            Outcome::Failed(fault) => {
                link.stamp = None;
                link.check = false;
                if fault != Fault::Missing {
                    link.write = None;
                }
                link.broken = Some(fault);
                failed = true;
            }
        }
        let next = match failed {
            true => None,
            false => Self::dispatch(path, link),
        };
        Settled { read, next }
    }

    pub fn forget(&mut self, path: &str) {
        if let Some(link) = self.links.remove(path)
            && link.busy
        {
            self.links.insert(
                path.to_string(),
                Link {
                    busy: true,
                    sent: link.sent,
                    newline: link.newline,
                    ..Link::default()
                },
            );
        }
    }

    pub fn known(&self, path: &str) -> Option<&str> {
        self.links.get(path)?.text.as_deref()
    }

    pub fn broken(&self, path: &str) -> Option<&str> {
        self.links.get(path)?.broken.as_ref().map(Fault::reason)
    }

    pub fn unusable(&self, path: &str) -> bool {
        self.links
            .get(path)
            .is_some_and(|link| matches!(link.broken, Some(Fault::Unusable(_))))
    }

    pub fn busy(&self, path: &str) -> bool {
        self.links.get(path).is_some_and(|link| link.busy)
    }

    pub fn writing(&self) -> bool {
        self.links
            .values()
            .any(|link| link.busy && link.sent.is_some())
    }

    pub fn unsaved(&self) -> BTreeMap<String, String> {
        self.links
            .iter()
            .filter_map(|(path, link)| Some((path.clone(), link.write.clone()?)))
            .collect()
    }

    pub fn restore(&mut self, unsaved: BTreeMap<String, String>) {
        for (path, text) in unsaved {
            let link = self.link(&path);
            link.text = Some(text.clone());
            link.write = Some(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::board::tests::scratch;

    fn file(dir: &Path, name: &str, text: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_string()
    }

    fn settle(links: &mut Links, path: &str, job: Option<Job>) -> Option<String> {
        let mut job = job;
        let mut read = None;
        while let Some(next) = job {
            let settled = links.done(path, run(&next));
            read = settled.read.or(read);
            job = settled.next;
        }
        read
    }

    #[test]
    fn a_same_stamp_reads_nothing_and_a_changed_size_reads_again() {
        let dir = scratch("linked-stamp");
        let path = file(&dir, "plan.md", "# Plan\n");
        let mut links = Links::default();
        let job = links.refresh(&path);
        assert_eq!(settle(&mut links, &path, job).as_deref(), Some("# Plan"));
        let job = links.refresh(&path);
        assert_eq!(run(job.as_ref().unwrap()), Outcome::Same);
        assert_eq!(settle(&mut links, &path, job), None);
        std::fs::write(&path, "# Plan\n- more\n").unwrap();
        let job = links.refresh(&path);
        assert_eq!(
            settle(&mut links, &path, job).as_deref(),
            Some("# Plan\n- more")
        );
        assert_eq!(links.known(&path), Some("# Plan\n- more"));
    }

    #[test]
    fn a_missing_file_is_broken_and_keeps_what_was_known() {
        let dir = scratch("linked-missing");
        let path = file(&dir, "plan.md", "kept");
        let mut links = Links::default();
        let job = links.refresh(&path);
        settle(&mut links, &path, job);
        std::fs::remove_file(&path).unwrap();
        let job = links.refresh(&path);
        assert_eq!(settle(&mut links, &path, job), None);
        assert_eq!(links.broken(&path), Some("the file is missing"));
        assert_eq!(links.known(&path), Some("kept"));
    }

    #[test]
    fn a_file_that_is_not_text_or_too_long_is_broken_and_not_read() {
        let dir = scratch("linked-bad");
        std::fs::create_dir_all(&dir).unwrap();
        let binary = dir.join("blob.md");
        std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        let long = file(&dir, "long.md", &"x".repeat(MAX_FILE_TEXT + 1));
        for path in [binary.to_str().unwrap(), &long, dir.to_str().unwrap()] {
            let Outcome::Failed(Fault::Unusable(reason)) = run(&Job::Check {
                path: path.to_string(),
                known: None,
            }) else {
                panic!("{path} is read");
            };
            assert!(
                reason.contains("UTF-8")
                    || reason.contains("longer")
                    || reason.contains("not a file"),
                "{reason}"
            );
        }
    }

    #[test]
    fn writing_replaces_the_file_atomically_keeps_its_mode_and_its_last_newline() {
        let dir = scratch("linked-write");
        let path = file(&dir, "plan.md", "old\n");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let mut links = Links::default();
        let job = links.refresh(&path);
        settle(&mut links, &path, job);
        let job = links.write(&path, "new".into(), true);
        settle(&mut links, &path, job);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(leftovers.len(), 1, "no partial file stays behind");
        let job = links.refresh(&path);
        assert_eq!(
            run(job.as_ref().unwrap()),
            Outcome::Same,
            "our own write is known"
        );
    }

    #[test]
    fn writing_through_a_symlink_replaces_its_target_and_keeps_the_link() {
        let dir = scratch("linked-symlink");
        let target = file(&dir.join("real"), "plan.md", "old");
        let link = dir.join("plan.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let link = link.to_str().unwrap().to_string();
        let mut links = Links::default();
        let job = links.write(&link, "new".into(), true);
        settle(&mut links, &link, job);
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    }

    #[test]
    fn a_write_queued_behind_another_sends_only_the_last_text_and_a_check_waits() {
        let mut links = Links::default();
        let path = "/nowhere/plan.md";
        let first = links.write(path, "a".into(), true);
        assert!(matches!(&first, Some(Job::Write { text, .. }) if text == "a"));
        assert_eq!(links.write(path, "b".into(), true), None);
        assert_eq!(links.write(path, "c".into(), true), None);
        assert_eq!(links.refresh(path), None);
        assert!(links.writing());
        let next = links
            .done(
                path,
                Outcome::Wrote {
                    stamp: Stamp {
                        modified: None,
                        len: 1,
                        inode: 1,
                    },
                },
            )
            .next;
        assert!(matches!(&next, Some(Job::Write { text, .. }) if text == "c"));
    }

    #[test]
    fn a_read_that_lands_behind_a_queued_write_does_not_replace_it() {
        let mut links = Links::default();
        let path = "/nowhere/plan.md";
        assert!(links.refresh(path).is_some());
        assert_eq!(links.write(path, "typed".into(), true), None);
        let stamp = Stamp {
            modified: None,
            len: 4,
            inode: 1,
        };
        let settled = links.done(
            path,
            Outcome::Read {
                stamp,
                text: "disk".into(),
                newline: true,
            },
        );
        assert_eq!(settled.read, None);
        assert!(matches!(settled.next, Some(Job::Write { text, .. }) if text == "typed"));
    }

    #[test]
    fn a_failed_write_stays_unsaved_and_the_next_refresh_writes_it() {
        let dir = scratch("linked-unsaved");
        let path = dir.join("plan.md").to_str().unwrap().to_string();
        let mut links = Links::default();
        let job = links.write(&path, "offline edit".into(), true);
        settle(&mut links, &path, job);
        assert_eq!(links.broken(&path), Some("the file is missing"));
        assert!(
            !dir.join("plan.md").exists(),
            "a vanished file is not recreated"
        );
        assert_eq!(
            links.unsaved(),
            BTreeMap::from([(path.clone(), "offline edit".to_string())])
        );
        file(&dir, "plan.md", "from elsewhere\n");
        let job = links.refresh(&path);
        assert!(matches!(&job, Some(Job::Write { .. })));
        settle(&mut links, &path, job);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "offline edit\n");
        assert!(links.unsaved().is_empty());
        let mut restarted = Links::default();
        restarted.restore(BTreeMap::from([(path.clone(), "kept".to_string())]));
        assert!(
            matches!(restarted.refresh(&path), Some(Job::Write { text, .. }) if text == "kept")
        );
    }

    #[test]
    fn an_unsaved_write_from_last_session_skips_a_file_that_grew_too_long() {
        let dir = scratch("linked-grew");
        let long = "x".repeat(MAX_FILE_TEXT + 1);
        let path = file(&dir, "plan.md", &long);
        let binary = dir.join("blob.md");
        std::fs::write(&binary, [0xff, 0xfe]).unwrap();
        let binary = binary.to_str().unwrap().to_string();
        let mut links = Links::default();
        links.restore(BTreeMap::from([
            (path.clone(), "kept".to_string()),
            (binary.clone(), "kept".to_string()),
        ]));
        for target in [&path, &binary] {
            let job = links.refresh(target);
            assert!(matches!(&job, Some(Job::Write { .. })));
            settle(&mut links, target, job);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), long);
        assert_eq!(std::fs::read(&binary).unwrap(), [0xff, 0xfe]);
        assert!(links.unsaved().is_empty(), "the stale text is dropped");
        assert_eq!(
            links.broken(&path),
            Some(format!("the file is longer than {MAX_FILE_TEXT} characters").as_str())
        );
        assert_eq!(links.write(&path, "again".into(), true), None);
        assert!(links.unsaved().is_empty());
    }
}
