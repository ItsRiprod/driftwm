use std::collections::HashMap;
use std::sync::Arc;

use driftly_core::model::{Id, Rect};
use driftly_core::protocol::Carried;

use crate::board::Object;

const DEPTH: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Placeholder {
    pub app_id: String,
    pub rect: Rect,
    pub csd: bool,
    pub window: u64,
}

struct Step {
    objects: Vec<Arc<Object>>,
    placeholders: Vec<Placeholder>,
    carried: Option<Carried>,
}

fn shared(objects: &[Object], like: &[Arc<Object>]) -> Vec<Arc<Object>> {
    let known: HashMap<Id, &Arc<Object>> = like.iter().map(|object| (object.id, object)).collect();
    objects
        .iter()
        .map(|object| match known.get(&object.id) {
            Some(same) if ***same == *object => Arc::clone(same),
            _ => Arc::new(object.clone()),
        })
        .collect()
}

fn owned(objects: Vec<Arc<Object>>) -> Vec<Object> {
    objects.into_iter().map(Arc::unwrap_or_clone).collect()
}

pub struct Redone {
    pub objects: Vec<Object>,
    pub reopened: Vec<u64>,
    pub missing: Vec<(String, String)>,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    mark: u64,
}

impl History {
    pub fn record(&mut self, objects: &[Object]) {
        self.mark += 1;
        let like = self.undo.last().map_or(&[][..], |step| &step.objects);
        let objects = shared(objects, like);
        self.undo.push(Step {
            objects,
            placeholders: Vec::new(),
            carried: None,
        });
        if self.undo.len() > DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn created(&mut self, placeholders: Vec<Placeholder>) {
        if let Some(step) = self.undo.last_mut() {
            step.placeholders = placeholders;
        }
    }

    pub fn carried(&mut self, carried: Carried) {
        if let Some(step) = self.undo.last_mut() {
            step.carried = Some(carried);
        }
    }

    pub fn next_carry(&self, redo: bool) -> Option<Carried> {
        let steps = if redo { &self.redo } else { &self.undo };
        let carried = steps.last()?.carried.as_ref()?;
        Some(match redo {
            true => carried.clone(),
            false => carried.reversed(),
        })
    }

    pub fn forget(&mut self) {
        self.mark += 1;
        self.undo.pop();
    }

    pub fn clear(&mut self) {
        self.mark += 1;
        self.undo.clear();
        self.redo.clear();
    }

    pub fn mark(&self) -> u64 {
        self.mark
    }

    pub fn retext(&mut self, which: impl Fn(&Object) -> bool, new: &str) {
        for object in self
            .undo
            .iter_mut()
            .chain(self.redo.iter_mut())
            .flat_map(|step| step.objects.iter_mut())
        {
            if which(object) && object.shape.text() != Some(new) {
                let mut retexted = Object::clone(object);
                retexted.shape.set_text(new.to_string());
                *object = Arc::new(retexted);
            }
        }
    }

    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    pub fn undo(
        &mut self,
        current: &[Object],
        dismiss: impl FnOnce(&[u64]) -> Result<Vec<u64>, String>,
    ) -> Result<(Vec<Object>, Vec<u64>), String> {
        let windows: Vec<u64> = self
            .undo
            .last()
            .ok_or("nothing to undo")?
            .placeholders
            .iter()
            .map(|placeholder| placeholder.window)
            .collect();
        let dismissed = if windows.is_empty() {
            Vec::new()
        } else {
            dismiss(&windows)?
        };
        let step = self.undo.pop().ok_or("nothing to undo")?;
        self.mark += 1;
        let placeholders = step
            .placeholders
            .into_iter()
            .filter(|placeholder| dismissed.contains(&placeholder.window))
            .collect();
        self.redo.push(Step {
            objects: shared(current, &step.objects),
            placeholders,
            carried: step.carried,
        });
        Ok((owned(step.objects), dismissed))
    }

    pub fn redo(
        &mut self,
        current: &[Object],
        mut create: impl FnMut(&Placeholder) -> Result<u64, String>,
    ) -> Result<Redone, String> {
        let mut step = self.redo.pop().ok_or("nothing to redo")?;
        self.mark += 1;
        let mut created = Vec::new();
        let mut missing = Vec::new();
        for placeholder in step.placeholders {
            match create(&placeholder) {
                Ok(window) => {
                    let later = self
                        .redo
                        .iter_mut()
                        .flat_map(|step| step.objects.iter_mut());
                    for object in step.objects.iter_mut().chain(later) {
                        let mut rewired = Object::clone(object);
                        rewired.rewire(placeholder.window, window);
                        if rewired != **object {
                            *object = Arc::new(rewired);
                        }
                    }
                    created.push(Placeholder {
                        window,
                        ..placeholder
                    });
                }
                Err(reason) => missing.push((placeholder.app_id, reason)),
            }
        }
        let reopened = created
            .iter()
            .map(|placeholder| placeholder.window)
            .collect();
        self.undo.push(Step {
            objects: shared(current, &step.objects),
            placeholders: created,
            carried: step.carried,
        });
        Ok(Redone {
            objects: owned(step.objects),
            reopened,
            missing,
        })
    }
}

#[cfg(test)]
mod tests {
    use driftly_core::protocol::CarriedWindow;

