//! The window that this starts with: the desktops that someone has opened lately, a field for
//! an address, and what signing in asks them.

use crate::channels::ForChannel;
use crate::connecting::Threads;
use crate::courier;
use crate::identity::{Identity, Proof};
use crate::images;
use crate::kept::{self, Recent};
use crate::network::Network;
use crate::picture::Painter;
use crate::reaching;
use crate::service::{self, Terminal, about_missing, details, title};
use crate::session::{self, Event, Route, Running};
use crate::sound::Speakers;
use crate::ssh::Ssh;
use crate::ssh_questions::Questions;
use crate::themes::{THEMES, Theme};
use crate::ui::{Colors, Screen, bold, cross, ring};
use crate::window::{Happened, attributes};
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::text_edit::TextEditState;
use egui::{
    Align, CentralPanel, Color32, FontId, Frame, Label, Layout, Margin, Mesh, Pos2, Rect, Response,
    RichText, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions,
    Ui, Vec2, WidgetInfo, pos2, vec2,
};
use egui_winit::accesskit_winit;
use fae_protocol::OwnDesktop;
use fae_protocol::link::Place;
use fae_protocol::names::{Address, Which};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use tokio::runtime::Runtime;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// A way to a desktop on this computer.
#[cfg(unix)]
pub type Local = std::os::unix::net::UnixStream;
#[cfg(not(unix))]
pub type Local = std::net::TcpStream;

/// Finds one of them.
pub type FindLocal = fn(Option<&Which>) -> Result<Local, String>;

/// The most that the content takes.
const WIDTH: f32 = 384.0;

/// Narrower windows show no photo.
const ROOM_FOR_PHOTO: f32 = 680.0;

const ON_ACCENT: Color32 = Color32::from_rgb(0x1c, 0x0a, 0x22);

/// The corners of what someone can press or fill in.
const ROUND: f32 = 14.0;

/// Starts a session, whose events have this number.
pub type Begin =
    Box<dyn FnOnce(EventLoopProxy<Happened>, u64, Arc<[ForChannel]>) -> io::Result<Begun> + Send>;

pub struct Begun {
    pub running: Running,
    pub helpers: Helpers,
}

/// What works for a session without waiting for its window.
#[derive(Clone)]
pub struct Helpers {
    pub files: Sender<courier::Wish>,
    pub devices: Threads,
    pub sound: Speakers,
    /// The certificate that they have signed in with.
    pub identity: Option<Arc<Identity>>,
}

pub fn begin(route: impl Route + Send + 'static, identity: Option<Arc<Identity>>) -> Begin {
    Box::new(|proxy, number, channels| {
        let (files, wishes) = channel();
        let (events, for_files) = (proxy.clone(), files.clone());
        let sound = Speakers::new()?;
        let live = sound.clone();
        let faces = {
            let events = proxy.clone();
            crate::faces::watch(move |person, picture| {
                // This only fails after the window has closed.
                let _ = events.send_event(Happened::Session(number, Event::Seen(person, picture)));
            })?
        };
        let devices = Threads::default();
        let for_devices = devices.clone();
        let running = session::start(route, channels, move |event| {
            // None of these waits for the window. How long files take decides how fast they go.
            let event = match event {
                Event::Files(message) => {
                    let _ = for_files.send(courier::Wish::Heard(message));
                    return;
                }
                Event::Sound(lane, number, packet) => {
                    live.play_live(lane, number, packet);
                    return;
                }
                Event::Face(message) => {
                    let _ = faces.send(message);
                    return;
                }
                Event::AtDevice(message) => return for_devices.tell(&message),
                event => event,
            };
            if matches!(event, Event::Connected { .. }) {
                let _ = for_files.send(courier::Wish::Connected);
            }
            // This only fails after the window has closed.
            let _ = events.send_event(Happened::Session(number, event));
        })?;
        courier::start(running.remote.clone(), wishes, move |news| {
            let _ = proxy.send_event(Happened::Files(number, news));
        });
        Ok(Begun {
            running,
            helpers: Helpers {
                files,
                devices,
                sound,
                identity,
            },
        })
    })
}

/// A desktop that someone may open.
pub struct Found {
    pub begin: Begin,
    /// The connection belongs to it, if there is one already.
    pub runtime: Option<Runtime>,
}

