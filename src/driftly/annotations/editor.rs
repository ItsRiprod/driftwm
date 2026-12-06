use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cosmic_text::{
    Action, Attrs, AttrsList, Buffer, Color, Cursor, Edit, Editor, Family, FontSystem, Metrics,
    Motion, PhysicalGlyph, Renderer, Selection, Shaping, Style as Slant, SwashCache,
    UnderlineStyle, Weight,
};
use driftly_core::code;
use driftly_core::model::{Id, NoteStyle, Shape};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::utils::Transform;

use super::lists::{self, Position, Rewrite};
use super::markdown::{self, Tone};
use super::marks::{self, Target};

const PAD: f64 = 5.0;
const CODE_PAD: f64 = 12.0;
const TAB_WIDTH: u16 = 4;
const SELECTION: [u8; 4] = [10, 132, 255, 150];
const HIDDEN: Color = Color::rgba(0, 0, 0, 0);
const LINE_SPACING: f32 = 1.3;
const HEADING_SCALES: [f32; 6] = [1.6, 1.4, 1.25, 1.1, 1.0, 1.0];
const MUTED: f32 = 0.7;
const FAINT: f32 = 0.45;

#[derive(Clone, Copy)]
pub enum Key {
    Insert(char),
    Enter,
    ShiftEnter,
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
    Markdown,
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
            Shape::Note { .. } => Self::Markdown,
            _ => Self::Prose,
        }
    }

    fn family(&self) -> Family<'static> {
        match self {
            Self::Prose | Self::Markdown => Family::SansSerif,
            Self::Code { .. } => Family::Monospace,
        }
    }

    fn pad(&self) -> f64 {
        match self {
            Self::Prose | Self::Markdown => PAD,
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

#[derive(Clone, Copy, PartialEq)]
struct Ground {
    ink: [u8; 4],
    dark: bool,
}

impl Ground {
    fn of(look: &Look) -> Self {
        Self {
            ink: look.color,
            dark: look.backing.is_some(),
        }
    }

    fn tint(&self, share: f32) -> Color {
        let [r, g, b, a] = self.ink;
        Color::rgba(r, g, b, (f32::from(a) * share) as u8)
    }
}

pub fn line_metrics(size: f32) -> Metrics {
    Metrics::new(size, (size * LINE_SPACING).round())
}

fn markdown_attrs(
    style: &markdown::Style,
    body: Metrics,
    ground: &Ground,
    span: usize,
) -> Attrs<'static> {
    let mut attrs = Attrs::new().family(if style.mono {
        Family::Monospace
    } else {
        Family::SansSerif
    });
    if style.hidden {
        return attrs
            .metrics(Metrics::new(0.0, body.line_height))
            .color(HIDDEN);
    }
    let scale = usize::from(style.heading)
        .checked_sub(1)
        .and_then(|level| HEADING_SCALES.get(level));
    if let Some(scale) = scale {
        attrs = attrs.metrics(line_metrics(body.font_size * scale));
    }
    if style.bold {
        attrs = attrs.weight(Weight::BOLD);
    }
    if style.italic {
        attrs = attrs.style(Slant::Italic);
    }
    if style.strike {
        attrs = attrs.strikethrough();
    }
    if style.underline {
        attrs = attrs.underline(UnderlineStyle::Single);
    }
    if style.strike || style.underline {
        // cosmic-text 0.19 joins decorated glyphs whose decoration data is equal
        // across the plain glyphs between them, so the unused overline color
        // keeps the data of every span distinct
        attrs = attrs.overline_color(Color(span as u32));
    }
    let attrs = match style.tone {
        Tone::Ink => attrs,
        Tone::Muted => attrs.color(ground.tint(MUTED)),
        Tone::Faint => attrs.color(ground.tint(FAINT)),
        Tone::Color([r, g, b, a]) => attrs.color(Color::rgba(r, g, b, a)),
    };
    match style.drawn {
        Some(drawn) => attrs
            .metrics(Metrics::new(
                body.font_size * marks::scale(drawn),
                body.line_height,
            ))
            .color(HIDDEN)
            .metadata(marks::tag(drawn)),
        None => attrs,
    }
}

struct Canvas<'a> {
    fonts: &'a mut FontSystem,
    glyphs: &'a mut SwashCache,
    pixels: &'a mut [u8],
    width: i32,
    height: i32,
    pad: i32,
}

