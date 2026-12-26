//! Checks the examples of settings in the documentation, so that they keep working when copied.

use super::{accounts, certificates, devices, front, gateway, history, kerberos, openid, pools};
use super::{profiles, rooms, saml};
use crate::desktop::policies::{Action, Policies};
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Path, PathBuf};

const PAGES: &str = "../../docs/site/src/content/docs";

/// The page, what is after the three backquotes, and the code.
type Example = (PathBuf, String, String);

fn examples(folder: &Path, all: &mut Vec<Example>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            examples(&path, all);
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if let Some(about) = line.trim_start().strip_prefix("```") {
                let indent = line.len() - line.trim_start().len();
                let code = lines.by_ref().take_while(|line| line.trim() != "```");
                let code: Vec<_> = code.map(|line| line.get(indent..).unwrap_or("")).collect();
                all.push((path.clone(), about.to_owned(), code.join("\n")));
            }
        }
    }
}

fn read<T: DeserializeOwned>(text: &str) -> Result<(), String> {
    toml::from_str::<T>(text)
        .map(drop)
        .map_err(|reason| reason.to_string())
}

#[test]
fn examples_of_settings_are_right() {
    let mut all = Vec::new();
    examples(&Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGES), &mut all);
    let mut checked = 0;
    for (page, about, code) in all {
        let result = if about.starts_with("cedar") {
            let file = std::env::temp_dir().join(format!("fae-example-{}", std::process::id()));
            fs::write(&file, &code).unwrap();
            let result = Policies::from_file(file.clone()).map(drop);
            fs::remove_file(file).unwrap();
            result
        } else if let Some(title) = about.strip_prefix("toml title=\"") {
            let name = title.split(['"', ' ']).next().unwrap();
            match name.rsplit('/').next().unwrap() {
                "accounts.toml" => read::<accounts::Settings>(&code),
                "certificates.toml" => read::<certificates::Settings>(&code),
                "devices.toml" => read::<devices::Settings>(&code),
                "history.toml" => read::<history::Settings>(&code),
                "kerberos.toml" => read::<kerberos::Settings>(&code),
                "openid.toml" => read::<openid::Settings>(&code),
                "page.toml" => read::<front::Page>(&code),
                "pools.toml" => read::<pools::Pools>(&code),
                "profiles.toml" => read::<profiles::Settings>(&code),
                "recordings.toml" => read::<crate::desktop::recordings::Settings>(&code),
                "rooms.toml" => read::<rooms::Settings>(&code),
                "saml.toml" => read::<saml::Settings>(&code),
                "servers.toml" => read::<gateway::Servers>(&code),
                _ => continue,
            }
        } else {
            continue;
        };
        checked += 1;
        assert_eq!(result, Ok(()), "{} {about}", page.display());
    }
    assert!(checked > 20, "only {checked}");
}

#[test]
fn every_action_is_documented() {
    let page = fs::read_to_string(Path::new(PAGES).join("servers/policies.md")).unwrap();
    let others = ["start", "observe", "manage", "administer"];
    for name in Action::ALL.map(Action::name).into_iter().chain(others) {
        assert!(page.contains(&format!("\n| `{name}` |")), "{name}");
    }
}
