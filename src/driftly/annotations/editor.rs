use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use cosmic_text::{
    Action, Attrs, AttrsList, Buffer, BufferLine, Color, Cursor, Edit, Editor, Family, FontSystem,
    LayoutGlyph, LayoutLine, LayoutRun, LineEnding, LineIter, Metrics, Motion, PhysicalGlyph,
    Renderer, Scroll, Selection, Shaping, Style as Slant, SwashCache, UnderlineStyle, Weight,
};
use driftly_core::markdown::Lines;
use driftly_core::model::{Id, MAX_NOTE, Rect, RunMark, Shape};
use driftly_core::protocol::CodeTheme;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::utils::Transform;

use super::code::{self, TAB_WIDTH};
use super::highlight::{self, Cache};
use super::lists;
use super::markdown::{self, Panel, Tone};
use super::marks::{self, Button, Target};
use super::rewrite::{Position, Rewrite};

const PAD: f64 = 5.0;
const PANEL_INSET: f64 = 10.0;
const PANEL_RADIUS: f64 = 6.0;
const FENCE_ROW: f32 = 0.6;
const SELECTION: [u8; 4] = [10, 132, 255, 150];
const HIDDEN: Color = Color::rgba(0, 0, 0, 0);
const LINE_SPACING: f32 = 1.3;
const HEADING_SCALES: [f32; 6] = [1.6, 1.4, 1.25, 1.1, 1.0, 1.0];
const MUTED: f32 = 0.7;
const FAINT: f32 = 0.45;
const FADE_ROWS: f32 = 1.5;
const FOLLOW_ROWS: f32 = 2.0;
const MAX_RASTER: f64 = 8192.0;
const FOLDED_ROW: f32 = 0.01;
const UNDO_DEPTH: usize = 100;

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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextKind {
    Prose,
    Markdown,
}

