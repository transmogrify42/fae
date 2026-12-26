//! What the console and other programs can ask over HTTPS. The README describes it for them.

use super::front::{connect_login, owned};
use super::gateway::Gateway;
use super::history;
use super::login::{Asker, EXPIRED, Question};
use super::orders::Order;
use super::power::{self, Phase};
use crate::desktop::remote::Stranger;
use fae_protocol::{ToClient, ToServer, receive, send};
use fae_web::{Call, Status};
use serde_json::{Value, json};
use std::path::Path;

/// The longest history that someone can ask for, in days.
const LONGEST: u64 = 366;

/// What the servers say.
pub struct Report {
    you: String,
    may_manage: bool,
    may_administer: bool,
    is_gateway: bool,
    pub servers: Vec<(String, Result<Value, String>)>,
}

pub async fn answer(
    gateway: &Gateway,
    folder: &Path,
    call: &Call,
    person: &Stranger,
) -> (Status, String) {
    let Some(token) = call.token.clone().map(Asker::Token) else {
        return problem(Status::Unknown, "Sign in first.");
    };
    let (path, query) = call.path.split_once('?').unwrap_or((&call.path, ""));
    let (server, order) = match (call.body.as_deref(), path) {
        (None, "/api/status") => (None, Order::Status),
        (None, "/api/people") => {
            let address = format!("https://{}/", crate::desktop::system::computer());
            (None, Order::People { address })
        }
        (Some(body), "/api/people") => match serde_json::from_slice(body) {
            Ok(change) => (None, Order::Change { change }),
            Err(reason) => return problem(Status::Wrong, &reason.to_string()),
        },
        (None, "/api/history") => (None, Order::History),
        (Some(body), "/api/orders") => match read_order(body) {
            Ok(order) => order,
            Err(reason) => return problem(Status::Wrong, &reason),
        },
        _ => return problem(Status::NotFound, "There is nothing here."),
    };
    let is_history = order == Order::History;
    let is_status = order == Order::Status;
    let is_people = matches!(order, Order::People { .. });
    let report = match ask(gateway, person, token, order, server).await {
        Ok(report) => report,
        Err(reason) if reason == EXPIRED => return problem(Status::Unknown, &reason),
        Err(reason) => return problem(Status::NotAllowed, &reason),
    };
    if is_history {
        let mut parts = query.split('&');
        let days = parts.find_map(|part| part.strip_prefix("days="));
        let days = days.map_or(Ok(7), str::parse);
        let Ok(days) = days.map(|days: u64| days.clamp(1, LONGEST)) else {
            return problem(Status::Wrong, "Say how many days, such as days=7.");
        };
        let folder = folder.to_owned();
        let read = tokio::task::spawn_blocking(move || history::read(&folder, days));
        return match read.await {
            Ok(history) => (Status::Fine, history.to_string()),
            Err(_) => problem(Status::Broken, "The history can't be read."),
        };
    }
    if is_status {
        return (Status::Fine, status(gateway, report).to_string());
    }
    if is_people {
        let known = report.servers.into_iter().find_map(|(_, about)| about.ok());
        return (Status::Fine, known.unwrap_or_default().to_string());
    }
    let problems = report.servers.iter().filter_map(|(name, result)| {
        let reason = result.as_ref().err()?;
        Some(if name.is_empty() {
            reason.clone()
        } else {
            format!("{name}: {reason}")
        })
    });
    let problems: Vec<_> = problems.collect();
    if problems.is_empty() {
        (Status::Fine, "{}".into())
    } else {
        problem(Status::Broken, &problems.join("\n"))
    }
}

pub fn problem(status: Status, reason: &str) -> (Status, String) {
    (status, json!({ "problem": reason }).to_string())
}

