use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

use serde_json::json;
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};

use crate::command::{OpenPlace, Reply};
use crate::daemon::{Msg, Responder};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

pub struct Dialog {
    title: &'static str,
    filter: &'static str,
    globs: &'static [&'static str],
    types: &'static [&'static str],
}

const MARKDOWN: Dialog = Dialog {
    title: "Link a note to a Markdown file",
    filter: "Markdown",
    globs: &["*.md", "*.markdown"],
    types: &["text/markdown"],
};

pub const PICTURE: Dialog = Dialog {
    title: "Choose a wallpaper",
    filter: "Pictures",
    globs: &["*.png", "*.jpg", "*.jpeg"],
    types: &["image/png", "image/jpeg"],
};

pub fn launch(mut command: Command) -> std::io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~')
}

pub fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        match unreserved(byte) {
            true => uri.push(char::from(byte)),
            false => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

pub fn file_path(uri: &str) -> Result<String, String> {
    let not_local = || format!("'{uri}' is not a local file");
    let rest = uri.strip_prefix("file://").ok_or_else(not_local)?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return Err(not_local());
    }
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let byte = rest
                .get(at + 1..at + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(not_local)?;
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| format!("'{uri}' is not a UTF-8 path"))
}

pub fn request_path(unique: &str, token: &str) -> String {
    let sender = unique.trim_start_matches(':').replace('.', "_");
    format!("{PORTAL_PATH}/request/{sender}/{token}")
}

pub fn answer(code: u32, uris: Option<Vec<String>>) -> Result<Option<String>, String> {
    match code {
        0 => {
            let uri = uris
                .and_then(|uris| uris.into_iter().next())
                .ok_or("the file dialog chose nothing")?;
            file_path(&uri).map(Some)
        }
        1 => Ok(None),
        _ => Err("the file dialog failed".into()),
    }
}

pub fn choose(
    token: &str,
    folder: Option<&str>,
    dialog: &Dialog,
) -> Result<Option<String>, String> {
    let fail = |e: zbus::Error| format!("the file dialog is not available: {e}");
    let connection = Connection::session().map_err(fail)?;
    let unique = connection
        .unique_name()
        .ok_or("the session bus gave no name")?
        .to_string();
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|rule| rule.member("Response"))
        .and_then(|rule| rule.path(request_path(&unique, token)))
        .map_err(fail)?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, &connection, None).map_err(fail)?;
    let patterns: Vec<(u32, &str)> = dialog
        .globs
        .iter()
        .map(|glob| (0u32, *glob))
        .chain(dialog.types.iter().map(|kind| (1u32, *kind)))
        .collect();
    let filters = vec![(dialog.filter, patterns)];
    let mut options: HashMap<&str, Value> = HashMap::from([
        ("handle_token", Value::from(token)),
        ("multiple", Value::from(false)),
        ("filters", Value::from(filters)),
    ]);
    if let Some(folder) = folder {
        let mut bytes = folder.as_bytes().to_vec();
        bytes.push(0);
        options.insert("current_folder", Value::from(bytes));
    }
    connection
        .call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some("org.freedesktop.portal.FileChooser"),
            "OpenFile",
            &("", dialog.title, options),
        )
        .map_err(fail)?;
    let message = responses
        .next()
        .ok_or("the file dialog went away")?
        .map_err(fail)?;
    let (code, results): (u32, HashMap<String, OwnedValue>) =
        message.body().deserialize().map_err(fail)?;
    let uris = results
        .get("uris")
        .and_then(|uris| uris.try_clone().ok())
        .and_then(|uris| Vec::<String>::try_from(uris).ok());
    answer(code, uris)
}

pub fn choose_markdown(token: u64, folder: Option<String>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let chosen = choose(&format!("driftly{token}"), folder.as_deref(), &MARKDOWN);
        let _ = tx.send(Msg::Portal(token, chosen));
    });
}

fn show_in_folder(path: &str, folder: &str) -> Result<(), String> {
    let shown = Connection::session().and_then(|connection| {
        connection.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(vec![file_uri(path)], ""),
        )
    });
    if shown.is_ok() {
        return Ok(());
    }
    let mut command = Command::new("xdg-open");
    command.arg(folder);
    launch(command).map_err(|e| format!("cannot run xdg-open: {e}"))
}

pub fn terminal_command(terminal: &[String], folder: &str) -> Option<Command> {
    let (program, args) = terminal.split_first()?;
    let mut command = Command::new(program);
    command
        .args(args.iter().map(|arg| arg.replace("{dir}", folder)))
        .current_dir(folder);
    Some(command)
}

pub fn open(place: OpenPlace, path: String, terminal: Option<Vec<String>>, reply: Responder) {
    std::thread::spawn(move || {
        let folder = Path::new(&path)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or("/")
            .to_string();
        let opened = match place {
            OpenPlace::File => {
                let mut command = Command::new("xdg-open");
                command.arg(&path);
                launch(command).map_err(|e| format!("cannot run xdg-open: {e}"))
            }
            OpenPlace::Folder => show_in_folder(&path, &folder),
            OpenPlace::Terminal => {
                match terminal
                    .as_deref()
                    .and_then(|terminal| terminal_command(terminal, &folder))
                {
                    Some(command) => launch(command)
                        .map_err(|e| format!("cannot start the terminal in {folder}: {e}")),
                    None => Err("set whiteboard.terminal to open a terminal".into()),
                }
            }
        };
        reply.send(&match opened {
            Ok(()) => Reply::Ok(json!({ "opened": path })),
            Err(error) => Reply::Err(error),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_uri_decodes_to_a_path_and_a_path_encodes_back() {
        let path = "/home/me/Notes and plans/día #1.md";
        let uri = file_uri(path);
        assert_eq!(
            uri,
            "file:///home/me/Notes%20and%20plans/d%C3%ADa%20%231.md"
        );
        assert_eq!(file_path(&uri).as_deref(), Ok(path));
        assert_eq!(
            file_path("file://localhost/tmp/a.md").as_deref(),
            Ok("/tmp/a.md")
        );
        for bad in [
            "https://example.com/a.md",
            "file://host/a.md",
            "file:///a%2",
            "file:///%FF",
        ] {
            assert!(file_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_request_path_is_the_sender_and_token_the_portal_documents() {
        assert_eq!(
            request_path(":1.42", "driftly7"),
            "/org/freedesktop/portal/desktop/request/1_42/driftly7"
        );
    }

    #[test]
    fn a_dialog_answer_is_a_path_a_cancel_or_a_failure() {
        assert_eq!(
            answer(0, Some(vec!["file:///tmp/plan.md".into()])),
            Ok(Some("/tmp/plan.md".into()))
        );
        assert_eq!(answer(1, None), Ok(None));
        assert!(answer(2, None).is_err());
        assert!(answer(0, Some(Vec::new())).is_err());
    }

    #[test]
    fn the_terminal_runs_in_the_folder_with_dir_filled_in() {
        let terminal = [
            "ghostty".to_string(),
            "--working-directory={dir}".to_string(),
        ];
        let command = terminal_command(&terminal, "/tmp/notes").unwrap();
        assert_eq!(command.get_program(), "ghostty");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["--working-directory=/tmp/notes"]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/tmp/notes")));
        assert!(terminal_command(&[], "/tmp").is_none());
    }
}
