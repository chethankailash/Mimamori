//! Ending, force-quitting, suspending and resuming tasks (SRS FR-014..FR-016, FR-050..FR-053).

use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::{gio, glib};
use mimamori_core::process::ProcessKey;
use mimamori_core::protocol::{ProtectReason, Protection, SignalKind, SignalOutcome};

use crate::client::{in_flatpak, locate_binary};
use crate::format;
use crate::model::{RowKind, TaskRow};
use crate::window::Ui;

/// How long a task gets to close after "End task" before Force quit is offered (FR-014).
const GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
struct Summary {
    sent: usize,
    gone: usize,
    denied: Vec<ProcessKey>,
    refused: Vec<ProtectReason>,
    failed: usize,
}

fn summarize(results: &[(ProcessKey, SignalOutcome)]) -> Summary {
    let mut s = Summary::default();
    for (k, o) in results {
        match o {
            SignalOutcome::Sent => s.sent += 1,
            SignalOutcome::Gone => s.gone += 1,
            SignalOutcome::PermissionDenied => s.denied.push(*k),
            SignalOutcome::Refused(r) => s.refused.push(*r),
            SignalOutcome::Failed(_) => s.failed += 1,
        }
    }
    s
}

fn toast(ui: &Ui, text: &str) {
    ui.toasts.add_toast(adw::Toast::new(text));
}

fn signal_name(kind: SignalKind) -> &'static str {
    match kind {
        SignalKind::Term => "TERM",
        SignalKind::Kill => "KILL",
        SignalKind::Stop => "STOP",
        SignalKind::Cont => "CONT",
    }
}

/// Signals processes the user does not own through `pkexec mimamori-helper` (FR-051).
/// Calls `done(true)` if every process was handled.
fn authorize_and_signal(
    ui: &Rc<Ui>,
    name: String,
    keys: Vec<ProcessKey>,
    kind: SignalKind,
    done: impl FnOnce(bool) + 'static,
) {
    let helper = if in_flatpak() {
        None
    } else {
        locate_binary("mimamori-helper")
    };
    let Some(helper) = helper else {
        toast(
            ui,
            &gettext("{name} belongs to another user, and this installation cannot request administrator access.")
                .replace("{name}", &name),
        );
        done(false);
        return;
    };
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        for key in keys {
            let pid = key.pid.to_string();
            let start = key.start_time.to_string();
            let argv: [&std::ffi::OsStr; 6] = [
                "pkexec".as_ref(),
                helper.as_os_str(),
                "signal".as_ref(),
                pid.as_ref(),
                start.as_ref(),
                signal_name(kind).as_ref(),
            ];
            let proc = match gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDERR_SILENCE) {
                Ok(p) => p,
                Err(e) => {
                    toast(&ui, &e.to_string());
                    done(false);
                    return;
                }
            };
            if proc.wait_future().await.is_err() || !proc.has_exited() {
                done(false);
                return;
            }
            match proc.exit_status() {
                0 | 3 => {} // done, or already exited
                4 => {
                    toast(
                        &ui,
                        &gettext("{name} is protected and was not changed.")
                            .replace("{name}", &name),
                    );
                    done(false);
                    return;
                }
                126 | 127 => {
                    toast(&ui, &gettext("Authorization was not granted."));
                    done(false);
                    return;
                }
                _ => {
                    toast(
                        &ui,
                        &gettext("Could not change {name}.").replace("{name}", &name),
                    );
                    done(false);
                    return;
                }
            }
        }
        done(true);
    });
}

