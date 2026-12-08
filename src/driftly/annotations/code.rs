use driftly_core::code::{Block, Row, blocks};
use driftly_core::markdown::Lines;

use super::rewrite::{Position, Rewrite, Shift, applied, blank, leading, shifted};

pub const TAB_WIDTH: u16 = 4;

enum Indent {
    Tab,
    Spaces(usize),
}

impl Indent {
    fn width(&self) -> usize {
        match self {
            Self::Tab => usize::from(TAB_WIDTH),
            Self::Spaces(width) => *width,
        }
    }

    fn step(&self, column: usize) -> String {
        match self {
            Self::Tab => "\t".to_string(),
            Self::Spaces(width) => " ".repeat(width - column % width),
        }
    }

    fn of(block: &Block, text: &str) -> Self {
        let leads = block.rows.iter().map(|row| &text[row.content.clone()]);
        if leads.clone().any(|body| body.starts_with('\t')) {
            return Self::Tab;
        }
        let narrowest = leads
            .filter(|body| !body.trim().is_empty())
            .map(|body| leading(body, |byte| byte == b' '))
            .filter(|spaces| *spaces > 0)
            .min();
        Self::Spaces(narrowest.map_or(usize::from(TAB_WIDTH), |spaces| {
            spaces.min(usize::from(TAB_WIDTH))
        }))
    }
}

fn fence<'a>(block: &Block, text: &'a str) -> &'a str {
    let marker = text.as_bytes()[block.start];
    &text[block.start..block.start + leading(&text[block.start..], |byte| byte == marker)]
}

fn continuation(prefix: &str) -> String {
    prefix
        .chars()
        .map(|c| if matches!(c, '>' | '\t') { c } else { ' ' })
        .collect()
}

fn holding(blocks: &[Block], line: usize) -> Option<&Block> {
    blocks.iter().find(|block| block.lines.contains(&line))
}

pub fn enter(text: &str, cursor: Position, keep: bool) -> Option<Rewrite> {
    let lines = Lines::of(text);
    let line = lines.range(cursor.0)?;
    let at = line.start + cursor.1;
    let blocks = blocks(text);
    let block = holding(&blocks, cursor.0)?;
    if block.open == Some(cursor.0) {
        if at != line.end {
            return None;
        }
        let prefix = continuation(&text[line.start..block.start]);
        let closing = match block.close {
            None if !keep => format!("\n{prefix}{}", fence(block, text)),
            _ => String::new(),
        };
        return Some(Rewrite {
            text: format!("{}\n{prefix}{closing}{}", &text[..at], &text[at..]),
            cursor: (cursor.0 + 1, prefix.len()),
            anchor: None,
        });
    }
    let row = block.row(cursor.0)?;
    if at < row.content.start {
        return None;
    }
    let body = &text[row.content.clone()];
    let depth = leading(body, blank);
    let column = row.content.start - line.start;
    if !keep && depth > 0 && depth == body.len() {
        let shift = Shift {
            line: cursor.0,
            at: column,
            removed: depth,
            inserted: String::new(),
        };
        return Some(Rewrite {
            text: applied(text, &[shift]),
            cursor: (cursor.0, column),
            anchor: None,
        });
    }
    let prefix = format!("{}{}", &text[line.start..row.content.start], &body[..depth]);
    let tail = at + leading(&text[at..line.end], blank);
    Some(Rewrite {
        text: format!("{}\n{prefix}{}", &text[..at], &text[tail..]),
        cursor: (cursor.0 + 1, prefix.len()),
        anchor: None,
    })
}