/// What to do, and the only server that should do it, if it isn't for all.
fn read_order(body: &[u8]) -> Result<(Option<String>, Order), String> {
    let mut order: Value = serde_json::from_slice(body).map_err(|reason| reason.to_string())?;
    let server = order.as_object_mut().and_then(|all| all.remove("server"));
    let server = server.map(serde_json::from_value).transpose();
    let server = server.map_err(|reason| reason.to_string())?.flatten();
    let order = serde_json::from_value(order).map_err(|reason| reason.to_string())?;
    Ok((server, order))
}

fn status(gateway: &Gateway, report: Report) -> Value {
    let servers = report.servers.into_iter().map(|(name, about)| {
        let mut about = match (about, gateway.power.phase(&name)) {
            (Ok(about), _) => about,
            (_, Phase::Off) => json!({ "power": "off" }),
            (_, Phase::TurningOn) => json!({ "power": "turning on" }),
            (Err(problem), Phase::On | Phase::Missing) => json!({ "problem": problem }),
        };
        about["name"] = name.into();
        about
    });
    json!({
        "you": report.you,
        "mayManage": report.may_manage,
        "mayAdminister": report.may_administer,
        "isGateway": report.is_gateway,
        "canTurn": report.is_gateway && power::settings().is_some(),
        "servers": servers.collect::<Vec<_>>(),
    })
}

/// Asks the part that knows who may do this, and then the servers.
pub async fn ask(
    gateway: &Gateway,
    person: &Stranger,
    from: Asker,
    order: Order,
    server: Option<String>,
) -> Result<Report, String> {
    let is_status = order == Order::Status;
    let is_service = matches!(from, Asker::Service);
    let turned = match (&order, &server) {
        (Order::Turn { on }, Some(server)) => Some((server.clone(), *on)),
        _ => None,
    };
    let question = Question {
        from,
        order,
        server,
    };
    let question = serde_json::to_string(&question).expect("it has only text and numbers");
    let lost = |reason| {
        log!("Can't ask the part that signs people in: {reason}");
        "The service doesn't answer. Look at its log.".to_owned()
    };
    let mut login = connect_login(person).await.map_err(lost)?;
    let ask = ToServer::Ask(&question).to_bytes();
    send(&mut login, &ask).await.map_err(lost)?;
    let mut notes = Vec::new();
    let answer: Value = loop {
        let message = receive(&mut login).await.map_err(lost)?;
        let message = message.ok_or("The service has a problem. Look at its log.")?;
        match message.to_client().map_err(|reason| reason.to_string())? {
            Some(ToClient::Notes(all)) => {
                notes = owned(&all);
            }
            Some(ToClient::Report(text)) => {
                break serde_json::from_str(text).map_err(|reason| reason.to_string())?;
            }
            Some(ToClient::Refused(reason)) => return Err(reason.to_owned()),
            _ => {}
        }
    };
    let own = &answer["own"];
    let servers = if own.is_null() {
        // Only the service itself looks whether one that should be off is there after all.
        let is_on = |(name, _): &(String, _)| {
            matches!(gateway.power.phase(name), Phase::On | Phase::Missing)
        };
        let (notes, off): (Vec<_>, Vec<_>) = notes
            .into_iter()
            .partition(|note| is_service || is_on(note));
        let mut servers = gateway.order(notes, is_status).await;
        let is_off = |(name, _)| (name, Err("it is off".into()));
        servers.extend(off.into_iter().map(is_off));
        servers.sort_by(|(one, _), (other, _)| one.cmp(other));
        servers
    } else {
        let computer = rustix::system::uname();
        let name = computer.nodename().to_string_lossy().into_owned();
        vec![(name, Ok(own.clone()))]
    };
    if let Some((server, on)) = turned {
        gateway.power.turns(&server, on);
    }
    Ok(Report {
        you: answer["you"].as_str().unwrap_or_default().into(),
        may_manage: answer["mayManage"] == true,
        may_administer: answer["mayAdminister"] == true,
        is_gateway: answer["isGateway"] == true,
        servers,
    })
}
