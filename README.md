# Mimamori

**See what's slowing you down. Fix it safely.**

![Mimamori's Apps view: running apps with CPU, memory and disk use](data/screenshots/1-apps.png)

Mimamori is a native task manager for the Linux desktop (GTK 4 + libadwaita, written in Rust). It shows **apps** instead of a wall of PIDs, explains in plain language **why your computer is slow**, and ends frozen or runaway apps **safely**.

> **Status: alpha.** The P0 feature set works on a live system; see "What works" below and the
> [roadmap](docs/SRS.md#12-milestones).
>
> *Mimamori* (見守り) is Japanese for "watching over".

## What works
| View | What you can do |
|---|---|
| **Apps** | See running apps grouped from their processes (Chrome's helpers count as one Chrome), with CPU, memory and disk use. Expand an app to see its processes. Helpers without a window are listed under *Background processes*. |
| **Performance** | A graphical dashboard. Stat tiles show CPU, memory, swap and waiting with meters that warn at high load. Below them: CPU and memory history, a *Memory by App* bar, the top apps by CPU, time spent waiting on CPU, memory and disk, disk and network charts, and a per-core heatmap. Hover over any chart for exact values. |
| **Diagnosis** | A plain-language answer to "Why is my computer slow?" that names the app causing it, with Show and End Task buttons. |
| **Details** | Every process, with PID, user, status, CPU, memory, disk and command line. Search, sort, and open Properties. |
| **Startup** | Turn apps that start at login on or off. Only your own autostart folder is changed. |

**End Task** asks a task to close. If it is still running after 5 seconds, you can force quit it. Signals use
pidfds, so a recycled PID is never hit. Processes that belong to other users are handled through polkit, and
the session's own critical processes are protected. Sampling pauses while the window is hidden.

**Color themes**: press `Ctrl+T` to pick from System, Dark Modern, Light Modern, Monokai, Dracula, Nord,
One Dark, Solarized Dark/Light and GitHub Light. The arrow keys preview each one live.

Keyboard: `Delete` ends the selected task, `Shift+Delete` force quits it, `Ctrl+F` searches, `Ctrl+1`–`Ctrl+5`
switch views, and `Ctrl+?` lists every shortcut.

## Screenshots

| | |
|---|---|
| ![Performance dashboard](data/screenshots/2-performance.png) | ![Diagnosis](data/screenshots/3-diagnosis.png) |
| ![Dark theme](data/screenshots/4-dark-theme.png) | ![Color theme picker](data/screenshots/5-themes.png) |

## Performance

Measured against Resources 1.10.2 on the same laptop (i7-1165G7, Ubuntu 26.04): median of three fresh launches
with `bench/compare.sh`. The full report is in [bench/results](bench/results/2026-11-30-vs-resources.md).

![Benchmark: Mimamori vs Resources. CPU while running 0.97% vs 9.73% of one core, memory 52.8 vs 87.7 MiB, CPU spent starting up 0.63 s vs 1.81 s](data/screenshots/benchmark.png)

| | Mimamori | Resources |
|---|---|---|
| Steady CPU (% of one core) | 0.97% | 9.73% |
| CPU used in the first 10 s | 0.63 s | 1.81 s |
| Memory (PSS) | 52.8 MiB | 87.7 MiB |
| Time to first data on screen | ~0.45 s | — |

## Documents
- [Software Requirements Specification v0.2](docs/SRS.md): what we're building and how we'll know it's done
- [Positioning](docs/positioning.md): why this exists alongside GNOME System Monitor, Mission Center and Resources
- [Architecture](docs/architecture.md): UI, collector and privileged helper; Flatpak host access; IPC

## Install

Mimamori needs Ubuntu 24.04 or newer, or another distribution with GTK 4.14+ and libadwaita 1.5+. Only
amd64 builds are published so far.

### From the APT repository (recommended: you get updates)
```sh
sudo install -d /etc/apt/keyrings
curl -fsSL https://chethankailash.github.io/Mimamori/mimamori-archive-keyring.gpg \
  | sudo tee /etc/apt/keyrings/mimamori-archive-keyring.gpg > /dev/null
sudo tee /etc/apt/sources.list.d/mimamori.sources > /dev/null <<'SOURCES'
Types: deb
URIs: https://chethankailash.github.io/Mimamori
Suites: stable
Components: main
Architectures: amd64
Signed-By: /etc/apt/keyrings/mimamori-archive-keyring.gpg
SOURCES
sudo apt update
sudo apt install mimamori
```
The repository signing key's fingerprint is `09E5 5172 FC7C 8727 BAA1  CC19 7832 1DD7 3095 97C3`.

### From a release download
Download `mimamori_<version>_amd64.deb` from [Releases](https://github.com/chethankailash/Mimamori/releases),
check it against `SHA256SUMS`, then run:
```sh
sudo apt install ./mimamori_*_amd64.deb
```

### Uninstall
```sh
sudo apt remove mimamori
```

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
G_MESSAGES_DEBUG=mimamori cargo run -p mimamori   # with debug logging
```

Development builds also support two hooks used for UI review:

```sh
MIMAMORI_SCREENSHOT=/tmp/shot cargo run -p mimamori   # renders every view to /tmp/shot-<view>.png, then quits
MIMAMORI_DEMO_END=/tmp/demo cargo run -p mimamori     # runs the End Task flow against two test processes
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
