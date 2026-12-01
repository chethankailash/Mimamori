//! Desktop-entry index: resolves app IDs from cgroups to names, icons and a merge key.
//!
//! Runs in the collector, which is on the host even when the UI is a Flatpak, so it sees the
//! host's desktop files.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The parts of a `[Desktop Entry]` group that Mimamori uses.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DesktopEntry {
    /// Desktop file ID without `.desktop`, for example `org.gnome.Terminal`.
    pub id: String,
    pub name: String,
    pub comment: Option<String>,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub startup_wm_class: Option<String>,
    pub no_display: bool,
    pub hidden: bool,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    /// `X-GNOME-Autostart-enabled=false`.
    pub autostart_disabled: bool,
    /// Session components (`X-GNOME-AutoRestart`, `X-GNOME-Autostart-Phase`).
    pub session_component: bool,
}

impl DesktopEntry {
    /// Key used to merge several desktop IDs that are the same app (SRS FR-010). Chrome, for
    /// example, ships `com.google.Chrome.desktop` and `google-chrome.desktop`, both with
    /// `StartupWMClass=google-chrome`.
    pub fn merge_key(&self) -> String {
        if let Some(wm) = &self.startup_wm_class {
            return format!("wm:{}", wm.to_lowercase());
        }
        if let Some(prog) = self.exec.as_deref().and_then(exec_program) {
            return format!("exec:{prog}");
        }
        format!("id:{}", self.id)
    }
}

/// The program basename from an `Exec=` line, skipping `env VAR=x` prefixes and quotes.
fn exec_program(exec: &str) -> Option<String> {
    let exec = exec.trim_start();
    // A quoted program path may contain spaces.
    let first: String = if let Some(rest) = exec.strip_prefix('"') {
        rest.split('"').next()?.to_owned()
    } else {
        let mut words = exec.split_ascii_whitespace();
        let mut first = words.next()?;
        if first == "env" || first.ends_with("/env") {
            first = words.find(|w| !w.contains('=') && !w.starts_with('-'))?;
        }
        first.trim_matches('"').to_owned()
    };
    let base = first.rsplit('/').next()?;
    (!base.is_empty()).then(|| base.to_owned())
}

/// Parses the `[Desktop Entry]` group of a desktop file. Localized keys are ignored for now
/// (TODO: pick `Name[<locale>]` from `LANG`).
pub fn parse_desktop_entry(id: &str, text: &str) -> Option<DesktopEntry> {
    let mut in_main = false;
    let mut e = DesktopEntry {
        id: id.to_owned(),
        ..DesktopEntry::default()
    };
    let mut saw_name = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let list = |v: &str| -> Vec<String> {
            v.split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        match k {
            "Name" => {
                v.clone_into(&mut e.name);
                saw_name = true;
            }
            "Comment" => e.comment = Some(v.to_owned()).filter(|s| !s.is_empty()),
            "Icon" => e.icon = Some(v.to_owned()).filter(|s| !s.is_empty()),
            "Exec" => e.exec = Some(v.to_owned()),
            "StartupWMClass" => e.startup_wm_class = Some(v.to_owned()).filter(|s| !s.is_empty()),
            "NoDisplay" => e.no_display = v == "true",
            "Hidden" => e.hidden = v == "true",
            "OnlyShowIn" => e.only_show_in = list(v),
            "NotShowIn" => e.not_show_in = list(v),
            "X-GNOME-Autostart-enabled" => e.autostart_disabled = v == "false",
            "X-GNOME-AutoRestart" | "X-GNOME-Autostart-Phase" => e.session_component = true,
            _ => {}
        }
    }
    saw_name.then_some(e)
}

/// Directories that hold `applications/` desktop files, most specific first.
fn application_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());

    let mut dirs = Vec::new();
    if let Some(d) = &data_home {
        dirs.push(d.join("applications"));
        dirs.push(d.join("flatpak/exports/share/applications"));
    }
    dirs.extend(
        data_dirs
            .split(':')
            .map(|d| Path::new(d).join("applications")),
    );
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));
    dirs
}

/// Programs that launch or interpret other programs. A desktop entry whose `Exec=` starts with
/// one of these says nothing about which app a process belongs to.
const GENERIC_PROGRAMS: &[&str] = &[
    "sh",
    "bash",
    "dash",
    "zsh",
    "fish",
    "env",
    "python",
    "python3",
    "perl",
    "ruby",
    "node",
    "java",
    "gjs",
    "mono",
    "flatpak",
    "snap",
    "xdg-open",
    "gio",
    "pkexec",
    "sudo",
    "systemd-run",
    "dbus-send",
    "gapplication",
    "wine",
    "steam",
    "electron",
];

