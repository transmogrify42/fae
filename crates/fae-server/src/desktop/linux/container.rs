//! Runs the programs of a desktop in a container, whose image is the same on every server. Podman
//! does it as the desktop's owner, so nobody needs root. Fae itself stays outside.

use super::gpu::Gpu;
use crate::desktop::Container;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PODMAN: &str = "podman";

/// Where the description of NVIDIA's GPUs for containers can be.
const DESCRIPTIONS: [&str; 2] = ["/etc/cdi", "/var/run/cdi"];

/// Ends the container when this is dropped.
pub struct Running(String);

impl Container {
    /// What people call it if nothing else is known, such as `cad` for `example.com/cad:3`.
    pub fn title(&self) -> &str {
        let name = self.image.rsplit('/').next().unwrap_or_default();
        name.split(['@', ':']).next().unwrap_or_default()
    }

    /// What to call the program, and how to run it inside. The program is empty for the one that the
    /// image names.
    pub(super) fn choose_program(&self, wanted: &[OsString]) -> (String, Command) {
        let (program, arguments) = wanted.split_first().unzip();
        let mut command = Command::new(program.cloned().unwrap_or_default());
        command.args(arguments.unwrap_or_default());
        (self.title().to_owned(), command)
    }

    /// Returns a command that runs this one in the container, with its variables.
    /// `folder` is the desktop's own.
    pub(super) fn wrap(
        &self,
        inner: &Command,
        display: u32,
        folder: &Path,
        gpu: &Gpu,
    ) -> (Command, Running) {
        let name = format!("fae-{display}");
        let mut command = Command::new(PODMAN);
        // One could be left from a crash.
        command.args(["run", "--rm", "--replace", "--name", &name]);
        // The same person inside, so that files stay theirs.
        command.args(["--userns=keep-id", "--security-opt=label=disable"]);
        // X11 apps share their pictures through memory.
        command.arg("--ipc=host");
        // It is there for its programs, not to keep them from anything that their owner can do.
        if !self.options.iter().any(|one| one.starts_with("--net")) {
            command.arg("--network=host");
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let screens = Path::new("/tmp/.X11-unix").join(format!("X{display}"));
        for path in [home.as_deref(), Some(folder), Some(&screens)] {
            if let Some(path) = path.map(Path::display) {
                command.arg(format!("--volume={path}:{path}"));
            }
        }
        if let Some(home) = &home {
            command.arg(format!("--workdir={}", home.display()));
            command.arg(format!("--env=HOME={}", home.display()));
        }
        // The one outside belongs to the server's own services.
        let runtime = "/tmp/runtime";
        command.arg(format!("--tmpfs={runtime}:mode=0700,U"));
        command.arg(format!("--env=XDG_RUNTIME_DIR={runtime}"));
        for (variable, value) in inner.get_envs() {
            if let (Some(variable), Some(value)) = (variable.to_str(), value) {
                command.arg(format!("--env={variable}={}", value.to_string_lossy()));
            }
        }
        match &gpu.render_node {
            Some(_) if gpu.is_nvidia && !knows_nvidia() => log!(
                "The container has no GPU. Run `sudo nvidia-ctk cdi generate \
                 --output=/etc/cdi/nvidia.yaml` on this server"
            ),
            Some(_) if gpu.is_nvidia => drop(command.arg("--device=nvidia.com/gpu=all")),
            Some(node) => drop(command.arg(format!("--device={}", node.display()))),
            None => {}
        }
        command.args(&self.options).arg(&self.image);
        if !inner.get_program().is_empty() {
            command.arg(inner.get_program()).args(inner.get_args());
        }
        (command, Running(name))
    }
}

fn knows_nvidia() -> bool {
    let files = DESCRIPTIONS
        .iter()
        .filter_map(|path| fs::read_dir(path).ok());
    let mut texts = files.flatten().flatten().map(|file| fs::read(file.path()));
    texts.any(|text| {
        let text = text.unwrap_or_default();
        text.windows(14).any(|part| part == b"nvidia.com/gpu")
    })
}

impl Drop for Running {
    fn drop(&mut self) {
        let ended = Command::new(PODMAN)
            .args(["rm", "--force", "--ignore", "--time", "2", &self.0])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status();
        if let Err(reason) = ended {
            log!("Can't end the container {}: {reason}", self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_have_short_names() {
        let title = |image: &str| {
            let container = Container {
                image: image.into(),
                options: Vec::new(),
            };
            container.title().to_owned()
        };
        assert_eq!(title("example.com:5000/3d/cad:2026.1"), "cad");
        assert_eq!(title("cad@sha256:0123"), "cad");
        assert_eq!(title("cad"), "cad");
    }
}
