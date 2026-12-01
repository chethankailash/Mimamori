//! Build-time identity. If the product is ever renamed, start here; see the README section
//! "Renaming" for the full list of places.

pub const APP_ID: &str = "io.github.chethankailash.Mimamori";
pub const APP_NAME: &str = "Mimamori";
pub const GETTEXT_PACKAGE: &str = "mimamori";

/// Overridden by packaging (for example `/app/share/locale` in Flatpak).
pub const LOCALEDIR: &str = match option_env!("MIMAMORI_LOCALEDIR") {
    Some(dir) => dir,
    None => "/usr/share/locale",
};
