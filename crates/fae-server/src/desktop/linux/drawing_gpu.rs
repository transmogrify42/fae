//! Asks a Wayland desktop which GPU it draws on.

use smithay::backend::drm::{DrmNode, NodeType};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Duration;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{
    self as feedback, ZwpLinuxDmabufFeedbackV1 as Feedback,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 as Dmabufs;

/// Where the desktop has said which one it is.
#[derive(Default)]
struct Answer(Option<u64>);

/// How long the desktop can take to answer. If it hangs, Fae must not.
const PATIENCE: Duration = Duration::from_secs(10);

/// Its file in /dev/dri. None if the desktop draws on the CPU, or doesn't say.
pub fn find(socket: &Path) -> Option<PathBuf> {
    let socket = socket.to_owned();
    let (send, answer) = channel();
    // The library can't stop waiting by itself.
    std::thread::spawn(move || send.send(ask(&socket)));
    answer.recv_timeout(PATIENCE).unwrap_or_else(|_| {
        log!("The desktop doesn't say which GPU it draws on");
        None
    })
}

fn ask(socket: &Path) -> Option<PathBuf> {
    let connection = Connection::from_socket(UnixStream::connect(socket).ok()?).ok()?;
    let (globals, mut queue) = registry_queue_init::<Answer>(&connection).ok()?;
    // Before version 4, nobody can ask.
    let dmabufs: Dmabufs = globals.bind(&queue.handle(), 4..=4, ()).ok()?;
    dmabufs.get_default_feedback(&queue.handle(), ());
    let mut answer = Answer::default();
    queue.roundtrip(&mut answer).ok()?;
    let node = DrmNode::from_dev_id(answer.0?).ok()?;
    node.dev_path_with_type(NodeType::Render)
}

impl Dispatch<Feedback, ()> for Answer {
    fn event(
        answer: &mut Self,
        _: &Feedback,
        event: feedback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let feedback::Event::MainDevice { device } = event {
            answer.0 = device.try_into().ok().map(u64::from_ne_bytes);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Answer {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Answer: ignore Dmabufs);
