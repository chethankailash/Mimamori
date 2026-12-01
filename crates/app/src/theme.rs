//! Color themes, in the spirit of an editor's color theme picker.
//!
//! A theme overrides libadwaita's named colors, which is the supported way for an app to
//! recolor itself. libadwaita 1.6+ reads CSS variables (`--window-bg-color`); older versions
//! read `@define-color`. The right syntax is chosen at runtime, so one build works on both.
//! "System" applies no overrides and follows the desktop's light/dark preference.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;

use gtk::prelude::*;
use gtk::{gdk, glib};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub window_bg: &'static str,
    pub view_bg: &'static str,
    pub header_bg: &'static str,
    pub card_bg: &'static str,
    pub fg: &'static str,
    pub accent: &'static str,
    pub accent_fg: &'static str,
    pub destructive: &'static str,
    pub success: &'static str,
    pub warning: &'static str,
    /// Chart series: primary (solid) and secondary (dashed).
    pub chart: [&'static str; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    /// `None` for "System".
    pub palette: Option<Palette>,
}

pub const SYSTEM: &str = "system";

/// Charts on the System theme: GNOME blue and orange.
const SYSTEM_CHART: [&str; 2] = ["#3584e4", "#e66100"];

pub const THEMES: &[Theme] = &[
    Theme {
        id: SYSTEM,
        name: "System",
        dark: false,
        palette: None,
    },
    Theme {
        id: "dark-modern",
        name: "Dark Modern",
        dark: true,
        palette: Some(Palette {
            window_bg: "#181818",
            view_bg: "#1f1f1f",
            header_bg: "#181818",
            card_bg: "#252526",
            fg: "#cccccc",
            accent: "#0078d4",
            accent_fg: "#ffffff",
            destructive: "#f14c4c",
            success: "#2ea043",
            warning: "#cca700",
            chart: ["#3794ff", "#d18616"],
        }),
    },
    Theme {
        id: "light-modern",
        name: "Light Modern",
        dark: false,
        palette: Some(Palette {
            window_bg: "#f8f8f8",
            view_bg: "#ffffff",
            header_bg: "#f8f8f8",
            card_bg: "#ffffff",
            fg: "#3b3b3b",
            accent: "#005fb8",
            accent_fg: "#ffffff",
            destructive: "#c72e2e",
            success: "#2e7d32",
            warning: "#9a6700",
            chart: ["#005fb8", "#b85c00"],
        }),
    },
    Theme {
        id: "monokai",
        name: "Monokai",
        dark: true,
        palette: Some(Palette {
            window_bg: "#272822",
            view_bg: "#272822",
            header_bg: "#1e1f1c",
            card_bg: "#34352f",
            fg: "#f8f8f2",
            accent: "#a6e22e",
            accent_fg: "#272822",
            destructive: "#f92672",
            success: "#a6e22e",
            warning: "#e6db74",
            chart: ["#66d9ef", "#fd971f"],
        }),
    },
    Theme {
        id: "dracula",
        name: "Dracula",
        dark: true,
        palette: Some(Palette {
            window_bg: "#282a36",
            view_bg: "#282a36",
            header_bg: "#21222c",
            card_bg: "#343746",
            fg: "#f8f8f2",
            accent: "#bd93f9",
            accent_fg: "#282a36",
            destructive: "#ff5555",
            success: "#50fa7b",
            warning: "#f1fa8c",
            chart: ["#8be9fd", "#ff79c6"],
        }),
    },
    Theme {
        id: "nord",
        name: "Nord",
        dark: true,
        palette: Some(Palette {
            window_bg: "#2e3440",
            view_bg: "#2e3440",
            header_bg: "#272c36",
            card_bg: "#3b4252",
            fg: "#eceff4",
            accent: "#88c0d0",
            accent_fg: "#2e3440",
            destructive: "#bf616a",
            success: "#a3be8c",
            warning: "#ebcb8b",
            chart: ["#81a1c1", "#d08770"],
        }),
    },
    Theme {
        id: "one-dark",
        name: "One Dark",
        dark: true,
        palette: Some(Palette {
            window_bg: "#21252b",
            view_bg: "#282c34",
            header_bg: "#21252b",
            card_bg: "#2c313a",
            fg: "#abb2bf",
            accent: "#61afef",
            accent_fg: "#282c34",
            destructive: "#e06c75",
            success: "#98c379",
            warning: "#e5c07b",
            chart: ["#61afef", "#e5c07b"],
        }),
    },
    Theme {
        id: "solarized-dark",
        name: "Solarized Dark",
        dark: true,
        palette: Some(Palette {
            window_bg: "#002b36",
            view_bg: "#002b36",
            header_bg: "#073642",
            card_bg: "#073642",
            fg: "#93a1a1",
            accent: "#268bd2",
            accent_fg: "#fdf6e3",
            destructive: "#dc322f",
            success: "#859900",
            warning: "#b58900",
            chart: ["#2aa198", "#cb4b16"],
        }),
    },
    Theme {
        id: "solarized-light",
        name: "Solarized Light",
        dark: false,
        palette: Some(Palette {
            window_bg: "#fdf6e3",
            view_bg: "#fdf6e3",
            header_bg: "#eee8d5",
            card_bg: "#eee8d5",
            fg: "#4a5d64", // deeper than Solarized base01 (#586e75), which is only 4.39:1 on base2
            accent: "#268bd2",
            accent_fg: "#fdf6e3",
            destructive: "#dc322f",
            success: "#859900",
            warning: "#b58900",
            chart: ["#268bd2", "#cb4b16"],
        }),
    },
    Theme {
        id: "github-light",
        name: "GitHub Light",
        dark: false,
        palette: Some(Palette {
            window_bg: "#f6f8fa",
            view_bg: "#ffffff",
            header_bg: "#f6f8fa",
            card_bg: "#ffffff",
            fg: "#1f2328",
            accent: "#0969da",
            accent_fg: "#ffffff",
            destructive: "#cf222e",
            success: "#1a7f37",
            warning: "#9a6700",
            chart: ["#0969da", "#bc4c00"],
        }),
    },
];

