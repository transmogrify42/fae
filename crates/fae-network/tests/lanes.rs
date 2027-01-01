//! Pictures and sound over a network that loses some of it, with real connections.

use fae_network::carrying;
use fae_network::lanes::{self, Heard, Packets};
use fae_network::{connect, fingerprint};
use fae_protocol::link::Place;
use fae_protocol::{ALPN, Format, Picture, ToClient, ToServer, receive, send};
use quinn::crypto::rustls::QuicServerConfig;
use quinn::{Endpoint, ServerConfig, TransportConfig};
use rustls::pki_types::PrivateKeyDer;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, duplex};
use tokio::net::UdpSocket;

const PICTURES: u64 = 300;
const TALKS: u64 = 250;

/// Passes packets on, 10 ms later, but not all of them, and none at all in this time after the first. Returns where.
async fn bad_network(server: SocketAddr, one_in: u64, silent: Range<Duration>) -> SocketAddr {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let far = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let address = near.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut there, mut back) = ([0; 2000], [0; 2000]);
        let (mut client, mut start) = (None, None);
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        loop {
            let (packet, to, through) = tokio::select! {
                got = near.recv_from(&mut there) => {
                    let (length, from) = got.unwrap();
                    client = Some(from);
                    (there[..length].to_vec(), server, &far)
                }
                got = far.recv_from(&mut back) => {
                    (back[..got.unwrap().0].to_vec(), client.unwrap(), &near)
                }
            };
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let since = start.get_or_insert_with(Instant::now).elapsed();
            if state.is_multiple_of(one_in) || silent.contains(&since) {
                continue;
            }
            let through = Arc::clone(through);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let _ = through.send_to(&packet, to).await;
            });
        }
    });
    address
}

/// Reads what the client says, until it leaves. Most sounds arrive if the network is steady.
async fn hear(from: &mut (impl AsyncRead + Unpin), is_steady: bool) {
    let (mut talks, mut texts, mut last) = (0, 0, 0);
    while let Ok(Some(message)) = receive(from).await {
        match message.to_server().unwrap().unwrap() {
            ToServer::Talk { number, .. } => {
                assert!(number > last, "{number} after {last}");
                last = number;
                talks += 1;
            }
            ToServer::Text(_) => texts += 1,
            _ => panic!("nobody sent that"),
        }
    }
    assert!(!is_steady || talks > TALKS * 9 / 10, "{talks}");
    // The last ones may still be on the way when the client leaves.
    assert!(!is_steady || texts > TALKS * 9 / 10, "{texts}");
}

/// Returns the longest time that nothing arrived.
async fn pass(one_in: u64, silent: Range<Duration>) -> Duration {
    let made = rcgen::generate_simple_self_signed(vec!["fae".into()]).unwrap();
    let certificate = made.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let expected = fingerprint(&certificate);
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let tls = QuicServerConfig::try_from(tls).unwrap();
    let mut config = ServerConfig::with_crypto(Arc::new(tls));
    let mut transport = TransportConfig::default();
    // Like the real one. The others hardly send anything with this much loss.
    transport
        .congestion_controller_factory(Arc::new(carrying::Factory))
        .datagram_send_buffer_size(lanes::BUFFER);
    config.transport_config(Arc::new(transport));
    let server = Endpoint::server(config, "127.0.0.1:0".parse().unwrap()).unwrap();
    let address = bad_network(server.local_addr().unwrap(), one_in, silent.clone()).await;

    let is_steady = silent.is_empty();
    let serving = tokio::spawn(async move {
        let connection = server.accept().await.unwrap().await.unwrap();
        let (mut to, from) = connection.accept_bi().await.unwrap();
        let (mut from, mouth) = Heard::new(from);
        receive(&mut from).await.unwrap().unwrap();
        let (mut messages, out) = duplex(64 << 10);
        let desktop = async {
            for number in 1..=PICTURES {
                let data = vec![number as u8; number as usize * 97 % 10_000];
                let picture = Picture {
                    number,
                    whole: number == 1,
                    width: 100,
                    height: 100,
                    format: Format::H264,
                    data: &data,
                    color: &[],
                    coarse: &[],
                    strips: Vec::new(),
                    exact: &[],
                };
                let picture = ToClient::Picture(picture).to_bytes();
                send(&mut messages, &picture).await.unwrap();
                let sound = ToClient::Sound {
                    number,
                    packet: &[number as u8; 160],
                };
                send(&mut messages, &sound.to_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // Until the client has everything and leaves.
            let _ = connection.closed().await;
            drop(messages);
        };
        let hearing = hear(&mut from, is_steady);
        let sending = lanes::send(&connection, Packets::Plain, out, &mut to, mouth);
        let _ = tokio::join!(desktop, sending, hearing);
    });

    let place = Place {
        computer: address.ip().to_string(),
        port: address.port(),
    };
    let mut connected = connect(&place, Some(expected), None).await.unwrap();
    send(&mut connected.to, &ToServer::StartOver.to_bytes())
        .await
        .unwrap();
    let mut to = connected.to;
    let talking = tokio::spawn(async move {
        for number in 1..=TALKS {
            let packet = &[number as u8; 90];
            let talk = ToServer::Talk { number, packet };
            send(&mut to, &talk.to_bytes()).await.unwrap();
            // Something in between that isn't sound.
            send(&mut to, &ToServer::Text("text").to_bytes())
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        to
    });
    let (mut pictures, mut sounds, mut last, mut late) = (0, 0, 0, 0);
    let (mut before, mut longest) = (Instant::now(), Duration::ZERO);
    while pictures < PICTURES {
        let message = receive(&mut connected.from).await.unwrap().unwrap();
        longest = longest.max(before.elapsed());
        before = Instant::now();
        match message.to_client().unwrap().unwrap() {
            ToClient::Picture(picture) => {
                pictures += 1;
                assert_eq!(picture.number, pictures);
                assert!(picture.data.iter().all(|byte| *byte == pictures as u8));
            }
            ToClient::Sound { number, .. } => {
                // The first ones are in the stream, which packets can overtake. It keeps its order.
                let previous = if number > last { &mut last } else { &mut late };
                assert!(number > *previous, "{number} after {previous}");
                *previous = number;
                sounds += 1;
            }
            _ => panic!("nobody sent that"),
        }
    }
    // Nobody wants to hear old sounds after a silence.
    assert!(!is_steady || sounds > PICTURES * 9 / 10, "{sounds}");
    let _to = talking.await.unwrap();
    fae_network::close(connected.endpoint.unwrap()).await;
    serving.await.unwrap();
    longest
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_arrives() {
    let all = async {
        let never = || Duration::ZERO..Duration::ZERO;
        tokio::join!(
            pass(u64::MAX, never()),
            pass(50, never()),
            pass(10, never())
        );
    };
    let late = tokio::time::timeout(Duration::from_secs(30), all).await;
    late.expect("nothing gets stuck");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_right_after_a_silence() {
    let silent = Duration::from_millis(500)..Duration::from_millis(3800);
    let longest = pass(50, silent.clone()).await - (silent.end - silent.start);
    assert!(longest < Duration::from_millis(600), "{longest:?} longer");
}
