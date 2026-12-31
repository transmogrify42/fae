//! The menus at the top of a Mac's screen. Everything that people can do with Fae is there too.

use crate::kept::{self, Recent};
use crate::settings::{Page, Place};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem};
use muda::{PredefinedMenuItem, Submenu};
use std::sync::Arc;

/// What someone has chosen there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// None for the page that was open last.
    Settings(Option<Page>),
    /// A desktop from the list, by its place there.
    Recent(usize),
    Disconnect,
    Record,
    Past,
    Files,
    Board,
    Mute,
    People,
    Chat,
    Draw,
    Join,
    Leave,
    MuteCall,
    Camera,
    ShowPanel,
    /// Where it is while others are there.
    Panel(Place),
    FullScreen,
    /// In full screen, but without the other monitors.
    OneMonitor,
    Numbers,
    Minimize,
    Help,
    Problem,
}

/// What is possible now.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct State {
    pub can: Vec<Choice>,
    /// These have a check mark.
    pub on: Vec<Choice>,
}

/// For these, there is always an answer.
const ALWAYS: [Choice; 3] = [Choice::Minimize, Choice::Help, Choice::Problem];

/// Desktops in the list have their place behind this.
const RECENT: &str = "recent ";

pub struct Menus {
    /// The system uses it for as long as the program runs.
    _all: Menu,
    items: Items,
    recent: Submenu,
    /// What is in there.
    known: Vec<Recent>,
    state: Option<State>,
}

#[derive(Default)]
struct Items {
    plain: Vec<(MenuItem, Choice)>,
    checked: Vec<(CheckMenuItem, Choice)>,
}

impl Items {
    fn plain(
        &mut self,
        to: &Submenu,
        name: &str,
        choice: Choice,
        key: Option<Code>,
    ) -> muda::Result<()> {
        // Command alone belongs to the programs in the desktop.
        let mut held = Modifiers::CONTROL | Modifiers::META;
        if choice == Choice::OneMonitor {
            held |= Modifiers::SHIFT;
        }
        let keys = key.map(|key| Accelerator::new(held, key));
        let item = MenuItem::new(name, ALWAYS.contains(&choice), keys);
        to.append(&item)?;
        self.plain.push((item, choice));
        Ok(())
    }

    fn checked(&mut self, to: &Submenu, name: &str, choice: Choice) -> muda::Result<()> {
        let item = CheckMenuItem::new(name, false, false, None);
        to.append(&item)?;
        self.checked.push((item, choice));
        Ok(())
    }

    fn all(&self) -> Vec<(MenuId, Choice)> {
        let plain = self.plain.iter();
        let checked = self.checked.iter();
        plain
            .map(|(item, choice)| (item.id().clone(), *choice))
            .chain(checked.map(|(item, choice)| (item.id().clone(), *choice)))
            .collect()
    }
}

impl Menus {
    /// Must be called on the main thread, after the program has started.
    pub fn show(tell: impl Fn(Choice) + Send + Sync + 'static) -> Result<Self, String> {
        Self::build(tell).map_err(|reason| format!("Can't make the menus: {reason}"))
    }