/// `(Name, program)` pairs from D-Bus session service files. D-Bus-activated apps (GNOME Files,
/// Terminal, …) often run a program other than the one in their desktop entry, for example
/// `org.gnome.Terminal` → `gnome-terminal-server`.
pub fn parse_dbus_service(text: &str) -> Option<(String, String)> {
    let mut name = None;
    let mut exec = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Name=") {
            name = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec = exec_program(v.trim());
        }
    }
    Some((name?, exec?))
}

fn dbus_service_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = application_dirs()
        .into_iter()
        .filter_map(|d| d.parent().map(|p| p.join("dbus-1/services")))
        .collect();
    dirs.dedup();
    dirs
}

/// Index of all installed desktop entries, refreshed lazily when a lookup misses.
#[derive(Debug)]
pub struct DesktopIndex {
    by_id: HashMap<String, DesktopEntry>,
    /// Program basename → desktop ID, for processes that run outside an app cgroup scope.
    by_program: HashMap<String, String>,
    loaded_at: Option<Instant>,
}

impl Default for DesktopIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopIndex {
    const REFRESH_AFTER: Duration = Duration::from_secs(30);

    pub fn new() -> Self {
        Self {
            by_id: HashMap::new(),
            by_program: HashMap::new(),
            loaded_at: None,
        }
    }

    /// Builds an index from in-memory entries and D-Bus services (tests).
    pub fn from_entries(
        entries: impl IntoIterator<Item = DesktopEntry>,
        dbus: &[(String, String)],
    ) -> Self {
        let mut idx = Self {
            by_id: entries.into_iter().map(|e| (e.id.clone(), e)).collect(),
            by_program: HashMap::new(),
            loaded_at: Some(Instant::now()),
        };
        idx.index_programs(dbus);
        idx
    }

    /// Maps program names to visible apps. D-Bus service programs win over `Exec=` programs
    /// because they name the process that actually runs.
    fn index_programs(&mut self, dbus: &[(String, String)]) {
        self.by_program.clear();
        let visible = |e: &DesktopEntry| !e.no_display && !e.hidden;
        let mut ids: Vec<&String> = self.by_id.keys().collect();
        ids.sort(); // deterministic when two apps share a program
        for id in ids {
            let e = &self.by_id[id];
            if !visible(e) {
                continue;
            }
            if let Some(prog) = e.exec.as_deref().and_then(exec_program)
                && !GENERIC_PROGRAMS.contains(&prog.as_str())
            {
                self.by_program.entry(prog).or_insert_with(|| id.clone());
            }
        }
        for (name, prog) in dbus {
            if GENERIC_PROGRAMS.contains(&prog.as_str()) {
                continue;
            }
            if self.by_id.get(name).is_some_and(visible) {
                self.by_program.insert(prog.clone(), name.clone());
            }
        }
    }

    fn reload(&mut self) {
        self.by_id.clear();
        // Earlier directories take precedence, so only insert IDs not seen yet.
        for dir in application_dirs() {
            scan_dir(&dir, &dir, &mut self.by_id);
        }
        let mut dbus = Vec::new();
        for dir in dbus_service_dirs() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.filter_map(Result::ok) {
                if let Some(pair) = fs::read_to_string(e.path())
                    .ok()
                    .and_then(|t| parse_dbus_service(&t))
                {
                    dbus.push(pair);
                }
            }
        }
        self.index_programs(&dbus);
        self.loaded_at = Some(Instant::now());
    }

    /// The visible app that runs `program` (a basename), if any.
    pub fn app_for_program(&mut self, program: &str) -> Option<&DesktopEntry> {
        self.ensure_loaded(false);
        let id = self.by_program.get(program)?;
        self.by_id.get(id)
    }

    fn ensure_loaded(&mut self, missed: bool) {
        let stale = self
            .loaded_at
            .is_none_or(|t| missed && t.elapsed() > Self::REFRESH_AFTER);
        if stale {
            self.reload();
        }
    }

    pub fn get(&mut self, id: &str) -> Option<&DesktopEntry> {
        self.ensure_loaded(false);
        if !self.by_id.contains_key(id) {
            self.ensure_loaded(true);
        }
        self.by_id.get(id)
    }

    /// Finds the entry for a snap: `<snap>_<app>.desktop`, preferring `<snap>_<snap>`.
    pub fn get_snap(&mut self, snap: &str) -> Option<&DesktopEntry> {
        self.ensure_loaded(false);
        let exact = format!("{snap}_{snap}");
        if self.by_id.contains_key(&exact) {
            return self.by_id.get(&exact);
        }
        let prefix = format!("{snap}_");
        let mut candidates: Vec<&String> = self
            .by_id
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .collect();
        candidates.sort();
        let key = candidates
            .into_iter()
            .find(|k| self.by_id.get(*k).is_some_and(|e| !e.no_display))
            .cloned()?;
        self.by_id.get(&key)
    }
}

