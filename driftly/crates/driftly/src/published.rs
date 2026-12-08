use driftly_core::model::{Id, Item};
use driftly_core::patch::Patch;
use driftly_core::protocol::{Change, MAX_REQUEST, Request, Response};

use crate::compositor::{Compositor, encode};

#[derive(Default)]
pub struct Published {
    revision: Option<u64>,
    items: Vec<Item>,
}

fn parts(items: &[Item]) -> Result<Vec<Vec<Item>>, String> {
    let order = Some(items.iter().map(|item| item.id).collect());
    let frame = encode(&Request::Patch {
        base: u64::MAX,
        patch: Patch {
            put: Vec::new(),
            remove: Vec::new(),
            order,
        },
    })?;
    let room = MAX_REQUEST - frame.len() - 1;
    let mut parts = vec![Vec::new()];
    let mut used = 0;
    for item in items {
        let size = serde_json::to_string(item)
            .map_err(|e| e.to_string())?
            .len()
            + 1;
        if used + size > room && parts.last().is_some_and(|part| !part.is_empty()) {
            parts.push(Vec::new());
            used = 0;
        }
        parts
            .last_mut()
            .expect("parts start with one")
            .push(item.clone());
        used += size;
    }
    Ok(parts)
}

fn revision_of(response: Response) -> Result<u64, String> {
    match response {
        Response::Revision { revision } => Ok(revision),
        _ => Err("driftwm answered the items with something else".into()),
    }
}

impl Published {
    pub fn publish(&mut self, compositor: &mut Compositor, items: Vec<Item>) -> Result<(), String> {
        if let Some(base) = self.revision.take() {
            let patch = Patch::between(&self.items, &items);
            if patch.is_empty() {
                self.revision = Some(base);
                return Ok(());
            }
            let request = Request::Patch { base, patch };
            if encode(&request)?.len() < MAX_REQUEST
                && let Ok(Response::Revision { revision }) = compositor.request(&request)
            {
                self.hold(items, revision);
                return Ok(());
            }
        }
        let mut revision = None;
        let mut sent: Vec<Id> = Vec::new();
        for part in parts(&items)? {
            sent.extend(part.iter().map(|item| item.id));
            let request = match revision {
                None => Request::Set { items: part },
                Some(base) => Request::Patch {
                    base,
                    patch: Patch {
                        put: part,
                        remove: Vec::new(),
                        order: Some(sent.clone()),
                    },
                },
            };
            revision = Some(revision_of(compositor.request(&request)?)?);
        }
        self.hold(items, revision.expect("parts start with one"));
        Ok(())
    }

    pub fn changed(&mut self, changes: &[Change], revision: u64) {
        self.follow(revision, |items| {
            for change in changes {
                if let Some(item) = items.iter_mut().find(|item| item.id == change.id) {
                    item.shape = change.shape.clone();
                }
            }
        });
    }

