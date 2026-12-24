//! Printing on the person's own computer. Apps think that this is CUPS, so nothing has to be
//! installed or set up. The server's own printers are still there, if it has any: what isn't about
//! our printer goes to the CUPS that apps would have asked without this.

mod http;
mod ipp;
mod printer;

use super::account::account;
use super::sockets::Socket;
use super::viewers::Viewers;
use http::{Body, Head};
use ipp::{Answer, Request};
use printer::{PRINTER_NAME, operation};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UnixListener, UnixStream};
use tokio::sync::oneshot;
use tokio::task::LocalSet;

/// The largest document, in bytes.
const LARGEST: u64 = 1 << 30;

/// The longest list of attributes.
const LONGEST: usize = 1 << 20;

/// How many documents to remember, for apps that ask what has become of theirs.
const REMEMBERED: usize = 50;

/// The number of our first document. Those of the server's own printers are far lower.
const FIRST: i32 = 1 << 30;

mod status {
    pub const OK: u16 = 0;
    pub const BAD_REQUEST: u16 = 0x400;
    pub const NOT_FOUND: u16 = 0x406;
    pub const TOO_LARGE: u16 = 0x408;
    pub const UNKNOWN_FORMAT: u16 = 0x40a;
    pub const UNKNOWN_OPERATION: u16 = 0x501;
    pub const NOT_ACCEPTING: u16 = 0x506;
}

/// Serves the apps until it is dropped.
pub struct Printing {
    socket: Socket,
    /// Both are None only while this ends.
    end: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Printing {
    /// `folder` is one that only this person can open.
    pub fn start(folder: &Path, viewers: Viewers) -> io::Result<Self> {
        let (socket, listener) = Socket::bind(folder, "printing")?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (end, ending) = oneshot::channel();
        let folder = folder.to_owned();
        let thread = std::thread::Builder::new()
            .name("printing".into())
            .spawn(move || {
                let office = Rc::new(Office {
                    viewers,
                    folder,
                    others: Others::find(),
                    started: Instant::now(),
                    jobs: RefCell::default(),
                });
                let tasks = LocalSet::new();
                tasks.spawn_local(async move {
                    match UnixListener::from_std(listener) {
                        Ok(listener) => office.accept(listener).await,
                        Err(reason) => log!("Apps can't print: {reason}"),
                    }
                });
                // This only fails when the desktop ends.
                let _ = runtime.block_on(tasks.run_until(ending));
            })?;
        Ok(Self {
            socket,
            end: Some(end),
            thread: Some(thread),
        })
    }

    /// What apps need in CUPS_SERVER.
    pub fn server(&self) -> &Path {
        &self.socket.path
    }
}

impl Drop for Printing {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The CUPS that apps would have asked without this.
enum Others {
    Local(PathBuf),
    /// With its port.
    Remote(String),
}

trait Stream: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Stream for T {}

impl Others {
    /// In the same places where CUPS's own programs look.
    fn find() -> Self {
        let own = std::env::home_dir().map(|home| home.join(".cups/client.conf"));
        let files = own.into_iter().chain(["/etc/cups/client.conf".into()]);
        let in_file = files.into_iter().find_map(|file| {
            let text = std::fs::read_to_string(file).ok()?;
            let mut lines = text.lines().map(str::split_whitespace);
            lines.find_map(|mut words| {
                let is_it = words.next()?.eq_ignore_ascii_case("ServerName");
                words.next().filter(|_| is_it).map(str::to_owned)
            })
        });
        let name = std::env::var("CUPS_SERVER").ok().or(in_file);
        Self::named(name.as_deref().unwrap_or("/run/cups/cups.sock"))
    }

    fn named(name: &str) -> Self {
        if name.starts_with('/') {
            return Self::Local(name.into());
        }
        // It can say which version of IPP that server speaks.
        let name = name.split('/').next().unwrap_or_default();
        let has_port = name
            .rsplit_once(':')
            .is_some_and(|(host, _)| !host.contains(':') || host.ends_with(']'));
        Self::Remote(if has_port {
            name.into()
        } else {
            format!("{name}:631")
        })
    }

