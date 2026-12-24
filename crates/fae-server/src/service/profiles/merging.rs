//! Decides what a home should have after it has changed on two servers.

use super::{Entry, Files, Version};
use std::collections::{BTreeMap, BTreeSet};

pub struct Merged {
    pub files: Files,
    /// Files from here that got another name, and what they were called.
    renamed: BTreeMap<String, String>,
    /// The paths here whose contents aren't part of the result.
    pub lost: Vec<String>,
    here: Files,
}

impl Merged {
    pub fn path_here<'a>(&'a self, path: &'a str) -> &'a str {
        self.renamed.get(path).map_or(path, String::as_str)
    }

    /// What this home has for this path.
    pub fn source(&self, path: &str) -> Option<&Entry> {
        self.here.get(self.path_here(path))
    }
}

/// `before` is what this home and the shared folder had when they were last the same, `here` is what
/// the home has now, and `there` is the newest version.
///
/// If a file has changed on both sides, the newer one stays. The other one gets a name of its own
/// next to it, so that nobody loses their work. But the files of programs, which are in
/// folders that start with a dot, belong together: half a database from each side is worth
/// nothing. There, the newer folder stays, without the folders in it. Nobody looks for a second
/// `.bash_history` either.
pub fn merge(before: &Files, here: &Files, there: &Version, computer: &str) -> Merged {
    let mut merged = Merged {
        files: Files::new(),
        renamed: BTreeMap::new(),
        lost: Vec::new(),
        here: here.clone(),
    };
    let mut groups: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    let all = before.keys().chain(here.keys()).chain(there.files.keys());
    for path in all {
        groups.entry(group_of(path)).or_default().insert(path);
    }
    for (group, paths) in &groups {
        let has_changed = |files: &Files| {
            let mut paths = paths.iter();
            paths.any(|path| files.get(*path) != before.get(*path))
        };
        let differs = |path: &&&str| here.get(**path) != there.files.get(**path);
        let (mine, theirs) = (has_changed(here), has_changed(&there.files));
        let is_conflict = mine && theirs && paths.iter().any(|path| differs(&path));
        let mine_stays = mine && (!theirs || newest(here, paths) > newest(&there.files, paths));
        let stays = if mine_stays { here } else { &there.files };
        for path in paths {
            if let Some(entry) = stays.get(*path) {
                merged.files.insert((*path).into(), entry.clone());
            }
        }
        if !is_conflict {
            continue;
        }
        let goes = if mine_stays { &there.files } else { here };
        // Whether people see it as a file of their own.
        let is_own_file = !group.1.is_empty() && !group.1.starts_with('.');
        for path in paths.iter().filter(differs) {
            let Some(entry @ Entry::File { .. }) = goes.get(*path) else {
                // It is only gone there, or no file.
                if let (true, Some(entry)) = (is_own_file, goes.get(*path)) {
                    merged.files.entry((*path).into()).or_insert(entry.clone());
                }
                continue;
            };
            if is_own_file && stays.contains_key(*path) {
                let from = if mine_stays {
                    &there.computer
                } else {
                    computer
                };
                let name = other_name(path, from);
                if !mine_stays {
                    merged.renamed.insert(name.clone(), (*path).into());
                }
                merged.files.insert(name, entry.clone());
            } else if is_own_file {
                // Work counts more than taking it away.
                merged.files.insert((*path).into(), entry.clone());
            } else if !mine_stays {
                merged.lost.push((*path).into());
            }
        }
    }
    add_folders(&mut merged.files);
    merged
}

/// What has to stay together: a folder for the files of programs, and otherwise a file.
fn group_of(path: &str) -> (&str, &str) {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if folder.split('/').any(|part| part.starts_with('.')) {
        (folder, "")
    } else {
        (folder, name)
    }
}

fn newest(files: &Files, paths: &BTreeSet<&str>) -> u64 {
    let entries = paths.iter().filter_map(|path| files.get(*path));
    let times = entries.map(|entry| match entry {
        Entry::File { modified, .. } => *modified,
        _ => 0,
    });
    times.max().unwrap_or(0)
}

/// Such as `plan (from render-1).odt`.
fn other_name(path: &str, computer: &str) -> String {
    let start = path.rfind('/').map_or(0, |slash| slash + 1);
    let dot = path[start..].rfind('.').filter(|&dot| dot > 0);
    let end = dot.map_or(path.len(), |dot| start + dot);
    format!("{} (from {computer}){}", &path[..end], &path[end..])
}

/// One side may have removed a folder where the other one has added something.
fn add_folders(files: &mut Files) {
    let paths: Vec<_> = files.keys().cloned().collect();
    for path in paths {
        for (slash, _) in path.match_indices('/') {
            let folder = files
                .entry(path[..slash].into())
                .or_insert(Entry::Folder(0o755));
            if !matches!(folder, Entry::Folder(_)) {
                *folder = Entry::Folder(0o755);
            }
        }
    }
}
