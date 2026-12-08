use std::ops::{Range, RangeInclusive};

use driftly_core::code::{Block, blocks};
use driftly_core::fence;
use driftly_core::markdown::{Lines, frontmatter, parse};
use driftly_core::protocol::CodeTheme;
use pulldown_cmark::{BlockQuoteKind, Event, Tag, TagEnd};

use super::highlight::Cache;

fn callout_color(kind: BlockQuoteKind) -> [u8; 4] {
    match kind {
        BlockQuoteKind::Note => [88, 166, 255, 255],
        BlockQuoteKind::Tip => [63, 185, 80, 255],
        BlockQuoteKind::Important => [163, 113, 247, 255],
        BlockQuoteKind::Warning => [210, 153, 34, 255],
        BlockQuoteKind::Caution => [248, 81, 73, 255],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Ink,
    Muted,
    Faint,
    Color([u8; 4]),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub mono: bool,
    pub tone: Tone,
    pub hidden: bool,
    pub drawn: Option<Drawn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Bullet,
    Task { checked: bool },
}

pub type Spans = Vec<(Range<usize>, Style)>;

pub struct Panel {
    pub lines: RangeInclusive<usize>,
    pub column: usize,
    pub floor: usize,
    pub collapsed: Vec<usize>,
    pub run: Option<usize>,
}

pub struct Formatted {
    pub lines: Vec<Spans>,
    pub panels: Vec<Panel>,
    pub hangs: Vec<usize>,
    pub folded: Vec<usize>,
}

pub(super) struct Marker {
    pub sign: Range<usize>,
    pub number: Option<u64>,
    pub content: usize,
    pub task: Option<bool>,
    pub body: usize,
}

pub(super) fn marker(text: &str, start: usize) -> Marker {
    let bytes = text.as_bytes();
    let end = text[start..]
        .find('\n')
        .map_or(text.len(), |found| start + found);
    let blanks_from = |at: usize| at + bytes[at..end].iter().take_while(|b| blank(b)).count();
    let start = blanks_from(start);
    let digits = bytes[start..end]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let sign = start..(start + digits + 1).min(end);
    let content = blanks_from(sign.end);
    let task = match text.get(content..content + 3) {
        Some("[ ]") => Some(false),
        Some("[x]" | "[X]") => Some(true),
        _ => None,
    }
    .filter(|_| content + 3 == end || blank(&bytes[content + 3]));
    Marker {
        number: text[start..start + digits].parse().ok(),
        body: task.map_or(content, |_| blanks_from(content + 3)),
        sign,
        content,
        task,
    }
}

fn dash_underline(text: &str, heading: Range<usize>) -> Option<Range<usize>> {
    let body = text[heading.clone()].trim_end();
    let start = heading.start + body.rfind('\n')? + 1;
    let end = text[start..heading.end]
        .find('\n')
        .map_or(heading.end, |found| start + found);
    let prefix = text.as_bytes()[start..end]
        .iter()
        .take_while(|byte| blank(byte) || **byte == b'>')
        .count();
    let underline = start + prefix..end;
    text[underline.clone()]
        .trim_end()
        .bytes()
        .all(|byte| byte == b'-')
        .then_some(underline)
}

enum Frame {
    List,
    Item {
        marker: Range<usize>,
        bullet: bool,
        task: Option<bool>,
    },
}

enum Mark {
    Drawn(Drawn),
    Hidden,
}

struct Painter<'a> {
    text: &'a str,
    theme: CodeTheme,
    cells: Vec<Style>,
    pins: Vec<(Range<usize>, Option<Tone>)>,
    marks: Vec<(Range<usize>, Mark)>,
    frames: Vec<Frame>,
    code: bool,
    fences: Vec<(usize, usize)>,
    hangs: Vec<usize>,
    images: usize,
    bare_task: Range<usize>,
}