impl Renderer for Canvas<'_> {
    fn rectangle(&mut self, x: i32, y: i32, w: u32, h: u32, color: Color) {
        blend(
            self.pixels,
            self.width,
            self.height,
            (x + self.pad, y + self.pad, w as i32, h as i32),
            color.as_rgba(),
        );
    }

    fn glyph(&mut self, glyph: PhysicalGlyph, color: Color) {
        if color.a() == 0 {
            return;
        }
        let (pixels, width, height, pad) = (&mut *self.pixels, self.width, self.height, self.pad);
        self.glyphs
            .with_pixels(self.fonts, glyph.cache_key, color, |x, y, covered| {
                let [r, g, b, coverage] = covered.as_rgba();
                let alpha = (u16::from(coverage) * u16::from(color.a()) / 255) as u8;
                blend(
                    pixels,
                    width,
                    height,
                    (glyph.x + x + pad, glyph.y + y + pad, 1, 1),
                    [r, g, b, alpha],
                );
            });
    }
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
        keysyms::KEY_Return | keysyms::KEY_KP_Enter if modifiers.shift => Some(Key::ShiftEnter),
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
    revealed: Option<usize>,
    ground: Ground,
    extent: Option<(f64, f64)>,
    drawn: Option<u64>,
    buffer: Option<MemoryRenderBuffer>,
}

