# Architecture

This document implements SRS v0.2 §3.2 (AC-01 to AC-05).

## Components

```
┌──────────────────────────── user session ─────────────────────────────┐
│                                                                        │
│  ┌──────────────┐  IPC (stdio, versioned)  ┌─────────────────────┐    │
│  │  mimamori    │ ───────────────────────▶ │ mimamori-collector  │    │
│  │  (app crate) │ ◀─────────────────────── │  (collector crate)  │    │
│  │  GTK4 + adw  │   samples / results      │  reads /proc, /sys, │    │
│  └──────┬───────┘                          │  cgroup v2, PSI;    │    │
│         │                                   │  signals own procs  │    │
│         │ pkexec (one action, then exit)    └─────────────────────┘    │
│         ▼                                                              │
│  ┌──────────────────┐                                                  │
│  │ mimamori-helper  │  (root, via polkit; validates and signals via    │
│  │ (helper crate)   │   pidfd; exits immediately)                      │
│  └──────────────────┘                                                  │
└────────────────────────────────────────────────────────────────────────┘
          shared types, protocol, metric definitions: `core` crate
```

| Crate | Binary | Depends on GTK | `unsafe` | Role |
|---|---|---|---|---|
| `core` (`mimamori-core`) | — | No | Forbidden | Types, metric math (SRS §4), IPC protocol types and version |
| `collector` (`mimamori-collector`) | `mimamori-collector` | No | Only at the syscall boundary (pidfd) | Pure parsers plus live sampling, app grouping, diagnosis rules, signalling of the user's own processes |
| `helper` (`mimamori-helper`) | `mimamori-helper` | No | Only at the syscall boundary | Privileged single-shot signal sender |
| `app` (`mimamori`) | `mimamori` | Yes | Forbidden | UI: views, list models, charts, settings |

## Runtime modes

### Native install (.deb, `cargo run`)
The UI spawns `mimamori-collector` from the same install prefix as a child process with piped stdin and stdout. The
collector sees the real `/proc`.

### Flatpak
A Flatpak app runs in its own PID namespace, so it cannot see host processes. The UI spawns the collector **on the
host**:

```
flatpak-spawn --host --watch-bus <path-to-collector> --stdio
```

This requires `--talk-name=org.freedesktop.Flatpak`. The collector binary inside the sandbox is at `/app/bin/...`,
which the host cannot see. At startup the UI copies it into
`$XDG_DATA_HOME/io.github.chethankailash.Mimamori/collector-<version>` (the host path of the app's data dir, under
`~/.var/app/...`) and runs it from there. This is the same pattern existing Flathub system monitors use. The binary
is statically linked or linked only against glibc, so it runs on any supported host.

`--watch-bus` ensures the host collector dies when the app exits.

## IPC protocol (planned, M1)
- Transport: the collector's stdin/stdout. Messages are a 4-byte little-endian length followed by a payload.
- Encoding: a compact binary serde format (decided in M1: `postcard` or `bincode`). The schema lives in
  `core::protocol`.
- Handshake: the first message from each side carries `PROTOCOL_VERSION`. On mismatch the UI shows an error and
  does not proceed (AC-05).
- Messages:
  - UI → collector: `SetInterval`, `Pause`, `Resume`, `Signal { pid, start_time, signal, scope: Process | App }`,
    `RequestDetails { pid, start_time }`
  - Collector → UI: `Sample { system, apps, processes (diffed) }`, `ActionResult`, `Details`, `Error`
- Diffs: process rows are keyed by `ProcessKey { pid, start_time }`. A sample sends added, changed and removed rows,
  so GTK list models update incrementally (NFR-006).

## Process identity and action safety
- `ProcessKey = (pid, start_time_ticks)`. `start_time` is field 22 of `/proc/[pid]/stat` and never changes for a
  process's lifetime, so the pair is unique across PID reuse.
- Signal flow (FR-050):
  1. `pidfd_open(pid)`.
  2. Re-read `/proc/[pid]/stat` and compare `start_time`. On mismatch, report "already exited" and stop.
  3. `pidfd_send_signal(pidfd, sig)`. This targets exactly the process opened in step 1, even if the PID is
     recycled afterwards.
- App-level actions apply this flow to each member of the app's cgroup (`cgroup.procs`). On kernels and systemd
  versions that support it, `cgroup.kill` may be used for Force quit of a user-owned scope.

## Privileged helper (FR-051, NFR-013/014)
- Invoked as `pkexec /usr/libexec/mimamori-helper signal <pid> <start_time> <signal-name>`. In the Flatpak case it is
  invoked through `flatpak-spawn --host pkexec ...` using a helper copied to the host. The polkit policy is
  `data/io.github.chethankailash.Mimamori.policy`; in the Flatpak case the policy file must be installed separately, which
  is an open packaging question tracked in R-02.
- Grammar: exactly 4 arguments. The signal name must be one of `TERM`, `KILL`, `STOP`, `CONT`. PID and start time are
  decimal `u32`/`u64`. The PID must be > 1.
- Exit codes: `0` ok, `2` usage error, `3` process gone or start time mismatch, `4` refused (protected process),
  `5` OS error.

## Diagnosis engine (FR-020 to FR-023)
- Pure function `diagnose(history: &[Sample]) -> Vec<Finding>` in `collector::diagnosis`.
- Rule thresholds are defined in one table, and each rule is unit-tested with synthetic histories.
- Findings carry their evidence (metric values and time window) so the UI can show *why*.

## Performance design notes
- Pre-allocated buffers. The collector reuses a `String` per `/proc` file read; there is no per-sample allocation
  in steady state.
- PSS reads (`smaps_rollup`) cost more than reading `stat`. The plan is to read PSS for visible rows and the top N,
  refreshed on a slower cadence (R-04).
- The UI uses `gio::ListStore`/custom `ListModel` with diff application. Charts render with a GtkSnapshot or Cairo
  path over a ring buffer and redraw only the chart widget.
- Sampling pauses when the window is hidden (FR-005).
