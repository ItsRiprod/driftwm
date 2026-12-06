use std::ops::Range;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::markdown::{OPTIONS, marker};

pub type Position = (usize, usize);

#[derive(Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub text: String,
    pub cursor: Position,
    pub anchor: Option<Position>,
}

struct Item {
    start: usize,
    end: usize,
    list: usize,
    quotes: usize,
}

struct Outline {
    items: Vec<Item>,
    firsts: Vec<Option<u64>>,
    quotes: Vec<Range<usize>>,
}

impl Outline {
    fn of(text: &str) -> Self {
        let mut outline = Self {
            items: Vec::new(),
            firsts: Vec::new(),
            quotes: Vec::new(),
        };
        let mut open = Vec::new();
        let mut opaque = Vec::new();
        let mut depth = 0;
        for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
            match event {
                Event::Start(Tag::BlockQuote(_)) => {
                    depth += 1;
                    outline.quotes.push(range);
                }
                Event::End(TagEnd::BlockQuote(_)) => depth -= 1,
                Event::Start(Tag::List(first)) => {
                    open.push(outline.firsts.len());
                    outline.firsts.push(first);
                }
                Event::End(TagEnd::List(_)) => {
                    open.pop();
                }
                Event::Start(Tag::Item) => outline.items.push(Item {
                    start: marker(text, range.start).sign.start,
                    end: range.end,
                    list: open.last().copied().unwrap_or_default(),
                    quotes: depth,
                }),
                Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Table(_)) | Event::Rule => {
                    opaque.push(range);
                }
                _ => {}
            }
        }
        outline.add_unparsed(text, &opaque);
        outline
    }

    fn add_unparsed(&mut self, text: &str, opaque: &[Range<usize>]) {
        let lines = Lines::of(text);
        for index in 0..lines.starts.len() {
            let Some(line) = lines.range(index) else {
                continue;
            };
            let lead = leading(&text[line.clone()], |byte| blank(byte) || byte == b'>');
            if lead == line.len()
                || opaque.iter().any(|block| block.contains(&line.start))
                || self.items.iter().any(|item| line.contains(&item.start))
            {
                continue;
            }
            let found = marker(text, line.start + lead);
            let sign = &text[found.sign.clone()];
            let shaped = matches!(sign, "-" | "*" | "+")
                || (found.number.is_some() && (sign.ends_with('.') || sign.ends_with(')')));
            let spaced = found.sign.end == line.end || blank(text.as_bytes()[found.sign.end]);
            if shaped && spaced {
                self.items.push(Item {
                    start: found.sign.start,
                    end: (line.end + 1).min(text.len()),
                    list: self.firsts.len(),
                    quotes: text[line.start..line.start + lead].matches('>').count(),
                });
                self.firsts.push(found.number);
            }
        }
        self.items.sort_by_key(|item| item.start);
    }

    fn starting_in(&self, line: &Range<usize>) -> Option<&Item> {
        self.items.iter().rfind(|item| line.contains(&item.start))
    }

    fn enclosing(&self, at: usize) -> Option<&Item> {
        self.items
            .iter()
            .rfind(|item| item.start < at && at < item.end)
    }

    fn quoted(&self, at: usize) -> bool {
        self.quotes.iter().any(|quote| quote.contains(&at))
    }
}

struct Lines {
    starts: Vec<usize>,
    len: usize,
}

impl Lines {
    fn of(text: &str) -> Self {
        let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            starts: std::iter::once(0).chain(breaks).collect(),
            len: text.len(),
        }
    }

    fn range(&self, line: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(line)?;
        let end = self.starts.get(line + 1).map_or(self.len, |next| next - 1);
        Some(start..end)
    }

    fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start <= at) - 1
    }

    fn column(&self, at: usize) -> usize {
        at - self.starts[self.line(at)]
    }
}

struct Shift {
    line: usize,
    at: usize,
    removed: usize,
    inserted: String,
}