/// What signing in needs from the person.
pub enum Question {
    /// Something to read, which needs no answer.
    Banner(String),
    Text {
        text: String,
        is_secret: bool,
    },
    Trust {
        computer: String,
        fingerprint: String,
    },
    /// Whether to go on.
    Confirm(String),
    /// The answer comes from their browser.
    Browser {
        page: String,
        number: String,
    },
    /// Something takes longer than usual, which needs no answer.
    Wait(String),
    Pick {
        desktops: Vec<OwnDesktop<'static>>,
        /// New ones.
        kinds: Vec<String>,
        /// The servers that are missing.
        about: Option<String>,
    },
}

pub enum Answer {
    Text(String),
    Yes,
    /// Its place in the list.
    Desktop(usize),
}

/// What happens while this looks for a desktop.
pub enum Step {
    Asks(Question),
    Found(Result<Found, String>),
}

/// Asks in the window. Once that has given up, all questions fail.
struct Asker {
    number: u64,
    proxy: EventLoopProxy<Happened>,
    answers: Receiver<Answer>,
}

impl Asker {
    fn say(&self, question: Question) {
        let _ = self
            .proxy
            .send_event(Happened::Start(self.number, Step::Asks(question)));
    }

    fn answer(&self) -> Result<Answer, String> {
        let answer = self.answers.recv();
        answer.map_err(|_| "Nobody has answered".into())
    }
}

impl Terminal for Asker {
    fn tell(&mut self, text: &str) {
        self.say(Question::Banner(text.trim().into()));
    }

    fn ask(&mut self, question: &str, is_secret: bool) -> Result<String, String> {
        let text = question.trim().trim_end_matches(':').into();
        self.say(Question::Text { text, is_secret });
        Ok(match self.answer()? {
            Answer::Text(text) => text,
            _ => String::new(),
        })
    }

    fn trusts(&mut self, computer: &str, fingerprint: &str) -> Result<bool, String> {
        self.say(Question::Trust {
            computer: computer.into(),
            fingerprint: fingerprint.into(),
        });
        Ok(matches!(self.answer()?, Answer::Yes))
    }

    fn confirm(&mut self, question: &str) -> Result<bool, String> {
        self.say(Question::Confirm(question.into()));
        Ok(matches!(self.answer()?, Answer::Yes))
    }

    fn sign_in_at(&mut self, page: &str, number: &str) {
        self.say(Question::Browser {
            page: page.into(),
            number: number.into(),
        });
    }

    fn wait(&mut self, text: &str) {
        self.say(Question::Wait(text.into()));
    }

    fn pick(
        &mut self,
        desktops: &[OwnDesktop],
        kinds: &[String],
        missing: &[String],
    ) -> Result<usize, String> {
        let desktops = desktops.iter().cloned().map(OwnDesktop::into_owned);
        self.say(Question::Pick {
            desktops: desktops.collect(),
            kinds: kinds.to_vec(),
            about: about_missing(missing),
        });
        match self.answer()? {
            Answer::Desktop(index) => Ok(index),
            _ => Err("Nobody has chosen a desktop".into()),
        }
    }
}

/// Looks for the desktop on another thread, and tells the window about it.
pub fn find(
    address: Address,
    find_local: FindLocal,
    number: u64,
    proxy: EventLoopProxy<Happened>,
) -> Sender<Answer> {
    let (send, answers) = channel();
    std::thread::spawn(move || {
        let asker = Asker {
            number,
            proxy: proxy.clone(),
            answers,
        };
        let found = find_now(address, find_local, asker);
        let _ = proxy.send_event(Happened::Start(number, Step::Found(found)));
    });
    send
}

fn find_now(address: Address, find_local: FindLocal, mut asker: Asker) -> Result<Found, String> {
    let begin = match address {
        Address::There { .. } => return find_now(reaching::find(address)?, find_local, asker),
        Address::Link(link) => begin(Network::new(link), None),
        Address::OverSsh { computer, desktop } => {
            let questions = Questions::new(Box::new(asker));
            begin(Ssh::new(&computer, desktop.as_ref(), Some(questions)), None)
        }
        Address::Here(desktop) => begin_local(find_local(desktop.as_ref())?),
        Address::Service {
            account,
            place,
            desktop,
        } => {
            return sign_in(
                place,
                account.as_deref(),
                desktop.as_ref(),
                None,
                None,
                &mut asker,
            );
        }
    };
    Ok(Found {
        begin,
        runtime: None,
    })
}

pub fn begin_local(desktop: Local) -> Begin {
    begin(crate::local::Local(Some(desktop)), None)
}