pub fn nest(
    text: &str,
    cursor: Position,
    anchor: Option<Position>,
    outward: bool,
) -> Option<Rewrite> {
    let lines = Lines::of(text);
    let blocks = blocks(text);
    let block = holding(&blocks, cursor.0)?;
    let indent = Indent::of(block, text);
    let anchor = anchor.filter(|anchor| *anchor != cursor);
    let (first, last) = match anchor {
        Some(anchor) => (cursor.min(anchor), cursor.max(anchor)),
        None => (cursor, cursor),
    };
    let rows: Vec<&Row> = (first.0..=last.0)
        .filter(|line| *line == first.0 || *line < last.0 || last.1 > 0)
        .map(|line| block.row(line))
        .collect::<Option<_>>()?;
    let column = |row: &Row| row.content.start - lines.starts[row.line];
    if !outward && first.0 == last.0 {
        let row = rows.first()?;
        let at = first.1.max(column(row));
        let removed = last.1.max(at) - at;
        let typed = text[row.content.start..lines.starts[row.line] + at]
            .chars()
            .count();
        let step = indent.step(typed);
        let caret = (row.line, at + step.len());
        let shift = Shift {
            line: row.line,
            at,
            removed,
            inserted: step,
        };
        return Some(Rewrite {
            text: applied(text, &[shift]),
            cursor: caret,
            anchor: None,
        });
    }
    let shifts: Vec<Shift> = rows
        .iter()
        .filter_map(|row| {
            let body = &text[row.content.clone()];
            let (removed, inserted) = if outward {
                let removed = match body.starts_with('\t') {
                    true => 1,
                    false => leading(body, |byte| byte == b' ').min(indent.width()),
                };
                (removed, String::new())
            } else if body.trim().is_empty() {
                (0, String::new())
            } else {
                (0, indent.step(0))
            };
            (removed + inserted.len() > 0).then(|| Shift {
                line: row.line,
                at: column(row),
                removed,
                inserted,
            })
        })
        .collect();
    if shifts.is_empty() {
        return None;
    }
    Some(Rewrite {
        text: applied(text, &shifts),
        cursor: shifted(&shifts, cursor),
        anchor: anchor.map(|anchor| shifted(&shifts, anchor)),
    })
}

