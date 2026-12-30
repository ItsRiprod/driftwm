use std::path::PathBuf;

use driftly_core::model::{Id, NoteStyle, Point, Rect};
use driftly_core::protocol::{MAX_HINT, Request};
use serde_json::{Value, json};

use super::{FRAME_SPACING, Session};
use crate::command::{LayerArg, NoteArgs};
use crate::paths::Welcome;

pub const TITLE: &str = "Welcome";
const MESSAGE_SECONDS: u32 = 12;
const COLUMNS: usize = 4;
const GAP: f64 = 80.0;
const WRAP: f64 = 560.0;
const HEIGHT: f64 = 700.0;

pub fn copy_absent(welcome: &Welcome) -> Result<Vec<PathBuf>, String> {
    let missing = || {
        format!(
            "the welcome notes are not installed: {} is missing",
            welcome.shipped.display()
        )
    };
    let mut shipped: Vec<PathBuf> = std::fs::read_dir(&welcome.shipped)
        .map_err(|_| missing())?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    if shipped.is_empty() {
        return Err(missing());
    }
    shipped.sort();
    std::fs::create_dir_all(&welcome.copied)
        .map_err(|e| format!("cannot create {}: {e}", welcome.copied.display()))?;
    shipped
        .iter()
        .map(|source| {
            let copy = welcome.copied.join(source.file_name().unwrap_or_default());
            if !copy.exists() {
                std::fs::copy(source, &copy)
                    .map_err(|e| format!("cannot copy {}: {e}", source.display()))?;
            }
            Ok(copy)
        })
        .collect()
}

fn cell(wrap: Option<f64>, height: Option<f64>) -> [f64; 2] {
    [wrap.unwrap_or(WRAP) + GAP, height.unwrap_or(HEIGHT) + GAP]
}

fn spot(frame: &Rect, cell: [f64; 2], index: usize) -> Point {
    let (column, row) = (index % COLUMNS, index / COLUMNS);
    [
        frame.x + GAP + column as f64 * cell[0],
        frame.y + GAP + row as f64 * cell[1],
    ]
}

fn size(cell: [f64; 2], count: usize) -> [f64; 2] {
    let columns = count.clamp(1, COLUMNS);
    let rows = count.div_ceil(COLUMNS).max(1);
    [columns as f64 * cell[0] + GAP, rows as f64 * cell[1] + GAP]
}

impl Session {
    pub(super) fn greet(&mut self, no_board: bool) {
        if no_board
            && !self.welcome.copied.exists()
            && let Err(error) = self.welcome()
        {
            self.warnings.push(error);
        }
        let Ok(text) = std::fs::read_to_string(&self.message) else {
            return;
        };
        let line: String = text.trim().chars().take(MAX_HINT).collect();
        if line.is_empty() {
            return;
        }
        let shown = self.compositor.request(&Request::Notice {
            text: line,
            seconds: Some(MESSAGE_SECONDS),
        });
        match shown {
            Ok(_) => {
                let _ = std::fs::remove_file(&self.message);
            }
            Err(error) => self.warnings.push(error),
        }
    }

    fn welcome_rect(&self, size: [f64; 2]) -> Rect {
        let home = self.config.home;
        let at_home = Rect::new(
            (home[0] - size[0] / 2.0).round(),
            (home[1] - size[1] / 2.0).round(),
            size[0],
            size[1],
        );
        let occupied = self.occupied();
        if !occupied.iter().any(|rect| rect.overlaps(&at_home)) {
            return at_home;
        }
        let right = occupied
            .iter()
            .map(Rect::right)
            .fold(f64::NEG_INFINITY, f64::max);
        Rect::new((right + FRAME_SPACING).round(), at_home.y, size[0], size[1])
    }