    pub fn edited(&mut self, id: Id, text: &str, revision: u64) {
        self.follow(revision, |items| {
            if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                item.shape.set_text(text.to_owned());
            }
        });
    }

    fn hold(&mut self, items: Vec<Item>, revision: u64) {
        self.items = items;
        self.revision = Some(revision);
    }

    fn follow(&mut self, revision: u64, apply: impl FnOnce(&mut [Item])) {
        match self.revision {
            Some(known) if known + 1 == revision => {
                apply(&mut self.items);
                self.revision = Some(revision);
            }
            Some(known) if known >= revision => {}
            _ => self.revision = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use driftly_core::model::{Color, Layer, MAX_FILE_TEXT, NoteStyle, Shape, Style};
    use serde_json::{Value, json};

    use super::*;

    #[derive(Default)]
    struct Held {
        revision: u64,
        items: Vec<Item>,
        heard: Vec<&'static str>,
    }

    impl Held {
        fn answer(&mut self, request: Request) -> Result<u64, String> {
            match request {
                Request::Set { items } => {
                    self.heard.push("set");
                    self.items = items;
                }
                Request::Patch { base, patch } => {
                    self.heard.push("patch");
                    if base != self.revision {
                        return Err("stale".into());
                    }
                    patch.apply(&mut self.items)?;
                }
                other => panic!("unexpected {other:?}"),
            }
            self.revision += 1;
            Ok(self.revision)
        }

        fn local(&mut self, id: Id, shape: Shape) -> u64 {
            let item = self.items.iter_mut().find(|item| item.id == id).unwrap();
            item.shape = shape;
            self.revision += 1;
            self.revision
        }
    }

    fn fake() -> (Compositor, Arc<Mutex<Held>>) {
        let (daemon, server) = UnixStream::pair().unwrap();
        let held = Arc::new(Mutex::new(Held::default()));
        let shared = held.clone();
        thread::spawn(move || {
            let mut writer = server.try_clone().unwrap();
            for line in BufReader::new(server).lines() {
                let line = line.unwrap();
                if line.len() > MAX_REQUEST {
                    return;
                }
                let value: Value = serde_json::from_str(&line).unwrap();
                let request = serde_json::from_value(value["Annotate"].clone()).unwrap();
                let reply = match shared.lock().unwrap().answer(request) {
                    Ok(revision) => {
                        json!({ "Ok": { "Annotations": { "revision": { "revision": revision } } } })
                    }
                    Err(error) => json!({ "Err": error }),
                };
                writer.write_all(format!("{reply}\n").as_bytes()).unwrap();
            }
        });
        (Compositor::over(daemon).unwrap(), held)
    }

    fn note(id: Id, x: f64, text: &str) -> Item {
        Item {
            id,
            layer: Layer::Below,
            shape: Shape::Note {
                at: [x, 0.0],
                text: text.into(),
                style: NoteStyle::Sticky,
                wrap: None,
                max_height: None,
                file: None,
            },
            style: Style {
                color: Color([255, 255, 255, 255]),
                width: 2.0,
                font_size: 16.0,
            },
            broken: false,
        }
    }

    fn board() -> Vec<Item> {
        (1..=4).map(|id| note(id, id as f64 * 100.0, "x")).collect()
    }

    #[test]
    fn only_the_first_publish_sends_every_item_and_later_ones_send_what_changed() {
        let (mut compositor, held) = fake();
        let mut published = Published::default();
        published.publish(&mut compositor, board()).unwrap();
        published.publish(&mut compositor, board()).unwrap();
        let mut moved = board();
        moved[1] = note(2, 999.0, "x");
        moved.swap(0, 3);
        published.publish(&mut compositor, moved.clone()).unwrap();
        let held = held.lock().unwrap();
        assert_eq!(held.heard, ["set", "patch"]);
        assert_eq!(held.items, moved);
    }

    #[test]
    fn a_change_made_on_the_compositor_side_is_not_sent_back() {
        let (mut compositor, held) = fake();
        let mut published = Published::default();
        published.publish(&mut compositor, board()).unwrap();
        let dragged = note(3, 50.0, "x").shape;
        let revision = held.lock().unwrap().local(3, dragged.clone());
        published.changed(
            &[Change {
                id: 3,
                shape: dragged,
            }],
            revision,
        );
        let revision = held.lock().unwrap().local(1, note(1, 100.0, "typed").shape);
        published.edited(1, "typed", revision);
        let mut after = board();
        after[2] = note(3, 50.0, "x");
        after[0] = note(1, 100.0, "typed");
        published.publish(&mut compositor, after.clone()).unwrap();
        let held = held.lock().unwrap();
        assert_eq!(held.heard, ["set"]);
        assert_eq!(held.items, after);
    }

    #[test]
    fn a_compositor_that_moved_on_unseen_gets_every_item_again() {
        let (mut compositor, held) = fake();
        let mut published = Published::default();
        published.publish(&mut compositor, board()).unwrap();
        held.lock()
            .unwrap()
            .local(2, note(2, 1.0, "elsewhere").shape);
        let mut after = board();
        after.pop();
        published.publish(&mut compositor, after.clone()).unwrap();
        let held = held.lock().unwrap();
        assert_eq!(held.heard, ["set", "patch", "set"]);
        assert_eq!(held.items, after);
    }

    #[test]
    fn an_event_already_overwritten_by_a_later_publish_is_ignored() {
        let (mut compositor, held) = fake();
        let mut published = Published::default();
        published.publish(&mut compositor, board()).unwrap();
        let stale = held.lock().unwrap().local(4, note(4, 7.0, "x").shape);
        let mut after = board();
        after[0] = note(1, 1.0, "x");
        published.publish(&mut compositor, after.clone()).unwrap();
        published.changed(
            &[Change {
                id: 4,
                shape: note(4, 7.0, "x").shape,
            }],
            stale,
        );
        published.publish(&mut compositor, after.clone()).unwrap();
        let held = held.lock().unwrap();
        assert_eq!(held.heard, ["set", "patch", "set"]);
        assert_eq!(held.items, after);
    }

    #[test]
    fn a_board_whose_full_list_is_over_the_request_limit_loads_in_parts() {
        let (mut compositor, held) = fake();
        let linked = |id: Id, fill: &str| {
            let mut item = note(id, id as f64, &fill.repeat(MAX_FILE_TEXT));
            if let Shape::Note { file, .. } = &mut item.shape {
                *file = Some(format!("/notes/{id}.md"));
            }
            item
        };
        let items: Vec<Item> = (1..=40).map(|id| linked(id, "x")).collect();
        let whole = encode(&Request::Set {
            items: items.clone(),
        })
        .unwrap();
        assert!(whole.len() > 2 * MAX_REQUEST, "{}", whole.len());
        let mut published = Published::default();
        published.publish(&mut compositor, items.clone()).unwrap();
        let refreshed: Vec<Item> = (1..=40).map(|id| linked(id, "y")).collect();
        published
            .publish(&mut compositor, refreshed.clone())
            .unwrap();
        let held = held.lock().unwrap();
        let sets = held.heard.iter().filter(|heard| **heard == "set").count();
        assert_eq!(sets, 2, "{:?}", held.heard);
        assert!(held.heard.len() > 4, "{:?}", held.heard);
        assert_eq!(held.items, refreshed);
    }
}
