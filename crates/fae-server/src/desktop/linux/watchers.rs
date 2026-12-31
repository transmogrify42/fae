//! Linux gives each person only so many file watchers for all their programs. Without any, some programs
//! end as soon as they start, and only say so in a log.

use fae_protocol::Problem;
use rustix::fs::inotify;
use rustix::io::Errno;

/// How many have to be left. Large programs take up to about ten.
const ENOUGH: usize = 12;

/// How many have to be left until the problem is over, so that it doesn't come and go.
const PLENTY: usize = 20;

const PROBLEM: Problem = Problem {
    title: "Apps may not open",
    text: "Linux is almost out of file watchers. To allow more, run this on the server:",
    command: "echo fs.inotify.max_user_instances=1024 | sudo tee /etc/sysctl.d/10-fae.conf\n\
        sudo sysctl -p /etc/sysctl.d/10-fae.conf",
};

/// Whether there are too few now. `is_known` if there already were.
pub fn problem(is_known: bool) -> Option<Problem<'static>> {
    let wanted = if is_known { PLENTY } else { ENOUGH };
    // Linux doesn't say how many are left. So this takes them, and gives them back at once.
    let taken: Result<Vec<_>, _> = (0..wanted)
        .map(|_| inotify::init(inotify::CreateFlags::CLOEXEC))
        .collect();
    (taken.err() == Some(Errno::MFILE)).then_some(PROBLEM)
}
