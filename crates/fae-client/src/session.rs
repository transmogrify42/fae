//! A connection to a desktop: decodes what arrives, and sends what the person does.

use crate::av1::Av1;
use crate::capture;
use crate::channels::{Channels, ForChannel};
use crate::decoder::{self, Decoded, Gpu};
use crate::exact::{Exact, Row, SIDE};
use crate::kept;
use crate::sound::Lane;
use crate::wake::Sleeper;
use egui::ColorImage;
use fae_protocol::color::{Channel, Plane, blend, chosen, merge, soften};
use fae_protocol::link::Place;
use fae_protocol::{
    App, Caller, Code, Cursor, Direct, Fit, Format, MayCall, Monitor, Person, Picture, Quality,
    Received, Recording, Said, Shake, Shown, ToClient, ToServer, VERSION, receive, send,
};
use rusty_h264::{Decoder, YuvFrame};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::pending;
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinSet;

/// What happens in a session.
#[derive(Debug)]
pub enum Event {
    /// This also happens every time that the session comes back.
    Connected {
        title: String,
        width: u16,
        height: u16,
        /// Nobody connected can change that.
        size_stays: bool,
        /// Where the desktop was reached, if over the network.
        reached: Option<Place>,
    },
    /// For another device.
    Code(Code<'static>),
    Frame(Frame),
    Cursor(CursorImage),
    /// Everyone who is connected, whenever that changes.
    People(Vec<Person<'static>>),
    /// What the others point at and draw.
    Shown(Shown),
    /// What suits everyone's window.
    Fit(Fit),
    /// Whether this person may use the chat.
    MayChat(bool),
    /// Whether this person may use the whiteboard. All of it comes again after this.
    MayUseBoard(bool),
    Board(Shown),
    /// New messages in the chat, and those that have changed.
    Said(Vec<Said<'static>>),
    /// The numbers of those who are writing.
    Writing(Vec<u64>),
    /// Something about files, as `ToClient::Files` says it.
    Files(Received),
    /// Whether this person may hear the desktop.
    MayListen(bool),
    /// The app in the desktop that records. Empty if none does, or this person may not speak.
    WantMicrophone(String),
    /// The same for the camera, with the size that the app wants.
    WantCamera(String, (u16, u16)),
    /// Whether apps look for smart cards.
    WantCards(bool),
    CardCall(Received),
    /// Whether this person may offer their security keys.
    WantKeys(bool),
    KeyCall(Received),
    /// Whether this person may connect devices to the desktop.
    MayConnect(bool),
    /// A program in the desktop does something with a device.
    AtDevice(Received),
    /// The desktop has this picture of the camera.
    Filmed(u64),
    /// A game wants to shake a gamepad.
    Shake(Shake),
    /// 10 ms of its sound, or of the voices in the call.
    Sound(Lane, u64, Vec<u8>),
    /// What this person may do in the call.
    MayCall(MayCall),
    /// Everyone in the call, whenever that changes.
    Callers(Vec<Caller>),
    /// What someone's camera sees, for the call, as `ToClient::Face` says it, and then decoded.
    Face(Received),
    Seen(u64, ColorImage),
    /// The desktop has this picture for the call.
    FaceArrived(u64),
    /// Someone in the call needs a whole picture.
    WantFace,
    /// Something about the clipboard, as `ToClient::Copied` says it.
    Clipboard(Received),
    /// Something about the history of the clipboard, as `ToClient::Clippings` says it.
    Clippings(Received),
    /// Something this person tried isn't allowed, and why.
    Blocked(String),
    /// From the administrator.
    Announcement(String),
    /// With the server. None once it is over.
    Problem(Option<ServerProblem>),
    /// Whether the desktop is recorded now.
    Recording(Recording<'static>),
    /// Something about recordings, as `ToClient::Recordings` says it.
    Recordings(Received),
    /// How this person gets the picture, after `ToServer::AskForQuality`, and how long the network
    /// takes there and back, if that is known.
    Quality(Quality, Option<Duration>),
    /// Whether other programs may not capture the window. This comes before the first picture.
    BlockCapture(bool),
    /// Where the desktop's monitors are, from left to right, whenever that changes. After
    /// `Connected` there is only one until this comes.
    Monitors(Vec<Monitor>),
    /// The app that the desktop shows, if there is nothing else in it. `icon` is empty if it is
    /// still the same.
    App(App<'static>),
    /// The desktop can only be reached over SSH, which is slower when data gets lost.
    OnlySsh,
    /// The desktop's password, which `ToServer::Answer` tells. `Connected` comes after it.
    Asks(String),
    /// The computer doesn't answer, but it may wake up. This only happens once.
    Wakes,
    /// The connection is lost, and the session is trying to come back.
    Lost,
    /// The session is over, and why. Nothing follows this.
    Ended(String),
}

/// A picture of the desktop in BT.709 color with limited range. `color.rs` in the protocol says
/// how its parts belong together.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The same as in the last frame if it hasn't changed, like the other parts.
    pub average: Arc<Video>,
    /// The second video. None if there is only one.
    pub details: Option<Arc<Video>>,
    /// Where the second video is out of date, as `color::count` writes it.
    pub coarse: Arc<[u8]>,
    /// Original pixels for rows of blocks, which cover the others.
    pub exact: Vec<Option<Row>>,
    /// For each row of blocks. It looks the same in all pictures where it has the same number.
    pub versions: Arc<[u64]>,
    /// How much of the connection it took.
    pub bytes: usize,
    /// How long the CPU worked on the videos. None if a GPU decoded them.
    pub decoding: Option<Duration>,
}

/// What a video shows.
#[derive(Debug)]
pub enum Video {
    Here(Planes),
    OnGpu(Decoded),
}

impl Video {
    pub fn size(&self) -> (usize, usize) {
        match self {
            Self::Here(planes) => planes.size,
            Self::OnGpu(decoded) => decoded.size,
        }
    }

    pub fn has_full_color(&self) -> bool {
        matches!(self, Self::Here(planes) if planes.full_color)
    }

    fn here(&self) -> Option<&Planes> {
        match self {
            Self::Here(planes) => Some(planes),
            Self::OnGpu(_) => None,
        }
    }
}

/// A picture in memory.
#[derive(Debug)]
pub struct Planes {
    pub size: (usize, usize),
    /// Y, U and V.
    pub data: [Vec<u8>; 3],
    /// Bytes from one row to the next in each of them.
    pub strides: [usize; 3],
    /// Every pixel has its own U and V. Otherwise four share one, and U and V are half as wide
    /// and half as high.
    pub full_color: bool,
}

impl Planes {
    fn plane(&self, index: usize) -> Plane<'_> {
        Plane {
            data: &self.data[index],
            stride: self.strides[index],
        }
    }
}

/// Y, U and V of some rows, and how much is from one row to the next in each.
type Joined<'a> = ([&'a [u8]; 3], [usize; 3]);

/// Puts both videos of a frame together without a GPU.
pub struct Joiner<'a> {
    average: &'a Planes,
    details: Option<[Plane<'a>; 3]>,
    /// Which blocks have only the color of the first video.
    coarse: Vec<bool>,
    /// U and V of the last rows.
    colors: [Vec<u8>; 2],
}

impl Joiner<'_> {
    /// Whether `average_rows` has all that is known of the block of pixels here.
    pub fn is_coarse(&self, row: usize, column: usize) -> bool {
        let across = self.average.size.0.div_ceil(SIDE);
        self.details.is_none() || self.coarse[row * across + column]
    }

