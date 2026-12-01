# Mimamori

**See what's slowing you down. Fix it safely.**

Mimamori is a native task manager for the Linux desktop (GTK 4 + libadwaita, written in Rust). It shows **apps** instead of a wall of PIDs, explains in plain language **why your computer is slow**, and ends frozen or runaway apps **safely**.

> **Status: pre-alpha (milestone M0, foundation).** The window is empty for now. See the [roadmap](docs/SRS.md#12-milestones).
>
> *Mimamori* (見守り) is Japanese for "watching over".

## Documents
- [Software Requirements Specification v0.2](docs/SRS.md): what we're building and how we'll know it's done
- [Positioning](docs/positioning.md): why this exists alongside GNOME System Monitor, Mission Center and Resources
- [Architecture](docs/architecture.md): UI, collector and privileged helper; Flatpak host access; IPC

## Building from source

### Requirements
- Rust (stable, ≥ 1.92), via [rustup](https://rustup.rs)
- GTK ≥ 4.14 and libadwaita ≥ 1.5 development files

On Ubuntu/Debian:
```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev
```
On Fedora:
```sh
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel
```

### Build, test and run
```sh
cargo test --workspace                       # unit and fixture tests
cargo run -p mimamori                        # the app
cargo run -p mimamori-collector -- --once    # print one live sample (developer smoke test)
```

### Packages
```sh
# Debian package
cargo install cargo-deb
cargo build --release --workspace && cargo deb -p mimamori --no-build

# Flatpak (development manifest)
flatpak-builder --user --install --force-clean build-dir build-aux/flatpak/io.github.chethankailash.Mimamori.Devel.json
```
See [build-aux/flatpak/README.md](build-aux/flatpak/README.md) for the Flathub submission steps.

## Repository layout
| Path | What |
|---|---|
| `crates/core` | Shared types, metric definitions (SRS §4), IPC protocol version. No GTK, no `unsafe`. |
| `crates/collector` | `/proc`, cgroup and PSI parsers (tested against `tests/fixtures`), plus the `mimamori-collector` binary |
| `crates/helper` | `mimamori-helper`, the minimal privileged helper invoked through polkit |
| `crates/app` | `mimamori`, the GTK 4 / libadwaita UI |
| `data/` | Desktop entry, AppStream metainfo, GSettings schema, polkit policy, icons |
| `build-aux/flatpak/` | Flatpak manifest |
| `po/` | Translations (gettext) |
| `docs/` | SRS, positioning, architecture |

## Renaming
If the name ever has to change, the app ID `io.github.chethankailash.Mimamori` and the name "Mimamori" appear in:
- `crates/app/src/config.rs`
- the file names and contents under `data/`
- `build-aux/flatpak/`
- `crates/app/Cargo.toml` (deb assets)
- `po/POTFILES.in`
- the docs

To list every occurrence:
```sh
grep -rIl -e 'io.github.chethankailash' -e 'Mimamori' --exclude-dir=target .
```

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md). To report security issues, see [SECURITY.md](SECURITY.md).

## Privacy
Mimamori never uses the network. It has no telemetry, no update checks and no crash uploads.

## License
[GPL-3.0-or-later](LICENSE)
