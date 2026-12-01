//! Formatting for user-visible numbers and states.

use gettextrs::gettext;
use gtk::glib;
use mimamori_core::process::ProcessState;
use mimamori_core::protocol::{AppStatus, ProtectReason};

pub fn percent(v: f64) -> String {
    if v < 0.05 {
        "0%".to_owned()
    } else if v < 10.0 {
        format!("{v:.1}%")
    } else {
        format!("{v:.0}%")
    }
}

pub fn bytes(b: u64) -> String {
    glib::format_size(b).to_string()
}

pub fn rate(bps: Option<f64>) -> String {
    match bps {
        None => "—".to_owned(),
        Some(v) if v < 1.0 => "0 B/s".to_owned(),
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(v) => format!("{}/s", glib::format_size(v as u64)),
    }
}

pub fn process_state(s: ProcessState) -> String {
    match s {
        ProcessState::Running | ProcessState::Sleeping | ProcessState::Idle => gettext("Running"),
        ProcessState::DiskSleep => gettext("Waiting"),
        ProcessState::Stopped => gettext("Suspended"),
        ProcessState::Zombie => gettext("Zombie"),
        ProcessState::Dead => gettext("Exiting"),
        ProcessState::Other(_) => gettext("Unknown"),
    }
}

pub fn app_status(s: AppStatus) -> String {
    match s {
        AppStatus::Running => gettext("Running"),
        AppStatus::NotResponding => gettext("Not responding"),
        AppStatus::Suspended => gettext("Suspended"),
    }
}

pub fn protect_reason(r: ProtectReason) -> String {
    match r {
        ProtectReason::Init => gettext("It is the system's init process."),
        ProtectReason::KernelThread => gettext("It is part of the Linux kernel."),
        ProtectReason::Itself => gettext("It is part of Mimamori."),
        ProtectReason::DisplayServer => {
            gettext("It draws your screen; ending it would end your session.")
        }
        ProtectReason::SessionLeader => {
            gettext("It manages your login session; ending it would log you out.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(3.64), "3.6%");
        assert_eq!(percent(42.4), "42%");
    }
}
