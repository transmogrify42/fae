//! Gives the program for Windows its icon, and says there how it wants to run.

use std::env;
use std::error::Error;

const ICON: &str = "../../packaging/windows/fae.ico";
const MANIFEST: &str = "../../packaging/windows/fae.manifest";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        println!("cargo::rerun-if-changed={ICON}");
        println!("cargo::rerun-if-changed={MANIFEST}");
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set_manifest_file(MANIFEST)
            .set("ProductName", "Fae")
            .set("FileDescription", "Fae")
            .compile()?;
    }
    Ok(())
}
