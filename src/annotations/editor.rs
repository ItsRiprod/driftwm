use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cosmic_text::{
    Action, Attrs, AttrsList, Buffer, Color, Edit, Editor, Family, Metrics, Motion, Selection,
    Shaping,
};
use driftmark_core::code;
use driftmark_core::model::{Id, NoteStyle, Shape};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::utils::Transform;

const PAD: f64 = 5.0;
const CODE_PAD: f64 = 12.0;
const TAB_WIDTH: u16 = 4;
const SELECTION: [u8; 4] = [10, 132, 255, 150];

#[derive(Clone, Copy)]
pub enum Key {
    Insert(char),
    Enter,
    Backspace,
    Delete,
    Motion { motion: Motion, select: bool },
    SelectAll,
    Indent,
    Unindent,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum TextKind {
    Prose,
    Code { lang: Option<String> },
}

impl TextKind {
    pub fn of(shape: &Shape) -> Self {
        match shape {
            Shape::Note {
                style: NoteStyle::Code,
                lang,
                ..
            } => Self::Code { lang: lang.clone() },
            _ => Self::Prose,
        }
    }

    fn family(&self) -> Family<'static> {
        match self {
            Self::Prose => Family::SansSerif,
            Self::Code { .. } => Family::Monospace,
        }
    }

    fn pad(&self) -> f64 {
        match self {
            Self::Prose => PAD,
            Self::Code { .. } => CODE_PAD,
        }
    }
}

#[derive(Clone, Copy, Hash)]
pub struct Look {
    pub color: [u8; 4],
    pub backing: Option<[u8; 4]>,
    pub cursor: bool,
}

pub fn key_for(modifiers: &ModifiersState, sym: Keysym) -> Option<Key> {
    let select = modifiers.shift;
    let motion = |plain: Motion, with_ctrl: Motion| {
        Some(Key::Motion {
            motion: if modifiers.ctrl { with_ctrl } else { plain },
            select,
        })
    };
    match sym.raw() {
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(Key::Enter),
        keysyms::KEY_BackSpace => Some(Key::Backspace),
        keysyms::KEY_Delete => Some(Key::Delete),
        keysyms::KEY_Left => motion(Motion::Left, Motion::LeftWord),
        keysyms::KEY_Right => motion(Motion::Right, Motion::RightWord),
        keysyms::KEY_Up => motion(Motion::Up, Motion::Up),
        keysyms::KEY_Down => motion(Motion::Down, Motion::Down),
        keysyms::KEY_Home => motion(Motion::Home, Motion::BufferStart),
        keysyms::KEY_End => motion(Motion::End, Motion::BufferEnd),
        keysyms::KEY_a if modifiers.ctrl => Some(Key::SelectAll),
        keysyms::KEY_Tab if !modifiers.shift => Some(Key::Indent),
        keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Tab => Some(Key::Unindent),
        _ if modifiers.ctrl || modifiers.alt || modifiers.logo => None,
        _ => sym.key_char().filter(|c| !c.is_control()).map(Key::Insert),
    }
}

type Source = (String, u32, i32, TextKind, bool);

pub struct TextView {
    editor: Editor<'static>,
    source: Source,
    kind: TextKind,
    scale: i32,
    extent: Option<(f64, f64)>,
    drawn: Option<u64>,
    buffer: Option<MemoryRenderBuffer>,
}

fn blend(pixels: &mut [u8], width: i32, height: i32, rect: (i32, i32, i32, i32), color: [u8; 4]) {
    let alpha = f32::from(color[3]) / 255.0;
    if alpha <= 0.0 {
        return;
    }
    let under = 1.0 - alpha;
    let (x, y, w, h) = rect;
    for py in y.max(0)..(y + h).min(height) {
        for px in x.max(0)..(x + w).min(width) {
            let i = ((py * width + px) * 4) as usize;
            for offset in 0..3 {
                pixels[i + offset] = (f32::from(color[offset]) * alpha
                    + f32::from(pixels[i + offset]) * under)
                    as u8;
            }
            pixels[i + 3] = (255.0 * alpha + f32::from(pixels[i + 3]) * under) as u8;
        }
    }
}

