# Software Requirements Specification — Mimamori

**A native Linux task manager that tells you *which app* is slowing your computer, and lets you fix it safely.**

| Document control | Value |
|---|---|
| Version | 0.2 (supersedes `Linux_Task_Manager_SRS_v0.1.pdf`) |
| Status | Draft for review; performance targets provisional until the reference baseline (§7.1) is recorded |
| Date | 2026-11-30 |
| Product name | **Mimamori** (見守り, "watching over") |
| Application ID | `io.github.chethankailash.Mimamori` |
| Implementation | Rust, GTK 4, libadwaita, Linux kernel interfaces (`/proc`, `/sys`, cgroup v2, PSI) |
| License | GPL-3.0-or-later |
| Primary distribution | Flathub; secondary `.deb` on GitHub Releases; PPA later |

### Change summary from v0.1

- Added positioning (§2.5) with ranked differentiators. v0.1 gave no reason to prefer the app over existing ones.
- Distribution moved to **Flathub first**, and the architecture now covers the Flatpak sandbox (§3.2).
- Metric definitions added (§4). v0.1 left "CPU %" and "memory amount" undefined.
- Process actions are now **PID-reuse safe** (pidfd). Added app- and tree-level termination and the escalation flow.
- Added app grouping, the slowdown diagnosis feature, and scale-qualified performance targets.
- Added production sections: testing, CI and release, security, i18n, accessibility, support matrix, risks and
  traceability.
- Renamed: "Linux" is a registered trademark and too generic to be a product name.

---

## 1. Introduction

### 1.1 Purpose
This document defines requirements for a native Linux desktop application that helps people answer three
questions quickly:

1. **What is using my computer right now?**
2. **Why is it slow?**
3. **How do I safely stop the thing causing the problem?**

It is the reference for implementation, review, testing and release decisions.

### 1.2 Intended audience
Contributors, reviewers, packagers and testers.

### 1.3 Requirement language
- **Shall** means mandatory. **Should** means recommended. **May** means optional.
- **P0** is required for 1.0. **P1** is targeted for the first minor releases after 1.0. **P2** is later or optional.
- Every requirement has a verification method:
  - **T**: automated test
  - **D**: demonstration
  - **I**: inspection or review
  - **B**: benchmark (§7)

### 1.4 Definitions
| Term | Meaning |
|---|---|
| **App** | A user-facing application: a process tree that GNOME/systemd places in a `app-*.scope` or `app-*.service` cgroup, or a Flatpak/Snap instance. Identified by its desktop-file ID when known. |
| **Background process** | Any process not attributable to an app. Examples: user services, daemons, shell jobs. |
| **System process** | A process owned by another user, including root. |
| **Collector** | The component that reads kernel interfaces and produces samples (§3.2). |
| **Helper** | The minimal privileged binary invoked through polkit for actions on processes the user does not own. |
| **Sample** | One snapshot of system and process metrics taken at a refresh tick. |
| **PSI** | Linux Pressure Stall Information (`/proc/pressure/{cpu,memory,io}`). It reports the share of time tasks were stalled waiting for a resource. |
| **Reference machine** | The hardware and OS configuration recorded in §7.1 and used for all benchmark targets. |

---

## 2. Product overview

### 2.1 Product perspective
Mimamori is a standalone GTK 4 / libadwaita desktop application. It reads process and resource data from Linux
kernel interfaces through a separate collector. It runs only while open: no daemon, no autostart, and no
persistent background service. It does not replace system services or init tooling.

### 2.2 Goals
1. **App-first view.** Users see *applications*, not a wall of PIDs. Expanding an app reveals its processes.
2. **Diagnosis.** A single "Why is my PC slow?" view names the constrained resource and the app causing it, in plain
   language.
3. **Safe recovery.** Users can close a frozen or runaway app, including its child processes, in two clicks, with no
   chance of killing the wrong process.
4. **Familiar.** People switching from Windows should be productive within a minute.
5. **Lightest GUI monitor.** Measured overhead is at or below every compared GUI monitor (§7), and the results are
   published.

