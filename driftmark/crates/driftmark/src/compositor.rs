use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;
use std::time::Duration;

use driftmark_core::model::Rect;
use driftmark_core::protocol::{Event, Request, Response};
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
    pub is_dialog: bool,
}

impl WindowInfo {
    pub fn rect(&self) -> Rect {
        let ([x, y], [w, h]) = (self.position, self.size);
        Rect::new((x - w / 2) as f64, (-y - h / 2) as f64, w as f64, h as f64)
    }

    pub fn tiles(&self) -> bool {
        !self.is_widget && !self.suspended && !self.is_dialog
    }
}

#[derive(Deserialize)]
struct Parked {
    id: u64,
}

#[derive(Deserialize)]
struct OutputInfo {
    name: String,
    #[serde(default)]
    active: bool,
}

#[derive(Deserialize)]
pub struct StateInfo {
    pub windows: Vec<WindowInfo>,
    #[serde(default)]
    pub camera: [f64; 2],
    #[serde(default)]
    pub zoom: f64,
    #[serde(default)]
    fullscreen: Vec<Parked>,
    #[serde(default)]
    pinned: Vec<Parked>,
    #[serde(default)]
    outputs: Vec<OutputInfo>,
}

impl StateInfo {
    pub fn active_output(&self) -> Option<String> {
        self.outputs
            .iter()
            .find(|output| output.active)
            .map(|output| output.name.clone())
    }

    pub fn parked(&self) -> Vec<u64> {
        self.fullscreen
            .iter()
            .chain(&self.pinned)
            .map(|window| window.id)
            .collect()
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
                "this driftwm has no annotation support; driftmark needs the driftwm fork".into(),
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
        let writer = connect()?;
        writer
            .set_read_timeout(Some(REPLY_TIMEOUT))
            .map_err(|e| e.to_string())?;
        let reader = BufReader::new(writer.try_clone().map_err(|e| e.to_string())?);
        Ok(Self { writer, reader })
    }

    pub fn driftwm(&mut self, request: &Value) -> Result<Value, String> {
        exchange(&mut self.writer, &mut self.reader, &request.to_string())
    }

    pub fn request(&mut self, request: &Request) -> Result<Response, String> {
        let line =
            serde_json::to_string(&Outgoing::Annotate(request)).map_err(|e| e.to_string())?;
        let ok = exchange(&mut self.writer, &mut self.reader, &line)?;
        let response = ok
            .get("Annotations")
            .cloned()
            .ok_or_else(|| "bad reply from driftwm".to_string())?;
        serde_json::from_value(response).map_err(|e| format!("bad reply from driftwm: {e}"))
    }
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
    let line = serde_json::to_string(&Outgoing::Annotate(&Request::Subscribe))
        .map_err(|e| e.to_string())?;
    subscribe(&line, tx)
}

pub fn subscribe_windows(tx: Sender<Msg>) -> Result<(), String> {
    subscribe("\"Subscribe\"", tx)
}