impl TextKind {
    pub fn of(shape: &Shape) -> Self {
        match shape {
            Shape::Note { .. } => Self::Markdown,
            _ => Self::Prose,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    pub wrap: Option<f64>,
    pub max_height: Option<f64>,
}

impl Fit {
    fn of(shape: &Shape) -> Self {
        match shape {
            Shape::Note {
                wrap, max_height, ..
            } => Self {
                wrap: *wrap,
                max_height: *max_height,
            },
            _ => Self::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Typeset {
    pub kind: TextKind,
    pub fit: Fit,
}

impl Typeset {
    pub fn of(shape: &Shape) -> Self {
        Self {
            kind: TextKind::of(shape),
            fit: Fit::of(shape),
        }
    }
}

#[derive(Clone, Copy, Hash)]
pub struct Look {
    pub color: [u8; 4],
    pub backing: Option<[u8; 4]>,
    pub cursor: bool,
    pub dim: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Ground {
    ink: [u8; 4],
    dim: bool,
}

impl Ground {
    fn of(look: &Look) -> Self {
        Self {
            ink: look.color,
            dim: look.dim,
        }
    }

    fn own(&self, color: [u8; 4]) -> Color {
        let [r, g, b, a] = dimmed(color, self.dim);
        Color::rgba(r, g, b, a)
    }

    fn tint(&self, share: f32) -> Color {
        let [r, g, b, a] = self.ink;
        Color::rgba(r, g, b, (f32::from(a) * share) as u8)
    }
}

fn x_at(glyphs: &[LayoutGlyph], column: usize) -> Option<f32> {
    glyphs
        .iter()
        .find(|glyph| glyph.start >= column)
        .map(|glyph| glyph.x)
}

fn reach(buffer: &Buffer, panel: &Panel, inset: f32) -> Option<(f32, f32, f32)> {
    let mut runs = buffer
        .layout_runs()
        .filter(|run| panel.lines.contains(&run.line_i));
    let first = runs.next()?;
    let x_at = |column: usize| x_at(first.glyphs, column).unwrap_or(0.0);
    let floor = match panel.floor {
        0 => f32::MIN,
        floor => x_at(floor),
    };
    let left = (x_at(panel.column) - inset).max(floor);
    let bottom = runs
        .last()
        .map_or(first.line_top + first.line_height, |run| {
            run.line_top + run.line_height
        });
    Some((left, first.line_top, bottom))
}

fn buttons(buffer: &Buffer, panels: &[Panel], right: f32, inset: f32) -> Vec<Button> {
    let size = buffer.metrics().font_size;
    panels
        .iter()
        .filter_map(|panel| {
            let block = panel.run?;
            let (_, top, bottom) = reach(buffer, panel, inset)?;
            Some(Button::pinned(block, right + inset, top, bottom, size))
        })
        .collect()
}

fn hung(rows: &[LayoutLine], column: usize, width: Option<f32>) -> f32 {
    let (Some(width), true) = (width, rows.len() >= 2) else {
        return 0.0;
    };
    let shift = rows
        .first()
        .and_then(|row| x_at(&row.glyphs, column))
        .unwrap_or(0.0);
    match shift > 0.0 && shift <= width / 2.0 {
        true => shift,
        false => 0.0,
    }
}

fn lay_lines(
    buffer: &mut Buffer,
    fs: &mut FontSystem,
    columns: &[usize],
    stale: &[bool],
) -> Vec<f32> {
    let (width, size, wrap, ellipsize) = (
        buffer.size().0,
        buffer.metrics().font_size,
        buffer.wrap(),
        buffer.ellipsize(),
    );
    let (mono, tab, hinting) = (
        buffer.monospace_width(),
        buffer.tab_width(),
        buffer.hinting(),
    );
    buffer
        .lines
        .iter_mut()
        .zip(stale)
        .enumerate()
        .map(|(index, (line, stale))| {
            let column = columns.get(index).copied().unwrap_or(0);
            if *stale {
                line.reset_layout();
            }
            let rows = line.layout(fs, size, width, wrap, ellipsize, mono, tab, hinting);
            let shift = hung(rows, column, width);
            if *stale && shift > 0.0 {
                line.reset_layout();
                let narrower = width.map(|width| width - shift);
                line.layout(fs, size, narrower, wrap, ellipsize, mono, tab, hinting);
            }
            shift
        })
        .collect()
}

fn tops_and_widest(buffer: &Buffer, hangs: &[f32]) -> (Vec<f32>, f32) {
    let line_height = buffer.metrics().line_height;
    let mut tops = vec![0.0];
    let mut widest = 0.0f32;
    for (line, shift) in buffer.lines.iter().zip(hangs) {
        let rows = line.layout_opt().map_or(&[][..], Vec::as_slice);
        let mut bottom = tops.last().copied().unwrap_or(0.0);
        for (index, row) in rows.iter().enumerate() {
            bottom += row.line_height_opt.unwrap_or(line_height);
            widest = widest.max(row.w + if index > 0 { *shift } else { 0.0 });
        }
        tops.push(bottom);
    }
    (tops, widest)
}

fn source_lines(text: &str) -> Vec<(&str, LineEnding)> {
    let mut lines: Vec<(&str, LineEnding)> = LineIter::new(text)
        .map(|(range, ending)| (&text[range], ending))
        .collect();
    if lines
        .last()
        .is_none_or(|(_, ending)| *ending != LineEnding::None)
    {
        lines.push(("", LineEnding::None));
    }
    lines
}

struct Row {
    top: f32,
    bottom: f32,
    shift: f32,
}

fn shifted<'a>(
    buffer: &'a Buffer,
    hangs: &'a [f32],
) -> impl Iterator<Item = (LayoutRun<'a>, f32)> + 'a {
    let mut last = None;
    buffer.layout_runs().map(move |run| {
        let first = last != Some(run.line_i);
        last = Some(run.line_i);
        let shift = match first {
            true => 0.0,
            false => hangs.get(run.line_i).copied().unwrap_or(0.0),
        };
        (run, shift)
    })
}

fn rows(buffer: &Buffer, hangs: &[f32]) -> Vec<Row> {
    shifted(buffer, hangs)
        .map(|(run, shift)| Row {
            top: run.line_top,
            bottom: run.line_top + run.line_height,
            shift,
        })
        .collect()
}

fn shift_at(rows: &[Row], y: f32) -> f32 {
    rows.iter()
        .find(|row| (row.top..row.bottom).contains(&y))
        .map_or(0.0, |row| row.shift)
}

fn fade(pixels: &mut [u8], width: i32, height: i32, span: i32, top: bool, bottom: bool) {
    let span = span.clamp(1, height.max(1));
    let mut dim = |y: i32, keep: f32| {
        let row = (y * width * 4) as usize..((y + 1) * width * 4) as usize;
        for channel in &mut pixels[row] {
            *channel = (f32::from(*channel) * keep) as u8;
        }
    };
    if top {
        for y in 0..span {
            dim(y, (y + 1) as f32 / span as f32);
        }
    }
    if bottom {
        for y in (height - span).max(0)..height {
            dim(y, (height - y) as f32 / span as f32);
        }
    }
}

pub fn dimmed([r, g, b, a]: [u8; 4], dim: bool) -> [u8; 4] {
    [r, g, b, if dim { a / 2 } else { a }]
}

pub fn line_metrics(size: f32) -> Metrics {
    Metrics::new(size, (size * LINE_SPACING).round())
}

fn markdown_attrs(
    style: &markdown::Style,
    body: Metrics,
    row: f32,
    ground: &Ground,
    span: usize,
) -> Attrs<'static> {
    let mut attrs = Attrs::new().family(if style.mono {
        Family::Monospace
    } else {
        Family::SansSerif
    });
    if style.hidden {
        return attrs.metrics(Metrics::new(0.0, row)).color(HIDDEN);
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
        Tone::Color(color) => attrs.color(ground.own(color)),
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
    rows: Vec<Row>,
    selection: Color,
    right: i32,
}

impl Canvas<'_> {
    fn shift(&self, y: f32) -> i32 {
        shift_at(&self.rows, y).round() as i32
    }
}

impl Renderer for Canvas<'_> {
    fn rectangle(&mut self, x: i32, y: i32, w: u32, h: u32, color: Color) {
        let x = x + self.shift(y as f32 + 0.5);
        let w = match color == self.selection {
            true => (w as i32).min(self.right - x),
            false => w as i32,
        };
        blend(
            self.pixels,
            self.width,
            self.height,
            (x + self.pad, y + self.pad, w, h as i32),
            color.as_rgba(),
        );
    }

    fn glyph(&mut self, glyph: PhysicalGlyph, color: Color) {
        if color.a() == 0 {
            return;
        }
        let shift = self.shift(glyph.y as f32);
        let (pixels, width, height, pad) = (&mut *self.pixels, self.width, self.height, self.pad);
        self.glyphs
            .with_pixels(self.fonts, glyph.cache_key, color, |x, y, covered| {
                let [r, g, b, coverage] = covered.as_rgba();
                let alpha = (u16::from(coverage) * u16::from(color.a()) / 255) as u8;
                blend(
                    pixels,
                    width,
                    height,
                    (glyph.x + shift + x + pad, glyph.y + y + pad, 1, 1),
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
        keysyms::KEY_Page_Up => motion(Motion::PageUp, Motion::PageUp),
        keysyms::KEY_Page_Down => motion(Motion::PageDown, Motion::PageDown),
        keysyms::KEY_a if modifiers.ctrl => Some(Key::SelectAll),
        keysyms::KEY_Tab if !modifiers.shift => Some(Key::Indent),
        keysyms::KEY_ISO_Left_Tab | keysyms::KEY_Tab => Some(Key::Unindent),
        _ if modifiers.ctrl || modifiers.alt || modifiers.logo => None,
        _ => sym.key_char().filter(|c| !c.is_control()).map(Key::Insert),
    }
}

type Source = (u64, u32, i32, TextKind, CodeTheme, bool, u64);

fn stamp(text: &str) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn same_but_text(a: &Source, b: &Source) -> bool {
    (a.1, a.2, a.3, a.4, a.5, a.6) == (b.1, b.2, b.3, b.4, b.5, b.6)
}

#[derive(Default)]
struct Undo {
    back: Vec<(String, Cursor)>,
    forth: Vec<(String, Cursor)>,
    typing: bool,
}

pub struct TextView {
    editor: Editor<'static>,
    undo: Undo,
    source: Source,
    kind: TextKind,
    theme: CodeTheme,
    runners: Rc<[String]>,
    scale: i32,
    revealed: Option<usize>,
    open: bool,
    fit: Fit,
    columns: Vec<usize>,
    hangs: Vec<f32>,
    tops: Vec<f32>,
    widest: f32,
    laid: bool,
    offset: f64,
    bottom: bool,
    highlights: Cache,
    ground: Ground,
    panels: Vec<Panel>,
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
    fn new(text: &str, source: Source, runners: Rc<[String]>) -> Option<Self> {
        let (_, font_bits, scale, kind, theme, _, _) = source;
        let mut view = driftwm::text::with_text_engine(|fs, _| {
            let size = f32::from_bits(font_bits) * scale as f32;
            let mut buffer = Buffer::new(fs, line_metrics(size));
            buffer.set_size(None, None);
            buffer.set_tab_width(TAB_WIDTH);
            buffer.set_text(
                text,
                &Attrs::new().family(Family::SansSerif),
                Shaping::Advanced,
                None,
            );
            let mut editor = Editor::new(buffer);
            editor.action(fs, Action::Motion(Motion::BufferEnd));
            Self {
                editor,
                undo: Undo::default(),
                kind,
                theme,
                runners,
                scale,
                source,
                revealed: None,
                open: false,
                fit: Fit::default(),
                columns: Vec::new(),
                hangs: Vec::new(),
                tops: Vec::new(),
                widest: 0.0,
                laid: false,
                offset: 0.0,
                bottom: false,
                highlights: Cache::default(),
                ground: Ground {
                    ink: [u8::MAX; 4],
                    dim: false,
                },
                panels: Vec::new(),
                extent: None,
                drawn: None,
                buffer: None,
            }
        })?;
        view.style();
        Some(view)
    }

    fn outset(&self) -> f64 {
        match self.panels.is_empty() {
            true => 0.0,
            false => PANEL_INSET - PAD,
        }
    }

    fn margin(&self) -> f64 {
        PAD + self.outset()
    }

    fn pad(&self) -> i32 {
        (self.margin() * f64::from(self.scale)).round() as i32
    }

    fn cursor_line(&self) -> Option<usize> {
        (self.kind == TextKind::Markdown).then(|| self.editor.cursor().line)
    }

    fn laid_out_again(&mut self) {
        self.style();
        self.extent = None;
        self.drawn = None;
    }

    fn changed(&mut self) {
        self.revealed = self.cursor_line();
        self.laid_out_again();
    }

    fn edited(&mut self) {
        self.changed();
        self.follow(FOLLOW_ROWS);
    }

    fn moved(&mut self, margin: f32) {
        self.drawn = None;
        self.reveal(true);
        self.follow(margin);
    }

    fn reveal(&mut self, editing: bool) {
        self.open = editing;
        if !editing {
            self.editor.set_selection(Selection::None);
        }
        let line = self.cursor_line().filter(|_| editing);
        if line == self.revealed {
            return;
        }
        let anchor = self.anchor();
        self.revealed = line;
        self.laid_out_again();
        if let Some((line, from)) = anchor
            && self.lay_out().is_some()
            && let Some(top) = self.tops.get(line).copied()
        {
            self.scrolled_to(top - from);
        }
    }

    fn anchor(&self) -> Option<(usize, f32)> {
        if !self.laid {
            return None;
        }
        let at = self.scrolled();
        let visible = |line: usize| {
            self.tops
                .get(line)
                .is_some_and(|top| *top >= at && *top < at + self.window_px())
        };
        let cursor = self.editor.cursor().line;
        let line = match visible(cursor) {
            true => cursor,
            false => self
                .tops
                .partition_point(|top| *top <= at)
                .saturating_sub(1),
        };
        Some((line, self.tops.get(line)? - at))
    }

    fn fit(&mut self, fit: Fit) {
        if self.fit != fit {
            self.fit = fit;
            self.laid = false;
            self.extent = None;
            self.drawn = None;
        }
    }

    fn wrap_px(&self) -> Option<f32> {
        self.fit.wrap.map(|wrap| {
            ((wrap - 2.0 * PAD - self.outset() - 2.0) * f64::from(self.scale)).max(1.0) as f32
        })
    }

    fn limit(&self) -> f64 {
        self.fit
            .max_height
            .unwrap_or(MAX_NOTE)
            .min(MAX_RASTER / f64::from(self.scale) - (PANEL_INSET - PAD))
    }

    fn window_px(&self) -> f32 {
        ((self.limit() - PAD) * f64::from(self.scale)) as f32
    }

    fn content(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    fn lay_out(&mut self) -> Option<()> {
        if !self.laid {
            let (width, window) = (self.wrap_px(), self.window_px());
            let columns = &self.columns;
            let editor = &mut self.editor;
            let (hangs, tops, widest) = driftwm::text::with_text_engine(|fs, _| {
                editor.with_buffer_mut(|buffer| {
                    let resized = buffer.size() != (width, Some(window));
                    buffer.set_size(width, Some(window));
                    let stale: Vec<bool> = buffer
                        .lines
                        .iter()
                        .map(|line| resized || line.layout_opt().is_none())
                        .collect();
                    buffer.shape_until_scroll(fs, false);
                    let hangs = lay_lines(buffer, fs, columns, &stale);
                    let (tops, widest) = tops_and_widest(buffer, &hangs);
                    (hangs, tops, widest)
                })
            })?;
            (self.hangs, self.tops, self.widest) = (hangs, tops, widest);
            self.laid = true;
            let at = match self.bottom {
                true => f32::MAX,
                false => self.scrolled(),
            };
            self.scrolled_to(at);
        }
        let at = self.scrolled();
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| {
            editor.with_buffer_mut(|buffer| {
                buffer.set_scroll(Scroll::new(0, at, 0.0));
                buffer.shape_until_scroll(fs, false);
            });
        })
    }

    fn cursor_rows(&mut self) -> Option<(f32, f32, f32)> {
        self.lay_out()?;
        let cursor = self.editor.cursor();
        let tops = &self.tops;
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| {
            editor.with_buffer_mut(|buffer| {
                let at = buffer.layout_cursor(fs, cursor)?;
                let line_height = buffer.metrics().line_height;
                let height = |row: &LayoutLine| row.line_height_opt.unwrap_or(line_height);
                let rows = buffer.lines.get(at.line)?.layout_opt()?;
                let top = tops.get(at.line)? + rows.iter().take(at.layout).map(height).sum::<f32>();
                Some((top, top + height(rows.get(at.layout)?), line_height))
            })
        })
        .flatten()
    }

    fn scrolled(&self) -> f32 {
        (self.offset * f64::from(self.scale)) as f32
    }

    fn scrolled_to(&mut self, at: f32) -> bool {
        let max = (self.content() - self.window_px()).max(0.0);
        let at = at.clamp(0.0, max);
        self.bottom = max > 0.0 && at >= max - 0.5;
        let offset = f64::from(at / self.scale as f32);
        let moved = offset != self.offset;
        if moved {
            self.offset = offset;
            self.drawn = None;
        }
        moved
    }

    fn follow(&mut self, margin: f32) {
        let Some((top, bottom, line_height)) = self.cursor_rows() else {
            return;
        };
        let margin = margin * line_height;
        let at = self
            .scrolled()
            .max(bottom + margin - self.window_px())
            .min(top - margin);
        self.scrolled_to(at);
    }

    pub fn begin(&mut self) {
        self.undo = Undo::default();
        self.editor.set_selection(Selection::None);
        let end = self.editor.with_buffer(|buffer| {
            let line = buffer.lines.len() - 1;
            Cursor::new(line, buffer.lines[line].text().len())
        });
        self.editor.set_cursor(end);
        let Some((top, bottom, _)) = self.cursor_rows() else {
            return;
        };
        let at = self.scrolled();
        if top < at || bottom > at + self.window_px() {
            let first = self.editor.with_buffer(|buffer| buffer.hit(0.0, 0.0));
            if let Some(first) = first {
                self.editor.set_cursor(first);
            }
        }
    }

    pub fn scrolls(&mut self) -> bool {
        self.lay_out().is_some() && self.content() > self.window_px()
    }

    pub fn row(&self) -> f64 {
        self.editor
            .with_buffer(|buffer| f64::from(buffer.metrics().line_height))
            / f64::from(self.scale)
    }

    pub fn scroll_by(&mut self, delta: f64) -> bool {
        if self.lay_out().is_none() {
            return false;
        }
        let scale = f64::from(self.scale);
        self.scrolled_to(((self.offset + delta) * scale) as f32)
    }

    pub fn beyond(&mut self, y: f64) -> f64 {
        let Some((_, full)) = self.extent() else {
            return 0.0;
        };
        let (top, bottom) = (self.margin(), self.capped(full));
        if y < top {
            y - top
        } else if y > bottom {
            y - bottom
        } else {
            0.0
        }
    }

    pub fn drag_scroll(&mut self, x: f64, y: f64) -> bool {
        let row = self.row();
        let over = self.beyond(y);
        if over == 0.0 || !self.scroll_by(over.clamp(-row, row)) {
            return false;
        }
        self.point(x, y, true);
        true
    }

    fn capped(&self, height: f64) -> f64 {
        height.min(self.limit() + self.outset())
    }

    fn shift_at(&self, y: f32) -> f32 {
        self.editor
            .with_buffer(|buffer| shift_at(&rows(buffer, &self.hangs), y))
    }

    fn stand_on(&mut self, ground: Ground) {
        if self.kind == TextKind::Markdown && self.ground != ground {
            self.ground = ground;
            self.style();
        }
    }

    fn style(&mut self) {
        self.laid = false;
        match self.kind {
            TextKind::Prose => {}
            TextKind::Markdown => self.format(),
        }
    }

    fn format(&mut self) {
        let formatted = markdown::spans(
            &self.text(),
            self.revealed,
            self.theme,
            &self.runners,
            &mut self.highlights,
        );
        let mut lines = formatted.lines.into_iter();
        let panels = formatted.panels;
        let folded = formatted.folded;
        let before = std::mem::replace(&mut self.columns, formatted.hangs);
        let columns = &self.columns;
        let ground = self.ground;
        self.editor.with_buffer_mut(|buffer| {
            let body = buffer.metrics();
            let fence = (body.line_height * FENCE_ROW).round();
            let defaults = Attrs::new().family(Family::SansSerif);
            let gone = defaults.clone().metrics(Metrics::new(0.0, FOLDED_ROW));
            for (index, line) in buffer.lines.iter_mut().enumerate() {
                let collapsed = panels.iter().any(|panel| panel.collapsed.contains(&index));
                let fold = folded.contains(&index);
                let row = match (fold, collapsed) {
                    (true, _) => FOLDED_ROW,
                    (false, true) => fence,
                    (false, false) => body.line_height,
                };
                let mut attrs = AttrsList::new(if fold { &gone } else { &defaults });
                let spans = lines.next().unwrap_or_default();
                for (span, (range, style)) in spans.into_iter().enumerate() {
                    attrs.add_span(range, &markdown_attrs(&style, body, row, &ground, span));
                }
                if !line.set_attrs_list(attrs) && before.get(index) != columns.get(index) {
                    line.reset_layout();
                }
            }
        });
        self.panels = panels;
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

    pub fn typed(&self) -> (String, usize) {
        let text = self.text();
        let cursor = self.editor.cursor();
        let offset = Lines::of(&text).starts[cursor.line] + cursor.index;
        (text, offset)
    }

    fn restructure(&mut self, key: Key, room: usize) -> Option<Rewrite> {
        if self.kind != TextKind::Markdown {
            return None;
        }
        let at = |cursor: Cursor| (cursor.line, cursor.index);
        let anchor = match self.editor.selection() {
            Selection::Normal(anchor) | Selection::Line(anchor) | Selection::Word(anchor) => {
                Some(at(anchor))
            }
            Selection::None => None,
        };
        let (before, rewrite) = match key {
            Key::Enter | Key::ShiftEnter => {
                self.editor.delete_selection();
                let text = self.text();
                let cursor = at(self.editor.cursor());
                let keep = matches!(key, Key::ShiftEnter);
                let rewrite =
                    code::enter(&text, cursor, keep).or_else(|| lists::enter(&text, cursor, keep));
                (text, rewrite)
            }
            Key::Indent | Key::Unindent => {
                let text = self.text();
                let cursor = at(self.editor.cursor());
                let outward = matches!(key, Key::Unindent);
                let rewrite = code::nest(&text, cursor, anchor, outward)
                    .or_else(|| lists::nest(&text, cursor, anchor, outward));
                (text, rewrite)
            }
            Key::Backspace if anchor.is_none() => {
                let text = self.text();
                let rewrite = code::backspace(&text, at(self.editor.cursor()));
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
        self.splice(text);
        self.editor.set_cursor(cursor);
        self.editor.set_selection(selection);
        self.changed();
    }

    fn rewrite(&mut self, rewrite: Rewrite) {
        let cursor = |(line, index): Position| Cursor::new(line, index);
        let selection = rewrite
            .anchor
            .map_or(Selection::None, |anchor| Selection::Normal(cursor(anchor)));
        self.replace(&rewrite.text, cursor(rewrite.cursor), selection);
        self.follow(FOLLOW_ROWS);
    }

    fn splice(&mut self, text: &str) {
        let lines = source_lines(text);
        self.editor.with_buffer_mut(|buffer| {
            let same = |line: &BufferLine, (text, ending): &(&str, LineEnding)| {
                line.text() == *text && line.ending() == *ending
            };
            let start = buffer
                .lines
                .iter()
                .zip(&lines)
                .take_while(|(line, new)| same(line, new))
                .count();
            let end = buffer.lines[start..]
                .iter()
                .rev()
                .zip(lines[start..].iter().rev())
                .take_while(|(line, new)| same(line, new))
                .count();
            let defaults = Attrs::new().family(Family::SansSerif);
            let fresh = lines[start..lines.len() - end]
                .iter()
                .map(|(text, ending)| {
                    BufferLine::new(*text, *ending, AttrsList::new(&defaults), Shaping::Advanced)
                });
            let old = buffer.lines.len();
            buffer.lines.splice(start..old - end, fresh);
        });
    }

    fn retext(&mut self, text: &str, source: Source) {
        self.splice(text);
        let cursor = self.editor.cursor();
        let kept = self.editor.with_buffer(|buffer| {
            let line = cursor.line.min(buffer.lines.len() - 1);
            let text = buffer.lines[line].text();
            let index = cursor.index.min(text.len());
            match line == cursor.line && text.is_char_boundary(index) {
                true => Cursor::new(line, index),
                false => Cursor::new(line, text.len()),
            }
        });
        self.editor.set_cursor(kept);
        self.editor.set_selection(Selection::None);
        self.source = source;
        self.laid_out_again();
    }

    pub fn task_at(&mut self, x: f64, y: f64) -> Option<Position> {
        let scale = f64::from(self.scale);
        let pad = self.margin();
        let (x, y) = (((x - pad) * scale) as f32, ((y - pad) * scale) as f32);
        self.lay_out()?;
        self.editor.with_buffer(|buffer| {
            marks::collect(buffer)
                .iter()
                .find(|mark| mark.hit(x, y))
                .and_then(|mark| mark.task())
        })
    }

    pub fn glyph_at(&mut self, x: f64, y: f64) -> Option<Position> {
        let scale = f64::from(self.scale);
        let pad = self.margin();
        let y = ((y - pad) * scale) as f32;
        self.lay_out()?;
        let x = ((x - pad) * scale) as f32 - self.shift_at(y);
        self.editor.with_buffer(|buffer| {
            buffer
                .layout_runs()
                .filter(|run| (run.line_top..run.line_top + run.line_height).contains(&y))
                .find_map(|run| {
                    run.glyphs
                        .iter()
                        .find(|glyph| glyph.w > 0.0 && (glyph.x..glyph.x + glyph.w).contains(&x))
                        .map(|glyph| (run.line_i, glyph.start))
                })
        })
    }

    pub fn run_at(&mut self, x: f64, y: f64) -> Option<usize> {
        let scale = f64::from(self.scale);
        let pad = self.margin();
        let (x, y) = (((x - pad) * scale) as f32, ((y - pad) * scale) as f32);
        self.lay_out()?;
        let (right, inset) = (self.right(), (PANEL_INSET * scale) as f32);
        self.editor.with_buffer(|buffer| {
            buttons(buffer, &self.panels, right, inset)
                .iter()
                .find(|button| button.hit(x, y))
                .map(|button| button.block)
        })
    }

    fn follow_end(&mut self) {
        self.bottom = true;
        self.laid = false;
    }

    pub fn toggle_task_at(&mut self, x: f64, y: f64) -> bool {
        let Some(text) = self
            .task_at(x, y)
            .and_then(|(line, index)| driftly_core::edit::toggle_task(&self.text(), line, index))
        else {
            return false;
        };
        let (cursor, selection) = (self.editor.cursor(), self.editor.selection());
        self.tracked(false, |view| view.replace(&text, cursor, selection));
        true
    }

    fn tracked(&mut self, typing: bool, edit: impl FnOnce(&mut Self)) {
        let before = (self.text(), self.editor.cursor());
        edit(self);
        if self.text() == before.0 {
            return;
        }
        if !(typing && self.undo.typing) {
            self.undo.back.push(before);
            if self.undo.back.len() > UNDO_DEPTH {
                self.undo.back.remove(0);
            }
        }
        self.undo.forth.clear();
        self.undo.typing = typing;
    }

    pub fn undo(&mut self, redo: bool) -> bool {
        let now = (self.text(), self.editor.cursor());
        let undo = &mut self.undo;
        let (from, to) = match redo {
            true => (&mut undo.forth, &mut undo.back),
            false => (&mut undo.back, &mut undo.forth),
        };
        let Some((text, cursor)) = from.pop() else {
            return false;
        };
        to.push(now);
        undo.typing = false;
        self.replace(&text, cursor, Selection::None);
        self.follow(FOLLOW_ROWS);
        true
    }

    pub fn apply(&mut self, key: Key, room: usize) {
        match key {
            Key::Motion { .. } | Key::SelectAll => {
                self.undo.typing = false;
                self.apply_key(key, room);
            }
            Key::Insert(c) => self.tracked(!c.is_whitespace(), |view| view.apply_key(key, room)),
            _ => self.tracked(false, |view| view.apply_key(key, room)),
        }
    }

    fn apply_key(&mut self, key: Key, room: usize) {
        if let Some(rewrite) = self.restructure(key, room) {
            self.rewrite(rewrite);
            return;
        }
        self.lay_out();
        let editor = &mut self.editor;
        driftwm::text::with_text_engine(|fs, _| match key {
            Key::Insert(c) => editor.action(fs, Action::Insert(c)),
            Key::Enter | Key::ShiftEnter => {
                editor.action(fs, Action::Enter);
                let line = editor.cursor().line;
                editor.with_buffer_mut(|buffer| buffer.lines[line].reset_layout());
            }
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
            Key::Indent | Key::Unindent => {}
        });
        match key {
            Key::Motion { .. } | Key::SelectAll => self.moved(FOLLOW_ROWS),
            _ => self.edited(),
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.tracked(false, |view| {
            view.editor.delete_selection();
            view.editor.insert_string(text, None);
            view.edited();
        });
    }

    pub fn selected(&self) -> Option<String> {
        self.editor.copy_selection().filter(|text| !text.is_empty())
    }

    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected()?;
        self.tracked(false, |view| {
            view.editor.delete_selection();
            view.edited();
        });
        Some(text)
    }

    pub fn point(&mut self, x: f64, y: f64, drag: bool) {
        self.undo.typing = false;
        let scale = f64::from(self.scale);
        let pad = self.margin();
        let y = ((y - pad) * scale) as f32;
        self.lay_out();
        let x = (((x - pad) * scale) as f32 - self.shift_at(y)) as i32;
        let y = y as i32;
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
        self.moved(0.0);
    }

    fn right(&self) -> f32 {
        self.wrap_px().unwrap_or(self.widest)
    }

    fn measure(&mut self) -> Option<(f32, f32)> {
        self.lay_out()?;
        let line = self
            .editor
            .with_buffer(|buffer| buffer.metrics().line_height);
        Some((self.right().max(2.0), self.content().max(line)))
    }

    pub fn extent(&mut self) -> Option<(f64, f64)> {
        if self.extent.is_none() {
            let (width, height) = self.measure()?;
            let scale = f64::from(self.scale);
            let pad = self.margin();
            let width = match self.fit.wrap {
                Some(wrap) => wrap + self.outset(),
                None => f64::from(width.ceil()) / scale + 2.0 * pad + 2.0,
            }
            .min(MAX_RASTER / scale);
            self.extent = Some((width, f64::from(height.ceil()) / scale + 2.0 * pad));
        }
        self.extent
    }

    pub fn frame(&mut self) -> Option<Rect> {
        let (width, height) = self.extent()?;
        let outset = self.outset();
        Some(Rect::new(-outset, -outset, width, self.capped(height)))
    }

    pub fn raster(&mut self, look: Look, runs: &[RunMark]) -> Option<&MemoryRenderBuffer> {
        self.stand_on(Ground::of(&look));
        let (width, full) = self.extent()?;
        let height = self.capped(full);
        let mut hasher = std::hash::DefaultHasher::new();
        self.source.0.hash(&mut hasher);
        format!(
            "{:?}{:?}{:?}{}{}{}{:?}",
            self.editor.cursor(),
            self.editor.selection(),
            self.fit,
            self.open,
            self.offset,
            self.limit(),
            runs
        )
        .hash(&mut hasher);
        look.hash(&mut hasher);
        let key = hasher.finish();
        if self.drawn == Some(key) && self.buffer.is_some() {
            return self.buffer.as_ref();
        }
        self.lay_out()?;
        let (scale, pad) = (self.scale, self.pad());
        let at = (self.offset * f64::from(scale)) as f32;
        let (above, below) = (at > 0.0, at + self.window_px() < self.content());
        let right = self.right();
        let width = (width * f64::from(scale)).ceil() as i32;
        let height = (height * f64::from(scale)).ceil() as i32;
        let marker = self.ground.tint(MUTED).as_rgba();
        let inset = (PANEL_INSET * f64::from(scale)) as f32;
        let round = (PANEL_RADIUS * f64::from(scale)) as f32;
        let theme = self.theme;
        let (panels, hangs) = (&self.panels, &self.hangs);
        let editor = &mut self.editor;
        let buffer = driftwm::text::with_text_engine(|fs, cache| {
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            editor.with_buffer(|buffer| {
                let paneled = |line: usize| panels.iter().any(|panel| panel.lines.contains(&line));
                if let Some(backing) = look.backing {
                    let spread = 3 * scale;
                    for (run, shift) in shifted(buffer, hangs)
                        .filter(|(run, _)| run.line_w > 0.0 && !paneled(run.line_i))
                    {
                        blend(
                            &mut pixels,
                            width,
                            height,
                            (
                                pad + shift.round() as i32 - spread,
                                pad + run.line_top as i32,
                                run.line_w.ceil() as i32 + 2 * spread,
                                run.line_height.ceil() as i32,
                            ),
                            backing,
                        );
                    }
                }
                let mut target = Target {
                    pixels: &mut pixels,
                    width,
                    height,
                    pad,
                };
                let shift = pad as f32;
                for (left, top, bottom) in panels
                    .iter()
                    .filter_map(|panel| reach(buffer, panel, inset))
                {
                    target.rounded(
                        (
                            left + shift,
                            top + shift,
                            right + inset + shift,
                            bottom + shift,
                        ),
                        round,
                        dimmed(highlight::background(theme), look.dim),
                    );
                }
            });
            let [r, g, b, a] = look.color;
            let text = Color::rgba(r, g, b, a);
            let typing = editor.cursor().line;
            let cursor = match look.cursor {
                false => HIDDEN,
                true if panels.iter().any(|panel| panel.lines.contains(&typing)) => {
                    let [r, g, b, a] = highlight::foreground(theme);
                    Color::rgba(r, g, b, a)
                }
                true => text,
            };
            let [sr, sg, sb, sa] = SELECTION;
            let selection = Color::rgba(sr, sg, sb, sa);
            let mut canvas = Canvas {
                fonts: fs,
                glyphs: cache,
                pixels: &mut pixels,
                width,
                height,
                pad,
                rows: editor.with_buffer(|buffer| rows(buffer, hangs)),
                selection,
                right: right.ceil() as i32,
            };
            editor.render(&mut canvas, text, cursor, selection, text);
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
            if above || below {
                let span = editor.with_buffer(|buffer| buffer.metrics().line_height) * FADE_ROWS;
                fade(
                    &mut pixels,
                    width,
                    height,
                    span.round() as i32,
                    above,
                    below,
                );
            }
            let mut target = Target {
                pixels: &mut pixels,
                width,
                height,
                pad,
            };
            let colors = (highlight::foreground(theme), highlight::background(theme));
            editor.with_buffer(|buffer| {
                for button in buttons(buffer, panels, right, inset) {
                    let state = runs
                        .iter()
                        .find(|run| run.block == button.block)
                        .map(|run| run.state);
                    button.draw(&mut target, state, colors, look.dim);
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
    pub theme: CodeTheme,
    runners: Rc<[String]>,
    runners_stamp: u64,
    views: HashMap<Id, TextView>,
    stamps: HashMap<Id, u64>,
    tails: HashMap<Id, bool>,
}

impl Texts {
    pub fn view(
        &mut self,
        id: Id,
        text: &str,
        typeset: &Typeset,
        font_size: f64,
        scale: i32,
        editing: bool,
    ) -> Option<&mut TextView> {
        let stamp = *self.stamps.entry(id).or_insert_with(|| stamp(text));
        let source = (
            stamp,
            (font_size as f32).to_bits(),
            scale,
            typeset.kind,
            self.theme,
            highlight::ready(),
            self.runners_stamp,
        );
        let known = self
            .views
            .get(&id)
            .map(|view| (view.source == source, same_but_text(&view.source, &source)));
        match known {
            Some((true, _)) => {}
            Some(_) if editing => {}
            Some((false, true)) => self.views.get_mut(&id)?.retext(text, source),
            _ => {
                let scroll = self
                    .views
                    .get(&id)
                    .map_or((0.0, false), |view| (view.offset, view.bottom));
                let mut view = TextView::new(text, source, Rc::clone(&self.runners))?;
                (view.offset, view.bottom) = scroll;
                if let Some(writing) = self.tails.get(&id).copied() {
                    view.follow_end();
                    if !writing {
                        self.tails.remove(&id);
                    }
                }
                self.views.insert(id, view);
            }
        }
        let view = self.views.get_mut(&id)?;
        view.fit(typeset.fit);
        view.reveal(editing);
        Some(view)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut TextView> {
        self.views.get_mut(&id)
    }

    pub fn runners(&self) -> &[String] {
        &self.runners
    }

    pub fn set_runners(&mut self, runners: Vec<String>) -> bool {
        if *self.runners == *runners {
            return false;
        }
        self.runners_stamp = stamp(&runners.join("\n"));
        self.runners = runners.into();
        true
    }

    pub fn arrived(&mut self, id: Id, tail: bool) {
        self.stamps.remove(&id);
        let view = self.views.get_mut(&id);
        match (tail, view) {
            (true, view) => {
                self.tails.insert(id, true);
                if let Some(view) = view {
                    view.follow_end();
                }
            }
            (false, Some(_)) => {
                self.tails.remove(&id);
            }
            (false, None) => {
                if let Some(writing) = self.tails.get_mut(&id) {
                    *writing = false;
                }
            }
        }
    }

    pub fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.views.retain(|id, _| keep(*id));
        self.stamps.retain(|id, _| keep(*id));
        self.tails.retain(|id, _| keep(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unshaped(view: &TextView) -> Vec<usize> {
        view.editor.with_buffer(|buffer| {
            buffer
                .lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.shape_opt().is_none())
                .map(|(index, _)| index)
                .collect()
        })
    }

    #[test]
    fn an_incremental_update_reshapes_only_the_changed_lines() {
        crate::tests::fonts();
        let mut texts = Texts::default();
        let typeset = Typeset {
            kind: TextKind::Markdown,
            fit: Fit::default(),
        };
        let shown = |texts: &mut Texts, text: &str| {
            texts.arrived(1, false);
            let view = texts.view(1, text, &typeset, 16.0, 1, false).unwrap();
            let fresh = unshaped(view);
            view.extent();
            assert_eq!(view.text(), text);
            fresh
        };
        let before = (0..20)
            .map(|row| format!("row {row}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(shown(&mut texts, &before).len(), 20);
        let retyped = before.replace("row 7", "row seven");
        assert_eq!(shown(&mut texts, &retyped), [7]);
        let grown = retyped.replace("row 12", "row 12\nnew\nrows");
        assert_eq!(shown(&mut texts, &grown), [13, 14]);
        let shrunk = grown.replace("row 3\nrow 4\n", "");
        assert_eq!(shown(&mut texts, &shrunk), Vec::<usize>::new());
    }

    #[test]
    fn the_text_cache_key_changes_with_the_text_but_copies_nothing() {
        crate::tests::fonts();
        let mut texts = Texts::default();
        let typeset = Typeset {
            kind: TextKind::Markdown,
            fit: Fit::default(),
        };
        let look = Look {
            color: [255; 4],
            backing: None,
            cursor: false,
            dim: false,
        };
        let drawn = |texts: &mut Texts, text: &str| {
            let view = texts.view(1, text, &typeset, 16.0, 1, false).unwrap();
            view.raster(look, &[]).unwrap();
            (view.text(), view.drawn.unwrap())
        };
        let (shown, first) = drawn(&mut texts, "one");
        assert_eq!(shown, "one");
        assert_eq!(
            drawn(&mut texts, "two"),
            ("one".to_string(), first),
            "a draw reads the stamp taken when the text arrived, never the text"
        );
        texts.arrived(1, false);
        let (shown, second) = drawn(&mut texts, "two");
        assert_eq!(shown, "two");
        assert_ne!(first, second);
        let source = &texts.get_mut(1).unwrap().source;
        assert_eq!(source.0, stamp("two"));
    }
}