impl TextView {
    fn new(source: Source) -> Option<Self> {
        let (text, font_bits, scale, kind, _) = &source;
        let mut view = driftwm::text::with_text_engine(|fs, _| {
            let size = f32::from_bits(*font_bits) * *scale as f32;
            let mut buffer = Buffer::new(fs, Metrics::new(size, (size * 1.3).round()));
            buffer.set_size(fs, None, None);
            buffer.set_tab_width(fs, TAB_WIDTH);
            buffer.set_text(
                fs,
                text,
                &Attrs::new().family(kind.family()),
                Shaping::Advanced,
                None,
            );
            let mut editor = Editor::new(buffer);
            editor.set_auto_indent(matches!(kind, TextKind::Code { .. }));
            editor.action(fs, Action::Motion(Motion::BufferEnd));
            Self {
                editor,
                kind: kind.clone(),
                scale: *scale,
                source: source.clone(),
                extent: None,
                drawn: None,
                buffer: None,
            }
        })?;
        view.highlight();
        Some(view)
    }

    fn pad(&self) -> i32 {
        (self.kind.pad() * f64::from(self.scale)).round() as i32
    }

    fn edited(&mut self) {
        self.highlight();
        self.extent = None;
        self.drawn = None;
    }

    fn moved(&mut self) {
        self.drawn = None;
    }

    fn highlight(&mut self) {
        let TextKind::Code { lang } = &self.kind else {
            return;
        };
        let text = self.text();
        let fenced = code::fence(&text);
        let lang = fenced
            .as_ref()
            .map(|fenced| fenced.lang.clone())
            .unwrap_or_else(|| code::shebang(&text))
            .or_else(|| lang.clone());
        let skipped = usize::from(fenced.is_some());
        let family = self.kind.family();
        self.editor.with_buffer_mut(|buffer| {
            let painted = super::highlight::spans(
                lang.as_deref(),
                buffer.lines.iter().skip(skipped).map(|line| line.text()),
            );
            let defaults = Attrs::new().family(family);
            for (index, line) in buffer.lines.iter_mut().enumerate() {
                let mut attrs = AttrsList::new(&defaults);
                let spans = index
                    .checked_sub(skipped)
                    .and_then(|index| painted.get(index));
                for (range, [r, g, b, a]) in spans.into_iter().flatten() {
                    attrs.add_span(
                        range.clone(),
                        &defaults.clone().color(Color::rgba(*r, *g, *b, *a)),
                    );
                }
                line.set_attrs_list(attrs);
            }
        });
    }

    pub fn text(&self) -> String {
        self.editor.with_buffer(|buffer| {
            buffer
                .lines
                .iter()
                .map(|line| line.text())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    pub fn apply(&mut self, key: Key) {
        let code = matches!(self.kind, TextKind::Code { .. });
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| match key {
            Key::Insert(c) => editor.action(fs, Action::Insert(c)),
            Key::Enter => editor.action(fs, Action::Enter),
            Key::Backspace => editor.action(fs, Action::Backspace),
            Key::Delete => editor.action(fs, Action::Delete),
            Key::Motion { motion, select } => {
                match (select, editor.selection()) {
                    (true, Selection::None) => {
                        let cursor = editor.cursor();
                        editor.set_selection(Selection::Normal(cursor));
                    }
                    (false, _) => editor.set_selection(Selection::None),
                    (true, _) => {}
                }
                editor.action(fs, Action::Motion(motion));
            }
            Key::SelectAll => {
                editor.action(fs, Action::Motion(Motion::BufferStart));
                let cursor = editor.cursor();
                editor.set_selection(Selection::Normal(cursor));
                editor.action(fs, Action::Motion(Motion::BufferEnd));
            }
            Key::Indent if code => editor.action(fs, Action::Indent),
            Key::Unindent if code => editor.action(fs, Action::Unindent),
            Key::Indent | Key::Unindent => {}
        });
        match key {
            Key::Motion { .. } | Key::SelectAll => self.moved(),
            _ => self.edited(),
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.editor.delete_selection();
        self.editor.insert_string(text, None);
        self.edited();
    }

    pub fn selected(&self) -> Option<String> {
        self.editor.copy_selection().filter(|text| !text.is_empty())
    }

    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected()?;
        self.editor.delete_selection();
        self.edited();
        Some(text)
    }

    pub fn point(&mut self, x: f64, y: f64, drag: bool) {
        let scale = f64::from(self.scale);
        let pad = self.kind.pad();
        let (x, y) = (((x - pad) * scale) as i32, ((y - pad) * scale) as i32);
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| {
            editor.action(
                fs,
                if drag {
                    Action::Drag { x, y }
                } else {
                    Action::Click { x, y }
                },
            );
        });
        self.moved();
    }

    fn measure(&mut self) -> Option<(f32, f32)> {
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| {
            editor.shape_as_needed(fs, true);
            editor.with_buffer(|buffer| {
                let line = buffer.metrics().line_height;
                let (width, height) = buffer.layout_runs().fold((0.0f32, 0.0f32), |(w, h), run| {
                    (w.max(run.line_w), h.max(run.line_top + run.line_height))
                });
                (width.max(2.0), height.max(line))
            })
        })
    }

