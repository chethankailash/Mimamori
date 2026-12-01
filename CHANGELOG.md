# Changelog

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-01

First public preview (alpha).

### Added
- SRS v0.2, positioning and architecture documents.
- Cargo workspace with `core`, `collector`, `helper` and `app` crates.
- Collector parsers for `/proc/stat`, `/proc/meminfo`, PSI, `/proc/[pid]/stat` and cgroup v2 app identity, with
  recorded fixtures.
- Desktop entry, AppStream metainfo, GSettings schema, polkit policy and app icons (a simple eye:
  *mimamori* means "watching over").
- Flatpak development manifest, .deb packaging metadata, and CI.
- **Collector**: full sampling of system and per-process CPU, memory, disk, network, swap and PSI. Apps are
  grouped by cgroup and desktop entry, and aliases of the same app are merged (for example Chrome's two
  desktop files). Detects unresponsive and suspended apps. Includes the "Why is my PC slow?" diagnosis rules
  and autostart management. The `--stdio` IPC server uses a versioned, length-prefixed postcard protocol.
- **Process actions**: pidfd-based, PID-reuse-safe signalling with protected-process rules. The privileged
  helper is now functional through polkit.
- **App**: Apps, Performance, Diagnosis, Details and Startup views, a live summary bar, search, sorting,
  a Properties dialog, End Task with a 5-second escalation to Force Quit, Suspend/Resume, update speed,
  pause, per-core CPU scale, "all users" toggle, keyboard shortcuts, an About dialog, and a collector
  watchdog with automatic restart. Sampling pauses while the window is hidden or the screen is locked.
- Development hooks `MIMAMORI_SCREENSHOT` and `MIMAMORI_DEMO_END` for UI review. They are also available in
  release builds through the opt-in `devtools` cargo feature, which is never enabled in packages.
- Screenshots in the AppStream metainfo and the README (`data/screenshots/`).
- **Graphical Performance dashboard**:
  - stat tiles with meters for CPU, memory, swap and waiting, which turn amber or red with an icon and a
    word at high load
  - CPU and memory history
  - **Memory by App** as a segmented bar with the share inside each block and a legend; colors follow the
    app, not its rank
  - meter lists for the top apps by CPU and for time spent waiting on resources (PSI)
  - disk and network history
  - a per-core heatmap with the value printed in each tile
  - hover tooltips on every chart

  Forms and colors follow the dataviz method. The categorical palette was validated against every theme's
  card surface, with visible labels wherever contrast is below 3:1.
- **Inline usage bars** behind the CPU and Memory values in the Apps and Details lists.
- **Color themes** (`Ctrl+T` or menu → Color Theme…): System, Dark Modern, Light Modern, Monokai, Dracula,
  Nord, One Dark, Solarized Dark, Solarized Light and GitHub Light. The arrow keys preview a theme live,
  Enter keeps it and Escape reverts. Charts use the theme's colors. Themes override libadwaita's named
  colors (CSS variables on libadwaita 1.6+, `@define-color` before that). A test checks that every theme
  meets WCAG AA text contrast.

### Performance
- **Startup** (time to first data on screen): ~735 ms → ~440 ms.
  - The Details list connects to its data only when first shown; binding about 200 rows into a hidden list
    cost 206 ms.
  - The dashboard is built on first show; chart history is kept from launch so the charts are full when
    it appears.
  - The collector is spawned in parallel with GTK's initialization.
- **Steady state** (Apps view, 1-second refresh): UI ~1.0% → ~0.45% and collector ~0.8% → ~0.53% of one
  core.
  - Lists re-sort only when their sort key changed.
  - Row updates are allocation-light.
  - The collector re-reads open `/proc` files with `pread` instead of reopening them; this stays safe
    under PID reuse.
- `MIMAMORI_PROFILE=1` prints startup milestones, per-refresh costs and frame counts.
- `bench/compare.sh` compares Mimamori with Resources (or another monitor) over repeated fresh launches
  and writes a report to `bench/results/`.
- The collector skips kernel threads using a PID cache. Processes that used no CPU since the last tick
  re-read memory and I/O on a staggered 5-tick cycle. Measured collector cost at 1-second refresh with
  335 processes: 0.8% of one core (was 1.2%), 1.3 MiB PSS.

### Changed
- GTK bindings updated to gtk4 0.11 and libadwaita 0.9. The minimum supported Rust version is now 1.92.

### Security
- Updated gettext-rs to 0.9 (RUSTSEC-2026-0244). The app no longer calls `setlocale` itself; GTK sets the
  locale during startup.

### Fixed
- No row is selected at launch, or when the Details view is first opened. GTK selected whichever row
  received initial keyboard focus, so pressing Delete could have targeted a process the user never picked.
- Apps started through D-Bus activation (GNOME Files, Document Viewer, Terminal, …) now appear in the Apps
  view. They run in `dbus.service` or a service unit instead of an app scope, so they are matched by
  program, using desktop entries and D-Bus service files. Their child processes, such as a terminal's
  shells, are grouped under them. Interpreters and launchers (`sh`, `python3`, `flatpak`, …) never match.
- The numeric columns are wide enough for values like "204.8 kB/s".
- The UI re-sorts only the visible list and formats text only when values change. With the window visible,
  UI CPU dropped from 5.3% to 0.9% of one core (total with collector: 1.6%; Resources measured 11.5% on
  the same machine).
- Sorted lists that are scrolled to the top now stay at the top as rows re-sort on each refresh. GTK
  anchors the view to a row, so before this the view slowly drifted down.
- The collector no longer panics on a cgroup name with a multi-byte character right after `\x`.