fn shifted(shifts: &[Shift], (line, index): Position) -> Position {
    let mut moved = index;
    for shift in shifts.iter().filter(|shift| shift.line == line) {
        if index >= shift.at + shift.removed {
            moved = moved + shift.inserted.len() - shift.removed;
        } else if index > shift.at {
            moved = moved + shift.at + shift.inserted.len() - index;
        }
    }
    (line, moved)
}

fn applied(text: &str, shifts: &[Shift]) -> String {
    let lines = Lines::of(text);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for shift in shifts {
        let at = lines.starts[shift.line] + shift.at;
        out.push_str(&text[copied..at]);
        out.push_str(&shift.inserted);
        copied = at + shift.removed;
    }
    out.push_str(&text[copied..]);
    out
}

fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

fn leading(text: &str, keep: impl Fn(u8) -> bool) -> usize {
    text.bytes().take_while(|byte| keep(*byte)).count()
}

fn quote_prefix(line: &str, depth: usize) -> usize {
    let bytes = line.as_bytes();
    let mut at = 0;
    for _ in 0..depth {
        let spaces = leading(&line[at..], |byte| byte == b' ').min(3);
        if bytes.get(at + spaces) != Some(&b'>') {
            break;
        }
        at += spaces + 1;
        if bytes.get(at).is_some_and(|byte| blank(*byte)) {
            at += 1;
        }
    }
    at
}

fn split(text: &str, at: usize, line_end: usize, prefix: &str) -> String {
    let tail = at + leading(&text[at..line_end], blank);
    format!("{}\n{prefix}{}", &text[..at], &text[tail..])
}

fn renumbered(
    text: String,
    cursor: Position,
    anchor: Option<Position>,
    restarted: &[usize],
) -> Rewrite {
    let outline = Outline::of(&text);
    let lines = Lines::of(&text);
    let other = anchor.map_or(cursor.0, |anchor| anchor.0);
    let (first, last) = (cursor.0.min(other), cursor.0.max(other));
    let touched: Vec<usize> = outline
        .items
        .iter()
        .filter(|item| {
            lines.line(item.start) <= last && lines.line(item.end.saturating_sub(1)) >= first
        })
        .map(|item| item.list)
        .collect();
    let mut next: Vec<Option<u64>> = vec![None; outline.firsts.len()];
    let mut shifts = Vec::new();
    for item in &outline.items {
        let Some(start) = outline.firsts[item.list].filter(|_| touched.contains(&item.list)) else {
            continue;
        };
        let number = next[item.list].unwrap_or(if restarted.contains(&item.start) {
            1
        } else {
            start
        });
        next[item.list] = Some(number + 1);
        let digits = leading(&text[item.start..], |byte| byte.is_ascii_digit());
        let wanted = number.to_string();
        if text[item.start..item.start + digits] != wanted {
            shifts.push(Shift {
                line: lines.line(item.start),
                at: lines.column(item.start),
                removed: digits,
                inserted: wanted,
            });
        }
    }
    Rewrite {
        text: applied(&text, &shifts),
        cursor: shifted(&shifts, cursor),
        anchor: anchor.map(|anchor| shifted(&shifts, anchor)),
    }
}

pub fn enter(text: &str, cursor: Position, within: bool) -> Option<Rewrite> {
    let lines = Lines::of(text);
    let line = lines.range(cursor.0)?;
    let at = line.start + cursor.1;
    if at > line.end {
        return None;
    }
    let outline = Outline::of(text);
    if let Some(item) = outline.starting_in(&line) {
        return enter_item(text, &lines, &outline, item, cursor.0, at, within);
    }
    let lead = &text
        [line.start..line.start + leading(&text[line.clone()], |byte| blank(byte) || byte == b'>')];
    let in_item = outline.enclosing(line.start).is_some();
    let in_quote = lead.contains('>') && outline.quoted(line.start);
    if !(in_item || in_quote) || at < line.start + lead.len() || lead.is_empty() {
        return None;
    }
    if in_quote && !in_item && text[line.start + lead.len()..line.end].trim().is_empty() {
        let text = format!("{}{}", &text[..line.start], &text[line.end..]);
        return Some(renumbered(text, (cursor.0, 0), None, &[]));
    }
    let text = split(text, at, line.end, lead);
    Some(renumbered(text, (cursor.0 + 1, lead.len()), None, &[]))
}

