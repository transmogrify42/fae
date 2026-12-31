//! Some services exist once for each person, and their desktops share them: the store for passwords,
//! and what searches their files. A second store wouldn't start beside the first, and programs such as
//! Chrome would wait for it. A second search would read all files again. So this passes everything that
//! programs ask on to the one that runs.

use futures_util::StreamExt;
use futures_util::future::select;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::os::fd::{AsFd, OwnedFd};
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use zbus::connection::Builder as Bus;
use zbus::fdo::RequestNameFlags as Flag;
use zbus::message::{Builder, Flags, Type};
use zbus::zvariant::OwnedObjectPath;
use zbus::{Connection, MatchRule, Message, MessageStream, Proxy, Task, block_on, fdo};

const NAMES: [&str; 3] = [
    "org.freedesktop.secrets",
    // GNOME's search has two names.
    "org.freedesktop.Tracker3.Miner.Files",
    "org.freedesktop.LocalSearch3",
];
const BUS: &str = "org.freedesktop.DBus";

/// Shows the window that asks for a password.
const PROMPTER: &str = "org.gnome.keyring.SystemPrompter";

/// Opens a message bus.
type Open = Arc<dyn Fn() -> zbus::Result<Bus<'static>> + Send + Sync>;

/// Passes on for as long as these are kept. The desktop starts what doesn't run yet by itself.
pub fn pass_on(desktop: &str) -> Vec<Task<()>> {
    let address = desktop.to_owned();
    let desktop: Open = Arc::new(move || Bus::address(address.as_str()));
    let persons: Open = Arc::new(Bus::session);
    let pass_on = |name| {
        let windows = Windows::new(&desktop, &persons);
        let start = Passing::start(name, &desktop, &persons, Some(windows), Flag::DoNotQueue);
        block_on(start).unwrap_or_else(|reason| {
            log!("Programs may not find {name}: {reason}");
            None
        })
    };
    NAMES.into_iter().filter_map(pass_on).collect()
}

/// Questions for a password belong to the desktop where a program needs it. But the store asks them on
/// the bus where it runs itself, and so in another session. Fae takes them over there, only while a
/// program from here waits for an answer. The password in them is encrypted.
struct Windows {
    desktop: Open,
    persons: Open,
    taken: Weak<Task<()>>,
}

impl Windows {
    fn new(desktop: &Open, persons: &Open) -> Self {
        Self {
            desktop: Arc::clone(desktop),
            persons: Arc::clone(persons),
            taken: Weak::new(),
        }
    }

    /// They come here until what this returns is dropped. The one before gets them back then.
    fn take(&mut self) -> Taking<'_> {
        Box::pin(async {
            if let Some(taken) = self.taken.upgrade() {
                return Some(taken);
            }
            let how = Flag::ReplaceExisting;
            let taken = Passing::start(PROMPTER, &self.persons, &self.desktop, None, how).await;
            let taken = taken.unwrap_or_else(|reason| {
                log!("A question for a password may be shown in another session: {reason}");
                None
            });
            let taken = Arc::new(taken?);
            self.taken = Arc::downgrade(&taken);
            Some(taken)
        })
    }
}

/// It has a name because passing on questions is a part of passing on.
type Taking<'a> = Pin<Box<dyn Future<Output = Option<Arc<Task<()>>>> + Send + 'a>>;

/// Whether the store may ask for a password because of this. It can do that with everything that needs
/// what is locked.
async fn may_ask(call: &Message, store: &Connection) -> bool {
    const PROMPT: &str = "org.freedesktop.Secret.Prompt";
    const PORTAL: &str = "org.freedesktop.impl.portal.Secret";
    let header = call.header();
    let interface = header.interface();
    let interface = interface.map_or("", |interface| interface.as_str());
    match interface {
        PROMPT | PORTAL => true,
        _ if interface.starts_with("org.freedesktop.Secret.") => {
            is_locked(store).await.unwrap_or(true)
        }
        _ => false,
    }
}