    async fn connect(&self) -> io::Result<Box<dyn Stream>> {
        Ok(match self {
            Self::Local(path) => Box::new(UnixStream::connect(path).await?),
            Self::Remote(address) => Box::new(TcpStream::connect(address).await?),
        })
    }
}

struct Job {
    number: i32,
    title: String,
    state: State,
    started: SystemTime,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// The document is on its way.
    Waiting = 5,
    Cancelled = 7,
    Failed = 8,
    Done = 9,
}

struct Office {
    viewers: Viewers,
    folder: PathBuf,
    others: Others,
    started: Instant,
    jobs: RefCell<VecDeque<Job>>,
}

type App = BufReader<UnixStream>;

impl Office {
    async fn accept(self: Rc<Self>, listener: UnixListener) {
        while let Ok((stream, _)) = listener.accept().await {
            let office = Rc::clone(&self);
            tokio::task::spawn_local(async move {
                // Apps go whenever they want.
                let _ = office.serve(BufReader::new(stream)).await;
            });
        }
    }

    async fn serve(&self, mut app: App) -> io::Result<()> {
        while let Some(head) = Head::read(&mut app).await? {
            if head.get("expect").is_some() {
                app.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
            }
            let (method, path) = head.words();
            if method == "GET" && path == format!("/printers/{PRINTER_NAME}.ppd") {
                let ppd = printer::ppd();
                let kind = "application/vnd.cups-ppd";
                http::answer(&mut app, "200 OK", kind, ppd.as_bytes()).await?;
                continue;
            }
            let mut body = Body::new(&head, &mut app)?;
            let mut start = Vec::new();
            let mut read = None;
            if method == "POST" && head.get("content-type") == Some("application/ipp") {
                while read.is_none() && start.len() < LONGEST {
                    let Some(piece) = body.next().await? else {
                        break;
                    };
                    start.extend(piece);
                    read = Request::read(&start);
                }
            }
            let answer = match read {
                Some((request, end)) if is_ours(&request) => {
                    self.answer(&request, &start[end..], &mut body).await?
                }
                Some((request, _)) if adds_ours(&request) => {
                    start.extend(body.rest(LONGEST).await?);
                    let theirs = self.ask_others(&head, &start).await;
                    // Without another CUPS, this is the only printer.
                    self.add_ours(&request, theirs.ok())
                }
                _ => return self.pass_on(&head, &start, body).await,
            };
            http::answer(&mut app, "200 OK", "application/ipp", &answer).await?;
        }
        Ok(())
    }

    /// Adds our printer or its documents to what others have.
    fn add_ours(&self, request: &Request, theirs: Option<Vec<u8>>) -> Vec<u8> {
        if request.operation == operation::GET_DEFAULT
            && let Some(theirs) = theirs.clone().and_then(Answer::from)
        {
            return theirs.end();
        }
        let answer = theirs.and_then(Answer::from);
        let answer = answer.unwrap_or_else(|| Answer::to(request, status::OK));
        if request.operation == operation::GET_JOBS {
            return self.tell_jobs(request, answer);
        }
        printer::describe(answer, self.seconds()).end()
    }

    fn tell_jobs(&self, request: &Request, mut answer: Answer) -> Vec<u8> {
        let which = request.text("which-jobs");
        let wants_done = which.is_some_and(|which| which != "not-completed");
        for job in self.jobs.borrow().iter() {
            if wants_done || job.state == State::Waiting {
                answer = describe(answer, job);
            }
        }
        answer.end()
    }

    fn seconds(&self) -> i32 {
        i32::try_from(self.started.elapsed().as_secs()).unwrap_or(i32::MAX)
    }

    /// `start` is what has arrived of the document.
    async fn answer(
        &self,
        request: &Request,
        start: &[u8],
        body: &mut Body<'_, UnixStream>,
    ) -> io::Result<Vec<u8>> {
        if ![operation::PRINT_JOB, operation::SEND_DOCUMENT].contains(&request.operation) {
            body.rest(LONGEST).await?;
        }
        let end = |status| Ok(Answer::to(request, status).end());
        match request.operation {
            operation::GET_PRINTER => {
                let answer = Answer::to(request, status::OK);
                Ok(printer::describe(answer, self.seconds()).end())
            }
            operation::VALIDATE_JOB => end(status::OK),
            operation::PRINT_JOB => {
                let number = self.begin(request);
                self.print(request, number, start, body).await
            }
            operation::CREATE_JOB => {
                let number = self.begin(request);
                Ok(self.tell_job(request, number, status::OK))
            }
            operation::SEND_DOCUMENT => match job_number(request) {
                Some(number) if self.state(number) == Some(State::Waiting) => {
                    self.print(request, number, start, body).await
                }
                _ => {
                    while body.next().await?.is_some() {}
                    end(status::NOT_FOUND)
                }
            },
            operation::CANCEL_JOB => {
                if let Some(number) = job_number(request)
                    && self.state(number) == Some(State::Waiting)
                {
                    self.set(number, State::Cancelled);
                }
                end(status::OK)
            }
            operation::GET_JOB => Ok(match job_number(request) {
                Some(number) if self.state(number).is_some() => {
                    self.tell_job(request, number, status::OK)
                }
                _ => return end(status::NOT_FOUND),
            }),
            operation::GET_JOBS => Ok(self.tell_jobs(request, Answer::to(request, status::OK))),
            _ => end(status::UNKNOWN_OPERATION),
        }
    }