pub(super) fn blend(
    pixels: &mut [u8],
    width: i32,
    height: i32,
    rect: (i32, i32, i32, i32),
    color: [u8; 4],
) {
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
            let mut buffer = Buffer::new(fs, line_metrics(size));
            buffer.set_size(None, None);
            buffer.set_tab_width(TAB_WIDTH);
            buffer.set_text(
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
                revealed: None,
                ground: Ground {
                    ink: [u8::MAX; 4],
                    dark: false,
                },
                extent: None,
                drawn: None,
                buffer: None,
            }
        })?;
        view.style();
        Some(view)
    }

    fn pad(&self) -> i32 {
        (self.kind.pad() * f64::from(self.scale)).round() as i32
    }

    fn cursor_line(&self) -> Option<usize> {
        (self.kind == TextKind::Markdown).then(|| self.editor.cursor().line)
    }

    fn laid_out_again(&mut self) {
        self.style();
        self.extent = None;
        self.drawn = None;
    }

    fn edited(&mut self) {
        self.revealed = self.cursor_line();
        self.laid_out_again();
    }

    fn moved(&mut self) {
        self.drawn = None;
        self.reveal(true);
    }

    fn reveal(&mut self, editing: bool) {
        let line = self.cursor_line().filter(|_| editing);
        if line != self.revealed {
            self.revealed = line;
            self.laid_out_again();
        }
    }

    fn stand_on(&mut self, ground: Ground) {
        if self.kind == TextKind::Markdown && self.ground != ground {
            self.ground = ground;
            self.style();
        }
    }

    fn style(&mut self) {
        match &self.kind {
            TextKind::Prose => {}
            TextKind::Markdown => self.format(),
            TextKind::Code { lang } => self.highlight(lang.clone()),
        }
    }

    fn format(&mut self) {
        let mut lines = markdown::spans(&self.text(), self.revealed, self.ground.dark).into_iter();
        let ground = self.ground;
        self.editor.with_buffer_mut(|buffer| {
            let body = buffer.metrics();
            let defaults = Attrs::new().family(Family::SansSerif);
            for line in &mut buffer.lines {
                let mut attrs = AttrsList::new(&defaults);
                let spans = lines.next().unwrap_or_default();
                for (span, (range, style)) in spans.into_iter().enumerate() {
                    attrs.add_span(range, &markdown_attrs(&style, body, &ground, span));
                }
                line.set_attrs_list(attrs);
            }
        });
    }

    fn highlight(&mut self, lang: Option<String>) {
        let text = self.text();
        let fenced = code::fence(&text);
        let lang = fenced
            .as_ref()
            .map(|fenced| fenced.lang.clone())
            .unwrap_or_else(|| code::shebang(&text))
            .or(lang);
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

    fn restructure(&mut self, key: Key, room: usize) -> Option<Rewrite> {
        if self.kind != TextKind::Markdown {
            return None;
        }
        let at = |cursor: Cursor| (cursor.line, cursor.index);
        let (before, rewrite) = match key {
            Key::Enter | Key::ShiftEnter => {
                self.editor.delete_selection();
                let text = self.text();
                let rewrite = lists::enter(
                    &text,
                    at(self.editor.cursor()),
                    matches!(key, Key::ShiftEnter),
                );
                (text, rewrite)
            }
            Key::Indent | Key::Unindent => {
                let anchor = match self.editor.selection() {
                    Selection::Normal(anchor)
                    | Selection::Line(anchor)
                    | Selection::Word(anchor) => Some(at(anchor)),
                    Selection::None => None,
                };
                let text = self.text();
                let rewrite = lists::nest(
                    &text,
                    at(self.editor.cursor()),
                    anchor,
                    matches!(key, Key::Unindent),
                );
                (text, rewrite)
            }
            _ => return None,
        };
        let grown = |rewrite: &Rewrite| {
            rewrite
                .text
                .chars()
                .count()
                .saturating_sub(before.chars().count())
        };
        rewrite.filter(|rewrite| grown(rewrite) <= room)
    }

    fn replace(&mut self, text: &str, cursor: Cursor, selection: Selection) {
        let family = self.kind.family();
        self.editor.with_buffer_mut(|buffer| {
            buffer.set_text(text, &Attrs::new().family(family), Shaping::Advanced, None);
        });
        self.editor.set_cursor(cursor);
        self.editor.set_selection(selection);
        self.edited();
    }

    fn rewrite(&mut self, rewrite: Rewrite) {
        let cursor = |(line, index): Position| Cursor::new(line, index);
        let selection = rewrite
            .anchor
            .map_or(Selection::None, |anchor| Selection::Normal(cursor(anchor)));
        self.replace(&rewrite.text, cursor(rewrite.cursor), selection);
    }

    pub fn task_at(&mut self, x: f64, y: f64) -> Option<Position> {
        let scale = f64::from(self.scale);
        let pad = self.kind.pad();
        let (x, y) = (((x - pad) * scale) as f32, ((y - pad) * scale) as f32);
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| {
            editor.shape_as_needed(fs, true);
            editor.with_buffer(|buffer| {
                marks::collect(buffer)
                    .iter()
                    .find(|mark| mark.hit(x, y))
                    .and_then(|mark| mark.task())
            })
        })
        .flatten()
    }

    pub fn toggle_task_at(&mut self, x: f64, y: f64) -> bool {
        let Some(text) = self
            .task_at(x, y)
            .and_then(|spot| lists::toggled(&self.text(), spot))
        else {
            return false;
        };
        let (cursor, selection) = (self.editor.cursor(), self.editor.selection());
        self.replace(&text, cursor, selection);
        true
    }

    pub fn apply(&mut self, key: Key, room: usize) {
        if let Some(rewrite) = self.restructure(key, room) {
            self.rewrite(rewrite);
            return;
        }
        let code = matches!(self.kind, TextKind::Code { .. });
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| match key {
            Key::Insert(c) => editor.action(fs, Action::Insert(c)),
            Key::Enter | Key::ShiftEnter => editor.action(fs, Action::Enter),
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
        self.stand_on(Ground::of(&look));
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
        let marker = self.ground.tint(MUTED).as_rgba();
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
            let cursor = if look.cursor { text } else { HIDDEN };
            let [sr, sg, sb, sa] = SELECTION;
            let mut canvas = Canvas {
                fonts: fs,
                glyphs: cache,
                pixels: &mut pixels,
                width,
                height,
                pad,
            };
            editor.render(&mut canvas, text, cursor, Color::rgba(sr, sg, sb, sa), text);
            let mut target = Target {
                pixels: &mut pixels,
                width,
                height,
                pad,
            };
            editor.with_buffer(|buffer| {
                for mark in marks::collect(buffer) {
                    mark.draw(&mut target, marker);
                }
            });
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
        editing: bool,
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
            .is_none_or(|view| !editing && view.source != source);
        if stale {
            self.views.insert(id, TextView::new(source)?);
        }
        let view = self.views.get_mut(&id)?;
        view.reveal(editing);
        Some(view)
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