pub fn by_id(id: &str) -> &'static Theme {
    THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0])
}

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static CURRENT: Cell<&'static Theme> = const { Cell::new(&THEMES[0]) };
    static REDRAW: RefCell<Vec<glib::WeakRef<gtk::Widget>>> = const { RefCell::new(Vec::new()) };
}

pub fn current() -> &'static Theme {
    CURRENT.with(Cell::get)
}

/// Widgets that paint with theme colors themselves (charts) register here to be redrawn.
pub fn register_redraw(w: &impl IsA<gtk::Widget>) {
    REDRAW.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|w| w.upgrade().is_some()); // drop destroyed widgets
        r.push(w.upcast_ref::<gtk::Widget>().downgrade());
    });
}

fn rgb(hex: &str) -> (f64, f64, f64) {
    let c = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
    (
        f64::from(c.red()),
        f64::from(c.green()),
        f64::from(c.blue()),
    )
}

/// Chart series colors for the current theme.
pub fn chart_colors() -> [(f64, f64, f64); 2] {
    let c = current().palette.map_or(SYSTEM_CHART, |p| p.chart);
    [rgb(c[0]), rgb(c[1])]
}

/// Status colors for meters (fixed across themes; always paired with an icon and a label).
pub const STATUS_WARNING: &str = "#fab219";
pub const STATUS_CRITICAL: &str = "#d03b3b";

/// Categorical slots for parts of a whole (validated with the dataviz palette checks against
/// every theme's card surface; colors below 3:1 always carry visible labels).
const CATEGORICAL_LIGHT: [&str; 5] = ["#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#e87ba4"];
const CATEGORICAL_DARK: [&str; 5] = ["#3987e5", "#d95926", "#199e70", "#c98500", "#d55181"];

/// Sequential blue ramp, near-zero first.
const SEQ_LIGHT: [&str; 7] = [
    "#cde2fb", "#9ec5f4", "#6da7ec", "#3987e5", "#256abf", "#184f95", "#0d366b",
];
const SEQ_DARK: [&str; 7] = [
    "#0d366b", "#184f95", "#256abf", "#2a78d6", "#3987e5", "#6da7ec", "#9ec5f4",
];

pub fn is_dark() -> bool {
    match current().palette {
        Some(_) => current().dark,
        None => adw::StyleManager::default().is_dark(),
    }
}

pub fn accent() -> (f64, f64, f64) {
    rgb(current().palette.map_or("#3584e4", |p| p.accent))
}

pub fn hex(s: &str) -> (f64, f64, f64) {
    rgb(s)
}

pub fn categorical(slot: usize) -> (f64, f64, f64) {
    let set = if is_dark() {
        CATEGORICAL_DARK
    } else {
        CATEGORICAL_LIGHT
    };
    rgb(set[slot % set.len()])
}

/// Color for a value in 0..=1 on the sequential ramp.
pub fn sequential(t: f64) -> (f64, f64, f64) {
    let ramp = if is_dark() { SEQ_DARK } else { SEQ_LIGHT };
    let t = t.clamp(0.0, 1.0) * (ramp.len() - 1) as f64;
    let i = (t.floor() as usize).min(ramp.len() - 2);
    let f = t - i as f64;
    let (a, b) = (rgb(ramp[i]), rgb(ramp[i + 1]));
    (
        a.0 + (b.0 - a.0) * f,
        a.1 + (b.1 - a.1) * f,
        a.2 + (b.2 - a.2) * f,
    )
}

