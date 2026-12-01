//! `--stdio` mode: the IPC loop the UI talks to (`docs/architecture.md`).
//!
//! A reader thread decodes requests from stdin. The main thread samples on a timer and handles
//! requests between ticks. When stdin closes (the UI exited) or stdout breaks, the collector
//! exits.

use std::io::{self, BufReader, BufWriter, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use mimamori_core::protocol::{Event, PROTOCOL_VERSION, Request, read_frame, write_frame};

use crate::actions;
use crate::autostart::{self, AutostartDirs};
use crate::sampler::Sampler;

const MIN_INTERVAL_MS: u32 = 250;
const MAX_INTERVAL_MS: u32 = 10_000;

enum Input {
    Request(Request),
    Closed,
}

/// Runs until the UI disconnects.
pub fn run() -> io::Result<()> {
    let (tx, rx) = mpsc::channel::<Input>();
    thread::Builder::new().name("stdin".into()).spawn(move || {
        let mut r = BufReader::new(io::stdin().lock());
        let mut buf = Vec::new();
        loop {
            if let Ok(Some(req)) = read_frame::<_, Request>(&mut r, &mut buf) {
                if tx.send(Input::Request(req)).is_err() {
                    return;
                }
            } else {
                let _ = tx.send(Input::Closed);
                return;
            }
        }
    })?;

    let mut out = BufWriter::new(io::stdout().lock());
    let mut send = |ev: &Event| -> io::Result<()> {
        write_frame(&mut out, ev)?;
        out.flush()
    };

    let me = std::process::id();
    // In a native install the UI is our parent; never let it be signalled through us.
    let parent = rustix::process::getppid().map_or(0, |p| p.as_raw_nonzero().get().unsigned_abs());
    let mut sampler = Sampler::new(vec![me, parent]);
    let autostart_dirs = AutostartDirs::from_env();

    send(&Event::Hello {
        version: PROTOCOL_VERSION,
        collector_pid: me,
    })?;

    let mut interval = Duration::from_millis(1000);
    // MIMAMORI_PROFILE=1: print per-tick cost every 10 ticks (stderr).
    let profile = std::env::var_os("MIMAMORI_PROFILE").is_some();
    let mut prof = (0u32, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut paused = false;
    let mut next_tick = Instant::now();

    loop {
        let now = Instant::now();
        if !paused && now >= next_tick {
            let ms = u32::try_from(interval.as_millis()).unwrap_or(MAX_INTERVAL_MS);
            let t0 = Instant::now();
            let sample = sampler.sample(ms);
            let t1 = Instant::now();
            send(&Event::Sample(Box::new(sample)))?;
            if profile {
                prof.0 += 1;
                prof.1 += t1 - t0;
                prof.2 += t1.elapsed();
                prof.3 = prof.3.max(t1 - t0);
                if prof.0 == 10 {
                    let ph = std::mem::take(&mut sampler.phase_times);
                    let ms = |d: Duration| d.as_secs_f64() * 100.0;
                    eprintln!(
                        "[collector] per tick: sample {:.2}ms (max {:.2}ms), send {:.2}ms | system {:.2} list {:.2} processes {:.2} apps {:.2} diagnosis {:.2}",
                        prof.1.as_secs_f64() * 100.0,
                        prof.3.as_secs_f64() * 1000.0,
                        prof.2.as_secs_f64() * 100.0,
                        ms(ph[0]),
                        ms(ph[1]),
                        ms(ph[2]),
                        ms(ph[3]),
                        ms(ph[4])
                    );
                    prof = (0, Duration::ZERO, Duration::ZERO, Duration::ZERO);
                }
            }
            next_tick += interval;
            if next_tick < Instant::now() {
                // We fell behind (suspend, slow system): don't burst to catch up.
                next_tick = Instant::now() + interval;
            }
        }
        let timeout = if paused {
            Duration::from_secs(3600)
        } else {
            next_tick.saturating_duration_since(Instant::now())
        };
        let req = match rx.recv_timeout(timeout) {
            Ok(Input::Request(r)) => r,
            Ok(Input::Closed) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => continue,
        };
        match req {
            Request::Hello { version } => {
                if version != PROTOCOL_VERSION {
                    send(&Event::Error {
                        message: format!(
                            "protocol mismatch: UI speaks {version}, collector speaks {PROTOCOL_VERSION}"
                        ),
                    })?;
                }
            }
            Request::SetInterval { ms } => {
                interval =
                    Duration::from_millis(u64::from(ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS)));
                next_tick = Instant::now() + interval;
            }
            Request::Pause => paused = true,
            Request::Resume => {
                if paused {
                    paused = false;
                    next_tick = Instant::now();
                }
            }
            Request::Signal {
                id,
                targets,
                signal,
            } => {
                let results = targets
                    .into_iter()
                    .map(|k| {
                        (
                            k,
                            actions::send_signal(sampler.fs(), k, signal, sampler.self_pids()),
                        )
                    })
                    .collect();
                send(&Event::SignalResult { id, results })?;
                // Show the effect promptly instead of waiting for the next tick.
                if !paused {
                    next_tick = next_tick.min(Instant::now() + Duration::from_millis(150));
                }
            }
            Request::Details { id, key } => {
                let details = sampler.details(key).map(Box::new);
                send(&Event::Details { id, details })?;
            }
            Request::ListAutostart => {
                send(&Event::Autostart(autostart::list(&autostart_dirs)))?;
            }
            Request::SetAutostart { file_name, enabled } => {
                if let Err(e) = autostart::set_enabled(&autostart_dirs, &file_name, enabled) {
                    send(&Event::Error {
                        message: format!("could not change {file_name}: {e}"),
                    })?;
                }
                send(&Event::Autostart(autostart::list(&autostart_dirs)))?;
            }
        }
    }
}