async fn is_locked(store: &Connection) -> zbus::Result<bool> {
    const STORE: &str = "org.freedesktop.secrets";
    let place = "/org/freedesktop/secrets";
    let all = Proxy::new(store, STORE, place, "org.freedesktop.Secret.Service").await?;
    let all: Vec<OwnedObjectPath> = all.get_property("Collections").await?;
    for one in all {
        let one = Proxy::new(store, STORE, one, "org.freedesktop.Secret.Collection").await?;
        if one.get_property("Locked").await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A question that has no answer yet, with where the answer goes, and what is needed until then.
struct Asked {
    call: Message,
    to: Connection,
    _windows: Option<Arc<Task<()>>>,
}

type Waiting = Arc<Mutex<HashMap<NonZeroU32, Asked>>>;

/// Offers a service of one bus on another.
struct Passing {
    name: &'static str,
    here: Connection,
    there: Open,
    /// What the service has asked programs, which only `here` hears the answers to.
    asked_back: Waiting,
    windows: Option<Windows>,
}

impl Passing {
    /// None if there is no such service that runs.
    async fn start(
        name: &'static str,
        here: &Open,
        there: &Open,
        windows: Option<Windows>,
        how: Flag,
    ) -> zbus::Result<Option<Task<()>>> {
        let Ok(first) = there()?.build().await else {
            return Ok(None);
        };
        let ends = MessageStream::from(&first);
        let names = fdo::DBusProxy::new(&first).await?;
        names
            .add_match_rule(owners()?.arg(0, name)?.build())
            .await?;
        if !names.name_has_owner(name.try_into()?).await? {
            return Ok(None);
        }
        let here = here()?.build().await?;
        let messages = MessageStream::from(&here);
        let names = fdo::DBusProxy::new(&here).await?;
        names.add_match_rule(owners()?.build()).await?;
        here.request_name_with_flags(name, how | Flag::DoNotQueue)
            .await?;
        let mut passing = Self {
            name,
            here: here.clone(),
            there: Arc::clone(there),
            asked_back: Waiting::default(),
            windows,
        };
        let work = async move {
            let end = Box::pin(ended(name, ends));
            select(Box::pin(passing.listen(messages)), end).await;
            // Now the desktop may start its own.
            let _ = passing.here.release_name(name).await;
        };
        Ok(Some(here.executor().spawn(work, name)))
    }

    async fn listen(&mut self, mut messages: MessageStream) {
        let mut programs = HashMap::new();
        while let Some(Ok(message)) = messages.next().await {
            match message.message_type() {
                Type::Signal => {
                    if let Some(name) = who_left(&message) {
                        programs.remove(&name);
                    }
                }
                Type::MethodCall => {
                    if let Err(reason) = self.hear(&mut programs, &message).await {
                        refuse(&self.here, &message, self.name, &reason).await;
                    }
                }
                Type::MethodReturn | Type::Error => {
                    if let Err(reason) = give_answer(&message, &self.asked_back).await {
                        log!("{} didn't get an answer: {reason}", self.name);
                    }
                }
            }
        }
    }

    async fn hear(
        &mut self,
        programs: &mut HashMap<String, Asking>,
        call: &Message,
    ) -> zbus::Result<()> {
        let header = call.header();
        let program = header.sender().ok_or(zbus::Error::MissingField)?.as_str();
        if !programs.contains_key(program) {
            let new = Asking::start(self, program.to_owned()).await?;
            programs.insert(program.to_owned(), new);
        }
        let asking = &programs[program];
        let windows = match &mut self.windows {
            Some(windows) if may_ask(call, &asking.there.service).await => windows.take().await,
            _ => None,
        };
        asking.ask(call, windows).await
    }
}

async fn refuse(to: &Connection, call: &Message, name: &str, reason: &zbus::Error) {
    let why = fdo::Error::Failed(format!("{name} doesn't answer: {reason}"));
    let _ = to.reply_dbus_error(&call.header(), why).await;
}

/// Who has which name on a bus.
fn owners() -> zbus::Result<zbus::match_rule::Builder<'static>> {
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(BUS)?;
    rule.member("NameOwnerChanged")
}

async fn ended(name: &str, mut messages: MessageStream) {
    while let Some(Ok(message)) = messages.next().await {
        if who_left(&message).is_some_and(|left| left == name) {
            return;
        }
    }
}

fn who_left(signal: &Message) -> Option<String> {
    let is_about_owners = signal.header().member()?.as_str() == "NameOwnerChanged";
    let body = signal.body();
    let (name, _, new) = body.deserialize::<(String, String, String)>().ok()?;
    (is_about_owners && new.is_empty()).then_some(name)
}

/// One program that asks. Services tell programs apart by their connection, and forget what they
/// opened for one when that ends. So each has its own.
struct Asking {
    there: There,
    here: Connection,
    _listening: Task<()>,
}

/// The program's side at the service.
#[derive(Clone)]
struct There {
    name: &'static str,
    service: Connection,
    waiting: Waiting,
    /// Questions for a password that are open, by their path.
    questions: Arc<Mutex<HashMap<String, Arc<Task<()>>>>>,
}

impl Asking {
    async fn start(passing: &Passing, program: String) -> zbus::Result<Self> {
        let service = (passing.there)()?.build().await?;
        let messages = MessageStream::from(&service);
        let news = MatchRule::builder().msg_type(Type::Signal);
        let news = news.sender(passing.name)?.build();
        let names = fdo::DBusProxy::new(&service).await?;
        names.add_match_rule(news).await?;
        let there = There {
            name: passing.name,
            service: service.clone(),
            waiting: Waiting::default(),
            questions: Arc::default(),
        };
        let here = passing.here.clone();
        let asked_back = Arc::clone(&passing.asked_back);
        let work = there
            .clone()
            .listen(here.clone(), program, asked_back, messages);
        Ok(Self {
            there,
            here,
            _listening: service.executor().spawn(work, "answers"),
        })
    }

    async fn ask(&self, call: &Message, windows: Option<Arc<Task<()>>>) -> zbus::Result<()> {
        let there = &self.there;
        let path = call.header().path().map(ToString::to_string);
        // This one is answered at once, and says later how it went.
        let is_later = call
            .header()
            .member()
            .is_some_and(|member| member == "Prompt");
        if let (true, Some(windows), Some(path)) = (is_later, &windows, path) {
            lock(&there.questions).insert(path, Arc::clone(windows));
        }
        pass_call(
            call,
            there.name,
            &there.service,
            &there.waiting,
            &self.here,
            windows,
        )
        .await
    }
}

impl There {
    async fn listen(
        self,
        here: Connection,
        program: String,
        asked_back: Waiting,
        mut messages: MessageStream,
    ) {
        while let Some(Ok(message)) = messages.next().await {
            let done = match message.message_type() {
                Type::Signal => self.pass_news(&message, &here, &program).await,
                // Whoever shows a window tells the store like this what someone typed.
                Type::MethodCall => {
                    let to = &self.service;
                    let asked = pass_call(&message, &program, &here, &asked_back, to, None).await;
                    if let Err(reason) = &asked {
                        refuse(to, &message, &program, reason).await;
                    }
                    asked
                }
                Type::MethodReturn | Type::Error => give_answer(&message, &self.waiting).await,
            };
            if let Err(reason) = done {
                log!("A program didn't get an answer: {reason}");
            }
        }
    }

    async fn pass_news(
        &self,
        signal: &Message,
        here: &Connection,
        program: &str,
    ) -> zbus::Result<()> {
        let header = signal.header();
        let (Some(path), Some(interface), Some(member)) =
            (header.path(), header.interface(), header.member())
        else {
            return Ok(());
        };
        // The bus has news of its own.
        if interface == BUS {
            return Ok(());
        }
        let new = Message::signal(path, interface, member)?.destination(program)?;
        here.send(&with_body_of(signal, new)?).await?;
        if member == "Completed" {
            lock(&self.questions).remove(path.as_str());
        }
        Ok(())
    }
}

/// Passes a question on to `name`, and remembers that the answer goes to `from`.
async fn pass_call(
    call: &Message,
    name: &str,
    to: &Connection,
    waiting: &Waiting,
    from: &Connection,
    windows: Option<Arc<Task<()>>>,
) -> zbus::Result<()> {
    let header = call.header();
    let (Some(path), Some(member)) = (header.path(), header.member()) else {
        return Err(zbus::Error::MissingField);
    };
    let mut new = Message::method_call(path, member)?.destination(name)?;
    if let Some(interface) = header.interface() {
        new = new.interface(interface)?;
    }
    let flags = call.primary_header().flags();
    for flag in [Flags::NoReplyExpected, Flags::AllowInteractiveAuth] {
        if flags.contains(flag) {
            new = new.with_flags(flag)?;
        }
    }
    let new = with_body_of(call, new)?;
    if !flags.contains(Flags::NoReplyExpected) {
        let asked = Asked {
            call: call.clone(),
            to: from.clone(),
            _windows: windows,
        };
        lock(waiting).insert(new.primary_header().serial_num(), asked);
    }
    to.send(&new).await
}

async fn give_answer(answer: &Message, waiting: &Waiting) -> zbus::Result<()> {
    let header = answer.header();
    let asked = header.reply_serial();
    // The others are for Fae itself.
    let Some(asked) = asked.and_then(|number| lock(waiting).remove(&number)) else {
        return Ok(());
    };
    let call = asked.call.header();
    let new = match header.error_name() {
        Some(name) => Message::error(&call, name)?,
        None => Message::method_return(&call)?,
    };
    asked.to.send(&with_body_of(answer, new)?).await
}

fn with_body_of(message: &Message, new: Builder<'_>) -> zbus::Result<Message> {
    let body = message.body();
    let new = new.endian(message.primary_header().endian_sig().into());
    // Such as pipes for the answer.
    let files = body
        .data()
        .fds()
        .iter()
        .map(|file| file.as_fd().try_clone_to_owned());
    let files = files.collect::<Result<Vec<OwnedFd>, _>>()?;
    // SAFETY: the bytes are from a message that was read, with the same signature, byte order and
    // files.
    unsafe {
        new.build_raw_body(
            body.data(),
            body.signature().clone(),
            files.into_iter().map(Into::into).collect(),
        )
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().expect("nothing panics with it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use zbus::zvariant::OwnedFd as File;

    const NAME: &str = "org.freedesktop.secrets";

    struct Service;

    #[zbus::interface(name = "test.Service")]
    impl Service {
        async fn write(
            &self,
            text: &str,
            to: File,
            #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>,
        ) -> fdo::Result<u32> {
            use std::io::Write;
            if text.is_empty() {
                return Err(fdo::Error::InvalidArgs("Nothing to write".into()));
            }
            let mut to = std::fs::File::from(OwnedFd::from(to));
            to.write_all(text.as_bytes()).unwrap();
            Self::wrote(&emitter, text).await?;
            Ok(text.len() as u32)
        }

        #[zbus(signal)]
        async fn wrote(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            text: &str,
        ) -> zbus::Result<()>;
    }

    struct TestBus(Child, String);

    impl TestBus {
        fn start() -> Self {
            use std::io::{BufRead, BufReader};
            let mut bus = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut address = String::new();
            let output = bus.stdout.take().unwrap();
            BufReader::new(output).read_line(&mut address).unwrap();
            Self(bus, address.trim().to_owned())
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn programs_reach_the_service_of_another_bus_until_it_ends() {
        let (persons, desktop) = (TestBus::start(), TestBus::start());
        let address = persons.1.clone();
        let open: Open = Arc::new(move || Bus::address(address.as_str()));
        let address = desktop.1.clone();
        let here: Open = Arc::new(move || Bus::address(address.as_str()));
        block_on(async {
            let start = || Passing::start(NAME, &here, &open, None, Flag::DoNotQueue);
            assert!(start().await.unwrap().is_none());

            let service = open().unwrap().serve_at("/test", Service).unwrap();
            let service = service.name(NAME).unwrap().build().await.unwrap();
            let _passing = start().await.unwrap().unwrap();

            let program = Bus::address(desktop.1.as_str())
                .unwrap()
                .build()
                .await
                .unwrap();
            let proxy = zbus::Proxy::new(&program, NAME, "/test", "test.Service")
                .await
                .unwrap();
            let mut wrote = proxy.receive_signal("Wrote").await.unwrap();
            let (mut from, to) = std::io::pipe().unwrap();
            let to = File::from(OwnedFd::from(to));
            let length: u32 = proxy.call("Write", &("Hello", to)).await.unwrap();
            assert_eq!(length, 5);
            let mut text = String::new();
            std::io::Read::read_to_string(&mut from, &mut text).unwrap();
            assert_eq!(text, "Hello");
            let signal = wrote.next().await.unwrap();
            assert_eq!(signal.body().deserialize::<&str>().unwrap(), "Hello");

            let to = File::from(OwnedFd::from(std::io::pipe().unwrap().1));
            let refused = proxy.call::<_, _, u32>("Write", &("", to)).await;
            let reason = refused.unwrap_err().to_string();
            assert!(reason.contains("Nothing to write"), "{reason}");

            drop(service);
            let names = fdo::DBusProxy::new(&program).await.unwrap();
            for _ in 0..100 {
                if !names
                    .name_has_owner(NAME.try_into().unwrap())
                    .await
                    .unwrap()
                {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            panic!("the name is still taken");
        });
    }
}
