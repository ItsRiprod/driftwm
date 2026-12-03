use std::ops::Range;
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

const THEME: &str = "base16-ocean.dark";
const BACKGROUND: [u8; 4] = [43, 48, 59, 255];
const FOREGROUND: [u8; 4] = [192, 197, 206, 255];

pub type Spans = Vec<(Range<usize>, [u8; 4])>;

struct Syntaxes {
    set: SyntaxSet,
    theme: Theme,
}

// deserializing the bundled grammars takes long enough to stall a frame, so
// it runs once on a worker thread and code renders uncolored until it lands
static SYNTAXES: OnceLock<Option<Syntaxes>> = OnceLock::new();

fn load() -> Option<Syntaxes> {
    let theme = ThemeSet::load_defaults().themes.remove(THEME)?;
    Some(Syntaxes {
        set: SyntaxSet::load_defaults_newlines(),
        theme,
    })
}

pub fn warm(on_loaded: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("driftwm-syntax-warm".into())
        .spawn(move || {
            SYNTAXES.get_or_init(load);
            on_loaded();
        });
    if let Err(e) = spawned {
        tracing::warn!("annotations: cannot load syntax highlighting: {e}");
    }
}

pub fn ready() -> bool {
    SYNTAXES.get().is_some()
}

fn rgba(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

pub fn background() -> [u8; 4] {
    loaded()
        .and_then(|syntaxes| syntaxes.theme.settings.background)
        .map_or(BACKGROUND, rgba)
}

pub fn foreground() -> [u8; 4] {
    loaded()
        .and_then(|syntaxes| syntaxes.theme.settings.foreground)
        .map_or(FOREGROUND, rgba)
}

fn loaded() -> Option<&'static Syntaxes> {
    SYNTAXES.get()?.as_ref()
}

fn syntax<'a>(set: &'a SyntaxSet, lang: Option<&str>, first: &str) -> Option<&'a SyntaxReference> {
    lang.and_then(|lang| set.find_syntax_by_token(lang))
        .or_else(|| set.find_syntax_by_first_line(first))
}

pub fn spans<'a>(lang: Option<&str>, lines: impl Iterator<Item = &'a str> + Clone) -> Vec<Spans> {
    let Some(syntaxes) = loaded() else {
        return Vec::new();
    };
    let first = lines.clone().next().unwrap_or_default();
    let Some(syntax) = syntax(&syntaxes.set, lang, first) else {
        return Vec::new();
    };
    let mut highlighter = HighlightLines::new(syntax, &syntaxes.theme);
    let mut painted = Vec::new();
    for line in lines {
        let terminated = format!("{line}\n");
        let Ok(regions) = highlighter.highlight_line(&terminated, &syntaxes.set) else {
            break;
        };
        let mut start = 0;
        let mut spans = Spans::new();
        for (style, piece) in regions {
            let end = (start + piece.len()).min(line.len());
            if start < end {
                spans.push((start..end, rgba(style.foreground)));
            }
            start += piece.len();
        }
        painted.push(spans);
    }
    painted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded_now() {
        SYNTAXES.get_or_init(load);
    }

    fn colors(spans: &[Spans]) -> std::collections::HashSet<[u8; 4]> {
        spans.iter().flatten().map(|(_, color)| *color).collect()
    }

    #[test]
    fn a_named_language_colors_its_tokens_and_spans_cover_each_line() {
        loaded_now();
        let lines = ["fn main() {", "    let x = \"hi\"; // note", "}"];
        let painted = spans(Some("rust"), lines.iter().copied());
        assert_eq!(painted.len(), 3);
        assert!(colors(&painted).len() >= 3, "{painted:?}");
        for (line, spans) in lines.iter().zip(&painted) {
            assert_eq!(spans.last().map(|(range, _)| range.end), Some(line.len()));
        }
    }

    #[test]
    fn without_a_known_language_the_first_line_decides_or_nothing_is_colored() {
        loaded_now();
        let script = ["#!/usr/bin/env node", "const x = 1;"];
        assert!(colors(&spans(None, script.iter().copied())).len() >= 2);
        assert!(spans(Some("no-such-language"), ["x = 1"].into_iter()).is_empty());
        assert!(spans(None, ["just words"].into_iter()).is_empty());
    }
}
