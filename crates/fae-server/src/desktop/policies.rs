//! Decides who may do what, with policies written in Cedar.
//!
//! There can be two files. The administrator's takes the place of what Fae comes with. The
//! owner's can only forbid more. Something is allowed if both allow it.

use super::account::{account, settings};
use super::client::Client;
use super::keys::Grant;
use super::system::{self, POLICY};
use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityUid, ParseError, ParseErrors, Policy,
    PolicyId, PolicySet, Request, RestrictedExpression, Schema, ValidationMode, Validator,
};
use fae_protocol::{Access, Kind};
use miette::Diagnostic;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

pub const SCHEMA: &str = include_str!("policies/schema.cedarschema");
pub const DEFAULT: &str = include_str!("policies/default.cedar");

static CHECKED_SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
    let (schema, _) = Schema::from_cedarschema_str(SCHEMA).expect("a test checks it");
    schema
});

/// What policies call starting a desktop.
const START: &str = "start";

/// What administrators can do with all desktops of the managed service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duty {
    /// See everything that is there, but not what is on the desktops.
    Observe,
    /// End desktops, send messages to people, sign them out and keep new desktops away from a server.
    Manage,
    /// Change who can sign in, how, and who is in which group.
    Administer,
}

impl Duty {
    pub fn name(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::Manage => "manage",
            Self::Administer => "administer",
        }
    }
}

/// What someone wants to do with a desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Join,
    Control,
    CopyOut,
    PasteIn,
    FileUpload,
    FileDownload,
    Draw,
    Chat,
    Whiteboard,
    /// To the desktop's sound.
    Listen,
    /// Into a microphone, for the desktop's apps.
    Speak,
    /// Talk with the others in the desktop.
    JoinCall,
    /// To them, in the call.
    ShowCamera,
    /// On their own computer.
    Print,
    /// Let apps use their camera.
    Film,
    /// Let apps use their smart cards and security keys.
    Identify,
    /// Let apps use a device of theirs, such as a serial port.
    ConnectDevice,
    /// Connect programs in the desktop with programs on their own computer.
    UseChannel,
    AskAgent,
    CaptureScreen,
    /// Record the desktop, or let it remember its past.
    Record,
    /// And search and delete them.
    WatchRecordings,
    /// See the desktop without their name over it.
    SkipWatermark,
    SkipHiddenWatermark,
    /// Keep a history of the clipboard.
    KeepClipboard,
}

impl Action {
    pub const ALL: [Self; 25] = [
        Self::Join,
        Self::Control,
        Self::CopyOut,
        Self::PasteIn,
        Self::FileUpload,
        Self::FileDownload,
        Self::Draw,
        Self::Chat,
        Self::Whiteboard,
        Self::Listen,
        Self::Speak,
        Self::JoinCall,
        Self::ShowCamera,
        Self::Print,
        Self::Film,
        Self::Identify,
        Self::ConnectDevice,
        Self::UseChannel,
        Self::AskAgent,
        Self::CaptureScreen,
        Self::Record,
        Self::WatchRecordings,
        Self::SkipWatermark,
        Self::SkipHiddenWatermark,
        Self::KeepClipboard,
    ];

    /// As policies call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Control => "control",
            Self::CopyOut => "clipboardCopyOut",
            Self::PasteIn => "clipboardPasteIn",
            Self::FileUpload => "fileUpload",
            Self::FileDownload => "fileDownload",
            Self::Draw => "draw",
            Self::Chat => "chat",
            Self::Whiteboard => "whiteboard",
            Self::Listen => "listen",
            Self::Speak => "speak",
            Self::JoinCall => "joinCall",
            Self::ShowCamera => "showCamera",
            Self::Print => "print",
            Self::Film => "film",
            Self::Identify => "identify",
            Self::ConnectDevice => "connectDevice",
            Self::UseChannel => "useChannel",
            Self::AskAgent => "askAgent",
            Self::CaptureScreen => "captureScreen",
            Self::Record => "record",
            Self::WatchRecordings => "watchRecordings",
            Self::SkipWatermark => "skipWatermark",
            Self::SkipHiddenWatermark => "skipHiddenWatermark",
            Self::KeepClipboard => "keepClipboardHistory",
        }
    }
}

/// What policies and the audit log call it.
pub fn role(access: Access) -> &'static str {
    match access {
        Access::Owner => "owner",
        Access::Control => "control",
        Access::Watching => "watching",
    }
}