### 2.3 Non-goals
- Remote or multi-host monitoring.
- Historical storage beyond the in-memory chart window.
- Root-only administration: kernel tuning, editing systemd units, managing containers.
- Support for Windows or macOS.
- Any network communication (see NFR-020).

### 2.4 User classes
| User | Needs | Primary features |
|---|---|---|
| **Everyday desktop user**, including people who recently switched from Windows | Find and close a frozen or heavy app; understand why the machine is slow | Apps view, End task, Diagnosis |
| **Developer / power user** | Inspect process trees, command lines, cgroups; separate CPU-, memory- and I/O-heavy work | Processes view, details pane, per-core CPU, tree view |
| **Administrator / support** | Act on system processes with explicit authorization; explain an issue to someone else | Polkit actions, Diagnosis, export snapshot |

### 2.5 Positioning and differentiators
Existing alternatives each cover part of the problem. GNOME System Monitor, Mission Center, Resources and Plasma
System Monitor are GUI monitors; htop and btop are terminal tools. The full comparison is in
[`positioning.md`](positioning.md). Our differentiators, in priority order:

| Rank | Differentiator | What it means concretely | Release |
|---|---|---|---|
| 1 | **App-centric view and frozen-app recovery** | The default view groups processes by app using cgroups. "End task" ends the *whole app*. The app detects unresponsive apps, flags them, and offers a single recovery action. | P0 |
| 1 | **"Why is my PC slow?"** | A Diagnosis view turns PSI, memory, swap and I/O data into a plain-language verdict that names the responsible app. | P0 |
| 2 | **Familiar layout** | Windows-style tab order (Apps, Performance, Startup, Details), labels and keyboard shortcuts (`Delete` ends the selected task), adapted to the GNOME HIG. | P0 (layout), P1 (Startup tab) |
| 3 | **Lightest and fastest** | Hard overhead budgets (§6.1), enforced in CI and published in each release. | P0 |

**Positioning statement.** *For Linux desktop users who want to know what is slowing their computer and fix it, Mimamori
is an app-first task manager. Unlike traditional system monitors, it explains slowdowns in plain language and ends
misbehaving apps safely, while using fewer resources than any alternative.*

---

## 3. Operating environment and architecture constraints

### 3.1 Supported environment (1.0)
| Item | Requirement |
|---|---|
| Kernel | Linux ≥ 5.15. pidfd and PSI are required; cgroup v2 unified hierarchy is required for app grouping. |
| Distributions (tested) | Ubuntu 24.04 LTS and 26.04 LTS (GNOME), Fedora Workstation (current), Debian 13 |
| Desktop | GNOME first-class. KDE Plasma, Xfce and others must remain fully usable but may lack GNOME-specific polish. |
| Display server | Wayland and X11 |
| Architectures | amd64 at 1.0; arm64 at P1 (Flathub builds both) |
| Init / cgroups | systemd with cgroup v2. On other setups, app grouping falls back to process-tree heuristics (FR-034). |
| Rust | Stable toolchain; MSRV declared in `Cargo.toml` and tested in CI |
| GTK / libadwaita | Minimum GTK 4.14 and libadwaita 1.5 (Ubuntu 24.04). Features from newer versions are gated at runtime. |

### 3.2 Architecture constraints
These constraints exist because of the Flatpak sandbox and the security requirements. Details are in
[`architecture.md`](architecture.md).

- **AC-01:** The UI shall not read `/proc` directly. All metrics come from the **collector** through a versioned,
  typed IPC protocol.
- **AC-02:**
  - In a native (.deb) install, the collector runs as a child process of the UI, as the same user.
  - In a Flatpak install, the UI launches the collector on the host with `flatpak-spawn --host`, because the sandbox
    has its own PID namespace and a restricted `/proc`.
- **AC-03:** Process actions on the user's own processes are performed by the collector. Actions on other users'
  processes are performed by the separate **helper** through `pkexec` and a polkit action. The helper:
  - accepts a single, strictly validated request
  - performs exactly one action
  - exits immediately and never keeps privileges (NFR-013)
- **AC-04:** The UI, collector, helper and shared types are separate crates (`app`, `collector`, `helper`, `core`).
  `core` and `collector` shall not depend on GTK.