/// Signs in to the managed service, and opens a desktop there.
pub fn sign_in(
    place: Place,
    account: Option<&str>,
    desktop: Option<&Which>,
    proof: Option<Proof>,
    device: Option<Identity>,
    terminal: &mut impl Terminal,
) -> Result<Found, String> {
    // The connection belongs to this runtime, also after it is handed to the session.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't connect: {reason}"))?;
    let device = device.map(Arc::new);
    let identity = match &proof {
        Some(Proof::Certificate(identity)) => Some(Arc::clone(identity)),
        _ => None,
    };
    let sign_in = service::sign_in(place, account, desktop, proof, device, terminal);
    let service = runtime.block_on(sign_in)?;
    Ok(Found {
        begin: begin(service, identity),
        runtime: Some(runtime),
    })
}

/// What someone has done in the window.
pub enum Wish {
    Connect(String),
    Cancel,
}

enum Stage {
    Choosing,
    /// Another program has opened a link.
    Offered,
    /// Nothing to ask at the moment.
    Waiting,
    /// The computer sleeps, and has been told to wake up.
    Waking,
    Asking(Question),
}

pub struct StartWindow {
    window: Arc<Window>,
    painter: Painter,
    screen: Screen,
    photo: Option<TextureHandle>,
    content: Content,
    /// How high the content was the last time.
    height: f32,
}

struct Entry {
    recent: Recent,
    /// What the desktop looked like the last time.
    preview: Option<TextureHandle>,
}

struct Content {
    theme: &'static Theme,
    recent: Vec<Entry>,
    address: String,
    /// Why the last attempt failed.
    problem: Option<String>,
    stage: Stage,
    /// What the server wants people to read.
    banner: String,
    /// What someone is typing as an answer.
    typed: String,
    /// The field for typing hasn't had the keyboard yet.
    is_new: bool,
    /// How much of a list doesn't fit.
    hidden: f32,
    answers: Option<Sender<Answer>>,
}

/// Anyone can put a link into an email or on a website.
const OFFERED: &str = "You opened a link to it. A desktop gets what you type and copy, so connect only if you \
                       trust whoever sent you the link.";

fn cancels(ui: &mut Ui) -> bool {
    button(ui, "Cancel") || ui.input(|input| input.key_pressed(egui::Key::Escape))
}