/// Someone, as far as policies care.
pub struct Subject<'a> {
    pub who: &'a Grant,
    pub client: Client,
    /// Guests have none.
    pub groups: Vec<String>,
    pub is_agent: bool,
}

impl<'a> Subject<'a> {
    pub fn new(who: &'a Grant, client: Client) -> Self {
        let known = who.known.iter().flat_map(|known| &known.groups);
        let of_account = &account().groups;
        let of_account = of_account.iter().filter(|_| who.access == Access::Owner);
        Self {
            who,
            client,
            groups: known.chain(of_account).cloned().collect(),
            is_agent: false,
        }
    }

    /// An agent, with this name.
    pub fn agent(who: &'a Grant) -> Self {
        Self {
            who,
            client: Client::default(),
            groups: Vec::new(),
            is_agent: true,
        }
    }

    fn role(&self) -> &'static str {
        if self.is_agent {
            "agent"
        } else {
            role(self.who.access)
        }
    }
}

/// What the policies say, and which of them decided it.
#[derive(Debug, PartialEq)]
pub struct Verdict {
    pub is_allowed: bool,
    /// Empty if nothing allows it.
    pub because: Vec<String>,
    /// What the policies' author wants people to read about this.
    pub message: Option<String>,
}

/// How many desktops there are already, without the one that someone wants to start.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Counts {
    pub on_computer: usize,
    pub own: usize,
}

/// One set of policies, and the file that it comes from.
struct Source {
    file: Option<PathBuf>,
    /// What the file had when this last looked. None if there was none.
    seen: Option<String>,
    set: PolicySet,
    /// Reads what a file has.
    parse: fn(&str) -> Result<PolicySet, String>,
}

impl Source {
    /// Fails for a file that is there but wrong. Going on without it would allow too much.
    fn load(
        file: Option<PathBuf>,
        parse: fn(&str) -> Result<PolicySet, String>,
        without: &str,
    ) -> Result<Self, String> {
        let seen = file.as_deref().map(read).transpose()?.flatten();
        let set = match (&seen, &file) {
            (Some(text), Some(file)) => parse(text).map_err(|reason| wrong(file, reason))?,
            _ => parse(without)?,
        };
        Ok(Self {
            file,
            seen,
            set,
            parse,
        })
    }

    /// Returns whether there is something new. If that is wrong, or the file is gone, the last
    /// good one stays.
    fn update(&mut self) -> bool {
        let Some(file) = &self.file else { return false };
        let result = match read(file) {
            Ok(now) if now == self.seen => return false,
            Ok(now) => {
                let set = now.as_deref().map(self.parse);
                self.seen = now;
                set.unwrap_or_else(|| Err("it is gone".into()))
                    .map_err(|reason| wrong(file, reason))
            }
            Err(reason) => Err(reason),
        };
        match result {
            Ok(set) => {
                log!("The policies in {} apply now", file.display());
                self.set = set;
                true
            }
            Err(reason) => {
                log!("{reason}. The last ones still apply");
                false
            }
        }
    }
}

/// None if there is no such file.
fn read(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(reason) if reason.kind() == ErrorKind::NotFound => Ok(None),
        Err(reason) => Err(wrong(file, reason)),
    }
}

fn wrong(file: &Path, reason: impl Display) -> String {
    format!("Can't use the policies in {}: {reason}", file.display())
}

/// Everything that decides about one desktop.
pub struct Policies {
    administrator: RwLock<Source>,
    owner: RwLock<Source>,
    /// The account of the desktop's owner.
    owned_by: String,
    desktop: Entity,
}

/// What an action is about.
#[derive(Clone, Copy)]
pub enum What<'a> {
    Any,
    Copied(Kind),
    /// Where the clipboard's history is.
    Kept(Keeping),
    /// Its path.
    File(&'a str),
}

/// Where someone keeps the history of their clipboard, and what opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeping {
    /// On the server. The server has the key, so signing in is enough.
    SignIn,
    /// On the server. Only its owner has the key.
    Certificate,
    ThisComputer,
}

/// What policies and the audit log call it.
pub fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "text",
        Kind::RichText => "richText",
        Kind::Image => "image",
    }
}