    use super::*;
    use crate::board::{Binding, Placement};
    use driftly_core::model::{Color, Shape};

    fn mark(id: u64, window: Option<u64>) -> Object {
        Object {
            id,
            shape: Shape::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                fill: false,
                label: String::new(),
            },
            color: Color([255, 214, 10, 255]),
            width: 4.0,
            placement: match window {
                Some(window) => Placement::Attached(Binding {
                    app_id: "editor".into(),
                    title: "notes".into(),
                    at: None,
                    saved: None,
                    window: Some(window),
                }),
                None => Placement::Below,
            },
            anchors: [None, None],
            font: None,
        }
    }

    fn placeholder(window: u64) -> Placeholder {
        Placeholder {
            app_id: "editor".into(),
            rect: Rect::new(0.0, 0.0, 400.0, 300.0),
            csd: false,
            window,
        }
    }

    fn bound(objects: &[Object]) -> Vec<Option<u64>> {
        objects
            .iter()
            .map(|object| match &object.placement {
                Placement::Attached(binding) => binding.window,
                _ => None,
            })
            .collect()
    }

    #[test]
    fn undoing_a_paste_closes_its_dormant_placeholders_and_redo_reopens_them_with_marks_rebound() {
        let mut history = History::default();
        let before = vec![mark(1, None)];
        history.record(&before);
        history.created(vec![placeholder(40), placeholder(41)]);
        let pasted = vec![mark(1, None), mark(2, Some(40)), mark(3, Some(41))];

        let mut asked = Vec::new();
        let (restored, closed) = history
            .undo(&pasted, |ids| {
                asked = ids.to_vec();
                Ok(vec![41])
            })
            .unwrap();
        assert_eq!(asked, vec![40, 41]);
        assert_eq!(closed, vec![41], "40 was launched meanwhile and stays");
        assert_eq!(restored, before);

        let mut opened = Vec::new();
        let redone = history
            .redo(&restored, |placeholder| {
                opened.push(placeholder.window);
                Ok(77)
            })
            .unwrap();
        assert_eq!(opened, vec![41], "only the closed one is created again");
        assert_eq!(redone.reopened, vec![77]);
        assert!(redone.missing.is_empty());
        assert_eq!(
            bound(&redone.objects),
            vec![None, Some(40), Some(77)],
            "the launched window keeps its marks, the new placeholder takes the closed one's"
        );

        let (_, closed) = history
            .undo(&redone.objects, |ids| Ok(ids.to_vec()))
            .unwrap();
        assert_eq!(closed, vec![77], "the next undo closes the new placeholder");
    }

    #[test]
    fn redo_rebinds_later_steps_too_and_reports_what_it_cannot_reopen() {
        let mut history = History::default();
        history.record(&[]);
        history.created(vec![placeholder(40), placeholder(50)]);
        let pasted = vec![mark(1, Some(40)), mark(2, Some(50))];
        history.record(&pasted);
        let edited = vec![mark(1, Some(40))];

        let (back, _) = history.undo(&edited, |_| Ok(Vec::new())).unwrap();
        let (_, closed) = history.undo(&back, |ids| Ok(ids.to_vec())).unwrap();
        assert_eq!(closed, vec![40, 50]);

        let redone = history
            .redo(&[], |placeholder| match placeholder.window {
                40 => Ok(90),
                _ => Err("not installed".into()),
            })
            .unwrap();
        assert_eq!(
            redone.missing,
            vec![("editor".into(), "not installed".into())]
        );
        assert_eq!(bound(&redone.objects), vec![Some(90), Some(50)]);
        let again = history.redo(&redone.objects, |_| Ok(0)).unwrap();
        assert_eq!(
            bound(&again.objects),
            vec![Some(90)],
            "a later step names the new id as well"
        );
    }

