use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::SystemTime;

use inotify::{Inotify, WatchDescriptor, WatchMask};
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic};

use crate::state::DriftWm;

struct Watch {
    inotify: Inotify,
    dirs: HashMap<WatchDescriptor, (PathBuf, Vec<OsString>)>,
    stamp: Vec<Option<SystemTime>>,
}

pub fn install(handle: &LoopHandle<'static, DriftWm>) {
    let inotify = match Inotify::init() {
        Ok(inotify) => inotify,
        Err(e) => {
            tracing::warn!("Config hot-reload disabled: inotify init failed: {e}");
            return;
        }
    };
    let fd = match inotify.as_fd().try_clone_to_owned() {
        Ok(fd) => fd,
        Err(e) => {
            tracing::warn!("Config hot-reload disabled: fd clone failed: {e}");
            return;
        }
    };
    let mut watch = Watch {
        inotify,
        dirs: HashMap::new(),
        stamp: Vec::new(),
    };
    watch.sync();
    let source = Generic::new(fd, Interest::READ, Mode::Level);
    let registered = handle.insert_source(source, move |_, _, data: &mut DriftWm| {
        if watch.touched() && watch.stamp != stamp() {
            data.reload_config();
            watch.sync();
        }
        Ok(PostAction::Continue)
    });
    if let Err(e) = registered {
        tracing::warn!("Config hot-reload disabled: {e}");
    }
}

impl Watch {
    fn touched(&mut self) -> bool {
        let mut buffer = [0u8; 4096];
        match self.inotify.read_events(&mut buffer) {
            Ok(events) => events.into_iter().any(|event| {
                event.name.is_some_and(|name| {
                    self.dirs
                        .get(&event.wd)
                        .is_some_and(|(_, names)| names.iter().any(|n| n == name))
                })
            }),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(e) => {
                tracing::warn!("inotify read error: {e}");
                false
            }
        }
    }

    fn sync(&mut self) {
        let mut wanted: HashMap<PathBuf, Vec<OsString>> = HashMap::new();
        for file in driftwm::config::config_files() {
            let real = std::fs::canonicalize(&file).unwrap_or(file);
            if let (Some(dir), Some(name)) = (real.parent(), real.file_name()) {
                wanted
                    .entry(dir.to_owned())
                    .or_default()
                    .push(name.to_owned());
            }
        }
        let stale: Vec<WatchDescriptor> = self
            .dirs
            .iter()
            .filter(|(_, (dir, _))| !wanted.contains_key(dir))
            .map(|(wd, _)| wd.clone())
            .collect();
        for wd in stale {
            self.dirs.remove(&wd);
            let _ = self.inotify.watches().remove(wd);
        }
        for (dir, names) in wanted {
            let mask = WatchMask::CLOSE_WRITE | WatchMask::MOVED_TO | WatchMask::CREATE;
            match self.inotify.watches().add(&dir, mask) {
                Ok(wd) => {
                    self.dirs.insert(wd, (dir, names));
                }
                Err(e) => tracing::warn!("Config hot-reload: cannot watch {dir:?}: {e}"),
            }
        }
        self.stamp = stamp();
    }
}

fn stamp() -> Vec<Option<SystemTime>> {
    driftwm::config::config_files()
        .iter()
        .map(|file| std::fs::metadata(file).and_then(|m| m.modified()).ok())
        .collect()
}
