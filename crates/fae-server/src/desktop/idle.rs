//! Suspends a desktop of Fae's own when nobody has been connected for some time, and ends it later, if the
//! settings say so. It wakes when someone connects.
//!
//! The desktop's own process does that, so a restart of the managed service changes nothing. It measures
//! the time with a clock that nobody can set.

use super::account::settings as own_folder;
use super::system::{Frozen, bury};
use super::viewers::Viewers;
use crate::identity::ADMINISTRATOR;
use serde::Deserialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const FILE: &str = "idle.toml";

/// How often to look.
const LOOK: Duration = Duration::from_secs(5);

/// Each counts from when the last one has left. Zero means never.
#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Settings {
    suspend_after_minutes: u64,
    end_after_hours: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Due {
    Nothing,
    Suspend,
    End,
}

impl Settings {
    fn read(file: &Path) -> Result<Self, String> {
        match fs::read_to_string(file) {
            Ok(text) => toml::from_str(&text).map_err(|reason| reason.to_string()),
            Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(reason) => Err(reason.to_string()),
        }
    }

    /// The shorter time counts, so nobody can get around what the administrator wants.
    fn and(self, other: Self) -> Self {
        let shorter = |one: u64, other: u64| match (one, other) {
            (0, time) | (time, 0) => time,
            _ => one.min(other),
        };
        Self {
            suspend_after_minutes: shorter(self.suspend_after_minutes, other.suspend_after_minutes),
            end_after_hours: shorter(self.end_after_hours, other.end_after_hours),
        }
    }

    fn due(self, unused: Duration) -> Due {
        let is_over = |time: u64, seconds| time > 0 && unused.as_secs() / seconds >= time;
        if is_over(self.end_after_hours, 60 * 60) {
            Due::End
        } else if is_over(self.suspend_after_minutes, 60) {
            Due::Suspend
        } else {
            Due::Nothing
        }
    }
}

/// The administrator's file, or the person's own.
struct Source {
    file: PathBuf,
    /// What it said when it was last right.
    settings: Settings,
    problem: Option<String>,
}

impl Source {
    fn all() -> Vec<Self> {
        let folders = [Some(PathBuf::from(ADMINISTRATOR)), own_folder()];
        let source = |folder: PathBuf| Self {
            file: folder.join(FILE),
            settings: Settings::default(),
            problem: None,
        };
        folders.into_iter().flatten().map(source).collect()
    }

    fn update(&mut self) -> Settings {
        let problem = match Settings::read(&self.file) {
            Ok(settings) => {
                self.settings = settings;
                None
            }
            Err(reason) => Some(reason),
        };
        if problem != self.problem {
            if let Some(reason) = &problem {
                let file = self.file.display();
                log!("Can't use {file}: {reason}. What it said before still applies");
            }
            self.problem = problem;
        }
        self.settings
    }
}

/// Looks after a desktop until this is dropped. Its programs go on then, so that they can end.
pub struct Idle(Arc<Mutex<State>>);

struct State {
    /// When someone last used the desktop, or when it started.
    used: Instant,
    frozen: Option<Frozen>,
    /// It would only fail again.
    has_failed: bool,
    has_ended: bool,
}