    #[test]
    fn steps_share_every_object_that_did_not_change() {
        let mut history = History::default();
        let mut board: Vec<Object> = (1..=3).map(|id| mark(id, None)).collect();
        history.record(&board);
        board[1].width = 9.0;
        history.record(&board);
        let [first, second] = &history.undo[..] else {
            panic!("two steps");
        };
        let same: Vec<bool> = first
            .objects
            .iter()
            .zip(&second.objects)
            .map(|(a, b)| Arc::ptr_eq(a, b))
            .collect();
        assert_eq!(same, vec![true, false, true]);
        board[2].width = 7.0;
        let (restored, _) = history.undo(&board, |_| Ok(Vec::new())).unwrap();
        let redo = &history.redo[0].objects;
        assert!(Arc::ptr_eq(&redo[0], &history.undo[0].objects[0]));
        assert_eq!(restored[1].width, 9.0);
        assert_eq!(redo[2].width, 7.0);
    }

    #[test]
    fn a_carried_step_moves_its_windows_back_on_undo_and_forward_on_redo() {
        let mut history = History::default();
        history.record(&[mark(1, None)]);
        history.carried(Carried {
            windows: vec![CarriedWindow {
                id: 7,
                at: [100.0, 100.0],
            }],
            by: [30.0, -10.0],
        });
        let moved = vec![mark(1, None)];
        let back = history.next_carry(false).unwrap();
        assert_eq!(
            (back.windows, back.by),
            (
                vec![CarriedWindow {
                    id: 7,
                    at: [130.0, 90.0],
                }],
                [-30.0, 10.0]
            ),
            "undo moves only a window still where the carry left it"
        );
        let (restored, _) = history.undo(&moved, |_| Ok(Vec::new())).unwrap();
        assert_eq!(history.next_carry(false), None);
        let forth = history.next_carry(true).unwrap();
        assert_eq!(forth.by, [30.0, -10.0]);
        history.redo(&restored, |_| Ok(0)).unwrap();
        assert_eq!(history.next_carry(false).unwrap().by, [-30.0, 10.0]);
        history.record(&moved);
        assert_eq!(
            history.next_carry(false),
            None,
            "a later step carries nothing"
        );
    }

    #[test]
    fn a_failed_dismissal_keeps_the_step() {
        let mut history = History::default();
        history.record(&[]);
        history.created(vec![placeholder(40)]);
        assert!(history.undo(&[], |_| Err("gone".into())).is_err());
        assert_eq!(history.depth(), (1, 0));
    }

    fn linked(id: u64, text: &str) -> Object {
        let mut note = mark(id, None);
        note.shape = Shape::Note {
            at: [0.0, 0.0],
            text: text.into(),
            style: driftly_core::model::NoteStyle::Plain,
            wrap: None,
            max_height: None,
            file: Some("/notes/plan.md".into()),
        };
        note
    }

    #[test]
    fn retext_rewrites_only_the_stale_copy_of_that_file_in_every_step() {
        let mut history = History::default();
        let before = history.mark();
        history.record(&[
            linked(1, "cached"),
            linked(2, "typed by hand"),
            mark(3, None),
        ]);
        assert_ne!(history.mark(), before, "a step moves the mark");
        history.retext(
            |object| {
                object.shape.file() == Some("/notes/plan.md")
                    && object.shape.text() == Some("cached")
            },
            "from disk",
        );
        let (objects, _) = history.undo(&[], |_| Ok(Vec::new())).unwrap();
        let texts: Vec<Option<&str>> = objects.iter().map(|object| object.shape.text()).collect();
        assert_eq!(texts, [Some("from disk"), Some("typed by hand"), Some("")]);
    }

    #[test]
    fn the_mark_moves_on_every_record_undo_redo_and_clear() {
        let mut history = History::default();
        let mut seen = vec![history.mark()];
        history.record(&[mark(1, None)]);
        seen.push(history.mark());
        history.undo(&[], |_| Ok(Vec::new())).unwrap();
        seen.push(history.mark());
        history.redo(&[], |_| Ok(0)).unwrap();
        seen.push(history.mark());
        history.clear();
        seen.push(history.mark());
        seen.dedup();
        assert_eq!(seen.len(), 5);
    }
}
