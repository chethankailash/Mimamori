//! XDG autostart entries (SRS FR-060, FR-061).
//!
//! Only the user's autostart directory is ever written. A system entry is disabled by writing a
//! user-level copy with `Hidden=true`, exactly as GNOME and KDE do, so no system file changes.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mimamori_core::protocol::AutostartEntry;

use crate::desktop::{DesktopEntry, parse_desktop_entry};

#[derive(Debug, Clone)]
pub struct AutostartDirs {
    pub user: PathBuf,
    /// Most important first (`XDG_CONFIG_DIRS` order).
    pub system: Vec<PathBuf>,
    /// `XDG_CURRENT_DESKTOP`, split on ':'.
    pub desktops: Vec<String>,
}

impl AutostartDirs {
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let config_home =
            std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
        let config_dirs = std::env::var("XDG_CONFIG_DIRS")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/etc/xdg".to_owned());
        Self {
            user: config_home.join("autostart"),
            system: config_dirs
                .split(':')
                .map(|d| Path::new(d).join("autostart"))
                .collect(),
            desktops: std::env::var("XDG_CURRENT_DESKTOP")
                .unwrap_or_default()
                .split(':')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        }
    }
}

type Entries = BTreeMap<String, (String, DesktopEntry)>;

fn read_dir_entries(dir: &Path) -> Entries {
    let mut out = BTreeMap::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for e in rd.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".desktop") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(e.path()) {
            let id = name.trim_end_matches(".desktop");
            if let Some(entry) = parse_desktop_entry(id, &text) {
                out.insert(name, (text, entry));
            }
        }
    }
    out
}

fn read_system(dirs: &AutostartDirs) -> Entries {
    let mut system = BTreeMap::new();
    for d in dirs.system.iter().rev() {
        system.extend(read_dir_entries(d)); // earlier (more important) dirs override later ones
    }
    system
}

fn applies_to_desktop(e: &DesktopEntry, desktops: &[String]) -> bool {
    if !e.only_show_in.is_empty() && !e.only_show_in.iter().any(|d| desktops.contains(d)) {
        return false;
    }
    !e.not_show_in.iter().any(|d| desktops.contains(d))
}

/// Lists autostart entries. Session components (`X-GNOME-AutoRestart`,
/// `X-GNOME-Autostart-Phase`), whose removal breaks the desktop, and entries for other desktops
/// are left out. `NoDisplay` helpers are included but flagged as `background`.
pub fn list(dirs: &AutostartDirs) -> Vec<AutostartEntry> {
    let user = read_dir_entries(&dirs.user);
    let system = read_system(dirs);

    let mut names: Vec<&String> = user.keys().chain(system.keys()).collect();
    names.sort();
    names.dedup();

    names
        .into_iter()
        .filter_map(|name| {
            // The user's file overrides the system file of the same name.
            let (_, effective) = user.get(name).or_else(|| system.get(name))?;
            // Visibility comes from the system entry when there is one, so disabling (which
            // writes a user copy with Hidden=true) never makes an entry vanish from the list.
            let (_, base) = system.get(name).or_else(|| user.get(name))?;
            if base.session_component || !applies_to_desktop(base, &dirs.desktops) {
                return None;
            }
            Some(AutostartEntry {
                file_name: name.clone(),
                name: effective.name.clone(),
                comment: effective.comment.clone(),
                icon: effective.icon.clone(),
                enabled: !effective.hidden && !effective.autostart_disabled,
                user_only: !system.contains_key(name),
                background: base.no_display,
            })
        })
        .collect()
}

