//! The kinds of desktops that people can start, as the administrator has set them up.

use super::accounts;
use crate::desktop::Container;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

const FILE: &str = "/etc/fae/pools.toml";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Pool {
    /// What people choose it by.
    pub name: String,
    /// The names of the servers that can have such desktops. All of them if it is empty. Only a gateway
    /// has several.
    pub servers: Vec<String>,
    /// What to run in it. Empty for a desktop that is installed there.
    pub command: Vec<String>,
    /// The container image that it runs in. Empty for none.
    pub image: String,
    /// More for Podman.
    pub options: Vec<String>,
}

impl Pool {
    pub fn container(&self) -> Option<Container> {
        (!self.image.is_empty()).then(|| Container {
            image: self.image.clone(),
            options: self.options.clone(),
        })
    }

    pub fn has(&self, server: &str) -> bool {
        self.servers.is_empty() || self.servers.iter().any(|name| name == server)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pools {
    pools: Vec<Pool>,
}

impl Pools {
    fn check(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for pool in &self.pools {
            if pool.name.trim().is_empty() {
                return Err("pools: each one needs a name".into());
            }
            if !names.insert(&pool.name) {
                return Err(format!("pools: {} is there twice", pool.name));
            }
        }
        Ok(())
    }
}

/// None if there are no kinds.
pub fn load() -> Result<Option<Vec<Pool>>, String> {
    let pools = accounts::load(Path::new(FILE), Pools::check)?;
    Ok(pools.map(|pools| pools.pools))
}

/// Finds the one that someone has chosen among those that they may have. None if there are no kinds.
pub fn find<'a>(pools: Option<&'a [Pool]>, name: &str) -> Result<Option<&'a Pool>, String> {
    match pools {
        None => Ok(None),
        Some([]) => Err("You don't have permission to start a desktop here".into()),
        Some([only]) if name.is_empty() => Ok(Some(only)),
        Some(_) if name.is_empty() => Err("Choose what kind of desktop you want".into()),
        Some(pools) => pools
            .iter()
            .find(|pool| pool.name == name)
            .map(Some)
            .ok_or_else(|| format!("You can't start a {name} desktop here")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_choose_pools_by_name() {
        let read = |text: &str| {
            let pools: Pools = toml::from_str(text).map_err(|reason| reason.to_string())?;
            pools.check().map(|()| pools.pools)
        };
        let one =
            "[[pools]]\nname = \"CAD\"\nservers = [\"s1\"]\ncommand = [\"cad\", \"--full\"]\n";
        let mut pools = read(one).unwrap();
        assert!(pools[0].has("s1") && !pools[0].has("s2"));
        assert_eq!(find(Some(&pools), "").unwrap(), Some(&pools[0]));
        assert!(find(Some(&pools), "Office").is_err());
        pools.push(Pool {
            name: "Office".into(),
            ..Pool::default()
        });
        assert!(pools[1].has("s2"));
        assert!(find(Some(&pools), "").is_err());
        assert_eq!(find(Some(&pools), "Office").unwrap(), Some(&pools[1]));
        assert!(find(Some(&[]), "").is_err());
        assert_eq!(find(None, "").unwrap(), None);
        for wrong in [
            "[[pools]]\n",
            &one.repeat(2),
            "[[pools]]\nname = \"a\"\nsize = 1\n",
        ] {
            assert!(read(wrong).is_err());
        }
    }
}
