//! What GNOME expects of a session's manager. Its own one only runs in systemd's sessions, and those
//! only exist where someone has logged in at the computer.

use super::Wake;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::blocking::Proxy;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};
use zbus::{Connection, fdo, interface};

pub const NAME: &str = "org.gnome.SessionManager";
pub const PLACE: &str = "/org/gnome/SessionManager";

const DIALOG: &str = "org.gnome.SessionManager.EndSessionDialog";
const DIALOG_PLACE: &str = "/org/gnome/SessionManager/EndSessionDialog";
const SHELL: &str = "org.gnome.Shell";

/// What apps can hold up. The others are about the computer, which goes on without the desktop.
const LOGGING_OUT: u32 = 1;

/// How long the dialog waits for an answer, in seconds.
const PATIENCE: u32 = 60;

#[derive(Clone, Default)]
pub struct Session(Arc<Shared>);

#[derive(Default)]
struct Shared {
    has_ended: AtomicBool,
    /// Those that GNOME has told the session about, such as `DISPLAY`.
    variables: Mutex<BTreeMap<String, String>>,
    inhibitors: Mutex<BTreeMap<u32, Inhibitor>>,
}

impl Session {
    /// Whether the person has logged out.
    pub fn has_ended(&self) -> bool {
        self.0.has_ended.load(Ordering::Relaxed)
    }

    pub fn variables(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        lock(&self.0.variables)
    }

    /// Ends the session when someone agrees to that in GNOME's dialog.
    pub fn listen(&self, bus: &zbus::blocking::Connection, wake: Wake) -> zbus::Result<()> {
        let dialog = Proxy::new(bus, SHELL, DIALOG_PLACE, DIALOG)?;
        let mut answers = dialog.receive_signal("ConfirmedLogout")?;
        let session = self.clone();
        std::thread::spawn(move || {
            if answers.next().is_some() {
                session.0.has_ended.store(true, Ordering::Relaxed);
                wake.ping();
            }
        });
        Ok(())
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().expect("nothing panics while holding it")
}

fn inhibitor_place(number: u32) -> String {
    format!("{PLACE}/Inhibitor{number}")
}

#[interface(name = "org.gnome.SessionManager")]
impl Session {
    async fn setenv(
        &self,
        variable: String,
        value: String,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<()> {
        let news = BTreeMap::from([(&variable, &value)]);
        // Programs that the bus starts need it too.
        fdo::DBusProxy::new(bus)
            .await?
            .update_activation_environment(
                news.iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect(),
            )
            .await?;
        self.variables().insert(variable, value);
        Ok(())
    }

    /// Nobody is told when the desktop ends, because their windows close then.
    fn register_client(&self, _app: &str, _id: &str) -> OwnedObjectPath {
        let place = format!("{PLACE}/Client");
        ObjectPath::try_from(place)
            .expect("it has only letters")
            .into()
    }

    fn unregister_client(&self, _client: OwnedObjectPath) {}

    async fn inhibit(
        &self,
        app: String,
        _window: u32,
        reason: String,
        flags: u32,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<u32> {
        let inhibitor = Inhibitor { app, reason, flags };
        let number = {
            let mut all = lock(&self.0.inhibitors);
            let number = all.keys().next_back().map_or(1, |last| last + 1);
            all.insert(number, inhibitor.clone());
            number
        };
        let server = bus.object_server();
        server.at(inhibitor_place(number), inhibitor).await?;
        Ok(number)
    }

    async fn uninhibit(
        &self,
        number: u32,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<()> {
        lock(&self.0.inhibitors).remove(&number);
        let server = bus.object_server();
        server
            .remove::<Inhibitor, _>(inhibitor_place(number))
            .await?;
        Ok(())
    }

    fn is_inhibited(&self, flags: u32) -> bool {
        let all = lock(&self.0.inhibitors);
        all.values().any(|one| one.flags & flags != 0)
    }

    fn is_session_running(&self) -> bool {
        true
    }

    // The computer belongs to more people than the one in this desktop. Zero means no.

    fn can_shutdown(&self) -> u32 {
        0
    }

    fn can_reboot(&self) -> u32 {
        0
    }

    fn can_suspend(&self) -> u32 {
        0
    }

    /// Asks first, unless `how` says otherwise.
    async fn logout(&self, how: u32, #[zbus(connection)] bus: &Connection) -> fdo::Result<()> {
        if how != 0 {
            self.0.has_ended.store(true, Ordering::Relaxed);
            return Ok(());
        }
        let holding_up: Vec<_> = {
            let all = lock(&self.0.inhibitors);
            let all = all.iter().filter(|(_, one)| one.flags & LOGGING_OUT != 0);
            all.map(|(number, _)| inhibitor_place(*number)).collect()
        };
        let holding_up: Vec<_> = holding_up
            .iter()
            .filter_map(|place| ObjectPath::try_from(place.as_str()).ok())
            .collect();
        const LOG_OUT: u32 = 0;
        const NOW: u32 = 0;
        let how = (LOG_OUT, NOW, PATIENCE, holding_up);
        bus.call_method(Some(SHELL), DIALOG_PLACE, Some(DIALOG), "Open", &how)
            .await?;
        Ok(())
    }

    #[zbus(property)]
    fn session_is_active(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn session_name(&self) -> &str {
        "fae"
    }

    #[zbus(property)]
    fn inhibited_actions(&self) -> u32 {
        let all = lock(&self.0.inhibitors);
        all.values().fold(0, |flags, one| flags | one.flags)
    }
}

/// An app that has something to lose.
#[derive(Clone)]
struct Inhibitor {
    app: String,
    reason: String,
    flags: u32,
}

#[interface(name = "org.gnome.SessionManager.Inhibitor")]
impl Inhibitor {
    fn get_app_id(&self) -> &str {
        &self.app
    }

    fn get_reason(&self) -> &str {
        &self.reason
    }

    fn get_flags(&self) -> u32 {
        self.flags
    }

    fn get_toplevel_xid(&self) -> u32 {
        0
    }
}

/// Whether someone is there. They always are, so that GNOME never blanks the screen: who looks at
/// it from where is Fae's business.
pub struct Presence;

impl Presence {
    pub const PLACE: &str = "/org/gnome/SessionManager/Presence";
}

#[interface(name = "org.gnome.SessionManager.Presence")]
impl Presence {
    fn set_status(&self, _status: u32) {}

    fn set_status_text(&self, _text: &str) {}

    #[zbus(property, name = "status")]
    fn status(&self) -> u32 {
        0
    }

    #[zbus(property, name = "status-text")]
    fn status_text(&self) -> &str {
        ""
    }
}
