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
- Empty libadwaita main window.
- Desktop entry, AppStream metainfo, GSettings schema, polkit policy and placeholder icons.
- Flatpak development manifest, .deb packaging metadata, and CI.

### Changed
- GTK bindings updated to gtk4 0.11 and libadwaita 0.9. The minimum supported Rust version is now 1.92.

### Security
- Updated gettext-rs to 0.9 (RUSTSEC-2026-0244). The app no longer calls `setlocale` itself; GTK sets the
  locale during startup.

### Fixed
- The collector no longer panics on a cgroup name with a multi-byte character right after `\x`.
