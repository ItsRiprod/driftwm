use std::io::Write;
use std::marker::PhantomData;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use driftly_core::model::{Anchor, Color, Id, Point, Rect, Shape};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub app_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<u64>,
    #[serde(skip)]
    pub window: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Below,
    Above,
    Attached(Binding),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub id: Id,
    pub shape: Shape,
    pub color: Color,
    pub width: f64,
    pub placement: Placement,
    #[serde(default, skip_serializing_if = "unanchored")]
    pub anchors: [Option<Binding>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<f64>,
}

fn unanchored(anchors: &[Option<Binding>; 2]) -> bool {
    anchors.iter().all(Option::is_none)
}

impl Object {
    pub fn bindings_mut(&mut self) -> impl Iterator<Item = &mut Binding> {
        let attached = match &mut self.placement {
            Placement::Attached(binding) => Some(binding),
            Placement::Below | Placement::Above => None,
        };
        attached
            .into_iter()
            .chain(self.anchors.iter_mut().flatten())
    }

    pub fn rewire(&mut self, from: u64, to: u64) {
        for binding in self.bindings_mut() {
            if binding.window == Some(from) {
                binding.window = Some(to);
            }
        }
        if let Shape::Connector {
            from: start,
            to: end,
            ..
        } = &mut self.shape
        {
            for anchor in [start, end] {
                if *anchor == Anchor::Window(from) {
                    *anchor = Anchor::Window(to);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub version: u32,
    pub next_id: Id,
    pub objects: Vec<Object>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            version: VERSION,
            next_id: 1,
            objects: Vec::new(),
        }
    }
}

pub trait Document: Serialize + DeserializeOwned + Default {
    const NOUN: &'static str;

    fn parse(text: &str) -> Result<Self, String>;
}

impl Document for Board {
    const NOUN: &'static str = "board";

    fn parse(text: &str) -> Result<Self, String> {
        let board: Board = serde_json::from_str(text).map_err(|e| e.to_string())?;
        board.check()?;
        Ok(board)
    }
}

impl Board {
    fn check(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!(
                "it is board format {}, this driftly reads format {VERSION}",
                self.version
            ));
        }
        let highest = self
            .objects
            .iter()
            .map(|object| object.id)
            .max()
            .unwrap_or(0);
        if self.next_id <= highest {
            return Err("its next id is not above its objects' ids".into());
        }
        Ok(())
    }

    pub fn object(&self, id: Id) -> Option<&Object> {
        self.objects.iter().find(|object| object.id == id)
    }

    pub fn object_mut(&mut self, id: Id) -> Option<&mut Object> {
        self.objects.iter_mut().find(|object| object.id == id)
    }

    pub fn remove(&mut self, ids: &[Id]) -> Vec<Id> {
        let joined = |object: &Object| match &object.shape {
            Shape::Connector { from, to, .. } => [from, to]
                .into_iter()
                .any(|anchor| matches!(anchor, Anchor::Item(id) if ids.contains(id))),
            _ => false,
        };
        let arrows: Vec<Id> = self
            .objects
            .iter()
            .filter(|object| !ids.contains(&object.id) && joined(object))
            .map(|object| object.id)
            .collect();
        self.objects
            .retain(|object| !ids.contains(&object.id) && !arrows.contains(&object.id));
        arrows
    }

    pub fn numbered(&self, number: u8) -> Option<&Object> {
        self.objects
            .iter()
            .find(|object| object.shape.slot() == Some(number))
    }

    pub fn claim(&mut self, id: Id) {
        let Some(slot) = self.object(id).and_then(|object| object.shape.slot()) else {
            return;
        };
        for object in &mut self.objects {
            if object.id != id && object.shape.slot() == Some(slot) {
                object.shape.set_slot(None);
            }
        }
    }

    pub fn number(&mut self, id: Id, slot: Option<u8>) -> Result<(), String> {
        let object = self
            .object_mut(id)
            .ok_or_else(|| format!("there is no annotation {id}"))?;
        if !object.shape.set_slot(slot) {
            return Err("only a frame can be numbered".into());
        }
        self.claim(id);
        Ok(())
    }

    pub fn insert_copies(&mut self, copies: Vec<Object>) -> Vec<Id> {
        let copies = self.renumbered(copies);
        self.push_renumbered(copies)
    }

    pub fn push_renumbered(&mut self, copies: Vec<Object>) -> Vec<Id> {
        self.next_id += copies.len() as Id;
        let ids = copies.iter().map(|copy| copy.id).collect();
        self.objects.extend(copies);
        ids
    }

