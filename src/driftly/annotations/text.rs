use std::collections::HashMap;

use cosmic_text::{Attrs, Buffer, Color, Family, Shaping};
use driftly_core::model::Id;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::Transform;

pub struct Label {
    pub buffer: MemoryRenderBuffer,
    pub width: f64,
    pub height: f64,
}

struct Source {
    text: String,
    font_size: u32,
    color: [u8; 4],
    scale: i32,
}

#[derive(Default)]
pub struct Labels {
    owned: HashMap<(Id, u8), (Source, Label)>,
}

fn raster(text: &str, font_size: f64, color: [u8; 4], scale: i32) -> Option<Label> {
    driftwm::text::with_text_engine(|fs, cache| {
        let size = (font_size * f64::from(scale)) as f32;
        let mut buffer = Buffer::new(fs, super::editor::line_metrics(size));
        buffer.set_size(None, None);
        buffer.set_text(
            text,
            &Attrs::new().family(Family::SansSerif),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(fs, false);
        let (text_w, text_h) = buffer.layout_runs().fold((0.0f32, 0.0f32), |(w, h), run| {
            (w.max(run.line_w), h.max(run.line_top + run.line_height))
        });
        let width = (text_w.ceil() as i32).max(1) + 2;
        let height = (text_h.ceil() as i32).max(1);
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        buffer.draw(
            fs,
            cache,
            Color::rgba(color[0], color[1], color[2], color[3]),
            |x, y, w, h, c| {
                let alpha = f32::from(c.a()) / 255.0;
                if alpha <= 0.0 {
                    return;
                }
                let under = 1.0 - alpha;
                for py in y.max(0)..(y + h as i32).min(height) {
                    for px in x.max(0)..(x + w as i32).min(width) {
                        let i = ((py * width + px) * 4) as usize;
                        for (offset, channel) in [c.r(), c.g(), c.b()].into_iter().enumerate() {
                            pixels[i + offset] = (f32::from(channel) * alpha
                                + f32::from(pixels[i + offset]) * under)
                                as u8;
                        }
                        pixels[i + 3] = (255.0 * alpha + f32::from(pixels[i + 3]) * under) as u8;
                    }
                }
            },
        );
        Label {
            buffer: MemoryRenderBuffer::from_slice(
                &pixels,
                Fourcc::Abgr8888,
                (width, height),
                scale,
                Transform::Normal,
                None,
            ),
            width: f64::from(width) / f64::from(scale),
            height: f64::from(height) / f64::from(scale),
        }
    })
}

impl Labels {
    pub fn get(
        &mut self,
        owner: (Id, u8),
        text: &str,
        font_size: f64,
        color: [u8; 4],
        scale: i32,
    ) -> Option<&Label> {
        let font_size_bits = (font_size as f32).to_bits();
        let current = self.owned.get(&owner).is_some_and(|(source, _)| {
            source.text == text
                && source.font_size == font_size_bits
                && source.color == color
                && source.scale == scale
        });
        if !current {
            let label = raster(text, font_size, color, scale)?;
            let source = Source {
                text: text.to_string(),
                font_size: font_size_bits,
                color,
                scale,
            };
            self.owned.insert(owner, (source, label));
        }
        self.owned.get(&owner).map(|(_, label)| label)
    }

    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.owned.retain(|(id, _), _| keep(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fonts;

    #[test]
    fn every_owner_keeps_its_label_however_many_there_are() {
        fonts();
        let mut labels = Labels::default();
        let white = [255; 4];
        for id in 0..300 {
            assert!(
                labels
                    .get((id, 2), &format!("frame {id}"), 16.0, white, 1)
                    .is_some()
            );
        }
        assert_eq!(labels.owned.len(), 300);
        let short = labels.get((7, 2), "f", 16.0, white, 1).unwrap().width;
        let long = labels
            .get((7, 2), "a much longer title", 16.0, white, 1)
            .unwrap()
            .width;
        assert!(long > short, "a new title replaces the old raster");
        assert_eq!(labels.owned.len(), 300);
        labels.retain(|id| id < 100);
        assert_eq!(labels.owned.len(), 100);
    }
}