    /// Like `rows`, but only from the first video.
    pub fn average_rows(&mut self, rows: Range<usize>) -> Joined<'_> {
        let average = self.average;
        if average.full_color {
            let planes = [0, 1, 2].map(|index| {
                let stride = average.strides[index];
                &average.data[index][rows.start * stride..rows.end * stride]
            });
            return (planes, average.strides);
        }
        for (full, index) in self.colors.iter_mut().zip([1, 2]) {
            blend(full, average.plane(index), rows.clone(), average.size);
        }
        self.colored(rows)
    }

    /// Each pixel has its own color. `top` must be where a row of blocks starts, and the number of
    /// rows even.
    pub fn rows(&mut self, rows: Range<usize>) -> Joined<'_> {
        let average = self.average;
        let Some(details) = self.details else {
            return self.average_rows(rows);
        };
        let size = average.size;
        let channels = [(Channel::Blue, 1), (Channel::Red, 2)];
        for (full, (channel, index)) in self.colors.iter_mut().zip(channels) {
            let average = average.plane(index);
            full.resize(rows.len() * size.0, 0);
            merge(full, channel, average, details, rows.start, size);
            soften(full, average, &self.coarse, rows.start, size);
        }
        self.colored(rows)
    }

    /// These rows with the colors that were made for them.
    fn colored(&self, rows: Range<usize>) -> Joined<'_> {
        let (width, stride) = (self.average.size.0, self.average.strides[0]);
        let light = &self.average.data[0][rows.start * stride..rows.end * stride];
        let [blue, red] = &self.colors;
        ([light, blue, red], [stride, width, width])
    }
}

impl Frame {
    /// Red, green and blue of a pixel. None if the video shows it.
    pub fn original(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        let row = self.exact.get(y / SIDE)?.as_ref()?;
        let block = row.get(x / SIDE)?.as_ref()?;
        let across = (self.width as usize - x / SIDE * SIDE).min(SIDE);
        let from = (y % SIDE * across + x % SIDE) * 4;
        let &[blue, green, red, _] = block.get(from..from + 4)?.as_array()?;
        Some([red, green, blue])
    }

    /// Every pixel has its own color.
    pub fn has_full_color(&self) -> bool {
        self.details.is_some() || self.average.has_full_color()
    }

