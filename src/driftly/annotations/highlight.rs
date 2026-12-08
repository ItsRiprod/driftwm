use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use driftly_core::protocol::CodeTheme;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

pub type Spans = Vec<(Range<usize>, [u8; 4])>;

static THEMES: LazyLock<Mutex<HashMap<CodeTheme, Arc<Theme>>>> = LazyLock::new(Default::default);

// deserializing the bundled grammars takes long enough to stall a frame, so
// it runs once on a worker thread and code renders uncolored until it lands
static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();

pub fn warm(on_loaded: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("driftwm-syntax-warm".into())
        .spawn(move || {
            SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
            on_loaded();
        });
    if let Err(e) = spawned {
        tracing::warn!("annotations: cannot load syntax highlighting: {e}");
    }
}

pub fn ready() -> bool {
    SYNTAXES.get().is_some()
}

enum Source {
    Bundled(&'static str),
    File(&'static [u8]),
}

fn source(code: CodeTheme) -> Source {
    match code {
        CodeTheme::OceanDark => Source::Bundled("base16-ocean.dark"),
        CodeTheme::EightiesDark => Source::Bundled("base16-eighties.dark"),
        CodeTheme::MochaDark => Source::Bundled("base16-mocha.dark"),
        CodeTheme::OceanLight => Source::Bundled("base16-ocean.light"),
        CodeTheme::InspiredGithub => Source::Bundled("InspiredGitHub"),
        CodeTheme::SolarizedDark => Source::Bundled("Solarized (dark)"),
        CodeTheme::SolarizedLight => Source::Bundled("Solarized (light)"),
        CodeTheme::Carbonfox => Source::File(include_bytes!("themes/carbonfox.tmTheme")),
        CodeTheme::ColdarkDark => Source::File(include_bytes!("themes/coldark_dark.tmTheme")),
        CodeTheme::TokyoNight => Source::File(include_bytes!("themes/tokyo_night.tmTheme")),
        CodeTheme::RosePine => Source::File(include_bytes!("themes/rose_pine.tmTheme")),
        CodeTheme::GruvboxDarkHard => {
            Source::File(include_bytes!("themes/gruvbox_dark_hard.tmTheme"))
        }
        CodeTheme::CatppuccinMocha => {
            Source::File(include_bytes!("themes/catppuccin_mocha.tmTheme"))
        }
        CodeTheme::Kanagawa => Source::File(include_bytes!("themes/kanagawa.tmTheme")),
        CodeTheme::Monokai => Source::File(include_bytes!("themes/monokai.tmTheme")),
        CodeTheme::Dracula => Source::File(include_bytes!("themes/dracula.tmTheme")),
        CodeTheme::OneHalfDark => Source::File(include_bytes!("themes/one_half_dark.tmTheme")),
        CodeTheme::Nord => Source::File(include_bytes!("themes/nord.tmTheme")),
    }
}

fn load(code: CodeTheme) -> Theme {
    let loaded = match source(code) {
        Source::Bundled(name) => ThemeSet::load_defaults()
            .themes
            .remove(name)
            .ok_or_else(|| format!("syntect does not bundle {name}")),
        Source::File(bytes) => {
            ThemeSet::load_from_reader(&mut Cursor::new(bytes)).map_err(|e| e.to_string())
        }
    };
    loaded.unwrap_or_else(|e| {
        tracing::warn!("annotations: cannot load the {code:?} code theme: {e}");
        Theme::default()
    })
}

// a theme is parsed the first time it is drawn, so only the chosen one costs
// startup time
fn theme(code: CodeTheme) -> Arc<Theme> {
    THEMES
        .lock()
        .unwrap()
        .entry(code)
        .or_insert_with(|| Arc::new(load(code)))
        .clone()
}

fn rgba(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

pub fn background(code: CodeTheme) -> [u8; 4] {
    rgba(theme(code).settings.background.unwrap_or(Color::BLACK))
}

pub fn foreground(code: CodeTheme) -> [u8; 4] {
    rgba(theme(code).settings.foreground.unwrap_or(Color::WHITE))
}

fn syntax<'a>(set: &'a SyntaxSet, lang: Option<&str>, first: &str) -> Option<&'a SyntaxReference> {
    lang.and_then(|lang| set.find_syntax_by_token(lang))
        .or_else(|| set.find_syntax_by_first_line(first))
}

pub fn spans<'a>(
    code: CodeTheme,
    lang: Option<&str>,
    lines: impl Iterator<Item = &'a str> + Clone,
) -> Vec<Spans> {
    let Some(set) = SYNTAXES.get() else {
        return Vec::new();
    };
    let first = lines.clone().next().unwrap_or_default();
    let Some(syntax) = syntax(set, lang, first) else {
        return Vec::new();
    };
    let theme = theme(code);
    let mut highlighter = HighlightLines::new(syntax, &theme);
    let mut painted = Vec::new();
    for line in lines {
        let terminated = format!("{line}\n");
        let Ok(regions) = highlighter.highlight_line(&terminated, set) else {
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

#[derive(Default)]
pub struct Cache {
    kept: HashMap<u64, Vec<Spans>>,
    seen: HashMap<u64, Vec<Spans>>,
}

impl Cache {
    pub fn spans<'a>(
        &mut self,
        code: CodeTheme,
        lang: Option<&str>,
        lines: impl Iterator<Item = &'a str> + Clone,
    ) -> &[Spans] {
        let mut hasher = DefaultHasher::new();
        (code, lang, ready()).hash(&mut hasher);
        lines.clone().for_each(|line| line.hash(&mut hasher));
        let key = hasher.finish();
        if !self.seen.contains_key(&key) {
            let painted = self
                .kept
                .remove(&key)
                .unwrap_or_else(|| spans(code, lang, lines));
            self.seen.insert(key, painted);
        }
        &self.seen[&key]
    }

    pub fn settle(&mut self) {
        self.kept = std::mem::take(&mut self.seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> Vec<CodeTheme> {
        let error = serde_json::from_value::<CodeTheme>(serde_json::json!(""))
            .unwrap_err()
            .to_string();
        let (_, expected) = error.split_once("expected").unwrap();
        expected
            .split('`')
            .skip(1)
            .step_by(2)
            .map(|name| serde_json::from_value(serde_json::json!(name)).unwrap())
            .collect()
    }

    fn loaded_now() {
        SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    }

    fn colors(spans: &[Spans]) -> std::collections::HashSet<[u8; 4]> {
        spans.iter().flatten().map(|(_, color)| *color).collect()
    }

    #[test]
    fn a_named_language_colors_its_tokens_and_spans_cover_each_line() {
        loaded_now();
        let lines = ["fn main() {", "    let x = \"hi\"; // note", "}"];
        let painted = spans(CodeTheme::default(), Some("rust"), lines.iter().copied());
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
        assert!(colors(&spans(CodeTheme::default(), None, script.iter().copied())).len() >= 2);
        assert!(
            spans(
                CodeTheme::default(),
                Some("no-such-language"),
                ["x = 1"].into_iter()
            )
            .is_empty()
        );
        assert!(spans(CodeTheme::default(), None, ["just words"].into_iter()).is_empty());
    }

    #[test]
    fn every_theme_is_bundled_and_sets_its_own_panel_and_ink() {
        loaded_now();
        let themes = every();
        assert!(themes.contains(&CodeTheme::Nord), "{themes:?}");
        let lines = ["fn main() {", "    let x = \"hi\"; // note", "}"];
        for code in themes {
            let painted = spans(code, Some("rust"), lines.iter().copied());
            assert!(colors(&painted).len() >= 3, "{code:?}: {painted:?}");
            let theme = theme(code);
            let settings = &theme.settings;
            assert!(
                settings.background.is_some() && settings.foreground.is_some(),
                "{code:?}"
            );
            assert_ne!(background(code), foreground(code), "{code:?}");
        }
        assert_eq!(background(CodeTheme::OceanDark), [43, 48, 59, 255]);
        assert_eq!(background(CodeTheme::Carbonfox), [22, 22, 22, 255]);
    }

    #[test]
    fn the_cache_recolors_only_the_edited_block() {
        loaded_now();
        let mut cache = Cache::default();
        let first = ["fn main() {", "}"];
        let second = ["let x = 1;"];
        let kept = |cache: &mut Cache, lines: &[&'static str]| {
            cache
                .spans(CodeTheme::default(), Some("rust"), lines.iter().copied())
                .as_ptr()
        };
        let before = (kept(&mut cache, &first), kept(&mut cache, &second));
        cache.settle();
        let edited = ["let x = \"edited\";"];
        let after = (kept(&mut cache, &first), kept(&mut cache, &edited));
        cache.settle();
        assert_eq!(after.0, before.0, "the untouched block is reused");
        assert_ne!(after.1, before.1, "the edited block is colored again");
        assert_eq!(cache.kept.len(), 2, "a block no longer drawn is dropped");
        assert_eq!(
            cache
                .spans(CodeTheme::default(), Some("rust"), edited.iter().copied())
                .to_vec(),
            spans(CodeTheme::default(), Some("rust"), edited.iter().copied())
        );
    }
}
