//! A code that the owner shows on one device and scans with another, to go on there.

use super::Network;
use super::keys::{Grant, Keys};
use fae_protocol::Code;
use fae_protocol::link::{Link, Place};
use qrcodegen::{QrCode, QrCodeEcc};

/// Makes a code for a desktop. `reached` is where the device that asks has reached it, or empty if
/// that wasn't over the network.
pub fn make(
    network: Option<&Network>,
    keys: &Keys,
    reached: &str,
) -> Result<Code<'static>, String> {
    let reached: Option<Place> = reached.parse().ok();
    let link = match (network, reached) {
        (Some(network), reached) => Link {
            // What one device could find, another probably can too.
            place: reached
                .filter(|place| !is_here(&place.computer))
                .unwrap_or_else(|| network.place()),
            secret: keys.new_code(&Grant::owner())?,
            fingerprint: network.fingerprint,
        }
        .for_browser(),
        // It came through the managed service, where the person signs in on each device.
        (None, Some(service)) => service.for_browser(),
        (None, None) => return Ok(Code::default()),
    };
    let code = QrCode::encode_text(&link, QrCodeEcc::Low)
        .map_err(|_| "The desktop's address is too long for a code")?;
    let side = 0..code.size();
    let squares = side
        .clone()
        .flat_map(|y| side.clone().map(move |x| (x, y)))
        .map(|(x, y)| code.get_module(x, y).into());
    Ok(Code {
        squares: squares.collect::<Vec<u8>>().into(),
        link: link.into(),
    })
}

/// Whether this name means the computer where it is used.
fn is_here(computer: &str) -> bool {
    computer == "localhost"
        || (computer.parse()).is_ok_and(|address: std::net::IpAddr| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::super::records::Record;
    use super::*;

    #[test]
    fn a_code_leads_to_where_the_desktop_was_reached() {
        let folder = std::env::temp_dir().join(format!("fae-code-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let keys = Keys::new(Record {
            folder: folder.clone(),
        });
        let network = Network {
            computer: "server".into(),
            port: 8032,
            fingerprint: [7; 32],
        };
        let link = |network, reached: &str| {
            let code = make(network, &keys, &format!("fae://{reached}")).unwrap();
            let side = code.squares.len().isqrt();
            assert_eq!(side * side, code.squares.len());
            code.link.into_owned()
        };
        let here = link(Some(&network), "192.168.1.7:8032");
        assert!(here.starts_with("https://192.168.1.7:8032/#"), "{here}");
        for unknown in [
            "",
            "localhost:8032",
            "127.0.0.1:9000",
            "[::1]:8032",
            "a/b:1",
        ] {
            let link = link(Some(&network), unknown);
            assert!(link.starts_with("https://server:8032/#"), "{link}");
        }
        assert_eq!(
            link(None, "fae.example.com:443"),
            "https://fae.example.com:443"
        );
        assert_eq!(link(None, ""), "");
        // It lets the owner in, but only once.
        let secret = here
            .replace("https://", "fae://")
            .parse::<Link>()
            .unwrap()
            .secret;
        let (_, grant) = keys.admit(&secret).unwrap();
        assert_eq!(grant, Grant::owner());
        assert!(keys.admit(&secret).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
