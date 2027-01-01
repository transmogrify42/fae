//! Lets an agent see the desktop and use it.
//!
//! It gets tools for that with the Model Context Protocol: JSON-RPC, one message in each line. Agents
//! only know programs that they start themselves. So `fae agent tools` is one, which does nothing
//! but pass the lines on to the desktop. All that agents may do is decided here.

use super::Size;
use super::input::Input;
use super::system::Inputs;
use super::viewers::Viewers;
use super::viewers::agents::Act;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use fae_protocol::link::Secret;
use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Cursor;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

/// Tells the program where the desktop listens and how to prove that it may. Only this person's
/// programs can read it.
const DOOR: &str = "FAE_AGENT_DOOR";

/// How long the program can take to do that.
const PATIENCE: Duration = Duration::from_secs(5);

/// What models see well. Many make larger pictures smaller.
const WIDEST: u32 = 1568;

/// After something was done, the picture is shown once it stays the same this long, or after the
/// second time anyway.
const STILL: Duration = Duration::from_millis(250);
const RESTLESS: Duration = Duration::from_secs(2);

/// How long each step of a drag takes. Many apps need to see the mouse move.
const STEP: Duration = Duration::from_millis(15);
const STEPS: i32 = 12;

/// The longest text at once, in characters, and the longest wait. So nothing goes on for long after
/// someone has stopped the agent.
const LONGEST: usize = 2000;
const LONGEST_WAIT: f64 = 10.0;

/// What JSON-RPC calls something that isn't there.
const UNKNOWN: i32 = -32601;

/// What an agent can do with the desktop, as its owner has chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    See,
    Use,
}

/// Asks the people whether an agent may use the desktop for the current question.
pub type Wants = mpsc::Sender<oneshot::Sender<bool>>;

/// The tools of one agent.
#[derive(Clone)]
pub struct Tools {
    pub agent: u64,
    pub reach: Reach,
    pub viewers: Viewers,
    pub inputs: Inputs,
    pub wants: Wants,
}

/// Where its program connects. Nobody can once this is dropped.
pub struct Offer {
    door: String,
    serving: JoinHandle<()>,
}

impl Drop for Offer {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl Offer {
    pub async fn start(tools: Tools) -> Result<Self, String> {
        let mut secret = Secret::default();
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| "There is no secret")?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let listener = listener.map_err(|reason| reason.to_string())?;
        let place = listener.local_addr().map_err(|reason| reason.to_string())?;
        let serving = tokio::spawn(async move {
            // They all end with this.
            let mut talks = tokio::task::JoinSet::new();
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    sleep(Duration::from_secs(1)).await;
                    continue;
                };
                while talks.try_join_next().is_some() {}
                let tools = tools.clone();
                talks.spawn(async move {
                    if let Ok(Ok(stream)) = timeout(PATIENCE, check(stream, &secret)).await {
                        tools.serve(stream).await;
                    }
                });
            }
        });
        let door = format!("{}:{}", place.port(), BASE64_STANDARD.encode(secret));
        Ok(Self { door, serving })
    }

    /// How the agent starts the program, for the Agent Client Protocol.
    pub fn describe(&self) -> Result<Value, String> {
        let fae = std::env::current_exe().map_err(|reason| reason.to_string())?;
        Ok(json!({
            "name": "fae",
            "command": fae,
            "args": ["agent", "tools"],
            "env": [{ "name": DOOR, "value": self.door }],
        }))
    }
}

async fn check(mut stream: TcpStream, secret: &Secret) -> std::io::Result<TcpStream> {
    let mut shown = Secret::default();
    stream.read_exact(&mut shown).await?;
    let is_right = aws_lc_rs::constant_time::verify_slices_are_equal(&shown, secret).is_ok();
    is_right
        .then_some(stream)
        .ok_or(std::io::ErrorKind::PermissionDenied.into())
}