    /// None if the videos are on the GPU.
    pub fn join(&self) -> Option<Joiner<'_>> {
        let average = self.average.here()?;
        let details = match &self.details {
            Some(details) => {
                let details = details.here()?;
                Some([0, 1, 2].map(|index| details.plane(index)))
            }
            None => None,
        };
        let blocks = average.size.0.div_ceil(SIDE) * average.size.1.div_ceil(SIDE);
        Some(Joiner {
            average,
            details,
            coarse: chosen(&self.coarse, blocks).collect(),
            colors: Default::default(),
        })
    }
}

/// With the server, and what someone can do about it.
#[derive(Debug)]
pub struct ServerProblem {
    pub title: String,
    pub text: String,
    /// For a terminal on the server.
    pub command: String,
}

/// The mouse cursor, as RGBA rows. Color is not multiplied by alpha. Empty when hidden.
#[derive(Debug)]
pub struct CursorImage {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub pixels: Vec<u8>,
}

/// Sends what the person does to the desktop.
#[derive(Debug, Clone)]
pub struct Remote {
    messages: UnboundedSender<Vec<u8>>,
    /// Set once a window shows the desktop, if its GPU can decode.
    gpu: Arc<OnceLock<Gpu>>,
}

impl Remote {
    pub fn new() -> (Self, UnboundedReceiver<Vec<u8>>) {
        let (messages, sent) = unbounded_channel();
        let remote = Self {
            messages,
            gpu: Arc::default(),
        };
        (remote, sent)
    }

    /// Decodes there from the next whole picture on. This only counts once.
    pub fn decode_on(&self, gpu: Gpu) {
        let _ = self.gpu.set(gpu);
        self.send(ToServer::StartOver);
    }

    pub fn send(&self, message: ToServer) {
        // This only fails after the session has ended, which has its own event.
        let _ = self.messages.send(message.to_bytes());
    }
}

/// A way to reach a desktop.
/// Why there is no connection.
#[derive(Debug, PartialEq)]
pub enum Problem {
    /// It can work later.
    Lost(String),
    /// The other side doesn't want it.
    Refused(String),
}

impl From<String> for Problem {
    fn from(reason: String) -> Self {
        Self::Lost(reason)
    }
}

impl From<&str> for Problem {
    fn from(reason: &str) -> Self {
        Self::Lost(reason.into())
    }
}

impl From<Problem> for String {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Lost(reason) | Problem::Refused(reason) => reason,
        }
    }
}

pub trait Route {
    type From: AsyncRead + Unpin + Send + 'static;
    type To: AsyncWrite + Unpin + Send + 'static;

    /// Makes a new connection.
    fn open(&mut self) -> impl Future<Output = Result<(Self::From, Self::To), Problem>>;

    /// What may prove that this person can connect. The server accepts any one of them. An
    /// empty secret is for routes that already prove it.
    fn proofs(&self) -> Vec<Vec<u8>> {
        vec![Vec::new()]
    }

    /// The computer that this leads to, as the person has written it. None for this one.
    fn computer(&self) -> Option<&str> {
        None
    }

    /// The port there, if this can simply be tried again while the computer wakes up.
    fn port(&self) -> Option<u16> {
        None
    }

    /// How long the network takes there and back. None if nothing measures it.
    fn round_trip(&self) -> Option<Duration> {
        None
    }

    /// Whether to ask the server for a direct way.
    const WANTS_DIRECT: bool = false;

    /// The server has let this person in. `token` is the secret for coming back, or empty,
    /// and `direct` is where it works, if not here. Returns whether [`Route::open`] leads
    /// there now.
    fn welcome(&mut self, _token: &[u8], _direct: Option<Direct>) -> bool {
        false
    }

    /// Waits until there is a better connection, which [`Route::open`] then returns. This
    /// is the secret for it. None if this one turns out to be the best. Waiting can stop
    /// and start again.
    fn improved(&mut self) -> impl Future<Output = Option<Vec<u8>>> {
        pending()
    }

    /// Says better why the connection was lost, if this knows more.
    fn explain(&mut self, reason: String) -> impl Future<Output = String> {
        async { reason }
    }

    /// Ends the last connection, and makes sure that the other side knows.
    fn close(&mut self) -> impl Future<Output = ()> {
        async {}
    }
}

/// A session that is running.
pub struct Running {
    pub remote: Remote,
    leave: Arc<Notify>,
    thread: JoinHandle<()>,
}

impl Running {
    /// Ends the session, if it hasn't ended yet.
    pub fn leave(self) {
        self.leave.notify_one();
        // If it has crashed, it is over too.
        let _ = self.thread.join();
    }
}