- **AC-05:** The IPC protocol carries a version number. The UI shall refuse an incompatible collector version and
  show a clear error instead of misbehaving.

---

## 4. Metric definitions

Every number shown in the UI shall follow these definitions. Tooltips and the help page shall state the definition
in plain words. Implementation: `crates/core/src/metrics.rs`.

| ID | Metric | Definition | Source |
|---|---|---|---|
| MD-01 | **System CPU %** | `1 − Δ(idle + iowait) / Δ(total)` over the sample interval, 0–100%, across all logical CPUs. `total` includes steal. | `/proc/stat` |
| MD-02 | **Process CPU %** | `Δ(utime + stime) / (Δ wall time × CLK_TCK × logical CPUs) × 100`. The **default scale is 0–100% of the whole machine** (Windows-like). The power-user setting "per-core scale" (0–N×100%, htop-like) is P1 (FR-045). | `/proc/[pid]/stat` |
| MD-03 | **App CPU %** | The sum of MD-02 over every process in the app's cgroup. Processes that exit mid-interval are counted up to their last sample. | cgroup `cpu.stat` (`usage_usec`) when available, otherwise the sum of MD-02 |
| MD-04 | **System memory "In use"** | `MemTotal − MemAvailable`. Cache and reclaimable memory are *not* counted as used. | `/proc/meminfo` |
| MD-05 | **Process memory** | **PSS** (proportional set size), so shared pages are split fairly and the app totals add up. If PSS is not readable or the measurement cost limit is reached, use **RSS − shared (approximately USS)** and mark the value as an estimate. | `/proc/[pid]/smaps_rollup`, `/proc/[pid]/statm` |
| MD-06 | **App memory** | cgroup `memory.current − (inactive_file + active_file)` when available, otherwise the sum of MD-05. | cgroup v2 `memory.current`, `memory.stat` |
| MD-07 | **Swap used** | `SwapTotal − SwapFree`. zram is shown separately when present. | `/proc/meminfo`, `/sys/block/zram*` |
| MD-08 | **Disk I/O rate** | Bytes per second read and written, system-wide (physical devices only, excluding partitions and loop devices) and per process. | `/proc/diskstats`, `/proc/[pid]/io` |
| MD-09 | **Network rate** | Bytes per second received and transmitted, excluding loopback, system-wide only at 1.0. | `/proc/net/dev` |
| MD-10 | **Pressure** | `avg10` of "some" for CPU, memory and I/O, plus "full" for memory and I/O, in percent. | `/proc/pressure/*` |
| MD-11 | **Unresponsive app** | An app whose main window has not answered the compositor/display ping for ≥ 5 s (where the platform exposes it), **or** whose main process is stuck in state `D` for ≥ 10 s. | Compositor/display ping; `/proc/[pid]/stat` |

**Unavailable data** (permissions, hidepid, missing kernel features, containers) shall be shown as **"—" with a reason
in the tooltip**. It shall never appear as zero or as a guessed value.

---

## 5. Functional requirements

### 5.1 Window, navigation, overview
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-001 | P0 | The app shall launch from the desktop app menu and open a resizable main window that remembers its size (GSettings). | D |
| FR-002 | P0 | The main window shall have top-level views in this order: **Apps**, **Performance**, **Diagnosis**, **Details** (all processes), plus **Startup** at P1. | D, I |
| FR-003 | P0 | A compact header summary shall always show CPU %, memory in use / total, swap used, and process count. | D |
| FR-004 | P0 | Live metrics shall refresh at a configurable interval: 0.5 s, 1 s (default), 2 s or 5 s, or paused. A paused view shall be clearly indicated. | T, D |
| FR-005 | P0 | Refresh shall pause automatically while the window is minimized or hidden, to save resources, and resume on show. Chart history may have a visible gap for that period. | T, B |