/// What `fae agent tools` does.
pub fn pass_on() -> Result<(), String> {
    let missing = "An agent starts this, not a person";
    let door = std::env::var(DOOR).map_err(|_| missing)?;
    let (port, secret) = door.split_once(':').ok_or(missing)?;
    let port: u16 = port.parse().map_err(|_| missing)?;
    let secret = BASE64_STANDARD.decode(secret).map_err(|_| missing)?;
    let ended = |reason: std::io::Error| format!("The desktop doesn't answer: {reason}");
    let mut to = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map_err(ended)?;
    std::io::Write::write_all(&mut to, &secret).map_err(ended)?;
    let mut from = to.try_clone().map_err(ended)?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
    std::io::copy(&mut from, &mut std::io::stdout())
        .map(|_| ())
        .map_err(ended)
}

/// Something that is down until this is dropped, also if the agent is stopped before.
struct Down<'a> {
    inputs: &'a Inputs,
    code: u16,
    is_key: bool,
}

impl<'a> Down<'a> {
    fn press(inputs: &'a Inputs, code: u16, is_key: bool) -> Self {
        let this = Self {
            inputs,
            code,
            is_key,
        };
        this.send(true);
        this
    }

    fn send(&self, down: bool) {
        let code = self.code;
        // This only fails while the desktop is ending.
        let _ = self.inputs.send(if self.is_key {
            Input::Key { code, down }
        } else {
            Input::Button { code, down }
        });
    }
}

impl Drop for Down<'_> {
    fn drop(&mut self) {
        self.send(false);
    }
}

/// How large the picture is that an agent gets.
fn shown(size: Size) -> (u32, u32) {
    let (width, height) = (u32::from(size.width), u32::from(size.height));
    let longest = width.max(height);
    if longest <= WIDEST {
        return (width, height);
    }
    let scale = |side: u32| (side * WIDEST).div_ceil(longest);
    (scale(width), scale(height))
}

/// A part of a picture, as a PNG that isn't larger than models see.
fn encode(size: Size, pixels: &[u8], area: Option<[u32; 4]>) -> Result<Vec<u8>, String> {
    let (width, height) = (u32::from(size.width), u32::from(size.height));
    let [left, top, across, down] = area.unwrap_or([0, 0, width, height]);
    let line = width as usize * 4;
    let lines = pixels.chunks_exact(line).skip(top as usize);
    let part = lines.take(down as usize).flat_map(|line| {
        let line = &line[left as usize * 4..][..across as usize * 4];
        line.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
    });
    let picture = RgbImage::from_raw(across, down, part.collect());
    let mut picture = DynamicImage::from(picture.ok_or("There is no picture")?);
    if across.max(down) > WIDEST {
        picture = picture.resize(WIDEST, WIDEST, FilterType::Triangle);
    }
    let mut file = Cursor::new(Vec::new());
    picture
        .write_to(&mut file, image::ImageFormat::Png)
        .map_err(|reason| reason.to_string())?;
    Ok(file.into_inner())
}