/// Starts a session on its own threads. `on_event` is called for everything that happens.
///
/// If the server gave out a token, the session comes back by itself after the connection
/// is lost, and tries that until it works.
pub fn start(
    mut route: impl Route + Send + 'static,
    programs: Arc<[ForChannel]>,
    on_event: impl FnMut(Event) + Send + 'static,
) -> io::Result<Running> {
    let (remote, to_send) = Remote::new();
    let mut session = Session {
        remote: remote.clone(),
        to_send: Arc::new(Mutex::new(to_send)),
        proofs: route.proofs().into(),
        passed: Vec::new(),
        can_come_back: false,
        channels: Channels::new(programs),
    };
    // The session decodes on its own thread. Sending happens on another, so that input
    // doesn't wait for a picture to be decoded.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let leave = Arc::new(Notify::new());
    let leaving = Arc::clone(&leave);
    let thread = std::thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let on_event = RefCell::new(on_event);
            let on_event = &|event| on_event.borrow_mut()(event);
            runtime.block_on(async {
                let mut tell = on_event;
                let reason = tokio::select! {
                    reason = session.run(&mut route, &mut tell) => Some(reason),
                    () = leaving.notified() => None,
                };
                route.close().await;
                if let Some(reason) = reason {
                    on_event(Event::Ended(reason));
                }
            });
        })?;
    Ok(Running {
        remote,
        leave,
        thread,
    })
}

struct Session {
    remote: Remote,
    to_send: Arc<Mutex<UnboundedReceiver<Vec<u8>>>>,
    /// The first one is in use.
    proofs: VecDeque<Vec<u8>>,
    /// Shows that this person has entered the desktop's password a moment ago.
    passed: Vec<u8>,
    can_come_back: bool,
    channels: Channels,
}

/// Why a connection ended.
enum End {
    /// The server ended it.
    Final(String),
    /// The server didn't accept the secret.
    Refused(String),
    /// The connection failed. Another one may work.
    Lost(String),
    /// There is a better one, and this is the secret for it.
    Improved(Vec<u8>),
}

/// How long to wait between two attempts to come back.
const PAUSE: Duration = Duration::from_secs(1);

/// How many messages may wait for the ones before them.
const UNREAD: usize = 64;

impl Session {
    /// Returns why it ended.
    async fn run(&mut self, route: &mut impl Route, on_event: &mut impl FnMut(Event)) -> String {
        let mut sleeper = route.computer().and_then(Sleeper::wake);
        let mut has_said = false;
        loop {
            let end = match route.open().await {
                Ok((from, to)) => self.use_connection(route, from, to, on_event).await,
                Err(Problem::Lost(reason)) => End::Lost(reason),
                Err(Problem::Refused(reason)) => End::Final(reason),
            };
            match end {
                End::Lost(_) if self.can_come_back => {
                    on_event(Event::Lost);
                    tokio::time::sleep(PAUSE).await;
                }
                // Later, whoever sent the computer to sleep may want that.
                End::Lost(_)
                    if let Some(port) = route.port()
                        && let Some(sleeper) = &mut sleeper
                        && sleeper.may_wake(port).await =>
                {
                    if !std::mem::replace(&mut has_said, true) {
                        on_event(Event::Wakes);
                    }
                    tokio::time::sleep(PAUSE).await;
                }
                End::Improved(token) => self.use_token(token),
                End::Refused(_) if self.proofs.len() > 1 => {
                    self.proofs.pop_front();
                }
                End::Lost(reason) => return route.explain(reason).await,
                End::Final(reason) | End::Refused(reason) => return reason,
            }
        }
    }

    fn use_token(&mut self, token: Vec<u8>) {
        self.proofs = [token].into();
        self.can_come_back = true;
    }

