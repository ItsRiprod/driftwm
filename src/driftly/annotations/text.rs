use std::collections::HashMap;

use cosmic_text::{Attrs, Buffer, Color, Family, Metrics, Shaping};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::Transform;

const MAX_LABELS: usize = 128;

pub struct Label {
    pub buffer: MemoryRenderBuffer,
    pub width: f64,
    pub height: f64,
}

#[derive(Default)]
pub struct Labels {
    cache: HashMap<(String, u32, [u8; 4], i32), Label>,
}

fn raster(text: &str, font_size: f64, color: [u8; 4], scale: i32) -> Option<Label> {
    driftwm::text::with_text_engine(|fs, cache| {
        let size = (font_size * f64::from(scale)) as f32;
        let mut buffer = Buffer::new(fs, Metrics::new(size, (size * 1.3).round()));
        buffer.set_size(fs, None, None);
        buffer.set_text(
            fs,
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
        text: &str,
        font_size: f64,
        color: [u8; 4],
        scale: i32,
    ) -> Option<&Label> {
        let key = (text.to_string(), (font_size as f32).to_bits(), color, scale);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= MAX_LABELS {
                self.cache.clear();
            }
            let label = raster(text, font_size, color, scale)?;
            self.cache.insert(key.clone(), label);
        }
        self.cache.get(&key)
    }
}
