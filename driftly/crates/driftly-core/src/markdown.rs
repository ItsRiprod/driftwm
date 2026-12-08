use std::ops::Range;

use pulldown_cmark::{Event, MetadataBlockKind, Options, Parser, Tag};

const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_WIKILINKS)
    .union(Options::ENABLE_GFM);

pub fn frontmatter(text: &str) -> Option<Range<usize>> {
    if !text.starts_with("---") {
        return None;
    }
    let mut probe =
        Parser::new_ext(text, Options::ENABLE_YAML_STYLE_METADATA_BLOCKS).into_offset_iter();
    match probe.next()? {
        (Event::Start(Tag::MetadataBlock(MetadataBlockKind::YamlStyle)), range)
            if range.start == 0 =>
        {
            Some(range)
        }
        _ => None,
    }
}

pub fn parse(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let skip = frontmatter(text).map_or(0, |range| range.end);
    Parser::new_ext(&text[skip..], OPTIONS)
        .into_offset_iter()
        .map(move |(event, range)| (event, range.start + skip..range.end + skip))
}

pub struct Lines {
    pub starts: Vec<usize>,
    len: usize,
}

impl Lines {
    pub fn of(text: &str) -> Self {
        let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            starts: std::iter::once(0).chain(breaks).collect(),
            len: text.len(),
        }
    }

    pub fn range(&self, line: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(line)?;
        let end = self.starts.get(line + 1).map_or(self.len, |next| next - 1);
        Some(start..end)
    }

    pub fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start <= at) - 1
    }

    pub fn column(&self, at: usize) -> usize {
        at - self.starts[self.line(at)]
    }
}
