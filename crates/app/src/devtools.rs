//! Development-only helpers (compiled into debug builds only).
//!
//! * `MIMAMORI_SCREENSHOT=/path/prefix` renders each view to `<prefix>-<view>.png` a few seconds
//!   after startup, then quits. Used to review the UI and to produce `AppStream` screenshots
//!   without an external screenshot tool (Wayland restricts those).
//!   `MIMAMORI_SCREENSHOT_VIEWS` takes a comma list of views plus `theme:<id>`, `scheme:light`,
//!   `scheme:dark`, `picker` and `perf-end` steps; `MIMAMORI_SCREENSHOT_SIZE=WxH` sets the size.
//! * `MIMAMORI_DEMO_END=/path/prefix` exercises End Task through the real UI action: it spawns a
//!   cooperative child and one that ignores SIGTERM, ends both, and captures the results.

use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

use crate::window::Ui;

const VIEWS: [&str; 5] = ["apps", "performance", "diagnosis", "details", "startup"];

fn save(window: &adw::ApplicationWindow, path: &str) -> Result<(), String> {
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let (w, h) = (window.width(), window.height());
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    let node = snapshot.to_node().ok_or("empty render")?;
    let renderer = window.renderer().ok_or("no renderer")?;
    let texture = renderer.render_texture(node, None);
    texture.save_to_png(path).map_err(|e| e.to_string())
}

fn select_pid(ui: &Ui, pid: u32) -> bool {
    let row = ui
        .store
        .processes
        .iter::<crate::model::TaskRow>()
        .filter_map(Result::ok)
        .find(|r| r.pid() == pid);
    let Some(row) = row else { return false };
    ui.stack.set_visible_child_name("details");
    ui.details.select_row(&row)
}

pub fn maybe_demo_end(ui: &Rc<Ui>) {
    let Ok(prefix) = std::env::var("MIMAMORI_DEMO_END") else {
        return;
    };
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        let mut polite = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .expect("spawn");
        let mut stubborn = std::process::Command::new("sh")
            .args(["-c", "trap '' TERM; while :; do sleep 1; done"])
            .spawn()
            .expect("spawn");
        glib::timeout_future(Duration::from_secs(4)).await;

        let ok = select_pid(&ui, polite.id());
        eprintln!("polite selected: {ok}");
        let _ = WidgetExt::activate_action(&ui.window, "win.end-task", None);
        glib::timeout_future(Duration::from_millis(1500)).await;
        let _ = save(&ui.window, &format!("{prefix}-polite.png"));
        eprintln!("polite exited: {:?}", polite.try_wait());

        let ok = select_pid(&ui, stubborn.id());
        eprintln!("stubborn selected: {ok}");
        let _ = WidgetExt::activate_action(&ui.window, "win.end-task", None);
        glib::timeout_future(Duration::from_millis(6500)).await;
        let _ = save(&ui.window, &format!("{prefix}-stubborn.png"));
        eprintln!(
            "stubborn still running after TERM: {:?}",
            stubborn.try_wait()
        );
        let _ = stubborn.kill();
        let _ = stubborn.wait();
        if let Some(app) = ui.window.application() {
            app.quit();
        }
    });
}

pub fn maybe_screenshot(ui: &Rc<Ui>) {
    let Ok(prefix) = std::env::var("MIMAMORI_SCREENSHOT") else {
        return;
    };
    // MIMAMORI_SCREENSHOT_SIZE=1280x1400 renders at a custom window size.
    if let Some((w, h)) = std::env::var("MIMAMORI_SCREENSHOT_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
    {
        ui.window.set_default_size(w, h);
    }
    // Ignore the pointer so a resting mouse does not leave hover highlights in the captures.
    if let Some(content) = adw::prelude::AdwApplicationWindowExt::content(&ui.window) {
        content.set_can_target(false);
    }
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_secs(4)).await;
        // MIMAMORI_SCREENSHOT_VIEWS=details,details captures a custom sequence.
        let custom = std::env::var("MIMAMORI_SCREENSHOT_VIEWS").ok();
        let views: Vec<String> = custom.map_or_else(
            || VIEWS.iter().map(ToString::to_string).collect(),
            |v| v.split(',').map(str::to_owned).collect(),
        );
        for (i, view) in views.iter().enumerate() {
            let view = view.as_str();
            // `theme:<id>` switches the color theme; `picker` opens the theme picker.
            if let Some(id) = view.strip_prefix("theme:") {
                crate::theme::apply(id);
                continue;
            }
            // `scheme:light` / `scheme:dark` force the default libadwaita style (for screenshots).
            if let Some(scheme) = view.strip_prefix("scheme:") {
                adw::StyleManager::default().set_color_scheme(if scheme == "dark" {
                    adw::ColorScheme::ForceDark
                } else {
                    adw::ColorScheme::ForceLight
                });
                continue;
            }
            if view == "debug-state" {
                let sel = ui.apps.selection.selected();
                let focus = gtk::prelude::GtkWindowExt::focus(&ui.window)
                    .map(|w| format!("{} {:?}", w.type_().name(), w.css_classes()));
                eprintln!(
                    "apps selected={sel} n={} details selected={} n={} focus={focus:?}",
                    ui.apps.selection.n_items(),
                    ui.details.selection.selected(),
                    ui.details.selection.n_items()
                );
                continue;
            }
            if view == "perf-end" {
                ui.stack.set_visible_child_name("performance");
                let adj = ui.performance.page().root.vadjustment();
                adj.set_value(adj.upper());
            } else if view == "picker" {
                let _ = WidgetExt::activate_action(&ui.window, "win.select-theme", None);
            } else {
                ui.stack.set_visible_child_name(view);
            }
            glib::timeout_future(Duration::from_millis(1500)).await;
            let path = format!("{prefix}-{i}-{view}.png");
            match save(&ui.window, &path) {
                Ok(()) => eprintln!("saved {path}"),
                Err(e) => eprintln!("screenshot {view} failed: {e}"),
            }
        }
        if let Some(app) = ui.window.application() {
            app.quit();
        }
    });
}
