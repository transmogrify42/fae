//! A library that makes Xwayland wait until an NVIDIA GPU has drawn a picture. GNOME loads it with
//! `LD_PRELOAD`, where it has to come first, and passes it on to Xwayland only.

#![cfg(target_os = "linux")]

/// What is in it.
pub const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wait.so"));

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