    /// Returns the number of a new document.
    fn begin(&self, request: &Request) -> i32 {
        let mut jobs = self.jobs.borrow_mut();
        let number = jobs.back().map_or(FIRST, |job| job.number + 1);
        if jobs.len() == REMEMBERED {
            jobs.pop_front();
        }
        let title = request.text("job-name").unwrap_or_default();
        jobs.push_back(Job {
            number,
            title: if title.is_empty() {
                "Document".into()
            } else {
                title
            },
            state: State::Waiting,
            started: SystemTime::now(),
        });
        number
    }

    fn state(&self, number: i32) -> Option<State> {
        let jobs = self.jobs.borrow();
        let job = jobs.iter().find(|job| job.number == number)?;
        Some(job.state)
    }

    fn set(&self, number: i32, state: State) {
        let mut jobs = self.jobs.borrow_mut();
        if let Some(job) = jobs.iter_mut().find(|job| job.number == number) {
            job.state = state;
        }
    }

    fn tell_job(&self, request: &Request, number: i32, status: u16) -> Vec<u8> {
        let mut answer = Answer::to(request, status);
        for job in self.jobs.borrow().iter().filter(|job| job.number == number) {
            answer = describe(answer, job);
        }
        answer.end()
    }

    /// Keeps the document until the person's computer has it.
    async fn print(
        &self,
        request: &Request,
        number: i32,
        start: &[u8],
        body: &mut Body<'_, UnixStream>,
    ) -> io::Result<Vec<u8>> {
        let path = self.folder.join(format!("print-{number}"));
        let kept = keep(&path, start, body).await;
        // The app only listens once it has sent everything.
        while body.next().await?.is_some() {}
        let title = {
            let jobs = self.jobs.borrow();
            let job = jobs.iter().find(|job| job.number == number);
            job.map(|job| job.title.clone()).unwrap_or_default()
        };
        let status = match kept {
            Ok(bytes) if self.state(number) == Some(State::Waiting) => {
                if self.viewers.print(&title, &path, bytes) {
                    status::OK
                } else {
                    status::NOT_ACCEPTING
                }
            }
            Ok(_) => status::BAD_REQUEST,
            Err(status) => status,
        };
        let is_done = status == status::OK;
        self.set(number, if is_done { State::Done } else { State::Failed });
        if !is_done {
            let _ = std::fs::remove_file(&path);
        }
        Ok(self.tell_job(request, number, status))
    }

    async fn ask_others(&self, head: &Head, body: &[u8]) -> io::Result<Vec<u8>> {
        let mut others = BufReader::new(self.others.connect().await?);
        others
            .write_all(&request_to_others(head).into_bytes())
            .await?;
        send_chunk(&mut others, body).await?;
        send_chunk(&mut others, &[]).await?;
        loop {
            let head = Head::read(&mut others).await?;
            let head = head.ok_or(ErrorKind::UnexpectedEof)?;
            match head.words().1 {
                "100" => {}
                "200" => return Body::new(&head, &mut others)?.rest(16 * LONGEST).await,
                _ => return Err(io::Error::other(head.first)),
            }
        }
    }