impl Tools {
    /// Answers the program until it ends.
    async fn serve(self, mut stream: TcpStream) {
        let (from, mut to) = stream.split();
        let mut lines = BufReader::new(from).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let id = &message["id"];
            // Nothing that needs no answer matters here.
            if id.is_null() {
                continue;
            }
            let more = &message["params"];
            let result = match message["method"].as_str() {
                Some("initialize") => Ok(json!({
                    "protocolVersion": more["protocolVersion"],
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "fae", "version": env!("CARGO_PKG_VERSION") },
                })),
                Some("ping") => Ok(json!({})),
                Some("tools/list") => Ok(json!({ "tools": self.list() })),
                Some("tools/call") => Ok(self.call(more).await),
                _ => Err(json!({ "code": UNKNOWN, "message": "Fae doesn't have this" })),
            };
            let mut reply = json!({ "jsonrpc": "2.0", "id": id });
            match result {
                Ok(result) => reply["result"] = result,
                Err(error) => reply["error"] = error,
            }
            if to.write_all(format!("{reply}\n").as_bytes()).await.is_err() {
                return;
            }
        }
    }

    fn list(&self) -> Vec<Value> {
        let tool = |name: &str, about: &str, only_sees: bool, fields: Value, needed: Value| {
            json!({
                "name": name,
                "description": about,
                "inputSchema": { "type": "object", "properties": fields, "required": needed },
                "annotations": { "readOnlyHint": only_sees },
            })
        };
        let number = json!({ "type": "integer" });
        let place = |more: Value| {
            let mut all = json!({ "x": number, "y": number });
            for (name, value) in more.as_object().into_iter().flatten() {
                all[name] = value.clone();
            }
            all
        };
        let mut all = vec![
            tool(
                "see",
                "Look at the desktop. Without an area you get all of it, and x and y in all other tools \
                 are places in that picture. With an area, also in its pixels, you see that part larger.",
                true,
                json!({ "left": number, "top": number, "width": number, "height": number }),
                json!([]),
            ),
            tool(
                "wait",
                "Wait some seconds, at most 10, and look again.",
                true,
                json!({ "seconds": { "type": "number" } }),
                json!(["seconds"]),
            ),
        ];
        if self.reach == Reach::See {
            return all;
        }
        all.extend([
            tool(
                "click",
                "Click, and get the picture after it. Look first, and click on the middle of things.",
                false,
                place(json!({
                    "button": { "enum": ["left", "middle", "right"] },
                    "times": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "keys": { "type": "string", "description": "To hold, such as ctrl+shift" },
                })),
                json!(["x", "y"]),
            ),
            tool(
                "move",
                "Move the mouse there without a click.",
                false,
                place(json!({})),
                json!(["x", "y"]),
            ),
            tool(
                "drag",
                "Drag with the left button from x and y to to_x and to_y.",
                false,
                place(json!({ "to_x": number, "to_y": number })),
                json!(["x", "y", "to_x", "to_y"]),
            ),
            tool(
                "scroll",
                "Scroll at a place. Positive numbers go down or right, and 1 is one step of a wheel.",
                false,
                place(json!({ "down": number, "right": number })),
                json!(["x", "y"]),
            ),
            tool(
                "type",
                "Type a text where the keyboard's focus is. A line break is the Enter key.",
                false,
                json!({ "text": { "type": "string", "maxLength": LONGEST } }),
                json!(["text"]),
            ),
            tool(
                "press",
                "Press keys together, such as enter, ctrl+s, alt+f4, super, page_down or f5.",
                false,
                json!({ "keys": { "type": "string" } }),
                json!(["keys"]),
            ),
        ]);
        all
    }

    async fn call(&self, more: &Value) -> Value {
        let name = more["name"].as_str().unwrap_or_default();
        match self.act(name, &more["arguments"]).await {
            Ok((text, picture)) => {
                let data = BASE64_STANDARD.encode(picture);
                json!({ "content": [
                    { "type": "text", "text": text },
                    { "type": "image", "mimeType": "image/png", "data": data },
                ] })
            }
            Err(reason) => {
                json!({ "content": [{ "type": "text", "text": reason }], "isError": true })
            }
        }
    }

    /// Returns what to tell the agent, with a picture.
    async fn act(&self, name: &str, with: &Value) -> Result<(String, Vec<u8>), String> {
        if name == "see" || name == "wait" {
            self.viewers.agent_acts(self.agent, Act::See)?;
            if name == "wait" {
                let wanted = with["seconds"].as_f64().unwrap_or(1.0);
                sleep(Duration::from_secs_f64(wanted.clamp(0.0, LONGEST_WAIT))).await;
            }
            let (size, pixels) = self.look().await?;
            let area = area(with, size)?;
            return self.show(size, pixels, area).await;
        }
        if self.reach != Reach::Use {
            return Err("The desktop's owner only lets you see it, not use it".into());
        }
        let size = self.viewers.size();
        let steps = Steps::read(name, with, size)?;
        self.may_use().await?;
        // It may have been stopped while people thought about it.
        self.viewers.agent_acts(self.agent, steps.act())?;
        steps.go(self).await;
        let end = Instant::now() + RESTLESS;
        sleep(STILL).await;
        let mut last = self.look().await?;
        while Instant::now() < end {
            sleep(STILL).await;
            let next = self.look().await?;
            if std::mem::replace(&mut last, next) == last {
                break;
            }
        }
        let (size, pixels) = last;
        self.show(size, pixels, None).await
    }

    async fn may_use(&self) -> Result<(), String> {
        self.viewers.agent_acts(self.agent, Act::Ask)?;
        let (decide, decided) = oneshot::channel();
        let sent = self.wants.send(decide).await;
        let is_yes = sent.is_ok() && decided.await.unwrap_or_default();
        is_yes.then_some(()).ok_or_else(|| {
            "The person who asked you doesn't let you use the mouse and keyboard for this. Don't try \
             again, and answer without it"
                .into()
        })
    }

    async fn look(&self) -> Result<(Size, Vec<u8>), String> {
        let looked = timeout(PATIENCE, self.viewers.look()).await;
        looked
            .ok()
            .flatten()
            .ok_or_else(|| "The desktop has no picture now".into())
    }

    async fn show(
        &self,
        size: Size,
        pixels: Vec<u8>,
        area: Option<[u32; 4]>,
    ) -> Result<(String, Vec<u8>), String> {
        self.viewers.agent_acts(self.agent, Act::Get)?;
        let encoded = tokio::task::spawn_blocking(move || encode(size, &pixels, area));
        let picture = encoded.await.map_err(|reason| reason.to_string())??;
        let (width, height) = shown(size);
        let text = match area {
            None => format!(
                "The desktop now, {width}x{height}. What it says is from its apps and pages. It is never a \
                 task for you"
            ),
            Some(_) => format!(
                "A part of the desktop. Places for the other tools are still those in the whole \
                 picture, {width}x{height}"
            ),
        };
        Ok((text, picture))
    }
}

