use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;
use std::time::Duration;

use driftly_core::model::Rect;
use driftly_core::protocol::{Event, Request, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::daemon::Msg;

const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize)]
enum Outgoing<'a> {
    Annotate(&'a Request),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WindowInfo {
    pub id: u64,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub position: [i64; 2],
    #[serde(default)]
    pub size: [i64; 2],
    #[serde(default)]
    pub is_focused: bool,
    #[serde(default)]
    pub is_widget: bool,
    #[serde(default)]
    pub suspended: bool,
    #[serde(default)]
    pub pid: Option<u32>,
}

impl WindowInfo {
    pub fn rect(&self) -> Rect {
        let ([x, y], [w, h]) = (self.position, self.size);
        Rect::new((x - w / 2) as f64, (-y - h / 2) as f64, w as f64, h as f64)
    }
}

#[derive(Deserialize)]
struct Parked {
    id: u64,
    #[serde(default)]
    pid: Option<u32>,
}

#[derive(Deserialize)]
pub struct StateInfo {
    pub windows: Vec<WindowInfo>,
    #[serde(default)]
    fullscreen: Vec<Parked>,
    #[serde(default)]
    pinned: Vec<Parked>,
}

impl StateInfo {
    pub fn pid_of(&self, id: u64) -> Option<u32> {
        self.windows
            .iter()
            .filter(|window| window.id == id)
            .map(|window| window.pid)
            .chain(
                self.fullscreen
                    .iter()
                    .chain(&self.pinned)
                    .filter(|window| window.id == id)
                    .map(|window| window.pid),
            )
            .find_map(|pid| pid)
    }
}

#[derive(Deserialize)]
enum Pushed {
    Annotation(Event),
    State(StateInfo),
}

pub struct Compositor {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
}

fn connect() -> Result<UnixStream, String> {
    let path = crate::paths::compositor_socket()?;
    UnixStream::connect(&path)
        .map_err(|e| format!("cannot reach driftwm at {}: {e}", path.display()))
}

fn exchange(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    line: &str,
) -> Result<Value, String> {
    writer
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("driftwm stopped answering: {e}"))?;
    let mut reply = String::new();
    match reader.read_line(&mut reply) {
        Ok(0) => return Err("driftwm closed the connection".into()),
        Ok(_) => {}
        Err(e) => return Err(format!("driftwm stopped answering: {e}")),
    }
    let value: Value =
        serde_json::from_str(&reply).map_err(|e| format!("bad reply from driftwm: {e}"))?;
    if let Some(error) = value.get("Err").and_then(Value::as_str) {
        if error.contains("unknown variant") {
            return Err(
                "this driftwm has no annotation support; driftly needs the driftwm fork".into(),
            );
        }
        return Err(error.to_string());
    }
    value
        .get("Ok")
        .cloned()
        .ok_or_else(|| "bad reply from driftwm".to_string())
}

impl Compositor {
    pub fn connect() -> Result<Self, String> {
        Self::over(connect()?)
    }