impl Policies {
    /// Reads the administrator's file and the owner's. Either may be missing.
    pub fn load(display: u32, name: Option<&str>) -> Result<Self, String> {
        let owner = settings().map(|folder| folder.join("policy.cedar"));
        let account = &account().name;
        Self::from_files(Some(POLICY.into()), owner, account, display, name)
    }

    /// Reads only the administrator's file, about someone else's desktop.
    pub fn of_administrator(owner: &str, display: u32, name: Option<&str>) -> Result<Self, String> {
        Self::from_files(Some(POLICY.into()), None, owner, display, name)
    }

    /// The same, with this file in place of the administrator's.
    pub fn from_file(file: PathBuf) -> Result<Self, String> {
        if read(&file)?.is_none() {
            return Err(wrong(&file, "it isn't there"));
        }
        Self::from_files(Some(file), None, &account().name, 1, None)
    }

    fn from_files(
        administrator: Option<PathBuf>,
        owner: Option<PathBuf>,
        account: &str,
        display: u32,
        name: Option<&str>,
    ) -> Result<Self, String> {
        Ok(Self {
            administrator: Source::load(administrator, check, DEFAULT)?.into(),
            owner: Source::load(owner, check_more, "")?.into(),
            owned_by: account.to_owned(),
            desktop: entity(account, display, name)?,
        })
    }

    /// The files that decide, and whether they are there.
    pub fn files(&self) -> Vec<(PathBuf, bool)> {
        let file = |source: &RwLock<Source>| {
            let source = source.read().expect("nothing panics");
            Some((source.file.clone()?, source.seen.is_some()))
        };
        [&self.administrator, &self.owner]
            .into_iter()
            .filter_map(file)
            .collect()
    }

    /// Looks for changes, and returns whether there are any.
    pub fn update(&self) -> bool {
        let update = |source: &RwLock<Source>| source.write().expect("nothing panics").update();
        // Both, always.
        update(&self.administrator) | update(&self.owner)
    }

    /// About something of which there aren't several kinds, or in general.
    pub fn decide(&self, subject: &Subject, action: Action) -> Verdict {
        self.decide_about(subject, action, 0, What::Any)
    }

    /// `bytes` is the size of what is copied. Zero if it isn't known yet.
    pub fn decide_about(
        &self,
        subject: &Subject,
        action: Action,
        bytes: u64,
        what: What,
    ) -> Verdict {
        self.decide_for(self.desktop.clone(), subject, action, bytes, what)
    }

    /// Whether someone may take this out of another desktop of the same owner, or this one.
    pub fn may_copy_out_of(
        &self,
        (display, name): (u32, &str),
        subject: &Subject,
        kind: Kind,
        bytes: u64,
    ) -> bool {
        let name = Some(name).filter(|name| !name.is_empty());
        let Ok(desktop) = entity(&self.owned_by, display, name) else {
            return false;
        };
        let what = What::Copied(kind);
        let verdict = self.decide_for(desktop, subject, Action::CopyOut, bytes, what);
        verdict.is_allowed
    }

    fn decide_for(
        &self,
        desktop: Entity,
        subject: &Subject,
        action: Action,
        bytes: u64,
        what: What,
    ) -> Verdict {
        let mut context = json!({
            "role": subject.role(),
            "oneTimeLink": subject.who.came_by_link(),
        });
        match action {
            Action::CopyOut | Action::PasteIn => {
                let kind = match what {
                    What::Copied(kind) => name(kind),
                    _ => name(Kind::Text),
                };
                context["contentType"] = kind.into();
                context["sizeBytes"] = bytes.into();
            }
            Action::FileUpload | Action::FileDownload => {
                // Cedar has no larger numbers.
                context["sizeBytes"] = bytes.min(i64::MAX as u64).into();
                if let What::File(path) = what {
                    let kind = Path::new(path).extension();
                    let kind = kind.unwrap_or_default().to_string_lossy().to_lowercase();
                    context["file"] = json!({ "path": path, "type": kind });
                }
            }
            Action::KeepClipboard => {
                let (storage, unlocked_with) = match what {
                    What::Kept(Keeping::Certificate) => ("server", "certificate"),
                    What::Kept(Keeping::ThisComputer) => ("thisComputer", "nothing"),
                    _ => ("server", "signIn"),
                };
                context["storage"] = storage.into();
                context["unlockedWith"] = unlocked_with.into();
            }
            _ => {}
        }
        self.ask(subject, action.name(), desktop, context)
    }