### 5.2 Apps view (default, differentiator 1)
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-010 | P0 | The Apps view shall list running apps with their icon, name, CPU % (MD-03), memory (MD-06), disk rate and a status (Running, Not responding, Suspended). | D, T |
| FR-011 | P0 | The view shall have a second section, **Background processes**, for processes not attributed to an app. | D |
| FR-012 | P0 | Each app row shall expand to show its processes, including CPU, memory and PID. | D |
| FR-013 | P0 | Unresponsive apps (MD-11) shall be visually flagged with text and an icon, never color alone, and sorted to the top by default. | D, T |
| FR-014 | P0 | **End task** (also bound to the `Delete` key) on an app shall: (1) ask the app to close gracefully by sending SIGTERM to every process in its cgroup; (2) if any process remains after 5 s, offer **Force quit** (SIGKILL), with a confirmation that names the app and its process count; (3) report the final outcome (closed, still running, or permission denied). | T, D |
| FR-015 | P0 | Ending a single process (row inside an expanded app, or in Details) shall follow the same escalation as FR-014 for that one process. | T |
| FR-016 | P1 | **Suspend / Resume** (SIGSTOP/SIGCONT) for apps and processes, with a persistent "Suspended" status. | T, D |

### 5.3 Diagnosis view (differentiator 1)
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-020 | P0 | The Diagnosis view shall show one overall verdict, either **"No slowdown detected"** or **"Your computer is slow because…"**, followed by a ranked list of findings. | D |
| FR-021 | P0 | Findings shall be produced by deterministic, documented rules over MD-01 to MD-10. Each finding shall show the evidence: the numbers and the time window. Initial rules: CPU saturation (CPU PSI "some" > 20% and system CPU > 90% for ≥ 10 s); memory pressure (memory PSI "some" > 10% or MemAvailable < 5%); swap thrashing (swap-in rate above threshold with memory PSI); I/O stall (I/O PSI "full" > 10%); one app dominating a constrained resource (> 50% of the use). Thresholds live in one documented table in code (`collector::diagnosis`) and are unit-tested. | T, I |
| FR-022 | P0 | Each finding that names an app shall offer a direct action: **Show app** or **End task**. | D |
| FR-023 | P0 | Diagnosis shall work without elevated privileges. Findings that depend on unavailable data shall say so. | T |
| FR-024 | P1 | A rolling 60-second "slowdown timeline" shall mark when each finding was active. | D |

### 5.4 Performance view
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-030 | P0 | The view shall show rolling charts of CPU and memory with a labeled time window (default 60 s). Charts update incrementally (NFR-006). | D, B |
| FR-031 | P0 | The view shall show swap and pressure (MD-10) as current values with sparklines. | D |
| FR-032 | P1 | Per-core CPU utilization. | D |
| FR-033 | P1 | System disk and network throughput charts (MD-08, MD-09) with clear units. | D |
| FR-034 | P0 | If cgroup v2 app scopes are unavailable, app grouping shall fall back to grouping by session leader and desktop-file matching, and the UI shall say that grouping is approximate. | T |
| FR-035 | P2 | GPU utilization and memory (vendor-specific; see R-05). | D |

### 5.5 Details view (all processes)
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-040 | P0 | The view shall list processes with at least: name, PID, user, state, CPU %, memory, and disk rate. Columns are sortable in ascending and descending order. | T, D |
| FR-041 | P0 | Filter-as-you-type by name, command line, PID or user. The filter shall survive refreshes. | T |
| FR-042 | P0 | The selection shall follow the *process*, not the row index, across refreshes. It is tracked by (PID, start time). | T |
| FR-043 | P0 | A details pane for the selected process shall show: command line, executable path, owner, PID, parent PID, start time and elapsed time, state, threads count, CPU, memory (RSS and PSS), cgroup, and Flatpak/Snap ID if any. | D |
| FR-044 | P0 | A "Show processes from all users" toggle shall exist. It defaults to on in Details and off in Apps. | D |
| FR-045 | P1 | Settings: per-core CPU scale (MD-02), visible columns, and tree view (parent/child). | D |
| FR-046 | P1 | Change priority (nice) for owned processes. Raising priority requires authorization. | T |
| FR-047 | P2 | Open files, sockets and environment for a process the user owns. | D |