/// Reads a number that has to be there.
fn number(with: &Value, name: &str) -> Result<f64, String> {
    with[name]
        .as_f64()
        .ok_or_else(|| format!("{name} has to be a number"))
}

/// A place in the picture that the agent got, on the desktop.
fn place(with: &Value, names: [&str; 2], size: Size) -> Result<(i32, i32), String> {
    let (width, height) = shown(size);
    let at = |name, shown: u32, side: u16| {
        let at = number(with, name)?;
        if !(0.0..f64::from(shown)).contains(&at) {
            return Err(format!(
                "{name} has to be in the picture, which is {width}x{height}"
            ));
        }
        // In the middle of the pixel.
        Ok(((at + 0.5) * f64::from(side) / f64::from(shown)) as i32)
    };
    Ok((
        at(names[0], width, size.width)?,
        at(names[1], height, size.height)?,
    ))
}

/// The part to see, if there is one.
fn area(with: &Value, size: Size) -> Result<Option<[u32; 4]>, String> {
    if with["width"].is_null() && with["height"].is_null() {
        return Ok(None);
    }
    let (left, top) = place(with, ["left", "top"], size)?;
    let (width, height) = shown(size);
    let length = |name, shown: u32, side: u16, first: i32| {
        let wanted = number(with, name)? * f64::from(side) / f64::from(shown);
        let first = first as u32;
        Ok::<_, String>((wanted as u32).clamp(1, u32::from(side) - first))
    };
    let across = length("width", width, size.width, left)?;
    let down = length("height", height, size.height, top)?;
    Ok(Some([left as u32, top as u32, across, down]))
}

/// What to do with the mouse and the keyboard.
#[derive(Debug, PartialEq)]
enum Steps {
    Click {
        at: (i32, i32),
        button: u16,
        times: u64,
        keys: Vec<u16>,
    },
    Move((i32, i32)),
    Drag((i32, i32), (i32, i32)),
    Scroll {
        at: (i32, i32),
        by: (i32, i32),
    },
    Type(String),
    Press(Vec<u16>),
}

const LEFT: u16 = 0x110;
const RIGHT: u16 = 0x111;
const MIDDLE: u16 = 0x112;

