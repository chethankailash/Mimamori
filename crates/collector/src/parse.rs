//! Pure parsers for kernel text interfaces. None of them touch the filesystem.

use std::fmt;

use mimamori_core::metrics::{CpuTimes, MemInfo, Pressure, PressureLine};
use mimamori_core::process::ProcessState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub what: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed {}", self.what)
    }
}

impl std::error::Error for ParseError {}

fn err(what: &'static str) -> ParseError {
    ParseError { what }
}

/// Result of parsing `/proc/stat`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcStat {
    pub total: CpuTimes,
    pub per_cpu: Vec<CpuTimes>,
    pub procs_running: Option<u64>,
    pub procs_blocked: Option<u64>,
    /// Boot time, Unix seconds.
    pub btime: Option<u64>,
}

fn parse_cpu_fields(rest: &str) -> Result<CpuTimes, ParseError> {
    let mut it = rest.split_ascii_whitespace().map(str::parse::<u64>);
    let mut next = || it.next().and_then(Result::ok);
    let user = next().ok_or(err("cpu line"))?;
    let nice = next().ok_or(err("cpu line"))?;
    let system = next().ok_or(err("cpu line"))?;
    let idle = next().ok_or(err("cpu line"))?;
    // These fields were added in later kernels; treat missing as 0.
    Ok(CpuTimes {
        user,
        nice,
        system,
        idle,
        iowait: next().unwrap_or(0),
        irq: next().unwrap_or(0),
        softirq: next().unwrap_or(0),
        steal: next().unwrap_or(0),
    })
}

/// Parses `/proc/stat`.
pub fn proc_stat(text: &str) -> Result<ProcStat, ParseError> {
    let mut out = ProcStat::default();
    let mut saw_total = false;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        match key {
            "cpu" => {
                out.total = parse_cpu_fields(rest)?;
                saw_total = true;
            }
            k if k.starts_with("cpu") => out.per_cpu.push(parse_cpu_fields(rest)?),
            "procs_running" => out.procs_running = rest.trim().parse().ok(),
            "procs_blocked" => out.procs_blocked = rest.trim().parse().ok(),
            "btime" => out.btime = rest.trim().parse().ok(),
            _ => {}
        }
    }
    if saw_total {
        Ok(out)
    } else {
        Err(err("/proc/stat"))
    }
}

/// Parses `/proc/meminfo`.
pub fn meminfo(text: &str) -> Result<MemInfo, ParseError> {
    let mut m = MemInfo::default();
    let (mut total, mut avail) = (false, false);
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(v) = rest
            .split_ascii_whitespace()
            .next()
            .and_then(|v| v.parse().ok())
        else {
            continue;
        };
        match key {
            "MemTotal" => {
                m.mem_total_kib = v;
                total = true;
            }
            "MemAvailable" => {
                m.mem_available_kib = v;
                avail = true;
            }
            "SwapTotal" => m.swap_total_kib = v,
            "SwapFree" => m.swap_free_kib = v,
            _ => {}
        }
    }
    if total && avail {
        Ok(m)
    } else {
        Err(err("/proc/meminfo"))
    }
}

fn pressure_line(rest: &str) -> Result<PressureLine, ParseError> {
    let mut p = PressureLine::default();
    for kv in rest.split_ascii_whitespace() {
        let (k, v) = kv.split_once('=').ok_or(err("pressure field"))?;
        match k {
            "avg10" => p.avg10 = v.parse().map_err(|_| err("pressure avg10"))?,
            "avg60" => p.avg60 = v.parse().map_err(|_| err("pressure avg60"))?,
            "avg300" => p.avg300 = v.parse().map_err(|_| err("pressure avg300"))?,
            "total" => p.total_us = v.parse().map_err(|_| err("pressure total"))?,
            _ => {}
        }
    }
    Ok(p)
}

/// Parses `/proc/pressure/{cpu,memory,io}`.
pub fn pressure(text: &str) -> Result<Pressure, ParseError> {
    let mut some = None;
    let mut full = None;
    for line in text.lines() {
        match line.split_once(' ') {
            Some(("some", rest)) => some = Some(pressure_line(rest)?),
            Some(("full", rest)) => full = Some(pressure_line(rest)?),
            _ => {}
        }
    }
    Ok(Pressure {
        some: some.ok_or(err("pressure 'some' line"))?,
        full,
    })
}

