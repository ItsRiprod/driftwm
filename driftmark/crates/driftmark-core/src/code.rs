pub const MAX_LANG: usize = 32;
const FENCE: &str = "```";

pub fn valid_lang(lang: &str) -> bool {
    !lang.is_empty()
        && lang.chars().count() <= MAX_LANG
        && lang
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '.' | '_' | '-'))
}

pub fn check_lang(lang: &str) -> Result<(), String> {
    if valid_lang(lang) {
        Ok(())
    } else {
        Err(format!(
            "'{lang}' is not a language name: 1 to {MAX_LANG} letters, digits or + # . _ -"
        ))
    }
}

pub struct Fence<'a> {
    pub lang: Option<String>,
    pub body: &'a str,
}

pub fn fence(text: &str) -> Option<Fence<'_>> {
    let rest = text.strip_prefix(FENCE)?;
    let (line, body) = rest.split_once('\n').unwrap_or((rest, ""));
    let name = line.trim();
    if !name.is_empty() && !valid_lang(name) {
        return None;
    }
    Some(Fence {
        lang: (!name.is_empty()).then(|| name.to_ascii_lowercase()),
        body,
    })
}

pub fn shebang(text: &str) -> Option<String> {
    let line = text.strip_prefix("#!")?.lines().next()?;
    let mut words = line.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|word| !word.starts_with('-') && !word.contains('='))?;
    }
    let name = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    valid_lang(name).then(|| name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_line_names_the_language_and_is_taken_off() {
        let fenced = fence("```Rust\nfn main() {}").unwrap();
        assert_eq!(fenced.lang.as_deref(), Some("rust"));
        assert_eq!(fenced.body, "fn main() {}");
        let bare = fence("```\nx = 1").unwrap();
        assert_eq!(bare.lang, None);
        assert_eq!(bare.body, "x = 1");
        assert_eq!(fence("```py").unwrap().body, "");
        assert!(fence("```two words\nx").is_none());
        assert!(fence("x\n```py").is_none());
    }

    #[test]
    fn a_shebang_names_its_interpreter() {
        assert_eq!(shebang("#!/bin/bash\necho").as_deref(), Some("bash"));
        assert_eq!(
            shebang("#!/usr/bin/env python3\nprint()").as_deref(),
            Some("python")
        );
        assert_eq!(
            shebang("#!/usr/bin/env -S LC_ALL=C node --flag").as_deref(),
            Some("node")
        );
        assert_eq!(shebang("#!/usr/bin/python3.11").as_deref(), Some("python"));
        assert_eq!(shebang("echo hi"), None);
        assert_eq!(shebang("#!"), None);
    }

    #[test]
    fn language_names_are_short_and_plain() {
        for good in ["rust", "c++", "c#", "objective-c", "f#", "vb.net"] {
            assert!(valid_lang(good), "{good}");
        }
        for bad in ["", "two words", "a/b", &"x".repeat(MAX_LANG + 1)] {
            assert!(!valid_lang(bad), "{bad}");
        }
    }
}