    fn build(tell: impl Fn(Choice) + Send + Sync + 'static) -> muda::Result<Self> {
        let line = PredefinedMenuItem::separator;
        let mut items = Items::default();
        let all = Menu::new();
        let menu = |name: &str| {
            let menu = Submenu::new(name, true);
            all.append(&menu).map(|()| menu)
        };

        let program = menu("Fae")?;
        let about = AboutMetadata {
            name: Some("Fae".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            ..Default::default()
        };
        program.append(&PredefinedMenuItem::about(Some("About Fae"), Some(about)))?;
        program.append(&line())?;
        let comma = Some(Code::Comma);
        items.plain(&program, "Settings…", Choice::Settings(None), comma)?;
        program.append_items(&[
            &line(),
            &PredefinedMenuItem::services(None),
            &line(),
            &PredefinedMenuItem::hide(Some("Hide Fae")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &line(),
            &PredefinedMenuItem::quit(Some("Quit Fae")),
        ])?;

        let desktop = menu("Desktop")?;
        let recent = Submenu::new("Open Recent", false);
        desktop.append_items(&[&recent, &line()])?;
        items.plain(&desktop, "Files", Choice::Files, None)?;
        items.plain(&desktop, "Whiteboard", Choice::Board, None)?;
        desktop.append(&line())?;
        items.checked(&desktop, "Record This Desktop", Choice::Record)?;
        items.plain(&desktop, "Go Back in Time", Choice::Past, None)?;
        desktop.append(&line())?;
        items.checked(&desktop, "Mute Sound", Choice::Mute)?;
        desktop.append(&line())?;
        items.plain(&desktop, "Disconnect", Choice::Disconnect, None)?;

        let people = menu("People")?;
        items.plain(&people, "Show People", Choice::People, None)?;
        items.plain(&people, "Chat", Choice::Chat, None)?;
        items.plain(&people, "Draw for Everyone", Choice::Draw, None)?;
        people.append(&line())?;
        items.plain(&people, "Call", Choice::Join, None)?;
        items.checked(&people, "Mute Microphone", Choice::MuteCall)?;
        items.checked(&people, "Show Camera", Choice::Camera)?;
        items.plain(&people, "Leave Call", Choice::Leave, None)?;

        let view = menu("View")?;
        items.plain(&view, "Full Screen", Choice::FullScreen, Some(Code::KeyF))?;
        let one = "Full Screen on One Monitor";
        items.plain(&view, one, Choice::OneMonitor, Some(Code::KeyF))?;
        view.append(&line())?;
        items.plain(&view, "Show Panel", Choice::ShowPanel, None)?;
        for (name, place) in [
            ("Float Panel", Place::Float),
            ("Dock Panel", Place::Dock),
            ("Hide Panel Until Needed", Place::Hide),
        ] {
            items.checked(&view, name, Choice::Panel(place))?;
        }
        view.append(&line())?;
        items.checked(&view, "Show Performance Monitor", Choice::Numbers)?;

        let settings = menu("Settings")?;
        for (name, page) in [
            ("Display", Page::Display),
            ("Mouse and Trackpad", Page::Mouse),
            ("Sound and Devices", Page::Sound),
            ("Connection", Page::Connection),
            ("Clipboard", Page::Clipboard),
            ("Screen Recording", Page::Recording),
            ("Open on Another Device", Page::AnotherDevice),
        ] {
            items.plain(&settings, name, Choice::Settings(Some(page)), None)?;
        }

        let window = menu("Window")?;
        items.plain(&window, "Minimize", Choice::Minimize, Some(Code::KeyM))?;
        window.append_items(&[
            &PredefinedMenuItem::maximize(Some("Zoom")),
            &line(),
            &PredefinedMenuItem::bring_all_to_front(None),
        ])?;

        let help = menu("Help")?;
        items.plain(&help, "Fae Help", Choice::Help, None)?;
        items.plain(&help, "Report a Problem", Choice::Problem, None)?;

        all.init_for_nsapp();
        // The system adds its own to these, such as the open windows and a search.
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();

        let choices = items.all();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let place = event.id.as_ref().strip_prefix(RECENT);
            if let Some(place) = place.and_then(|place| place.parse().ok()) {
                tell(Choice::Recent(place));
            } else if let Some((_, choice)) = choices.iter().find(|(id, _)| *id == event.id) {
                tell(*choice);
            }
        })));
        Ok(Self {
            _all: all,
            items,
            recent,
            known: Vec::new(),
            state: None,
        })
    }

    pub fn follow(&mut self, state: State) {
        for (item, choice) in &self.items.checked {
            // The system changes it when someone chooses it, also if nothing comes of that.
            let is_on = state.on.contains(choice);
            if item.is_checked() != is_on {
                item.set_checked(is_on);
            }
        }
        if self.state.as_ref() == Some(&state) {
            return;
        }
        let can = |choice| ALWAYS.contains(choice) || state.can.contains(choice);
        for (item, choice) in &self.items.plain {
            item.set_enabled(can(choice));
        }
        for (item, choice) in &self.items.checked {
            item.set_enabled(can(choice));
        }
        self.state = Some(state);
    }

    /// Reads which desktops someone had last.
    pub fn list_recent(&mut self) {
        let recent = kept::recent();
        if recent == self.known {
            return;
        }
        while self.recent.remove_at(0).is_some() {}
        for (place, one) in recent.iter().enumerate() {
            let item = MenuItem::with_id(format!("{RECENT}{place}"), &one.title, true, None);
            if let Err(reason) = self.recent.append(&item) {
                eprintln!("Can't list a desktop in the menu: {reason}");
            }
        }
        self.recent.set_enabled(!recent.is_empty());
        self.known = recent;
    }

    pub fn recent(&self, place: usize) -> Option<&Recent> {
        self.known.get(place)
    }
}
