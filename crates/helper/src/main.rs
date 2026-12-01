//! `mimamori-helper`: the only Mimamori component that ever runs with elevated privileges.
//!
//! It is invoked via `pkexec` (polkit action `io.github.chethankailash.Mimamori.manage-processes`)
//! to signal a process the user does not own. It accepts exactly one request, performs it,
//! and exits. See `docs/architecture.md` § "Privileged helper" and SRS FR-051, NFR-013/014.
//!
//! Status: **stub**. Argument validation is final; signal delivery through pidfd arrives in
//! milestone M3.
#![deny(unsafe_code)]

use std::process::ExitCode;

/// Exit codes are part of the UI ↔ helper contract.
mod exit {
    pub const USAGE: u8 = 2;
    #[allow(dead_code)] // used once signalling lands (M3)
    pub const GONE: u8 = 3;
    pub const REFUSED: u8 = 4;
    pub const OS_ERROR: u8 = 5;
}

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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(req) => {
            eprintln!(
                "mimamori-helper: signalling is not implemented yet (milestone M3): {req:?}"
            );
            ExitCode::from(exit::OS_ERROR)
        }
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
