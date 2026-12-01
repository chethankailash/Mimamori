//! Mimamori UI (GTK 4 + libadwaita).
//!
//! Milestone M0: an empty, correctly configured window. The views (Apps, Performance,
//! Diagnosis, Details) arrive in M2/M4. See `docs/SRS.md`.
#![forbid(unsafe_code)]

mod config;
mod window;

use adw::prelude::*;
use gettextrs::{bind_textdomain_codeset, bindtextdomain, textdomain};
use gtk::glib;

/// Binds the gettext domain. We deliberately do **not** call `setlocale` ourselves: it is
/// `unsafe` (RUSTSEC-2026-0244) and this crate forbids `unsafe`. GTK calls
/// `setlocale(LC_ALL, "")` during startup, before any window or translated string is built.
fn init_i18n() {
    // A missing locale directory is not fatal; strings simply stay untranslated.
    let _ = bindtextdomain(config::GETTEXT_PACKAGE, config::LOCALEDIR);
    let _ = bind_textdomain_codeset(config::GETTEXT_PACKAGE, "UTF-8");
    let _ = textdomain(config::GETTEXT_PACKAGE);
}

fn main() -> glib::ExitCode {
    init_i18n();
    glib::set_application_name(config::APP_NAME);

    let app = adw::Application::builder()
        .application_id(config::APP_ID)
        .build();
    app.connect_activate(|app| {
        // Re-activating (e.g. launching again from the dock) focuses the existing window.
        if let Some(win) = app.active_window() {
            win.present();
            return;
        }
        window::build(app).present();
    });
    app.set_accels_for_action("window.close", &["<Ctrl>w"]);
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
    let quit = gtk::gio::ActionEntry::builder("quit")
        .activate(|app: &adw::Application, _, _| app.quit())
        .build();
    app.add_action_entries([quit]);

    app.run()
}
