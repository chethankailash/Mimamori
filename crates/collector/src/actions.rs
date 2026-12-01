//! Process protection rules (SRS FR-052) and PID-reuse-safe signalling (SRS FR-050).

use mimamori_core::process::ProcessKey;
use mimamori_core::protocol::{ProtectReason, Protection, SignalKind, SignalOutcome};
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use crate::parse::{self, PidStat};
use crate::source::ProcFs;

/// Compositors and display servers. Killing one ends the graphical session.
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
    "labwc",
    "niri",
    "wayfire",
    "river",
    "gamescope",
];

/// Session managers (comm is truncated to 15 bytes by the kernel).
const SESSION_LEADERS: &[&str] = &[
    "gnome-session-b",
    "gnome-session",
    "gdm-wayland-ses",
    "gdm-x-session",
    "startplasma-way",
    "startplasma-x11",
    "ksmserver",
    "xfce4-session",
    "lxqt-session",
    "cinnamon-sessio",
    "mate-session",
    "sddm-helper",
    "lightdm",
];

/// Ending these needs confirmation: the session may stop working.
const SESSION_CRITICAL: &[&str] = &[
    "systemd",
    "systemd-logind",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-lau",
    "pipewire",
    "wireplumber",
    "gnome-shell-cal",
    "plasmashell",
    "gsd-xsettings",
];

/// Classifies a process. `self_pids` are the collector and the UI process.
pub fn protection(st: &PidStat, self_pids: &[u32]) -> Protection {
    if st.pid == 1 {
        return Protection::Protected(ProtectReason::Init);
    }
    if st.is_kernel_thread() {
        return Protection::Protected(ProtectReason::KernelThread);
    }
    if self_pids.contains(&st.pid) || st.comm == "mimamori" || st.comm == "mimamori-collec" {
        return Protection::Protected(ProtectReason::Itself);
    }
    if DISPLAY_SERVERS.contains(&st.comm.as_str()) {
        return Protection::Protected(ProtectReason::DisplayServer);
    }
    if SESSION_LEADERS.contains(&st.comm.as_str()) {
        return Protection::Protected(ProtectReason::SessionLeader);
    }
    if SESSION_CRITICAL.contains(&st.comm.as_str()) {
        return Protection::SessionCritical;
    }
    Protection::None
}

pub fn to_signal(kind: SignalKind) -> Signal {
    match kind {
        SignalKind::Term => Signal::TERM,
        SignalKind::Kill => Signal::KILL,
        SignalKind::Stop => Signal::STOP,
        SignalKind::Cont => Signal::CONT,
    }
}

/// Signals exactly the process identified by `key`:
///
/// 1. `pidfd_open(pid)` pins the process that currently has this PID.
/// 2. Its start time is re-read and compared with `key.start_time`. A mismatch means the PID
///    was reused, so nothing is sent.
/// 3. `pidfd_send_signal` targets the pinned process, even if the PID is recycled afterwards.
pub fn send_signal(
    fs: &ProcFs,
    key: ProcessKey,
    kind: SignalKind,
    self_pids: &[u32],
) -> SignalOutcome {
    let Some(pid) = i32::try_from(key.pid).ok().and_then(Pid::from_raw) else {
        return SignalOutcome::Gone;
    };
    let fd = match pidfd_open(pid, PidfdFlags::empty()) {
        Ok(fd) => fd,
        Err(Errno::SRCH) => return SignalOutcome::Gone,
        Err(e) => return SignalOutcome::Failed(e.raw_os_error()),
    };
    let Some(st) = fs
        .read(&format!("{}/stat", key.pid))
        .ok()
        .and_then(|t| parse::pid_stat(&t).ok())
    else {
        return SignalOutcome::Gone;
    };
    if st.start_time != key.start_time {
        return SignalOutcome::Gone;
    }
    if let Protection::Protected(reason) = protection(&st, self_pids) {
        return SignalOutcome::Refused(reason);
    }
    match pidfd_send_signal(&fd, to_signal(kind)) {
        Ok(()) => SignalOutcome::Sent,
        Err(Errno::SRCH) => SignalOutcome::Gone,
        Err(Errno::PERM) => SignalOutcome::PermissionDenied,
        Err(e) => SignalOutcome::Failed(e.raw_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn stat_of(pid: u32) -> PidStat {
        parse::pid_stat(&ProcFs::live().read(&format!("{pid}/stat")).unwrap()).unwrap()
    }

    #[test]
    fn protection_rules() {
        let mut st = stat_of(std::process::id());
        st.pid = 1;
        assert_eq!(
            protection(&st, &[]),
            Protection::Protected(ProtectReason::Init)
        );
        st.pid = 500;
        st.ppid = 2;
        assert_eq!(
            protection(&st, &[]),
            Protection::Protected(ProtectReason::KernelThread)
        );
        st.ppid = 1;
        st.comm = "gnome-shell".into();
        assert_eq!(
            protection(&st, &[]),
            Protection::Protected(ProtectReason::DisplayServer)
        );
        st.comm = "systemd".into();
        assert_eq!(protection(&st, &[]), Protection::SessionCritical);
        st.comm = "firefox".into();
        assert_eq!(
            protection(&st, &[500]),
            Protection::Protected(ProtectReason::Itself)
        );
        assert_eq!(protection(&st, &[]), Protection::None);
    }

    /// End-to-end against a real child process: a stale start time must never be signalled,
    /// and the correct key must be.
    #[test]
    fn signals_only_the_exact_process() {
        let fs = ProcFs::live();
        let mut child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        let st = stat_of(pid);

        let stale = ProcessKey {
            pid,
            start_time: st.start_time + 1,
        };
        assert_eq!(
            send_signal(&fs, stale, SignalKind::Kill, &[]),
            SignalOutcome::Gone
        );
        assert!(
            child.try_wait().unwrap().is_none(),
            "stale key must not kill"
        );

        let key = ProcessKey {
            pid,
            start_time: st.start_time,
        };
        assert_eq!(
            send_signal(&fs, key, SignalKind::Term, &[]),
            SignalOutcome::Sent
        );
        let status = child.wait().unwrap();
        assert!(!status.success());

        // Reaped: the key is now gone.
        assert_eq!(
            send_signal(&fs, key, SignalKind::Term, &[]),
            SignalOutcome::Gone
        );
    }

    #[test]
    fn other_users_processes_need_authorization() {
        // PID 1 is refused before permission matters; find a root-owned non-init process.
        let fs = ProcFs::live();
        if rustix::process::getuid().is_root() {
            return;
        }
        let target = fs.pids().unwrap().into_iter().find_map(|pid| {
            let st = parse::pid_stat(&fs.read(&format!("{pid}/stat")).ok()?).ok()?;
            let uid = parse::status_uid(&fs.read(&format!("{pid}/status")).ok()?)?;
            (uid == 0 && protection(&st, &[]) == Protection::None).then_some(ProcessKey {
                pid,
                start_time: st.start_time,
            })
        });
        if let Some(key) = target {
            // SIGCONT is harmless even if it were (wrongly) delivered.
            assert_eq!(
                send_signal(&fs, key, SignalKind::Cont, &[]),
                SignalOutcome::PermissionDenied
            );
        }
    }
}