/// Rewrites the `[Desktop Entry]` group: drops `Hidden` and `X-GNOME-Autostart-enabled`, and
/// when disabling adds `Hidden=true` right after the group header.
fn with_enabled(text: &str, enabled: bool) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut in_main = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_main = t == "[Desktop Entry]";
            out.push_str(line);
            out.push('\n');
            if in_main && !enabled {
                out.push_str("Hidden=true\n");
            }
            continue;
        }
        if in_main && (t.starts_with("Hidden=") || t.starts_with("X-GNOME-Autostart-enabled=")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Validates `file_name` as a plain `*.desktop` file name (no path components).
fn valid_file_name(file_name: &str) -> bool {
    file_name.ends_with(".desktop")
        && file_name.len() > ".desktop".len()
        && !file_name.starts_with('.')
        && !file_name.contains('/')
        && !file_name.contains('\0')
}

/// Enables or disables an autostart entry by writing only to the user's directory.
pub fn set_enabled(dirs: &AutostartDirs, file_name: &str, enabled: bool) -> io::Result<()> {
    if !valid_file_name(file_name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid file name",
        ));
    }
    let user_path = dirs.user.join(file_name);
    let source = match fs::read_to_string(&user_path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let system = read_system(dirs);
            system
                .get(file_name)
                .map(|(text, _)| text.clone())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such autostart entry"))?
        }
        Err(e) => return Err(e),
    };
    fs::create_dir_all(&dirs.user)?;
    // Atomic replace: write a temporary file next to the target, then rename.
    let tmp = dirs.user.join(format!(".{file_name}.mimamori-tmp"));
    fs::write(&tmp, with_enabled(&source, enabled))?;
    fs::rename(&tmp, &user_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("mimamori-autostart-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn dirs(root: &Path) -> AutostartDirs {
        let system = root.join("etc/autostart");
        fs::create_dir_all(&system).unwrap();
        fs::write(
            system.join("notes.desktop"),
            "[Desktop Entry]\nName=Notes\nExec=notes\n\n[Desktop Action x]\nName=X\n",
        )
        .unwrap();
        fs::write(
            system.join("keyring.desktop"),
            "[Desktop Entry]\nName=Keyring\nX-GNOME-Autostart-Phase=PreDisplayServer\n",
        )
        .unwrap();
        fs::write(
            system.join("helper.desktop"),
            "[Desktop Entry]\nName=Helper\nNoDisplay=true\n",
        )
        .unwrap();
        fs::write(
            system.join("kde-only.desktop"),
            "[Desktop Entry]\nName=KDE thing\nOnlyShowIn=KDE;\n",
        )
        .unwrap();
        AutostartDirs {
            user: root.join("home/autostart"),
            system: vec![system],
            desktops: vec!["ubuntu".into(), "GNOME".into()],
        }
    }

    #[test]
    fn lists_only_user_facing_entries() {
        let root = tmpdir("list");
        let d = dirs(&root);
        let l = list(&d);
        let names: Vec<(&str, bool)> = l.iter().map(|e| (e.name.as_str(), e.background)).collect();
        assert_eq!(names, vec![("Helper", true), ("Notes", false)]);
        assert!(l[1].enabled);
        assert!(!l[1].user_only);
    }

    #[test]
    fn disable_then_enable_writes_only_user_dir() {
        let root = tmpdir("toggle");
        let d = dirs(&root);
        let sys_before = fs::read_to_string(d.system[0].join("notes.desktop")).unwrap();

        let notes = |d: &AutostartDirs| list(d).into_iter().find(|e| e.name == "Notes").unwrap();
        set_enabled(&d, "notes.desktop", false).unwrap();
        let user = fs::read_to_string(d.user.join("notes.desktop")).unwrap();
        assert!(
            user.starts_with("[Desktop Entry]\nHidden=true\nName=Notes"),
            "{user}"
        );
        assert_eq!(user.matches("Hidden=").count(), 1);
        assert!(!notes(&d).enabled);

        set_enabled(&d, "notes.desktop", true).unwrap();
        assert!(notes(&d).enabled);
        assert_eq!(
            fs::read_to_string(d.system[0].join("notes.desktop")).unwrap(),
            sys_before
        );
    }

    #[test]
    fn rejects_bad_names() {
        let root = tmpdir("bad");
        let d = dirs(&root);
        for bad in [
            "../x.desktop",
            "x",
            ".desktop",
            ".hidden.desktop",
            "a/b.desktop",
        ] {
            assert!(set_enabled(&d, bad, false).is_err(), "{bad}");
        }
        assert!(set_enabled(&d, "missing.desktop", false).is_err());
    }
}
