//! Finds out where someone signs in on another computer: at the managed service there, at the desktop's
//! own port, or at the service of the person who owns it. Never over SSH, which people ask for.

use fae_network::{close, connect};
use fae_protocol::link::Place;
use fae_protocol::names::{Address, OWN_DAEMON, SERVICE, Which};
use std::time::Duration;

/// How much longer than the first one the others have to answer. A firewall can make them silent.
const GRACE: Duration = Duration::from_millis(500);

/// Turns an address such as `me@server:32` into the one of what answers there. Others stay as they
/// are.
pub fn find(address: Address) -> Result<Address, String> {
    let own = address.own_port();
    let Address::There {
        account,
        computer,
        desktop,
    } = address
    else {
        return Ok(address);
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't connect: {reason}"))?;
    runtime.block_on(look(own, account, computer, desktop))
}

async fn look(
    own: Option<Place>,
    account: Option<String>,
    computer: String,
    desktop: Option<Which>,
) -> Result<Address, String> {
    if let Err(reason) = tokio::net::lookup_host((computer.as_str(), SERVICE)).await {
        return Err(format!("Can't find {computer}: {reason}"));
    }
    let at = |port| Place {
        computer: computer.clone(),
        port,
    };
    let own_port = own.clone().map(|place| place.port);
    // An administrator's comes first. A desktop's own port needs nothing else to be running.
    let ports = [Some(SERVICE), own_port, Some(OWN_DAEMON)];
    let (answered, mut others) = tokio::sync::watch::channel(false);
    let hurry = async {
        // This only fails if nobody can answer any more.
        let _ = others.wait_for(|answered| *answered).await;
        tokio::time::sleep(GRACE).await;
    };
    let mut found = [None, None, None];
    {
        let [first, second, third] = &mut found;
        let look = async |port: Option<u16>, found: &mut Option<Place>| {
            let Some(place) = port.map(at) else { return };
            if is_fae(&place).await {
                *found = Some(place);
                answered.send_replace(true);
            }
        };
        let all = async {
            tokio::join!(
                look(ports[0], first),
                look(ports[1], second),
                look(ports[2], third),
            )
        };
        tokio::select! { _ = all => {} () = hurry => {} }
    }
    if let Some(place) = found.into_iter().flatten().next() {
        return Ok(Address::Service {
            account,
            place,
            desktop,
        });
    }
    Err(match desktop {
        Some(Which::Display(display)) => {
            format!("Desktop :{display} doesn't answer on {computer}. Is it running?")
        }
        _ => format!("No Fae answers on {computer}. Is a desktop running there?"),
    })
}

/// Whether something of Fae's answers. Other servers don't speak its protocol.
async fn is_fae(place: &Place) -> bool {
    match connect(place, None, None).await {
        Ok(connected) => {
            if let Some(endpoint) = connected.endpoint {
                close(endpoint).await;
            }
            true
        }
        Err(_) => false,
    }
}
