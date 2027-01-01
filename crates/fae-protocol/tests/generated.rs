//! Keeps `src/messages_capnp.rs` in step with the schema. After changing the schema, run
//! `UPDATE=1 cargo test -p fae-protocol --test generated`, which needs `capnp`
//! 1.6.1 from <https://capnproto.org/install.html>. Linux distributions have older ones. The file says which
//! version made it.
//! `npm run schema && npm run build` in `crates/fae-web/page` does the same
//! for the browser client.

use std::path::Path;
use std::process::Command;

#[test]
fn generated_code_matches_the_schema() {
    if Command::new("capnp").arg("--version").output().is_err() {
        eprintln!("Not checked: capnp is not installed");
        return;
    }
    let update = std::env::var_os("UPDATE").is_some();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Path::new(env!("CARGO_TARGET_TMPDIR"));
    capnpc::CompilerCommand::new()
        .src_prefix(folder.join("schema"))
        .file(folder.join("schema/messages.capnp"))
        .output_path(output)
        .run()
        .unwrap();
    let new = std::fs::read_to_string(output.join("messages_capnp.rs")).unwrap();
    let kept = folder.join("src/messages_capnp.rs");
    if update {
        std::fs::write(kept, new).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(kept).unwrap();
    let version = |code: &str| {
        let line = code
            .lines()
            .find(|line| line.contains("capnp binary version"));
        line.map(str::to_owned)
    };
    if version(&new) != version(&kept) {
        // Others describe the schema a bit differently.
        eprintln!("Not checked: another version of capnp made the file");
        return;
    }
    assert!(new == kept, "it is out of date");
}
