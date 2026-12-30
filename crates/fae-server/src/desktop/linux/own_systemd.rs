//! Programs in snaps ask systemd for a place of their own, and don't start without one. The desktop's
//! message bus has no systemd, so this passes that wish on to the person's.

use futures_util::StreamExt;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, Proxy, fdo, interface};

const NAME: &str = "org.freedesktop.systemd1";
const PLACE: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

type Properties = Vec<(String, OwnedValue)>;

struct Systemd(Connection);

/// Answers for as long as this is kept. None if this person has no systemd.
pub fn pass_on(address: &str) -> zbus::Result<Option<zbus::blocking::Connection>> {
    let Ok(persons) = zbus::blocking::Connection::session() else {
        return Ok(None);
    };
    let names = zbus::blocking::fdo::DBusProxy::new(&persons)?;
    if !names.name_has_owner(NAME.try_into()?)? {
        return Ok(None);
    }
    let systemd = Systemd(persons.into_inner());
    zbus::blocking::connection::Builder::address(address)?
        .serve_at(PLACE, systemd)?
        .name(NAME)?
        .build()
        .map(Some)
}

#[interface(name = "org.freedesktop.systemd1.Manager")]
impl Systemd {
    async fn start_transient_unit(
        &self,
        name: String,
        mode: String,
        properties: Properties,
        others: Vec<(String, Properties)>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        // GNOME asks for each app. Those stay with the desktop, and end with it.
        if !name.starts_with("snap.") {
            return Err(fdo::Error::NotSupported("Only for snaps".into()));
        }
        let manager = Proxy::new(&self.0, NAME, PLACE, MANAGER).await?;
        let mut done = manager.receive_signal("JobRemoved").await?;
        let job: OwnedObjectPath = manager
            .call("StartTransientUnit", &(name, mode, properties, others))
            .await?;
        let (emitter, wanted) = (emitter.to_owned(), job.clone());
        // The program waits for this after the answer.
        let tell = async move {
            while let Some(signal) = done.next().await {
                let about = signal.body();
                let Ok((id, job, unit, result)) =
                    about.deserialize::<(u32, OwnedObjectPath, String, String)>()
                else {
                    continue;
                };
                if job == wanted {
                    let _ = Self::job_removed(&emitter, id, job, unit, result).await;
                    return;
                }
            }
        };
        self.0.executor().spawn(tell, "a snap's place").detach();
        Ok(job)
    }

    #[zbus(signal)]
    async fn job_removed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        job: OwnedObjectPath,
        unit: String,
        result: String,
    ) -> zbus::Result<()>;
}
