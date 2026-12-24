//! Talks to the people who connect to a desktop.

use super::agents::{self, Watched};
use super::certificates::Certificates;
use super::client::Client;
use super::clipboard;
use super::files::Files;
use super::gamepads::Gamepads;
use super::keys::{Grant, Keys, Password};
use super::mouse3d::Mice;
use super::network::Port;
use super::policies::Action;
use super::records::Record;
use super::remote::{FAREWELL, Host, PATIENCE, Remote, Stranger};
use super::strangers::{Origin, Place};
use super::touching::Touch;
use super::viewers::Viewers;
use super::viewers::showing::Surface;
use super::{Desktop, input::Input};
use calloop::channel::Sender;
use fae_protocol::link::{Fingerprint, Secret};
use fae_protocol::{
    Access, Character, Clipboard, Direct, Gamepad, Monitor, Mouse3d, Person, Point, Received,
    STILL_DOWN, ToClient, ToServer, VERSION, receive, receive_first, receive_from_client, send,
};
use fae_web::DESKTOP;
use std::borrow::Cow;
use std::collections::HashSet;
use std::io;
use std::mem::discriminant;
use std::net::IpAddr;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixListener;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::task::TaskTracker;

/// How often to look for changes to the policies and the agents.
const LOOK: Duration = Duration::from_secs(2);

/// How long keys and buttons stay down without word from the client.
const LET_GO: Duration = STILL_DOWN.saturating_mul(5);

/// What people can hold besides a mouse.
#[derive(Clone)]
pub struct Controllers {
    pub gamepads: Gamepads,
    pub mice: Mice,
}

/// What a connection needs to know about the desktop.
#[derive(Clone)]
struct Shared {
    title: Arc<str>,
    viewers: Viewers,
    input: Sender<Input>,
    clipboard: clipboard::Clipboard,
    controllers: Controllers,
    keys: Arc<Keys>,
    /// None if the desktop isn't open to the network.
    door: Option<Door>,
}

impl Shared {
    /// Does what an owner wants with someone else.
    fn obey(&self, order: Order) {
        let kept = match order {
            Order::SetAccess(person, access) => {
                let token = self.viewers.set_access(person, access);
                token.map_or(Ok(()), |token| self.keys.change(&token, access))
            }
            Order::Remove(person) => {
                let token = self.viewers.remove(person);
                token.map_or(Ok(()), |token| self.keys.revoke(&token))
            }
        };
        if let Err(reason) = kept {
            log!("{reason}");
        }
    }
}

/// What strangers have to get through.
#[derive(Clone, Copy)]
struct Door {
    port: u16,
    /// The desktop's own certificate.
    certificate: Fingerprint,
}

