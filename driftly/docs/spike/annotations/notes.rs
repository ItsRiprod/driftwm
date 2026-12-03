use std::hash::{Hash, Hasher};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, OwnedFd};

use cosmic_text::{
    Action, Attrs, Buffer, Color, Edit, Editor, Family, Metrics, Motion, Selection, Shaping,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms};
use smithay::reexports::calloop::{Interest, Mode, PostAction, generic::Generic};
use smithay::utils::Transform;
use smithay::wayland::selection::data_device::request_data_device_client_selection;

use crate::state::DriftWm;

const PADDING: i32 = 6;
const MAX_PASTE: usize = 1 << 20;
const TEXT_MIME_TYPES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
];

pub enum Key {
    Insert(char),
    Enter,
    Backspace,
    Delete,
    Motion { motion: Motion, select: bool },
    SelectAll,
}

pub struct NoteView {
    editor: Editor<'static>,
    pub buffer: Option<MemoryRenderBuffer>,
    drawn: Option<u64>,
}

impl NoteView {
    pub fn new(text: &str, size: f32) -> Option<Self> {
        driftwm::text::with_text_engine(|fs, _| {
            let mut buffer = Buffer::new(fs, Metrics::new(size, (size * 1.3).round()));
            buffer.set_size(fs, None, None);
            buffer.set_text(
                fs,
                text,
                &Attrs::new().family(Family::SansSerif),
                Shaping::Advanced,
                None,
            );
            let mut editor = Editor::new(buffer);
            editor.action(fs, Action::Motion(Motion::BufferEnd));
            Self {
                editor,
                buffer: None,
                drawn: None,
            }
        })
    }