/// Sends `kind`, asking for authorization when needed, then calls `then` with whether
/// anything was delivered.
fn deliver(
    ui: &Rc<Ui>,
    name: String,
    targets: Vec<ProcessKey>,
    kind: SignalKind,
    then: impl FnOnce(bool) + 'static,
) {
    let ui2 = ui.clone();
    ui.client.signal(targets, kind, move |results| {
        let s = summarize(&results);
        if let Some(r) = s.refused.first() {
            toast(&ui2, &format!("{} {}", gettext("{name} can't be changed.").replace("{name}", &name), format::protect_reason(*r)));
        }
        if s.failed > 0 {
            toast(&ui2, &gettext("Could not change {name}.").replace("{name}", &name));
        }
        if s.denied.is_empty() {
            then(s.sent > 0 || s.gone > 0);
            return;
        }
        let n = u32::try_from(s.denied.len()).unwrap_or(u32::MAX);
        let dialog = adw::AlertDialog::new(
            Some(&gettext("Administrator Access Needed")),
            Some(
                &ngettext(
                    "{name} has {n} process that belongs to another user. Authenticate to change it?",
                    "{name} has {n} processes that belong to another user. Authenticate to change them?",
                    n,
                )
                .replace("{name}", &name)
                .replace("{n}", &n.to_string()),
            ),
        );
        dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("auth", &gettext("_Authenticate…"))]);
        dialog.set_response_appearance("auth", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("auth"));
        dialog.set_close_response("cancel");
        let ui3 = ui2.clone();
        let denied = s.denied.clone();
        let some_sent = s.sent > 0;
        let then = std::cell::Cell::new(Some(then));
        dialog.connect_response(None, move |_, resp| {
            let Some(then) = then.take() else { return };
            if resp == "auth" {
                authorize_and_signal(&ui3, name.clone(), denied.clone(), kind, move |ok| then(ok || some_sent));
            } else {
                then(some_sent);
            }
        });
        dialog.present(Some(&ui2.window));
    });
}

fn confirm(
    ui: &Rc<Ui>,
    heading: &str,
    body: &str,
    action_label: &str,
    on_yes: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_responses(&[("cancel", &gettext("_Cancel")), ("yes", action_label)]);
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(None, move |_, resp| {
        if resp == "yes" {
            on_yes();
        }
    });
    dialog.present(Some(&ui.window));
}

/// Checks protection. Returns `None` if the action must not proceed.
fn check_protection(ui: &Rc<Ui>, row: &TaskRow) -> Option<bool> {
    let d = row.data();
    if d.kind == RowKind::Group {
        return None;
    }
    match d.protection {
        Protection::Protected(r) if d.kind == RowKind::Process => {
            toast(
                ui,
                &format!(
                    "{} {}",
                    gettext("{name} can't be ended.").replace("{name}", &d.label),
                    format::protect_reason(r)
                ),
            );
            None
        }
        Protection::SessionCritical => Some(true),
        _ => Some(false),
    }
}

/// Force quit with confirmation (FR-014 step 2, `Shift+Delete`).
pub fn force_quit(ui: &Rc<Ui>, row: &TaskRow) {
    if check_protection(ui, row).is_none() {
        return;
    }
    let (name, targets) = {
        let d = row.data();
        (d.label.clone(), d.targets())
    };
    if targets.is_empty() {
        return;
    }
    let n = u32::try_from(targets.len()).unwrap_or(u32::MAX);
    let body = ngettext(
        "{name} will be stopped immediately. Unsaved work will be lost.",
        "{name} and its {n} processes will be stopped immediately. Unsaved work will be lost.",
        n,
    )
    .replace("{name}", &name)
    .replace("{n}", &n.to_string());
    let ui2 = ui.clone();
    confirm(
        ui,
        &gettext("Force Quit {name}?").replace("{name}", &name),
        &body,
        &gettext("_Force Quit"),
        move || {
            let ui3 = ui2.clone();
            let name2 = name.clone();
            let targets2 = targets.clone();
            deliver(
                &ui2,
                name.clone(),
                targets.clone(),
                SignalKind::Kill,
                move |_| {
                    report_after(&ui3, name2, targets2, Duration::from_millis(800));
                },
            );
        },
    );
}

/// Reports whether the targets are gone after `delay`.
fn report_after(ui: &Rc<Ui>, name: String, targets: Vec<ProcessKey>, delay: Duration) {
    let ui = ui.clone();
    glib::timeout_add_local_once(delay, move || {
        if targets.iter().any(|k| ui.store.is_alive(k)) {
            toast(
                &ui,
                &gettext("{name} is still running.").replace("{name}", &name),
            );
        } else {
            toast(&ui, &gettext("{name} was closed.").replace("{name}", &name));
        }
    });
}