/// Everything through which people can connect.
pub struct Connections {
    /// Both are None only while this ends.
    end: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Connections {
    /// Accepts this person's own programs, through a socket in the desktop's folder, and
    /// anyone with a link through `network`.
    pub fn start(
        record: &Record,
        desktop: &Desktop,
        network: Option<(Port, Arc<Certificates>)>,
        viewers: Viewers,
        input: Sender<Input>,
        clipboard: clipboard::Clipboard,
        controllers: Controllers,
    ) -> Result<Self, String> {
        let problem = |reason: io::Error| format!("Can't accept connections: {reason}");
        let keys = Keys::new(record.clone());
        keys.forget_all()?;
        let door = desktop.network.as_ref().map(|network| Door {
            port: network.port,
            certificate: network.fingerprint,
        });
        let shared = Shared {
            title: desktop.title().into(),
            viewers,
            input,
            clipboard,
            controllers,
            keys: keys.into(),
            door,
        };
        let _ = std::fs::remove_file(record.folder.join("socket"));
        let short = ShortPath::new(record)?;
        let listener = std::os::unix::net::UnixListener::bind(short.path()).map_err(problem)?;
        listener.set_nonblocking(true).map_err(problem)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(problem)?;
        let remote = {
            let _running = runtime.enter();
            network
                .map(|(port, certificates)| {
                    Remote::listen(port, certificates, None, shared.clone())
                })
                .transpose()
                .map_err(|reason| format!("Can't accept connections: {reason}"))?
        };
        let (end, ending) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("connections".into())
            .spawn(move || {
                runtime.block_on(async {
                    let listener =
                        UnixListener::from_std(listener).expect("the runtime is running");
                    tokio::spawn(watch_settings(shared.viewers.clone()));
                    tokio::spawn(shared.viewers.clone().keep_showing());
                    let local = TaskTracker::new();
                    tokio::spawn(accept_local(listener, shared, local.clone()));
                    let remote = remote.map(Remote::accept);
                    let _ = ending.await;
                    local.close();
                    let finish = async {
                        local.wait().await;
                        if let Some(remote) = remote {
                            remote.await;
                        }
                    };
                    let _ = timeout(FAREWELL, finish).await;
                });
            })
            .map_err(problem)?;
        Ok(Self {
            end: Some(end),
            thread: Some(thread),
        })
    }
}

/// Waits a moment for the last messages to arrive.
impl Drop for Connections {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Applies changes to the policies and the agents while people are connected.
async fn watch_settings(viewers: Viewers) {
    let mut agents = Watched::new(agents::file());
    loop {
        tokio::time::sleep(LOOK).await;
        viewers.update_typing();
        agents.update(&viewers);
        let looking = viewers.clone();
        // The files can be on another computer that is slow or gone.
        let changed = tokio::task::spawn_blocking(move || looking.update_policies()).await;
        if changed.is_err() {
            return;
        }
    }
}

async fn accept_local(listener: UnixListener, shared: Shared, running: TaskTracker) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (mut from, mut to) = stream.into_split();
                let shared = shared.clone();
                running.spawn(async move {
                    if let Some(admitted) = greet(&mut from, &mut to, &shared, None).await {
                        talk(&mut from, &mut to, &shared, admitted).await;
                    }
                });
            }
            Err(reason) => {
                log!("Can't accept a connection: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

impl Host for Shared {
    fn page(&self, _: &Stranger) -> Cow<'static, str> {
        DESKTOP.into()
    }

    async fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin + Send),
        to: &mut (impl AsyncWrite + Unpin + Send),
        person: Stranger,
        place: Place,
    ) -> Option<Place> {
        let Some(admitted) = greet(from, to, self, Some(person.origin)).await else {
            return Some(place);
        };
        drop(place);
        let token = admitted.token;
        talk(from, to, self, admitted).await;
        if let Some(token) = token {
            self.keys.renew(&token);
        }
        None
    }
}

