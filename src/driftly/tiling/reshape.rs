use driftly_core::model::{Id, Rect};
use driftly_core::tiling;

use super::area;
use crate::state::DriftWm;

struct Layout {
    id: Id,
    frame: Rect,
    members: Vec<(u64, Rect)>,
}

pub struct FrameLayouts(Vec<Layout>);

impl DriftWm {
    pub(crate) fn tile_layouts(&self) -> FrameLayouts {
        let frames = self.tile_frames_by_id();
        if frames.is_empty() {
            return FrameLayouts(Vec::new());
        }
        let owned: Vec<(Id, u64, Rect)> = self
            .tile_occupied(None)
            .into_iter()
            .filter(|(.., tiles)| *tiles)
            .filter_map(|(window, rect, _)| {
                let (owner, ..) = frames
                    .iter()
                    .filter(|(_, frame)| tiling::majority(frame, &rect))
                    .min_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))?;
                Some((*owner, window, rect))
            })
            .collect();
        FrameLayouts(
            frames
                .into_iter()
                .map(|(id, frame)| Layout {
                    id,
                    frame,
                    members: owned
                        .iter()
                        .filter(|(owner, ..)| *owner == id)
                        .map(|(_, window, rect)| (*window, *rect))
                        .collect(),
                })
                .collect(),
        )
    }

    pub(crate) fn tile_reshaped(&mut self, FrameLayouts(before): FrameLayouts) {
        let frames = self.tile_frames_by_id();
        let gap = self.tiling.gap;
        let moves: Vec<(u64, Rect)> = before
            .into_iter()
            .filter_map(|layout| {
                let (_, new) = frames.iter().find(|(id, _)| *id == layout.id)?;
                let old = layout.frame;
                let from = self.tile_inner(&old);
                let rects: Vec<Rect> = layout.members.iter().map(|(_, rect)| *rect).collect();
                let reshaped = (new.w, new.h) != (old.w, old.h);
                (reshaped && !rects.is_empty() && tiling::tidy(&from, &rects))
                    .then(|| (layout.members, from, self.tile_inner(new)))
            })
            .flat_map(|(members, from, to)| {
                members
                    .into_iter()
                    .map(move |(window, rect)| (window, tiling::remap(&rect, &from, &to, gap)))
            })
            .collect();
        if moves
            .iter()
            .any(|(window, to)| !self.tile_fits(*window, to))
        {
            let _ = self.annotation_notice("These windows do not fit in the frame");
        } else if !moves.is_empty() {
            let _ = self.tile_recorded(false, |state| {
                state.tile_all(&moves);
                Ok(())
            });
        }
        self.tile_fill_check();
    }
}
