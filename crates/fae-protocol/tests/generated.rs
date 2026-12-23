//! Keeps `src/messages_capnp.rs` in step with the schema. After changing the schema, run
//! `UPDATE=1 cargo test -p fae-protocol --test generated`, which needs `capnp`.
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
    if std::env::var_os("UPDATE").is_some() {
        std::fs::write(kept, new).unwrap();
    } else {
        assert!(
            new == std::fs::read_to_string(kept).unwrap(),
            "it is out of date"
        );
    }
}