pub fn backspace(text: &str, cursor: Position) -> Option<Rewrite> {
    let lines = Lines::of(text);
    let line = lines.range(cursor.0)?;
    let blocks = blocks(text);
    let block = holding(&blocks, cursor.0)?;
    let Indent::Spaces(width) = Indent::of(block, text) else {
        return None;
    };
    let row = block.row(cursor.0)?;
    let before = text.get(row.content.start..line.start + cursor.1)?;
    if before.is_empty() || before.bytes().any(|byte| byte != b' ') {
        return None;
    }
    let removed = match before.len() % width {
        0 => width,
        partial => partial,
    };
    let shift = Shift {
        line: cursor.0,
        at: cursor.1 - removed,
        removed,
        inserted: String::new(),
    };
    Some(Rewrite {
        text: applied(text, &[shift]),
        cursor: (cursor.0, cursor.1 - removed),
        anchor: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entered(text: &str, cursor: Position, keep: bool) -> Option<(String, Position)> {
        enter(text, cursor, keep).map(|rewrite| (rewrite.text, rewrite.cursor))
    }

    #[test]
    fn enter_keeps_the_depth_and_a_second_enter_drops_it() {
        let text = "```\n    a\n```";
        let (once, cursor) = entered(text, (1, 5), false).unwrap();
        assert_eq!((once.as_str(), cursor), ("```\n    a\n    \n```", (2, 4)));
        let (twice, cursor) = entered(&once, cursor, false).unwrap();
        assert_eq!((twice.as_str(), cursor), ("```\n    a\n\n```", (2, 0)));
        let (thrice, cursor) = entered(&twice, cursor, false).unwrap();
        assert_eq!((thrice.as_str(), cursor), ("```\n    a\n\n\n```", (3, 0)));
    }

    #[test]
    fn enter_mid_line_carries_the_rest_at_the_same_depth() {
        assert_eq!(
            entered("```\n  ab\n```", (1, 3), false),
            Some(("```\n  a\n  b\n```".to_string(), (2, 2)))
        );
        assert_eq!(
            entered("> ```\n>   a\n> ```", (1, 5), false),
            Some(("> ```\n>   a\n>   \n> ```".to_string(), (2, 4)))
        );
    }

    #[test]
    fn shift_enter_keeps_the_depth_even_on_an_empty_line() {
        assert_eq!(
            entered("```\n    \n```", (1, 4), true),
            Some(("```\n    \n    \n```".to_string(), (2, 4)))
        );
    }

    #[test]
    fn enter_on_an_unclosed_fence_closes_it() {
        assert_eq!(
            entered("```rust", (0, 7), false),
            Some(("```rust\n\n```".to_string(), (1, 0)))
        );
        assert_eq!(
            entered("- ```\nprose", (0, 5), false),
            Some(("- ```\n  \n  ```\nprose".to_string(), (1, 2)))
        );
        assert_eq!(
            entered("```\n```", (0, 3), false),
            Some(("```\n\n```".to_string(), (1, 0))),
            "a closed fence only opens a line"
        );
        assert_eq!(entered("```rust", (0, 3), false), None);
        assert_eq!(entered("text", (0, 4), false), None);
    }

    fn nested(
        text: &str,
        cursor: Position,
        anchor: Option<Position>,
        outward: bool,
    ) -> Option<(String, Position, Option<Position>)> {
        nest(text, cursor, anchor, outward)
            .map(|rewrite| (rewrite.text, rewrite.cursor, rewrite.anchor))
    }

    #[test]
    fn tab_inserts_up_to_the_next_stop_at_the_cursor() {
        assert_eq!(
            nested("```\nab\n```", (1, 1), None, false),
            Some(("```\na   b\n```".to_string(), (1, 4), None))
        );
        assert_eq!(
            nested("```\n  x\n```", (1, 0), None, false),
            Some(("```\n    x\n```".to_string(), (1, 2), None)),
            "the block indents by two"
        );
        assert_eq!(
            nested("```\n\tx\n```", (1, 2), None, false),
            Some(("```\n\tx\t\n```".to_string(), (1, 3), None))
        );
        assert_eq!(
            nested("```\nabcd\n```", (1, 3), Some((1, 1)), false),
            Some(("```\na   d\n```".to_string(), (1, 4), None)),
            "a selection on one line is replaced"
        );
    }

    #[test]
    fn tab_and_shift_tab_move_every_selected_line() {
        let text = "```\na\n\n  b\nc\n```";
        assert_eq!(
            nested(text, (4, 1), Some((1, 0)), false),
            Some((
                "```\n  a\n\n    b\n  c\n```".to_string(),
                (4, 3),
                Some((1, 2))
            ))
        );
        assert_eq!(
            nested("```\n    a\n  b\n```", (2, 3), Some((1, 0)), true),
            Some(("```\n  a\nb\n```".to_string(), (2, 1), Some((1, 0))))
        );
        assert_eq!(
            nested("```\na\nb\n```", (2, 0), Some((1, 0)), false),
            Some(("```\n    a\nb\n```".to_string(), (2, 0), Some((1, 4)))),
            "a selection ending at the start of a line leaves that line"
        );
        assert_eq!(nested("```\na\n```", (1, 1), None, true), None);
        assert_eq!(nested("prose", (0, 1), None, false), None);
        assert_eq!(
            nested("a\n```\nb\n```", (2, 1), Some((0, 0)), false),
            None,
            "a selection reaching out of the block is not code"
        );
    }

    #[test]
    fn backspace_in_the_indent_steps_back_to_the_last_stop() {
        let back = |text: &str, cursor| {
            backspace(text, cursor).map(|rewrite| (rewrite.text, rewrite.cursor))
        };
        assert_eq!(
            back("```\n      x\n```", (1, 6)),
            Some(("```\n    x\n```".to_string(), (1, 4)))
        );
        assert_eq!(
            back("```\n    x\n```", (1, 4)),
            Some(("```\nx\n```".to_string(), (1, 0)))
        );
        assert_eq!(back("```\n  a x\n```", (1, 4)), None);
        assert_eq!(back("```\nx\n```", (1, 0)), None);
        assert_eq!(back("    x", (0, 4)), None, "not in a block");
    }
}
