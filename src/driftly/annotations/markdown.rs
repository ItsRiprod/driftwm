use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_WIKILINKS);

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
}

pub type Spans = Vec<(Range<usize>, Style)>;

#[derive(PartialEq)]
enum Frame {
    List,
    Item { checked: bool },
}

struct CodeBlock {
    lang: Option<String>,
    content: Vec<Range<usize>>,
}

struct Painter<'a> {
    text: &'a str,
    cells: Vec<Style>,
    pins: Vec<(Range<usize>, Option<Tone>)>,
    frames: Vec<Frame>,
    code: Option<CodeBlock>,
    images: usize,
    code_colors: bool,
}

fn blank(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

impl<'a> Painter<'a> {
    fn new(text: &'a str, code_colors: bool) -> Self {
        Self {
            text,
            cells: vec![Style::default(); text.len()],
            pins: Vec::new(),
            frames: Vec::new(),
            code: None,
            images: 0,
            code_colors,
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

    fn list_marker(&self, start: usize) -> Range<usize> {
        let bytes = self.text.as_bytes();
        let rest = bytes.get(start..).unwrap_or_default();
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let delimiter = rest
            .get(digits)
            .is_some_and(|byte| matches!(byte, b'-' | b'*' | b'+' | b'.' | b')'));
        start
            ..self
                .blanks_after(start + digits + usize::from(delimiter))
                .end
    }

    fn pin_quote_prefixes(&mut self, range: Range<usize>) {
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
                self.pins.push((at..at + prefix, Some(Tone::Muted)));
            }
            at = line_end + 1;
        }
    }

    fn content(&mut self, range: Range<usize>) {
        let checked = self.frames.last() == Some(&Frame::Item { checked: true });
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
            Tag::Heading { level, .. } => self.syntax(range, |style| {
                style.heading = level as u8;
                style.bold = true;
            }),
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
            Tag::BlockQuote(_) => {
                self.paint(range.clone(), |style| {
                    style.hidden = false;
                    style.tone = Tone::Muted;
                });
                self.pin_quote_prefixes(range);
            }
            Tag::List(_) => self.frames.push(Frame::List),
            Tag::Item => {
                self.pins
                    .push((self.list_marker(range.start), Some(Tone::Muted)));
                self.syntax(range, |_| {});
                self.frames.push(Frame::Item { checked: false });
            }
            Tag::CodeBlock(kind) => {
                self.paint(range, |style| {
                    *style = Style {
                        mono: true,
                        tone: Tone::Faint,
                        ..Style::default()
                    };
                });
                let lang = match &kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .next()
                        .filter(|lang| !lang.is_empty())
                        .map(str::to_string),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some(CodeBlock {
                    lang,
                    content: Vec::new(),
                });
            }
            Tag::HtmlBlock => self.paint(range, |style| style.hidden = false),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::List(_) | TagEnd::Item => {
                self.frames.pop();
            }
            TagEnd::CodeBlock => self.finish_code(),
            _ => {}
        }
    }

    fn finish_code(&mut self) {
        let Some(block) = self.code.take() else {
            return;
        };
        let text = self.text;
        let mut lines: Vec<Range<usize>> = Vec::new();
        for range in block.content {
            let mut start = range.start;
            let breaks = text[range.clone()]
                .match_indices('\n')
                .map(|(found, _)| range.start + found);
            for end in breaks.chain([range.end]) {
                match lines.last_mut() {
                    Some(last) if last.end == start => last.end = end,
                    _ if start < end || end < range.end => lines.push(start..end),
                    _ => {}
                }
                start = end + 1;
            }
        }
        for line in &lines {
            self.paint(line.clone(), |style| style.tone = Tone::Ink);
        }
        if !self.code_colors {
            return;
        }
        let painted = super::highlight::spans(
            block.lang.as_deref(),
            lines.iter().map(|line| &text[line.clone()]),
        );
        for (line, spans) in lines.iter().zip(painted) {
            for (range, color) in spans {
                self.paint(line.start + range.start..line.start + range.end, |style| {
                    style.tone = Tone::Color(color);
                });
            }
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
            Event::Text(_) => match &mut self.code {
                Some(block) => block.content.push(range),
                None => self.content(range),
            },
            Event::Code(_) => self.code_span(range),
            Event::TaskListMarker(checked) => {
                self.pins.push((self.blanks_after(range.end), None));
                self.paint(range, |style| {
                    style.hidden = false;
                    style.mono = true;
                    style.tone = Tone::Muted;
                });
                if let Some(Frame::Item { checked: item }) = self.frames.last_mut() {
                    *item = checked;
                }
            }
            Event::Rule => self.paint(range, |style| {
                style.hidden = false;
                style.tone = Tone::Faint;
            }),
            _ => self.paint(range, |style| style.hidden = false),
        }
    }

    fn lines(mut self, revealed: Option<usize>) -> Vec<Spans> {
        for (range, tone) in std::mem::take(&mut self.pins) {
            self.paint(range, |style| {
                style.hidden = false;
                style.tone = tone.unwrap_or(style.tone);
            });
        }
        let mut start = 0;
        let mut lines = Vec::new();
        for (index, line) in self.text.split('\n').enumerate() {
            let cells = &mut self.cells[start..start + line.len()];
            settle(cells, line.as_bytes(), revealed == Some(index));
            lines.push(runs(cells));
            start += line.len() + 1;
        }
        lines
    }
}

fn settle(cells: &mut [Style], bytes: &[u8], revealed: bool) {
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
        if revealed || empty {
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

pub fn spans(text: &str, revealed: Option<usize>, code_colors: bool) -> Vec<Spans> {
    let mut painter = Painter::new(text, code_colors);
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        painter.event(event, range);
    }
    painter.lines(revealed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, revealed: Option<usize>, index: usize) -> Vec<(String, Style)> {
        let source = text.split('\n').nth(index).unwrap();
        spans(text, revealed, false)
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
    fn list_markers_stay_and_a_checked_task_is_struck() {
        let text = "- [x] done **now**\n- [ ] open\n  more\n1. one";
        assert!(hidden(text, None, 0).iter().all(|piece| piece == "**"));
        assert_eq!(style_of(text, 0, "- ").tone, Tone::Muted);
        assert!(style_of(text, 0, "[x]").mono);
        let done = style_of(text, 0, "done ");
        assert_eq!((done.strike, done.tone), (true, Tone::Muted));
        assert!(style_of(text, 0, "now").strike);
        assert!(line(text, None, 1).iter().all(|(_, style)| !style.strike));
        assert!(hidden(text, None, 2).is_empty());
        assert_eq!(style_of(text, 3, "1. ").tone, Tone::Muted);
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
    fn a_fenced_block_is_monospace_and_its_fences_stay_faint() {
        let text = "```rust\nlet x = 1;\n\nx\n```\nafter";
        for fence in [0, 4] {
            let spans = line(text, None, fence);
            assert_eq!(spans.len(), 1, "{spans:?}");
            assert_eq!(
                (spans[0].1.tone, spans[0].1.mono, spans[0].1.hidden),
                (Tone::Faint, true, false)
            );
        }
        let body = style_of(text, 1, "let x = 1;");
        assert_eq!((body.tone, body.mono), (Tone::Ink, true));
        assert!(style_of(text, 3, "x").mono);
        assert!(line(text, None, 5).is_empty());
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