fn scan_dir(root: &Path, dir: &Path, out: &mut HashMap<String, DesktopEntry>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            scan_dir(root, &path, out);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        // Desktop file ID: path relative to the applications dir, '/' replaced with '-'.
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let id = rel
            .to_string_lossy()
            .trim_end_matches(".desktop")
            .replace('/', "-");
        if out.contains_key(&id) {
            continue;
        }
        if let Some(e) = fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse_desktop_entry(&id, &t))
        {
            out.insert(id, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME_HIDDEN: &str = "[Desktop Entry]\nName=Google Chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\nIcon=google-chrome\nNoDisplay=true\n\n[Desktop Action new-window]\nName=New Window\n";
    const CHROME: &str = "[Desktop Entry]\nName=Google Chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\nIcon=google-chrome\n";

    #[test]
    fn parses_main_group_only() {
        let e = parse_desktop_entry("com.google.Chrome", CHROME_HIDDEN).unwrap();
        assert_eq!(e.name, "Google Chrome");
        assert!(e.no_display);
        assert_eq!(e.icon.as_deref(), Some("google-chrome"));
    }

    #[test]
    fn chrome_aliases_share_merge_key() {
        let a = parse_desktop_entry("com.google.Chrome", CHROME_HIDDEN).unwrap();
        let b = parse_desktop_entry("google-chrome", CHROME).unwrap();
        assert_eq!(a.merge_key(), b.merge_key());
    }

    #[test]
    fn programs_map_to_apps_including_dbus_services() {
        let entries = [
            parse_desktop_entry(
                "org.gnome.Papers",
                "[Desktop Entry]\nName=Document Viewer\nExec=papers %U\n",
            )
            .unwrap(),
            parse_desktop_entry(
                "org.gnome.Terminal",
                "[Desktop Entry]\nName=Terminal\nExec=gnome-terminal\n",
            )
            .unwrap(),
            parse_desktop_entry(
                "hidden",
                "[Desktop Entry]\nName=H\nExec=hidden-prog\nNoDisplay=true\n",
            )
            .unwrap(),
            parse_desktop_entry(
                "script",
                "[Desktop Entry]\nName=Script\nExec=python3 /opt/x.py\n",
            )
            .unwrap(),
        ];
        let svc = parse_dbus_service(
            "[D-BUS Service]\nName=org.gnome.Terminal\nExec=/usr/libexec/gnome-terminal-server\n",
        )
        .unwrap();
        assert_eq!(
            svc,
            ("org.gnome.Terminal".into(), "gnome-terminal-server".into())
        );
        let mut idx = DesktopIndex::from_entries(entries, &[svc]);
        assert_eq!(
            idx.app_for_program("papers").unwrap().name,
            "Document Viewer"
        );
        assert_eq!(
            idx.app_for_program("gnome-terminal-server").unwrap().name,
            "Terminal"
        );
        assert!(
            idx.app_for_program("hidden-prog").is_none(),
            "NoDisplay entries are not apps"
        );
        assert!(
            idx.app_for_program("python3").is_none(),
            "interpreters never match"
        );
    }

    #[test]
    fn exec_program_skips_env() {
        assert_eq!(
            exec_program("env FOO=1 /usr/bin/app --x").as_deref(),
            Some("app")
        );
        assert_eq!(exec_program("\"/opt/my app/run\"").as_deref(), Some("run"));
    }

    #[test]
    fn snap_lookup_prefers_matching_app() {
        let mut idx = DesktopIndex::from_entries(
            [
                parse_desktop_entry(
                    "firmware-updater_firmware-updater-app",
                    "[Desktop Entry]\nName=Firmware Updater\n",
                )
                .unwrap(),
                parse_desktop_entry("firefox_firefox", "[Desktop Entry]\nName=Firefox\n").unwrap(),
            ],
            &[],
        );
        assert_eq!(idx.get_snap("firefox").unwrap().name, "Firefox");
        assert_eq!(
            idx.get_snap("firmware-updater").unwrap().name,
            "Firmware Updater"
        );
        assert!(idx.get_snap("nope").is_none());
    }
}
