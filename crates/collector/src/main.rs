//! `mimamori-collector` binary.
//!
//! * `--once`: print one human-readable sample (a developer smoke test).
//! * `--stdio`: IPC mode used by the UI (milestone M1; not implemented yet).

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use mimamori_collector::parse::{self, AppIdentity};
use mimamori_collector::source::ProcFs;
use mimamori_core::metrics::system_cpu_percent;
use mimamori_core::protocol::PROTOCOL_VERSION;

fn main() -> ExitCode {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--once") => match once(&ProcFs::live()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("mimamori-collector: {e}");
                ExitCode::FAILURE
            }
        },
        Some("--version") => {
            println!(
                "mimamori-collector {} (protocol {PROTOCOL_VERSION})",
                env!("CARGO_PKG_VERSION")
            );
            ExitCode::SUCCESS
        }
        Some("--stdio") => {
            eprintln!("mimamori-collector: --stdio IPC mode is not implemented yet (milestone M1)");
            ExitCode::from(2)
        }
        _ => {
            eprintln!("usage: mimamori-collector --once | --stdio | --version");
            ExitCode::from(2)
        }
    }
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn once(fs: &ProcFs) -> Result<(), Box<dyn std::error::Error>> {
    let a = parse::proc_stat(&fs.read("stat")?)?;
    thread::sleep(Duration::from_millis(500));
    let b = parse::proc_stat(&fs.read("stat")?)?;
    match system_cpu_percent(&a.total, &b.total) {
        Some(cpu) => println!("CPU      {cpu:5.1}%  ({} logical CPUs)", b.per_cpu.len()),
        None => println!("CPU      —"),
    }

    let m = parse::meminfo(&fs.read("meminfo")?)?;
    println!(
        "Memory   {:.1} / {:.1} GiB in use",
        m.used_bytes() as f64 / GIB,
        (m.mem_total_kib * 1024) as f64 / GIB
    );
    println!("Swap     {:.1} GiB used", m.swap_used_bytes() as f64 / GIB);

    for res in ["cpu", "memory", "io"] {
        match fs
            .read(&format!("pressure/{res}"))
            .map(|t| parse::pressure(&t))
        {
            Ok(Ok(p)) => println!(
                "Pressure {res:<6} some {:5.2}%  full {}",
                p.some.avg10,
                p.full
                    .map_or_else(|| "—".to_owned(), |f| format!("{:5.2}%", f.avg10))
            ),
            _ => println!("Pressure {res:<6} — (PSI unavailable)"),
        }
    }

    // Processes vanish between listing and reading; skip those silently (NFR-010).
    let mut buf = String::new();
    let mut count = 0usize;
    let mut kernel = 0usize;
    let mut apps: BTreeMap<String, usize> = BTreeMap::new();
    for pid in fs.pids()? {
        if fs.read_into(&format!("{pid}/stat"), &mut buf).is_err() {
            continue;
        }
        let Ok(st) = parse::pid_stat(&buf) else {
            continue;
        };
        count += 1;
        if st.is_kernel_thread() {
            kernel += 1;
            continue;
        }
        if fs.read_into(&format!("{pid}/cgroup"), &mut buf).is_ok()
            && let Some(id) = parse::cgroup_v2_path(&buf).and_then(parse::app_identity)
        {
            let name = match id {
                AppIdentity::Desktop { app_id, .. } => app_id,
                AppIdentity::Snap { snap } => format!("snap:{snap}"),
            };
            *apps.entry(name).or_default() += 1;
        }
    }
    println!("Processes {count} ({kernel} kernel threads)");
    println!("Apps ({}):", apps.len());
    for (app, n) in &apps {
        println!("  {app:<50} {n:>4} process(es)");
    }
    Ok(())
}