    /// Whether someone may start another desktop with the managed service.
    pub fn may_start(&self, subject: &Subject, counts: Counts, pool: Option<&str>) -> Verdict {
        let computer = id("Computer", &system::computer());
        let computer = Entity::new_no_attrs(computer, HashSet::new());
        let mut context = json!({
            "desktopsOnComputer": counts.on_computer,
            "ownDesktops": counts.own,
        });
        if let Some(pool) = pool {
            context["pool"] = pool.into();
        }
        self.ask(subject, START, computer, context)
    }

    /// Whether someone is an administrator of the managed service. Without a policy that says so,
    /// nobody is.
    pub fn may_do(&self, subject: &Subject, duty: Duty) -> Verdict {
        let computer = id("Computer", &system::computer());
        let computer = Entity::new_no_attrs(computer, HashSet::new());
        self.ask(subject, duty.name(), computer, json!({}))
    }

    fn ask(&self, subject: &Subject, action: &str, resource: Entity, context: Value) -> Verdict {
        let (request, entities) = match make_request(subject, action, resource, context) {
            Ok(asked) => asked,
            Err(reason) => {
                log!("Can't ask the policies: {reason}");
                return Verdict {
                    is_allowed: false,
                    because: vec![reason],
                    message: None,
                };
            }
        };
        let decide = |source: &RwLock<Source>| {
            let set = &source.read().expect("nothing panics").set;
            verdict(set, &request, &entities)
        };
        let administrator = decide(&self.administrator);
        if !administrator.is_allowed {
            return administrator;
        }
        let owner = decide(&self.owner);
        if owner.is_allowed {
            administrator
        } else {
            owner
        }
    }
}

/// A desktop, as policies see it.
fn entity(account: &str, display: u32, name: Option<&str>) -> Result<Entity, String> {
    let mut about = HashMap::from([
        (
            "owner".to_owned(),
            RestrictedExpression::new_entity_uid(id("Person", account)),
        ),
        (
            "display".to_owned(),
            RestrictedExpression::new_long(display.into()),
        ),
    ]);
    if let Some(name) = name {
        let name = RestrictedExpression::new_string(name.to_owned());
        about.insert("name".to_owned(), name);
    }
    let desktop = Entity::new(id("Desktop", &format!(":{display}")), about, HashSet::new());
    desktop.map_err(|reason| reason.to_string())
}

fn make_request(
    subject: &Subject,
    action: &str,
    resource: Entity,
    mut context: Value,
) -> Result<(Request, Entities), String> {
    let Subject {
        who,
        client,
        groups,
        is_agent,
    } = subject;
    context["managedDevice"] = client.is_managed.into();
    if let Some(origin) = client.origin {
        context["address"] = json!({ "__extn": { "fn": "ip", "arg": origin.to_string() } });
    }
    let action = id("Action", action);
    let schema = &*CHECKED_SCHEMA;
    let context = Context::from_json_value(context, Some((schema, &action)))
        .map_err(|reason| reason.to_string())?;
    let kind = if *is_agent {
        "Agent"
    } else if who.is_identified() {
        "Person"
    } else {
        "Guest"
    };
    let principal = id(kind, &who.name);
    let groups: HashSet<_> = groups.iter().map(|group| id("Group", group)).collect();
    let person = Entity::new_no_attrs(principal.clone(), groups.clone());
    let about = resource.uid();
    let entities = groups
        .into_iter()
        .map(|group| Entity::new_no_attrs(group, HashSet::new()))
        .chain([person, resource]);
    let entities = Entities::from_entities(entities, Some(schema));
    Ok((
        Request::new(principal, action, about, context, Some(schema))
            .map_err(|reason| reason.to_string())?,
        entities.map_err(|reason| reason.to_string())?,
    ))
}

fn verdict(set: &PolicySet, request: &Request, entities: &Entities) -> Verdict {
    let answer = Authorizer::new().is_authorized(request, set, entities);
    // Cedar leaves out a policy that fails, which could have been the one that forbids this.
    let failed: Vec<_> = answer
        .diagnostics()
        .errors()
        .map(ToString::to_string)
        .collect();
    if !failed.is_empty() {
        return Verdict {
            is_allowed: false,
            because: failed,
            message: None,
        };
    }
    let name = |id: &PolicyId| {
        set.annotation(id, "id")
            .map_or_else(|| id.to_string(), Into::into)
    };
    let reasons = answer.diagnostics().reason();
    let message = reasons
        .filter_map(|id| set.annotation(id, "message"))
        .next()
        .map(Into::into);
    let mut because: Vec<String> = answer.diagnostics().reason().map(name).collect();
    because.sort_unstable();
    Verdict {
        is_allowed: answer.decision() == Decision::Allow,
        because,
        message,
    }
}

