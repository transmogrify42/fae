//! Checks the examples of settings in the documentation, so that they keep working when copied.

use super::saml;
use super::{accounts, certificates, devices, front, gateway, history, kerberos, openid, pools};
use crate::desktop::policies::Policies;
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
                "idle.toml" => read::<crate::desktop::idle::Settings>(&code),
                "kerberos.toml" => read::<kerberos::Settings>(&code),
                "openid.toml" => read::<openid::Settings>(&code),
                "page.toml" => read::<front::Page>(&code),
                "pools.toml" => read::<pools::Pools>(&code),
                "recordings.toml" => read::<crate::desktop::recordings::Settings>(&code),
                "saml.toml" => read::<saml::Settings>(&code),
                "video.toml" => read::<crate::desktop::rate::Settings>(&code),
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

/// The names in the schema that policies can use: actions, kinds of people and things, and what these have.
fn names_in_the_schema() -> Vec<String> {
    let mut all = Vec::new();
    for line in crate::desktop::policies::SCHEMA.lines().map(str::trim) {
        if line.starts_with("//") {
            continue;
        }
        if let Some(entity) = line.strip_prefix("entity ") {
            let end = entity.find([' ', ';']).unwrap();
            all.push(format!("Fae::{}", &entity[..end]));
        } else if let Some((name, _)) = line.split_once(": ") {
            all.push(name.trim_end_matches('?').to_owned());
        }
        all.extend(line.split('"').skip(1).step_by(2).map(str::to_owned));
    }
    all
}

#[test]
fn everything_in_policies_is_documented() {
    let page = fs::read_to_string(Path::new(PAGES).join("reference/policies.md")).unwrap();
    let names = names_in_the_schema();
    assert!(names.len() > 50, "only {}", names.len());
    for name in names {
        // They are about what the others can be used with.
        if ["principal", "resource", "context", "Fae::Desktop"].contains(&&*name) {
            continue;
        }
        let is_there = page.match_indices(&*name).any(|(at, _)| {
            let next = page[at + name.len()..].chars().next();
            next.is_some_and(|next| !next.is_alphanumeric())
        });
        assert!(is_there, "{name}");
    }
}