impl StartWindow {
    pub fn open(
        events: &ActiveEventLoop,
        proxy: EventLoopProxy<Happened>,
        address: String,
        problem: Option<String>,
    ) -> Result<Self, String> {
        let options = attributes("Fae")
            .with_inner_size(LogicalSize::new(960, 710))
            .with_min_inner_size(LogicalSize::new(360, 420))
            // Screen readers have to know it before it shows.
            .with_visible(false);
        // The content reaches the top, as in the system's own windows of this kind.
        #[cfg(target_os = "macos")]
        let options = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            options
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true)
        };
        let window = events
            .create_window(options)
            .map_err(|reason| format!("Can't open a window: {reason}"))?;
        let window = Arc::new(window);
        let display = events.owned_display_handle();
        let screen = Screen::new(events, &display, &window, proxy);
        let painter = Painter::new(Arc::clone(&window), display)?;
        let theme = kept::theme();
        theme.colors.wear(&screen.context);
        let photo = load(&screen.context, "photo", theme.photo);
        let recent = kept::recent().into_iter().map(|recent| {
            let preview = kept::preview(&recent.address);
            let preview = preview.and_then(|file| load(&screen.context, "preview", &file));
            Entry { recent, preview }
        });
        let recent = recent.collect();
        window.set_visible(true);
        window.request_redraw();
        Ok(Self {
            window,
            painter,
            screen,
            photo,
            height: 0.0,
            content: Content {
                theme,
                recent,
                address,
                problem,
                stage: Stage::Choosing,
                banner: String::new(),
                typed: String::new(),
                is_new: true,
                hidden: 0.0,
                answers: None,
            },
        })
    }

    /// Where the person wants to go.
    pub fn address(&self) -> &str {
        &self.content.address
    }

    #[cfg(target_os = "macos")]
    pub fn minimize(&self) {
        self.window.set_minimized(true);
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn wait_for(&mut self, answers: Sender<Answer>) {
        self.content.answers = Some(answers);
        self.content.problem = None;
        self.content.banner.clear();
        self.go_to(Stage::Waiting);
    }

    pub fn ask(&mut self, question: Question) {
        if let Question::Banner(text) = question {
            self.content.banner = text;
            self.window.request_redraw();
        } else {
            self.go_to(Stage::Asking(question));
        }
    }

    pub fn wake(&mut self) {
        self.go_to(Stage::Waking);
    }

    /// Asks before connecting to a link that another program has opened.
    pub fn offer(&mut self, link: String) {
        self.go_back(None);
        self.content.address = link;
        self.go_to(Stage::Offered);
    }

    /// Lets the person choose again.
    pub fn go_back(&mut self, problem: Option<String>) {
        self.content.problem = problem;
        // Whoever waits for an answer gets none.
        self.content.answers = None;
        self.go_to(Stage::Choosing);
    }

    fn go_to(&mut self, stage: Stage) {
        self.content.stage = stage;
        self.content.typed.clear();
        self.content.is_new = true;
        self.window.request_redraw();
    }

    pub fn read(&mut self, event: accesskit_winit::WindowEvent) {
        self.screen.read(event);
        self.window.request_redraw();
    }

    pub fn wait(&mut self) {
        if self.screen.is_due() {
            self.window.request_redraw();
        }
    }

    pub fn next(&self) -> Option<Instant> {
        self.screen.next()
    }

    pub fn hear(&mut self, event: &WindowEvent) -> Option<Wish> {
        if self.screen.hear(&self.window, event) {
            self.window.request_redraw();
        }
        match event {
            WindowEvent::Resized(size) => {
                self.painter.resize(*size);
                self.window.request_redraw();
                None
            }
            WindowEvent::RedrawRequested => self.paint(),
            _ => None,
        }
    }

    fn paint(&mut self) -> Option<Wish> {
        let input = self.screen.start(&self.window);
        let context = self.screen.context.clone();
        let theme = self.content.theme;
        let mut picked = None;
        let mut wish = None;
        let output = context.run_ui(input, |ui| {
            let frame = Frame::new().fill(theme.colors.panel);
            CentralPanel::default().frame(frame).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let mut place = ui.max_rect();
                let mut edge = 32.0;
                let photo = self.photo.as_ref();
                if let Some(photo) = photo.filter(|_| place.width() >= ROOM_FOR_PHOTO) {
                    show_photo(ui, theme, photo, place);
                    edge = place.width() * 0.06;
                    place.max.x = place.min.x + place.width() * 0.52;
                }
                let dots = pos2(place.min.x + edge, place.max.y - 56.0);
                picked = pick_theme(ui, theme, dots).or(picked);
                place = place.shrink2(vec2(edge, 40.0));
                place.max.y = dots.y - 24.0;
                place.max.x = place.max.x.min(place.min.x + WIDTH);
                place.min.y += ((place.height() - self.height) / 2.0).max(0.0).round();
                let builder = egui::UiBuilder::new().max_rect(place);
                let shown = ui.scope_builder(builder, |ui| self.content.show(ui));
                let height = shown.response.rect.height() + self.content.hidden;
                if (height - self.height).abs() > 1.0 {
                    self.height = height;
                    ui.ctx().request_discard("the content has another height");
                }
                wish = shown.inner.or(wish.take());
            });
        });
        if let Some(theme) = picked {
            self.content.theme = theme;
            theme.colors.wear(&context);
            self.photo = load(&context, "photo", theme.photo);
            kept::keep_theme(theme);
            self.window.request_redraw();
        }
        let mut layer = self.screen.finish(&self.window, output);
        if (self.painter).paint(&self.window, None, Some(&mut layer)) {
            self.window.request_redraw();
        }
        wish
    }
}

impl Content {
    fn show(&mut self, ui: &mut Ui) -> Option<Wish> {
        self.hidden = 0.0;
        let stage = std::mem::replace(&mut self.stage, Stage::Waiting);
        let (wish, answer) = match &stage {
            Stage::Choosing => (self.choose(ui), None),
            Stage::Offered => {
                let (mut wish, answer) = self.ask(ui, &Question::Confirm(OFFERED.into()));
                if answer.is_some() {
                    wish = Some(Wish::Connect(self.address.clone()));
                } else if wish.is_some() {
                    self.address.clear();
                }
                (wish, None)
            }
            Stage::Waiting => (self.wait(ui, "Connecting"), None),
            Stage::Waking => (self.wait(ui, "Waking the computer"), None),
            Stage::Asking(question) => self.ask(ui, question),
        };
        if let (Some(answer), Some(answers)) = (answer, &self.answers) {
            let _ = answers.send(answer);
            self.typed.clear();
            ui.ctx().request_repaint();
        } else {
            self.stage = stage;
        }
        wish
    }

