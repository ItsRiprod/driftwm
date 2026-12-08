use std::fmt;
use std::ops::RangeInclusive;

use crate::code::{blocks, language};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Temp(Option<String>),
    Note(String),
    File(String),
    Path(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    Replace,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub write: Write,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSpec {
    pub lang: String,
    pub term: bool,
    pub confirm: bool,
    pub redirect: Option<Redirect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FenceError {
    Unknown(String),
    NoTarget,
    UnclosedQuote,
    NoName(String),
    UnknownKind(String),
    Bare(String),
    TwoRedirects,
    TermRedirect,
}

impl fmt::Display for FenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(word) => write!(f, "unknown run option '{word}'"),
            Self::NoTarget => write!(f, "'>' and '>>' need a target"),
            Self::UnclosedQuote => write!(f, "a quoted target name has no closing '\"'"),
            Self::NoName(kind) => write!(f, "'{kind}:' needs a name"),
            Self::UnknownKind(kind) => write!(
                f,
                "'{kind}:' is not a target kind: use temp:, note:, file: or path:"
            ),
            Self::Bare(word) => write!(
                f,
                "'{word}' is not a target: use temp, temp:NAME, note:NAME, file:NAME or path:PATH"
            ),
            Self::TwoRedirects => write!(f, "a block writes to one target only"),
            Self::TermRedirect => write!(f, "'term' cannot write to a target"),
        }
    }
}

pub struct RunBlock {
    pub ordinal: usize,
    pub info: String,
    pub body: String,
    pub spec: Result<RunSpec, FenceError>,
    pub lines: RangeInclusive<usize>,
}

fn value<'a>(kind: &str, rest: &'a str) -> Result<(String, &'a str), FenceError> {
    let (name, after) = match rest.strip_prefix('"') {
        Some(quoted) => {
            let end = quoted.find('"').ok_or(FenceError::UnclosedQuote)?;
            (quoted[..end].trim(), &quoted[end + 1..])
        }
        None => rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())),
    };
    match name {
        "" => Err(FenceError::NoName(kind.to_string())),
        name => Ok((name.to_string(), after)),
    }
}