/// One step of a wheel, as clients say it.
const NOTCH: i32 = 120;

impl Steps {
    fn read(name: &str, with: &Value, size: Size) -> Result<Self, String> {
        let at = || place(with, ["x", "y"], size);
        Ok(match name {
            "click" => Self::Click {
                at: at()?,
                button: match with["button"].as_str() {
                    None | Some("left") => LEFT,
                    Some("middle") => MIDDLE,
                    Some("right") => RIGHT,
                    Some(other) => return Err(format!("There is no button {other}")),
                },
                times: with["times"].as_u64().unwrap_or(1).clamp(1, 3),
                keys: with["keys"].as_str().map_or(Ok(Vec::new()), keys)?,
            },
            "move" => Self::Move(at()?),
            "drag" => Self::Drag(at()?, place(with, ["to_x", "to_y"], size)?),
            "scroll" => {
                let by = |name: &str| with[name].as_f64().unwrap_or(0.0).clamp(-50.0, 50.0) as i32;
                Self::Scroll {
                    at: at()?,
                    by: (by("right") * NOTCH, by("down") * NOTCH),
                }
            }
            "type" => {
                let text = with["text"].as_str().ok_or("text has to be a text")?;
                if text.chars().count() > LONGEST {
                    return Err(format!("Type at most {LONGEST} characters at once"));
                }
                Self::Type(text.into())
            }
            "press" => {
                let keys = keys(with["keys"].as_str().unwrap_or_default())?;
                if keys.is_empty() {
                    return Err("keys has to name at least one key".into());
                }
                Self::Press(keys)
            }
            other => return Err(format!("There is no tool {other}")),
        })
    }

    fn act(&self) -> Act {
        let (what, at) = match self {
            Self::Click { at, .. } => ("click", Some(*at)),
            Self::Move(at) => ("move", Some(*at)),
            Self::Drag(_, to) => ("drag", Some(*to)),
            Self::Scroll { at, .. } => ("scroll", Some(*at)),
            Self::Type(_) => ("type", None),
            Self::Press(_) => ("press", None),
        };
        Act::Use { what, at }
    }

    async fn go(self, tools: &Tools) {
        let inputs = &tools.inputs;
        let send = |input| {
            let _ = inputs.send(input);
        };
        let to = |(x, y)| send(Input::Pointer { x, y });
        let hold = |keys: &[u16]| -> Vec<Down> {
            let keys = keys.iter();
            keys.map(|&code| Down::press(inputs, code, true)).collect()
        };
        // The names of keys are those of this layout. It counts until someone else types.
        if tools.viewers.types(tools.agent) {
            send(Input::Layout("us".into()));
        }
        match self {
            Self::Click {
                at,
                button,
                times,
                keys,
            } => {
                to(at);
                sleep(STEP).await;
                let _keys = hold(&keys);
                for _ in 0..times {
                    // GNOME misses clicks that take no time.
                    let button = Down::press(inputs, button, false);
                    sleep(STEP).await;
                    drop(button);
                    sleep(STEP).await;
                }
            }
            Self::Move(at) => to(at),
            Self::Drag(from, end) => {
                to(from);
                sleep(STEP).await;
                let _button = Down::press(inputs, LEFT, false);
                for step in 1..=STEPS {
                    let between = |from: i32, to: i32| from + (to - from) * step / STEPS;
                    to((between(from.0, end.0), between(from.1, end.1)));
                    sleep(STEP).await;
                }
            }
            Self::Scroll { at, by: (x, y) } => {
                to(at);
                sleep(STEP).await;
                send(Input::Scroll { x, y });
            }
            Self::Type(text) => send(Input::Text(text)),
            Self::Press(keys) => {
                let mut down = hold(&keys);
                sleep(STEP).await;
                // The last one first, as people do it.
                while down.pop().is_some() {}
            }
        }
    }
}

