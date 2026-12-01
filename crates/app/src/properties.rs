//! Process properties dialog (SRS FR-043).

use adw::prelude::*;
use gettextrs::gettext;
use gtk::glib;
use mimamori_core::protocol::ProcessDetails;

use crate::format;

fn row(group: &adw::PreferencesGroup, title: &str, value: &str) {
    let r = adw::ActionRow::builder()
        .title(title)
        .subtitle(if value.is_empty() { "—" } else { value })
        .subtitle_selectable(true)
        .build();
    r.add_css_class("property");
    group.add(&r);
}

fn started_text(unix: Option<u64>) -> String {
    let Some(t) = unix.and_then(|t| i64::try_from(t).ok()) else {
        return "—".into();
    };
    let when = glib::DateTime::from_unix_local(t)
        .ok()
        .and_then(|d| d.format("%c").ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let now = glib::DateTime::now_local().map_or(t, |d| d.to_unix());
    let secs = u64::try_from(now - t).unwrap_or(0);
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    format!(
        "{when} ({})",
        gettext("running for {}").replace("{}", &format!("{h}:{m:02}:{s:02}"))
    )
}

pub fn show(parent: &impl IsA<gtk::Widget>, d: &ProcessDetails) {
    let page = adw::PreferencesPage::new();
    let general = adw::PreferencesGroup::new();
    row(&general, &gettext("Command Line"), &d.cmdline);
    row(
        &general,
        &gettext("Executable"),
        d.exe.as_deref().unwrap_or(""),
    );
    row(
        &general,
        &gettext("User"),
        &format!("{} ({})", d.user, d.uid),
    );
    row(&general, &gettext("Process ID"), &d.key.pid.to_string());
    row(&general, &gettext("Parent Process ID"), &d.ppid.to_string());
    row(&general, &gettext("Started"), &started_text(d.started_unix));
    page.add(&general);

    let res = adw::PreferencesGroup::builder()
        .title(gettext("Resources"))
        .build();
    row(&res, &gettext("State"), &format::process_state(d.state));
    row(&res, &gettext("Threads"), &d.threads.to_string());
    row(&res, &gettext("Priority (nice)"), &d.nice.to_string());
    row(
        &res,
        &gettext("Resident Memory (RSS)"),
        &format::bytes(d.rss_bytes),
    );
    row(
        &res,
        &gettext("Proportional Memory (PSS)"),
        &d.pss_bytes.map_or_else(
            || gettext("Not available for other users' processes"),
            format::bytes,
        ),
    );
    page.add(&res);

    let sys = adw::PreferencesGroup::builder()
        .title(gettext("System"))
        .build();
    row(
        &sys,
        &gettext("Control Group"),
        d.cgroup.as_deref().unwrap_or(""),
    );
    row(&sys, &gettext("App ID"), d.app_id.as_deref().unwrap_or(""));
    row(
        &sys,
        &gettext("Sandbox"),
        d.sandbox.as_deref().unwrap_or(""),
    );
    page.add(&sys);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(gettext("{} Properties").replace("{}", &d.name))
        .content_width(560)
        .content_height(640)
        .child(&toolbar)
        .build();
    dialog.present(Some(parent));
}