/// End task: ask to close, then offer Force quit if it doesn't (FR-014, `Delete`).
pub fn end_task(ui: &Rc<Ui>, row: &TaskRow) {
    let Some(critical) = check_protection(ui, row) else {
        return;
    };
    let (name, targets) = {
        let d = row.data();
        (d.label.clone(), d.targets())
    };
    if targets.is_empty() {
        return;
    }
    let go = {
        let ui = ui.clone();
        let name = name.clone();
        move || {
            let ui2 = ui.clone();
            let name2 = name.clone();
            let targets2 = targets.clone();
            deliver(
                &ui,
                name.clone(),
                targets.clone(),
                SignalKind::Term,
                move |delivered| {
                    if delivered {
                        escalate_if_needed(&ui2, name2, targets2);
                    }
                },
            );
        }
    };
    if critical {
        confirm(
            ui,
            &gettext("End {name}?").replace("{name}", &name),
            &gettext("{name} is part of your desktop session. Ending it may log you out or make the desktop stop working.")
                .replace("{name}", &name),
            &gettext("_End Anyway"),
            go,
        );
    } else {
        go();
    }
}

fn escalate_if_needed(ui: &Rc<Ui>, name: String, targets: Vec<ProcessKey>) {
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        // Report success as soon as everything has exited; offer Force quit after GRACE.
        let start = std::time::Instant::now();
        let alive = loop {
            glib::timeout_future(Duration::from_millis(250)).await;
            let alive: Vec<ProcessKey> = targets
                .iter()
                .copied()
                .filter(|k| ui.store.is_alive(k))
                .collect();
            if alive.is_empty() || start.elapsed() >= GRACE {
                break alive;
            }
        };
        if alive.is_empty() {
            toast(&ui, &gettext("{name} was closed.").replace("{name}", &name));
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(&gettext("{name} Is Not Closing").replace("{name}", &name)),
            Some(&gettext(
                "It may be busy or not responding. Force quit stops it immediately; unsaved work will be lost.",
            )),
        );
        dialog.add_responses(&[
            ("wait", &gettext("_Keep Waiting")),
            ("force", &gettext("_Force Quit")),
        ]);
        dialog.set_response_appearance("force", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("wait"));
        dialog.set_close_response("wait");
        let ui2 = ui.clone();
        dialog.connect_response(None, move |_, resp| {
            if resp == "force" {
                let ui3 = ui2.clone();
                let name2 = name.clone();
                let alive2 = alive.clone();
                deliver(
                    &ui2,
                    name.clone(),
                    alive.clone(),
                    SignalKind::Kill,
                    move |_| {
                        report_after(&ui3, name2, alive2, Duration::from_millis(800));
                    },
                );
            }
        });
        dialog.present(Some(&ui.window));
    });
}

/// Suspend or resume (FR-016).
pub fn toggle_suspend(ui: &Rc<Ui>, row: &TaskRow) {
    if check_protection(ui, row).is_none() {
        return;
    }
    let (name, targets, suspended) = {
        let d = row.data();
        (d.label.clone(), d.targets(), d.is_suspended())
    };
    if targets.is_empty() {
        return;
    }
    let kind = if suspended {
        SignalKind::Cont
    } else {
        SignalKind::Stop
    };
    let ui2 = ui.clone();
    deliver(ui, name.clone(), targets, kind, move |ok| {
        if ok {
            let msg = if suspended {
                gettext("{name} was resumed.")
            } else {
                gettext("{name} was suspended. Resume it to continue.")
            };
            toast(&ui2, &msg.replace("{name}", &name));
        }
    });
}

/// Opens the properties dialog for a process row.
pub fn properties(ui: &Rc<Ui>, row: &TaskRow) {
    let Some(key) = row.data().key else {
        return;
    };
    let ui2 = ui.clone();
    ui.client.details(key, move |d| match d {
        Some(d) => crate::properties::show(&ui2.window, &d),
        None => toast(&ui2, &gettext("The process has already exited.")),
    });
}