    pub fn renumbered(&self, mut copies: Vec<Object>) -> Vec<Object> {
        let originals: Vec<Id> = copies.iter().map(|copy| copy.id).collect();
        let first = self.next_id;
        let copied = |id: Id| {
            originals
                .iter()
                .position(|original| *original == id)
                .map(|index| first + index as Id)
        };
        for (index, copy) in copies.iter_mut().enumerate() {
            copy.id = first + index as Id;
            copy.shape.set_slot(None);
            if let Shape::Connector { from, to, .. } = &mut copy.shape {
                for anchor in [from, to] {
                    if let Anchor::Item(id) = anchor
                        && let Some(new) = copied(*id)
                    {
                        *id = new;
                    }
                }
            }
        }
        copies
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub frame: Rect,
    pub content: Rect,
    #[serde(default)]
    pub csd: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub board: Board,
    pub size: [f64; 2],
    #[serde(default)]
    pub windows: Vec<SavedWindow>,
}

impl Document for Snapshot {
    const NOUN: &'static str = "saved frame";

    fn parse(text: &str) -> Result<Self, String> {
        let mut snapshot: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
        snapshot.board.check()?;
        if !snapshot
            .size
            .iter()
            .all(|side| side.is_finite() && *side > 0.0)
        {
            return Err("its frame size is not positive".into());
        }
        let saved: Vec<u64> = snapshot.windows.iter().map(|window| window.id).collect();
        if (1..saved.len()).any(|index| saved[..index].contains(&saved[index])) {
            return Err("two of its windows share an id".into());
        }
        for object in &mut snapshot.board.objects {
            if object
                .bindings_mut()
                .any(|binding| binding.saved.is_none_or(|id| !saved.contains(&id)))
            {
                return Err(format!(
                    "annotation {} is bound to a window it does not list",
                    object.id
                ));
            }
        }
        Ok(snapshot)
    }
}

pub fn valid_name(name: &str, noun: &str) -> Result<(), String> {
    let refused = |c: char| c == '/' || c.is_control();
    if name.trim().is_empty()
        || name.chars().count() > 64
        || name.starts_with('.')
        || name.chars().any(refused)
    {
        return Err(format!(
            "'{name}' is not a {noun} name: use 1 to 64 characters without '/', not starting with '.'"
        ));
    }
    Ok(())
}

pub fn write_atomically(path: &Path, bytes: &[u8], durable: bool) -> std::io::Result<()> {
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let mode = std::fs::metadata(&target)
        .ok()
        .map(|meta| meta.permissions().mode());
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a file path",
        ));
    };
    let partial = dir.join(format!(".{}.partial", name.to_string_lossy()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode.unwrap_or(0o666))
        .open(&partial)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| match durable {
            true => file.sync_all(),
            false => Ok(()),
        })
        .and_then(|()| match mode {
            Some(mode) => file.set_permissions(std::fs::Permissions::from_mode(mode)),
            None => Ok(()),
        })
        .and_then(|()| std::fs::rename(&partial, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

pub struct Store<T> {
    dir: PathBuf,
    kind: PhantomData<T>,
}

impl<T: Document> Store<T> {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            kind: PhantomData,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.json"))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    pub fn load(&self, name: &str) -> (T, Option<String>) {
        let path = self.path(name);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (T::default(), None),
            Err(e) => {
                return (T::default(), Some(self.quarantine(&path, &e.to_string())));
            }
        };
        match T::parse(&text) {
            Ok(document) => (document, None),
            Err(reason) => (T::default(), Some(self.quarantine(&path, &reason))),
        }
    }

    fn quarantine(&self, path: &Path, reason: &str) -> String {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let aside = PathBuf::from(format!("{}.unreadable-{stamp}", path.display()));
        match std::fs::rename(path, &aside) {
            Ok(()) => format!(
                "{} could not be read ({reason}); it was moved to {} and an empty {} is used instead",
                path.display(),
                aside.display(),
                T::NOUN
            ),
            Err(e) => format!(
                "{} could not be read ({reason}) and could not be moved aside ({e})",
                path.display()
            ),
        }
    }

    pub fn save(&self, name: &str, document: &T) -> Result<(), String> {
        let path = self.path(name);
        let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
        std::fs::create_dir_all(&self.dir).map_err(fail)?;
        let text = serde_json::to_string_pretty(document).map_err(|e| e.to_string())?;
        write_atomically(&path, (text + "\n").as_bytes(), true).map_err(fail)
    }

    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let stem = name.strip_suffix(".json")?;
                valid_name(stem, T::NOUN).ok().map(|()| stem.to_string())
            })
            .collect();
        names.sort();
        names
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        std::fs::remove_file(self.path(name))
            .map_err(|e| format!("cannot delete {} '{name}': {e}", T::NOUN))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use driftly_core::model::Rect;

    pub(crate) fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("driftly-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn sample() -> Board {
        Board {
            version: VERSION,
            next_id: 3,
            objects: vec![Object {
                id: 2,
                shape: Shape::Rect {
                    rect: Rect::new(1.0, 2.0, 30.0, 40.0),
                    fill: true,
                    label: String::new(),
                },
                color: Color([255, 214, 10, 255]),
                width: 4.0,
                placement: Placement::Attached(Binding {
                    app_id: "code".into(),
                    title: "Main.java".into(),
                    at: None,
                    saved: None,
                    window: Some(9),
                }),
                anchors: [None, None],
                font: None,
            }],
        }
    }

    #[test]
    fn a_board_round_trips_without_its_runtime_window_ids() {
        let dir = scratch("roundtrip");
        let store = Store::<Board>::new(dir.clone());
        store.save("lesson", &sample()).unwrap();
        let (loaded, warning) = store.load("lesson");
        assert_eq!(warning, None);
        let mut expected = sample();
        let Placement::Attached(binding) = &mut expected.objects[0].placement else {
            panic!("attached");
        };
        binding.window = None;
        assert_eq!(loaded, expected);
        assert_eq!(store.list(), vec!["lesson".to_string()]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unreadable_board_is_moved_aside_not_overwritten() {
        let dir = scratch("quarantine");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.json"), "{\"objects\": [], \"notes\": 3}").unwrap();
        let store = Store::<Board>::new(dir.clone());
        let (board, warning) = store.load("old");
        assert_eq!(board, Board::default());
        assert!(warning.unwrap().contains("moved to"));
        assert!(!dir.join("old.json").exists());
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(
            std::fs::read_to_string(kept[0].path()).unwrap(),
            "{\"objects\": [], \"notes\": 3}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_board_is_just_empty() {
        let store = Store::<Board>::new(scratch("missing"));
        assert_eq!(store.load("nothing"), (Board::default(), None));
        assert!(store.list().is_empty());
    }

    #[test]
    fn board_names_cannot_leave_the_folder() {
        assert!(valid_name("lesson-2.intro", "board").is_ok());
        for bad in ["", "../x", "a/b", ".hidden"] {
            assert!(valid_name(bad, "board").is_err(), "{bad}");
        }
    }

    fn connector(id: Id, from: Anchor, to: Anchor) -> Object {
        let mut object = sample().objects.remove(0);
        object.id = id;
        object.placement = Placement::Below;
        object.shape = Shape::Connector {
            from,
            to,
            route: driftly_core::model::Route::Straight,
            heads: driftly_core::model::Heads::End,
            dashed: false,
            label: String::new(),
        };
        object
    }

    fn with(objects: Vec<Object>) -> Board {
        let next_id = objects.iter().map(|object| object.id).max().unwrap_or(0) + 1;
        Board {
            version: VERSION,
            next_id,
            objects,
        }
    }

    fn rect(id: Id) -> Object {
        let mut object = sample().objects.remove(0);
        object.id = id;
        object
    }

    #[test]
    fn removing_several_takes_the_arrows_attached_to_any_of_them() {
        let mut board = with(vec![
            rect(1),
            rect(2),
            rect(3),
            connector(4, Anchor::Item(1), Anchor::Item(3)),
            connector(5, Anchor::Item(2), Anchor::Point([0.0, 0.0])),
            connector(6, Anchor::Item(3), Anchor::Window(9)),
            connector(7, Anchor::Item(1), Anchor::Item(2)),
        ]);
        assert_eq!(board.remove(&[1, 2, 7]), vec![4, 5]);
        let left: Vec<Id> = board.objects.iter().map(|object| object.id).collect();
        assert_eq!(left, vec![3, 6]);
    }

    #[test]
    fn copies_get_fresh_ids_and_arrows_between_copies_point_at_the_copies() {
        let mut board = with(vec![
            rect(1),
            rect(2),
            connector(3, Anchor::Item(1), Anchor::Item(2)),
            connector(4, Anchor::Item(2), Anchor::Window(9)),
        ]);
        let copies = [1, 3, 4]
            .iter()
            .map(|id| board.object(*id).unwrap().clone())
            .collect();
        assert_eq!(board.insert_copies(copies), vec![5, 6, 7]);
        assert_eq!(board.next_id, 8);
        let ends = |id: Id| match &board.object(id).unwrap().shape {
            Shape::Connector { from, to, .. } => (*from, *to),
            _ => panic!("an arrow"),
        };
        assert_eq!(
            ends(6),
            (Anchor::Item(5), Anchor::Item(2)),
            "the uncopied end stays"
        );
        assert_eq!(ends(7), (Anchor::Item(2), Anchor::Window(9)));
        assert_eq!(
            ends(3),
            (Anchor::Item(1), Anchor::Item(2)),
            "originals are untouched"
        );
    }

    fn frame(id: Id, slot: Option<u8>) -> Object {
        let mut object = rect(id);
        object.placement = Placement::Below;
        object.shape = Shape::Frame {
            rect: Rect::new(0.0, 0.0, 400.0, 300.0),
            title: format!("Frame {id}"),
            fill: false,
            slot,
        };
        object
    }

    #[test]
    fn a_frame_number_belongs_to_one_frame_at_a_time() {
        let mut board = with(vec![frame(1, Some(2)), frame(2, None), rect(3)]);
        board.number(2, Some(2)).unwrap();
        assert_eq!(board.numbered(2).map(|object| object.id), Some(2));
        assert_eq!(
            board.object(1).unwrap().shape.slot(),
            None,
            "the old frame lost it"
        );
        assert!(
            board
                .number(3, Some(4))
                .unwrap_err()
                .contains("only a frame")
        );
        assert!(board.number(9, Some(4)).is_err());
        board.number(2, None).unwrap();
        assert_eq!(board.numbered(2), None);
    }

    #[test]
    fn a_copy_of_a_numbered_frame_is_unnumbered() {
        let mut board = with(vec![frame(1, Some(5))]);
        let copies = vec![board.object(1).unwrap().clone()];
        let ids = board.insert_copies(copies);
        assert_eq!(board.object(ids[0]).unwrap().shape.slot(), None);
        assert_eq!(board.numbered(5).map(|object| object.id), Some(1));
    }

    #[test]
    fn a_board_written_before_frame_numbers_loads_and_saves_unchanged() {
        let text = "{\"version\":2,\"next_id\":2,\"objects\":[{\"id\":1,\"shape\":{\"frame\":{\"rect\":{\"x\":0.0,\"y\":0.0,\"w\":50.0,\"h\":40.0},\"title\":\"Docs\",\"fill\":false}},\"color\":\"#8e8e93\",\"width\":4.0,\"placement\":\"below\"}]}";
        let board = Board::parse(text).unwrap();
        assert_eq!(board.objects[0].shape.slot(), None);
        assert_eq!(serde_json::to_string(&board).unwrap(), text);
    }

    #[test]
    fn a_board_with_window_bindings_written_before_saved_frames_saves_unchanged() {
        let text = "{\"version\":2,\"next_id\":2,\"objects\":[{\"id\":1,\"shape\":{\"rect\":{\"rect\":{\"x\":1.0,\"y\":2.0,\"w\":30.0,\"h\":40.0},\"fill\":false}},\"color\":\"#ffd60a\",\"width\":4.0,\"placement\":{\"attached\":{\"app_id\":\"code\",\"title\":\"Main.java\"}}}]}";
        let board = Board::parse(text).unwrap();
        assert_eq!(serde_json::to_string(&board).unwrap(), text);
    }

    #[test]
    fn a_saved_frame_keeps_its_windows_and_refuses_a_mark_on_a_window_it_does_not_list() {
        let dir = scratch("saved-frames");
        let store = Store::<Snapshot>::new(dir.clone());
        let mut board = sample();
        let Placement::Attached(binding) = &mut board.objects[0].placement else {
            panic!("attached");
        };
        binding.window = None;
        binding.saved = Some(1);
        let snapshot = Snapshot {
            board,
            size: [800.0, 600.0],
            windows: vec![SavedWindow {
                id: 1,
                app_id: "code".into(),
                title: "Main.java".into(),
                frame: Rect::new(10.0, 10.0, 404.0, 334.0),
                content: Rect::new(12.0, 42.0, 400.0, 300.0),
                csd: true,
            }],
        };
        store.save("work", &snapshot).unwrap();
        assert_eq!(store.load("work"), (snapshot.clone(), None));
        assert_eq!(store.list(), vec!["work".to_string()]);

        let mut dangling = snapshot;
        dangling.windows.clear();
        let text = serde_json::to_string(&dangling).unwrap();
        assert!(
            Snapshot::parse(&text)
                .unwrap_err()
                .contains("does not list")
        );
        std::fs::write(dir.join("broken.json"), text).unwrap();
        let (empty, warning) = store.load("broken");
        assert_eq!(empty, Snapshot::default());
        assert!(warning.unwrap().contains("an empty saved frame"));
        assert!(
            !dir.join("broken.json").exists(),
            "moved aside, not overwritten"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_is_any_title_a_file_can_carry() {
        assert!(valid_name("Work-2", "saved frame").is_ok());
        assert!(valid_name("My work (draft)", "saved frame").is_ok());
        for refused in ["", "  ", ".hidden", "a/b", "tab\there", &"x".repeat(65)] {
            let error = valid_name(refused, "saved frame").unwrap_err();
            assert!(error.contains("not a saved frame name"), "{error}");
        }
    }

    #[test]
    fn another_format_is_refused() {
        assert!(
            Board::parse("{\"version\":1,\"next_id\":1,\"objects\":[]}")
                .unwrap_err()
                .contains("format 1")
        );
    }
}