/// The fields of `/proc/[pid]/stat` that Mimamori uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PidStat {
    pub pid: u32,
    pub comm: String,
    pub state: ProcessState,
    pub ppid: u32,
    pub session: u32,
    pub utime: u64,
    pub stime: u64,
    pub nice: i32,
    pub num_threads: u64,
    /// Clock ticks since boot. Together with `pid` this forms a `ProcessKey`.
    pub start_time: u64,
    pub rss_pages: u64,
}

impl PidStat {
    /// Kernel threads are children of `kthreadd` (PID 2), or are PID 2 itself.
    pub fn is_kernel_thread(&self) -> bool {
        self.pid == 2 || self.ppid == 2
    }
}

/// Parses `/proc/[pid]/stat`. `comm` may contain spaces and parentheses, so it is delimited by
/// the first `(` and the **last** `)`.
pub fn pid_stat(text: &str) -> Result<PidStat, ParseError> {
    let open = text.find('(').ok_or(err("pid stat comm"))?;
    let close = text.rfind(')').ok_or(err("pid stat comm"))?;
    if close < open {
        return Err(err("pid stat comm"));
    }
    let pid = text[..open]
        .trim()
        .parse()
        .map_err(|_| err("pid stat pid"))?;
    let comm = text[open + 1..close].to_owned();
    // Fields after comm, starting with field 3 (state) at index 0.
    let f: Vec<&str> = text[close + 1..].split_ascii_whitespace().collect();
    let get = |i: usize, what| -> Result<u64, ParseError> {
        f.get(i).and_then(|v| v.parse().ok()).ok_or(err(what))
    };
    let state_char = f
        .first()
        .and_then(|s| s.chars().next())
        .ok_or(err("pid stat state"))?;
    Ok(PidStat {
        pid,
        comm,
        state: ProcessState::from_code(state_char),
        ppid: u32::try_from(get(1, "pid stat ppid")?).map_err(|_| err("pid stat ppid"))?,
        session: f
            .get(3)
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0),
        utime: get(11, "pid stat utime")?,
        stime: get(12, "pid stat stime")?,
        nice: f
            .get(16)
            .and_then(|v| v.parse().ok())
            .ok_or(err("pid stat nice"))?,
        num_threads: get(17, "pid stat num_threads")?,
        start_time: get(19, "pid stat starttime")?,
        rss_pages: get(21, "pid stat rss")?,
    })
}

/// Where a process belongs, derived from its cgroup v2 path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppIdentity {
    /// A desktop app launched as a systemd unit (`app-*.scope` or `app-*.service`). `app_id` is
    /// the unescaped desktop-file ID, for example `org.gnome.Terminal`.
    Desktop {
        app_id: String,
        launcher: Option<String>,
    },
    /// A Snap app, for example `snap.firefox.firefox-<uuid>.scope` → `firefox`.
    Snap { snap: String },
}

/// Returns the cgroup v2 path (from the `0::` line) of `/proc/[pid]/cgroup`.
pub fn cgroup_v2_path(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.strip_prefix("0::"))
}