fn enter_item(
    text: &str,
    lines: &Lines,
    outline: &Outline,
    item: &Item,
    line_index: usize,
    at: usize,
    within: bool,
) -> Option<Rewrite> {
    let line = lines.range(line_index)?;
    let found = marker(text, item.start);
    if at < found.body {
        return None;
    }
    let lead = &text[line.start..item.start];
    if within {
        let prefix = format!("{lead}{}", " ".repeat(found.body - item.start));
        let text = split(text, at, line.end, &prefix);
        return Some(renumbered(text, (line_index + 1, prefix.len()), None, &[]));
    }
    if text[found.body..line.end].trim().is_empty() {
        let parent = outline
            .enclosing(item.start)
            .filter(|parent| lines.line(parent.start) != line_index);
        let replacement = match parent {
            Some(parent) => {
                let parent_line = lines.range(lines.line(parent.start))?;
                format!(
                    "{}{}",
                    &text[parent_line.start..parent.start],
                    &text[item.start..line.end]
                )
            }
            None => lead.to_string(),
        };
        let cursor = (line_index, replacement.len());
        let text = format!("{}{replacement}{}", &text[..line.start], &text[line.end..]);
        return Some(renumbered(text, cursor, None, &[]));
    }
    let sign = match found.number {
        Some(number) => format!(
            "{}{}",
            number + 1,
            &text[found.sign.end - 1..found.sign.end]
        ),
        None => text[found.sign.clone()].to_string(),
    };
    let space = match &text[found.sign.end..found.content] {
        "" => " ",
        space => space,
    };
    let task = match found.task {
        Some(_) => match &text[found.content + 3..found.body] {
            "" => "[ ] ".to_string(),
            space => format!("[ ]{space}"),
        },
        None => String::new(),
    };
    let prefix = format!("{lead}{sign}{space}{task}");
    let text = split(text, at, line.end, &prefix);
    Some(renumbered(text, (line_index + 1, prefix.len()), None, &[]))
}

pub fn nest(
    text: &str,
    cursor: Position,
    anchor: Option<Position>,
    outward: bool,
) -> Option<Rewrite> {
    let lines = Lines::of(text);
    let outline = Outline::of(text);
    let other = anchor.map_or(cursor.0, |anchor| anchor.0);
    let touched = cursor.0.min(other)..=cursor.0.max(other);
    let chosen: Vec<&Item> = outline
        .items
        .iter()
        .filter(|item| touched.contains(&lines.line(item.start)))
        .collect();
    let mut shifts = Vec::new();
    let mut restarted = Vec::new();
    for item in chosen.iter().filter(|item| {
        !chosen
            .iter()
            .any(|outer| outer.start < item.start && item.start < outer.end)
    }) {
        let column = lines.column(item.start);
        let target = if outward {
            outline
                .enclosing(item.start)
                .filter(|parent| lines.line(parent.start) != lines.line(item.start))
                .map(|parent| lines.column(parent.start))
        } else {
            outline
                .items
                .iter()
                .rfind(|sibling| sibling.list == item.list && sibling.end <= item.start)
                .map(|sibling| lines.column(marker(text, sibling.start).content))
        };
        let Some(target) =
            target.filter(|target| (*target < column) == outward && *target != column)
        else {
            continue;
        };
        let first = lines.line(item.start);
        let last = lines.line(item.end.saturating_sub(1)).max(first);
        for line_index in first..=last {
            let line = lines.range(line_index)?;
            let body = &text[line.clone()];
            if body.trim().is_empty() {
                continue;
            }
            let at = quote_prefix(body, item.quotes);
            let (removed, inserted) = if target > column {
                (0, target - column)
            } else {
                let spaces = leading(&body[at..], |byte| byte == b' ');
                (spaces.min(column - target), 0)
            };
            if removed + inserted > 0 {
                shifts.push(Shift {
                    line: line_index,
                    at,
                    removed,
                    inserted: " ".repeat(inserted),
                });
            }
        }
        if target > column && outline.firsts[item.list].is_some() {
            restarted.push((first, lines.column(item.start)));
        }
    }
    if shifts.is_empty() {
        return None;
    }
    let moved = applied(text, &shifts);
    let starts = Lines::of(&moved).starts;
    let restarted: Vec<usize> = restarted
        .into_iter()
        .map(|at| {
            let (line, column) = shifted(&shifts, at);
            starts[line] + column
        })
        .collect();
    Some(renumbered(
        moved,
        shifted(&shifts, cursor),
        anchor.map(|anchor| shifted(&shifts, anchor)),
        &restarted,
    ))
}