    async fn use_connection<R: Route>(
        &mut self,
        route: &mut R,
        from: impl AsyncRead + Unpin + Send + 'static,
        mut to: impl AsyncWrite + Unpin + Send + 'static,
        on_event: &mut impl FnMut(Event),
    ) -> End {
        let proof = self.proofs.front().expect("one always stays");
        if let Err(end) = say_hello::<R>(proof, &self.passed, &mut to).await {
            return end;
        }
        let mut messages = Arc::clone(&self.to_send).lock_owned().await;
        // What the person did while there was no connection is out of date.
        while messages.try_recv().is_ok() {}
        let sending = tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if send(&mut to, &message).await.is_err() {
                    // The receiving side sees that too, and knows why.
                    return;
                }
            }
        });
        let end = self.receive_all(route, from, on_event).await;
        sending.abort();
        let _ = sending.await;
        self.channels.lost();
        end
    }

    async fn receive_all(
        &mut self,
        route: &mut impl Route,
        mut from: impl AsyncRead + Unpin + Send + 'static,
        on_event: &mut impl FnMut(Event),
    ) -> End {
        let mut decoders = Decoders::new(Arc::clone(&self.remote.gpu));
        // For the server, which knows by it whether pictures wait on the way.
        let started = Instant::now();
        // Apart from decoding, to know when each message arrived. This ends with the set.
        let (to, mut messages) = mpsc::channel(UNREAD);
        let mut reading = JoinSet::new();
        reading.spawn(async move {
            loop {
                let message = receive(&mut from).await;
                let is_last = !matches!(message, Ok(Some(_)));
                if to.send((Instant::now(), message)).await.is_err() || is_last {
                    return;
                }
            }
        });
        loop {
            let (arrived, message) = {
                loop {
                    tokio::select! {
                        message = messages.recv() => {
                            break message.expect("it ends after the last one");
                        }
                        token = route.improved() => match token {
                            // The new connection starts over.
                            Some(token) => return End::Improved(token),
                            None => on_event(Event::OnlySsh),
                        },
                    }
                }
            };
            let message = match message {
                Ok(Some(message)) => message,
                Ok(None) => return End::Lost("The connection was closed".into()),
                Err(reason) => return End::Lost(format!("The connection was lost: {reason}")),
            };
            let mut passes_on: Option<fn(Received) -> Event> = None;
            match message.to_client() {
                Ok(Some(ToClient::Welcome {
                    title,
                    width,
                    height,
                    token,
                    direct,
                    size_stays,
                    cards,
                    passed,
                    ..
                })) => {
                    self.passed = passed.to_vec();
                    if let Some(computer) = route.computer().filter(|_| !cards.is_empty()) {
                        kept::remember_cards(computer, cards);
                    }
                    if route.welcome(token, direct) {
                        self.use_token(token.to_vec());
                    }
                    self.channels.offer(&self.remote);
                    self.remote.send(ToServer::DecodesAv1(true));
                    on_event(Event::Connected {
                        title: title.to_owned(),
                        width,
                        height,
                        size_stays,
                        reached: route.port().and_then(|port| {
                            let computer = route.computer()?.to_owned();
                            Some(Place { computer, port })
                        }),
                    });
                }
                Ok(Some(ToClient::Question { text, .. })) => {
                    on_event(Event::Asks(text.to_owned()));
                }
                Ok(Some(ToClient::Picture(picture))) => {
                    match decoders.decode(&picture) {
                        Ok(Some(frame)) => on_event(Event::Frame(frame)),
                        Ok(None) => {}
                        Err(()) => self.remote.send(ToServer::StartOver),
                    }
                    // Only now, so that the server doesn't send more than this can decode.
                    self.remote.send(ToServer::Arrived {
                        picture: picture.number,
                        waited: arrived.elapsed(),
                        there: Some(arrived.duration_since(started)),
                    });
                }
                Ok(Some(ToClient::Cursor(cursor))) => {
                    on_event(Event::Cursor(read_cursor(&cursor)));
                }
                Ok(Some(ToClient::Fit(fit))) => on_event(Event::Fit(fit)),
                Ok(Some(ToClient::MayChat(may))) => on_event(Event::MayChat(may)),
                Ok(Some(ToClient::People(people))) => {
                    let people = people.into_iter().map(Person::into_owned);
                    on_event(Event::People(people.collect()));
                }
                Ok(Some(ToClient::Said(said))) => {
                    on_event(Event::Said(
                        said.into_iter().map(Said::into_owned).collect(),
                    ));
                }
                Ok(Some(ToClient::Typing(people))) => on_event(Event::Writing(people)),
                Ok(Some(ToClient::Blocked(reason))) => on_event(Event::Blocked(reason.to_owned())),
                Ok(Some(ToClient::Shown(shown))) => on_event(Event::Shown(shown)),
                Ok(Some(ToClient::MayUseBoard(may))) => on_event(Event::MayUseBoard(may)),
                Ok(Some(ToClient::Board(shown))) => on_event(Event::Board(shown)),
                Ok(Some(ToClient::Code(code))) => on_event(Event::Code(code.into_owned())),
                Ok(Some(ToClient::MayListen(may))) => on_event(Event::MayListen(may)),
                Ok(Some(ToClient::WantMicrophone(app))) => {
                    on_event(Event::WantMicrophone(app.to_owned()));
                }
                Ok(Some(ToClient::WantCamera(wanted))) => {
                    let size = (wanted.width, wanted.height);
                    on_event(Event::WantCamera(wanted.app.to_owned(), size));
                }
                Ok(Some(ToClient::Filmed(number))) => on_event(Event::Filmed(number)),
                Ok(Some(ToClient::Shake(shake))) => on_event(Event::Shake(shake)),
                Ok(Some(ToClient::Sound { number, packet })) => {
                    on_event(Event::Sound(Lane::Desktop, number, packet.to_vec()));
                }
                Ok(Some(ToClient::Voices { number, packet })) => {
                    on_event(Event::Sound(Lane::Call, number, packet.to_vec()));
                }
                Ok(Some(ToClient::MayCall(may))) => on_event(Event::MayCall(may)),
                Ok(Some(ToClient::Callers(callers))) => on_event(Event::Callers(callers)),
                Ok(Some(ToClient::Face { .. })) => passes_on = Some(Event::Face),
                Ok(Some(ToClient::FaceArrived(number))) => on_event(Event::FaceArrived(number)),
                Ok(Some(ToClient::WantFace)) => on_event(Event::WantFace),
                Ok(Some(ToClient::Files(_))) => passes_on = Some(Event::Files),
                Ok(Some(ToClient::WantCards(want))) => on_event(Event::WantCards(want)),
                Ok(Some(ToClient::CardCall(_))) => passes_on = Some(Event::CardCall),
                Ok(Some(ToClient::WantKeys(want))) => on_event(Event::WantKeys(want)),
                Ok(Some(ToClient::KeyCall(_))) => passes_on = Some(Event::KeyCall),
                Ok(Some(ToClient::MayConnect(may))) => on_event(Event::MayConnect(may)),
                Ok(Some(ToClient::Serial(_) | ToClient::Usb(_))) => {
                    passes_on = Some(Event::AtDevice);
                }
                Ok(Some(ToClient::Channel(channel))) => self.channels.hear(channel, &self.remote),
                Ok(Some(ToClient::Recording(recording))) => {
                    on_event(Event::Recording(recording.into_owned()));
                }
                Ok(Some(ToClient::Recordings(_))) => passes_on = Some(Event::Recordings),
                Ok(Some(ToClient::Copied(_))) => passes_on = Some(Event::Clipboard),
                Ok(Some(ToClient::Clippings(_))) => passes_on = Some(Event::Clippings),
                Ok(Some(ToClient::Monitors(monitors))) => on_event(Event::Monitors(monitors)),
                Ok(Some(ToClient::App(app))) => on_event(Event::App(app.into_owned())),
                Ok(Some(ToClient::BlockCapture(is_on))) => on_event(Event::BlockCapture(is_on)),
                Ok(Some(ToClient::Quality(quality))) => {
                    on_event(Event::Quality(quality, route.round_trip()));
                }
                Ok(Some(ToClient::Announcement(text))) => {
                    on_event(Event::Announcement(text.to_owned()));
                }
                Ok(Some(ToClient::Problem(problem))) => {
                    on_event(Event::Problem(problem.map(|problem| ServerProblem {
                        title: problem.title.to_owned(),
                        text: problem.text.to_owned(),
                        command: problem.command.to_owned(),
                    })));
                }
                Ok(Some(ToClient::Refused(reason))) => return End::Refused(reason.to_owned()),
                Ok(Some(ToClient::Ended(reason))) => return End::Final(reason.to_owned()),
                // A newer server may send things that this version doesn't know.
                Ok(
                    Some(
                        ToClient::PasswordAnswer(_)
                        | ToClient::Here
                        | ToClient::AskPassword
                        | ToClient::Sign { .. }
                        | ToClient::GoTo(_)
                        | ToClient::Banner(_)
                        | ToClient::OpenedDesktop(_)
                        | ToClient::SignInAt(_)
                        | ToClient::SignedIn { .. }
                        | ToClient::Notes(_)
                        | ToClient::Report(_)
                        | ToClient::Waiting(_),
                    )
                    | None,
                ) => {}
                Err(reason) => {
                    return End::Final(format!("The server sent something damaged: {reason}"));
                }
            }
            if let Some(event) = passes_on {
                on_event(event(message));
            }
        }
    }
}