/// Undoes systemd unit-name escaping (`\x2d` → `-`).
fn hex_val(c: u8) -> Option<u8> {
    char::from(c)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

fn systemd_unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // Work on bytes, not `&str` slices: input comes from process data and may put a
        // multi-byte character right after `\x`, which would panic on a str slice.
        if bytes[i] == b'\\'
            && bytes.get(i + 1) == Some(&b'x')
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 2).and_then(|&c| hex_val(c)),
                bytes.get(i + 3).and_then(|&c| hex_val(c)),
            )
        {
            out.push(hi << 4 | lo);
            i += 4;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Derives the app identity from a cgroup v2 path, following systemd's desktop-environment
/// naming convention:
///
/// * `app[-<launcher>]-<ApplicationID>-<RANDOM>.scope`
/// * `app[-<launcher>]-<ApplicationID>[@<RANDOM>].service`
///
/// Dashes inside `<ApplicationID>` are escaped as `\x2d`, so any unescaped dash that is left
/// separates the launcher from the ID.
pub fn app_identity(cgroup_path: &str) -> Option<AppIdentity> {
    app_unit(cgroup_path).map(|(_, id)| id)
}

/// Like [`app_identity`], but also returns the cgroup path of the app's unit (the prefix of
/// `cgroup_path` up to and including the app component), for reading cgroup memory.
pub fn app_unit(cgroup_path: &str) -> Option<(&str, AppIdentity)> {
    // The innermost app unit wins (apps can be nested under other units).
    for comp in cgroup_path.rsplit('/') {
        // `comp` is a subslice of `cgroup_path`, so its end offset is well defined.
        let end = comp.as_ptr() as usize - cgroup_path.as_ptr() as usize + comp.len();
        let unit_path = &cgroup_path[..end];
        // Snap *apps* run in `snap.<name>.<app>-<uuid>.scope`; `snap.*.service` units are
        // daemons (for example `snap.docker.dockerd.service`) and stay background processes.
        if let Some(rest) = comp.strip_prefix("snap.") {
            #[allow(clippy::case_sensitive_file_extension_comparisons)]
            // unit suffixes are case-sensitive
            if !comp.ends_with(".scope") {
                continue;
            }
            let snap = rest.split('.').next().filter(|s| !s.is_empty())?;
            return Some((
                unit_path,
                AppIdentity::Snap {
                    snap: snap.to_owned(),
                },
            ));
        }
        let Some(rest) = comp.strip_prefix("app-") else {
            continue;
        };
        let core = if let Some(r) = rest.strip_suffix(".scope") {
            // Drop the trailing "-<RANDOM>" if there is one.
            r.rsplit_once('-').map_or(r, |(head, _)| head)
        } else if let Some(r) = rest.strip_suffix(".service") {
            r.split_once('@').map_or(r, |(head, _)| head)
        } else {
            continue; // e.g. app.slice — not an app unit
        };
        let (launcher, raw_id) = match core.split_once('-') {
            Some((l, id)) => (Some(l.to_owned()), id),
            None => (None, core),
        };
        if raw_id.is_empty() {
            return None;
        }
        return Some((
            unit_path,
            AppIdentity::Desktop {
                app_id: systemd_unescape(raw_id),
                launcher,
            },
        ));
    }
    None
}

/// `/proc/[pid]/statm`: `(resident_pages, shared_pages)`.
pub fn statm(text: &str) -> Result<(u64, u64), ParseError> {
    let mut it = text.split_ascii_whitespace().skip(1).map(str::parse::<u64>);
    let resident = it.next().and_then(Result::ok).ok_or(err("statm"))?;
    let shared = it.next().and_then(Result::ok).ok_or(err("statm"))?;
    Ok((resident, shared))
}

/// Real UID from `/proc/[pid]/status`.
pub fn status_uid(text: &str) -> Option<u32> {
    text.lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_ascii_whitespace().next())
        .and_then(|v| v.parse().ok())
}

/// `/proc/[pid]/io`: `(read_bytes, write_bytes)` (storage I/O, not page-cache hits).
pub fn pid_io(text: &str) -> Result<(u64, u64), ParseError> {
    let mut read = None;
    let mut write = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("read_bytes:") {
            read = v.trim().parse().ok();
        } else if let Some(v) = line.strip_prefix("write_bytes:") {
            write = v.trim().parse().ok();
        }
    }
    Ok((
        read.ok_or(err("io read_bytes"))?,
        write.ok_or(err("io write_bytes"))?,
    ))
}

/// Sum of `(sectors_read, sectors_written)` in `/proc/diskstats` over devices accepted by
/// `is_disk`. Sectors are always 512 bytes in this file.
pub fn diskstats(text: &str, is_disk: impl Fn(&str) -> bool) -> (u64, u64) {
    let mut read = 0u64;
    let mut written = 0u64;
    for line in text.lines() {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        if f.len() < 10 || !is_disk(f[2]) {
            continue;
        }
        read = read.saturating_add(f[5].parse().unwrap_or(0));
        written = written.saturating_add(f[9].parse().unwrap_or(0));
    }
    (read, written)
}

