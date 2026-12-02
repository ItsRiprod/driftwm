use driftmark_core::model::Rect;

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
    objects: Vec<Object>,
    placeholders: Vec<Placeholder>,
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
}

impl History {
    pub fn record(&mut self, objects: Vec<Object>) {
        self.undo.push(Step {
            objects,
            placeholders: Vec::new(),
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

    pub fn forget(&mut self) {
        self.undo.pop();
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    pub fn undo(
        &mut self,
        current: Vec<Object>,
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
        let placeholders = step
            .placeholders
            .into_iter()
            .filter(|placeholder| dismissed.contains(&placeholder.window))
            .collect();
        self.redo.push(Step {
            objects: current,
            placeholders,
        });
        Ok((step.objects, dismissed))
    }

    pub fn redo(
        &mut self,
        current: Vec<Object>,
        mut create: impl FnMut(&Placeholder) -> Result<u64, String>,
    ) -> Result<Redone, String> {
        let mut step = self.redo.pop().ok_or("nothing to redo")?;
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
                        object.rewire(placeholder.window, window);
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
            objects: current,
            placeholders: created,
        });
        Ok(Redone {
            objects: step.objects,
            reopened,
            missing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Binding, Placement};
    use driftmark_core::model::{Color, Shape};

    fn mark(id: u64, window: Option<u64>) -> Object {
        Object {
            id,
            shape: Shape::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                fill: false,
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
            around: Vec::new(),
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
        history.record(before.clone());
        history.created(vec![placeholder(40), placeholder(41)]);
        let pasted = vec![mark(1, None), mark(2, Some(40)), mark(3, Some(41))];

        let mut asked = Vec::new();
        let (restored, closed) = history
            .undo(pasted.clone(), |ids| {
                asked = ids.to_vec();
                Ok(vec![41])
            })
            .unwrap();
        assert_eq!(asked, vec![40, 41]);
        assert_eq!(closed, vec![41], "40 was launched meanwhile and stays");
        assert_eq!(restored, before);

        let mut opened = Vec::new();
        let redone = history
            .redo(restored, |placeholder| {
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
            .undo(redone.objects, |ids| Ok(ids.to_vec()))
            .unwrap();
        assert_eq!(closed, vec![77], "the next undo closes the new placeholder");
    }

    #[test]
    fn redo_rebinds_later_steps_too_and_reports_what_it_cannot_reopen() {
        let mut history = History::default();
        history.record(Vec::new());
        history.created(vec![placeholder(40), placeholder(50)]);
        let pasted = vec![mark(1, Some(40)), mark(2, Some(50))];
        history.record(pasted.clone());
        let edited = vec![mark(1, Some(40))];

        let (back, _) = history.undo(edited, |_| Ok(Vec::new())).unwrap();
        let (_, closed) = history.undo(back, |ids| Ok(ids.to_vec())).unwrap();
        assert_eq!(closed, vec![40, 50]);

        let redone = history
            .redo(Vec::new(), |placeholder| match placeholder.window {
                40 => Ok(90),
                _ => Err("not installed".into()),
            })
            .unwrap();
        assert_eq!(
            redone.missing,
            vec![("editor".into(), "not installed".into())]
        );
        assert_eq!(bound(&redone.objects), vec![Some(90), Some(50)]);
        let again = history.redo(redone.objects, |_| Ok(0)).unwrap();
        assert_eq!(
            bound(&again.objects),
            vec![Some(90)],
            "a later step names the new id as well"
        );
    }

    #[test]
    fn a_failed_dismissal_keeps_the_step() {
        let mut history = History::default();
        history.record(Vec::new());
        history.created(vec![placeholder(40)]);
        assert!(history.undo(Vec::new(), |_| Err("gone".into())).is_err());
        assert_eq!(history.depth(), (1, 0));
    }
}