    pub fn text(&self) -> String {
        self.editor.with_buffer(|buffer| {
            buffer
                .lines
                .iter()
                .map(|line| line.text())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    pub fn apply(&mut self, key: Key) {
        driftwm::text::with_text_engine(|fs, _| match key {
            Key::Insert(c) => self.editor.action(fs, Action::Insert(c)),
            Key::Enter => self.editor.action(fs, Action::Enter),
            Key::Backspace => self.editor.action(fs, Action::Backspace),
            Key::Delete => self.editor.action(fs, Action::Delete),
            Key::Motion { motion, select } => {
                match (select, self.editor.selection()) {
                    (true, Selection::None) => {
                        let cursor = self.editor.cursor();
                        self.editor.set_selection(Selection::Normal(cursor));
                    }
                    (false, _) => self.editor.set_selection(Selection::None),
                    (true, _) => {}
                }
                self.editor.action(fs, Action::Motion(motion));
            }
            Key::SelectAll => {
                self.editor.action(fs, Action::Motion(Motion::BufferStart));
                let cursor = self.editor.cursor();
                self.editor.set_selection(Selection::Normal(cursor));
                self.editor.action(fs, Action::Motion(Motion::BufferEnd));
            }
        });
    }

    pub fn insert(&mut self, text: &str) {
        self.editor.delete_selection();
        self.editor.insert_string(text, None);
    }

    pub fn raster(&mut self, color: [u8; 4], editing: bool) {
        let mut hasher = std::hash::DefaultHasher::new();
        self.text().hash(&mut hasher);
        format!("{:?}{:?}", self.editor.cursor(), self.editor.selection()).hash(&mut hasher);
        (color, editing).hash(&mut hasher);
        let key = hasher.finish();
        if self.drawn == Some(key) {
            return;
        }
        self.drawn = Some(key);
        let editor = &mut self.editor;
        self.buffer = driftwm::text::with_text_engine(|fs, cache| {
            editor.shape_as_needed(fs, true);
            let (text_w, text_h) = editor.with_buffer(|buffer| {
                buffer.layout_runs().fold((0.0f32, 0.0f32), |(w, h), run| {
                    (w.max(run.line_w), h.max(run.line_top + run.line_height))
                })
            });
            let width = text_w.ceil() as i32 + 2 * PADDING + 2;
            let height = text_h.ceil() as i32 + 2 * PADDING;
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let text_color = Color::rgba(color[0], color[1], color[2], color[3]);
            let cursor_color = if editing {
                text_color
            } else {
                Color::rgba(0, 0, 0, 0)
            };
            editor.draw(
                fs,
                cache,
                text_color,
                cursor_color,
                Color::rgba(10, 132, 255, 150),
                text_color,
                |x, y, w, h, c| {
                    let alpha = f32::from(c.a()) / 255.0;
                    if alpha <= 0.0 {
                        return;
                    }
                    for py in (y + PADDING).max(0)..(y + PADDING + h as i32).min(height) {
                        for px in (x + PADDING).max(0)..(x + PADDING + w as i32).min(width) {
                            let i = ((py * width + px) * 4) as usize;
                            let under = 1.0 - alpha;
                            for (offset, channel) in [c.r(), c.g(), c.b()].into_iter().enumerate() {
                                pixels[i + offset] = (f32::from(channel) * alpha
                                    + f32::from(pixels[i + offset]) * under)
                                    as u8;
                            }
                            pixels[i + 3] =
                                (255.0 * alpha + f32::from(pixels[i + 3]) * under) as u8;
                        }
                    }
                },
            );
            MemoryRenderBuffer::from_slice(
                &pixels,
                Fourcc::Abgr8888,
                (width, height),
                1,
                Transform::Normal,
                None,
            )
        });
    }
}

fn key_for(modifiers: &ModifiersState, sym: Keysym) -> Option<Key> {
    let select = modifiers.shift;
    let motion = |plain: Motion, with_ctrl: Motion| {
        Some(Key::Motion {
            motion: if modifiers.ctrl { with_ctrl } else { plain },
            select,
        })
    };
    match sym.raw() {
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(Key::Enter),
        keysyms::KEY_BackSpace => Some(Key::Backspace),
        keysyms::KEY_Delete => Some(Key::Delete),
        keysyms::KEY_Left => motion(Motion::Left, Motion::LeftWord),
        keysyms::KEY_Right => motion(Motion::Right, Motion::RightWord),
        keysyms::KEY_Up => motion(Motion::Up, Motion::Up),
        keysyms::KEY_Down => motion(Motion::Down, Motion::Down),
        keysyms::KEY_Home => motion(Motion::Home, Motion::BufferStart),
        keysyms::KEY_End => motion(Motion::End, Motion::BufferEnd),
        keysyms::KEY_a if modifiers.ctrl => Some(Key::SelectAll),
        _ if modifiers.ctrl || modifiers.alt || modifiers.logo => None,
        _ => sym.key_char().filter(|c| !c.is_control()).map(Key::Insert),
    }
}

impl DriftWm {
    pub(crate) fn note_key(&mut self, modifiers: &ModifiersState, sym: Keysym) {
        match sym.raw() {
            keysyms::KEY_Escape => self.annotations.stop_editing(),
            keysyms::KEY_v if modifiers.ctrl => self.paste_into_note(),
            _ => {
                if let Some(key) = key_for(modifiers, sym)
                    && let Some(note) = self.annotations.editing_note()
                {
                    note.apply(key);
                }
            }
        }
        self.mark_all_dirty();
    }

    fn paste_into_note(&mut self) {
        let Some(id) = self.annotations.editing else {
            return;
        };
        let reader = TEXT_MIME_TYPES.iter().find_map(|mime| {
            let (reader, writer) = std::io::pipe().ok()?;
            request_data_device_client_selection(
                &self.seat,
                (*mime).to_string(),
                OwnedFd::from(writer),
            )
            .ok()?;
            Some(reader)
        });
        let Some(reader) = reader else {
            return;
        };
        let fd = reader.as_raw_fd();
        // SAFETY: `fd` is the pipe end owned by `reader`, alive for both calls.
        let nonblocking = unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
        };
        if !nonblocking {
            return;
        }
        let mut received: Vec<u8> = Vec::new();
        let source = Generic::new(reader, Interest::READ, Mode::Level);
        let registered = self
            .loop_handle
            .insert_source(source, move |_, reader, state| {
                let mut chunk = [0u8; 4096];
                loop {
                    let mut pipe: &std::io::PipeReader = reader;
                    match pipe.read(&mut chunk) {
                        Ok(0) => {
                            if state.annotations.editing == Some(id)
                                && let Some(note) = state.annotations.editing_note()
                            {
                                note.insert(&String::from_utf8_lossy(&received));
                                state.mark_all_dirty();
                            }
                            return Ok(PostAction::Remove);
                        }
                        Ok(n) if received.len() + n > MAX_PASTE => return Ok(PostAction::Remove),
                        Ok(n) => received.extend_from_slice(&chunk[..n]),
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            return Ok(PostAction::Continue);
                        }
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(_) => return Ok(PostAction::Remove),
                    }
                }
            });
        if let Err(e) = registered {
            tracing::warn!("annotations: failed to register the paste reader: {e}");
        }
    }
}