/// Sum of `(rx_bytes, tx_bytes)` in `/proc/net/dev`, excluding loopback.
pub fn net_dev(text: &str) -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let f: Vec<&str> = rest.split_ascii_whitespace().collect();
        if f.len() >= 9 {
            rx = rx.saturating_add(f[0].parse().unwrap_or(0));
            tx = tx.saturating_add(f[8].parse().unwrap_or(0));
        }
    }
    (rx, tx)
}

/// `pswpin` (pages swapped in since boot) from `/proc/vmstat`.
pub fn vmstat_pswpin(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix("pswpin "))
        .and_then(|v| v.trim().parse().ok())
}

/// File-backed (page cache) bytes in a cgroup v2 `memory.stat`, which MD-06 excludes.
pub fn cgroup_file_bytes(text: &str) -> u64 {
    text.lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(k, _)| *k == "active_file" || *k == "inactive_file")
        .filter_map(|(_, v)| v.trim().parse::<u64>().ok())
        .sum()
}

/// `Pss:` from `/proc/[pid]/smaps_rollup`, in bytes.
pub fn smaps_rollup_pss(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix("Pss:"))
        .and_then(|rest| rest.split_ascii_whitespace().next())
        .and_then(|v| v.parse::<u64>().ok())
        .map(|kib| kib * 1024)
}

/// `/proc/[pid]/cmdline`: NUL-separated arguments joined with spaces.
pub fn cmdline(raw: &[u8]) -> String {
    let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
    String::from_utf8_lossy(trimmed).replace('\0', " ")
}

