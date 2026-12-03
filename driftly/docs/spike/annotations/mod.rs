pub mod notes;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use smithay::backend::renderer::gles::GlesPixelProgram;
use smithay::backend::renderer::gles::element::PixelShaderElement;

use crate::state::BorderCacheEntry;

const MAX_ITEMS: usize = 4096;
const MAX_POINTS: usize = 4096;
const MAX_EXTENT: f64 = 1.0e7;
const MAX_WIDTH: i32 = 64;
const MAX_REVEAL_MS: u32 = 10_000;
const MAX_TEXT: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Below,
    Attached,
    Above,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Rect {
        rect: [f64; 4],
        #[serde(default)]
        radius: f32,
    },
    Path {
        points: Vec<[f64; 2]>,
        #[serde(default)]
        dash: Option<[f64; 2]>,
    },
    Note {
        pos: [f64; 2],
        text: String,
        size: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub layer: Layer,
    #[serde(default)]
    pub window: Option<u64>,
    pub shape: Shape,
    pub color: [u8; 4],
    pub width: i32,
    #[serde(default)]
    pub reveal_ms: u32,
}

fn in_range(values: &[f64]) -> bool {
    values
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_EXTENT)
}

impl Item {
    fn validate(&self) -> Result<(), String> {
        let id = self.id;
        match &self.shape {
            Shape::Rect { rect, radius } => {
                if !in_range(rect) {
                    return Err(format!("item {id}: rect out of range"));
                }
                if rect[2] <= 0.0 || rect[3] <= 0.0 {
                    return Err(format!("item {id}: rect must have a positive size"));
                }
                if !radius.is_finite() || *radius < 0.0 {
                    return Err(format!("item {id}: radius must be 0 or more"));
                }
            }
            Shape::Path { points, dash } => {
                if points.len() < 2 || points.len() > MAX_POINTS {
                    return Err(format!("item {id}: a path has 2 to {MAX_POINTS} points"));
                }
                if !points.iter().all(|p| in_range(p)) {
                    return Err(format!("item {id}: point out of range"));
                }
                if let Some(dash) = dash
                    && !(in_range(dash) && dash[0] > 0.0 && dash[1] > 0.0)
                {
                    return Err(format!("item {id}: dash lengths must be positive"));
                }
            }
            Shape::Note { pos, text, size } => {
                if !in_range(pos) {
                    return Err(format!("item {id}: position out of range"));
                }
                if text.len() > MAX_TEXT {
                    return Err(format!("item {id}: text is at most {MAX_TEXT} bytes"));
                }
                if !(6.0..=200.0).contains(size) {
                    return Err(format!("item {id}: font size must be 6 to 200"));
                }
            }
        }
        if !(1..=MAX_WIDTH).contains(&self.width) {
            return Err(format!("item {id}: width must be 1 to {MAX_WIDTH}"));
        }
        if self.reveal_ms > MAX_REVEAL_MS {
            return Err(format!("item {id}: reveal_ms is at most {MAX_REVEAL_MS}"));
        }
        if self.layer == Layer::Attached && self.window.is_none() {
            return Err(format!("item {id}: an attached item needs a window"));
        }
        Ok(())
    }
}

pub type StrokeKey = ([i32; 4], [u32; 19]);
pub type StrokeCacheEntry = (PixelShaderElement, StrokeKey);

#[derive(Default)]
pub struct Annotations {
    pub items: Vec<Item>,
    pub borders: HashMap<(String, u64), BorderCacheEntry>,
    pub strokes: HashMap<(String, u64, usize), StrokeCacheEntry>,
    pub stroke_shader: Option<Option<GlesPixelProgram>>,
    pub notes: HashMap<u64, notes::NoteView>,
    pub editing: Option<u64>,
    reveals: HashMap<u64, Instant>,
}

impl Annotations {
    pub fn set(&mut self, items: Vec<Item>) -> Result<(), String> {
        if items.len() > MAX_ITEMS {
            return Err(format!("at most {MAX_ITEMS} items"));
        }
        for item in &items {
            item.validate()?;
        }
        let now = Instant::now();
        let previous = std::mem::take(&mut self.items);
        let unchanged = |id: u64| {
            let new = items.iter().find(|item| item.id == id);
            new.is_some() && new == previous.iter().find(|item| item.id == id)
        };
        self.borders.retain(|(_, id), _| unchanged(*id));
        self.strokes.retain(|(_, id, _), _| unchanged(*id));
        self.notes.retain(|id, _| unchanged(*id));
        if self.editing.is_some_and(|id| !unchanged(id)) {
            self.editing = None;
        }
        self.reveals
            .retain(|id, _| items.iter().any(|item| item.id == *id));
        for item in &items {
            if item.reveal_ms > 0 && !previous.iter().any(|old| old.id == item.id) {
                self.reveals.insert(item.id, now);
            }
        }
        self.items = items;
        Ok(())
    }

    pub fn edit(&mut self, id: Option<u64>) -> Result<(), String> {
        self.stop_editing();
        let Some(id) = id else {
            return Ok(());
        };
        let is_note = self
            .items
            .iter()
            .any(|item| item.id == id && matches!(item.shape, Shape::Note { .. }));
        if !is_note {
            return Err(format!("item {id} is not a note"));
        }
        self.editing = Some(id);
        Ok(())
    }

    pub fn stop_editing(&mut self) {
        let Some(id) = self.editing.take() else {
            return;
        };
        let Some(edited) = self.notes.get(&id).map(notes::NoteView::text) else {
            return;
        };
        if let Some(Shape::Note { text, .. }) = self
            .items
            .iter_mut()
            .find(|item| item.id == id)
            .map(|item| &mut item.shape)
        {
            *text = edited;
        }
    }

    pub fn editing_note(&mut self) -> Option<&mut notes::NoteView> {
        self.notes.get_mut(&self.editing?)
    }

    pub fn note_text(&self, id: u64) -> Option<String> {
        if let Some(note) = self.notes.get(&id) {
            return Some(note.text());
        }
        self.items.iter().find_map(|item| match &item.shape {
            Shape::Note { text, .. } if item.id == id => Some(text.clone()),
            _ => None,
        })
    }

    pub fn progress(&self, item: &Item, now: Instant) -> f64 {
        let Some(start) = self.reveals.get(&item.id) else {
            return 1.0;
        };
        let total = Duration::from_millis(u64::from(item.reveal_ms)).as_secs_f64();
        let t = (now.saturating_duration_since(*start).as_secs_f64() / total).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    pub fn finish_reveals(&mut self, now: Instant) -> bool {
        let items = &self.items;
        let before = self.reveals.len();
        self.reveals.retain(|id, start| {
            items.iter().any(|item| {
                item.id == *id
                    && now.saturating_duration_since(*start)
                        < Duration::from_millis(u64::from(item.reveal_ms))
            })
        });
        before > 0
    }
}