impl State {
    fn wake(&mut self) {
        self.used = Instant::now();
        self.has_failed = false;
        if self.frozen.take().is_some() {
            log!("The desktop goes on after {:?}", self.used.elapsed());
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().expect("nothing panics while holding it")
}

impl Idle {
    /// Sets `stopping` when it is time to end.
    pub fn start(display: u32, viewers: Viewers, stopping: Arc<AtomicBool>) -> Self {
        let state = Arc::new(Mutex::new(State {
            used: Instant::now(),
            frozen: None,
            has_failed: false,
            has_ended: false,
        }));
        // They are in the list by then. So whoever comes while the programs stop waits until they all
        // have, and wakes them again.
        let for_someone = Arc::clone(&state);
        viewers.when_someone_comes(move || lock(&for_someone).wake());
        let own = Arc::clone(&state);
        std::thread::spawn(move || {
            let mut sources = Source::all();
            loop {
                std::thread::sleep(LOOK);
                bury();
                let all = sources.iter_mut().map(Source::update);
                let settings = all.fold(Settings::default(), Settings::and);
                let mut state = lock(&own);
                if state.has_ended || state.look(display, &viewers, settings) == Due::End {
                    break;
                }
            }
            stopping.store(true, Ordering::Relaxed);
            viewers.wake();
        });
        Self(state)
    }

    pub fn is_suspended(&self) -> bool {
        lock(&self.0).frozen.is_some()
    }
}

impl State {
    /// Does what is due, and returns that.
    fn look(&mut self, display: u32, viewers: &Viewers, settings: Settings) -> Due {
        if viewers.are_using() {
            self.used = Instant::now();
        }
        let unused = self.used.elapsed();
        let due = settings.due(unused);
        match due {
            Due::End => {
                log!("The desktop ends, because nobody has been connected for {unused:.0?}");
                viewers.note_unused("ended unused", unused);
            }
            Due::Suspend if self.frozen.is_none() && !self.has_failed => {
                let started = Instant::now();
                match Frozen::new(display) {
                    Ok(frozen) => {
                        let count = frozen.count();
                        log!("Suspended {count} programs in {:?}", started.elapsed());
                        self.frozen = Some(frozen);
                        viewers.note_unused("suspended", unused);
                    }
                    Err(reason) => {
                        log!("Can't suspend the desktop: {reason}");
                        self.has_failed = true;
                    }
                }
                viewers.wake();
            }
            Due::Suspend => {}
            // The settings have changed.
            Due::Nothing => self.frozen = None,
        }
        due
    }
}

impl Drop for Idle {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.has_ended = true;
        state.frozen = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shorter_time_counts() {
        let read = |text: &str| toml::from_str::<Settings>(text).unwrap();
        let administrator = read("suspend-after-minutes = 60\nend-after-hours = 72");
        let own = read("suspend-after-minutes = 90\nend-after-hours = 5");
        let both = administrator.and(own);
        assert_eq!(both, own.and(administrator));
        assert_eq!(administrator.and(Settings::default()), administrator);

        let minutes = |count: u64| Duration::from_secs(60 * count);
        assert_eq!(both.due(minutes(59)), Due::Nothing);
        assert_eq!(both.due(minutes(60)), Due::Suspend);
        assert_eq!(both.due(minutes(5 * 60)), Due::End);
        let never = Settings::default();
        assert_eq!(never.due(minutes(1 << 40)), Due::Nothing);
        assert!(toml::from_str::<Settings>("suspend-after-hours = 1").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_desktop_wakes_when_someone_comes() {
        use crate::desktop::linux::freezing::tests::ONE_AT_A_TIME;
        use crate::desktop::viewers::tests::{join, nobody};
        let _turn = ONE_AT_A_TIME.lock();
        // Nothing runs in this one.
        const DISPLAY: u32 = 4324;
        let settings = Settings {
            suspend_after_minutes: 1,
            end_after_hours: 1,
        };
        let viewers = nobody();
        let idle = Idle::start(DISPLAY, viewers.clone(), Arc::default());
        let look = || lock(&idle.0).look(DISPLAY, &viewers, settings);
        let forget_for = |minutes: u64| {
            let before = Instant::now().checked_sub(Duration::from_secs(60 * minutes));
            before.map(|before| lock(&idle.0).used = before)
        };
        assert_eq!(look(), Due::Nothing);
        if forget_for(2).is_none() {
            return;
        }
        assert_eq!(look(), Due::Suspend);
        assert!(idle.is_suspended());
        let (someone, _messages) = join(&viewers);
        assert!(!idle.is_suspended());
        // They stay for a while.
        forget_for(100);
        assert_eq!(look(), Due::Nothing);
        drop(someone);
        assert_eq!(look(), Due::Nothing);
        forget_for(100);
        assert_eq!(look(), Due::End);
    }
}