fn id(kind: &str, name: &str) -> EntityUid {
    let kind = format!("Fae::{kind}").parse().expect("it is a safe name");
    EntityUid::from_type_name_and_id(kind, cedar_policy::EntityId::new(name))
}

/// Says what is wrong with the text of policies, and in which lines.
fn explain(errors: &ParseErrors, text: &str) -> String {
    let explain = |error: &ParseError| {
        let place = error.labels().and_then(|mut labels| labels.next());
        let before = place.and_then(|place| text.get(..place.offset()));
        before.map_or_else(
            || error.to_string(),
            |before| format!("line {}: {error}", before.matches('\n').count() + 1),
        )
    };
    errors.iter().map(explain).collect::<Vec<_>>().join("\n")
}

/// Reads policies, if everything in them makes sense.
fn check(text: &str) -> Result<PolicySet, String> {
    let set: PolicySet = text.parse().map_err(|errors| explain(&errors, text))?;
    if set.templates().next().is_some() {
        return Err(
            "it has a template, with ?principal or ?resource, which would do nothing".into(),
        );
    }
    let result = Validator::new(CHECKED_SCHEMA.clone()).validate(&set, ValidationMode::Strict);
    let problems: Vec<_> = result
        .validation_errors()
        .map(ToString::to_string)
        .collect();
    if problems.is_empty() {
        Ok(set)
    } else {
        Err(problems.join("\n"))
    }
}

/// The same for an owner. What they don't forbid is up to the administrator.
fn check_more(text: &str) -> Result<PolicySet, String> {
    let mut set = check(text)?;
    let everything = Some(PolicyId::new("everything else"));
    let everything = Policy::parse(everything, "permit (principal, action, resource);");
    set.add(everything.expect("it is right"))
        .map_err(|reason| reason.to_string())?;
    Ok(set)
}