    fn choose(&mut self, ui: &mut Ui) -> Option<Wish> {
        let mut wish = None;
        heading(ui, "Connect\nto a desktop");
        ui.add_space(28.0);
        let field = field(ui, "Address or link", &mut self.address, "server:32", false);
        if self.is_new {
            // Typing replaces the last address.
            let all = CCursorRange::two(CCursor::new(0), CCursor::new(self.address.len()));
            let mut state = TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), field.id);
        }
        self.take_keyboard(&field);
        let enters = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if let Some(problem) = &self.problem {
            ui.add_space(8.0);
            let color = Colors::of(ui.ctx()).problem;
            ui.add(Label::new(RichText::new(problem).color(color)).wrap());
        }
        ui.add_space(12.0);
        if main_button(ui, self.theme, "Connect") || enters {
            if self.address.trim().is_empty() {
                field.request_focus();
                return None;
            }
            wish = Some(Wish::Connect(self.address.trim().to_owned()));
        }
        if self.recent.is_empty() {
            ui.add_space(24.0);
            show_where_links_are(ui);
            return wish;
        }
        ui.add_space(28.0);
        let dim = Colors::of(ui.ctx()).dim;
        ui.label(RichText::new("Recent").size(13.0).color(dim));
        let mut forgotten = None;
        let list = wider(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                for entry in &self.recent {
                    let recent = &entry.recent;
                    let (opens, forgets) = line(ui, &recent.title, recent.about(), Some(entry));
                    if opens {
                        wish = Some(Wish::Connect(recent.address.clone()));
                    } else if forgets {
                        forgotten = Some(recent.address.clone());
                    }
                }
            })
        });
        self.hidden = list.content_size.y - list.inner_rect.height();
        if let Some(address) = forgotten {
            kept::forget(&address);
            self.recent.retain(|entry| entry.recent.address != address);
            // The button that had the keyboard is gone.
            self.is_new = true;
            ui.ctx().request_repaint();
        }
        if let Some(Wish::Connect(address)) = &wish {
            self.address.clone_from(address);
        }
        wish
    }

    fn wait(&mut self, ui: &mut Ui, title: &str) -> Option<Wish> {
        heading(ui, title);
        ui.add_space(8.0);
        self.show_place(ui);
        ui.add_space(24.0);
        ui.spinner();
        ui.add_space(24.0);
        cancels(ui).then_some(Wish::Cancel)
    }

    fn show_place(&self, ui: &mut Ui) {
        let place = kept::without_secret(&self.address);
        let color = Colors::of(ui.ctx()).dim;
        ui.add(Label::new(RichText::new(place).color(color)).wrap());
    }

    fn take_keyboard(&mut self, field: &egui::Response) {
        if std::mem::take(&mut self.is_new) {
            field.request_focus();
        }
    }

    fn ask(&mut self, ui: &mut Ui, question: &Question) -> (Option<Wish>, Option<Answer>) {
        let mut answer = None;
        match question {
            // It is never the current one.
            Question::Banner(_) => {}
            Question::Text { text, is_secret } => {
                heading(ui, "Sign in");
                ui.add_space(8.0);
                self.show_place(ui);
                if !self.banner.is_empty() {
                    ui.add_space(16.0);
                    ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.add(Label::new(&self.banner).wrap());
                    });
                }
                ui.add_space(24.0);
                let field = field(ui, text, &mut self.typed, "", *is_secret);
                self.take_keyboard(&field);
                let enters =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.add_space(12.0);
                if main_button(ui, self.theme, "Continue") || enters {
                    answer = Some(Answer::Text(std::mem::take(&mut self.typed)));
                }
            }
            Question::Trust {
                computer,
                fingerprint,
            } => {
                heading(ui, "Is this the right computer?");
                ui.add_space(12.0);
                let text = format!(
                    "This is your first connection to {computer}. Compare its fingerprint with \
                     the one that `fae service status` shows on it, or that your administrator \
                     has given you."
                );
                ui.add(Label::new(text).wrap());
                ui.add_space(20.0);
                show_fingerprint(ui, fingerprint);
                ui.add_space(20.0);
                if main_button(ui, self.theme, "It's the same") {
                    answer = Some(Answer::Yes);
                }
            }
            Question::Confirm(text) => {
                heading(ui, "Connect to this computer?");
                ui.add_space(8.0);
                self.show_place(ui);
                ui.add_space(16.0);
                ui.add(Label::new(text).wrap());
                ui.add_space(20.0);
                if main_button(ui, self.theme, "Connect") {
                    answer = Some(Answer::Yes);
                }
            }
            Question::Browser { page, number } => {
                heading(ui, "Sign in with your browser");
                ui.add_space(12.0);
                let text = "At the end, your browser shows a number. Continue there only if it is \
                            this one:";
                ui.add(Label::new(text).wrap());
                ui.add_space(12.0);
                ui.label(RichText::new(number).font(bold(44.0)));
                ui.add_space(20.0);
                if button(ui, "Open the page again") {
                    crate::browser::open(page);
                }
            }
            Question::Wait(text) => {
                heading(ui, "Getting your desktop ready");
                ui.add_space(8.0);
                ui.add(Label::new(text).wrap());
                ui.add_space(24.0);
                ui.spinner();
                ui.add_space(12.0);
            }
            Question::Pick {
                desktops,
                kinds,
                about,
            } => {
                heading(ui, "Choose a desktop");
                ui.add_space(8.0);
                self.show_place(ui);
                if let Some(about) = about {
                    ui.add_space(12.0);
                    ui.add(Label::new(about).wrap());
                }
                ui.add_space(20.0);
                // The list has them if there are several.
                let is_one = kinds.len() == 1;
                let height = ui.available_height() - if is_one { 110.0 } else { 50.0 };
                wider(ui, |ui| {
                    ScrollArea::vertical().max_height(height).show(ui, |ui| {
                        for (index, desktop) in desktops.iter().enumerate() {
                            let name = match &*desktop.name {
                                "" => format!("Desktop {}", desktop.display),
                                name => name.to_owned(),
                            };
                            if line(ui, &name, &details(desktop), None).0 {
                                answer = Some(Answer::Desktop(index));
                                // Next time this leads to the same one.
                                let server = self.address.trim_end_matches('/');
                                self.address = format!("{server}/{}", title(desktop));
                            }
                        }
                        for (index, kind) in (desktops.len()..).zip(kinds).filter(|_| !is_one) {
                            if line(ui, kind, "New desktop", None).0 {
                                answer = Some(Answer::Desktop(index));
                            }
                        }
                    })
                });
                ui.add_space(12.0);
                if is_one && button(ui, "New desktop") {
                    answer = Some(Answer::Desktop(desktops.len()));
                }
            }
        }
        ui.add_space(8.0);
        (cancels(ui).then_some(Wish::Cancel), answer)
    }
}

