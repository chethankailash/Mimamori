//! `mimamori-helper`: the only Mimamori component that ever runs with elevated privileges.
//!
//! It is invoked via `pkexec` (polkit action `io.github.chethankailash.Mimamori.manage-processes`)
//! to signal a process the user does not own. It accepts exactly one request, performs it,
//! and exits. See `docs/architecture.md` § "Privileged helper" and SRS FR-051, NFR-013/014.
//!
//! Like the collector, it signals through a pidfd after re-checking the process start time, so a
//! recycled PID is never signalled (SRS FR-050). It refuses init, kernel threads and display
//! servers on its own, without trusting the caller.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, pidfd_open, pidfd_send_signal};

/// Exit codes are part of the UI ↔ helper contract.
mod exit {
    pub const USAGE: u8 = 2;
    pub const GONE: u8 = 3;
    pub const REFUSED: u8 = 4;
    pub const OS_ERROR: u8 = 5;
}

/// Display servers: ending one would end a user's graphical session.
const DISPLAY_SERVERS: &[&str] = &[
    "gnome-shell",
    "kwin_wayland",
    "kwin_x11",
    "Xwayland",
    "Xorg",
    "sway",
    "Hyprland",
    "weston",
    "mutter",
    "cosmic-comp",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signal {
    Term,
    Kill,
    Stop,
    Cont,
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    pid: u32,
    start_time: u64,
    signal: Signal,
}

#[derive(Debug, PartialEq, Eq)]
enum ArgError {
    Usage,
    Refused,
}

/// Grammar: `signal <pid> <start_time> <TERM|KILL|STOP|CONT>`. Exactly 4 arguments.
fn parse_args<S: AsRef<str>>(args: &[S]) -> Result<Request, ArgError> {
    let [verb, pid, start, sig] = args else {
        return Err(ArgError::Usage);
    };
    if verb.as_ref() != "signal" {
        return Err(ArgError::Usage);
    }
    // Reject signs, whitespace and leading '+' that `parse` would otherwise accept.
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid.as_ref()) || !digits(start.as_ref()) {
        return Err(ArgError::Usage);
    }
    let pid: u32 = pid.as_ref().parse().map_err(|_| ArgError::Usage)?;
    let start_time: u64 = start.as_ref().parse().map_err(|_| ArgError::Usage)?;
    let signal = match sig.as_ref() {
        "TERM" => Signal::Term,
        "KILL" => Signal::Kill,
        "STOP" => Signal::Stop,
        "CONT" => Signal::Cont,
        _ => return Err(ArgError::Usage),
    };
    // PID 0 means "own process group" and PID 1 is init; kthreadd (2) is never a target.
    if pid <= 2 {
        return Err(ArgError::Refused);
    }
    Ok(Request {
        pid,
        start_time,
        signal,
    })
}

/// `(comm, ppid, start_time)` from `/proc/[pid]/stat`. `comm` is delimited by the first `(`
/// and the last `)` because it may contain both.
fn parse_stat(text: &str) -> Option<(&str, u32, u64)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?;
    let f: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    Some((comm, f.get(1)?.parse().ok()?, f.get(19)?.parse().ok()?))
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Sent,
    Gone,
    Refused,
    OsError(Errno),
}

fn run(req: &Request) -> Outcome {
    let Some(pid) = i32::try_from(req.pid).ok().and_then(Pid::from_raw) else {
        return Outcome::Gone;
    };
    // Pin the process first, then verify it is the one the user saw.
    let fd = match pidfd_open(pid, PidfdFlags::empty()) {
        Ok(fd) => fd,
        Err(Errno::SRCH) => return Outcome::Gone,
        Err(e) => return Outcome::OsError(e),
    };
    let Ok(text) = std::fs::read_to_string(format!("/proc/{}/stat", req.pid)) else {
        return Outcome::Gone;
    };
    let Some((comm, ppid, start_time)) = parse_stat(&text) else {
        return Outcome::Gone;
    };
    if start_time != req.start_time {
        return Outcome::Gone;
    }
    if ppid == 2 || DISPLAY_SERVERS.contains(&comm) {
        return Outcome::Refused;
    }
    let sig = match req.signal {
        Signal::Term => rustix::process::Signal::TERM,
        Signal::Kill => rustix::process::Signal::KILL,
        Signal::Stop => rustix::process::Signal::STOP,
        Signal::Cont => rustix::process::Signal::CONT,
    };
    match pidfd_send_signal(&fd, sig) {
        Ok(()) => Outcome::Sent,
        Err(Errno::SRCH) => Outcome::Gone,
        Err(e) => Outcome::OsError(e),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(req) => match run(&req) {
            Outcome::Sent => ExitCode::SUCCESS,
            Outcome::Gone => {
                eprintln!("mimamori-helper: the process has already exited");
                ExitCode::from(exit::GONE)
            }
            Outcome::Refused => {
                eprintln!("mimamori-helper: refusing to signal a protected process");
                ExitCode::from(exit::REFUSED)
            }
            Outcome::OsError(e) => {
                eprintln!("mimamori-helper: {e}");
                ExitCode::from(exit::OS_ERROR)
            }
        },
        Err(ArgError::Refused) => {
            eprintln!("mimamori-helper: refusing to signal a protected process");
            ExitCode::from(exit::REFUSED)
        }
        Err(ArgError::Usage) => {
            eprintln!("usage: mimamori-helper signal <pid> <start_time> <TERM|KILL|STOP|CONT>");
            ExitCode::from(exit::USAGE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_parsing() {
        let s = "77 (a) (b)) S 1 77 77 0 -1 0 0 0 0 0 1 1 0 0 20 0 1 0 4242 0 0";
        assert_eq!(parse_stat(s), Some(("a) (b)", 1, 4242)));
        assert_eq!(parse_stat("1 (x) S"), None);
    }

    #[test]
    fn signals_own_child_and_refuses_stale_key() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let (_, _, start_time) = parse_stat(&text).unwrap();
        let stale = Request {
            pid,
            start_time: start_time + 1,
            signal: Signal::Kill,
        };
        assert_eq!(run(&stale), Outcome::Gone);
        assert!(child.try_wait().unwrap().is_none());
        let ok = Request {
            pid,
            start_time,
            signal: Signal::Kill,
        };
        assert_eq!(run(&ok), Outcome::Sent);
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn accepts_valid_request() {
        assert_eq!(
            parse_args(&["signal", "4242", "987654", "TERM"]),
            Ok(Request {
                pid: 4242,
                start_time: 987_654,
                signal: Signal::Term
            })
        );
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            &["signal", "4242", "1"][..],
            &["signal", "4242", "1", "TERM", "extra"],
            &["kill", "4242", "1", "TERM"],
            &["signal", "-1", "1", "TERM"],
            &["signal", "+42", "1", "TERM"],
            &["signal", " 42", "1", "TERM"],
            &["signal", "42", "1", "term"],
            &["signal", "42", "1", "HUP"],
            &["signal", "99999999999", "1", "KILL"],
            &["signal", "", "1", "KILL"],
        ] {
            assert_eq!(parse_args(bad), Err(ArgError::Usage), "{bad:?}");
        }
    }

    #[test]
    fn refuses_protected_pids() {
        for pid in ["0", "1", "2"] {
            assert_eq!(
                parse_args(&["signal", pid, "1", "KILL"]),
                Err(ArgError::Refused)
            );
        }
    }
}
