//! Stops the programs of a desktop, and lets them go on later. Meanwhile they stay in memory and use no
//! processor.
//!
//! Signals do that, because they work everywhere and without root. Linux can also freeze a control group
//! as a whole, but only root can make one where systemd gives people none of their own: in containers, on
//! older systems, and for desktops of the managed service.

use super::OWN_DISPLAY;
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, WaitOptions, getpid, getsid, kill_process,
    set_child_subreaper, waitid, waitpid,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long it may take until all have stopped. One that waits for a disk stops later by itself.
const PATIENCE: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_micros(200);

/// Waits until its input ends, and lets those programs go on whose numbers it got. The last ones come first.
const GUARD: &str = r#"while read -r one; do all="$one $all"; done; kill -CONT $all"#;

/// Makes this process the parent of all programs in the desktop whose own parent has ended. Otherwise some
/// couldn't be found: Chrome overwrites its variables.
pub fn adopt() {
    if let Err(reason) = set_child_subreaper(Some(getpid())) {
        log!("Can't keep track of all programs: {reason}");
    }
}

/// Lets those go that have ended since. Nobody else waits for them.
pub fn bury() {
    let any = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    if !matches!(waitid(WaitId::All, any), Ok(Some(_))) {
        return;
    }
    let (own, session) = (getpid(), getsid(None).ok());
    let is_adopted = |program: &Program| {
        // Those that Fae has started are in its own group, or lead one in its session.
        let is_ours = Some(program.session) == session
            && (program.group == own || program.group == program.number);
        program.parent == Some(own) && program.state == 'Z' && !is_ours
    };
    for program in all().values().filter(|program| is_adopted(program)) {
        let _ = waitpid(Some(program.number), WaitOptions::NOHANG);
    }
}

/// The programs of a desktop, which are stopped until this is dropped.
pub struct Frozen {
    /// Parents come before their children.
    stopped: Vec<Pid>,
    /// Lets them go on if Fae ends without doing that. It isn't called `fae`, so that ending everything
    /// with that name doesn't end it too.
    guard: Child,
}

impl Frozen {
    pub fn new(display: u32) -> io::Result<Self> {
        let guard = Command::new("sh")
            .args(["-c", GUARD])
            // It must not stop with the others.
            .env(OWN_DISPLAY, "")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Ctrl+C doesn't reach it there.
            .process_group(0)
            .spawn()?;
        let mut frozen = Self {
            stopped: Vec::new(),
            guard,
        };
        frozen.stop_all(display)?;
        Ok(frozen)
    }

    pub fn count(&self) -> usize {
        self.stopped.len()
    }

    /// A shell must not see that a program in it has stopped, because it would take the terminal back.
    /// So it stops before that program does, and goes on after it.
    fn stop_all(&mut self, display: u32) -> io::Result<()> {
        let started = Instant::now();
        let mut known = HashSet::new();
        // Some may start others before they stop.
        loop {
            let all = all();
            let mut new: Vec<_> = (all.values())
                .filter(|program| !known.contains(&program.number) && program.is_in(display, &all))
                .collect();
            if new.is_empty() {
                return Ok(());
            }
            new.sort_by_key(|program| program.depth(&all));
            for program in new {
                known.insert(program.number);
                // Whoever has stopped it wants it to stay so, and a debugger would take it for a problem
                // in the program.
                if matches!(program.state, 'T' | 't') || is_traced(program.number) {
                    continue;
                }
                let guard = self.guard.stdin.as_mut().expect("it is piped");
                writeln!(guard, "{}", program.number)?;
                // Those of other people, such as after `sudo`, go on.
                if kill_process(program.number, Signal::STOP).is_err() {
                    continue;
                }
                self.stopped.push(program.number);
                while !has_stopped(program.number) && started.elapsed() < PATIENCE {
                    std::thread::sleep(LOOK);
                }
            }
        }
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        for &program in self.stopped.iter().rev() {
            // It can have been killed meanwhile.
            let _ = kill_process(program, Signal::CONT);
        }
        let _ = self.guard.kill();
        let _ = self.guard.wait();
    }
}

struct Program {
    number: Pid,
    /// None if it is outside of this container.
    parent: Option<Pid>,
    /// As the system calls it, such as `T` for stopped.
    state: char,
    group: Pid,
    session: Pid,
}

impl Program {
    fn read(number: Pid) -> Option<Self> {
        let text = fs::read(format!("/proc/{number}/stat")).ok()?;
        let text = String::from_utf8_lossy(&text);
        // Its name can have spaces and brackets.
        let mut parts = text.rsplit_once(')')?.1.split_whitespace();
        let state = parts.next()?.chars().next()?;
        let mut next = || Pid::from_raw(parts.next()?.parse().ok()?);
        let parent = next();
        Some(Self {
            number,
            parent,
            state,
            group: next()?,
            session: next()?,
        })
    }

    /// Itself and those above it, the nearest first.
    fn line<'a>(&'a self, all: &'a HashMap<Pid, Self>) -> impl Iterator<Item = &'a Self> {
        let mut line = std::iter::successors(Some(self), |one| all.get(&one.parent?));
        // They change while Fae reads them, so there could be a circle.
        std::iter::from_fn(move || line.next()).take(all.len())
    }