fn blank(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

impl<'a> Painter<'a> {
    fn new(text: &'a str, theme: CodeTheme) -> Self {
        Self {
            text,
            theme,
            cells: vec![Style::default(); text.len()],
            pins: Vec::new(),
            marks: Vec::new(),
            frames: Vec::new(),
            code: false,
            fences: Vec::new(),
            hangs: Vec::new(),
            images: 0,
            bare_task: 0..0,
        }
    }

    fn paint(&mut self, range: Range<usize>, change: impl Fn(&mut Style)) {
        let end = range.end.min(self.cells.len());
        for cell in &mut self.cells[range.start.min(end)..end] {
            change(cell);
        }
    }

    fn syntax(&mut self, range: Range<usize>, change: impl Fn(&mut Style)) {
        self.paint(range, |style| {
            change(style);
            style.hidden = true;
        });
    }

    fn blanks_after(&self, at: usize) -> Range<usize> {
        let bytes = self.text.as_bytes();
        let rest = bytes.get(at..).unwrap_or_default();
        at..at + rest.iter().take_while(|byte| blank(byte)).count()
    }

    fn pin_quote_prefixes(&mut self, range: Range<usize>, tone: Tone) {
        let bytes = self.text.as_bytes();
        let end = range.end.min(bytes.len());
        let mut at = range.start;
        while at < end {
            let line_end = self.text[at..end]
                .find('\n')
                .map_or(end, |found| at + found);
            let prefix = bytes[at..line_end]
                .iter()
                .take_while(|byte| blank(byte) || **byte == b'>')
                .count();
            if bytes[at..at + prefix].contains(&b'>') {
                self.pins.push((at..at + prefix, Some(tone)));
            }
            at = line_end + 1;
        }
    }

    fn callout_tag(&mut self, start: usize, tone: Tone) {
        let line = &self.text[start..];
        let line = &line[..line.find('\n').unwrap_or(line.len())];
        let Some(open) = line.find("[!") else {
            return;
        };
        let Some(close) = line[open..].find(']') else {
            return;
        };
        let (open, close) = (start + open, start + open + close);
        self.marks.push((open..open + 2, Mark::Hidden));
        self.marks.push((close..close + 1, Mark::Hidden));
        self.paint(open + 2..close, |style| {
            style.hidden = false;
            style.bold = true;
            style.tone = tone;
        });
    }

    fn fold(&mut self, front: Range<usize>, shown: bool) {
        self.paint(front, |style| {
            *style = Style {
                hidden: !shown,
                tone: Tone::Faint,
                ..Style::default()
            };
        });
    }

    fn task_marker(&mut self, range: Range<usize>, checked: bool) {
        self.pins.push((self.blanks_after(range.end), None));
        self.marks
            .push((range.clone(), Mark::Drawn(Drawn::Task { checked })));
        self.paint(range, |style| {
            style.hidden = false;
            style.mono = true;
            style.tone = Tone::Muted;
        });
        if let Some(Frame::Item { task, .. }) = self.frames.last_mut() {
            *task = Some(checked);
        }
    }

    fn content(&mut self, range: Range<usize>) {
        let checked = matches!(
            self.frames.last(),
            Some(Frame::Item {
                task: Some(true),
                ..
            })
        );
        self.paint(range, |style| {
            style.hidden = false;
            if checked {
                style.strike = true;
                style.tone = Tone::Muted;
            }
        });
    }

    fn code_span(&mut self, range: Range<usize>) {
        self.paint(range.clone(), |style| style.mono = true);
        self.content(range.clone());
        let ticks = self.text.as_bytes()[range.clone()]
            .iter()
            .take_while(|byte| **byte == b'`')
            .count();
        if 2 * ticks < range.len() {
            self.paint(range.start..range.start + ticks, |style| {
                style.hidden = true
            });
            self.paint(range.end - ticks..range.end, |style| style.hidden = true);
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: Range<usize>) {
        match tag {
            Tag::Paragraph => self.syntax(range, |_| {}),
            Tag::Heading { level, .. } => match dash_underline(self.text, range.clone()) {
                Some(underline) => {
                    let tone = match self.text[underline.clone()].trim_end() {
                        "-" => Tone::Muted,
                        _ => Tone::Faint,
                    };
                    self.pins.push((underline, Some(tone)));
                    self.syntax(range, |_| {});
                }
                None => self.syntax(range, |style| {
                    style.heading = level as u8;
                    style.bold = true;
                }),
            },
            Tag::Emphasis => self.syntax(range, |style| style.italic = true),
            Tag::Strong => {
                let underscored = self.text.as_bytes().get(range.start) == Some(&b'_');
                self.syntax(range, |style| {
                    if underscored {
                        style.underline = true;
                    } else {
                        style.bold = true;
                    }
                });
            }
            Tag::Strikethrough => self.syntax(range, |style| style.strike = true),
            Tag::Link { .. } => self.syntax(range, |style| style.underline = true),
            Tag::BlockQuote(kind) => {
                self.paint(range.clone(), |style| {
                    style.hidden = false;
                    style.tone = Tone::Muted;
                });
                let tone = kind.map_or(Tone::Muted, |kind| Tone::Color(callout_color(kind)));
                self.pin_quote_prefixes(range.clone(), tone);
                if kind.is_some() {
                    self.callout_tag(range.start, tone);
                }
            }
            Tag::List(_) => self.frames.push(Frame::List),
            Tag::Item => {
                let found = marker(self.text, range.start);
                self.hangs.push(found.body);
                let marker = found.sign.start..found.content;
                self.pins.push((marker.clone(), Some(Tone::Muted)));
                self.syntax(range.clone(), |_| {});
                self.frames.push(Frame::Item {
                    marker,
                    bullet: found.number.is_none(),
                    task: None,
                });
                if let Some(checked) = found.task.filter(|_| found.content + 3 == range.end) {
                    self.bare_task = found.content..range.end;
                    self.task_marker(self.bare_task.clone(), checked);
                }
            }
            Tag::CodeBlock(_) => {
                self.paint(range, |style| {
                    *style = Style {
                        mono: true,
                        tone: Tone::Faint,
                        ..Style::default()
                    };
                });
                self.code = true;
            }
            Tag::HtmlBlock => self.paint(range, |style| style.hidden = false),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::List(_) => {
                self.frames.pop();
            }
            TagEnd::Item => {
                if let Some(Frame::Item {
                    marker,
                    bullet: true,
                    task,
                }) = self.frames.pop()
                {
                    self.marks.push(match task {
                        Some(_) => (marker, Mark::Hidden),
                        None => (marker.start..marker.start + 1, Mark::Drawn(Drawn::Bullet)),
                    });
                }
            }
            TagEnd::CodeBlock => self.code = false,
            _ => {}
        }
    }

    fn code_block(&mut self, block: &Block, cache: &mut Cache) {
        let text = self.text;
        let lines = Lines::of(text);
        let ink = Tone::Color(super::highlight::foreground(self.theme));
        for row in &block.rows {
            self.hangs.push(self.blanks_after(row.content.start).end);
            self.paint(row.content.clone(), |style| style.tone = ink);
            self.paint(lines.starts[row.line]..row.content.start, |style| {
                style.mono = false;
            });
        }
        let painted = cache.spans(
            self.theme,
            block.lang.as_deref(),
            block.rows.iter().map(|row| &text[row.content.clone()]),
        );
        for (row, spans) in block.rows.iter().zip(painted) {
            let start = row.content.start;
            for (range, color) in spans {
                self.paint(start + range.start..start + range.end, |style| {
                    style.tone = Tone::Color(*color);
                });
            }
        }
        for (line, range) in block
            .fences()
            .filter_map(|line| Some((line, lines.range(line)?)))
        {
            let start = match block.open {
                Some(open) if open == line => block.start,
                _ => {
                    let bytes = &text.as_bytes()[range.clone()];
                    range.start + bytes.iter().take_while(|b| blank(b) || **b == b'>').count()
                }
            };
            self.paint(range.start..start, |style| style.mono = false);
            self.marks.push((start..range.end, Mark::Hidden));
            self.fences.push((line, start - range.start));
        }
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(Tag::Image { .. }) => {
                if self.images == 0 {
                    self.paint(range, |style| style.hidden = false);
                }
                self.images += 1;
            }
            Event::End(TagEnd::Image) => self.images = self.images.saturating_sub(1),
            _ if self.images > 0 => {}
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag),
            Event::Text(_) if self.bare_task.contains(&range.start) => {}
            Event::Text(_) if self.code => {}
            Event::Text(_) => self.content(range),
            Event::Code(_) => self.code_span(range),
            Event::TaskListMarker(checked) => self.task_marker(range, checked),
            Event::Rule => self.paint(range, |style| {
                style.hidden = false;
                style.tone = Tone::Faint;
            }),
            _ => self.paint(range, |style| style.hidden = false),
        }
    }

    fn hang(&self, line: Range<usize>) -> usize {
        let bytes = self.text.as_bytes();
        let prefix = bytes[line.clone()]
            .iter()
            .take_while(|byte| blank(byte) || **byte == b'>')
            .count();
        self.hangs
            .iter()
            .filter(|at| line.contains(at) || **at == line.end)
            .max()
            .map_or(prefix, |at| at - line.start)
    }

    fn lines(mut self, revealed: Option<usize>, folded: &[usize]) -> (Vec<Spans>, Vec<usize>) {
        let fences = std::mem::take(&mut self.fences);
        for (range, tone) in std::mem::take(&mut self.pins) {
            self.paint(range, |style| {
                style.hidden = false;
                style.tone = tone.unwrap_or(style.tone);
            });
        }
        let shown = revealed.and_then(|index| {
            let start: usize = self.text.split('\n').take(index).map(|l| l.len() + 1).sum();
            let line = self.text.get(start..)?.split('\n').next()?;
            Some(start..start + line.len())
        });
        for (range, mark) in std::mem::take(&mut self.marks) {
            if shown
                .as_ref()
                .is_some_and(|shown| shown.contains(&range.start))
            {
                continue;
            }
            self.paint(range, |style| match mark {
                Mark::Drawn(drawn) => style.drawn = Some(drawn),
                Mark::Hidden => style.hidden = true,
            });
        }
        let mut start = 0;
        let mut lines = Vec::new();
        let mut hangs = Vec::new();
        for (index, line) in self.text.split('\n').enumerate() {
            hangs.push(self.hang(start..start + line.len()));
            let cells = &mut self.cells[start..start + line.len()];
            let fence = fences.iter().find(|(fence, _)| *fence == index);
            settle(
                cells,
                line.as_bytes(),
                revealed == Some(index),
                fence.is_some() || folded.contains(&index),
            );
            if let Some((_, column)) = fence {
                let [r, g, b, a] = super::highlight::foreground(self.theme);
                for cell in cells[*column..]
                    .iter_mut()
                    .filter(|cell| cell.tone == Tone::Faint)
                {
                    cell.tone = Tone::Color([r, g, b, a / 2]);
                }
            }
            lines.push(runs(cells));
            start += line.len() + 1;
        }
        (lines, hangs)
    }
}

