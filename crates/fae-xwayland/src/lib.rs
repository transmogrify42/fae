//! Libraries for what NVIDIA's driver leaves out in Xwayland. Programs load them with `LD_PRELOAD`.

#![cfg(target_os = "linux")]

/// Makes Xwayland wait until the GPU has drawn a picture, or put the GPU's fence on it with [`FENCES`]. It
/// has to come first. GNOME on Wayland passes it on to Xwayland only.
pub const WAIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wait.so"));

/// The variable that says that the desktop waits for the fences of pictures, so Xwayland doesn't have to.
pub const FENCES: &str = "FAE_XWAYLAND_FENCES";

/// Lets GNOME on X11 draw with the pictures of its windows. Other programs don't notice it.
pub const PIXMAPS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pixmaps.so"));

#[cfg(test)]
mod tests {
    use std::process::Command;

    const LIBRARY: &str = concat!(env!("OUT_DIR"), "/wait.so");

    /// What a program that loads it passes on to those that it starts.
    fn passes_on(preload: &str) -> String {
        let mut shell = Command::new("sh");
        shell.args(["-c", "echo \"$LD_PRELOAD\""]);
        let output = shell.env("LD_PRELOAD", preload).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn programs_that_an_app_starts_dont_get_it() {
        assert_eq!(passes_on(LIBRARY), "");
        assert_eq!(passes_on(&format!("{LIBRARY}:{LIBRARY}")), LIBRARY);
    }
}
