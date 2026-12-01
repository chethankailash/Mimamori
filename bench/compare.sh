#!/usr/bin/env bash
# Compares Mimamori with another system monitor (default: Resources) on this machine.
# SRS §7: fresh launch per run, alternating apps, median of N runs.
#
#   bench/compare.sh [runs] [other-command]
#
# Measures, per run, for the app's whole process tree (app + helpers such as
# mimamori-collector or resources-processes):
#   * startup CPU   : CPU time used in the first 10 s after launch
#   * steady CPU    : % of one core over 60 s, after a 20 s settle
#   * memory        : PSS at the end
#   * ready (ms)    : Mimamori only - first data painted (MIMAMORI_PROFILE marks)
#
# Keep the machine idle and do not touch the windows while it runs (about 3 min per run):
# pointer movement over a window causes repaints and skews the numbers.
set -euo pipefail

RUNS=${1:-3}
OTHER=${2:-resources}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
MIMAMORI="$ROOT/target/release/mimamori"
HZ=$(getconf CLK_TCK)
OUT_DIR="$ROOT/bench/results"
mkdir -p "$OUT_DIR"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

[[ -x "$MIMAMORI" ]] || { echo "build first: cargo build --release --workspace" >&2; exit 1; }
command -v "$OTHER" >/dev/null || { echo "$OTHER is not installed" >&2; exit 1; }

# All descendants of a PID, including itself.
tree() {
    local p=$1
    echo "$p"
    for c in $(pgrep -P "$p" || true); do tree "$c"; done
}

cpu_ticks() { # sum of utime+stime over a list of PIDs
    local sum=0
    for p in "$@"; do
        [[ -r /proc/$p/stat ]] || continue
        local t
        t=$(awk '{print $14+$15}' "/proc/$p/stat" 2>/dev/null || echo 0)
        sum=$((sum + t))
    done
    echo "$sum"
}

pss_kib() {
    local sum=0
    for p in "$@"; do
        local k
        k=$(awk '/^Pss:/ {print $2}' "/proc/$p/smaps_rollup" 2>/dev/null || echo 0)
        sum=$((sum + ${k:-0}))
    done
    echo "$sum"
}

kill_tree() {
    for p in $(tree "$1" | tac); do kill "$p" 2>/dev/null || true; done
    sleep 2
}

# run_one <name> <cmd...>  -> prints "startup_cpu_s steady_pct pss_mib ready_ms"
run_one() {
    local name=$1; shift
    local log="$TMP/$name.log"
    MIMAMORI_PROFILE=1 "$@" >"$log" 2>&1 &
    local pid=$!
    sleep 10
    local pids
    mapfile -t pids < <(tree "$pid")
    local startup
    startup=$(cpu_ticks "${pids[@]}")
    sleep 20
    mapfile -t pids < <(tree "$pid")
    local a b
    a=$(cpu_ticks "${pids[@]}")
    sleep 60
    b=$(cpu_ticks "${pids[@]}")
    local pss
    pss=$(pss_kib "${pids[@]}")
    local ready
    ready=$(awk '/\[profile\] mark ready/ {print $4; exit}' "$log")
    kill_tree "$pid"
    awk -v s="$startup" -v a="$a" -v b="$b" -v p="$pss" -v hz="$HZ" -v r="${ready:--}" \
        'BEGIN { printf "%.2f %.2f %.1f %s\n", s/hz, (b-a)/hz/60*100, p/1024, r }'
}

median() { sort -g | awk '{a[NR]=$1} END {print (NR%2 ? a[(NR+1)/2] : (a[NR/2]+a[NR/2+1])/2)}'; }

# Make sure neither app is already running.
pkill -x mimamori 2>/dev/null || true
pkill -x "$(basename "$OTHER")" 2>/dev/null || true
sleep 2

: >"$TMP/m.txt"; : >"$TMP/o.txt"
for i in $(seq "$RUNS"); do
    echo "run $i/$RUNS: Mimamori…" >&2
    run_one mimamori "$MIMAMORI" | tee -a "$TMP/m.txt" >&2
    echo "run $i/$RUNS: $OTHER…" >&2
    run_one other "$OTHER" | tee -a "$TMP/o.txt" >&2
done

col() { awk -v c="$2" '{print $c}' "$1" | median; }
STAMP=$(date +%Y-%m-%d)
REPORT="$OUT_DIR/$STAMP-vs-$(basename "$OTHER").md"
{
    echo "# Mimamori vs $(basename "$OTHER") — $STAMP"
    echo
    echo "Median of $RUNS fresh launches, alternating apps. Each app's whole process tree is measured."
    echo
    echo "| | Mimamori | $(basename "$OTHER") |"
    echo "|---|---|---|"
    echo "| CPU used in the first 10 s | $(col "$TMP/m.txt" 1) s | $(col "$TMP/o.txt" 1) s |"
    echo "| Steady CPU (% of one core, 60 s) | $(col "$TMP/m.txt" 2)% | $(col "$TMP/o.txt" 2)% |"
    echo "| Memory (PSS) | $(col "$TMP/m.txt" 3) MiB | $(col "$TMP/o.txt" 3) MiB |"
    echo "| Time to first data on screen | $(col "$TMP/m.txt" 4) ms | not instrumented |"
    echo
    echo "## Environment"
    echo
    echo "- CPU: $(awk -F: '/model name/ {gsub(/^ +/, "", $2); print $2; exit}' /proc/cpuinfo) ($(nproc) logical)"
    echo "- Memory: $(awk '/MemTotal/ {printf "%.1f GiB", $2/1048576}' /proc/meminfo)"
    echo "- OS: $(. /etc/os-release && echo "$PRETTY_NAME"), kernel $(uname -r)"
    echo "- Desktop: ${XDG_CURRENT_DESKTOP:-?} (${XDG_SESSION_TYPE:-?})"
    echo "- Processes running: $(ls /proc | grep -c '^[0-9]')"
    echo "- Mimamori: $(git -C "$ROOT" rev-parse --short HEAD), $("$OTHER" --version 2>/dev/null | head -1 || echo "$OTHER")"
    echo
    echo "## Raw runs (startup_cpu_s steady_pct pss_mib ready_ms)"
    echo
    echo "Mimamori:"; echo '```'; cat "$TMP/m.txt"; echo '```'
    echo "$(basename "$OTHER"):"; echo '```'; cat "$TMP/o.txt"; echo '```'
} >"$REPORT"
cat "$REPORT"
echo "saved $REPORT" >&2