pub fn toggled(text: &str, (line, index): Position) -> Option<String> {
    let at = Lines::of(text).range(line)?.start + index;
    let mark = match text.get(at..at + 3)? {
        "[ ]" => "[x]",
        "[x]" | "[X]" => "[ ]",
        _ => return None,
    };
    Some(format!("{}{mark}{}", &text[..at], &text[at + 3..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entered(text: &str, cursor: Position) -> Option<(String, Position)> {
        enter(text, cursor, false).map(|rewrite| (rewrite.text, rewrite.cursor))
    }

    fn at_end(text: &str) -> Position {
        let last = text.split('\n').count() - 1;
        (last, text.split('\n').next_back().unwrap().len())
    }

    #[test]
    fn enter_continues_an_item_with_its_marker_and_an_open_box() {
        for (text, expected, column) in [
            ("- a", "- a\n- ", 2),
            ("* a", "* a\n* ", 2),
            ("  + a", "  + a\n  + ", 4),
            ("- [x] done", "- [x] done\n- [ ] ", 6),
            ("- [ ]  wide", "- [ ]  wide\n- [ ]  ", 7),
            ("1. a", "1. a\n2. ", 3),
            ("9) a", "9) a\n10) ", 4),
            ("> a", "> a\n> ", 2),
            ("> - a", "> - a\n> - ", 4),
        ] {
            let (line, _) = at_end(text);
            assert_eq!(
                entered(text, at_end(text)),
                Some((expected.to_string(), (line + 1, column))),
                "{text:?}"
            );
        }
    }

    #[test]
    fn enter_inside_an_item_carries_the_rest_onto_the_new_item() {
        assert_eq!(
            entered("- ab", (0, 3)),
            Some(("- a\n- b".to_string(), (1, 2)))
        );
        assert_eq!(entered("- ab", (0, 1)), None, "inside the marker");
        assert_eq!(entered("text", (0, 4)), None);
        assert_eq!(entered("```\n- a\n```", (1, 3)), None, "in a fence");
    }

    #[test]
    fn enter_on_an_empty_item_moves_it_out_a_level_or_ends_the_list() {
        assert_eq!(
            entered("- a\n- ", (1, 2)),
            Some(("- a\n".to_string(), (1, 0)))
        );
        assert_eq!(
            entered("- a\n  - ", (1, 4)),
            Some(("- a\n- ".to_string(), (1, 2)))
        );
        assert_eq!(entered("- [ ] ", (0, 6)), Some((String::new(), (0, 0))));
        assert_eq!(entered("- [ ]", (0, 5)), Some((String::new(), (0, 0))));
        assert_eq!(
            entered("> a\n> ", (1, 2)),
            Some(("> a\n".to_string(), (1, 0)))
        );
        assert_eq!(
            entered("1. a\n   1. ", (1, 6)),
            Some(("1. a\n2. ".to_string(), (1, 3))),
            "an outdented item takes its place in the outer list"
        );
    }

    #[test]
    fn enter_keeps_the_indent_of_a_continuation_line() {
        assert_eq!(
            entered("- a\n  more", (1, 6)),
            Some(("- a\n  more\n  ".to_string(), (2, 2)))
        );
        assert_eq!(entered("- a\nlazy", (1, 4)), None);
    }

    #[test]
    fn shift_enter_lines_up_under_the_item_text() {
        let rewrite = enter("- [ ] a", (0, 7), true).unwrap();
        assert_eq!(
            (rewrite.text.as_str(), rewrite.cursor),
            ("- [ ] a\n      ", (1, 6))
        );
        let rewrite = enter("1. ab", (0, 4), true).unwrap();
        assert_eq!(
            (rewrite.text.as_str(), rewrite.cursor),
            ("1. a\n   b", (1, 3))
        );
        assert_eq!(enter("text", (0, 4), true), None);
    }

    #[test]
    fn enter_renumbers_only_the_rest_of_its_own_list() {
        let text = "1. a\n2. b\n\nx\n\n1. p\n1. q";
        let (out, cursor) = entered(text, (0, 4)).unwrap();
        assert_eq!(out, "1. a\n2. \n3. b\n\nx\n\n1. p\n1. q");
        assert_eq!(cursor, (1, 3));
        let (out, cursor) = entered("8. a\n9. b", (0, 4)).unwrap();
        assert_eq!(out, "8. a\n9. \n10. b");
        assert_eq!(cursor, (1, 3));
    }

    fn nested(
        text: &str,
        cursor: Position,
        anchor: Option<Position>,
        outward: bool,
    ) -> Option<String> {
        nest(text, cursor, anchor, outward).map(|rewrite| rewrite.text)
    }

    #[test]
    fn tab_nests_an_item_with_its_children_under_the_one_before() {
        let rewrite = nest("- a\n- b", (1, 3), None, false).unwrap();
        assert_eq!(
            (rewrite.text.as_str(), rewrite.cursor),
            ("- a\n  - b", (1, 5))
        );
        assert_eq!(
            nested("- a\n- b", (0, 3), None, false),
            None,
            "nothing to nest under"
        );
        assert_eq!(
            nested("- a\n- b\n  - c\n  more", (1, 3), None, false).as_deref(),
            Some("- a\n  - b\n    - c\n    more")
        );
        assert_eq!(
            nested("> - a\n> - b", (1, 5), None, false).as_deref(),
            Some("> - a\n>   - b")
        );
        assert_eq!(
            nested("- a\n- b\n- c", (2, 0), Some((1, 0)), false).as_deref(),
            Some("- a\n  - b\n  - c"),
            "every selected item moves"
        );
        assert_eq!(nested("plain", (0, 0), None, false), None);
    }

    #[test]
    fn tab_starts_a_nested_numbered_list_at_one_and_closes_the_gap() {
        assert_eq!(
            nested("1. a\n2. b\n3. c", (1, 4), None, false).as_deref(),
            Some("1. a\n   1. b\n2. c")
        );
        assert_eq!(
            nested("1. a\n   1. b\n2. c", (2, 4), None, false).as_deref(),
            Some("1. a\n   1. b\n   2. c")
        );
    }

    #[test]
    fn shift_tab_moves_a_nested_item_out_a_level() {
        let rewrite = nest("- a\n  - b", (1, 5), None, true).unwrap();
        assert_eq!(
            (rewrite.text.as_str(), rewrite.cursor),
            ("- a\n- b", (1, 3))
        );
        assert_eq!(nested("- a", (0, 3), None, true), None);
        assert_eq!(
            nested("1. a\n   1. b\n2. c", (1, 7), None, true).as_deref(),
            Some("1. a\n2. b\n3. c")
        );
    }

    #[test]
    fn a_box_toggles_between_open_and_checked() {
        assert_eq!(
            toggled("- [ ] a\n- [X] b", (0, 2)).as_deref(),
            Some("- [x] a\n- [X] b")
        );
        assert_eq!(
            toggled("- [ ] a\n- [X] b", (1, 2)).as_deref(),
            Some("- [ ] a\n- [ ] b")
        );
        assert_eq!(toggled("- [ ] a", (0, 0)), None);
    }
}