/// Shows the server that this person may connect. Its answer comes later.
async fn say_hello<R: Route>(
    secret: &[u8],
    passed: &[u8],
    to: &mut (impl AsyncWrite + Unpin),
) -> Result<(), End> {
    let hello = ToServer::Hello {
        version: VERSION,
        secret,
        wants_direct: R::WANTS_DIRECT,
        blocks_capture: capture::CAN_BLOCK,
        passed,
    };
    let sent = send(to, &hello.to_bytes()).await;
    sent.map_err(|reason| End::Lost(format!("The connection was lost: {reason}")))
}

/// The next one for `Frame::versions`.
static NEWEST: AtomicU64 = AtomicU64::new(1);

/// Puts the two videos of the desktop back together.
pub(crate) struct Decoders {
    gpu: Arc<OnceLock<Gpu>>,
    /// The GPU has failed, so the CPU does it from now on.
    gpu_failed: bool,
    data: H264,
    color: H264,
    /// For slow connections. None until it is needed.
    small: Option<Av1>,
    /// The last picture of each. The second one is None if there is only one video.
    average: Option<Arc<Video>>,
    details: Option<Arc<Video>>,
    /// Where they are out of date.
    coarse: Arc<[u8]>,
    exact: Exact,
    versions: Vec<u64>,
    /// Something was damaged, so that only a whole picture can be right again.
    is_lost: bool,
}

impl Decoders {
    /// They use the GPU as soon as there is one.
    pub(crate) fn new(gpu: Arc<OnceLock<Gpu>>) -> Self {
        Self {
            gpu,
            gpu_failed: false,
            data: H264::default(),
            color: H264::default(),
            small: None,
            average: None,
            details: None,
            coarse: Arc::default(),
            exact: Exact::default(),
            versions: Vec::new(),
            is_lost: false,
        }
    }