/// The photo is on the right, and goes over into the plain color where the text is.
fn show_photo(ui: &Ui, theme: &Theme, photo: &TextureHandle, there: Rect) {
    let everything = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let painter = ui.painter().with_clip_rect(there);
    let area = theme.area(photo.resolution_vec2(), there);
    painter.image(photo.id(), area, everything, Color32::WHITE);

    let mut fade = Mesh::default();
    let width = there.width();
    let near = (WIDTH / width).clamp(0.39, 0.46);
    for (at, strength) in [
        (0.0, 1.0),
        (0.3, 1.0),
        (near, 0.9),
        (0.51, 0.5),
        (0.64, 0.12),
        (0.74, 0.0),
    ] {
        let next = fade.vertices.len() as u32;
        let x = there.left() + width * at;
        for y in [there.top(), there.bottom()] {
            fade.colored_vertex(pos2(x, y), theme.colors.panel.gamma_multiply(strength));
        }
        if at > 0.0 {
            fade.add_triangle(next - 2, next - 1, next);
            fade.add_triangle(next - 1, next, next + 1);
        }
    }
    painter.add(fade);
}

fn load(context: &egui::Context, name: &str, file: &[u8]) -> Option<TextureHandle> {
    let image = images::show(file, 2000)?;
    Some(context.load_texture(name, image, TextureOptions::LINEAR))
}

