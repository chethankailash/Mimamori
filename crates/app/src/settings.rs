//! Preferences (SRS FR-001, FR-004, FR-019). Uses `GSettings` when the schema is installed. In
//! development builds it also tries the schema compiled by `build.rs`, and otherwise falls back
//! to defaults kept in memory so `cargo run` never crashes on a missing schema.

use gtk::gio;
use gtk::prelude::*;

use crate::config;

#[derive(Debug, Clone)]
pub struct Settings(Option<gio::Settings>);

impl Settings {
    pub fn load() -> Self {
        let source = gio::SettingsSchemaSource::default();
        let schema = source
            .as_ref()
            .and_then(|s| s.lookup(config::APP_ID, true))
            .or_else(dev_schema);
        Self(
            schema.map(|schema| {
                gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None)
            }),
        )
    }

    pub fn interval_ms(&self) -> u32 {
        self.0
            .as_ref()
            .map_or(1000, |s| s.uint("refresh-interval-ms"))
    }

    pub fn set_interval_ms(&self, v: u32) {
        if let Some(s) = &self.0 {
            let _ = s.set_uint("refresh-interval-ms", v);
        }
    }

    pub fn per_core(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|s| s.boolean("cpu-per-core-scale"))
    }

    pub fn set_per_core(&self, v: bool) {
        if let Some(s) = &self.0 {
            let _ = s.set_boolean("cpu-per-core-scale", v);
        }
    }

    pub fn all_users(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|s| s.boolean("details-show-all-users"))
    }

    pub fn set_all_users(&self, v: bool) {
        if let Some(s) = &self.0 {
            let _ = s.set_boolean("details-show-all-users", v);
        }
    }

    pub fn color_theme(&self) -> String {
        self.0.as_ref().map_or_else(
            || crate::theme::SYSTEM.to_owned(),
            |s| s.string("color-theme").to_string(),
        )
    }

    pub fn set_color_theme(&self, id: &str) {
        if let Some(s) = &self.0 {
            let _ = s.set_string("color-theme", id);
        }
    }

    pub fn window_size(&self) -> (i32, i32, bool) {
        self.0.as_ref().map_or((960, 640, false), |s| {
            (
                s.int("window-width"),
                s.int("window-height"),
                s.boolean("window-maximized"),
            )
        })
    }

    pub fn save_window_size(&self, w: i32, h: i32, maximized: bool) {
        if let Some(s) = &self.0 {
            let _ = s.set_int("window-width", w);
            let _ = s.set_int("window-height", h);
            let _ = s.set_boolean("window-maximized", maximized);
        }
    }
}

#[cfg(debug_assertions)]
fn dev_schema() -> Option<gio::SettingsSchema> {
    let dir = option_env!("MIMAMORI_DEV_SCHEMA_DIR")?;
    let source = gio::SettingsSchemaSource::from_directory(
        dir,
        gio::SettingsSchemaSource::default().as_ref(),
        false,
    )
    .ok()?;
    source.lookup(config::APP_ID, false)
}

#[cfg(not(debug_assertions))]
fn dev_schema() -> Option<gio::SettingsSchema> {
    None
}