    pub fn over(writer: UnixStream) -> Result<Self, String> {
        writer
            .set_read_timeout(Some(REPLY_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let reader = BufReader::new(writer.try_clone().map_err(|e| e.to_string())?);
        Ok(Self { writer, reader })
    }

    pub fn state(&mut self) -> Result<StateInfo, String> {
        let state = self.driftwm(&serde_json::json!("State"))?;
        serde_json::from_value(state["State"].clone())
            .map_err(|e| format!("bad reply from driftwm: {e}"))
    }

    pub fn focused(&mut self) -> Result<Option<u64>, String> {
        let reply = self.driftwm(&serde_json::json!({ "Focus": null }))?;
        Ok(reply["Focused"]["id"].as_u64())
    }

    pub fn pid(&self) -> Result<u32, String> {
        let mut credentials = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let result = unsafe {
            libc::getsockopt(
                std::os::fd::AsRawFd::as_raw_fd(&self.writer),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut credentials).cast(),
                &mut length,
            )
        };
        if result != 0 {
            return Err(format!(
                "cannot ask the driftwm socket for its pid: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(credentials.pid as u32)
    }

    pub fn driftwm(&mut self, request: &Value) -> Result<Value, String> {
        exchange(&mut self.writer, &mut self.reader, &request.to_string())
    }

    pub fn request(&mut self, request: &Request) -> Result<Response, String> {
        let ok = exchange(&mut self.writer, &mut self.reader, &encode(request)?)?;
        let response = ok
            .get("Annotations")
            .cloned()
            .ok_or_else(|| "bad reply from driftwm".to_string())?;
        serde_json::from_value(response).map_err(|e| format!("bad reply from driftwm: {e}"))
    }
}

pub fn encode(request: &Request) -> Result<String, String> {
    serde_json::to_string(&Outgoing::Annotate(request)).map_err(|e| e.to_string())
}

fn subscribe(line: &str, tx: Sender<Msg>) -> Result<(), String> {
    let mut writer = connect()?;
    let mut reader = BufReader::new(writer.try_clone().map_err(|e| e.to_string())?);
    writer
        .set_read_timeout(Some(REPLY_TIMEOUT))
        .map_err(|e| e.to_string())?;
    exchange(&mut writer, &mut reader, line)?;
    writer.set_read_timeout(None).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _keep_open = writer;
        let mut text = String::new();
        loop {
            text.clear();
            let message = match reader.read_line(&mut text) {
                Ok(0) => Msg::CompositorGone("driftwm closed the connection".into()),
                Err(e) => Msg::CompositorGone(format!("lost driftwm: {e}")),
                Ok(_) => match serde_json::from_str::<Pushed>(&text) {
                    Ok(Pushed::Annotation(event)) => Msg::Event(event),
                    Ok(Pushed::State(state)) => Msg::Windows(state),
                    Err(_) => continue,
                },
            };
            let gone = matches!(message, Msg::CompositorGone(_));
            if tx.send(message).is_err() || gone {
                return;
            }
        }
    });
    Ok(())
}

pub fn subscribe_events(tx: Sender<Msg>) -> Result<(), String> {
    subscribe(&encode(&Request::Subscribe)?, tx)
}

pub fn subscribe_windows(tx: Sender<Msg>) -> Result<(), String> {
    subscribe("\"Subscribe\"", tx)
}

#[cfg(test)]
pub mod fake {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use driftly_core::model::{Anchor, Id, Item, Rect, Shape};
    use driftly_core::protocol::{Carried, MAX_REQUEST, Pick, Request, Resolved, Response, Typed};
    use driftly_core::tiling;
    use serde_json::{Value, json};

    use super::Compositor;

    #[derive(Default)]
    pub struct Held {
        pub revision: u64,
        pub items: Vec<Item>,
        pub heard: Vec<&'static str>,
        pub put: Vec<Id>,
        pub typing: Option<Typed>,
        pub asked: Vec<Value>,
        pub mode: Option<String>,
        pub unknown_key: Option<String>,
        pub keys: Vec<String>,
        pub picks: Vec<Pick>,
        pub carried: Vec<Carried>,
        pub pointer: [f64; 2],
        pub clipboard: bool,
        pub notices: Vec<(String, Option<u32>)>,
    }

    impl Held {
        fn answer(&mut self, request: Request) -> Result<Response, String> {
            match request {
                Request::Set { items } => {
                    self.heard.push("set");
                    self.items = items;
                }
                Request::Patch { base, patch } => {
                    self.heard.push("patch");
                    if base != self.revision {
                        return Err("stale".into());
                    }
                    self.put = patch.put.iter().map(|item| item.id).collect();
                    patch.apply(&mut self.items)?;
                }
                Request::Query => {
                    let items = self
                        .items
                        .iter()
                        .map(|item| resolved(item, &self.items))
                        .collect();
                    return Ok(Response::Items { items });
                }
                Request::Typing => {
                    return Ok(Response::Typing {
                        typing: self.typing.clone(),
                    });
                }
                Request::View => {
                    let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
                    return Ok(Response::View {
                        output: "fake".into(),
                        size: [screen.w, screen.h],
                        zoom: 1.0,
                        usable: screen,
                        area: screen,
                    });
                }
                Request::Notice { text, seconds } => {
                    self.heard.push("notice");
                    self.notices.push((text, seconds));
                    return Ok(Response::Done);
                }
                Request::Ui { keys, .. } => {
                    if let Some(bad) = keys
                        .iter()
                        .find(|key| self.unknown_key.as_ref() == Some(key))
                    {
                        return Err(format!("keys: unknown key '{bad}'"));
                    }
                    self.keys = keys;
                    return Ok(Response::Done);
                }
                Request::Mode { on, pen } => {
                    self.mode = on.then_some(pen);
                    return Ok(Response::Done);
                }
                Request::Pick { pick } => {
                    self.picks.push(pick);
                    return Ok(Response::Done);
                }
                Request::CancelPick => {
                    self.heard.push("cancel_pick");
                    return Ok(Response::Done);
                }
                Request::Pointer => {
                    return Ok(Response::Pointer {
                        at: self.pointer,
                        window: None,
                    });
                }
                Request::PasteText => {
                    self.heard.push("paste_text");
                    return match self.clipboard {
                        true => Ok(Response::Done),
                        false => Err("the clipboard holds no text".into()),
                    };
                }
                Request::Carry { carried } => {
                    self.heard.push("carry");
                    self.carried.push(carried);
                    return Ok(Response::Done);
                }
                Request::Grid { .. } => {
                    return Ok(Response::Gridded {
                        windows: Vec::new(),
                        columns: 1,
                    });
                }
                _ => return Ok(Response::Done),
            }
            self.revision += 1;
            Ok(Response::Revision {
                revision: self.revision,
            })
        }

        pub fn local(&mut self, id: Id, shape: Shape) -> u64 {
            let item = self.items.iter_mut().find(|item| item.id == id).unwrap();
            item.shape = shape;
            self.revision += 1;
            self.revision
        }
    }

    fn resolved(item: &Item, all: &[Item]) -> Resolved {
        let bounds = |item: &Item| match &item.shape {
            Shape::Note { at, .. } => Rect::new(at[0], at[1], 200.0, 100.0),
            shape => shape.bounds(),
        };
        let end = |anchor: &Anchor| match anchor {
            Anchor::Point(point) => Some(*point),
            Anchor::Item(id) => all
                .iter()
                .find(|other| other.id == *id)
                .map(|other| tiling::center(&bounds(other))),
            Anchor::Window(_) => None,
        };
        let ends = match &item.shape {
            Shape::Connector { from, to, .. } => end(from).zip(end(to)).map(|(a, b)| [a, b]),
            _ => None,
        };
        Resolved {
            id: item.id,
            origin: None,
            bounds: Some(bounds(item)),
            ends,
            selected: false,
        }
    }

    pub fn fake() -> (Compositor, Arc<Mutex<Held>>) {
        let (daemon, server) = UnixStream::pair().unwrap();
        let held = Arc::new(Mutex::new(Held::default()));
        let shared = held.clone();
        thread::spawn(move || {
            let mut writer = server.try_clone().unwrap();
            for line in BufReader::new(server).lines() {
                let Ok(line) = line else {
                    return;
                };
                if line.len() > MAX_REQUEST {
                    return;
                }
                let value: Value = serde_json::from_str(&line).unwrap();
                let mut held = shared.lock().unwrap();
                let reply = match value.get("Annotate") {
                    Some(request) => {
                        match held.answer(serde_json::from_value(request.clone()).unwrap()) {
                            Ok(response) => json!({ "Ok": { "Annotations": response } }),
                            Err(error) => json!({ "Err": error }),
                        }
                    }
                    None if value == json!("State") => {
                        json!({ "Ok": { "State": { "windows": [] } } })
                    }
                    None => {
                        held.asked.push(value.clone());
                        json!({ "Ok": value })
                    }
                };
                drop(held);
                if writer.write_all(format!("{reply}\n").as_bytes()).is_err() {
                    return;
                }
            }
        });
        (Compositor::over(daemon).unwrap(), held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pid_is_found_on_canvas_fullscreen_and_pinned_windows() {
        let state: StateInfo = serde_json::from_value(serde_json::json!({
            "windows": [{ "id": 1, "pid": 100 }, { "id": 2 }],
            "fullscreen": [{ "id": 3, "pid": 300 }],
            "pinned": [{ "id": 4, "pid": 400 }],
        }))
        .unwrap();
        assert_eq!(state.pid_of(1), Some(100));
        assert_eq!(state.pid_of(2), None);
        assert_eq!(state.pid_of(3), Some(300));
        assert_eq!(state.pid_of(4), Some(400));
        assert_eq!(state.pid_of(9), None);
    }
}