/// A dot for each theme, in its own two colors. Returns the one that was picked.
fn pick_theme(ui: &mut Ui, now: &Theme, corner: Pos2) -> Option<&'static Theme> {
    const SIDE: f32 = 24.0;
    const APART: f32 = 12.0;
    let mut picked = None;
    for (index, theme) in (0_u8..).zip(&THEMES) {
        let is_now = std::ptr::eq(theme, now);
        let at = corner + vec2(f32::from(index) * (SIDE + APART), 0.0);
        let place = Rect::from_min_size(at, vec2(SIDE, SIDE));
        let id = ui.scope_id().with(theme.name);
        let response = ui.interact(place.expand(APART / 2.0), id, Sense::click());
        let response = response.on_hover_text(theme.name);
        let label = format!("{} theme", theme.name);
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_now, &label));

        let (middle, radius) = (place.center(), SIDE / 2.0 - 3.0);
        ui.painter().circle_filled(middle, radius, theme.dot[1]);
        // The other half, above the diagonal.
        let points = (0..=24).map(|step| {
            let angle = std::f32::consts::PI * (0.75 + step as f32 / 24.0);
            middle + vec2(angle.cos(), angle.sin()) * radius
        });
        let half = Shape::convex_polygon(points.collect(), theme.dot[0], Stroke::NONE);
        ui.painter().add(half);
        let edge = if is_now {
            Stroke::new(2.0, now.colors.text)
        } else {
            Stroke::new(1.0, now.colors.edge)
        };
        ui.painter().circle_stroke(middle, SIDE / 2.0, edge);
        let is_picked = response.clicked();
        ring(ui, &response.with_new_rect(place.expand(3.0)), SIDE);
        if is_picked && !is_now {
            picked = Some(theme);
        }
    }
    picked
}

/// How large the picture of a desktop is in a list.
const PREVIEW: Vec2 = vec2(76.0, 48.0);

fn show_preview(ui: &Ui, preview: Option<&TextureHandle>, place: Rect) {
    const CORNERS: f32 = 6.0;
    let colors = Colors::of(ui.ctx());
    let painter = ui.painter();
    if let Some(preview) = preview {
        // Fills the place, and leaves out what is beyond its shape.
        let size = preview.resolution_vec2();
        let scale = (place.width() / size.x).max(place.height() / size.y);
        let part = Rect::from_center_size(pos2(0.5, 0.5), place.size() / (size * scale));
        egui::Image::new((preview.id(), size))
            .uv(part)
            .corner_radius(CORNERS)
            .paint_at(ui, place);
    } else {
        painter.rect_filled(place, CORNERS, colors.fill_more);
        // A screen on its stand.
        let line = Stroke::new(1.5, colors.dim);
        let screen = Rect::from_center_size(place.center() - vec2(0.0, 2.0), vec2(22.0, 14.0));
        painter.rect_stroke(screen, 2.0, line, StrokeKind::Middle);
        let foot = screen.center_bottom() + vec2(0.0, 4.0);
        painter.line_segment([foot - vec2(5.0, 0.0), foot + vec2(5.0, 0.0)], line);
    }
    let edge = Stroke::new(1.0, colors.edge.gamma_multiply(0.6));
    painter.rect_stroke(place, CORNERS, edge, StrokeKind::Inside);
}

/// For someone who has never connected.
fn show_where_links_are(ui: &mut Ui) {
    let colors = Colors::of(ui.ctx());
    let mut text = LayoutJob::default();
    text.wrap.max_width = ui.available_width();
    for (part, color) in [
        ("To get a link, run ", colors.dim),
        ("fae start", colors.text),
        (" on the other computer.", colors.dim),
    ] {
        let font = FontId::proportional(14.0);
        text.append(part, 0.0, TextFormat::simple(font, color));
    }
    ui.add(Label::new(text));
}

fn heading(ui: &mut Ui, text: &str) {
    const SIZE: f32 = 48.0;
    let colors = Colors::of(ui.ctx());
    let mut large = TextFormat::simple(bold(SIZE), colors.text);
    large.line_height = Some(SIZE);
    large.extra_letter_spacing = SIZE * -0.035;
    let mut words = LayoutJob::single_section(text.to_owned(), large);
    words.wrap.max_width = ui.available_width();
    ui.add(Label::new(words));
}

/// In groups of four, and four of those in a line, so that people can compare it.
fn show_fingerprint(ui: &mut Ui, fingerprint: &str) {
    let colors = Colors::of(ui.ctx());
    let letters: Vec<char> = fingerprint.chars().collect();
    let frame = Frame::new()
        .fill(colors.fill)
        .corner_radius(14)
        .inner_margin(Margin::symmetric(20, 14));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        for line in letters.chunks(16) {
            ui.columns(4, |columns| {
                for (column, group) in columns.iter_mut().zip(line.chunks(4)) {
                    let group: String = group.iter().collect();
                    column.label(RichText::new(group).size(18.0));
                }
            });
        }
    });
}