    fn depth(&self, all: &HashMap<Pid, Self>) -> usize {
        self.line(all).count()
    }

    /// Programs know their desktop from a variable. What Fae itself needs has an empty one, and so does
    /// everything of another desktop's Fae that was started in this one.
    fn is_in(&self, display: u32, all: &HashMap<Pid, Self>) -> bool {
        let own = getpid();
        for program in self.line(all) {
            if program.number == own {
                return self.number != own;
            }
            if let Some(known) = own_display_of(program.number) {
                return known == display.to_string();
            }
        }
        false
    }
}

/// All that run on this computer.
fn all() -> HashMap<Pid, Program> {
    let folders = fs::read_dir("/proc").into_iter().flatten().flatten();
    folders
        .filter_map(|folder| {
            let number = Pid::from_raw(folder.file_name().to_str()?.parse().ok()?)?;
            Some((number, Program::read(number)?))
        })
        .collect()
}

/// None if it doesn't say so, or doesn't let this person see it.
fn own_display_of(program: Pid) -> Option<String> {
    let variables = fs::read(format!("/proc/{program}/environ")).ok()?;
    variables.split(|&byte| byte == 0).find_map(|variable| {
        let value = variable.strip_prefix(OWN_DISPLAY.as_bytes())?;
        Some(String::from_utf8_lossy(value.strip_prefix(b"=")?).into_owned())
    })
}

fn is_traced(program: Pid) -> bool {
    let about = fs::read_to_string(format!("/proc/{program}/status")).unwrap_or_default();
    let tracer = about
        .lines()
        .find_map(|line| line.strip_prefix("TracerPid:"));
    tracer.is_some_and(|tracer| tracer.trim() != "0")
}

fn has_stopped(program: Pid) -> bool {
    // One that has ended is fine too.
    Program::read(program).is_none_or(|program| matches!(program.state, 'T' | 't' | 'Z' | 'X'))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::Mutex;

    /// To tests, the programs of others that don't know their desktop look like their own.
    pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// One program in the desktop, one that has forgotten its desktop, one whose parent has ended, and one
    /// that someone has stopped.
    const PROGRAMS: &str = r#"
        env -u FAE_DISPLAY sleep 1000 & echo $!
        (env -u FAE_DISPLAY setsid sleep 1000 & echo $!)
        sleep 1000 & kill -STOP $!; echo $!
        echo $$; read -r _"#;

    fn start() -> (Child, Vec<Pid>) {
        let mut shell = Command::new("sh")
            .args(["-c", PROGRAMS])
            .env(OWN_DISPLAY, "4322")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(shell.stdout.as_mut().unwrap()).lines();
        let numbers = lines.take(4).map(|line| line.unwrap().parse().unwrap());
        let programs = numbers.map(|number| Pid::from_raw(number).unwrap());
        let programs = programs.collect();
        (shell, programs)
    }

    fn are_stopped(programs: &[Pid]) -> Vec<bool> {
        let is_stopped = |program: &Pid| Program::read(*program).unwrap().state == 'T';
        programs.iter().map(is_stopped).collect()
    }

    fn end((mut shell, programs): (Child, Vec<Pid>)) {
        for program in programs {
            let _ = kill_process(program, Signal::KILL);
        }
        let _ = shell.wait();
    }

    #[test]
    fn all_programs_of_a_desktop_stop_and_go_on() {
        let _turn = ONE_AT_A_TIME.lock();
        adopt();
        let ours = start();
        // Fae itself needs this one.
        let mut other = Command::new("sleep")
            .arg("1000")
            .env(OWN_DISPLAY, "")
            .spawn()
            .unwrap();
        // So that they have all started.
        std::thread::sleep(Duration::from_millis(200));
        let (before, all) = ([false, false, true, false], [true; 4]);
        assert_eq!(are_stopped(&ours.1), before);

        let frozen = Frozen::new(4322).unwrap();
        assert_eq!(are_stopped(&ours.1), all);
        assert_eq!(are_stopped(&[Pid::from_child(&other)]), [false]);
        let place = |program| frozen.stopped.iter().position(|one| *one == program);
        assert!(place(ours.1[3]) < place(ours.1[0]));
        assert_eq!(place(ours.1[2]), None);
        drop(frozen);
        assert_eq!(are_stopped(&ours.1), before);

        // As if Fae had crashed.
        let mut frozen = Frozen::new(4322).unwrap();
        assert_eq!(are_stopped(&ours.1), all);
        drop(frozen.guard.stdin.take());
        frozen.guard.wait().unwrap();
        assert_eq!(are_stopped(&ours.1), before);

        // Nothing is left of one that has ended without a parent.
        let orphan = ours.1[1];
        end(ours);
        other.kill().unwrap();
        other.wait().unwrap();
        let started = Instant::now();
        while Program::read(orphan).is_some() && started.elapsed() < PATIENCE {
            bury();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(Program::read(orphan).is_none());
    }
}
