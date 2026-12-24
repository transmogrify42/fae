use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

/// Two servers with a home each, and what they share.
struct Rig {
    folder: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fae-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for part in ["shared", "one", "two"] {
            fs::create_dir_all(folder.join(part)).unwrap();
        }
        Self { folder }
    }

    fn place(&self, server: &str) -> Place {
        let home = self.folder.join(server);
        let state = home.join(".local/state/fae");
        fs::create_dir_all(&state).unwrap();
        let store = Store::new(self.folder.join("shared"), 3);
        Place::new(home, state, usually_left_out(), store, server.into())
    }

    fn sync(&self, server: &str) {
        self.place(server).sync().unwrap();
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.folder.join(path)).ok()
    }

    fn has(&self, path: &str) -> bool {
        self.folder.join(path).symlink_metadata().is_ok()
    }

    fn mode(&self, path: &str, mode: u32) {
        let mode = fs::Permissions::from_mode(mode);
        fs::set_permissions(self.folder.join(path), mode).unwrap();
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn files_follow_their_owner() {
    let rig = Rig::new("follow");
    rig.write("one/plan.txt", "a plan");
    rig.write("one/bin/tool", "a tool");
    rig.mode("one/bin/tool", 0o755);
    rig.write("one/locked/inside", "x");
    rig.mode("one/locked", 0o555);
    rig.write("one/.cache/big", "only here");
    symlink("plan.txt", rig.folder.join("one/link")).unwrap();
    rig.sync("one");
    rig.sync("two");
    assert_eq!(rig.read("two/plan.txt").unwrap(), "a plan");
    assert_eq!(rig.read("two/link").unwrap(), "a plan");
    let mode = |path| {
        fs::metadata(rig.folder.join(path))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!((mode("two/bin/tool"), mode("two/locked")), (0o755, 0o555));
    assert!(!rig.has("two/.cache"));

    // Changing, moving and removing.
    rig.write("two/plan.txt", "a better plan");
    rig.mode("two/locked", 0o755);
    fs::rename(rig.folder.join("two/bin"), rig.folder.join("two/programs")).unwrap();
    fs::remove_file(rig.folder.join("two/locked/inside")).unwrap();
    fs::remove_file(rig.folder.join("two/link")).unwrap();
    rig.sync("two");
    rig.sync("one");
    assert_eq!(rig.read("one/plan.txt").unwrap(), "a better plan");
    assert!(rig.has("one/programs/tool") && !rig.has("one/bin") && !rig.has("one/link"));
    assert!(rig.has("one/locked") && !rig.has("one/locked/inside"));

    // Nothing new needs no new version.
    let numbers = || rig.place("one").store.numbers().unwrap();
    let before = numbers();
    rig.sync("one");
    rig.sync("two");
    assert_eq!(numbers(), before);
}

#[test]
fn work_on_two_servers_is_kept() {
    let rig = Rig::new("conflict");
    rig.write("one/plan.txt", "start");
    rig.write("one/notes.txt", "notes");
    rig.write("one/.config/app/a", "1");
    rig.write("one/.config/app/b", "1");
    rig.sync("one");
    rig.sync("two");

    rig.write("one/plan.txt", "from one");
    rig.write("one/.history", "1");
    rig.write("one/only-one.txt", "new");
    fs::remove_file(rig.folder.join("one/notes.txt")).unwrap();
    rig.write("one/.config/app/a", "from one");
    std::thread::sleep(Duration::from_millis(20));
    rig.write("two/plan.txt", "from two");
    rig.write("two/.history", "2");
    rig.write("two/notes.txt", "more notes");
    rig.write("two/.config/app/b", "from two");
    rig.sync("two");
    rig.sync("one");
    rig.sync("two");
    for home in ["one", "two"] {
        let read = |path: &str| rig.read(&format!("{home}/{path}")).unwrap_or_default();
        assert_eq!(read("plan.txt"), "from two");
        assert_eq!(read("plan (from one).txt"), "from one");
        assert_eq!(read("only-one.txt"), "new");
        assert_eq!(read("notes.txt"), "more notes");
        assert_eq!(read(".history"), "2");
        assert!(!rig.has(&format!("{home}/.history (from one)")));
        // Settings are from one side only.
        assert_eq!(read(".config/app/a"), "1");
        assert_eq!(read(".config/app/b"), "from two");
    }
    // The others are in an older version.
    let store = rig.place("one").store;
    let versions = store.numbers().unwrap();
    let hash = |text| hash_of_text(&rig, text);
    let has = |number: &u64| {
        let version = store.read(*number).unwrap();
        let entry = version.files.get(".config/app/a").cloned();
        matches!(entry, Some(Entry::File { hash: found, .. }) if found == hash("from one"))
    };
    assert!(versions.iter().any(has));
}

fn hash_of_text(rig: &Rig, text: &str) -> String {
    let file = rig.folder.join("text");
    fs::write(&file, text).unwrap();
    store::hash_of_file(&file).unwrap()
}

/// The newest file wins also if it is the one that comes later, and the other one stays too.
#[test]
fn the_newer_file_can_be_here() {
    let rig = Rig::new("newer");
    rig.write("one/a.txt", "from one");
    std::thread::sleep(Duration::from_millis(20));
    rig.write("two/a.txt", "from two");
    rig.sync("one");
    rig.sync("two");
    rig.sync("one");
    for home in ["one", "two"] {
        assert_eq!(rig.read(&format!("{home}/a.txt")).unwrap(), "from two");
        let other = rig.read(&format!("{home}/a (from one).txt"));
        assert_eq!(other.unwrap(), "from one");
    }
}

#[test]
fn servers_can_write_at_once() {
    let rig = Rig::new("at-once");
    for number in 0..50 {
        rig.write(&format!("one/one-{number}"), "1");
        rig.write(&format!("two/two-{number}"), "2");
    }
    std::thread::scope(|scope| {
        scope.spawn(|| rig.sync("one"));
        scope.spawn(|| rig.sync("two"));
    });
    rig.sync("one");
    rig.sync("two");
    for number in 0..50 {
        assert!(rig.has(&format!("one/two-{number}")));
        assert!(rig.has(&format!("two/one-{number}")));
    }
}

#[test]
fn old_versions_come_back_and_go() {
    let rig = Rig::new("versions");
    for text in ["1", "2", "3", "4", "5"] {
        rig.write("one/a", text);
        rig.sync("one");
    }
    let place = rig.place("one");
    // The oldest are gone, but files that are so new stay for a day.
    assert_eq!(place.store.numbers().unwrap(), [3, 4, 5]);
    let old = place.store.read(3).unwrap();
    place.restore(&old).unwrap();
    rig.sync("one");
    assert_eq!(rig.read("one/a").unwrap(), "3");
}

#[test]
fn damage_and_missing_storage_change_nothing() {
    let rig = Rig::new("damage");
    rig.write("one/a", "good");
    rig.sync("one");
    let hash = hash_of_text(&rig, "good");
    rig.write(
        &format!("shared/files/{}/{}", &hash[..2], &hash[2..]),
        "bad",
    );
    rig.write("two/b", "mine");
    let problem = rig.place("two").sync().unwrap_err();
    assert!(problem.contains("damaged"), "{problem}");
    assert!(rig.has("two/b") && !rig.has("two/a"));

    fs::remove_dir_all(rig.folder.join("shared")).unwrap();
    assert!(rig.place("one").sync().is_err());
    assert_eq!(rig.read("one/a").unwrap(), "good");
    assert!(!Path::new(&rig.folder.join("shared")).exists());
}