### 5.6 Process actions and safety
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-050 | P0 | Every signal shall be delivered through a **pidfd**: `pidfd_open`, then verify the process start time still matches the one the user saw, then `pidfd_send_signal`. If the process has exited or its PID was reused, report "process already exited" and do nothing. | T |
| FR-051 | P0 | For processes owned by another user, the action shall go through the helper and polkit (`io.github.chethankailash.Mimamori.manage-processes`, auth_admin_keep). The helper shall re-validate PID, start time and signal itself. | T, I |
| FR-052 | P0 | The app shall refuse, with an explanation, to signal PID 1, kernel threads, the compositor or display server, the user's session leader, or itself. It shall warn and require confirmation before acting on processes that are critical to the session (the shell, logind or the systemd user manager). | T |
| FR-053 | P0 | Action failures shall be explained in plain language. Examples: "You don't own this process; authorization is required"; "The process ignored the request to close". | T, D |
| FR-054 | P0 | No action shall be built through a shell or by interpolating strings from process data. | I |

### 5.7 Startup (P1, differentiator 2)
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-060 | P1 | List autostart entries (XDG autostart `~/.config/autostart`, `/etc/xdg/autostart`) and user systemd services that are enabled for the session. | D |
| FR-061 | P1 | Enable or disable user autostart entries by writing a `Hidden=true` override in `~/.config/autostart`, never by editing system files. | T |
| FR-062 | P2 | Estimated startup impact per entry, based on measured CPU and I/O during the first minute of the session. | D |

### 5.8 Cross-cutting UI
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| FR-070 | P0 | The UI shall have distinct states for loading, empty search result, permission-limited data, unavailable metric, and collector failure, each with a recovery hint. | D |
| FR-071 | P0 | The UI shall follow the system light/dark and accent color preference (libadwaita). | D |
| FR-072 | P0 | Every core workflow shall be operable by keyboard alone: search (`Ctrl+F`), navigate rows, open details (`Enter`), End task (`Delete`), Force quit (`Shift+Delete` with confirmation), switch view (`Ctrl+1…5`). A shortcuts dialog shall list them. | D |
| FR-073 | P0 | The layout shall adapt down to a 360 px width (adaptive breakpoints) without hiding End task. | D |
| FR-074 | P2 | Export a diagnostic snapshot (Diagnosis findings plus top processes) to a text or JSON file, with a preview before saving that states exactly which data is included. Command lines are off by default. | D |

---

## 6. Nonfunctional requirements

### 6.1 Performance budgets (differentiator 3)
Measured on the reference machine (§7.1) at the default 1 s refresh. **N** is the number of processes: tested at
N = 500 (typical), 2,000 (heavy) and 5,000 (stress).

| ID | Pri | Requirement | Verify |
|---|---|---|---|
| NFR-001 | P0 | **Startup:** time from launch to the first populated Apps view ≤ **1.0 s** cold (N = 500) and ≤ 0.5 s warm. | B |
| NFR-002 | P0 | **Idle CPU:** UI plus collector average ≤ **1.0%** of one logical CPU over 5 minutes at N = 500, and ≤ 3% at N = 2,000, with the Apps view visible. | B |
| NFR-003 | P0 | **Hidden or minimized CPU:** ≤ 0.1% (sampling paused, per FR-005). | B |
| NFR-004 | P0 | **Memory:** UI plus collector PSS ≤ **80 MiB** after 5 minutes at N = 500, and ≤ 120 MiB at N = 2,000. No growth over 1 hour (leak check, under 5% drift). | B |
| NFR-005 | P0 | **Interaction latency:** typing in search, changing sort, and changing selection produce a visible response in ≤ 50 ms at N = 2,000, and ≤ 150 ms at N = 5,000. | B |
| NFR-006 | P0 | **No full rebuilds:** charts and lists update incrementally. List updates use model diffs keyed by (PID, start time). | I, B |
| NFR-007 | P0 | **Frame pacing:** no frames over 33 ms during a steady-state refresh at N = 2,000 (GTK frame clock profiling). | B |
| NFR-008 | P0 | **Relative goal:** at every N, overhead (NFR-001 to NFR-005) is at or below GNOME System Monitor, Mission Center and Resources configured with equivalent visible features. Results are published with each release. | B |

