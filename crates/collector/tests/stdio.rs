//! End-to-end test of the `--stdio` protocol against the real collector binary.

use std::io::{BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mimamori_core::process::ProcessKey;
use mimamori_core::protocol::{
    Event, PROTOCOL_VERSION, Request, SignalKind, SignalOutcome, read_frame, write_frame,
};

#[test]
fn stdio_session() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mimamori-collector"))
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn collector");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut buf = Vec::new();
    let mut send = |r: &Request| {
        write_frame(&mut stdin, r).unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || -> Event { read_frame(&mut stdout, &mut buf).unwrap().expect("event") };

    match recv() {
        Event::Hello { version, .. } => assert_eq!(version, PROTOCOL_VERSION),
        other => panic!("expected Hello, got {other:?}"),
    }
    send(&Request::Hello {
        version: PROTOCOL_VERSION,
    });
    send(&Request::SetInterval { ms: 250 });

    // Two samples: the second one has CPU data.
    let mut samples = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while samples < 2 {
        assert!(Instant::now() < deadline, "no samples");
        if let Event::Sample(s) = recv() {
            samples += 1;
            assert!(s.system.mem_total > 0);
            if samples == 2 {
                assert!(s.system.cpu_percent.is_some());
            }
        }
    }

    // A stale key is never signalled.
    send(&Request::Signal {
        id: 7,
        targets: vec![ProcessKey {
            pid: std::process::id(),
            start_time: u64::MAX,
        }],
        signal: SignalKind::Kill,
    });
    send(&Request::ListAutostart);
    let mut got_signal = false;
    let mut got_autostart = false;
    while !(got_signal && got_autostart) {
        match recv() {
            Event::SignalResult { id, results } => {
                assert_eq!(id, 7);
                assert_eq!(results[0].1, SignalOutcome::Gone);
                got_signal = true;
            }
            Event::Autostart(_) => got_autostart = true,
            _ => {}
        }
    }

    // Closing stdin makes the collector exit.
    drop(send);
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "collector did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }
}
