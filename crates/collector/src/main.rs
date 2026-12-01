//! `mimamori-collector` binary.
//!
//! * `--once`: print one human-readable sample (a developer smoke test).
//! * `--stdio`: IPC mode used by the UI (`server.rs`).

use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use mimamori_collector::sampler::Sampler;
use mimamori_core::protocol::PROTOCOL_VERSION;

fn main() -> ExitCode {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--once") => {
            once();
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!(
                "mimamori-collector {} (protocol {PROTOCOL_VERSION})",
                env!("CARGO_PKG_VERSION")
            );
            ExitCode::SUCCESS
        }
        Some("--stdio") => match mimamori_collector::server::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("mimamori-collector: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: mimamori-collector --once | --stdio | --version");
            ExitCode::from(2)
        }
    }
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const MIB: f64 = 1024.0 * 1024.0;

fn once() {
    let mut sampler = Sampler::new(vec![std::process::id()]);
    sampler.sample(500);
    thread::sleep(Duration::from_millis(500));
    let s = sampler.sample(500);
    let sys = &s.system;
    let cpus = f32::from(u16::try_from(sys.logical_cpus).unwrap_or(1));
    match sys.cpu_percent {
        Some(c) => println!("CPU       {c:5.1}%  ({} logical CPUs)", sys.logical_cpus),
        None => println!("CPU       —"),
    }
    println!(
        "Memory    {:.1} / {:.1} GiB in use",
        sys.mem_used as f64 / GIB,
        sys.mem_total as f64 / GIB
    );
    println!("Swap      {:.1} GiB used", sys.swap_used as f64 / GIB);
    for (name, p) in [
        ("cpu", sys.pressure_cpu),
        ("memory", sys.pressure_memory),
        ("io", sys.pressure_io),
    ] {
        match p {
            Some(p) => println!(
                "Pressure  {name:<6} some {:5.2}%  full {}",
                p.some_avg10,
                p.full_avg10
                    .map_or_else(|| "—".to_owned(), |f| format!("{f:5.2}%"))
            ),
            None => println!("Pressure  {name:<6} — (PSI unavailable)"),
        }
    }
    println!(
        "Processes {} (+{} kernel threads)",
        sys.process_count, sys.kernel_threads
    );
    let mut apps: Vec<_> = s.apps.iter().collect();
    apps.sort_by(|a, b| b.displayable.cmp(&a.displayable).then(a.name.cmp(&b.name)));
    println!("Apps ({}):", apps.len());
    for a in apps {
        println!(
            "  {:<12} {:<36} {:>3} proc  CPU {:5.1}%  Mem {:7.1} MiB  {:?}",
            if a.displayable { "app" } else { "background" },
            a.name,
            a.members.len(),
            a.cpu_core_percent / cpus,
            a.mem_bytes as f64 / MIB,
            a.status
        );
    }
    if s.findings.is_empty() {
        println!("Diagnosis: no slowdown detected");
    } else {
        for f in &s.findings {
            println!("Diagnosis: {:?} ({:?})", f.kind, f.severity);
        }
    }
}