/// A friendlier process name than the 15-byte `comm`: the basename of `argv[0]` when `comm`
/// is a prefix of it (so truncated names are completed), otherwise `comm`.
pub fn display_name(comm: &str, cmdline: &str) -> String {
    let argv0 = cmdline.split(' ').next().unwrap_or("");
    let base = argv0.rsplit('/').next().unwrap_or(argv0);
    if !base.is_empty() && base.len() > comm.len() && base.starts_with(comm) {
        base.to_owned()
    } else {
        comm.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_stat_with_tricky_comm() {
        let s = "4242 (a) b (c)) R 1 4242 4242 0 -1 4194560 100 0 0 0 \
                 150 50 0 0 20 0 3 0 987654 1000000 256 18446744073709551615";
        let p = pid_stat(s).unwrap();
        assert_eq!(p.pid, 4242);
        assert_eq!(p.comm, "a) b (c)");
        assert_eq!(p.state, ProcessState::Running);
        assert_eq!((p.ppid, p.utime, p.stime), (1, 150, 50));
        assert_eq!(
            (p.num_threads, p.start_time, p.rss_pages),
            (3, 987_654, 256)
        );
    }

    #[test]
    fn pid_stat_truncated_is_error() {
        assert!(pid_stat("12 (x) S 1 2 3").is_err());
        assert!(pid_stat("garbage").is_err());
    }

    #[test]
    fn app_identity_gnome_scope() {
        let p = "/user.slice/user-1000.slice/user@1000.service/app.slice/\
                 app-gnome-org.gnome.Terminal-4521.scope";
        assert_eq!(
            app_identity(p),
            Some(AppIdentity::Desktop {
                app_id: "org.gnome.Terminal".into(),
                launcher: Some("gnome".into())
            })
        );
    }

    #[test]
    fn app_identity_escaped_dash_and_service() {
        let p = "/user.slice/user-1000.slice/user@1000.service/app.slice/\
                 app-gnome-google\\x2dchrome@3f2a.service";
        assert_eq!(
            app_identity(p),
            Some(AppIdentity::Desktop {
                app_id: "google-chrome".into(),
                launcher: Some("gnome".into())
            })
        );
    }

    #[test]
    fn unescape_is_panic_free_on_odd_input() {
        assert_eq!(systemd_unescape("a\\x2db"), "a-b");
        assert_eq!(systemd_unescape("a\\x2"), "a\\x2");
        assert_eq!(systemd_unescape("a\\xzz"), "a\\xzz");
        // A multi-byte char right after `\x` used to panic on a str slice.
        assert_eq!(systemd_unescape("a\\xé1"), "a\\xé1");
        assert_eq!(systemd_unescape("\\x"), "\\x");
    }

    #[test]
    fn app_identity_flatpak_and_snap() {
        let f = "/user.slice/user-1000.slice/user@1000.service/app.slice/\
                 app-flatpak-org.mozilla.firefox-98765.scope";
        assert_eq!(
            app_identity(f),
            Some(AppIdentity::Desktop {
                app_id: "org.mozilla.firefox".into(),
                launcher: Some("flatpak".into())
            })
        );
        let s = "/user.slice/user-1000.slice/user@1000.service/app.slice/\
                 snap.firefox.firefox-0a1b2c.scope";
        assert_eq!(
            app_identity(s),
            Some(AppIdentity::Snap {
                snap: "firefox".into()
            })
        );
    }

    #[test]
    fn app_identity_non_app() {
        assert_eq!(app_identity("/init.scope"), None);
        assert_eq!(
            app_identity("/user.slice/user-1000.slice/user@1000.service/app.slice"),
            None
        );
        assert_eq!(app_identity("/system.slice/cron.service"), None);
    }

    #[test]
    fn snap_services_are_not_apps() {
        assert_eq!(
            app_identity("/system.slice/snap.docker.dockerd.service"),
            None
        );
    }

    #[test]
    fn app_unit_path_prefix() {
        let p = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-x-1.scope/sub";
        let (unit, _) = app_unit(p).unwrap();
        assert!(unit.ends_with("/app-gnome-x-1.scope"));
    }

    #[test]
    fn small_parsers() {
        assert_eq!(statm("1000 250 100 1 0 300 0\n").unwrap(), (250, 100));
        assert_eq!(
            status_uid("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"),
            Some(1000)
        );
        let io = "rchar: 5\nwchar: 6\nsyscr: 1\nsyscw: 1\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n";
        assert_eq!(pid_io(io).unwrap(), (4096, 8192));
        let ds = " 259       0 nvme0n1 1 0 100 0 2 0 300 0 0 0 0\n   7       0 loop0 1 0 999 0 0 0 999 0 0 0 0\n";
        assert_eq!(diskstats(ds, |d| d.starts_with("nvme")), (100, 300));
        let nd = "Inter-|\n face |\n    lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\n  eth0: 200 2 0 0 0 0 0 0 300 3 0 0 0 0 0 0\n";
        assert_eq!(net_dev(nd), (200, 300));
        assert_eq!(vmstat_pswpin("pgpgin 1\npswpin 42\npswpout 3\n"), Some(42));
        assert_eq!(
            cgroup_file_bytes("anon 10\nfile 99\nactive_file 5\ninactive_file 7\n"),
            12
        );
        assert_eq!(smaps_rollup_pss("Rss: 10 kB\nPss: 8 kB\n"), Some(8192));
        assert_eq!(cmdline(b"/usr/bin/foo\0--bar\0"), "/usr/bin/foo --bar");
        assert_eq!(
            display_name("gnome-terminal-", "/usr/libexec/gnome-terminal-server"),
            "gnome-terminal-server"
        );
        assert_eq!(display_name("bash", "-bash"), "bash");
    }

    #[test]
    fn cgroup_v2_line() {
        let t = "12:cpu:/foo\n0::/user.slice/app-x-1.scope\n";
        assert_eq!(cgroup_v2_path(t), Some("/user.slice/app-x-1.scope"));
        assert_eq!(cgroup_v2_path("1:name=systemd:/\n"), None);
    }

    #[test]
    fn pressure_cpu_without_full() {
        let p = pressure("some avg10=1.50 avg60=0.75 avg300=0.10 total=123456\n").unwrap();
        assert!((p.some.avg10 - 1.5).abs() < 1e-9);
        assert_eq!(p.some.total_us, 123_456);
        assert!(p.full.is_none());
    }
}
