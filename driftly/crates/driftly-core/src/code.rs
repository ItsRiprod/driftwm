use std::ops::{Range, RangeInclusive};

use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};

use crate::markdown::{Lines, parse};

pub struct Row {
    pub line: usize,
    pub content: Range<usize>,
}

pub struct Block {
    pub info: String,
    pub lang: Option<String>,
    pub start: usize,
    pub open: Option<usize>,
    pub close: Option<usize>,
    pub rows: Vec<Row>,
    pub lines: RangeInclusive<usize>,
}

impl Block {
    pub fn fences(&self) -> impl Iterator<Item = usize> {
        self.open.into_iter().chain(self.close)
    }

    pub fn row(&self, line: usize) -> Option<&Row> {
        self.rows.iter().find(|row| row.line == line)
    }

    pub fn body(&self, text: &str) -> String {
        let rows: Vec<&str> = self
            .rows
            .iter()
            .map(|row| &text[row.content.clone()])
            .collect();
        rows.join("\n")
    }
}

pub(crate) fn language(info: &str) -> Option<&str> {
    info.split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .filter(|lang| !lang.is_empty())
}

fn rows_of(text: &str, lines: &Lines, pieces: Vec<Range<usize>>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for piece in pieces {
        let mut start = piece.start;
        let breaks = text[piece.clone()]
            .match_indices('\n')
            .map(|(found, _)| piece.start + found);
        for end in breaks.chain([piece.end]) {
            match rows.last_mut() {
                Some(last) if last.content.end == start => last.content.end = end,
                _ if start < end || end < piece.end => rows.push(Row {
                    line: lines.line(start),
                    content: start..end,
                }),
                _ => {}
            }
            start = end + 1;
        }
    }
    rows
}

fn block(
    text: &str,
    lines: &Lines,
    kind: &CodeBlockKind<'_>,
    range: Range<usize>,
    pieces: Vec<Range<usize>>,
) -> Option<Block> {
    let rows = rows_of(text, lines, pieces);
    let info = match kind {
        CodeBlockKind::Fenced(info) => Some(info.to_string()),
        CodeBlockKind::Indented => None,
    };
    let open = info.as_ref().map(|_| lines.line(range.start));
    let last = lines.line(range.end.saturating_sub(1).max(range.start));
    let close = open.filter(|open| last != *open && rows.last().is_none_or(|row| row.line < last));
    let close = close.map(|_| last);
    let first = open.or(rows.first().map(|row| row.line))?;
    let end = close.or(rows.last().map(|row| row.line)).unwrap_or(first);
    let start = match info {
        Some(_) => range.start,
        None => rows.first()?.content.start,
    };
    let info = info.unwrap_or_default();
    Some(Block {
        lang: language(&info).map(str::to_string),
        info,
        start,
        open,
        close,
        rows,
        lines: first..=end,
    })
}

pub fn blocks(text: &str) -> Vec<Block> {
    let lines = Lines::of(text);
    let mut found = Vec::new();
    let mut open = None;
    for (event, range) in parse(text) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => open = Some((kind, range, Vec::new())),
            Event::Text(_) => {
                if let Some((_, _, pieces)) = &mut open {
                    pieces.push(range);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((kind, range, pieces)) = open.take() {
                    found.extend(block(text, &lines, &kind, range, pieces));
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<(usize, &str)> {
        blocks(text)
            .into_iter()
            .flat_map(|block| block.rows)
            .map(|row| (row.line, &text[row.content]))
            .collect()
    }

    #[test]
    fn a_block_knows_its_fences_body_and_language() {
        let text = "intro\n```rust\nfn a() {}\n\n    b\n```\nafter";
        let found = blocks(text);
        assert_eq!(found.len(), 1);
        let block = &found[0];
        assert_eq!(block.lang.as_deref(), Some("rust"));
        assert_eq!((block.open, block.close), (Some(1), Some(5)));
        assert_eq!(block.lines, 1..=5);
        assert_eq!(block.start, 6);
        assert_eq!(rows(text), [(2, "fn a() {}"), (3, ""), (4, "    b")]);
        assert_eq!(block.body(text), "fn a() {}\n\n    b");
    }

    #[test]
    fn an_unclosed_fence_runs_to_the_end() {
        let found = blocks("```\nx\n");
        assert_eq!((found[0].open, found[0].close), (Some(0), None));
        assert_eq!(found[0].lines, 0..=1);
        let bare = blocks("```");
        assert_eq!(
            (bare[0].open, bare[0].close, bare[0].lines.clone()),
            (Some(0), None, 0..=0)
        );
        let empty = blocks("```\n```");
        assert_eq!((empty[0].close, empty[0].rows.len()), (Some(1), 0));
    }

    #[test]
    fn a_quoted_or_listed_block_leaves_its_container_out_of_the_body() {
        assert_eq!(rows("> ```\n> a\n>   b\n> ```"), [(1, "a"), (2, "  b")]);
        let listed = "- item\n  ```\n  code\n  ```";
        assert_eq!(rows(listed), [(2, "code")]);
        assert_eq!(blocks(listed)[0].start, 9);
        assert_eq!(rows("para\n\n    indented"), [(2, "indented")]);
        assert_eq!(blocks("para\n\n    indented")[0].info, "");
    }

    #[test]
    fn a_code_block_is_found_after_the_frontmatter_and_never_inside_it() {
        let text = "---\nrun: |\n  ```\n---\n```sh\nls\n```";
        let found = blocks(text);
        assert_eq!(found.len(), 1);
        assert_eq!(*found[0].lines.start(), 4);
    }

    #[test]
    fn the_language_is_the_first_word_of_the_info_string() {
        let found = blocks("```sh run >> file:log\necho\n```");
        assert_eq!(found[0].lang.as_deref(), Some("sh"));
        assert_eq!(found[0].info, "sh run >> file:log");
    }
}