### 6.2 Reliability
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| NFR-010 | P0 | Processes that appear or exit during a sample or action shall never cause a crash or a wrong action (FR-050). This is tested with a fork-bomb-style churn fixture. | T |
| NFR-011 | P0 | If the collector crashes or hangs, the UI shall detect it within 3 s, show a message, and restart the collector with backoff. The UI itself shall stay alive. | T |
| NFR-012 | P0 | Missing optional data (PSI, cgroups, smaps_rollup, hidepid) degrades only the affected metrics (§4). | T |

### 6.3 Security and privacy
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| NFR-013 | P0 | The app runs as the logged-in user. Only the helper is ever elevated, only through polkit, for one action, and it exits immediately. Credentials are never seen or stored by the app. | I, T |
| NFR-014 | P0 | The helper accepts a fixed, minimal argument grammar and rejects everything else. Its code shall stay under roughly 300 lines of non-test code, it shall have no runtime dependencies beyond `libc`/`rustix`, and its parser is fuzz-tested (`cargo fuzz`). | I, T |
| NFR-015 | P0 | The Flatpak permissions shall be: `--talk-name=org.freedesktop.Flatpak` (host collector), the display sockets, and `--device=dri`. There shall be no `--filesystem=host` and no network access. The reason for each permission is documented in the manifest. | I |
| NFR-016 | P0 | The app uses `unsafe` Rust only in `collector` and `helper` FFI boundaries, and each use has a `// SAFETY:` comment. `app` and `core` use `#![forbid(unsafe_code)]`. | I |
| NFR-017 | P0 | Dependencies are audited in CI (`cargo deny` for advisories, licenses and sources). | T |
| NFR-020 | P0 | **No network communication of any kind:** no telemetry, update checks or crash upload. | I, T |

### 6.4 Maintainability, portability, quality
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| NFR-030 | P0 | The crate boundaries in AC-04 hold, and the collector's parsing logic is pure functions over text input, unit-tested with recorded fixtures. | I, T |
| NFR-031 | P0 | Line coverage ≥ 80% for `core` and `collector` (excluding live-system glue). | T |
| NFR-032 | P0 | `cargo fmt`, `cargo clippy -D warnings` and all tests pass on every PR. | T |
| NFR-033 | P0 | Documented and tested support matrix (§3.1). Each release notes which configurations were tested. | I |

