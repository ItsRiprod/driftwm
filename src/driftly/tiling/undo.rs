use std::collections::{HashMap, VecDeque};

use driftly_core::model::Rect;
use driftly_core::protocol::{Response, ViewAt};
use driftly_core::tiling::center;

use crate::state::DriftWm;
use driftwm::stage::ElementId;

const DEPTH: usize = 20;
const SETTLED: f64 = 16.0;

pub struct Step {
    windows: Vec<(u64, Rect, Rect)>,
    partners: Vec<(u64, Option<u64>)>,
    view: Option<ViewAt>,
}

struct Before {
    rects: HashMap<u64, Rect>,
    partners: HashMap<u64, u64>,
    view: Option<ViewAt>,
}

fn push(steps: &mut VecDeque<Step>, step: Step) {
    steps.push_back(step);
    if steps.len() > DEPTH {
        steps.pop_front();
    }
}

fn settled(at: &Rect, left: &Rect) -> bool {
    (at.x - left.x).abs() < 1.0
        && (at.y - left.y).abs() < 1.0
        && (at.w - left.w).abs() <= SETTLED
        && (at.h - left.h).abs() <= SETTLED
}

impl DriftWm {
    fn tile_rects(&self) -> HashMap<u64, Rect> {
        self.tile_occupied(None)
            .into_iter()
            .map(|(id, rect, _)| (id, rect))
            .collect()
    }

    fn tile_before(&self, follow: bool) -> Before {
        let view = follow
            .then(|| self.active_output())
            .flatten()
            .map(|output| {
                let (_, area, zoom) = self.annotation_area(&output);
                ViewAt {
                    center: center(&area),
                    zoom,
                }
            });
        Before {
            rects: self.tile_rects(),
            partners: self.tiling.partners.clone(),
            view,
        }
    }

    fn tile_step(&self, before: Before) -> Option<Step> {
        let mut windows: Vec<(u64, Rect, Rect)> = self
            .tile_rects()
            .into_iter()
            .filter_map(|(id, now)| {
                let was = *before.rects.get(&id)?;
                (was != now).then_some((id, was, now))
            })
            .collect();
        windows.sort_unstable_by_key(|(id, ..)| *id);
        let after = &self.tiling.partners;
        let mut partners: Vec<(u64, Option<u64>)> = before
            .partners
            .keys()
            .chain(after.keys())
            .filter(|id| before.partners.get(id) != after.get(id))
            .map(|id| (*id, before.partners.get(id).copied()))
            .collect();
        partners.sort_unstable();
        partners.dedup();
        (!windows.is_empty() || !partners.is_empty()).then_some(Step {
            windows,
            partners,
            view: before.view,
        })
    }

    pub(crate) fn tile_recorded<T>(
        &mut self,
        follow: bool,
        command: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let before = self.tile_before(follow);
        self.tile_record(before, command)
    }

    pub(super) fn tile_recorded_from<T>(
        &mut self,
        (id, was): (u64, Rect),
        command: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut before = self.tile_before(false);
        before.rects.insert(id, was);
        self.tile_record(before, command)
    }

    fn tile_record<T>(
        &mut self,
        before: Before,
        command: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let done = command(self)?;
        if let Some(step) = self.tile_step(before) {
            self.tiling.redo.clear();
            push(&mut self.tiling.undo, step);
        }
        Ok(done)
    }

    fn tile_restorable(&self, step: &Step) -> Vec<(u64, Rect)> {
        step.windows
            .iter()
            .filter(|(id, _, left)| {
                self.stage
                    .window_by_id(ElementId(*id))
                    .and_then(|element| self.tile_rect(element))
                    .is_some_and(|at| settled(&at, left))
            })
            .map(|(id, back, _)| (*id, *back))
            .collect()
    }

    pub(crate) fn tile_undo(&mut self, redo: bool) -> Result<Response, String> {
        let (step, back) = loop {
            let popped = if redo {
                self.tiling.redo.pop_back()
            } else {
                self.tiling.undo.pop_back()
            };
            let Some(step) = popped else {
                let text = if redo {
                    "Nothing to redo"
                } else {
                    "Nothing to undo"
                };
                self.annotation_notice(text)?;
                return Ok(Response::Notice { text: text.into() });
            };
            let back = self.tile_restorable(&step);
            if !back.is_empty() {
                break (step, back);
            }
        };
        let before = self.tile_before(step.view.is_some());
        for (id, rect) in &back {
            self.tile_to(*id, rect);
        }
        let windows: Vec<u64> = back.iter().map(|(id, _)| *id).collect();
        let put_back =
            |id: u64| windows.contains(&id) || !step.windows.iter().any(|(moved, ..)| *moved == id);
        let alive = |state: &Self, id: u64| state.stage.window_by_id(ElementId(id)).is_some();
        for (id, partner) in step.partners {
            if !put_back(id) || partner.is_some_and(|partner| !put_back(partner)) {
                continue;
            }
            match partner {
                Some(partner) if alive(self, id) && alive(self, partner) => {
                    self.tiling.partners.insert(id, partner);
                }
                Some(_) => {}
                None => {
                    self.tiling.partners.remove(&id);
                }
            }
        }
        if let Some(inverse) = self.tile_step(before) {
            let other = if redo {
                &mut self.tiling.undo
            } else {
                &mut self.tiling.redo
            };
            push(other, inverse);
        }
        Ok(Response::Restored {
            windows,
            view: step.view,
        })
    }
}
