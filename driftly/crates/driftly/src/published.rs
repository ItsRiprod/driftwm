use driftly_core::model::{Id, Item};
use driftly_core::patch::Patch;
use driftly_core::protocol::{Change, Request, Response};

use crate::compositor::Compositor;

#[derive(Default)]
pub struct Published {
    revision: Option<u64>,
    items: Vec<Item>,
}

impl Published {
    pub fn publish(&mut self, compositor: &mut Compositor, items: Vec<Item>) -> Result<(), String> {
        if let Some(base) = self.revision.take() {
            let patch = Patch::between(&self.items, &items);
            if patch.is_empty() {
                self.revision = Some(base);
                return Ok(());
            }
            if let Ok(Response::Revision { revision }) =
                compositor.request(&Request::Patch { base, patch })
            {
                self.hold(items, revision);
                return Ok(());
            }
        }
        let request = Request::Set {
            items: items.clone(),
        };
        let Response::Revision { revision } = compositor.request(&request)? else {
            return Err("driftwm answered the items with something else".into());
        };
        self.hold(items, revision);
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

    use driftly_core::model::{Color, Layer, NoteStyle, Shape, Style};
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
}