### 6.5 Accessibility and localization
| ID | Pri | Requirement | Verify |
|---|---|---|---|
| NFR-040 | P0 | Every interactive control and chart has an accessible name and value. Charts expose a text summary such as "CPU 34%, rising". | I, D |
| NFR-041 | P0 | Core workflows (FR-014, FR-020, FR-041) are completed successfully with the Orca screen reader. This is a manual test before each release. | D |
| NFR-042 | P0 | State is never conveyed by color alone. All text meets WCAG 2.1 AA contrast in both light and dark styles. | I |
| NFR-043 | P0 | All user-visible strings go through gettext from day 1. Units and numbers use locale-aware formatting. | I |
| NFR-044 | P1 | The app is translatable through a public translation platform (Weblate or GNOME's Damned Lies), with right-to-left layout verified. | D |

---

## 7. Benchmark and comparison plan

### 7.1 Reference machine
Before the baseline is recorded, the following shall be captured in `bench/reference.md`: CPU model and core count,
RAM, storage, GPU, distro, kernel, desktop, display server, scaling factor, and the version of every app being
compared. (Decision D-06.)

### 7.2 Method
- **Apps compared:** Mimamori, GNOME System Monitor, Mission Center and Resources, each with comparable views open:
  the process list plus the CPU/memory overview.
- **Process sets:** a scripted fixture spawns idle processes to reach N = 500, 2,000 and 5,000.
- **Runs:** one warm-up, then 5 measured runs per measurement. Report the median and the spread.
- **Tools:** `hyperfine` for startup (until the first frame is presented), `pidstat` and cgroup `cpu.stat` for CPU,
  `smaps_rollup` PSS for memory, GTK frame clock profiling for frame pacing, and a scripted input driver (AT-SPI)
  for interaction latency.
- **Fairness:** verify that each app shows equivalent data. A lower number does not mean a better product when the
  data differs.
- **Task success (P1):** in a small user study (≥ 5 participants, including Windows switchers), people find the app
  causing an induced slowdown and end it. Measure completion rate and median time against GNOME System Monitor.
- **Results:** `bench/results/<version>.md`, linked from the release notes.

### 7.3 CI regression guard
A reduced benchmark runs in CI on every PR: startup and idle CPU at N = 500 in a headless compositor. A regression
of more than 10% from the main branch fails the job.

---

## 8. Packaging, distribution and release

| ID | Pri | Requirement |
|---|---|---|
| PKG-001 | P0 | **Flathub** is the primary channel. The manifest is in `build-aux/flatpak/`, builds offline using vendored cargo sources, and passes `flatpak-builder-lint`. |
| PKG-002 | P0 | **.deb** for amd64 is attached to each GitHub Release (built with `cargo-deb`). It declares correct dependencies, installs and removes cleanly with APT on the supported Ubuntu releases, and does not install a service. |
| PKG-003 | P0 | Both packages ship the desktop entry, AppStream metainfo (with screenshots, release notes and content rating), icons (scalable and symbolic), GSettings schema, polkit policy, license, and translations. |
| PKG-004 | P0 | Release artifacts are built only by CI from a **signed tag** `vX.Y.Z`. SHA-256 checksums are published, and the builds are reproducible from the tag where feasible. |
| PKG-005 | P0 | The project uses **Semantic Versioning**. `CHANGELOG.md` follows Keep a Changelog, and AppStream `<releases>` mirrors it. |
| PKG-006 | P1 | A PPA (Launchpad) for Ubuntu users who prefer APT updates. |
| PKG-007 | P2 | A Snap (requires the `system-observe` and `process-control` interfaces and Store review). Other distributions' native packages are welcome as community contributions. |

### 8.1 Release checklist (each release)
1. CI is green on the tag. Benchmarks are recorded (§7.2) and published.
2. The manual Orca pass (NFR-041) and the support-matrix smoke tests (NFR-033) are done.
3. The changelog and AppStream release notes are updated, and screenshots are refreshed if the UI changed.
4. Flathub PR opened or merged, and the .deb is attached to the GitHub Release.

---

## 9. Acceptance criteria for 1.0

| # | Criterion | Traces to |
|---|---|---|
| AC-1 | The app launches from the menu, and the Apps view shows live CPU, memory, swap and process data. | FR-001, FR-003, FR-010, NFR-001 |
| AC-2 | A deliberately frozen test app (`SIGSTOP` on a window, or a busy-loop) is flagged and can be ended with End task, then Force quit, within two clicks. No other process is affected. | FR-013, FR-014, FR-050 |
| AC-3 | Diagnosis correctly identifies induced CPU, memory and I/O pressure scenarios and names the responsible app. | FR-020 to FR-023 |
| AC-4 | Users can search, sort, inspect and end individual processes. An attempted action on a root process prompts for polkit authorization and succeeds or fails with a clear message. | FR-040 to FR-043, FR-051, FR-053 |
| AC-5 | Permission-limited and unavailable metrics are shown as such, and the app does not crash under process churn. | FR-070, NFR-010, NFR-012 |
| AC-6 | Performance budgets are met and the comparison is published. | NFR-001 to NFR-008, §7 |
| AC-7 | Keyboard-only and Orca workflows pass, and the app follows the system light/dark style. | FR-071, FR-072, NFR-040 to NFR-042 |
| AC-8 | The Flathub build and the .deb install, run and uninstall cleanly on the support matrix. | PKG-001 to PKG-003, NFR-033 |
| AC-9 | No network traffic is observed during a 10-minute session. | NFR-020 |

---

## 10. Project and quality process

- **Repository:** public on GitHub. The license is GPL-3.0-or-later. The repo includes `CONTRIBUTING.md`, `SECURITY.md`
  (private vulnerability reporting enabled) and a code of conduct (Contributor Covenant).
- **Branching:** trunk-based. PRs into `main` require CI to pass, plus one review once there is more than one
  maintainer.
- **CI (GitHub Actions):** fmt, clippy, tests on the MSRV and stable toolchains, cargo-deny, desktop/AppStream/schema
  validation, a Flatpak build, a .deb build, and the benchmark regression guard (§7.3).
- **Tests:**
  - unit tests (collector parsers against recorded `/proc` fixtures)
  - integration tests (spawn real child processes and verify grouping, signalling and PID-reuse safety)
  - fuzzing (helper argument parser and `/proc` parsers)
  - manual UI and accessibility checklist before release
- **Issue tracking:** templates for bugs (which ask for distro, desktop, install type and version) and feature requests.
- **Design:** follow the GNOME HIG. Mockups for each view are reviewed before implementation (decision D-05).

---

## 11. Risks

| ID | Risk | Impact | Mitigation |
|---|---|---|---|
| R-01 | Mission Center or Resources ship equivalent app-grouping and diagnosis features | Weaker differentiation | Ship Diagnosis early and make it the hero feature; compete on measured overhead and safety. |
| R-02 | Flatpak host-spawn is denied or restricted by Flathub review | No Flathub release | Follow the precedent of existing Flathub system monitors; document why the permission is needed; keep the .deb as a fallback. |
| R-03 | Unresponsive-window detection is not exposed on Wayland | FR-013 is weaker | Fall back to process-state heuristics (MD-11); explore the GNOME Shell "app not responding" signal. |
| R-04 | PSS reading is too costly at N = 5,000 | NFR-002 is missed | Read PSS for only the visible rows and the top N; use RSS-based estimates for the rest, marked as estimates. |
| R-05 | GPU metrics are vendor-specific and unstable (NVIDIA, AMD, Intel) | Scope creep | Defer to P2; consider using a maintained library. |
| R-06 | The scope is too large for one maintainer | Late 1.0 | Ship in milestones (§12); P1/P2 strictly follow 1.0. |
| R-07 | Name or trademark conflict for "Mimamori" | Rebranding after launch | Before the first public release, search Flathub, GitHub and trademark databases for conflicts. |

---

## 12. Milestones

| Milestone | Content | Exit criteria |
|---|---|---|
| M0 — Foundation | Repo, CI, crates, data files, empty window, collector parsers with fixtures | CI green, `cargo run` opens the window |
| M1 — Collector | System and process sampling, cgroup app grouping, PSI, IPC protocol, host spawn | Collector integration tests; IPC versioning tested |
| M2 — Core UI | Apps view, Details view, search, sort, details pane, header summary | FR-001 to FR-015 and FR-040 to FR-044 demonstrated |
| M3 — Actions & safety | pidfd actions, escalation, helper with polkit, protected processes | FR-050 to FR-054 and AC-2 pass |
| M4 — Diagnosis & Performance | Diagnosis rules, charts | FR-020 to FR-034, AC-3 |
| M5 — Polish & release | Accessibility, i18n, benchmarks, packaging, screenshots | All of §9 passes; 1.0 tagged |

---

## 13. Open decisions

| ID | Decision | Proposed default | Status / due |
|---|---|---|---|
| D-01 | Product name and app ID | "Mimamori" / `io.github.chethankailash.Mimamori` | **Decided 2026-11-30** (trademark check pending, R-07) |
| D-02 | Minimum Ubuntu release | 24.04 LTS (GTK 4.14, libadwaita 1.5) | Proposed |
| D-03 | Default process CPU scale | Whole-machine 0–100% (MD-02) | Proposed |
| D-04 | Default refresh interval | 1 s | Proposed |
| D-05 | Visual design and branding | Mockups per view following the GNOME HIG | Open — before M2 |
| D-06 | Reference benchmark machine | The maintainer's machine, with specs captured in `bench/reference.md` | Open — before M1 |
| D-07 | Translation platform | Weblate (hosted, free for libre projects) | Proposed — before M5 |

## Appendix A — Priority meaning
| Priority | Meaning |
|---|---|
| P0 | Required for 1.0 and for the published comparison. |
| P1 | Next minor releases after 1.0. |
| P2 | Optional; added when user value justifies the cost. |
