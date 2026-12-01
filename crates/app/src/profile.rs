//! Lightweight built-in profiling, enabled with `MIMAMORI_PROFILE=1` (costs nothing otherwise).
//!
//! * Startup milestones are printed once: `[profile] mark <name> <ms>`, measured from `main()`.
//!   `ready` means the first sample has been applied and painted (the window shows real data).
//! * Every 10 s it prints the average main-thread cost of each refresh phase and of GTK frames:
//!   `[profile] phases per sample: store=0.41ms lists=0.20ms ... | frames: 2.0/s x 0.80ms`.
//!
//! `bench/compare.sh` parses these lines.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

static START: OnceLock<Instant> = OnceLock::new();

thread_local! {
    static ENABLED: Cell<Option<bool>> = const { Cell::new(None) };
    static MARKS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static PHASES: RefCell<BTreeMap<&'static str, Duration>> = const { RefCell::new(BTreeMap::new()) };
    static SAMPLES: Cell<u32> = const { Cell::new(0) };
    static FRAMES: Cell<(u32, Duration)> = const { Cell::new((0, Duration::ZERO)) };
    static MOTION: Cell<u32> = const { Cell::new(0) };
}

/// Call first thing in `main()`.
pub fn start() {
    let _ = START.set(Instant::now());
}

pub fn enabled() -> bool {
    ENABLED.with(|e| {
        if let Some(v) = e.get() {
            return v;
        }
        let v = std::env::var_os("MIMAMORI_PROFILE").is_some();
        e.set(Some(v));
        v
    })
}

fn since_start() -> f64 {
    START
        .get()
        .map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0)
}

/// Prints a startup milestone once.
pub fn mark(name: &'static str) {
    if !enabled() {
        return;
    }
    let first = MARKS.with(|m| {
        let mut m = m.borrow_mut();
        if m.contains(&name) {
            false
        } else {
            m.push(name);
            true
        }
    });
    if first {
        // Process CPU time (user + system) so far, to tell busy gaps from waiting.
        let cpu_ms = std::fs::read_to_string("/proc/self/stat")
            .ok()
            .and_then(|t| {
                let after = &t[t.rfind(')')? + 2..];
                let f: Vec<&str> = after.split_ascii_whitespace().collect();
                let ticks: u64 =
                    f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
                Some(ticks * 10)
            })
            .unwrap_or(0);
        eprintln!("[profile] mark {name} {:.1} cpu={cpu_ms}", since_start());
    }
}

/// Times `f` under `phase` (accumulated per refresh).
pub fn time<R>(phase: &'static str, f: impl FnOnce() -> R) -> R {
    if !enabled() {
        return f();
    }
    let t = Instant::now();
    let r = f();
    let d = t.elapsed();
    PHASES.with(|p| *p.borrow_mut().entry(phase).or_default() += d);
    r
}

/// Adds a measured duration to a phase.
pub fn add(phase: &'static str, d: Duration) {
    if enabled() {
        PHASES.with(|p| *p.borrow_mut().entry(phase).or_default() += d);
    }
}

thread_local! {
    static FIRST_DONE: Cell<bool> = const { Cell::new(false) };
}

/// Counts one refresh (sample) for the per-sample averages. The very first refresh (which
/// creates every row) is also printed on its own.
pub fn sample_done() {
    if !enabled() {
        return;
    }
    SAMPLES.with(|s| s.set(s.get() + 1));
    if !FIRST_DONE.with(|f| f.replace(true)) {
        let line = PHASES.with(|p| {
            let mut line = String::new();
            for (k, d) in p.borrow().iter() {
                let _ = write!(line, " {k}={:.1}ms", d.as_secs_f64() * 1000.0);
            }
            line
        });
        eprintln!("[profile] first sample:{line}");
    }
}

/// Measures GTK frame cost (update → paint) and starts the periodic report.
pub fn install(window: &impl IsA<gtk::Widget>) {
    if !enabled() {
        return;
    }
    window.connect_map(|_| mark("window-mapped"));
    window.connect_realize(|w| {
        mark("window-realized");
        let Some(clock) = w.frame_clock() else { return };
        clock.connect_update(|_| mark("first-frame-start"));
        clock.connect_layout(|_| mark("first-layout-start"));
        clock.connect_paint(|_| mark("first-paint-start"));
        clock.connect_after_paint(|_| mark("first-paint"));
        let begin: std::rc::Rc<Cell<Option<Instant>>> = std::rc::Rc::default();
        let b = begin.clone();
        clock.connect_update(move |_| b.set(Some(Instant::now())));
        clock.connect_after_paint(move |_| {
            if let Some(t) = begin.take() {
                FRAMES.with(|f| {
                    let (n, d) = f.get();
                    f.set((n + 1, d + t.elapsed()));
                });
            }
        });
    });
    // Pointer motion over the window causes hover repaints; count it to tell those apart.
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(|_, _, _| MOTION.with(|m| m.set(m.get() + 1)));
    window.as_ref().add_controller(motion);
    glib::timeout_add_seconds_local(10, || {
        let n = SAMPLES.with(|s| s.replace(0)).max(1);
        let phases = PHASES.with(|p| std::mem::take(&mut *p.borrow_mut()));
        let (frames, fdur) = FRAMES.with(|f| f.replace((0, Duration::ZERO)));
        let mut line = String::from("[profile] phases per sample:");
        let mut total = 0.0;
        for (k, d) in &phases {
            let ms = d.as_secs_f64() * 1000.0 / f64::from(n);
            total += ms;
            let _ = write!(line, " {k}={ms:.2}ms");
        }
        let fms = if frames > 0 {
            fdur.as_secs_f64() * 1000.0 / f64::from(frames)
        } else {
            0.0
        };
        let motion = MOTION.with(|m| m.replace(0));
        eprintln!(
            "{line} total={total:.2}ms | frames: {:.1}/s x {fms:.2}ms | pointer events: {motion}",
            f64::from(frames) / 10.0
        );
        glib::ControlFlow::Continue
    });
}
