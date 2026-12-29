use std::ops::Range;
use std::path::Path;

use pulldown_cmark::{Event, LinkType, MetadataBlockKind, Options, Parser, Tag};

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

pub fn note_link(text: &str, line: usize, index: usize) -> Option<String> {
    let at = Lines::of(text).range(line)?.start + index;
    let (link_type, dest) = parse(text).find_map(|(event, range)| match event {
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            ..
        }) if range.contains(&at) => Some((link_type, dest_url)),
        _ => None,
    })?;
    let wiki = matches!(link_type, LinkType::WikiLink { .. });
    if matches!(link_type, LinkType::Autolink | LinkType::Email) {
        return None;
    }
    let target = dest.split('#').next().unwrap_or_default().trim();
    let scheme = target
        .split('/')
        .next()
        .is_some_and(|head| head.contains(':'));
    if target.is_empty() || scheme {
        return None;
    }
    let extension = Path::new(target)
        .extension()
        .map(|extension| extension.to_ascii_lowercase());
    match extension.as_ref().and_then(|extension| extension.to_str()) {
        Some("md" | "markdown") => Some(target.to_string()),
        _ if wiki => Some(format!("{target}.md")),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_markdown_file_is_found_under_any_byte_of_it() {
        let text = "see [[Other]] and [x](sub/other.md#top)\n- [[Plan|the plan]]";
        assert_eq!(note_link(text, 0, 4).as_deref(), Some("Other.md"));
        assert_eq!(note_link(text, 0, 12).as_deref(), Some("Other.md"));
        assert_eq!(note_link(text, 0, 13), None);
        assert_eq!(note_link(text, 0, 20).as_deref(), Some("sub/other.md"));
        assert_eq!(note_link(text, 1, 6).as_deref(), Some("Plan.md"));
        assert_eq!(note_link(text, 2, 0), None);
    }

    #[test]
    fn only_links_to_markdown_files_are_note_links() {
        let at = |text: &str| note_link(text, 0, 1);
        assert_eq!(at("[x](https://example.com/a.md)"), None);
        assert_eq!(at("[x](mailto:a@b.md)"), None);
        assert_eq!(at("[x](#heading)"), None);
        assert_eq!(at("[x](picture.png)"), None);
        assert_eq!(at("[x](notes)"), None);
        assert_eq!(at("<https://example.com>"), None);
        assert_eq!(at("[x](/abs/A.MD)").as_deref(), Some("/abs/A.MD"));
        assert_eq!(at("[x](<My Note.md>)").as_deref(), Some("My Note.md"));
        assert_eq!(at("[[notes.v2]]").as_deref(), Some("notes.v2.md"));
        assert_eq!(at("[[Other.md#Part]]").as_deref(), Some("Other.md"));
    }
}
