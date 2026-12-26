//! Shows a desktop on another computer in this computer's browser, through the person's own
//! `ssh` command. Browsers can't use SSH themselves.

use crate::ssh;
use fae_protocol::link::Secret;
use fae_protocol::names::Which;
use fae_protocol::{ToClient, ToServer, receive, receive_first, send};
use fae_web::{Asked, DESKTOP, Pages};
use std::error::Error;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::time::timeout;

/// How long a browser has to say what it wants.
const PATIENCE: Duration = Duration::from_secs(10);

/// Runs until the program ends. `on_ready` gets the address for the browser. Only who knows
/// it gets in, because other people on this computer can reach the port too.
pub fn run(
    computer: &str,
    desktop: Option<&Which>,
    on_ready: impl FnOnce(&str),
) -> Result<(), String> {
    let problem = |reason: io::Error| format!("Can't open a port on this computer: {reason}");
    let mut secret = Secret::default();
    aws_lc_rs::rand::fill(&mut secret).map_err(|_| "This computer has no random numbers")?;
    let runtime = tokio::runtime::Runtime::new().map_err(problem)?;
    runtime.block_on(async {
        // As a number, because someone else could answer to `localhost` with IPv6.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let listener = listener.map_err(problem)?;
        let address = listener.local_addr().map_err(problem)?;
        on_ready(&fae_web::address(&address.to_string(), &secret));
        loop {
            let (stream, _) = listener.accept().await.map_err(problem)?;
            let command = ssh::relay(computer, desktop);
            tokio::spawn(async move {
                // The browser notices, whatever goes wrong.
                let _ = serve(stream, &secret, command).await;
            });
        }
    })
}

async fn serve(
    stream: TcpStream,
    secret: &Secret,
    command: Command,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    stream.set_nodelay(true)?;
    let page = Pages {
        main: DESKTOP.into(),
        console: None,
    };
    let Some(Asked::Socket(socket)) =
        timeout(PATIENCE, fae_web::answer(stream, &page, None)).await??
    else {
        return Ok(());
    };
    let (mut browser, passing) = socket.open();
    let serving = async {
        if timeout(PATIENCE, may_enter(&mut browser, secret)).await?? {
            pass_on(&mut browser, secret, command).await?;
        } else {
            refuse(&mut browser, "Use the link that `fae tunnel` shows").await?;
        }
        drop(browser);
        io::Result::Ok(())
    };
    let (served, ()) = tokio::join!(serving, passing);
    Ok(served?)
}

async fn may_enter(browser: &mut (impl AsyncRead + Unpin), expected: &Secret) -> io::Result<bool> {
    let first = receive_first(browser).await?;
    Ok(first.is_some_and(|first| match first.to_server() {
        Ok(Some(ToServer::Hello { secret, .. })) => {
            aws_lc_rs::constant_time::verify_slices_are_equal(secret, expected).is_ok()
        }
        _ => false,
    }))
}

async fn refuse(browser: &mut (impl AsyncWrite + Unpin), reason: &str) -> io::Result<()> {
    send(browser, &ToClient::Refused(reason).to_bytes()).await
}

/// Connects to the desktop, and passes everything on until one side ends.
async fn pass_on(
    browser: &mut (impl AsyncRead + AsyncWrite + Unpin),
    secret: &Secret,
    mut command: Command,
) -> io::Result<()> {
    let mut ssh = match command.spawn() {
        Ok(ssh) => ssh,
        Err(reason) => return refuse(browser, &format!("Can't run ssh: {reason}")).await,
    };
    let from = ssh.stdout.take().expect("the output is piped");
    let to = ssh.stdin.take().expect("the input is piped");
    let mut desktop = tokio::io::join(from, to);
    // SSH has shown already who this is. Browsers can't block capturing.
    let hello = ToServer::Hello {
        version: fae_protocol::VERSION,
        secret: &[],
        wants_direct: false,
        blocks_capture: false,
        passed: &[],
    };
    let mut said = hello.to_bytes();
    let answer = loop {
        let answer = match send(&mut desktop, &said).await {
            Ok(()) => receive(&mut desktop).await,
            Err(reason) => Err(reason),
        };
        let Ok(Some(answer)) = answer else {
            let reason = "Can't reach the desktop. The terminal with `fae tunnel` says why";
            return refuse(browser, reason).await;
        };
        // It has a password, which the browser asks for.
        if !matches!(answer.to_client(), Ok(Some(ToClient::Question { .. }))) {
            break answer;
        }
        send(browser, &answer.into_bytes()).await?;
        loop {
            let Some(told) = receive_first(browser).await? else {
                return Ok(());
            };
            if matches!(told.to_server(), Ok(Some(ToServer::Answer(_)))) {
                said = told.into_bytes();
                break;
            }
        }
    };
    match answer.to_client() {
        // With the same secret, the page can come back when it is loaded again.
        Ok(Some(ToClient::Welcome {
            version,
            title,
            width,
            height,
            size_stays,
            ..
        })) => {
            let welcome = ToClient::Welcome {
                version,
                title,
                width,
                height,
                token: secret,
                direct: None,
                size_stays,
                cards: &[],
                passed: &[],
            };
            send(browser, &welcome.to_bytes()).await?;
        }
        Ok(Some(ToClient::Refused(reason))) => return refuse(browser, reason).await,
        _ => return refuse(browser, "The desktop sent something unexpected").await,
    }
    copy_bidirectional(browser, &mut desktop).await?;
    Ok(())
}
