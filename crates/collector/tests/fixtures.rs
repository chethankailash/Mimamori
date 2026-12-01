//! Parses recorded `/proc` snapshots from `tests/fixtures/proc` through the same `ProcFs` path
//! the live collector uses.

use std::path::PathBuf;

use mimamori_collector::parse::{self, AppIdentity};
use mimamori_collector::source::ProcFs;
use mimamori_core::process::ProcessState;

fn fixture() -> ProcFs {
    ProcFs::at(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/proc"))
}

#[test]
fn stat_fixture() {
    let s = parse::proc_stat(&fixture().read("stat").unwrap()).unwrap();
    assert_eq!(s.per_cpu.len(), 4);
    assert_eq!(s.total.user, 10_132_153);
    assert_eq!(s.total.steal, 0);
    assert_eq!(s.procs_running, Some(3));
    assert_eq!(s.procs_blocked, Some(1));
}

#[test]
fn meminfo_fixture() {
    let m = parse::meminfo(&fixture().read("meminfo").unwrap()).unwrap();
    assert_eq!(m.mem_total_kib, 16_303_420);
    assert_eq!(m.used_bytes(), (16_303_420 - 9_412_644) * 1024);
    assert_eq!(m.swap_used_bytes(), (4_194_300 - 4_001_020) * 1024);
}

#[test]
fn pressure_fixtures() {
    let fs = fixture();
    let mem = parse::pressure(&fs.read("pressure/memory").unwrap()).unwrap();
    assert!((mem.some.avg10 - 12.5).abs() < 1e-9);
    assert!((mem.full.unwrap().avg10 - 6.1).abs() < 1e-9);
    for r in ["cpu", "io"] {
        parse::pressure(&fs.read(&format!("pressure/{r}")).unwrap()).unwrap();
    }
}

#[test]
fn pid_listing_and_process_fixtures() {
    let fs = fixture();
    assert_eq!(fs.pids().unwrap(), vec![1, 1234]);

    let init = parse::pid_stat(&fs.read("1/stat").unwrap()).unwrap();
    assert_eq!((init.pid, init.comm.as_str()), (1, "systemd"));
    assert_eq!(
        parse::app_identity(parse::cgroup_v2_path(&fs.read("1/cgroup").unwrap()).unwrap()),
        None
    );

    let web = parse::pid_stat(&fs.read("1234/stat").unwrap()).unwrap();
    assert_eq!(web.comm, "Web Content");
    assert_eq!(web.state, ProcessState::Sleeping);
    assert_eq!(
        (web.ppid, web.num_threads, web.start_time),
        (1200, 28, 5_512_345)
    );
    let cg = fs.read("1234/cgroup").unwrap();
    assert_eq!(
        parse::app_identity(parse::cgroup_v2_path(&cg).unwrap()),
        Some(AppIdentity::Desktop {
            app_id: "firefox_firefox".into(),
            launcher: Some("gnome".into()),
        })
    );
}