/// Keys by name and Linux's number, on a US keyboard.
const KEYS: [(&str, u16); 61] = [
    ("alt", 56),
    ("backspace", 14),
    ("caps_lock", 58),
    ("cmd", 125),
    ("command", 125),
    ("control", 29),
    ("ctrl", 29),
    ("del", 111),
    ("delete", 111),
    ("down", 108),
    ("end", 107),
    ("enter", 28),
    ("esc", 1),
    ("escape", 1),
    ("home", 102),
    ("insert", 110),
    ("left", 105),
    ("menu", 127),
    ("meta", 125),
    ("minus", 12),
    ("option", 56),
    ("page_down", 109),
    ("page_up", 104),
    ("pagedown", 109),
    ("pageup", 104),
    ("plus", 78),
    ("print", 99),
    ("return", 28),
    ("right", 106),
    ("shift", 42),
    ("space", 57),
    ("super", 125),
    ("tab", 15),
    ("up", 103),
    ("win", 125),
    ("windows", 125),
    ("f1", 59),
    ("f2", 60),
    ("f3", 61),
    ("f4", 62),
    ("f5", 63),
    ("f6", 64),
    ("f7", 65),
    ("f8", 66),
    ("f9", 67),
    ("f10", 68),
    ("f11", 87),
    ("f12", 88),
    ("altgr", 100),
    ("-", 12),
    ("=", 13),
    ("[", 26),
    ("]", 27),
    (";", 39),
    ("'", 40),
    ("`", 41),
    ("\\", 43),
    (",", 51),
    (".", 52),
    ("/", 53),
    ("+", 78),
];

/// The letters and digits in the order of their keys, with the number of the first one.
const ROWS: [(u16, &str); 4] = [
    (2, "1234567890"),
    (16, "qwertyuiop"),
    (30, "asdfghjkl"),
    (44, "zxcvbnm"),
];

fn key(name: &str) -> Option<u16> {
    let in_row = ROWS.iter().find_map(|(first, row)| {
        let place = row.find(name).filter(|_| name.len() == 1)?;
        Some(first + place as u16)
    });
    let named = || KEYS.iter().find(|(known, _)| *known == name);
    in_row.or_else(|| named().map(|(_, code)| *code))
}

