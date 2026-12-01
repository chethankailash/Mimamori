# Positioning

## The problem
On Linux, people with a slow or frozen computer open a system monitor and see hundreds of processes. They are left to
guess which one is the problem, what "CPU 340%" means, and whether killing `Isolated Web Co` will break something.
Windows Task Manager users expect a list of **apps**, a clear **End task**, and some idea of **why** the machine is slow.

## Landscape

> These are snapshots from the maintainer's knowledge. **Verify each cell against the current release before
> publishing any comparison**, and re-check every release cycle. Our own column lists *targets* (SRS v0.2), not
> shipped features.

| | GNOME System Monitor | Mission Center | Resources | Plasma System Monitor | htop / btop | **Mimamori (target)** |
|---|---|---|---|---|---|---|
| Toolkit | GTK 4 (C++) | GTK 4 + libadwaita (Rust/C++) | GTK 4 + libadwaita (Rust) | Qt / KDE | Terminal | GTK 4 + libadwaita (Rust) |
| Main channel | Distro default on GNOME | Flathub, Snap | Flathub | Distro default on KDE | Distro packages | Flathub + .deb |
| Groups processes by app | No | Yes | Yes | Yes (Applications page) | No (tree only) | **Yes, by cgroup, with fallback** |
| Plain-language slowdown diagnosis | No | No | No | No | No | **Yes (P0)** |
| PSI pressure shown | No | Limited or none | Limited or none | Partial via sensors | btop: no; htop: optional meters | **Yes, and used for diagnosis** |
| Frozen app flagged + guided recovery | No | No | No | No | No | **Yes (P0)** |
| PID-reuse-safe kill (pidfd) | Unknown | Unknown | Unknown | Unknown | Unknown | **Yes, by requirement** |
| GPU monitoring | No | Yes | Yes | Yes | btop: yes | P2 |
| Startup apps management | No | No | No | Via System Settings | No | P1 |
| Published overhead benchmarks | No | No | No | No | No | **Yes, every release** |

## Who should switch, and why

| Segment | What they get from us |
|---|---|
| People who recently switched from Windows | The same mental model: Apps → End task, a Performance tab and a Startup tab. |
| People with a "my laptop is slow" problem | A verdict in plain words that names the app causing it, with a button to fix it. |
| Low-spec and older hardware users | The lightest GUI monitor, with numbers to prove it. |
| Support people helping others | A Diagnosis view and an exportable snapshot that explain the problem without terminal commands. |

## Ranked differentiators
1. **App-centric view and frozen-app recovery**, and **"Why is my PC slow?"** — the headline features (P0).
2. **Familiar Windows-like layout** — a UX principle that shapes every screen.
3. **Lightest and fastest** — enforced budgets and published comparisons.

## What we deliberately do *not* compete on (1.0)
- GPU and NPU depth. Mission Center and Resources lead here.
- Remote monitoring, history and logging.
- Terminal UI. htop and btop are excellent.

## Messaging (draft)
- Tagline: **"See what's slowing you down. Fix it safely."**
- Store summary: *"Find out which app is slowing your computer and close it safely."*