fn settle(cells: &mut [Style], bytes: &[u8], revealed: bool, collapsing: bool) {
    let indent = bytes.iter().take_while(|byte| blank(byte)).count();
    for cell in &mut cells[..indent] {
        cell.hidden = false;
    }
    let empty = !cells
        .iter()
        .zip(bytes)
        .any(|(cell, byte)| !cell.hidden && !byte.is_ascii_whitespace());
    for cell in cells.iter_mut().filter(|cell| cell.hidden) {
        cell.strike = false;
        cell.underline = false;
        if revealed || empty && !collapsing {
            cell.hidden = false;
            cell.tone = Tone::Faint;
        }
    }
}

fn runs(cells: &[Style]) -> Spans {
    let mut spans = Spans::new();
    for (index, cell) in cells.iter().enumerate() {
        match spans.last_mut() {
            Some((range, style)) if range.end == index && style == cell => range.end = index + 1,
            _ if *cell != Style::default() => spans.push((index..index + 1, *cell)),
            _ => {}
        }
    }
    spans
}

pub fn spans(
    text: &str,
    revealed: Option<usize>,
    theme: CodeTheme,
    runners: &[String],
    cache: &mut Cache,
) -> Formatted {
    let blocks = blocks(text);
    let mut painter = Painter::new(text, theme);
    for (event, range) in parse(text) {
        painter.event(event, range);
    }
    let starts = Lines::of(text).starts;
    let mut folded = Vec::new();
    if let Some(front) = frontmatter(text) {
        let lines = starts.partition_point(|start| *start < front.end);
        let shown = revealed.is_some_and(|line| line < lines);
        painter.fold(front, shown);
        if !shown {
            folded.extend(0..lines);
        }
    }
    for block in &blocks {
        painter.code_block(block, cache);
    }
    cache.settle();
    let mut ordinal = 0;
    let panels = blocks
        .iter()
        .map(|block| {
            let first = starts[*block.lines.start()];
            let run = fence::spec(&block.info).and_then(|spec| {
                ordinal += 1;
                spec.ok()
                    .filter(|spec| fence::runnable(spec, &block.body(text), runners))
                    .map(|_| ordinal - 1)
            });
            Panel {
                run,
                lines: block.lines.clone(),
                column: block.start - first,
                floor: text[first..block.start].rfind('>').map_or(0, |at| at + 1),
                collapsed: painter
                    .fences
                    .iter()
                    .filter(|(line, column)| {
                        revealed != Some(*line)
                            && text[starts[*line]..starts[*line] + column]
                                .bytes()
                                .all(|byte| blank(&byte))
                            && block.fences().any(|fence| fence == *line)
                    })
                    .map(|(line, _)| *line)
                    .collect(),
            }
        })
        .collect();
    let (lines, hangs) = painter.lines(revealed, &folded);
    Formatted {
        lines,
        panels,
        hangs,
        folded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, revealed: Option<usize>, index: usize) -> Vec<(String, Style)> {
        let source = text.split('\n').nth(index).unwrap();
        spans(
            text,
            revealed,
            CodeTheme::default(),
            &[],
            &mut Cache::default(),
        )
        .lines
        .swap_remove(index)
        .into_iter()
        .map(|(range, style)| (source[range].to_string(), style))
        .collect()
    }

    fn hidden(text: &str, revealed: Option<usize>, index: usize) -> Vec<String> {
        line(text, revealed, index)
            .into_iter()
            .filter(|(_, style)| style.hidden)
            .map(|(piece, _)| piece)
            .collect()
    }

    fn style_of(text: &str, index: usize, piece: &str) -> Style {
        line(text, None, index)
            .into_iter()
            .find(|(found, _)| found == piece)
            .unwrap_or_else(|| panic!("no span '{piece}' in {:?}", line(text, None, index)))
            .1
    }

    #[test]
    fn a_line_hangs_after_its_list_marker_quote_prefix_or_code_indent() {
        let hangs =
            |text: &str| spans(text, None, CodeTheme::default(), &[], &mut Cache::default()).hangs;
        assert_eq!(hangs("plain\n# Title"), [0, 0]);
        assert_eq!(hangs("- item\n12. step\n- [ ] task"), [2, 4, 6]);
        assert_eq!(hangs("> quoted\n> - nested"), [2, 4]);
        assert_eq!(hangs("- a\n  - b\n  more"), [2, 4, 2]);
        assert_eq!(hangs("```sh\n  run --flag\nx\n```"), [0, 2, 0, 0]);
    }

    #[test]
    fn markers_hide_off_the_revealed_line_and_show_faint_on_it() {
        let text = "a **b** c\nd *e* `f` ~~g~~";
        assert_eq!(hidden(text, None, 0), ["**", "**"]);
        assert_eq!(hidden(text, None, 1), ["*", "*", "`", "`", "~~", "~~"]);
        assert!(hidden(text, Some(0), 0).is_empty());
        assert_eq!(hidden(text, Some(0), 1).len(), 6);
        let shown = line(text, Some(0), 0);
        assert_eq!(shown[0].0, "**");
        assert_eq!((shown[0].1.tone, shown[0].1.bold), (Tone::Faint, true));
        assert!(style_of(text, 0, "b").bold);
        assert!(style_of(text, 1, "e").italic);
        assert!(style_of(text, 1, "f").mono);
        assert!(style_of(text, 1, "g").strike);
    }

    #[test]
    fn doubled_underscores_underline_and_doubled_stars_embolden() {
        let text = "__a__ **b** ___c___ _d_";
        assert_eq!(
            hidden(text, None, 0),
            ["__", "__", "**", "**", "___", "___", "_", "_"]
        );
        let under = style_of(text, 0, "a");
        assert_eq!((under.underline, under.bold), (true, false));
        let bold = style_of(text, 0, "b");
        assert_eq!((bold.underline, bold.bold), (false, true));
        let both = style_of(text, 0, "c");
        assert_eq!(
            (both.underline, both.italic, both.bold),
            (true, true, false)
        );
        let slanted = style_of(text, 0, "d");
        assert_eq!((slanted.underline, slanted.italic), (false, true));
    }

    #[test]
    fn a_heading_takes_its_level_and_loses_its_marker() {
        let text = "## Two\nplain";
        assert_eq!(hidden(text, None, 0), ["## "]);
        let title = style_of(text, 0, "Two");
        assert_eq!((title.heading, title.bold), (2, true));
        assert!(line(text, None, 1).is_empty());
    }

    #[test]
    fn a_link_keeps_its_label_and_a_backslash_escape_keeps_its_character() {
        let text = "see [here](http://a.b) and [[Page]] \\*";
        assert_eq!(
            hidden(text, None, 0),
            ["[", "](http://a.b)", "[[", "]]", "\\"]
        );
        assert!(style_of(text, 0, "here").underline);
        assert!(style_of(text, 0, "Page").underline);
        assert!(
            line(text, Some(0), 0)
                .iter()
                .filter(|(_, style)| style.tone == Tone::Faint)
                .all(|(_, style)| !style.underline)
        );
    }

    #[test]
    fn a_task_draws_its_box_in_place_of_its_bullet_and_a_checked_one_is_struck() {
        let text = "- [x] done **now**\n- [ ] open\n  more\n1. one";
        assert_eq!(hidden(text, None, 0), ["- ", "**", "**"]);
        let checked = style_of(text, 0, "[x]");
        assert_eq!(
            (checked.drawn, checked.mono),
            (Some(Drawn::Task { checked: true }), true)
        );
        assert_eq!(
            style_of(text, 1, "[ ]").drawn,
            Some(Drawn::Task { checked: false })
        );
        let done = style_of(text, 0, "done ");
        assert_eq!((done.strike, done.tone), (true, Tone::Muted));
        assert!(style_of(text, 0, "now").strike);
        assert!(line(text, None, 1).iter().all(|(_, style)| !style.strike));
        assert!(hidden(text, None, 2).is_empty());
        let number = style_of(text, 3, "1. ");
        assert_eq!((number.tone, number.drawn), (Tone::Muted, None));
    }

    #[test]
    fn the_typed_line_shows_its_list_markers_as_source() {
        let text = "- [x] done\n- plain";
        let shown = line(text, Some(0), 0);
        assert!(shown.iter().all(|(_, style)| style.drawn.is_none()));
        assert_eq!(shown[0], ("- ".to_string(), style_of("1. a", 0, "1. ")));
        assert_eq!(style_of(text, 1, "-").drawn, Some(Drawn::Bullet));
        assert!(
            line(text, Some(1), 1)
                .iter()
                .all(|(_, style)| style.drawn.is_none())
        );
    }

    #[test]
    fn an_indented_list_keeps_its_marker() {
        for text in ["  + a", "   1. a", "> - a"] {
            assert!(hidden(text, None, 0).is_empty(), "{text:?}");
        }
        assert_eq!(style_of("  + a", 0, "+").drawn, Some(Drawn::Bullet));
        assert_eq!(style_of("   1. a", 0, "1. ").tone, Tone::Muted);
    }

    #[test]
    fn a_dash_line_under_text_is_a_list_or_rule_in_progress_not_a_heading() {
        for (text, dashes, tone) in [
            ("hello\n-", "-", Tone::Muted),
            ("hello\n- ", "- ", Tone::Muted),
            ("- a\n  -", "-", Tone::Muted),
            ("- [ ] a\n  - ", "- ", Tone::Muted),
            ("1. a\n   -", "-", Tone::Muted),
            ("hello\n---", "---", Tone::Faint),
            ("  hello\n  ---  ", "---  ", Tone::Faint),
            ("hello\n-\nmore", "-", Tone::Muted),
        ] {
            for index in 0..text.split('\n').count() {
                assert!(
                    line(text, None, index)
                        .iter()
                        .all(|(_, style)| style.heading == 0 && !style.bold),
                    "{text:?} line {index}"
                );
            }
            assert!(hidden(text, None, 1).is_empty(), "{text:?}");
            assert_eq!(style_of(text, 1, dashes).tone, tone, "{text:?}");
        }
        let quoted = "> a\n> -";
        assert!(
            line(quoted, None, 0)
                .iter()
                .all(|(_, style)| style.heading == 0 && !style.bold)
        );
        assert_eq!(style_of(quoted, 1, "> -").tone, Tone::Muted);
        let title = style_of("text\n===", 0, "text");
        assert_eq!((title.heading, title.bold), (1, true));
    }

    #[test]
    fn a_bare_task_marker_at_the_end_is_already_a_checkbox() {
        for (bare, marker) in [
            ("- [ ]", "[ ]"),
            ("- [x]", "[x]"),
            ("- a\n  - [X]", "[X]"),
            ("> - [ ]", "[ ]"),
        ] {
            let last = bare.split('\n').count() - 1;
            let spaced = format!("{bare} ");
            assert_eq!(
                style_of(bare, last, marker),
                style_of(&spaced, last, marker),
                "{bare:?}"
            );
            assert!(style_of(bare, last, marker).mono, "{bare:?}");
            assert!(!style_of(bare, last, marker).strike, "{bare:?}");
        }
        assert!(line("- [y]", None, 0).iter().all(|(_, style)| !style.mono));
    }

    const FRONT: &str = "---\ntitle: Plan\ntags: [a]\n---\n# Plan\nbody";

    #[test]
    fn leading_frontmatter_hides_and_its_rows_fold_away() {
        let formatted = spans(
            FRONT,
            None,
            CodeTheme::default(),
            &[],
            &mut Cache::default(),
        );
        assert_eq!(formatted.folded, [0, 1, 2, 3]);
        for index in 0..4 {
            assert!(
                line(FRONT, None, index)
                    .iter()
                    .all(|(_, style)| style.hidden),
                "line {index}"
            );
        }
        assert_eq!(style_of(FRONT, 4, "Plan").heading, 1);
        assert_eq!(hidden(FRONT, None, 4), ["# "]);
        assert_eq!(frontmatter(FRONT), Some(0..FRONT.find("\n# Plan").unwrap()));
    }

    #[test]
    fn frontmatter_shows_as_source_while_the_cursor_is_inside_it() {
        let formatted = spans(
            FRONT,
            Some(1),
            CodeTheme::default(),
            &[],
            &mut Cache::default(),
        );
        assert!(formatted.folded.is_empty());
        for index in 0..4 {
            assert!(
                line(FRONT, Some(1), index)
                    .iter()
                    .all(|(_, style)| !style.hidden && style.tone == Tone::Faint),
                "line {index}"
            );
        }
        assert!(
            !spans(
                FRONT,
                Some(5),
                CodeTheme::default(),
                &[],
                &mut Cache::default()
            )
            .folded
            .is_empty()
        );
    }

    #[test]
    fn a_dashed_block_after_the_start_stays_a_rule_and_text() {
        let text = "intro\n\n---\nkept: visible\n---";
        assert_eq!(frontmatter(text), None);
        assert!(
            spans(text, None, CodeTheme::default(), &[], &mut Cache::default())
                .folded
                .is_empty()
        );
        assert!(hidden(text, None, 3).is_empty());
        assert_eq!(
            frontmatter("---\n\n---\nx"),
            None,
            "an empty first line is no frontmatter"
        );
    }

    #[test]
    fn a_callout_colors_its_kind_and_prefixes_and_hides_its_brackets() {
        let text = "> [!WARNING]\n> mind the gap";
        let color = Tone::Color(callout_color(BlockQuoteKind::Warning));
        assert_eq!(hidden(text, None, 0), ["[!", "]"]);
        let word = style_of(text, 0, "WARNING");
        assert!(word.bold && word.tone == color);
        assert_eq!(style_of(text, 1, "> ").tone, color);
        assert_eq!(style_of(text, 1, "mind the gap").tone, Tone::Muted);
        assert!(
            hidden(text, Some(0), 0).is_empty(),
            "the typed line shows its source"
        );
    }

    #[test]
    fn an_unknown_or_inline_callout_stays_a_plain_quote() {
        for text in ["> [!FOO]\n> body", "> [!NOTE] inline\n> body"] {
            assert_eq!(style_of(text, 1, "> body").tone, Tone::Muted, "{text}");
            assert!(hidden(text, None, 0).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_quote_keeps_its_prefix_on_every_line() {
        let text = "> one\n> two *x*";
        assert_eq!(style_of(text, 0, "> one").tone, Tone::Muted);
        assert_eq!(hidden(text, None, 1), ["*", "*"]);
        assert!(
            line(text, None, 1)
                .iter()
                .all(|(_, style)| style.tone == Tone::Muted)
        );
    }

    #[test]
    fn a_fenced_block_hides_its_fences_and_inks_its_body_for_the_panel() {
        let text = "```rust\nlet x = 1;\n\nx\n```\nafter";
        for fence in [0, 4] {
            let spans = line(text, None, fence);
            assert!(spans.iter().all(|(_, style)| style.hidden), "{spans:?}");
        }
        let body = line(text, None, 1);
        let pieces: String = body.iter().map(|(piece, _)| piece.as_str()).collect();
        assert_eq!(pieces, "let x = 1;");
        assert!(body.iter().all(|(_, style)| style.mono && !style.hidden));
        if let [(_, plain)] = body.as_slice() {
            assert_eq!(
                plain.tone,
                Tone::Color(super::super::highlight::foreground(CodeTheme::default()))
            );
        }
        assert!(style_of(text, 3, "x").mono);
        assert!(line(text, None, 5).is_empty());
        let shown = line(text, Some(0), 0);
        assert_eq!(shown.len(), 1);
        let [r, g, b, a] = super::super::highlight::foreground(CodeTheme::default());
        assert_eq!(
            (shown[0].1.tone, shown[0].1.mono, shown[0].1.hidden),
            (Tone::Color([r, g, b, a / 2]), true, false)
        );
        let formatted = spans(
            text,
            Some(0),
            CodeTheme::default(),
            &[],
            &mut Cache::default(),
        );
        assert_eq!(formatted.panels.len(), 1);
        let panel = &formatted.panels[0];
        assert_eq!((panel.lines.clone(), panel.column), (0..=4, 0));
        assert_eq!(panel.collapsed, [4], "the typed fence keeps its height");
    }

    #[test]
    fn the_language_still_colors_with_run_flags() {
        let (loaded, wait) = std::sync::mpsc::channel();
        super::super::highlight::warm(move || loaded.send(()).unwrap());
        wait.recv().unwrap();
        let body = "x=\"hi\" # note";
        let flagged = line(&format!("```sh run >> file:log\n{body}\n```"), None, 1);
        let plain = line(&format!("```sh\n{body}\n```"), None, 1);
        assert_eq!(flagged, plain);
        let mut tones: Vec<Tone> = flagged.iter().map(|(_, style)| style.tone).collect();
        tones.dedup();
        assert!(tones.len() >= 2, "{flagged:?}");
    }

    #[test]
    fn a_quoted_fence_keeps_its_prefix_and_its_height() {
        let text = "> ```\n> a\n> ```";
        assert_eq!(style_of(text, 0, "> ").tone, Tone::Muted);
        assert_eq!(hidden(text, None, 0), ["```"]);
        assert!(
            spans(text, None, CodeTheme::default(), &[], &mut Cache::default()).panels[0]
                .collapsed
                .is_empty()
        );
        let listed = spans(
            "- a\n  ```\n  b\n  ```",
            None,
            CodeTheme::default(),
            &[],
            &mut Cache::default(),
        );
        assert_eq!(
            (listed.panels[0].column, listed.panels[0].collapsed.clone()),
            (2, vec![1, 3])
        );
    }

    #[test]
    fn a_line_of_nothing_but_markers_stays_visible() {
        for text in ["# ", "text\n===", "[](http://a.b)"] {
            let last = text.split('\n').count() - 1;
            assert!(hidden(text, None, last).is_empty(), "{text}");
            assert!(
                line(text, None, last)
                    .iter()
                    .any(|(_, style)| style.tone == Tone::Faint),
                "{text}"
            );
        }
    }

    #[test]
    fn an_image_and_leading_indentation_are_left_as_typed() {
        assert!(hidden("![alt *x*](pic.png)", None, 0).is_empty());
        let text = "- item\n  still *it*";
        assert_eq!(hidden(text, None, 1), ["*", "*"]);
    }
}