fn target(rest: &str) -> Result<(Target, &str), FenceError> {
    if rest.is_empty() || rest.starts_with('>') {
        return Err(FenceError::NoTarget);
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let Some((kind, named)) = rest
        .split_once(':')
        .filter(|(kind, _)| kind.len() < end && !kind.contains('"'))
    else {
        return match &rest[..end] {
            "temp" => Ok((Target::Temp(None), &rest[end..])),
            word => Err(FenceError::Bare(word.to_string())),
        };
    };
    let made: fn(String) -> Target = match kind {
        "temp" => |name| Target::Temp(Some(name)),
        "note" => Target::Note,
        "file" => Target::File,
        "path" => Target::Path,
        kind => return Err(FenceError::UnknownKind(kind.to_string())),
    };
    let (name, after) = value(kind, named)?;
    Ok((made(name), after))
}

fn options(lang: &str, mut rest: &str) -> Result<RunSpec, FenceError> {
    let mut spec = RunSpec {
        lang: lang.to_string(),
        term: false,
        confirm: false,
        redirect: None,
    };
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(after) = rest.strip_prefix('>') {
            let (write, after) = match after.strip_prefix('>') {
                Some(after) => (Write::Append, after),
                None => (Write::Replace, after),
            };
            if spec.redirect.is_some() {
                return Err(FenceError::TwoRedirects);
            }
            let (target, after) = target(after.trim_start())?;
            spec.redirect = Some(Redirect { write, target });
            rest = after;
            continue;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        match &rest[..end] {
            "term" => spec.term = true,
            "confirm" => spec.confirm = true,
            word => return Err(FenceError::Unknown(word.to_string())),
        }
        rest = &rest[end..];
    }
    if spec.term && spec.redirect.is_some() {
        return Err(FenceError::TermRedirect);
    }
    Ok(spec)
}

pub fn spec(info: &str) -> Option<Result<RunSpec, FenceError>> {
    let lang = language(info)?;
    let after = info[lang.len()..]
        .trim_start()
        .strip_prefix("run")
        .filter(|after| after.is_empty() || after.starts_with(char::is_whitespace))?;
    Some(options(lang, after))
}

pub fn runnable(spec: &RunSpec, body: &str, languages: &[String]) -> bool {
    body.starts_with("#!")
        || languages
            .iter()
            .any(|lang| lang.eq_ignore_ascii_case(&spec.lang))
}

fn may_run(text: &str) -> bool {
    text.lines().any(|line| {
        (line.contains("```") || line.contains("~~~"))
            && line.split_whitespace().any(|word| word == "run")
    })
}

pub fn run_blocks(text: &str) -> Vec<RunBlock> {
    if !may_run(text) {
        return Vec::new();
    }
    blocks(text)
        .into_iter()
        .filter_map(|block| {
            let spec = spec(&block.info)?;
            Some((block, spec))
        })
        .enumerate()
        .map(|(ordinal, (block, spec))| RunBlock {
            ordinal,
            body: block.body(text),
            info: block.info,
            spec,
            lines: block.lines,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(write: Write, target: Target) -> Option<Redirect> {
        Some(Redirect { write, target })
    }

    fn target_of(info: &str) -> Option<Redirect> {
        spec(info).unwrap().unwrap().redirect
    }

    #[test]
    fn a_run_fence_is_found_with_any_spacing_and_plain_fences_find_none() {
        assert_eq!(run_blocks("```sh\trun\necho\n```").len(), 1);
        assert_eq!(run_blocks("~~~ sh run\necho\n~~~").len(), 1);
        assert!(run_blocks("```text\nrun this\n```\nrun").is_empty());
    }

    #[test]
    fn run_flags_parse_after_the_language() {
        assert_eq!(
            spec("sh run term confirm"),
            Some(Ok(RunSpec {
                lang: "sh".into(),
                term: true,
                confirm: true,
                redirect: None,
            }))
        );
        let appended = spec("python run confirm >> file:log").unwrap().unwrap();
        assert_eq!(appended.lang, "python");
        assert!(appended.confirm && !appended.term);
        assert_eq!(
            appended.redirect,
            to(Write::Append, Target::File("log".into()))
        );
        assert_eq!(
            spec("sh run nope"),
            Some(Err(FenceError::Unknown("nope".into())))
        );
    }

    #[test]
    fn a_block_without_run_has_no_spec() {
        for info in [
            "",
            "sh",
            "run",
            "sh term",
            "sh running",
            "sh confirm run",
            "sh,run",
        ] {
            assert_eq!(spec(info), None, "{info:?}");
        }
    }

    #[test]
    fn term_refuses_a_redirect() {
        assert_eq!(
            spec("sh run term > path:out.txt"),
            Some(Err(FenceError::TermRedirect))
        );
        assert_eq!(
            spec("sh run >> file:log term"),
            Some(Err(FenceError::TermRedirect))
        );
    }

    #[test]
    fn every_target_kind_parses() {
        assert_eq!(
            target_of("sh run > temp"),
            to(Write::Replace, Target::Temp(None))
        );
        assert_eq!(
            target_of("sh run >> temp:scratch"),
            to(Write::Append, Target::Temp(Some("scratch".into())))
        );
        assert_eq!(
            target_of("sh run > note:log confirm"),
            to(Write::Replace, Target::Note("log".into()))
        );
        assert_eq!(
            target_of("sh run >>file:logs/build.md"),
            to(Write::Append, Target::File("logs/build.md".into()))
        );
        assert_eq!(
            target_of("sh run > path:~/out:1.txt"),
            to(Write::Replace, Target::Path("~/out:1.txt".into()))
        );
    }

    #[test]
    fn a_quoted_name_keeps_its_spaces() {
        assert_eq!(
            target_of("sh run > note:\"build log\" confirm"),
            to(Write::Replace, Target::Note("build log".into()))
        );
        assert_eq!(
            target_of("sh run >> file:\"~/my notes/day\"confirm"),
            to(Write::Append, Target::File("~/my notes/day".into()))
        );
        assert_eq!(
            target_of("sh run > temp:\" spaced \""),
            to(Write::Replace, Target::Temp(Some("spaced".into())))
        );
        assert_eq!(
            spec("sh run > note:\"open"),
            Some(Err(FenceError::UnclosedQuote))
        );
    }

    #[test]
    fn a_redirect_without_a_target_is_refused() {
        for info in ["sh run >", "sh run >>", "sh run > >> x", "sh run >   "] {
            assert_eq!(spec(info), Some(Err(FenceError::NoTarget)), "{info:?}");
        }
        for (info, kind) in [
            ("sh run > note:", "note"),
            ("sh run > temp: x", "temp"),
            ("sh run > file:\"\"", "file"),
            ("sh run > path:\"  \"", "path"),
        ] {
            assert_eq!(
                spec(info),
                Some(Err(FenceError::NoName(kind.into()))),
                "{info:?}"
            );
        }
    }

    #[test]
    fn an_unknown_kind_and_a_bare_word_are_refused() {
        assert_eq!(
            spec("sh run > log:x"),
            Some(Err(FenceError::UnknownKind("log".into())))
        );
        for word in ["out.txt", "~/out.txt", "[[log]]", "notes"] {
            assert_eq!(
                spec(&format!("sh run > {word}")),
                Some(Err(FenceError::Bare(word.into()))),
                "{word:?}"
            );
        }
        let bare = FenceError::Bare("out.txt".into()).to_string();
        let kind = FenceError::UnknownKind("log".into()).to_string();
        assert!(
            bare.contains("path:PATH") && kind.contains("'log:'"),
            "{bare} {kind}"
        );
    }

    #[test]
    fn two_redirects_are_refused() {
        assert_eq!(
            spec("sh run > path:a.txt >> file:log"),
            Some(Err(FenceError::TwoRedirects))
        );
    }

    #[test]
    fn run_blocks_are_counted_in_order_and_skip_plain_blocks() {
        let text = "```sh run\necho a\n```\n\n```rust\nfn x() {}\n```\n\n- ```sh run nope\n  echo b\n  ```\n\n```py run > temp\nprint(1)\nprint(2)\n```";
        let found = run_blocks(text);
        let seen: Vec<_> = found
            .iter()
            .map(|run| {
                (
                    run.ordinal,
                    run.body.as_str(),
                    run.lines.clone(),
                    run.spec.is_ok(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (0, "echo a", 0..=2, true),
                (1, "echo b", 8..=10, false),
                (2, "print(1)\nprint(2)", 12..=15, true),
            ]
        );
    }

    #[test]
    fn frontmatter_is_skipped_before_finding_blocks() {
        let text = "---\ncmd: |\n  ```sh run\n  rm -rf\n  ```\n---\n```sh run\nls\n```";
        let found = run_blocks(text);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].body.as_str(), found[0].lines.clone()),
            ("ls", 6..=8)
        );
    }

    #[test]
    fn a_block_runs_when_its_language_has_a_runner_or_it_starts_with_a_shebang() {
        let spec = spec("Lua run").unwrap().unwrap();
        let languages = ["sh".to_string(), "lua".to_string()];
        assert!(runnable(&spec, "print(1)", &languages));
        assert!(!runnable(&spec, "print(1)", &languages[..1]));
        assert!(runnable(&spec, "#!/usr/bin/env lua\nprint(1)", &[]));
        assert!(!runnable(&spec, " #!/usr/bin/env lua", &[]));
    }
}