    pub fn extent(&mut self) -> Option<(f64, f64)> {
        if self.extent.is_none() {
            let (width, height) = self.measure()?;
            let scale = f64::from(self.scale);
            let pad = self.kind.pad();
            self.extent = Some((
                f64::from(width.ceil()) / scale + 2.0 * pad + 2.0,
                f64::from(height.ceil()) / scale + 2.0 * pad,
            ));
        }
        self.extent
    }

    pub fn raster(&mut self, look: Look) -> Option<&MemoryRenderBuffer> {
        let (width, height) = self.extent()?;
        let mut hasher = std::hash::DefaultHasher::new();
        self.text().hash(&mut hasher);
        format!("{:?}{:?}", self.editor.cursor(), self.editor.selection()).hash(&mut hasher);
        look.hash(&mut hasher);
        let key = hasher.finish();
        if self.drawn == Some(key) && self.buffer.is_some() {
            return self.buffer.as_ref();
        }
        let (scale, pad) = (self.scale, self.pad());
        let width = (width * f64::from(scale)).ceil() as i32;
        let height = (height * f64::from(scale)).ceil() as i32;
        let editor = &mut self.editor;
        let buffer = driftwm::text::with_text_engine(|fs, cache| {
            editor.shape_as_needed(fs, true);
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            if let Some(backing) = look.backing {
                let spread = 3 * scale;
                editor.with_buffer(|buffer| {
                    for run in buffer.layout_runs().filter(|run| run.line_w > 0.0) {
                        blend(
                            &mut pixels,
                            width,
                            height,
                            (
                                pad - spread,
                                pad + run.line_top as i32,
                                run.line_w.ceil() as i32 + 2 * spread,
                                run.line_height.ceil() as i32,
                            ),
                            backing,
                        );
                    }
                });
            }
            let [r, g, b, a] = look.color;
            let text = Color::rgba(r, g, b, a);
            let cursor = if look.cursor {
                text
            } else {
                Color::rgba(0, 0, 0, 0)
            };
            let [sr, sg, sb, sa] = SELECTION;
            editor.draw(
                fs,
                cache,
                text,
                cursor,
                Color::rgba(sr, sg, sb, sa),
                text,
                |x, y, w, h, c| {
                    blend(
                        &mut pixels,
                        width,
                        height,
                        (x + pad, y + pad, w as i32, h as i32),
                        [c.r(), c.g(), c.b(), c.a()],
                    );
                },
            );
            MemoryRenderBuffer::from_slice(
                &pixels,
                Fourcc::Abgr8888,
                (width, height),
                scale,
                Transform::Normal,
                None,
            )
        })?;
        self.buffer = Some(buffer);
        self.drawn = Some(key);
        self.buffer.as_ref()
    }
}

#[derive(Default)]
pub struct Texts {
    views: HashMap<Id, TextView>,
}

impl Texts {
    pub fn view(
        &mut self,
        id: Id,
        text: &str,
        kind: &TextKind,
        font_size: f64,
        scale: i32,
        keep: bool,
    ) -> Option<&mut TextView> {
        let source = (
            text.to_string(),
            (font_size as f32).to_bits(),
            scale,
            kind.clone(),
            super::highlight::ready(),
        );
        let stale = self
            .views
            .get(&id)
            .is_none_or(|view| !keep && view.source != source);
        if stale {
            self.views.insert(id, TextView::new(source)?);
        }
        self.views.get_mut(&id)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut TextView> {
        self.views.get_mut(&id)
    }

    pub fn remove(&mut self, id: Id) {
        self.views.remove(&id);
    }

    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.views.retain(|id, _| keep(*id));
    }
}