    /// Fails if something is damaged. None until a whole picture has come after that.
    pub(crate) fn decode(&mut self, picture: &Picture) -> Result<Option<Frame>, ()> {
        if self.is_lost && !picture.whole {
            return Ok(None);
        }
        let result = self.decode_next(picture);
        self.is_lost = result.is_err();
        if self.is_lost && self.data.is_on_gpu() {
            self.gpu_failed = true;
            self.data = H264::default();
            self.color = H264::default();
        }
        result
    }

    /// Only a whole picture can start a new decoder.
    fn use_gpu(&mut self) {
        if self.gpu_failed || self.data.is_on_gpu() {
            return;
        }
        let Some(gpu) = self.gpu.get() else { return };
        let new = || decoder::Decoder::new(gpu).map(H264::Gpu);
        match new().zip(new()) {
            Some((data, color)) => (self.data, self.color) = (data, color),
            None => self.gpu_failed = true,
        }
    }

    fn decode_next(&mut self, picture: &Picture) -> Result<Option<Frame>, ()> {
        if picture.whole {
            self.average = None;
            self.details = None;
            self.use_gpu();
        }
        // Decoding one of them doesn't have to wait for the other.
        let ((data, data_took), (color, color_took)) = std::thread::scope(|scope| {
            let color = (!picture.color.is_empty())
                .then(|| scope.spawn(|| timed(|| self.color.decode(picture.color))));
            let data = timed(|| match picture.format {
                Format::H264 => self.data.decode(picture.data),
                Format::Av1 => decode_small(&mut self.small, picture.data),
            });
            let color = color.map(|thread| thread.join().expect("decoding doesn't panic"));
            (data, color.unwrap_or((Ok(None), Duration::ZERO)))
        });
        let is_on_gpu = self.data.is_on_gpu() && picture.format == Format::H264;
        let exact = self.exact.update(picture).ok_or(())?;
        let (Ok(data), Ok(color)) = (data, color) else {
            return Err(());
        };
        let has_changed = data.is_some() || color.is_some() || *self.coarse != *picture.coarse;
        // No other session counts the same.
        let newest = NEWEST.fetch_add(1, Relaxed);
        let changed = self.exact.changed(has_changed);
        self.versions.resize(exact.len(), newest);
        for (version, _) in (self.versions.iter_mut().zip(changed)).filter(|(_, changed)| *changed)
        {
            *version = newest;
        }
        if let Some(data) = data {
            self.average = Some(data);
        }
        if let Some(color) = color {
            self.details = Some(color);
        }
        if *self.coarse != *picture.coarse {
            self.coarse = picture.coarse.into();
        }
        // Otherwise the exact pixels wouldn't fit.
        let size = (picture.width.into(), picture.height.into());
        if (self.average.as_ref()).is_some_and(|average| average.size() != size) {
            return Err(());
        }
        Ok(self.average.as_ref().map(|average| {
            let details = self.details.as_ref();
            let details = details.filter(|details| details.size() == average.size());
            Frame {
                width: picture.width.into(),
                height: picture.height.into(),
                average: Arc::clone(average),
                details: details.map(Arc::clone),
                coarse: Arc::clone(&self.coarse),
                exact,
                versions: self.versions.as_slice().into(),
                bytes: picture.data.len() + picture.color.len(),
                decoding: (!is_on_gpu).then_some(data_took + color_took),
            }
        }))
    }
}

fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    (work(), start.elapsed())
}

/// Decodes one of the videos.
enum H264 {
    Cpu(Box<OnCpu>),
    Gpu(decoder::Decoder),
}

#[derive(Default)]
struct OnCpu {
    decoder: Decoder,
    /// The last pictures. Once nobody shows one, the next can have its memory.
    pictures: VecDeque<Arc<Video>>,
}

/// A window shows one, another one may wait for that, and the next is decoded.
const PICTURES: usize = 4;

impl OnCpu {
    fn decode(&mut self, data: &[u8]) -> Result<Option<Arc<Video>>, ()> {
        let is_free = |picture: &Arc<Video>| Arc::strong_count(picture) == 1;
        let free = self.pictures.iter().position(is_free);
        let free = free.and_then(|index| self.pictures.remove(index));
        if let Some(Video::Here(planes)) = free.and_then(Arc::into_inner) {
            let (width, height) = planes.size;
            let [y, u, v] = planes.data;
            self.decoder.recycle_frame(YuvFrame {
                width,
                height,
                y,
                u,
                v,
            });
        }
        let Some(decoded) = self.decoder.decode(data).map_err(drop)? else {
            return Ok(None);
        };
        let picture = Arc::new(Video::Here(Planes {
            size: (decoded.width, decoded.height),
            strides: [decoded.width, decoded.width / 2, decoded.width / 2],
            data: [decoded.y, decoded.u, decoded.v],
            full_color: false,
        }));
        self.pictures.truncate(PICTURES - 1);
        self.pictures.push_front(Arc::clone(&picture));
        Ok(Some(picture))
    }
}

