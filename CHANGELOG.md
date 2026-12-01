# Changelog

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
- Development hooks `MIMAMORI_SCREENSHOT` and `MIMAMORI_DEMO_END` for UI review.

### Performance
- The collector skips kernel threads using a PID cache. Processes that used no CPU since the last tick
  re-read memory and I/O on a staggered 5-tick cycle. Measured collector cost at 1-second refresh with
  335 processes: 0.8% of one core (was 1.2%), 1.3 MiB PSS.

### Changed
- GTK bindings updated to gtk4 0.11 and libadwaita 0.9. The minimum supported Rust version is now 1.92.

### Security
- Updated gettext-rs to 0.9 (RUSTSEC-2026-0244). The app no longer calls `setlocale` itself; GTK sets the
  locale during startup.

### Fixed
- Sorted lists that are scrolled to the top now stay at the top as rows re-sort on each refresh. GTK
  anchors the view to a row, so before this the view slowly drifted down.
- The collector no longer panics on a cgroup name with a multi-byte character right after `\x`.