#[cfg(test)]
impl Policies {
    /// What Fae comes with.
    pub fn standard() -> Self {
        Self::from_files(None, None, "jdf", 1, None).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    struct Files(PathBuf);

    impl Files {
        fn new(test: &str) -> Self {
            let name = format!("fae-policies-{test}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let file = self.0.join(name);
            std::fs::write(&file, text).unwrap();
            file
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn someone(access: Access) -> Grant {
        Grant {
            known: None,
            name: "Zo\u{eb}".into(),
            access,
        }
    }

    fn may(policies: &Policies, access: Access, action: Action, bytes: usize) -> bool {
        let groups = ["engineering".to_owned()];
        let subject = Subject {
            is_agent: false,
            who: &someone(access),
            client: Client {
                origin: Some(IpAddr::from([10, 1, 2, 3]).into()),
                ..Client::default()
            },
            groups: if access == Access::Owner {
                groups.to_vec()
            } else {
                Vec::new()
            },
        };
        let what = What::Copied(Kind::Text);
        policies
            .decide_about(&subject, action, bytes as u64, what)
            .is_allowed
    }

    #[test]
    fn without_a_policy_only_owners_copy_text_and_files() {
        let policies = Policies::standard();
        for (access, allowed) in [
            (Access::Owner, [true; 25]),
            (
                Access::Control,
                [
                    true, true, false, false, false, false, true, true, true, true, false, true,
                    true, false, false, false, false, false, true, true, false, false, true, true,
                    true,
                ],
            ),
            (
                Access::Watching,
                [
                    true, false, false, false, false, false, true, true, true, true, false, true,
                    true, false, false, false, false, false, false, true, false, false, true, true,
                    true,
                ],
            ),
        ] {
            assert_eq!(Action::ALL.map(|a| may(&policies, access, a, 5)), allowed);
        }
    }

    #[test]
    fn the_example_from_the_plan_works_and_changes_apply() {
        let files = Files::new("example");
        let example = r#"
            permit (principal, action == Fae::Action::"join", resource);
            permit (
              principal in Fae::Group::"engineering",
              action in [Fae::Action::"clipboardCopyOut", Fae::Action::"clipboardPasteIn"],
              resource
            ) when { context.role == "owner" };
            @id("small")
            forbid (principal, action == Fae::Action::"clipboardCopyOut", resource)
            when { context.contentType != "text" || context.sizeBytes > 1048576 };"#;
        let file = files.write("policy", example);
        let own = files.0.join("own");
        let policies =
            Policies::from_files(Some(file), Some(own), "jdf", 32, Some("work")).unwrap();
        let owner = |action, bytes| may(&policies, Access::Owner, action, bytes);
        assert!(owner(Action::CopyOut, 1 << 20) && !owner(Action::CopyOut, (1 << 20) + 1));
        assert!(owner(Action::PasteIn, 1 << 30) && !owner(Action::Control, 0));
        assert!(!policies.update());

        // The owner can forbid more, but not allow anything.
        let forbid = r#"forbid (principal, action == Fae::Action::"clipboardPasteIn", resource);
            permit (principal, action == Fae::Action::"control", resource);"#;
        files.write("own", forbid);
        assert!(policies.update() && !policies.update());
        assert!(owner(Action::CopyOut, 5) && !owner(Action::PasteIn, 5));
        assert!(!owner(Action::Control, 0));

        // What is wrong or gone changes nothing.
        for wrong in [
            "permit (",
            r#"forbid (principal, action == Fae::Action::"fly", resource);"#,
            "forbid (principal, action, resource) when { context.size > 5 };",
            "forbid (principal == ?principal, action, resource);",
        ] {
            files.write("policy", wrong);
            assert!(!policies.update(), "{wrong}");
            assert!(owner(Action::CopyOut, 5) && !owner(Action::Control, 0));
            assert!(Policies::from_file(files.0.join("policy")).is_err());
        }
        std::fs::remove_file(files.0.join("policy")).unwrap();
        assert!(!policies.update() && !owner(Action::Control, 0));
    }

    #[test]
    fn a_history_follows_the_desktop_that_something_comes_from() {
        let files = Files::new("history");
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"clipboardCopyOut", resource)
            when { resource.display == 7 || resource has name && resource.name == "wing" };
            forbid (principal, action == Fae::Action::"keepClipboardHistory", resource)
            when { context.storage == "server" && context.unlockedWith == "signIn" };"#;
        let policies = Policies::from_file(files.write("policy", text)).unwrap();
        let who = someone(Access::Owner);
        let subject = Subject::new(&who, Client::default());
        let from = |desktop| policies.may_copy_out_of(desktop, &subject, Kind::Text, 5);
        assert!(from((1, "")) && from((8, "tail")));
        assert!(!from((7, "")) && !from((8, "wing")));
        let keep = |keeping| {
            let what = What::Kept(keeping);
            let verdict = policies.decide_about(&subject, Action::KeepClipboard, 0, what);
            verdict.is_allowed
        };
        assert!(!keep(Keeping::SignIn));
        assert!(keep(Keeping::Certificate) && keep(Keeping::ThisComputer));
    }

    #[test]
    fn administrators_can_limit_how_many_desktops_run() {
        let files = Files::new("limits");
        let text = r#"permit (principal, action, resource);
            @id("full") @message("Ten desktops are enough")
            forbid (principal, action == Fae::Action::"start", resource)
            when { context.desktopsOnComputer >= 10 };
            forbid (principal, action == Fae::Action::"start", resource)
            when { context.ownDesktops >= 1 }
            unless { principal in Fae::Group::"engineering" };"#;
        let policies = Policies::from_file(files.write("policy", text)).unwrap();
        let who = someone(Access::Owner);
        let start = |groups: &[String], on_computer, own| {
            let subject = Subject {
                is_agent: false,
                who: &who,
                client: Client::default(),
                groups: groups.to_vec(),
            };
            policies.may_start(&subject, Counts { on_computer, own }, None)
        };
        let engineer = ["engineering".to_owned()];
        assert!(start(&[], 9, 0).is_allowed && start(&engineer, 9, 9).is_allowed);
        assert!(!start(&[], 9, 1).is_allowed);
        let full = start(&engineer, 10, 0);
        assert!(!full.is_allowed);
        assert_eq!(full.message.unwrap(), "Ten desktops are enough");
        let standard = Policies::standard();
        let counts = Counts {
            on_computer: 500,
            own: 100,
        };
        assert!(
            standard
                .may_start(
                    &Subject {
                        is_agent: false,
                        who: &who,
                        client: Client::default(),
                        groups: Vec::new()
                    },
                    counts,
                    None
                )
                .is_allowed
        );
    }

    #[test]
    fn nobody_is_an_administrator_without_a_policy() {
        let who = Grant {
            known: None,
            name: "zoe".into(),
            access: Access::Owner,
        };
        let groups = ["admins".to_owned()];
        let subject = Subject {
            is_agent: false,
            who: &who,
            client: Client::default(),
            groups: groups.to_vec(),
        };
        assert!(
            !Policies::standard()
                .may_do(&subject, Duty::Observe)
                .is_allowed
        );
        let text = "permit (principal in Fae::Group::\"admins\", action == \
                    Fae::Action::\"observe\", resource);";
        let policies = crate::desktop::viewers::tests::policies("administrators", text);
        assert!(policies.may_do(&subject, Duty::Observe).is_allowed);
        assert!(!policies.may_do(&subject, Duty::Manage).is_allowed);
    }

    #[test]
    fn mistakes_come_with_their_line() {
        let reason = check("permit (principal, action, resource);\nforbid (").unwrap_err();
        assert!(reason.starts_with("line 2: "), "{reason}");
    }

    #[test]
    fn a_policy_that_fails_denies_everything_it_is_about() {
        let files = Files::new("fails");
        // Adding one to the largest number isn't possible.
        let text = r#"permit (principal, action, resource);
            forbid (principal, action == Fae::Action::"clipboardPasteIn", resource)
            when { context.sizeBytes + 9223372036854775807 > 5 };"#;
        let policies = Policies::from_file(files.write("policy", text)).unwrap();
        assert!(!may(&policies, Access::Owner, Action::PasteIn, 1));
        assert!(may(&policies, Access::Owner, Action::CopyOut, 1));
    }

    #[test]
    fn policies_know_where_someone_is_and_what_kind_of_name_they_have() {
        let files = Files::new("where");
        let text = r#"permit (principal, action, resource);
            @id("office") forbid (principal, action == Fae::Action::"join", resource)
            unless { context has address && context.address.isInRange(ip("10.1.0.0/16")) };
            forbid (principal is Fae::Guest, action == Fae::Action::"control", resource);"#;
        let policies = Policies::from_file(files.write("policy", text)).unwrap();
        assert!(may(&policies, Access::Owner, Action::Join, 0));
        assert!(may(&policies, Access::Owner, Action::Control, 0));
        assert!(!may(&policies, Access::Control, Action::Control, 0));
        let who = someone(Access::Owner);
        for origin in [None, Some(IpAddr::from([192, 168, 0, 1]).into())] {
            let subject = Subject::new(
                &who,
                Client {
                    origin,
                    ..Client::default()
                },
            );
            let verdict = policies.decide(&subject, Action::Join);
            assert_eq!(
                (verdict.is_allowed, &verdict.because[..]),
                (false, &["office".into()][..])
            );
        }

        let text = r#"permit (principal, action, resource);
            forbid (principal, action, resource) unless { context.managedDevice };"#;
        let policies = Policies::from_file(files.write("managed", text)).unwrap();
        for is_managed in [false, true] {
            let client = Client {
                is_managed,
                ..Client::default()
            };
            let subject = Subject::new(&who, client);
            let counts = Counts {
                on_computer: 0,
                own: 0,
            };
            for verdict in [
                policies.decide(&subject, Action::Join),
                policies.decide(&subject, Action::CopyOut),
                policies.may_start(&subject, counts, None),
            ] {
                assert_eq!(verdict.is_allowed, is_managed);
            }
        }

        let text = r#"permit (principal, action == Fae::Action::"start", resource)
            when { principal in Fae::Group::"3d" || context has pool && context.pool == "Office" };"#;
        let policies = Policies::from_file(files.write("pools", text)).unwrap();
        let subject = Subject::new(&who, Client::default());
        for (pool, is_allowed) in [(Some("Office"), true), (Some("CAD"), false), (None, false)] {
            let verdict = policies.may_start(&subject, Counts::default(), pool);
            assert_eq!(verdict.is_allowed, is_allowed);
        }
    }
}