impl Default for H264 {
    fn default() -> Self {
        Self::Cpu(Box::default())
    }
}

impl H264 {
    fn is_on_gpu(&self) -> bool {
        matches!(self, Self::Gpu(_))
    }

    /// Returns None if there is nothing to decode.
    fn decode(&mut self, data: &[u8]) -> Result<Option<Arc<Video>>, ()> {
        if data.is_empty() {
            return Ok(None);
        }
        match self {
            Self::Cpu(decoder) => decoder.decode(data),
            Self::Gpu(decoder) => decoder
                .decode(data)
                .map(|decoded| Some(Arc::new(Video::OnGpu(decoded)))),
        }
    }
}

/// The same for AV1.
fn decode_small(decoder: &mut Option<Av1>, data: &[u8]) -> Result<Option<Arc<Video>>, ()> {
    if data.is_empty() {
        return Ok(None);
    }
    if decoder.is_none() {
        *decoder = Av1::new();
    }
    let decoded = decoder.as_mut().and_then(|decoder| decoder.decode(data));
    let decoded = decoded.ok_or(())?;
    Ok(Some(Arc::new(Video::Here(Planes {
        size: decoded.size,
        data: decoded.planes,
        strides: decoded.strides,
        full_color: true,
    }))))
}

fn read_cursor(cursor: &Cursor) -> CursorImage {
    let mut pixels = cursor.pixels.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for color in &mut pixel[..3] {
            let full = (u16::from(*color) * 255).checked_div(alpha);
            *color = full.unwrap_or(0).min(255) as u8;
        }
    }
    CursorImage {
        width: cursor.width,
        height: cursor.height,
        hotspot: cursor.hotspot,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For pictures with 64 pixels on each side.
    fn small_encoder() -> fae_x264::Encoder {
        let settings = fae_x264::Settings {
            width: 64,
            height: 64,
            full_color: false,
            frames_per_second: 60,
            threads: 1,
            quality: 23,
            is_fast: false,
            more_effort: false,
        };
        fae_x264::Encoder::new(settings).unwrap()
    }

    #[test]
    fn after_damage_only_a_whole_picture_counts() {
        let mut encoder = small_encoder();
        let mut decoders = Decoders::new(Arc::default());
        let (light, color) = ([90; 64 * 64], [128; 32 * 32]);
        let mut decode = |number, whole, color_is_damaged: bool| {
            let picture = fae_x264::Picture {
                planes: [&light, &color, &color],
                strides: [64, 32, 32],
            };
            let data = encoder.show(picture, whole, 10_000).unwrap().data;
            // A part of a kind that nothing before it has prepared for.
            let damaged = [0, 0, 0, 1, 0x68, 255, 255, 255, 255];
            decoders.decode(&Picture {
                number,
                whole,
                width: 64,
                height: 64,
                format: Format::H264,
                data,
                color: if color_is_damaged { &damaged } else { data },
                coarse: &[],
                strips: Vec::new(),
                exact: &[],
            })
        };
        assert!(decode(1, true, false).unwrap().is_some());
        assert!(decode(2, false, false).unwrap().is_some());
        assert!(decode(3, true, true).is_err());
        assert!(decode(4, false, false).unwrap().is_none());
        assert!(decode(5, true, false).unwrap().is_some());
        assert!(decode(6, false, false).unwrap().is_some());
    }

    #[test]
    fn cursor_colors_are_no_longer_multiplied_by_alpha() {
        let cursor = read_cursor(&Cursor {
            width: 3,
            height: 1,
            hotspot: (0, 0),
            pixels: &[100, 50, 0, 100, 0, 0, 0, 0, 9, 8, 7, 255],
        });
        assert_eq!(cursor.pixels, [255, 127, 0, 100, 0, 0, 0, 0, 9, 8, 7, 255]);
    }

    #[test]
    fn a_video_of_another_size_is_damaged() {
        let mut encoder = small_encoder();
        let (light, color) = ([90; 64 * 64], [128; 32 * 32]);
        let picture = fae_x264::Picture {
            planes: [&light, &color, &color],
            strides: [64, 32, 32],
        };
        let data = encoder.show(picture, true, 10_000).unwrap().data;
        for (height, is_right) in [(64, true), (128, false)] {
            let result = Decoders::new(Arc::default()).decode(&Picture {
                number: 0,
                whole: true,
                width: 64,
                height,
                format: Format::H264,
                data,
                color: &[],
                coarse: &[],
                strips: Vec::new(),
                exact: &[],
            });
            assert_eq!(matches!(result, Ok(Some(_))), is_right);
        }
    }
}