    /// Lets the other CUPS answer, and ends the connection after that.
    async fn pass_on(
        &self,
        head: &Head,
        start: &[u8],
        mut body: Body<'_, UnixStream>,
    ) -> io::Result<()> {
        let Ok(mut others) = self.others.connect().await else {
            while body.next().await?.is_some() {}
            let app = body.stream;
            return http::answer(app, "404 Not Found", "text/plain", b"").await;
        };
        others
            .write_all(&request_to_others(head).into_bytes())
            .await?;
        if !start.is_empty() {
            send_chunk(&mut others, start).await?;
        }
        while let Some(piece) = body.next().await? {
            send_chunk(&mut others, &piece).await?;
        }
        send_chunk(&mut others, &[]).await?;
        tokio::io::copy(&mut others, body.stream).await?;
        body.stream.shutdown().await
    }
}

/// The same request, on a connection of its own.
fn request_to_others(head: &Head) -> String {
    const OURS: [&str; 4] = [
        "content-length",
        "transfer-encoding",
        "expect",
        "connection",
    ];
    let mut text = format!("{}\r\n", head.first);
    for (name, value) in head
        .headers
        .iter()
        .filter(|(name, _)| !OURS.contains(&&**name))
    {
        let _ = write!(text, "{name}: {value}\r\n");
    }
    text + "transfer-encoding: chunked\r\nconnection: close\r\n\r\n"
}

/// The last one is empty.
async fn send_chunk(to: &mut (impl AsyncWrite + Unpin), data: &[u8]) -> io::Result<()> {
    let size = format!("{:x}\r\n", data.len());
    to.write_all(&[size.as_bytes(), data, b"\r\n"].concat())
        .await
}

/// Whether this is about our printer, or a document for it.
fn is_ours(request: &Request) -> bool {
    let last = |name| {
        let address = request.text(name)?;
        address.rsplit('/').next().map(str::to_owned)
    };
    last("printer-uri").is_some_and(|name| name == PRINTER_NAME)
        || last("job-uri").is_some_and(|number| number.parse().is_ok_and(|n: i32| n >= FIRST))
}

/// Whether something about our printer belongs in the answer of the other CUPS.
fn adds_ours(request: &Request) -> bool {
    // Without a printer's name, this is about all of them.
    let is_about_all = || {
        let address = request.text("printer-uri").unwrap_or_default();
        !address.contains("/printers/") && !address.contains("/classes/")
    };
    match request.operation {
        operation::GET_DEFAULT | operation::GET_PRINTERS => true,
        operation::GET_JOBS => is_about_all(),
        _ => false,
    }
}

fn job_number(request: &Request) -> Option<i32> {
    request.number("job-id").or_else(|| {
        let address = request.text("job-uri")?;
        address.rsplit('/').next()?.parse().ok()
    })
}

fn describe(answer: Answer, job: &Job) -> Answer {
    let reason = match job.state {
        State::Waiting => "job-incoming",
        State::Cancelled => "job-canceled-by-user",
        State::Failed => "aborted-by-system",
        State::Done => "job-completed-successfully",
    };
    let started = job.started.duration_since(UNIX_EPOCH).unwrap_or_default();
    let started = i32::try_from(started.as_secs()).unwrap_or(i32::MAX);
    answer
        .group(ipp::JOB)
        .number(ipp::INTEGER, "job-id", job.number)
        .add(
            ipp::URI,
            "job-uri",
            format!("ipp://localhost/jobs/{}", job.number),
        )
        .add(ipp::URI, "job-printer-uri", printer::address())
        .add(ipp::NAME, "job-name", &job.title)
        .add(ipp::NAME, "job-originating-user-name", &account().name)
        .number(ipp::INTEGER, "time-at-creation", started)
        .number(ipp::ENUM, "job-state", job.state as i32)
        .add(ipp::KEYWORD, "job-state-reasons", reason)
}

/// Writes a document to a file. Returns its size, or what to tell the app.
async fn keep(path: &Path, start: &[u8], body: &mut Body<'_, UnixStream>) -> Result<u64, u16> {
    const FAILED: u16 = 0x500;
    let failed = |reason: io::Error| {
        log!("Can't keep a document for printing: {reason}");
        FAILED
    };
    let mut start = start.to_vec();
    while start.len() < 4 {
        match body.next().await.map_err(failed)? {
            Some(piece) => start.extend(piece),
            None => return Err(status::UNKNOWN_FORMAT),
        }
    }
    if !start.starts_with(b"%PDF") {
        return Err(status::UNKNOWN_FORMAT);
    }
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options.open(path).map_err(failed)?;
    let mut bytes = 0;
    let mut piece = Some(start);
    while let Some(data) = piece {
        bytes += data.len() as u64;
        if bytes > LARGEST {
            return Err(status::TOO_LARGE);
        }
        file.write_all(&data).map_err(failed)?;
        piece = body.next().await.map_err(failed)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_servers_are_found_like_cups_finds_them() {
        let named = |name| match Others::named(name) {
            Others::Local(path) => path.display().to_string(),
            Others::Remote(address) => address,
        };
        assert_eq!(named("/run/cups/cups.sock"), "/run/cups/cups.sock");
        assert_eq!(named("print.example.com"), "print.example.com:631");
        assert_eq!(named("10.1.2.3:80/version=1.1"), "10.1.2.3:80");
        assert_eq!(named("[::1]"), "[::1]:631");
        assert_eq!(named("[::1]:80"), "[::1]:80");
    }
}
