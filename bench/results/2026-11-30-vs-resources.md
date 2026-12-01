# Mimamori vs resources — 2026-11-30

Median of 3 fresh launches, alternating apps. Each app's whole process tree is measured.

| | Mimamori | resources |
|---|---|---|
| CPU used in the first 10 s | 0.63 s | 1.81 s |
| Steady CPU (% of one core, 60 s) | 0.97% | 9.73% |
| Memory (PSS) | 52.8 MiB | 87.7 MiB |
| Time to first data on screen | 453.8 ms | not instrumented |

## Environment

- CPU: 11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz (8 logical)
- Memory: 14.8 GiB
- OS: Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic
- Desktop: ubuntu:GNOME (wayland)
- Processes running: 348
- Mimamori: 3361063 (shown as 5dc0187 before the history was rewritten to hide the author's email), resources 1.10.2

## Notes

- Mimamori's first run shows 0.05% steady CPU: its window was hidden during that run (covered or the screen
  locked), so it paused sampling as designed (SRS FR-005). The median (0.97%) comes from the two runs with
  a visible window (0.97% and 1.00%).
- Both apps ran on their default view (Apps) at their default refresh rate.

## Raw runs (startup_cpu_s steady_pct pss_mib ready_ms)

Mimamori:
```
0.62 0.05 52.9 435.5
0.68 1.00 52.8 506.7
0.63 0.97 52.8 453.8
```
resources:
```
2.27 9.73 87.9 -
1.81 10.13 87.4 -
1.80 9.60 87.7 -
```