/// Near-black or white, whichever reads better on `bg`.
pub fn ink_on(bg: (f64, f64, f64)) -> (f64, f64, f64) {
    let lin = |c: f64| {
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * lin(bg.0) + 0.7152 * lin(bg.1) + 0.0722 * lin(bg.2);
    if l > 0.4 {
        (0.07, 0.07, 0.07)
    } else {
        (1.0, 1.0, 1.0)
    }
}

/// Redraws theme-painted widgets when the desktop switches light/dark under "System".
pub fn init() {
    adw::StyleManager::default().connect_dark_notify(|_| redraw_all());
}

fn redraw_all() {
    REDRAW.with(|r| {
        r.borrow_mut()
            .retain(|w| w.upgrade().inspect(gtk::Widget::queue_draw).is_some());
    });
}

pub fn uses_css_variables() -> bool {
    adw::major_version() > 1 || (adw::major_version() == 1 && adw::minor_version() >= 6)
}

/// Builds the override stylesheet for a palette.
pub fn css(p: &Palette, variables: bool) -> String {
    let pairs = [
        ("window-bg-color", p.window_bg),
        ("window-fg-color", p.fg),
        ("view-bg-color", p.view_bg),
        ("view-fg-color", p.fg),
        ("headerbar-bg-color", p.header_bg),
        ("headerbar-fg-color", p.fg),
        ("headerbar-backdrop-color", p.window_bg),
        ("sidebar-bg-color", p.header_bg),
        ("sidebar-fg-color", p.fg),
        ("card-bg-color", p.card_bg),
        ("card-fg-color", p.fg),
        ("dialog-bg-color", p.card_bg),
        ("dialog-fg-color", p.fg),
        ("popover-bg-color", p.card_bg),
        ("popover-fg-color", p.fg),
        ("accent-bg-color", p.accent),
        ("accent-fg-color", p.accent_fg),
        ("accent-color", p.accent),
        ("destructive-bg-color", p.destructive),
        ("destructive-color", p.destructive),
        ("error-color", p.destructive),
        ("success-color", p.success),
        ("warning-color", p.warning),
    ];
    let mut out = String::new();
    if variables {
        out.push_str(":root {\n");
        for (k, v) in pairs {
            let _ = writeln!(out, "  --{k}: {v};");
        }
        out.push_str("}\n");
    } else {
        for (k, v) in pairs {
            let _ = writeln!(out, "@define-color {} {v};", k.replace('-', "_"));
        }
    }
    out
}

/// Applies a theme to the whole app (live; used for previews too).
pub fn apply(id: &str) {
    let theme = by_id(id);
    CURRENT.with(|c| c.set(theme));
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let sm = adw::StyleManager::default();
    sm.set_color_scheme(match theme.palette {
        None => adw::ColorScheme::Default,
        Some(_) if theme.dark => adw::ColorScheme::ForceDark,
        Some(_) => adw::ColorScheme::ForceLight,
    });
    PROVIDER.with(|cell| {
        let mut cell = cell.borrow_mut();
        if let Some(old) = cell.take() {
            gtk::style_context_remove_provider_for_display(&display, &old);
        }
        if let Some(p) = &theme.palette {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&css(p, uses_css_variables()));
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            *cell = Some(provider);
        }
    });
    redraw_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance.
    fn lum(hex: &str) -> f64 {
        let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
        let ch = |s: u32| {
            let c = f64::from((v >> s) & 0xff) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// SRS NFR-042: body text meets WCAG 2.1 AA (4.5:1) on every surface, and text on accent
    /// buttons meets 3:1 (large/bold UI text).
    #[test]
    fn every_theme_meets_contrast() {
        for t in THEMES {
            let Some(p) = &t.palette else { continue };
            for bg in [p.window_bg, p.view_bg, p.header_bg, p.card_bg] {
                let c = contrast(p.fg, bg);
                assert!(c >= 4.5, "{}: fg on {bg} is {c:.2}", t.name);
            }
            let c = contrast(p.accent_fg, p.accent);
            assert!(c >= 3.0, "{}: accent text is {c:.2}", t.name);
        }
    }

    #[test]
    fn ids_are_unique_and_lookup_falls_back() {
        let mut ids: Vec<_> = THEMES.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), THEMES.len());
        assert_eq!(by_id("nope").id, SYSTEM);
    }

    #[test]
    fn css_both_syntaxes() {
        let p = THEMES[1].palette.unwrap();
        assert!(css(&p, true).contains("--window-bg-color: #181818;"));
        assert!(css(&p, false).contains("@define-color window_bg_color #181818;"));
    }
}
