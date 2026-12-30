use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const GUARDS: [&str; 4] = ["command -v", "which ", "type ", "hash "];
const WRAPPERS: [&str; 5] = ["exec", "nohup", "env", "setsid", "!"];
const KEYWORDS: [&str; 6] = ["if", "then", "else", "elif", "do", "while"];
const BUILTINS: [&str; 31] = [
    "until", "fi", "done", "esac", "case", "for", "in", "{", "}", "[", "[[", "test", "echo",
    "printf", "true", "false", "cd", "export", "read", "exit", "return", "local", "set", "unset",
    "shift", "eval", ":", ".", "source", "wait", "trap",
];
const DYNAMIC: &[char] = &['$', '`', '\'', '"', '(', ')', '{', '}', '*', '?'];
const OPERATORS: &[char] = &['<', '>', '&', '|'];

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn redirection(word: &str) -> Option<bool> {
    let operator = word.trim_start_matches(|c: char| c.is_ascii_digit());
    if !(operator.starts_with(['<', '>']) || operator.starts_with("&>")) {
        return None;
    }
    Some(operator.trim_start_matches(OPERATORS).is_empty())
}

fn segments(command: &str) -> Vec<Vec<&str>> {
    let bytes = command.as_bytes();
    let mut segments = Vec::new();
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut quote: Option<u8> = None;
    for (at, &byte) in bytes.iter().enumerate() {
        if let Some(open) = quote {
            if byte == open {
                quote = None;
            }
            continue;
        }
        let previous = at.checked_sub(1).map(|before| bytes[before]);
        let separator = match byte {
            b';' | b'\n' => true,
            b'|' => previous != Some(b'>'),
            b'&' => !matches!(previous, Some(b'>' | b'<')) && bytes.get(at + 1) != Some(&b'>'),
            _ => false,
        };
        if separator || byte.is_ascii_whitespace() {
            if let Some(from) = start.take() {
                words.push(&command[from..at]);
            }
            if separator && !words.is_empty() {
                segments.push(std::mem::take(&mut words));
            }
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        }
        start.get_or_insert(at);
    }
    if let Some(from) = start {
        words.push(&command[from..]);
    }
    if !words.is_empty() {
        segments.push(words);
    }
    segments
}

fn program<'a>(words: &[&'a str]) -> Option<&'a str> {
    let mut wrapped = false;
    let mut target = false;
    for &word in words {
        if std::mem::take(&mut target) {
            continue;
        }
        if let Some(bare) = redirection(word) {
            target = bare;
            continue;
        }
        if assignment(word) || KEYWORDS.contains(&word) || (wrapped && word.starts_with('-')) {
            continue;
        }
        if WRAPPERS.contains(&word) {
            wrapped = true;
            continue;
        }
        let tilde = word.contains('~') && !word.starts_with("~/");
        if BUILTINS.contains(&word) || word.contains(DYNAMIC) || tilde {
            return None;
        }
        return Some(word);
    }
    None
}

pub fn programs(command: &str) -> Vec<&str> {
    if GUARDS.iter().any(|guard| command.contains(guard)) {
        return Vec::new();
    }
    let mut found: Vec<&str> = Vec::new();
    for name in segments(command).iter().filter_map(|words| program(words)) {
        if !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

pub fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub fn installed(name: &str, path: &OsStr) -> bool {
    if let Some(rest) = name.strip_prefix("~/") {
        let home = std::env::var_os("HOME").unwrap_or_default();
        return executable(&Path::new(&home).join(rest));
    }
    if name.contains('/') {
        return executable(Path::new(name));
    }
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .any(|dir| executable(&dir.join(name)))
}

pub fn missing<'a>(command: &'a str, path: &OsStr) -> Option<&'a str> {
    programs(command)
        .into_iter()
        .find(|name| !installed(name, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_of_a_line_names_its_program() {
        assert_eq!(programs("rofi -show drun"), ["rofi"]);
        assert_eq!(
            programs("pkill -x rofi || rofi -show window"),
            ["pkill", "rofi"]
        );
        assert_eq!(
            programs("pkill -x rofi || makoctl menu -- rofi -dmenu"),
            ["pkill", "makoctl"]
        );
        assert_eq!(
            programs("GDK_BACKEND=wayland exec setsid -f foot --server"),
            ["foot"]
        );
        assert_eq!(
            programs("grim - | wl-copy; notify-send done"),
            ["grim", "wl-copy", "notify-send"]
        );
        assert_eq!(programs("/usr/bin/foot"), ["/usr/bin/foot"]);
    }

    #[test]
    fn redirections_are_neither_programs_nor_separators() {
        assert_eq!(programs("tool >/dev/null 2>&1"), ["tool"]);
        assert_eq!(programs("tool >&2"), ["tool"]);
        assert_eq!(programs("tool &>/tmp/log && other"), ["tool", "other"]);
        assert_eq!(programs("tool <&- 2> /tmp/err; next"), ["tool", "next"]);
        assert_eq!(programs("2>/dev/null tool"), ["tool"]);
        assert_eq!(programs("tool & other"), ["tool", "other"]);
    }

    #[test]
    fn the_shell_forms_of_real_binds_name_their_programs() {
        assert_eq!(
            programs("pkill -f '^/usr/bin/python /usr/bin/blueman-manager' || blueman-manager"),
            ["pkill", "blueman-manager"]
        );
        assert_eq!(programs("pkill -f 'a | b; c && d' || e"), ["pkill", "e"]);
        assert_eq!(programs("pkill -SIGUSR1 waybar"), ["pkill"]);
        assert_eq!(programs("~/.local/bin/x args"), ["~/.local/bin/x"]);
        assert_eq!(programs("A=1 B=two tool --flag"), ["tool"]);
        assert!(programs("~other/bin/x").is_empty());
    }

    #[test]
    fn a_line_that_checks_for_its_programs_or_builds_its_command_names_none() {
        assert!(programs("command -v mako >/dev/null && exec mako").is_empty());
        assert!(programs("if command -v swayosd-client; then swayosd-client; fi").is_empty());
        assert!(programs("$TERMINAL -e htop").is_empty());
        assert!(programs("echo hi").is_empty());
        assert!(programs("").is_empty());
    }

    #[test]
    fn the_first_program_not_on_the_path_is_the_missing_one() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        assert_eq!(missing("sh -c true", &path), None);
        assert_eq!(
            missing("sh -c true || surely-not-a-program-x9 --flag", &path),
            Some("surely-not-a-program-x9")
        );
        assert!(!installed("sh", OsStr::new("")));
        assert!(installed("/bin/sh", OsStr::new("")));
    }
}