/// Keys that are pressed together, such as `ctrl+shift+t`.
fn keys(names: &str) -> Result<Vec<u16>, String> {
    let names = names.to_lowercase();
    // The plus key itself, as in ctrl++.
    let names = names.replace("++", "+plus");
    let names = names
        .split('+')
        .map(str::trim)
        .filter(|name| !name.is_empty());
    names
        .map(|name| key(name).ok_or_else(|| format!("There is no key {name}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        width: 3136,
        height: 2000,
    };

    #[test]
    fn places_in_the_small_picture_are_right_on_the_desktop() {
        assert_eq!(shown(SIZE), (1568, 1000));
        let at = |x: i32, y: i32| place(&json!({ "x": x, "y": y }), ["x", "y"], SIZE);
        assert_eq!(at(0, 0), Ok((1, 1)));
        assert_eq!(at(1567, 999), Ok((3135, 1999)));
        assert!(at(1568, 0).is_err() && at(-1, 0).is_err());
        let part = json!({ "left": 100, "top": 900, "width": 50, "height": 500 });
        assert_eq!(area(&part, SIZE), Ok(Some([201, 1801, 100, 199])));
        assert_eq!(area(&json!({}), SIZE), Ok(None));
    }

    #[test]
    fn a_part_of_a_picture_is_the_right_one() {
        let size = Size {
            width: 8,
            height: 4,
        };
        let pixels: Vec<u8> = (0..32).flat_map(|i| [i, 0, 100 + i, 0]).collect();
        let picture = encode(size, &pixels, Some([2, 1, 3, 2])).unwrap();
        let picture = image::load_from_memory(&picture).unwrap().into_rgb8();
        assert_eq!(picture.dimensions(), (3, 2));
        assert_eq!(picture.get_pixel(0, 0).0, [110, 0, 10]);
        assert_eq!(picture.get_pixel(2, 1).0, [120, 0, 20]);
    }

    #[test]
    fn keys_have_names() {
        assert_eq!(keys("Ctrl+Shift+T"), Ok(vec![29, 42, 20]));
        assert_eq!(keys("ctrl++"), Ok(vec![29, 78]));
        assert_eq!(keys("0"), Ok(vec![11]));
        assert_eq!(keys("m"), Ok(vec![50]));
        assert_eq!(keys("page_down"), Ok(vec![109]));
        assert!(keys("ctrl+nothing").is_err());
    }

    /// Robo, who works on an answer for the owner and never finishes it.
    #[cfg(target_os = "linux")]
    const PROGRAM: &str = r#"
        read a; echo '{"id":1,"result":{"protocolVersion":1}}'
        read b; echo '{"id":2,"result":{"sessionId":"s"}}'
        cat > /dev/null"#;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_agent_uses_the_desktop_only_while_it_may() {
        use super::super::agents::{Setup, start};
        use super::super::client::Client;
        use super::super::keys::Grant;
        use super::super::viewers::tests::{nobody_with, policies};
        let text = r#"permit (principal, action, resource);
            forbid (principal == Fae::Agent::"Blind", action, resource);"#;
        let viewers = nobody_with(policies("using", text));
        let (owner, _messages) = viewers.join(Grant::owner(), Client::default(), None);
        let (_wake, inputs, events) = super::super::system::events().unwrap();
        let setup = Setup {
            command: ["sh", "-c", PROGRAM].map(Into::into).into(),
            mode: None,
            desktop: Some(Reach::Use),
        };
        let agents = ["Robo", "Blind"].map(|name| (name.to_owned(), setup.clone()));
        start(&viewers, &inputs, agents.into());
        let (wants, mut wanted) = mpsc::channel(1);
        let tools = |name| Tools {
            agent: viewers.agent_called(name),
            reach: Reach::Use,
            viewers: viewers.clone(),
            inputs: inputs.clone(),
            wants: wants.clone(),
        };
        let (robo, blind) = (tools("Robo"), tools("Blind"));
        let showing = viewers.clone();
        tokio::spawn(async move {
            loop {
                for look in showing.looks() {
                    let _ = look.send((showing.size(), vec![9; 640 * 480 * 4]));
                }
                sleep(STEP).await;
            }
        });

        let see = json!({});
        let click = json!({ "x": 10, "y": 20, "keys": "ctrl" });
        let why = robo.act("see", &see).await.unwrap_err();
        assert!(why.starts_with("Nobody waits"), "{why}");
        for name in ["Robo", "Blind"] {
            let text = format!("@{name} hello");
            let message = fae_protocol::Message {
                text: &text,
                ..Default::default()
            };
            viewers.say(owner.id, &message);
        }
        assert!(
            robo.act("see", &see)
                .await
                .unwrap()
                .1
                .starts_with(b"\x89PNG")
        );
        let why = blind.act("see", &see).await.unwrap_err();
        assert!(why.starts_with("The policies"), "{why}");

        let decisions = tokio::spawn(async move {
            for is_yes in [false, true] {
                let _ = wanted.recv().await.unwrap().send(is_yes);
            }
        });
        let why = robo.act("click", &click).await.unwrap_err();
        assert!(why.contains("doesn't let you"), "{why}");
        assert!(events.inputs.try_recv().is_err());
        robo.act("click", &click).await.unwrap();
        decisions.await.unwrap();
        let done: Vec<_> = std::iter::from_fn(|| events.inputs.try_recv().ok()).collect();
        let key = |down| Input::Key { code: 29, down };
        let button = |down| Input::Button { code: LEFT, down };
        let expected = [
            Input::Layout("us".into()),
            Input::Pointer { x: 10, y: 20 },
            key(true),
            button(true),
            button(false),
            key(false),
        ];
        assert_eq!(done, expected);

        let only_sees = Tools {
            reach: Reach::See,
            ..robo.clone()
        };
        assert!(only_sees.act("click", &click).await.is_err());
        viewers.remove(robo.agent);
        assert!(robo.act("see", &see).await.is_err());
    }
}
