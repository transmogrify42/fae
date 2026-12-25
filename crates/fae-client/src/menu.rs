//! The menus at the top of a Mac's screen.

use crate::settings::{Choices, Page};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem};
use muda::{PredefinedMenuItem, Submenu};
use std::sync::Arc;

/// What someone has chosen there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// None for the page that was open last.
    Settings(Option<Page>),
    FullScreen,
    /// Whether to keep the frame rate and the like in view.
    Numbers,
}

const PAGES: [Page; 4] = [
    Page::General,
    Page::Connection,
    Page::Devices,
    Page::Recording,
];

pub struct Menus {
    /// The system uses it for as long as the program runs.
    _all: Menu,
    /// These are only for when a desktop shows.
    settings: MenuItem,
    pages: [MenuItem; PAGES.len()],
    full_screen: MenuItem,
    numbers: CheckMenuItem,
    /// What `follow` was told last.
    now: Option<(Option<Vec<Page>>, bool)>,
}

impl Menus {
    /// Must be called on the main thread, after the program has started.
    pub fn show(tell: impl Fn(Choice) + Send + Sync + 'static) -> Result<Self, String> {
        Self::build(tell).map_err(|reason| format!("Can't make the menus: {reason}"))
    }

    fn build(tell: impl Fn(Choice) + Send + Sync + 'static) -> muda::Result<Self> {
        // Command alone belongs to the programs in the desktop.
        let keys = |code| Some(Accelerator::new(Modifiers::CONTROL | Modifiers::META, code));
        let settings = MenuItem::new("Settings…", false, keys(Code::Comma));
        let pages = PAGES.map(|page| MenuItem::new(page.name(), false, None));
        let full_screen = MenuItem::new("Full Screen", false, keys(Code::KeyF));
        let numbers = CheckMenuItem::new("Show Frame Rate and Delay", false, false, None);

        let line = PredefinedMenuItem::separator;
        let about = AboutMetadata {
            name: Some("Fae".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            ..Default::default()
        };
        let program = Submenu::with_items(
            "Fae",
            true,
            &[
                &PredefinedMenuItem::about(Some("About Fae"), Some(about)),
                &line(),
                &settings,
                &line(),
                &PredefinedMenuItem::services(None),
                &line(),
                &PredefinedMenuItem::hide(Some("Hide Fae")),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &line(),
                &PredefinedMenuItem::quit(Some("Quit Fae")),
            ],
        )?;
        let view = Submenu::with_items("View", true, &[&full_screen, &numbers])?;
        let items = pages.each_ref().map(|page| page as &dyn IsMenuItem);
        let all_settings = Submenu::with_items("Settings", true, &items)?;
        let all = Menu::with_items(&[&program, &view, &all_settings])?;
        all.init_for_nsapp();

        let mut choices = vec![
            (settings.id().clone(), Choice::Settings(None)),
            (full_screen.id().clone(), Choice::FullScreen),
            (numbers.id().clone(), Choice::Numbers),
        ];
        let settings_pages = pages.iter().zip(PAGES);
        choices.extend(
            settings_pages.map(|(item, page)| (item.id().clone(), Choice::Settings(Some(page)))),
        );
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, choice)) = choices.iter().find(|(id, _)| *id == event.id) {
                tell(*choice);
            }
        })));
        Ok(Self {
            _all: all,
            settings,
            pages,
            full_screen,
            numbers,
            now: None,
        })
    }

    /// `pages` are those that the settings have now. None without a desktop.
    pub fn follow(&mut self, pages: Option<Vec<Page>>, choices: &Choices) {
        let now = Some((pages.clone(), choices.shows_numbers));
        if self.now == now {
            return;
        }
        self.now = now;
        self.settings.set_enabled(pages.is_some());
        self.full_screen.set_enabled(pages.is_some());
        self.numbers.set_enabled(pages.is_some());
        self.numbers.set_checked(choices.shows_numbers);
        for (item, page) in self.pages.iter().zip(PAGES) {
            item.set_enabled(pages.as_ref().is_some_and(|pages| pages.contains(&page)));
        }
    }
}