    pub(super) fn welcome(&mut self) -> Result<Value, String> {
        let files = copy_absent(&self.welcome)?;
        let (wrap, height) = self.config.file_note_fit();
        let cell = cell(wrap, height);
        let existing = self
            .frames()
            .into_iter()
            .find(|frame| frame.title == TITLE)
            .map(|frame| frame.rect);
        let mut objects = Vec::new();
        let frame = match existing {
            Some(rect) => rect,
            None => {
                let rect = self.welcome_rect(size(cell, files.len()));
                objects.push(self.frame_object(rect, TITLE.into(), None)?);
                rect
            }
        };
        for (index, path) in files.iter().enumerate() {
            let path = path.to_string_lossy().into_owned();
            let placed = self
                .board
                .objects
                .iter()
                .any(|object| object.shape.file() == Some(path.as_str()));
            if placed {
                continue;
            }
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
            objects.push(self.note_object(NoteArgs {
                at: Some(spot(&frame, cell, index)),
                window: None,
                text: Some(text),
                style: NoteStyle::Plain,
                size: None,
                color: None,
                layer: Some(LayerArg::Below),
                wrap: None,
                max_height: None,
                file: Some(path),
            })?);
        }
        let ids: Vec<Id> = match objects.is_empty() {
            true => Vec::new(),
            false => {
                let placed = self.insert_group(objects)?;
                serde_json::from_value(placed["ids"].clone()).unwrap_or_default()
            }
        };
        self.selection.clear();
        self.join_links(&ids);
        self.sync()?;
        let shown = self
            .frames()
            .into_iter()
            .find(|found| found.title == TITLE)
            .ok_or("the welcome frame is gone")?;
        let view = self.view()?;
        self.visit(&view, &shown, false)?;
        Ok(json!({ "frame": shown.id, "placed": ids }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_fill_four_columns_and_the_frame_holds_every_row() {
        let cell = cell(Some(500.0), None);
        assert_eq!(cell, [580.0, 780.0]);
        assert_eq!(size(cell, 7), [4.0 * 580.0 + GAP, 2.0 * 780.0 + GAP]);
        assert_eq!(size(cell, 2), [2.0 * 580.0 + GAP, 780.0 + GAP]);
        let frame = Rect::new(100.0, -50.0, 0.0, 0.0);
        assert_eq!(spot(&frame, cell, 0), [180.0, 30.0]);
        assert_eq!(spot(&frame, cell, 5), [180.0 + 580.0, 30.0 + 780.0]);
    }

    type Held = std::sync::Arc<std::sync::Mutex<crate::compositor::fake::Held>>;

    fn shipped_session(tag: &str) -> (Session, PathBuf) {
        let (session, root, _) = watched_session(tag);
        (session, root)
    }

    fn watched_session(tag: &str) -> (Session, PathBuf, Held) {
        let root = crate::board::tests::scratch(tag);
        let shipped = root.join("shipped");
        std::fs::create_dir_all(&shipped).unwrap();
        for (name, text) in [
            ("1-start-here.md", "# Start"),
            ("2-keys.md", "# Keys"),
            ("3-packages.md", "# Packages"),
        ] {
            std::fs::write(shipped.join(name), text).unwrap();
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let (compositor, held) = crate::compositor::fake::fake();
        let places = crate::paths::Places::scratch(&root);
        let config = crate::config::Config::builtin();
        let mut session = Session::new(config, None, tx, compositor, places, Default::default());
        session.open(super::super::DEFAULT_BOARD);
        (session, root, held)
    }

    fn files(session: &Session) -> Vec<String> {
        let mut files: Vec<String> = session
            .board
            .objects
            .iter()
            .filter_map(|object| object.shape.file().map(str::to_string))
            .collect();
        files.sort();
        files
    }

    fn welcome_frames(session: &mut Session) -> usize {
        session
            .frames()
            .iter()
            .filter(|frame| frame.title == TITLE)
            .count()
    }

    #[test]
    fn welcome_places_each_note_once_in_one_frame_at_home() {
        let (mut session, root) = shipped_session("welcome-place");
        let placed = session.welcome().unwrap();
        assert_eq!(
            placed["placed"].as_array().unwrap().len(),
            4,
            "the frame and three notes"
        );
        assert_eq!(welcome_frames(&mut session), 1);
        let frame = session
            .frames()
            .into_iter()
            .find(|frame| frame.title == TITLE)
            .unwrap();
        let middle = driftly_core::tiling::center(&frame.rect);
        assert!(
            middle[0].abs() <= 1.0 && middle[1].abs() <= 1.0,
            "centered on home"
        );
        let copied = root.join("welcome");
        assert_eq!(
            files(&session),
            ["1-start-here.md", "2-keys.md", "3-packages.md"]
                .map(|name| copied.join(name).to_string_lossy().into_owned())
        );
        let again = session.welcome().unwrap();
        assert_eq!(again["placed"], json!([]), "nothing is duplicated");
        assert_eq!(welcome_frames(&mut session), 1);
        let keys = session
            .board
            .objects
            .iter()
            .find(|object| {
                object
                    .shape
                    .file()
                    .is_some_and(|file| file.ends_with("2-keys.md"))
            })
            .unwrap()
            .id;
        session.board.remove(&[keys]);
        let back = session.welcome().unwrap();
        assert_eq!(
            back["placed"].as_array().unwrap().len(),
            1,
            "only the removed note returns"
        );
        assert_eq!(welcome_frames(&mut session), 1);
        assert_eq!(files(&session).len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_daemon_places_the_welcome_by_itself_at_most_once() {
        let (mut session, root) = shipped_session("welcome-once");
        session.greet(true);
        assert_eq!(session.board.objects.len(), 4);
        session.board.objects.clear();
        session.greet(true);
        assert!(
            session.board.objects.is_empty(),
            "a user who removed it, even unsaved, never gets it back by itself"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_welcome_that_cannot_be_placed_is_a_warning_not_a_failure() {
        let (mut session, root) = shipped_session("welcome-broken");
        std::fs::remove_dir_all(root.join("shipped")).unwrap();
        session.greet(true);
        assert!(session.board.objects.is_empty());
        assert!(
            session
                .warnings
                .iter()
                .any(|warning| warning.contains("not installed"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_session_message_is_held_longer_and_shown_once() {
        let (mut session, root, held) = watched_session("welcome-message");
        let message = root.join("session-message");
        std::fs::write(&message, "Build 2 could not start\n").unwrap();
        session.greet(false);
        assert_eq!(
            held.lock().unwrap().notices,
            [("Build 2 could not start".to_string(), Some(MESSAGE_SECONDS))]
        );
        assert!(!message.exists(), "a daemon restart does not show it again");
        session.greet(false);
        assert_eq!(held.lock().unwrap().notices.len(), 1);
        assert!(
            session.board.objects.is_empty(),
            "no welcome without first start"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_absent_notes_are_copied_so_ticked_boxes_stay() {
        let root = crate::board::tests::scratch("welcome-copy");
        let welcome = Welcome {
            shipped: root.join("shipped"),
            copied: root.join("copied"),
        };
        assert!(copy_absent(&welcome).unwrap_err().contains("not installed"));
        std::fs::create_dir_all(&welcome.shipped).unwrap();
        std::fs::write(welcome.shipped.join("2-keys.md"), "# Keys").unwrap();
        std::fs::write(welcome.shipped.join("1-start-here.md"), "- [ ] a").unwrap();
        std::fs::write(welcome.shipped.join("notes.txt"), "not a note").unwrap();
        std::fs::create_dir_all(&welcome.copied).unwrap();
        std::fs::write(welcome.copied.join("1-start-here.md"), "- [x] a").unwrap();
        let copied = copy_absent(&welcome).unwrap();
        assert_eq!(
            copied,
            [
                welcome.copied.join("1-start-here.md"),
                welcome.copied.join("2-keys.md")
            ]
        );
        assert_eq!(
            std::fs::read_to_string(&copied[0]).unwrap(),
            "- [x] a",
            "a note the user ticked is kept"
        );
        assert_eq!(std::fs::read_to_string(&copied[1]).unwrap(), "# Keys");
        std::fs::remove_dir_all(root).unwrap();
    }
}