/// Asks a desktop on this computer who is connected, or for a change to that.
pub async fn ask(record: &Record, message: ToServer<'_>) -> Result<Vec<Person<'static>>, String> {
    let lost = |reason: io::Error| format!("The desktop didn't answer: {reason}");
    let desktop = connect_local(record)?;
    desktop.set_nonblocking(true).map_err(lost)?;
    let mut desktop = tokio::net::UnixStream::from_std(desktop).map_err(lost)?;
    send(&mut desktop, &message.to_bytes())
        .await
        .map_err(lost)?;
    let answer = timeout(PATIENCE, receive(&mut desktop)).await;
    let answer = answer.map_err(|late| lost(late.into()))?.map_err(lost)?;
    match answer.as_ref().map(Received::to_client) {
        Some(Ok(Some(ToClient::People(people)))) => {
            Ok(people.into_iter().map(Person::into_owned).collect())
        }
        Some(Ok(Some(ToClient::Refused(reason)))) => Err(reason.to_owned()),
        // For example one from before this was built.
        _ => Err("This desktop runs a version of Fae that doesn't know this".into()),
    }
}

/// Connects to one of this person's desktops on this computer.
pub fn connect_local(record: &Record) -> Result<UnixStream, String> {
    let short = ShortPath::new(record)?;
    let connected = UnixStream::connect(short.path());
    connected.map_err(|reason| format!("Can't connect to the desktop: {reason}"))
}

/// A way to name the socket that always fits. Sockets can't have names longer than 107
/// bytes, and a home folder with a computer's full name in it can pass that.
struct ShortPath(std::fs::File);

impl ShortPath {
    fn new(record: &Record) -> Result<Self, String> {
        let folder = std::fs::File::open(&record.folder);
        folder
            .map(Self)
            .map_err(|reason| format!("Can't open {}: {reason}", record.folder.display()))
    }

    fn path(&self) -> PathBuf {
        format!("/proc/self/fd/{}/socket", self.0.as_raw_fd()).into()
    }
}

/// What an owner decides about someone else.
enum Order {
    SetAccess(u64, Access),
    Remove(u64),
}

/// Someone who may use the desktop.
struct Admitted {
    who: Grant,
    client: Client,
    /// What they can come back with, if they need anything for that.
    token: Option<Secret>,
    /// Where, if they asked.
    direct: Option<Direct>,
}

/// How many parts of what was copied may wait for a connection. Our clients never ask for as many.
const PARTS: usize = 32;

/// Serves one connection until it ends.
async fn talk(
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    Admitted {
        who, client, token, ..
    }: Admitted,
) {
    let (joined, mut messages) = shared.viewers.join(who, client, token);
    // The owner may have decided something about them since they said hello.
    if let Some(token) = token {
        match shared.keys.granted(&token) {
            Some(grant) => drop(shared.viewers.set_access(joined.id, grant.access)),
            None => drop(shared.viewers.remove(joined.id)),
        }
    }
    // Few, because what waits here holds up the rest as well.
    let (to_files, mut from_files) = mpsc::channel(2);
    let (to_copies, mut from_copies) = mpsc::channel::<Vec<u8>>(PARTS);
    let mut files = Files::new(joined.id, shared.viewers.clone(), to_files);
    let sending = async {
        loop {
            let sent = tokio::select! {
                // Files and what was copied come after everything else.
                biased;
                message = messages.recv() => match message {
                    Some(message) => send(to, &message).await,
                    // The viewer was removed from the list.
                    None => break,
                },
                Some(message) = from_copies.recv() => send(to, &message).await,
                Some(message) = from_files.recv() => send(to, &message).await,
            };
            if sent.is_err() {
                break;
            }
        }
    };
    let mut held = Held::new(joined.id, shared);
    tokio::select! {
        () = sending => {}
        result = listen(from, shared, &mut held, &mut files, &to_copies) => {
            if let Err(reason) = result {
                log!("A connection ended: {reason}");
            }
        }
    }
}

/// Lets the other side in, or tells it why not. It has no origin if it comes through the
/// desktop's folder, which only the desktop's owner can open. That is proof enough.
async fn greet(
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    origin: Option<Origin>,
) -> Option<Admitted> {
    match timeout(PATIENCE, admit(from, to, shared, origin)).await {
        Ok(Ok(None)) => None,
        Ok(Ok(Some(admitted))) => {
            let size = shared.viewers.size();
            let is_owner = admitted.who.access == Access::Owner;
            let cards = is_owner.then(network_cards).unwrap_or_default();
            let welcome = ToClient::Welcome {
                version: VERSION,
                title: &shared.title,
                width: size.width,
                height: size.height,
                token: admitted.token.as_ref().map_or(&[], |token| &token[..]),
                direct: admitted.direct,
                size_stays: shared.viewers.keeps_size(),
                cards: &cards,
            };
            let sent = timeout(PATIENCE, send(to, &welcome.to_bytes())).await;
            sent.ok()?.ok()?;
            Some(admitted)
        }
        Ok(Err(reason)) => {
            // They may never read it.
            let refused = ToClient::Refused(&reason).to_bytes();
            let _ = timeout(FAREWELL, send(to, &refused)).await;
            None
        }
        Err(_) => None,
    }
}

async fn receive_whole(from: &mut (impl AsyncRead + Unpin + Send)) -> Result<Received, String> {
    let received = receive_first(from).await;
    let received = received.map_err(|reason| reason.to_string())?;
    received.ok_or_else(|| "Nothing was sent".into())
}

/// Checks that the other side is a Fae client that this version can talk to, and may
/// connect. None if they only wanted something done, and have their answer.
async fn admit(
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    mut origin: Option<Origin>,
) -> Result<Option<Admitted>, String> {
    let is_local = origin.is_none();
    let mut first = receive_whole(from).await?;
    let is_managed = is_local && matches!(first.to_server(), Ok(Some(ToServer::ManagedDevice)));
    if is_managed {
        first = receive_whole(from).await?;
    }
    if is_local && let Ok(Some(ToServer::ComesFrom(address))) = first.to_server() {
        let address: IpAddr = address.parse().map_err(|_| "That is no IP address")?;
        origin = Some(address.into());
        first = receive_whole(from).await?;
    }
    let (version, secret, password, wants_direct, plain_password, blocks_capture) =
        match first.to_server() {
            Ok(Some(ToServer::Hello {
                version,
                secret,
                password,
                wants_direct,
                plain_password,
                blocks_capture,
            })) => (
                version,
                secret,
                password,
                wants_direct,
                plain_password,
                blocks_capture,
            ),
            Ok(Some(message)) if is_local && let Some(order) = order(&message) => {
                shared.obey(order);
                let _ = send(to, &shared.viewers.people()).await;
                return Ok(None);
            }
            Ok(Some(ToServer::AskForPeople)) if is_local => {
                let _ = send(to, &shared.viewers.people()).await;
                return Ok(None);
            }
            _ => return Err("The client did not say hello".into()),
        };
    if version != VERSION {
        return Err(format!(
            "This desktop speaks version {VERSION} of Fae's protocol and the client \
             version {version}. Install the same version of Fae on both"
        ));
    }
    let client = Client {
        origin,
        is_managed,
        blocks_capture,
    };
    if is_local {
        let who = Grant::owner();
        shared.viewers.may_join(&who, client)?;
        let door = shared.door.filter(|_| wants_direct);
        let token = door.and_then(|_| shared.keys.new_token(&who).ok());
        return Ok(Some(Admitted {
            who,
            client,
            token,
            direct: door.map(|door| Direct {
                port: door.port,
                certificate: door.certificate,
            }),
        }));
    }
    let (Some(door), Some(origin)) = (shared.door, origin) else {
        return Err("The network can't reach this desktop".into());
    };
    let keys = &shared.keys;
    let found = if !password.is_empty() {
        check_password(password, from, to, keys, &door.certificate, origin).await
    } else if !plain_password.is_empty() {
        check_plain_password(plain_password.to_owned(), keys, origin).await
    } else {
        keys.admit(secret).ok_or_else(|| {
            "This link has been used already or is too old. `fae url` or `fae share` on that computer \
             makes a new one"
                .into()
        })
    };
    let (token, who) =
        found.inspect_err(|reason: &String| shared.viewers.refused(origin, reason))?;
    shared.viewers.may_join(&who, client)?;
    shared.viewers.have_room(&who, &token)?;
    Ok(Some(Admitted {
        who,
        client,
        token: Some(token),
        direct: None,
    }))
}

/// The addresses of this computer's own network cards, one after another.
fn network_cards() -> Vec<u8> {
    let all = std::fs::read_dir("/sys/class/net").into_iter().flatten();
    // Others, such as bridges, are only made up.
    let real = all.flatten().map(|card| card.path());
    let real = real.filter(|card| card.join("device").exists());
    let addresses = real.filter_map(|card| {
        let text = std::fs::read_to_string(card.join("address")).ok()?;
        let bytes = text.trim().split(':');
        let bytes: Option<Vec<u8>> = bytes
            .map(|byte| u8::from_str_radix(byte, 16).ok())
            .collect();
        // Some kinds of networks have longer ones, and can't do this.
        bytes.filter(|address| address.len() == 6)
    });
    addresses.flatten().collect()
}

fn order(message: &ToServer) -> Option<Order> {
    match *message {
        ToServer::SetAccess { person, access } => Some(Order::SetAccess(person, access)),
        ToServer::Remove(person) => Some(Order::Remove(person)),
        _ => None,
    }
}

async fn check_password(
    first: &[u8],
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    keys: &Keys,
    certificate: &Fingerprint,
    origin: Origin,
) -> Result<(Secret, Grant), String> {
    let checked = keys.check_password(first, certificate, origin);
    let (check, password, answer) = checked?;
    let lost = |reason: io::Error| reason.to_string();
    let answer = ToClient::PasswordAnswer(&answer).to_bytes();
    send(to, &answer).await.map_err(lost)?;
    let proof = receive_first(from).await.map_err(lost)?;
    let is_right = proof.is_some_and(|proof| match proof.to_server() {
        Ok(Some(ToServer::PasswordProof(proof))) => check.is_right(proof, certificate),
        _ => false,
    });
    admit_with_password(is_right.then_some(password), keys, origin)
}

async fn check_plain_password(
    password: String,
    keys: &Arc<Keys>,
    origin: Origin,
) -> Result<(Secret, Grant), String> {
    let checking = Arc::clone(keys);
    // Others are served meanwhile.
    let checked =
        tokio::task::spawn_blocking(move || checking.is_password(&password, origin)).await;
    let right = checked.map_err(|reason| reason.to_string())??;
    admit_with_password(right, keys, origin)
}

fn admit_with_password(
    right: Option<Password>,
    keys: &Keys,
    origin: Origin,
) -> Result<(Secret, Grant), String> {
    keys.admit_with_password(&right.ok_or("Incorrect password")?, origin)
}

async fn listen(
    from: &mut (impl AsyncRead + Unpin + Send),
    shared: &Shared,
    held: &mut Held,
    files: &mut Files,
    copies: &mpsc::Sender<Vec<u8>>,
) -> io::Result<()> {
    let (viewers, id) = (&shared.viewers, held.id);
    let mut confirmed = Instant::now();
    loop {
        let message = {
            let mut next = pin!(receive_from_client(from));
            loop {
                if held.is_empty() {
                    break next.await?;
                }
                match timeout_at(confirmed + LET_GO, &mut next).await {
                    Ok(message) => break message?,
                    Err(_) => held.let_go(),
                }
            }
        };
        let Some(message) = message else {
            return Ok(());
        };
        let message = message.to_server().map_err(io::Error::other)?;
        let Some(message) = message else {
            // A newer client may send things that this version doesn't know.
            continue;
        };
        if let Some(order) = order(&message) {
            if viewers.is_owner(id) {
                shared.obey(order);
            } else {
                viewers.deny(
                    id,
                    Action::Control,
                    &["only the owner decides about others".into()],
                );
            }
            continue;
        }
        match message {
            ToServer::Received { picture } => viewers.received(id, picture),
            ToServer::StartOver => viewers.start_over(id),
            ToServer::LessData(less) => viewers.want_less_data(id, less),
            ToServer::Limit(limit) => viewers.limit(id, limit),
            ToServer::Key { code, down } => {
                held.press(
                    Pressed::Key(code),
                    down.then_some(Input::Key { code, down }),
                );
                confirmed = Instant::now();
            }
            ToServer::Button { code, down } => {
                held.press(
                    Pressed::Button(code),
                    down.then_some(Input::Button { code, down }),
                );
                confirmed = Instant::now();
            }
            ToServer::Pointer { x, y } => {
                // Everyone can show the others where to look.
                viewers.point(id, Point { x, y });
                if held.may_control() {
                    held.pass_on(Input::Pointer { x, y });
                }
            }
            ToServer::Finger {
                number,
                x,
                y,
                is_down,
            } => {
                if is_down {
                    viewers.point(id, whole_pixel(x, y));
                }
                if number < FINGERS {
                    let touch = Touch::Finger(finger(id, number), Some((x, y)));
                    held.press(
                        Pressed::Finger(number),
                        is_down.then_some(Input::Touch(touch)),
                    );
                }
                confirmed = Instant::now();
            }
            ToServer::Stylus { stylus, is_near } => {
                if is_near {
                    viewers.point(id, whole_pixel(stylus.x, stylus.y));
                }
                let touch = Input::Touch(Touch::Stylus(Some(stylus)));
                held.press(Pressed::Stylus, is_near.then_some(touch));
                confirmed = Instant::now();
            }
            ToServer::Gamepad { number, now } => {
                held.play(number, now);
                confirmed = Instant::now();
            }
            ToServer::Mouse3d(mouse) => {
                held.move_3d(mouse);
                confirmed = Instant::now();
            }
            ToServer::Draw(line) => viewers.draw(id, Surface::Desktop, line),
            ToServer::Erase(mark) => viewers.erase(id, Surface::Desktop, mark),
            ToServer::ClearDrawings => viewers.clear_drawings(id, Surface::Desktop),
            ToServer::UndoDrawing => viewers.undo_drawing(id, Surface::Desktop),
            ToServer::OnBoard(what) => viewers.on_board(id, what),
            ToServer::Files(what) => files.wanted(what),
            ToServer::Listen(wants) => viewers.listen(id, wants),
            ToServer::Film {
                number,
                is_whole,
                data,
            } => viewers.film(id, number, is_whole, data),
            ToServer::CardReaders(readers) => viewers.set_readers(id, &readers),
            ToServer::CardAnswer(answer) => viewers.card_answered(id, &answer),
            ToServer::SecurityKeys(keys) => viewers.set_keys(id, keys),
            ToServer::KeyAnswer(answer) => viewers.key_answered(id, &answer),
            ToServer::Devices(devices) => viewers.set_devices(id, &devices),
            ToServer::Serial(serial) => viewers.port_tells(id, &serial),
            ToServer::Usb(usb) => viewers.usb_tells(id, usb),
            ToServer::Speak { number, packet } => viewers.speak(id, number, packet),
            ToServer::Light(light) => viewers.light(id, light),
            ToServer::PointAs(look) => viewers.point_as(id, look),
            ToServer::Say(message) => viewers.say(id, &message),
            ToServer::React {
                message,
                emoji,
                is_on,
            } => viewers.react(id, message, emoji, is_on),
            ToServer::Unsay(message) => viewers.unsay(id, message),
            ToServer::Typing => viewers.types_in_chat(id),
            ToServer::StopAnswer(message) => viewers.stop_answering(id, message),
            ToServer::Decide { message, choice } => viewers.decide(id, message, choice),
            ToServer::FitEveryone(is_on) => {
                if viewers.is_owner(id) {
                    viewers.fit_everyone(is_on);
                }
            }
            ToServer::AskForControl => viewers.ask_for_control(id),
            ToServer::Resize { width, height } => {
                let (width, height) = viewers.has_window(id, (width, height));
                // Guests don't decide how large the owner's windows are. Clients always say
                // this, so it isn't an attempt to do something forbidden.
                if held.may_control() && (viewers.is_owner(id) || !viewers.has_owner()) {
                    held.pass_on(Input::Resize { width, height });
                }
            }
            ToServer::Arrange(monitors) => {
                let wanted = Monitor::whole(&monitors);
                let (width, height) = viewers.has_window(id, wanted);
                if held.may_control() && (viewers.is_owner(id) || !viewers.has_owner()) {
                    held.pass_on(if (width, height) == wanted {
                        Input::Arrange(monitors)
                    } else {
                        Input::Resize { width, height }
                    });
                }
            }
            ToServer::CloseApp => held.pass_on(Input::CloseApp),
            ToServer::Scroll { x, y } => held.pass_on(Input::Scroll { x, y }),
            ToServer::Layout(layout) => held.set_layout(Input::Layout(layout.to_owned())),
            ToServer::Keymap(keymap) => held.set_layout(Input::Keymap(keymap.to_owned())),
            ToServer::LayoutInKeymap(number) => held.set_layout(Input::LayoutInKeymap(number)),
            ToServer::Characters(new) => held.set_layout(Input::Characters(new)),
            ToServer::Text(text) => held.pass_on(Input::Text(text.to_owned())),
            ToServer::Copied(Clipboard::Offer { number, kinds }) => {
                let kinds = viewers.may_offer(id, kinds);
                if !kinds.is_empty() {
                    shared.clipboard.offer(id, number, kinds).await;
                }
            }
            ToServer::Copied(Clipboard::Want {
                number,
                kind,
                start,
            }) => {
                // Whoever asks for more than fits has to do without.
                let _ = copies.try_send(viewers.copied_part(id, number, kind, start));
            }
            ToServer::Copied(Clipboard::Part(part)) => shared.clipboard.arrived(id, part),
            ToServer::AreYouThere => viewers.answer(id),
            ToServer::AskForQuality => viewers.tell_quality(id),
            // These have no meaning now, or were looked at before.
            ToServer::Hello { .. }
            | ToServer::PasswordProof(_)
            | ToServer::SetAccess { .. }
            | ToServer::Remove(_)
            | ToServer::AskForPeople
            | ToServer::SignIn { .. }
            | ToServer::Answer(_)
            | ToServer::OpenDesktop(_)
            | ToServer::StartDesktop { .. }
            | ToServer::ComesFrom(_)
            | ToServer::ManagedDevice
            | ToServer::SamlForm(_)
            | ToServer::Certificates(_) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Pressed {
    Key(u16),
    Button(u16),
    Finger(u8),
    Stylus,
}

/// The most fingers of one person.
const FINGERS: u8 = 32;

/// What the desktop calls it, because several people can touch it at once.
fn finger(person: u64, number: u8) -> u32 {
    (person as u32)
        .wrapping_mul(FINGERS.into())
        .wrapping_add(number.into())
}

impl Pressed {
    /// What happens when this person lets go of it.
    fn end(self, person: u64) -> Input {
        let down = false;
        match self {
            Self::Key(code) => Input::Key { code, down },
            Self::Button(code) => Input::Button { code, down },
            Self::Finger(number) => Input::Touch(Touch::Finger(finger(person, number), None)),
            Self::Stylus => Input::Touch(Touch::Stylus(None)),
        }
    }
}

fn whole_pixel(x: i32, y: i32) -> Point {
    let (x, y) = (x.div_euclid(256), y.div_euclid(256));
    Point { x, y }
}

/// More than all keys can type, each with and without Shift and AltGr.
const MOST_CHARACTERS: usize = 1000;

/// What one viewer does with the desktop, if they may, and what they hold down. It lets go of
/// everything when the connection ends, so that no key stays stuck.
struct Held {
    id: u64,
    pressed: HashSet<Pressed>,
    /// The numbers of their gamepads with something pressed.
    playing: HashSet<u8>,
    /// Whether their 3D mouse isn't at rest.
    moves_3d: bool,
    /// What they said about their keyboard. It counts whenever they type, because someone else
    /// may have another one.
    layout: Vec<Input>,
    viewers: Viewers,
    input: Sender<Input>,
    controllers: Controllers,
}

impl Held {
    fn new(id: u64, shared: &Shared) -> Self {
        Self {
            id,
            pressed: HashSet::new(),
            playing: HashSet::new(),
            moves_3d: false,
            layout: Vec::new(),
            viewers: shared.viewers.clone(),
            input: shared.input.clone(),
            controllers: shared.controllers.clone(),
        }
    }

    fn is_empty(&self) -> bool {
        self.pressed.is_empty() && self.playing.is_empty() && !self.moves_3d
    }

    fn may_control(&self) -> bool {
        self.viewers.may_control(self.id)
    }

    /// The same for something that they do now. If they had control until a moment ago, they
    /// let go of everything.
    fn is_allowed(&mut self) -> bool {
        let is_allowed = self.may_control();
        if !is_allowed {
            self.let_go();
            self.controllers.gamepads.remove(self.id, None);
            self.viewers.deny_control(self.id);
        }
        is_allowed
    }

    /// `now` is what this does to the desktop, or none if they let go of it.
    fn press(&mut self, what: Pressed, now: Option<Input>) {
        if !self.is_allowed() {
            return;
        }
        match now {
            Some(input) => {
                let is_new = self.pressed.insert(what);
                // Fingers and pens move while they are down.
                if is_new || matches!(input, Input::Touch(_)) {
                    self.pass_on(input);
                }
            }
            None => {
                if self.pressed.remove(&what) {
                    self.pass_on(what.end(self.id));
                }
            }
        }
    }

    fn let_go(&mut self) {
        for what in std::mem::take(&mut self.pressed) {
            let _ = self.input.send(what.end(self.id));
        }
        for number in std::mem::take(&mut self.playing) {
            self.controllers
                .gamepads
                .set(self.id, number, Gamepad::default());
        }
        if std::mem::take(&mut self.moves_3d) {
            self.controllers.mice.let_go(self.id);
        }
    }

    fn move_3d(&mut self, mouse: Mouse3d) {
        if self.is_allowed() {
            self.moves_3d = !mouse.is_at_rest();
            self.controllers.mice.set(self.id, mouse);
        }
    }

    /// What is pressed on one of their gamepads, or none if it is gone.
    fn play(&mut self, number: u8, now: Option<Gamepad>) {
        if !self.is_allowed() {
            return;
        }
        if now.as_ref().is_some_and(|now| *now != Gamepad::default()) {
            self.playing.insert(number);
        } else {
            self.playing.remove(&number);
        }
        match now {
            Some(now) => self.controllers.gamepads.set(self.id, number, now),
            None => self.controllers.gamepads.remove(self.id, Some(number)),
        }
    }

    fn set_layout(&mut self, mut input: Input) {
        if let Input::Characters(characters) = &mut input {
            // Comparing more than that would take long, and hold up everyone else.
            characters.truncate(MOST_CHARACTERS);
        }
        self.remember(input.clone());
        // Nobody else is typing, so programs can know it early.
        if self.may_control() && self.viewers.is_typist(self.id) {
            let _ = self.input.send(input);
        }
    }

    /// Keeps at most one of each kind.
    fn remember(&mut self, input: Input) {
        let is_same_kind = |old: &Input| discriminant(old) == discriminant(&input);
        let old = self.layout.iter().position(is_same_kind);
        match (input, old) {
            (Input::Characters(new), Some(old)) => {
                if let Input::Characters(all) = &mut self.layout[old] {
                    let is_new =
                        |c: &Character| new.iter().all(|n| (n.code, n.level) != (c.code, c.level));
                    all.retain(is_new);
                    all.extend(new);
                    all.truncate(MOST_CHARACTERS);
                }
            }
            (input @ (Input::Characters(_) | Input::LayoutInKeymap(_)), old) => {
                if let Some(old) = old {
                    self.layout.remove(old);
                }
                self.layout.push(input);
            }
            // The others replace everything.
            (input, _) => self.layout = vec![input],
        }
    }

    /// Gives it to the desktop, unless they may only watch.
    fn pass_on(&mut self, input: Input) {
        if !self.is_allowed() {
            return;
        }
        let is_new = match input {
            Input::Key { .. } | Input::Text(_) | Input::Button { .. } => {
                self.viewers.types(self.id)
            }
            _ => false,
        };
        if is_new {
            for layout in &self.layout {
                let _ = self.input.send(layout.clone());
            }
        }
        // This only fails while the desktop is ending.
        let _ = self.input.send(input);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.let_go();
        self.controllers.gamepads.remove(self.id, None);
    }
}
