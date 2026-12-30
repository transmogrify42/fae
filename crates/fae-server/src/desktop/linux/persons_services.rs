//! Some services exist once for each person, and their desktops share them: the store for passwords,
//! and what searches their files. A second store wouldn't start beside the first, and programs such as
//! Chrome would wait for it. A second search would read all files again. So this passes everything that
//! programs ask on to the one that runs.

use futures_util::StreamExt;
use futures_util::future::{Either, select};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex};
use zbus::connection::Builder as Bus;
use zbus::message::{Builder, Flags, Type};
use zbus::{Connection, MatchRule, Message, MessageStream, Task, block_on, fdo};

const NAMES: [&str; 3] = [
    "org.freedesktop.secrets",
    // GNOME's search has two names.
    "org.freedesktop.Tracker3.Miner.Files",
    "org.freedesktop.LocalSearch3",
];
const BUS: &str = "org.freedesktop.DBus";

type Asked = Arc<Mutex<HashMap<NonZeroU32, Message>>>;
/// Opens the person's message bus.
type Persons = Arc<dyn Fn() -> zbus::Result<Bus<'static>> + Send + Sync>;

/// Passes on for as long as these are kept. The desktop starts what doesn't run yet by itself.
pub fn pass_on(desktop: &str) -> Vec<Task<()>> {
    let persons: Persons = Arc::new(Bus::session);
    let pass_on = |name| match block_on(Passing::start(name, desktop, Arc::clone(&persons))) {
        Ok(task) => task,
        Err(reason) => {
            log!("Programs may not find {name}: {reason}");
            None
        }
    };
    NAMES.into_iter().filter_map(pass_on).collect()
}

struct Passing {
    name: &'static str,
    desktop: Connection,
    persons: Persons,
}

impl Passing {
    /// None if the person has no such service that runs.
    async fn start(
        name: &'static str,
        desktop: &str,
        persons: Persons,
    ) -> zbus::Result<Option<Task<()>>> {
        let Ok(first) = persons()?.build().await else {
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
        let desktop = Bus::address(desktop)?.build().await?;
        let messages = MessageStream::from(&desktop);
        let names = fdo::DBusProxy::new(&desktop).await?;
        names.add_match_rule(owners()?.build()).await?;
        desktop.request_name(name).await?;
        let passing = Self {
            name,
            desktop: desktop.clone(),
            persons,
        };
        let work = async move {
            let (listen, end) = (passing.listen(messages), ended(name, ends));
            if let Either::Right(_) = select(Box::pin(listen), Box::pin(end)).await {
                // Now the desktop may start its own.
                let _ = passing.desktop.release_name(name).await;
            }
        };
        Ok(Some(desktop.executor().spawn(work, name)))
    }

    async fn listen(&self, mut messages: MessageStream) {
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
                        let why = format!("{} doesn't answer: {reason}", self.name);
                        let why = fdo::Error::Failed(why);
                        let _ = self.desktop.reply_dbus_error(&message.header(), why).await;
                    }
                }
                _ => {}
            }
        }
    }

    async fn hear(
        &self,
        programs: &mut HashMap<String, Asking>,
        call: &Message,
    ) -> zbus::Result<()> {
        let header = call.header();
        let program = header.sender().ok_or(zbus::Error::MissingField)?.as_str();
        if !programs.contains_key(program) {
            let new = Asking::start(self, program.to_owned()).await?;
            programs.insert(program.to_owned(), new);
        }
        programs[program].ask(call).await
    }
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
    name: &'static str,
    service: Connection,
    asked: Asked,
    _answers: Task<()>,
}

impl Asking {
    async fn start(passing: &Passing, program: String) -> zbus::Result<Self> {
        let service = (passing.persons)()?.build().await?;
        let answers = MessageStream::from(&service);
        let news = MatchRule::builder().msg_type(Type::Signal);
        let news = news.sender(passing.name)?.build();
        fdo::DBusProxy::new(&service)
            .await?
            .add_match_rule(news)
            .await?;
        let asked = Asked::default();
        let work = answer(
            passing.desktop.clone(),
            program,
            answers,
            Arc::clone(&asked),
        );
        let answers = service.executor().spawn(work, "answers");
        Ok(Self {
            name: passing.name,
            service,
            asked,
            _answers: answers,
        })
    }

    async fn ask(&self, call: &Message) -> zbus::Result<()> {
        let header = call.header();
        let (Some(path), Some(member)) = (header.path(), header.member()) else {
            return Err(zbus::Error::MissingField);
        };
        let mut new = Message::method_call(path, member)?.destination(self.name)?;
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
            let number = new.primary_header().serial_num();
            lock(&self.asked).insert(number, call.clone());
        }
        self.service.send(&new).await
    }
}

async fn answer(desktop: Connection, program: String, mut answers: MessageStream, asked: Asked) {
    while let Some(Ok(message)) = answers.next().await {
        match for_program(&message, &program, &asked) {
            Ok(Some(message)) => drop(desktop.send(&message).await),
            Ok(None) => {}
            Err(reason) => log!("A program didn't get an answer: {reason}"),
        }
    }
}

/// None if the program has nothing to do with it.
fn for_program(message: &Message, program: &str, asked: &Asked) -> zbus::Result<Option<Message>> {
    let header = message.header();
    let call = header.reply_serial();
    let call = call.and_then(|number| lock(asked).remove(&number));
    let new = match (header.message_type(), call) {
        (Type::MethodReturn, Some(call)) => Message::method_return(&call.header())?,
        (Type::Error, Some(call)) => {
            let name = header.error_name().ok_or(zbus::Error::MissingField)?;
            Message::error(&call.header(), name)?
        }
        (Type::Signal, _) => {
            let (Some(path), Some(interface), Some(member)) =
                (header.path(), header.interface(), header.member())
            else {
                return Ok(None);
            };
            // The bus has news of its own.
            if interface == BUS {
                return Ok(None);
            }
            Message::signal(path, interface, member)?.destination(program)?
        }
        _ => return Ok(None),
    };
    with_body_of(message, new).map(Some)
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

fn lock(asked: &Asked) -> std::sync::MutexGuard<'_, HashMap<NonZeroU32, Message>> {
    asked.lock().expect("nothing panics with it")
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
        let open: Persons = Arc::new(move || Bus::address(address.as_str()));
        block_on(async {
            let start = || Passing::start(NAME, &desktop.1, Arc::clone(&open));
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
