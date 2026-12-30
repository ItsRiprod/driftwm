use driftly_core::model::{Anchor, Id, MAX_TEXT, NoteStyle, Point, Rect, Shape};
use driftly_core::protocol::{Request, Response, WindowRef};
use driftly_core::tiling;
use serde_json::{Value, json};

use super::{Session, binding_of, cancelled, respond};
use crate::board::{Object, Placement};
use crate::command::NoteArgs;
use crate::daemon::Responder;

#[derive(Default)]
pub(super) struct Clipboard {
    copied: Option<Copied>,
    newer: bool,
    waiting: Option<Responder>,
}

#[derive(Clone)]
struct Copied {
    objects: Vec<Object>,
    bounds: Rect,
}

impl Clipboard {
    pub(super) fn changed(&mut self) {
        self.newer = true;
    }
}

fn attaches(shape: &Shape) -> bool {
    !matches!(shape, Shape::Frame { .. } | Shape::Connector { .. })
}

impl Session {
    pub(super) fn copy(&mut self, ids: Vec<Id>) -> Result<Value, String> {
        let items = self.query()?;
        let mut bounds: Option<Rect> = None;
        let mut objects = Vec::new();
        for id in &ids {
            let mut object = self.cloned(*id)?;
            let shown = self.bounds_in(&items, *id)?;
            bounds = Some(bounds.map_or(shown, |bounds| bounds.union(&shown)));
            let resolved = items.iter().find(|item| item.id == *id);
            if matches!(object.placement, Placement::Attached(_)) {
                let origin = resolved.and_then(|item| item.origin).ok_or_else(|| {
                    format!("annotation {id} is not shown: its windows are closed")
                })?;
                object.shape.translate(origin[0], origin[1]);
                object.placement = Placement::Below;
            }
            if let Shape::Connector { from, to, .. } = &mut object.shape {
                let ends = resolved.and_then(|item| item.ends);
                for (index, anchor) in [from, to].into_iter().enumerate() {
                    if let Anchor::Item(target) = anchor
                        && !ids.contains(target)
                    {
                        let ends = ends.ok_or_else(|| format!("arrow {id} is not shown"))?;
                        *anchor = Anchor::Point(ends[index]);
                    }
                }
            }
            objects.push(object);
        }
        let bounds = bounds.ok_or("nothing is selected")?;
        self.clipboard.copied = Some(Copied { objects, bounds });
        self.clipboard.newer = false;
        Ok(json!({ "copied": ids }))
    }

    pub(super) fn paste_at_pointer(&mut self, reply: Responder) -> Result<Option<Value>, String> {
        if self.clipboard.newer || self.clipboard.copied.is_none() {
            match self.compositor.request(&Request::PasteText) {
                Ok(_) => {
                    if let Some(old) = self.clipboard.waiting.replace(reply) {
                        respond(&old, Ok(cancelled()));
                    }
                    return Ok(None);
                }
                Err(error) if self.clipboard.copied.is_none() => return Err(error),
                Err(_) => {}
            }
        }
        self.paste_copied().map(Some)
    }

    fn paste_copied(&mut self) -> Result<Value, String> {
        let copied = self.clipboard.copied.clone().ok_or("nothing is copied")?;
        let (at, under) = match self.compositor.request(&Request::Pointer)? {
            Response::Pointer { at, window } => (at, window),
            _ => return Err("bad reply from driftwm".into()),
        };
        let middle = tiling::center(&copied.bounds);
        let (dx, dy) = (at[0] - middle[0], at[1] - middle[1]);
        let copies = copied
            .objects
            .into_iter()
            .map(|mut object| {
                object.shape.translate(dx, dy);
                if let Some(window) = under.as_ref().filter(|_| attaches(&object.shape)) {
                    object.shape.translate(-window.rect.x, -window.rect.y);
                    object.placement = Placement::Attached(binding_of(window));
                }
                object
            })
            .collect();
        self.insert_group(copies)
    }

    pub(super) fn pasted(&mut self, text: String, at: Point, window: Option<WindowRef>) {
        let Some(reply) = self.clipboard.waiting.take() else {
            return;
        };
        let text: String = text
            .replace('\r', "")
            .trim_end()
            .chars()
            .take(MAX_TEXT)
            .collect();
        let result = if text.trim().is_empty() {
            self.clipboard.newer = false;
            match self.clipboard.copied {
                Some(_) => self.paste_copied(),
                None => Err("the clipboard holds no text".into()),
            }
        } else {
            self.note(NoteArgs {
                at: Some(at),
                window: window.map(|window| window.id),
                text: Some(text),
                style: NoteStyle::Plain,
                size: None,
                color: None,
                layer: None,
                wrap: None,
                max_height: None,
                file: None,
            })
        };
        respond(&reply, result);
    }
}
