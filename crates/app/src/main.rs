//! Mimamori UI (GTK 4 + libadwaita). See `docs/SRS.md` and `docs/architecture.md`.
#![forbid(unsafe_code)]

mod chart;
mod client;
mod columns;
mod config;
#[cfg(any(debug_assertions, feature = "devtools"))]
mod devtools;
mod diagnosis;
mod format;
mod list_page;
mod model;
mod performance;
mod profile;
mod properties;
mod settings;
mod startup;
mod tasks;
mod theme;
mod theme_picker;
mod viz;
mod window;

use adw::prelude::*;
use gettextrs::{bind_textdomain_codeset, bindtextdomain, gettext, textdomain};
use gtk::{gdk, gio, glib};

/// Binds the gettext domain. We deliberately do **not** call `setlocale` ourselves: it is
/// `unsafe` (RUSTSEC-2026-0244) and this crate forbids `unsafe`. GTK calls
/// `setlocale(LC_ALL, "")` during startup, before any window or translated string is built.
fn init_i18n() {
    // A missing locale directory is not fatal; strings simply stay untranslated.
    let _ = bindtextdomain(config::GETTEXT_PACKAGE, config::LOCALEDIR);
    let _ = bind_textdomain_codeset(config::GETTEXT_PACKAGE, "UTF-8");
    let _ = textdomain(config::GETTEXT_PACKAGE);
}

const CSS: &str = "
.numeric { font-feature-settings: 'tnum'; }
.perf-card { padding: 12px; }
.stat-tile { padding: 14px; }
";

fn startup(app: &adw::Application) {
    profile::mark("gtk-started");
    gtk::Window::set_default_icon_name(config::APP_ID);
    theme::init();
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let css = gtk::CssProvider::new();
    // Inline usage bars use a translucent accent; the color syntax depends on libadwaita.
    let accent = if theme::uses_css_variables() {
        "color-mix(in srgb, var(--accent-bg-color) 24%, transparent)"
    } else {
        "alpha(@accent_bg_color, 0.24)"
    };
    css.load_from_string(&format!(
        "{CSS}
levelbar.cell-meter trough {{ background: none; border: none; box-shadow: none; padding: 0; min-height: 20px; }}
levelbar.cell-meter block {{ min-height: 20px; border: none; border-radius: 4px; }}
levelbar.cell-meter block.filled {{ background-color: {accent}; }}
levelbar.cell-meter block.empty {{ background: none; }}
"
    ));
    gtk::style_context_add_provider_for_display(
        &display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Development builds: find the app icon in the source tree.
    #[cfg(debug_assertions)]
    gtk::IconTheme::for_display(&display)
        .add_search_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/icons"));

    let accels: &[(&str, &[&str])] = &[
        ("app.quit", &["<Ctrl>q"]),
        ("window.close", &["<Ctrl>w"]),
        ("win.search", &["<Ctrl>f"]),
        ("win.end-task", &["Delete"]),
        ("win.force-quit", &["<Shift>Delete"]),
        ("win.properties", &["<Alt>Return"]),
        ("win.shortcuts", &["<Ctrl>question"]),
        ("win.select-theme", &["<Ctrl>t"]),
        ("win.view::apps", &["<Ctrl>1"]),
        ("win.view::performance", &["<Ctrl>2"]),
        ("win.view::diagnosis", &["<Ctrl>3"]),
        ("win.view::details", &["<Ctrl>4"]),
        ("win.view::startup", &["<Ctrl>5"]),
    ];
    for (action, keys) in accels {
        app.set_accels_for_action(action, keys);
    }

    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &adw::Application, _, _| app.quit())
        .build();
    let about = gio::ActionEntry::builder("about")
        .activate(|app: &adw::Application, _, _| {
            let dialog = adw::AboutDialog::builder()
                .application_name(config::APP_NAME)
                .application_icon(config::APP_ID)
                .developer_name(gettext("Mimamori contributors"))
                .version(env!("CARGO_PKG_VERSION"))
                .website("https://github.com/chethankailash/Mimamori")
                .issue_url("https://github.com/chethankailash/Mimamori/issues")
                .license_type(gtk::License::Gpl30)
                .comments(gettext(
                    "See which app is slowing your computer and close it safely. Mimamori (見守り) means “watching over”.",
                ))
                .build();
            dialog.present(app.active_window().as_ref());
        })
        .build();
    app.add_action_entries([quit, about]);
}

fn main() -> glib::ExitCode {
    profile::start();
    // Start sampling in parallel with GTK's initialization.
    client::prespawn();
    init_i18n();
    glib::set_application_name(config::APP_NAME);

    let app = adw::Application::builder()
        .application_id(config::APP_ID)
        .build();
    app.connect_startup(startup);
    app.connect_activate(|app| {
        // Launching again (for example from the dock) focuses the existing window.
        if let Some(win) = app.active_window() {
            win.present();
            return;
        }
        let win = window::build(app);
        profile::mark("window-built");
        win.present();
    });
    app.run()
}