/// Its name is inside.
fn field(ui: &mut Ui, name: &str, text: &mut String, hint: &str, is_secret: bool) -> Response {
    let colors = Colors::of(ui.ctx());
    let frame = Frame::new()
        .fill(colors.fill)
        .stroke(Stroke::new(1.0, colors.edge))
        .corner_radius(ROUND)
        .inner_margin(Margin::symmetric(16, 11));
    let shown = frame.show(ui, |ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        let name = ui.label(RichText::new(name).size(13.0).color(colors.dim));
        let font = FontId::proportional(18.0);
        let hint = RichText::new(hint).font(font.clone());
        let edit = egui::TextEdit::singleline(text)
            .password(is_secret)
            .font(font)
            .hint_text(hint.color(colors.edge))
            .frame(Frame::NONE)
            .desired_width(f32::INFINITY);
        ui.add(edit).labelled_by(name.id)
    });
    let area = shown.response.rect;
    // All of it takes the pointer, not only the line with the text. The keyboard needs only that.
    if ui
        .interact(area, shown.response.id.with("all"), Sense::CLICK)
        .clicked()
    {
        shown.inner.request_focus();
    }
    if shown.inner.has_focus() {
        let stroke = Stroke::new(2.0, colors.focus);
        ui.painter()
            .rect_stroke(area, ROUND, stroke, StrokeKind::Inside);
    }
    shown.inner
}

fn main_button(ui: &mut Ui, theme: &Theme, text: &str) -> bool {
    wide_button(ui, text, theme.accent, ON_ACCENT)
}

fn button(ui: &mut Ui, text: &str) -> bool {
    let colors = Colors::of(ui.ctx());
    wide_button(ui, text, [colors.fill, colors.fill_more], colors.text)
}

/// The second color is for when the pointer is there.
fn wide_button(ui: &mut Ui, text: &str, fills: [Color32; 2], letters: Color32) -> bool {
    let size = vec2(ui.available_width(), 52.0);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let fill = fills[usize::from(response.hovered())];
    ui.painter().rect_filled(area, ROUND, fill);
    let middle = egui::Align2::CENTER_CENTER;
    ui.painter()
        .text(area.center(), middle, text, bold(17.0), letters);
    ring(ui, &response, ROUND);
    response.clicked()
}

/// Room for a list, whose text is under the other text. What is behind its lines is wider.
fn wider<T>(ui: &mut Ui, list: impl FnOnce(&mut Ui) -> T) -> T {
    let mut place = ui.available_rect_before_wrap();
    place.min.x -= BEHIND;
    place.max.x += BEHIND;
    ui.scope_builder(egui::UiBuilder::new().max_rect(place), list)
        .inner
}

/// How far that is, on both sides.
const BEHIND: f32 = 16.0;

/// A desktop in a list. Returns whether it was chosen, and whether to take it out.
fn line(ui: &mut Ui, name: &str, about: &str, recent: Option<&Entry>) -> (bool, bool) {
    let colors = Colors::of(ui.ctx());
    let height = if recent.is_some() { 64.0 } else { 56.0 };
    let size = vec2(ui.available_width(), height);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{name}, {about}");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let is_looked_at = ui.rect_contains_pointer(area) || response.has_focus();
    let mut goes = false;
    if is_looked_at {
        ui.painter().rect_filled(area, ROUND, colors.fill);
    }
    let end = pos2(area.right() - 44.0, area.bottom());
    let mut start = area.left() + BEHIND;
    if let Some(Entry { preview, .. }) = recent {
        let corner = pos2(start, area.center().y - PREVIEW.y / 2.0);
        let place = Rect::from_min_size(corner, PREVIEW);
        show_preview(ui, preview.as_ref(), place);
        start = place.right() + 14.0;
    }
    let text = Rect::from_min_max(pos2(start, area.center().y - 19.0), end);
    ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let title = RichText::new(name).font(bold(15.0));
        ui.add(Label::new(title).truncate());
        let about = RichText::new(about)
            .font(FontId::proportional(13.0))
            .color(colors.dim);
        ui.add(Label::new(about).truncate());
    });
    if recent.is_some() {
        let place = Rect::from_min_max(pos2(area.right() - 40.0, area.top()), area.max);
        let builder = egui::UiBuilder::new()
            .max_rect(place)
            .layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(builder, |ui| {
            let label = format!("Remove {name}");
            goes = cross(ui, &label, is_looked_at).clicked();
        });
    }
    let clicks = response.clicked();
    ring(ui, &response.with_new_rect(area.shrink(4.0)), ROUND - 4.0);
    (clicks, goes)
}
