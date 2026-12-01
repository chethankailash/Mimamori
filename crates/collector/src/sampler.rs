//! Turns kernel interfaces into one [`Sample`] per tick.
//!
//! Per-process data that rarely changes (command line, owner, cgroup) is cached by
//! [`ProcessKey`], so a steady-state tick reads only `stat`, `statm` and `io` for each process.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mimamori_core::metrics::system_cpu_percent;
use mimamori_core::process::{ProcessKey, ProcessState};
use mimamori_core::protocol::{
    AppSample, AppStatus, PressureSnapshot, ProcessDetails, ProcessSample, Sample, SystemSample,
};

use crate::actions;
use crate::desktop::DesktopIndex;
use crate::diagnosis::{self, HistoryPoint, THRESHOLDS};
use crate::parse::{self, AppIdentity, PidStat, ProcStat};
use crate::source::ProcFs;
use crate::users::Users;

/// How long a process must stay in `D` state before its app is "not responding" (MD-11).
const NOT_RESPONDING_AFTER: Duration = Duration::from_secs(10);
/// Processes that used no CPU since the last tick have their memory and I/O re-read only once
/// every this many ticks (staggered by PID). Anything that used CPU is refreshed every tick.
const IDLE_REFRESH_TICKS: u64 = 10;
/// Kernel-thread PIDs are cached (they are skipped without reading `stat`) for this long.
const KTHREAD_CACHE: Duration = Duration::from_secs(10);
/// New processes may be moved into their app's cgroup shortly after they start, so their
/// cgroup is re-read for this long.
const CGROUP_SETTLE: Duration = Duration::from_secs(5);
const HISTORY: Duration = Duration::from_secs(120);

#[derive(Debug)]
struct ProcCache {
    cmdline: String,
    uid: u32,
    user: String,
    prev_ticks: u64,
    prev_io: Option<(u64, u64, Instant)>,
    io_unreadable: bool,
    /// `(uss_approx, rss)` in bytes from the last full refresh.
    mem: Option<(u64, u64)>,
    cgroup: Option<String>,
    first_seen: Instant,
    d_since: Option<Instant>,
}

#[derive(Debug)]
struct Prev {
    at: Instant,
    stat: ProcStat,
    disk: Option<(u64, u64)>,
    net: Option<(u64, u64)>,
    pswpin: Option<u64>,
}

#[derive(Debug, Clone)]
struct Resolved {
    key: String,
    name: String,
    icon: Option<String>,
    desktop_id: Option<String>,
    displayable: bool,
}

#[derive(Debug, Default)]
struct AppAcc {
    resolved: Option<Resolved>,
    cpu: f32,
    disk: f64,
    disk_known: bool,
    proc_mem: u64,
    /// Memory of members found by program matching rather than by cgroup (not covered by any
    /// `unit_paths` cgroup).
    outside_mem: u64,
    unit_paths: BTreeSet<String>,
    members: Vec<ProcessKey>,
    all_stopped: bool,
    leader: Option<(u64, bool)>, // (start_time, not responding)
}

#[derive(Debug)]
pub struct Sampler {
    fs: ProcFs,
    cgroup_root: PathBuf,
    clk_tck: u64,
    page_size: u64,
    started: Instant,
    prev: Option<Prev>,
    procs: HashMap<ProcessKey, ProcCache>,
    users: Users,
    desktop: DesktopIndex,
    resolved: HashMap<String, Resolved>,
    resolved_at: Instant,
    disks: (Instant, HashSet<String>),
    history: VecDeque<HistoryPoint>,
    self_pids: Vec<u32>,
    cgroup_v2: bool,
    buf: String,
    tick: u64,
    kthreads: (Instant, HashSet<u32>),
    /// Open `/proc/<pid>/stat` files, re-read with `pread` each tick: one syscall instead of
    /// open + read + close with a procfs path lookup. A cached file belongs to the process that
    /// was opened; once it exits, reads fail and the PID is looked up afresh, so PID reuse is
    /// handled.
    stat_files: HashMap<u32, std::fs::File>,
    /// Cached `statm` (kind 0) and `io` (kind 1) files, read the same way.
    extra_files: HashMap<(u32, u8), std::fs::File>,
    /// Cached system-wide files (`stat`, `meminfo`, pressure, …), re-read in place each tick.
    sys_files: HashMap<&'static str, std::fs::File>,
    sys_buf: Vec<u8>,
    fd_budget: usize,
    bytes: Vec<u8>,
    /// Accumulated time per phase (system, list, processes, apps, diagnosis), for profiling.
    pub phase_times: [Duration; 5],
    /// `/proc` kept open and re-listed with `rewind` each tick (no per-entry allocation).
    proc_dir: Option<rustix::fs::Dir>,
}

/// Raises the soft open-file limit to the hard limit and returns how many `stat` files may be
/// cached, leaving headroom for everything else.
fn stat_fd_budget() -> usize {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let lim = getrlimit(Resource::Nofile);
    let target = lim.maximum.unwrap_or(65_536).min(65_536);
    let current = if lim.current.is_some_and(|c| c < target)
        && setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(target),
                maximum: lim.maximum,
            },
        )
        .is_ok()
    {
        target
    } else {
        lim.current.unwrap_or(1024)
    };
    usize::try_from(current.saturating_sub(256)).unwrap_or(0)
}

fn physical_disks() -> HashSet<String> {
    std::fs::read_dir("/sys/block")
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| {
                    !["loop", "ram", "zram", "dm-", "sr", "fd", "md"]
                        .iter()
                        .any(|p| n.starts_with(p))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn rate(
    prev: Option<(u64, u64)>,
    cur: Option<(u64, u64)>,
    secs: f64,
    scale: f64,
) -> (Option<f64>, Option<f64>) {
    match (prev, cur) {
        (Some(p), Some(c)) if secs > 0.0 => (
            Some(c.0.saturating_sub(p.0) as f64 * scale / secs),
            Some(c.1.saturating_sub(p.1) as f64 * scale / secs),
        ),
        _ => (None, None),
    }
}

fn snapshot(p: &mimamori_core::metrics::Pressure) -> PressureSnapshot {
    #[allow(clippy::cast_possible_truncation)]
    PressureSnapshot {
        some_avg10: p.some.avg10 as f32,
        full_avg10: p.full.map(|f| f.avg10 as f32),
    }
}

impl Sampler {
    pub fn new(self_pids: Vec<u32>) -> Self {
        Self::with_roots(ProcFs::live(), PathBuf::from("/sys/fs/cgroup"), self_pids)
    }

    pub fn with_roots(fs: ProcFs, cgroup_root: PathBuf, self_pids: Vec<u32>) -> Self {
        let cgroup_v2 = cgroup_root.join("cgroup.controllers").exists();
        Self {
            fs,
            cgroup_root,
            clk_tck: rustix::param::clock_ticks_per_second().max(1),
            page_size: rustix::param::page_size() as u64,
            started: Instant::now(),
            prev: None,
            procs: HashMap::new(),
            users: Users::default(),
            desktop: DesktopIndex::new(),
            resolved: HashMap::new(),
            resolved_at: Instant::now(),
            disks: (Instant::now(), physical_disks()),
            history: VecDeque::new(),
            self_pids,
            cgroup_v2,
            buf: String::new(),
            tick: 0,
            kthreads: (Instant::now(), HashSet::new()),
            stat_files: HashMap::new(),
            extra_files: HashMap::new(),
            sys_files: HashMap::new(),
            sys_buf: Vec::with_capacity(16 * 1024),
            fd_budget: stat_fd_budget(),
            bytes: vec![0; 4096],
            phase_times: [Duration::ZERO; 5],
            proc_dir: None,
        }
    }

    pub fn fs(&self) -> &ProcFs {
        &self.fs
    }

    pub fn self_pids(&self) -> &[u32] {
        &self.self_pids
    }

    fn read(&mut self, rel: &str) -> Option<&str> {
        self.fs.read_into(rel, &mut self.buf).ok()?;
        Some(&self.buf)
    }

    /// Reads a fixed system file (relative to the procfs root) through a cached open file.
    fn read_sys(&mut self, rel: &'static str) -> Option<&str> {
        use std::os::unix::fs::FileExt;
        if !self.sys_files.contains_key(rel) {
            let f = std::fs::File::open(self.fs.root().join(rel)).ok()?;
            self.sys_files.insert(rel, f);
        }
        let f = self.sys_files.get(rel)?;
        // Files like /proc/stat can exceed one buffer: read until EOF.
        self.sys_buf.clear();
        let mut chunk = [0u8; 8192];
        loop {
            let n = f.read_at(&mut chunk, self.sys_buf.len() as u64).ok()?;
            if n == 0 {
                break;
            }
            self.sys_buf.extend_from_slice(&chunk[..n]);
        }
        std::str::from_utf8(&self.sys_buf).ok()
    }

    /// Reads `/proc/<pid>/statm` (kind 0) or `/proc/<pid>/io` (kind 1) into `self.bytes`
    /// through a cached open file. Returns the number of bytes read.
    fn read_pid_file(&mut self, pid: u32, kind: u8) -> std::io::Result<usize> {
        use std::os::unix::fs::FileExt;
        if let Some(f) = self.extra_files.get(&(pid, kind)) {
            match f.read_at(&mut self.bytes, 0) {
                Ok(n) if n > 0 && n < self.bytes.len() => return Ok(n),
                _ => {
                    self.extra_files.remove(&(pid, kind));
                }
            }
        }
        let name = if kind == 0 { "statm" } else { "io" };
        let file = std::fs::File::open(self.fs.root().join(format!("{pid}/{name}")))?;
        let n = file.read_at(&mut self.bytes, 0)?;
        if self.stat_files.len() + self.extra_files.len() < self.fd_budget {
            self.extra_files.insert((pid, kind), file);
        }
        Ok(n)
    }

    fn pid_text(&self, n: usize) -> Option<&str> {
        std::str::from_utf8(&self.bytes[..n]).ok()
    }

    /// Lists PIDs from the procfs root. Falls back to `ProcFs::pids` if the directory cannot be
    /// kept open.
    fn list_pids(&mut self) -> Vec<u32> {
        use rustix::fs::{Dir, Mode, OFlags, open};
        if self.proc_dir.is_none() {
            self.proc_dir = open(
                self.fs.root(),
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .ok()
            .and_then(|fd| Dir::new(fd).ok());
        }
        let Some(dir) = self.proc_dir.as_mut() else {
            return self.fs.pids().unwrap_or_default();
        };
        dir.rewind();
        let mut pids = Vec::with_capacity(512);
        while let Some(entry) = dir.read() {
            let Ok(entry) = entry else { break };
            let name = entry.file_name().to_bytes();
            if !name.is_empty() && name.iter().all(u8::is_ascii_digit) {
                // At most 10 digits: parse without allocating.
                let pid = name.iter().try_fold(0u32, |acc, &b| {
                    acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))
                });
                if let Some(pid) = pid {
                    pids.push(pid);
                }
            }
        }
        pids.sort_unstable();
        pids
    }

    /// Reads `/proc/<pid>/stat`, through a cached open file when possible.
    fn read_stat(&mut self, pid: u32) -> Option<PidStat> {
        use std::os::unix::fs::FileExt;
        if let Some(f) = self.stat_files.get(&pid) {
            match f.read_at(&mut self.bytes, 0) {
                // A stat line is far shorter than the buffer, so one read gets all of it.
                Ok(n) if n > 0 && n < self.bytes.len() => {
                    if let Some(st) = std::str::from_utf8(&self.bytes[..n])
                        .ok()
                        .and_then(|t| parse::pid_stat(t).ok())
                    {
                        return Some(st);
                    }
                }
                _ => {}
            }
            // The cached process exited (or the read was odd): forget it and look up afresh.
            self.stat_files.remove(&pid);
            self.extra_files.retain(|(p, _), _| *p != pid);
        }
        let file = std::fs::File::open(self.fs.root().join(format!("{pid}/stat"))).ok()?;
        let n = file.read_at(&mut self.bytes, 0).ok()?;
        let st = std::str::from_utf8(&self.bytes[..n])
            .ok()
            .and_then(|t| parse::pid_stat(t).ok())?;
        if !st.is_kernel_thread() && self.stat_files.len() < self.fd_budget {
            self.stat_files.insert(pid, file);
        }
        Some(st)
    }

    fn resolve(&mut self, ident: &AppIdentity) -> Resolved {
        if self.resolved_at.elapsed() > Duration::from_secs(60) {
            self.resolved.clear();
            self.resolved_at = Instant::now();
        }
        let cache_key = match ident {
            AppIdentity::Desktop { app_id, .. } => format!("d:{app_id}"),
            AppIdentity::Snap { snap } => format!("s:{snap}"),
        };
        if let Some(r) = self.resolved.get(&cache_key) {
            return r.clone();
        }
        let (entry, fallback_name) = match ident {
            AppIdentity::Desktop { app_id, .. } => {
                (self.desktop.get(app_id).cloned(), app_id.clone())
            }
            AppIdentity::Snap { snap } => (self.desktop.get_snap(snap).cloned(), snap.clone()),
        };
        let r = match entry {
            Some(e) => Resolved {
                key: e.merge_key(),
                name: e.name.clone(),
                icon: e.icon.clone(),
                desktop_id: Some(e.id.clone()),
                displayable: !e.no_display && !e.hidden,
            },
            None => Resolved {
                key: format!("id:{fallback_name}"),
                name: fallback_name,
                icon: None,
                desktop_id: None,
                displayable: false,
            },
        };
        self.resolved.insert(cache_key, r.clone());
        r
    }

    fn cgroup_app_mem(&self, unit_path: &str) -> Option<u64> {
        let dir = self.cgroup_root.join(unit_path.trim_start_matches('/'));
        let current: u64 = std::fs::read_to_string(dir.join("memory.current"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let file = std::fs::read_to_string(dir.join("memory.stat"))
            .map_or(0, |t| parse::cgroup_file_bytes(&t));
        Some(current.saturating_sub(file))
    }

    fn system_part(&mut self, now: Instant) -> (SystemSample, f64, Option<ProcStat>) {
        let stat = self.read_sys("stat").and_then(|t| parse::proc_stat(t).ok());
        let mem = self
            .read_sys("meminfo")
            .and_then(|t| parse::meminfo(t).ok())
            .unwrap_or_default();
        let pressure = |s: &mut Self, rel: &'static str| {
            s.read_sys(rel)
                .and_then(|t| parse::pressure(t).ok())
                .map(|p| snapshot(&p))
        };
        let pressure_cpu = pressure(self, "pressure/cpu");
        let pressure_memory = pressure(self, "pressure/memory");
        let pressure_io = pressure(self, "pressure/io");

        if self.disks.0.elapsed() > Duration::from_secs(60) {
            self.disks = (now, physical_disks());
        }
        let disks = self.disks.1.clone();
        let disk = self
            .read_sys("diskstats")
            .map(|t| parse::diskstats(t, |d| disks.contains(d)));
        let net = self.read_sys("net/dev").map(parse::net_dev);
        let pswpin = self.read_sys("vmstat").and_then(parse::vmstat_pswpin);

        let secs = self
            .prev
            .as_ref()
            .map_or(0.0, |p| now.duration_since(p.at).as_secs_f64());
        let prev = self.prev.as_ref();
        #[allow(clippy::cast_possible_truncation)]
        let cpu_percent = match (prev, &stat) {
            (Some(p), Some(s)) => system_cpu_percent(&p.stat.total, &s.total).map(|v| v as f32),
            _ => None,
        };
        #[allow(clippy::cast_possible_truncation)]
        let per_core_percent = match (prev, &stat) {
            (Some(p), Some(s)) if p.stat.per_cpu.len() == s.per_cpu.len() => p
                .stat
                .per_cpu
                .iter()
                .zip(&s.per_cpu)
                .map(|(a, b)| system_cpu_percent(a, b).unwrap_or(0.0) as f32)
                .collect(),
            _ => Vec::new(),
        };
        let (disk_read_bps, disk_write_bps) = rate(prev.and_then(|p| p.disk), disk, secs, 512.0);
        let (net_rx_bps, net_tx_bps) = rate(prev.and_then(|p| p.net), net, secs, 1.0);
        let swap_in_pps = match (prev.and_then(|p| p.pswpin), pswpin) {
            (Some(a), Some(b)) if secs > 0.0 => Some(b.saturating_sub(a) as f64 / secs),
            _ => None,
        };
        let logical_cpus = stat
            .as_ref()
            .map_or(1, |s| u32::try_from(s.per_cpu.len()).unwrap_or(1).max(1));

        if let Some(s) = &stat {
            self.prev = Some(Prev {
                at: now,
                stat: s.clone(),
                disk,
                net,
                pswpin,
            });
        }

        let sys = SystemSample {
            logical_cpus,
            cpu_percent,
            per_core_percent,
            mem_total: mem.mem_total_kib * 1024,
            mem_used: mem.used_bytes(),
            mem_available: mem.mem_available_kib * 1024,
            swap_total: mem.swap_total_kib * 1024,
            swap_used: mem.swap_used_bytes(),
            pressure_cpu,
            pressure_memory,
            pressure_io,
            disk_read_bps,
            disk_write_bps,
            net_rx_bps,
            net_tx_bps,
            swap_in_pps,
            process_count: 0,
            kernel_threads: 0,
            cgroup_v2: self.cgroup_v2,
        };
        (sys, secs, stat)
    }

    /// Takes one sample. The first call has no CPU or rate data (there is no previous tick).
    pub fn sample(&mut self, interval_ms: u32) -> Sample {
        let now = Instant::now();
        self.tick += 1;
        if self.kthreads.0.elapsed() > KTHREAD_CACHE {
            self.kthreads = (now, HashSet::new());
        }
        let (mut system, secs, _) = self.system_part(now);
        let t_sys = Instant::now();
        self.phase_times[0] += t_sys - now;

        let pids = self.list_pids();
        let t_list = Instant::now();
        self.phase_times[1] += t_list - t_sys;
        let mut seen: HashSet<ProcessKey> = HashSet::with_capacity(pids.len());
        let mut processes: Vec<ProcessSample> = Vec::with_capacity(pids.len());
        let mut idents: Vec<Option<(String, AppIdentity)>> = Vec::with_capacity(pids.len());
        let mut kernel_threads = 0u32;

        for pid in pids {
            if self.kthreads.1.contains(&pid) {
                kernel_threads += 1;
                continue;
            }
            // Processes may exit at any point below; every failed read just skips them.
            let Some(st) = self.read_stat(pid) else {
                continue;
            };
            if st.is_kernel_thread() {
                kernel_threads += 1;
                self.kthreads.1.insert(pid);
                continue;
            }
            let key = ProcessKey {
                pid,
                start_time: st.start_time,
            };
            seen.insert(key);
            let Some(p) = self.process(&st, key, now, secs) else {
                continue;
            };
            let cgroup = self.procs.get(&key).and_then(|c| c.cgroup.clone());
            idents.push(
                cgroup
                    .as_deref()
                    .and_then(|cg| parse::app_unit(cg).map(|(unit, id)| (unit.to_owned(), id))),
            );
            processes.push(p);
        }
        self.procs.retain(|k, _| seen.contains(k));
        let alive: HashSet<u32> = seen.iter().map(|k| k.pid).collect();
        self.stat_files.retain(|pid, _| alive.contains(pid));
        self.extra_files.retain(|(pid, _), _| alive.contains(pid));

        let t_procs = Instant::now();
        self.phase_times[2] += t_procs - t_list;
        self.match_outside_scopes(&processes, &mut idents);
        let apps = self.group_apps(&mut processes, &idents, now);
        let t_apps = Instant::now();
        self.phase_times[3] += t_apps - t_procs;

        system.process_count = u32::try_from(processes.len()).unwrap_or(u32::MAX);
        system.kernel_threads = kernel_threads;

        let t = now.duration_since(self.started).as_secs_f64();
        #[allow(clippy::cast_possible_truncation)]
        let mem_available_percent = if system.mem_total > 0 {
            (system.mem_available as f64 / system.mem_total as f64 * 100.0) as f32
        } else {
            100.0
        };
        self.history.push_back(HistoryPoint {
            t,
            cpu_percent: system.cpu_percent,
            mem_available_percent,
            psi_cpu_some: system.pressure_cpu.map(|p| p.some_avg10),
            psi_mem_some: system.pressure_memory.map(|p| p.some_avg10),
            psi_mem_full: system.pressure_memory.and_then(|p| p.full_avg10),
            psi_io_full: system.pressure_io.and_then(|p| p.full_avg10),
            swap_in_pps: system.swap_in_pps,
        });
        while self
            .history
            .front()
            .is_some_and(|p| t - p.t > HISTORY.as_secs_f64())
        {
            self.history.pop_front();
        }
        let history: Vec<HistoryPoint> = self.history.iter().copied().collect();
        let findings = diagnosis::diagnose(&history, &apps, &processes, &THRESHOLDS);
        self.phase_times[4] += t_apps.elapsed();

        Sample {
            elapsed_ms: u64::try_from(now.duration_since(self.started).as_millis())
                .unwrap_or(u64::MAX),
            interval_ms,
            system,
            processes,
            apps,
            findings,
        }
    }

    fn process(
        &mut self,
        st: &PidStat,
        key: ProcessKey,
        now: Instant,
        secs: f64,
    ) -> Option<ProcessSample> {
        let pid = key.pid;
        if !self.procs.contains_key(&key) {
            let uid = self
                .read(&format!("{pid}/status"))
                .and_then(parse::status_uid)?;
            let raw =
                std::fs::read(self.fs.root().join(format!("{pid}/cmdline"))).unwrap_or_default();
            let cmdline = parse::cmdline(&raw);
            let user = self.users.name(uid);
            self.procs.insert(
                key,
                ProcCache {
                    cmdline,
                    uid,
                    user,
                    prev_ticks: st.utime + st.stime,
                    prev_io: None,
                    io_unreadable: false,
                    mem: None,
                    cgroup: None,
                    first_seen: now,
                    d_since: None,
                },
            );
        }

        // cgroup: read once, and keep re-reading while the process is young.
        let needs_cgroup = self
            .procs
            .get(&key)
            .is_some_and(|c| c.cgroup.is_none() || c.first_seen.elapsed() < CGROUP_SETTLE);
        let cgroup = if needs_cgroup {
            self.read(&format!("{pid}/cgroup"))
                .and_then(parse::cgroup_v2_path)
                .map(str::to_owned)
        } else {
            None
        };
        let ticks = st.utime + st.stime;
        let full = self.procs.get(&key).is_none_or(|c| {
            c.mem.is_none()
                || c.prev_ticks != ticks
                || st.state == ProcessState::DiskSleep
                || (self.tick + u64::from(pid)).is_multiple_of(IDLE_REFRESH_TICKS)
        });
        let statm = if full {
            self.read_pid_file(pid, 0)
                .ok()
                .and_then(|n| self.pid_text(n).and_then(|t| parse::statm(t).ok()))
        } else {
            None
        };
        let io_unreadable = self.procs.get(&key).is_some_and(|c| c.io_unreadable);
        let io = if io_unreadable || !full {
            None
        } else if let Ok(n) = self.read_pid_file(pid, 1) {
            self.pid_text(n).and_then(|t| parse::pid_io(t).ok())
        } else {
            if let Some(c) = self.procs.get_mut(&key) {
                c.io_unreadable = true;
            }
            None
        };
        let protection = actions::protection(st, &self.self_pids);
        let clk_tck = self.clk_tck as f64;
        let page = self.page_size;

        let c = self.procs.get_mut(&key)?;
        if let Some(cg) = cgroup {
            c.cgroup = Some(cg);
        }
        #[allow(clippy::cast_possible_truncation)]
        let cpu_core_percent = if secs > 0.0 {
            (ticks.saturating_sub(c.prev_ticks) as f64 / (secs * clk_tck) * 100.0) as f32
        } else {
            0.0
        };
        c.prev_ticks = ticks;
        // I/O may have been read several ticks ago, so divide by the real elapsed time.
        let disk_bps = match (c.prev_io, io) {
            (Some((r0, w0, at)), Some((r1, w1))) => {
                let dt = now.duration_since(at).as_secs_f64();
                Some(if dt > 0.0 {
                    (r1.saturating_sub(r0) + w1.saturating_sub(w0)) as f64 / dt
                } else {
                    0.0
                })
            }
            (None, Some(_)) => Some(0.0),
            // Skipped this tick (idle): no CPU used, so report no I/O if it is readable.
            (Some(_), None) if !c.io_unreadable => Some(0.0),
            _ => None,
        };
        if let Some((r, w)) = io {
            c.prev_io = Some((r, w, now));
        }
        c.d_since = match (st.state, c.d_since) {
            (ProcessState::DiskSleep, Some(t)) => Some(t),
            (ProcessState::DiskSleep, None) => Some(now),
            _ => None,
        };
        if let Some((resident, shared)) = statm {
            c.mem = Some((resident.saturating_sub(shared) * page, resident * page));
        }
        let (mem_bytes, rss_bytes) = c.mem.unwrap_or((0, 0));

        Some(ProcessSample {
            key,
            ppid: st.ppid,
            name: parse::display_name(&st.comm, &c.cmdline),
            cmdline: c.cmdline.clone(),
            uid: c.uid,
            user: c.user.clone(),
            state: st.state,
            cpu_core_percent,
            mem_bytes,
            rss_bytes,
            disk_bps,
            threads: u32::try_from(st.num_threads).unwrap_or(u32::MAX),
            protection,
            app: None,
        })
    }

    /// See [`match_outside_scopes`].
    fn match_outside_scopes(
        &mut self,
        processes: &[ProcessSample],
        idents: &mut [Option<(String, AppIdentity)>],
    ) {
        let me = rustix::process::getuid().as_raw();
        let desktop = &mut self.desktop;
        match_outside_scopes(processes, idents, me, |prog| {
            desktop.app_for_program(prog).map(|e| e.id.clone())
        });
    }

    fn group_apps(
        &mut self,
        processes: &mut [ProcessSample],
        idents: &[Option<(String, AppIdentity)>],
        now: Instant,
    ) -> Vec<AppSample> {
        let mut accs: HashMap<String, AppAcc> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut proc_app: Vec<Option<String>> = vec![None; processes.len()];

        for (i, (p, ident)) in processes.iter().zip(idents).enumerate() {
            let Some((unit, ident)) = ident else {
                continue;
            };
            let r = self.resolve(ident);
            let acc = accs.entry(r.key.clone()).or_insert_with(|| {
                order.push(r.key.clone());
                AppAcc {
                    all_stopped: true,
                    ..AppAcc::default()
                }
            });
            // Prefer the displayable entry's name and icon when aliases merge.
            if acc
                .resolved
                .as_ref()
                .is_none_or(|old| !old.displayable && r.displayable)
            {
                acc.resolved = Some(r.clone());
            }
            acc.cpu += p.cpu_core_percent;
            if let Some(d) = p.disk_bps {
                acc.disk += d;
                acc.disk_known = true;
            }
            acc.proc_mem += p.mem_bytes;
            if unit.is_empty() {
                acc.outside_mem += p.mem_bytes;
            } else {
                acc.unit_paths.insert(unit.clone());
            }
            acc.members.push(p.key);
            if p.state != ProcessState::Stopped {
                acc.all_stopped = false;
            }
            let not_responding = self
                .procs
                .get(&p.key)
                .and_then(|c| c.d_since)
                .is_some_and(|t| now.duration_since(t) >= NOT_RESPONDING_AFTER);
            if acc.leader.is_none_or(|(st, _)| p.key.start_time < st) {
                acc.leader = Some((p.key.start_time, not_responding));
            }
            proc_app[i] = Some(r.key);
        }

        let index: HashMap<&String, u32> = order
            .iter()
            .enumerate()
            .map(|(i, k)| (k, u32::try_from(i).unwrap_or(u32::MAX)))
            .collect();
        for (p, key) in processes.iter_mut().zip(&proc_app) {
            p.app = key.as_ref().and_then(|k| index.get(k).copied());
        }

        order
            .iter()
            .filter_map(|k| {
                let acc = accs.get(k)?;
                let r = acc.resolved.clone()?;
                let cg_mem: Option<u64> =
                    acc.unit_paths.iter().map(|u| self.cgroup_app_mem(u)).sum();
                let status = if acc.all_stopped {
                    AppStatus::Suspended
                } else if acc.leader.is_some_and(|(_, nr)| nr) {
                    AppStatus::NotResponding
                } else {
                    AppStatus::Running
                };
                Some(AppSample {
                    id: r.key,
                    name: r.name,
                    icon: r.icon,
                    desktop_id: r.desktop_id,
                    displayable: r.displayable,
                    status,
                    cpu_core_percent: acc.cpu,
                    mem_bytes: match cg_mem {
                        Some(m) if !acc.unit_paths.is_empty() => m + acc.outside_mem,
                        _ => acc.proc_mem,
                    },
                    disk_bps: acc.disk_known.then_some(acc.disk),
                    members: acc.members.clone(),
                })
            })
            .collect()
    }

    /// Reads on-demand details for one process (SRS FR-043).
    pub fn details(&mut self, key: ProcessKey) -> Option<ProcessDetails> {
        let pid = key.pid;
        let st = self
            .read(&format!("{pid}/stat"))
            .and_then(|t| parse::pid_stat(t).ok())?;
        if st.start_time != key.start_time {
            return None;
        }
        let uid = self
            .read(&format!("{pid}/status"))
            .and_then(parse::status_uid)?;
        let raw = std::fs::read(self.fs.root().join(format!("{pid}/cmdline"))).unwrap_or_default();
        let cmdline = parse::cmdline(&raw);
        let exe = std::fs::read_link(self.fs.root().join(format!("{pid}/exe")))
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        let pss_bytes = self
            .read(&format!("{pid}/smaps_rollup"))
            .and_then(parse::smaps_rollup_pss);
        let rss_bytes = self
            .read(&format!("{pid}/statm"))
            .and_then(|t| parse::statm(t).ok())
            .map_or(0, |(r, _)| r * self.page_size);
        let cgroup = self
            .read(&format!("{pid}/cgroup"))
            .and_then(parse::cgroup_v2_path)
            .map(str::to_owned);
        let ident = cgroup.as_deref().and_then(parse::app_identity);
        let (app_id, sandbox) = match &ident {
            Some(AppIdentity::Desktop { app_id, launcher }) => (
                Some(app_id.clone()),
                launcher
                    .as_deref()
                    .filter(|l| *l == "flatpak")
                    .map(str::to_owned),
            ),
            Some(AppIdentity::Snap { snap }) => (Some(snap.clone()), Some("snap".to_owned())),
            None => (None, None),
        };
        let btime = self
            .read("stat")
            .and_then(|t| parse::proc_stat(t).ok())
            .and_then(|s| s.btime);
        let started_unix = btime.map(|b| b + st.start_time / self.clk_tck);
        let user = self.users.name(uid);
        Some(ProcessDetails {
            key,
            name: parse::display_name(&st.comm, &cmdline),
            cmdline,
            exe,
            uid,
            user,
            ppid: st.ppid,
            started_unix,
            state: st.state,
            threads: u32::try_from(st.num_threads).unwrap_or(u32::MAX),
            nice: st.nice,
            rss_bytes,
            pss_bytes,
            cgroup,
            app_id,
            sandbox,
        })
    }
}

/// Finds apps for the user's processes that run outside an app cgroup scope.
///
/// D-Bus-activated apps (GNOME Files, Document Viewer, Terminal, …) run in `dbus.service` or
/// their own service unit, so cgroups alone miss them. First, a process whose program is a
/// visible app's program (`app_for_program`, built from desktop entries and D-Bus service files)
/// becomes that app. Then, remaining processes join the nearest such ancestor, so a terminal's
/// shells and a viewer's helper processes count toward their app. Matched processes get an empty
/// unit path, so their memory is counted per process instead of per cgroup.
pub fn match_outside_scopes(
    processes: &[ProcessSample],
    idents: &mut [Option<(String, AppIdentity)>],
    me: u32,
    mut app_for_program: impl FnMut(&str) -> Option<String>,
) {
    let mut matched: HashMap<u32, AppIdentity> = HashMap::new();
    for (p, ident) in processes.iter().zip(idents.iter_mut()) {
        if ident.is_some() || p.uid != me {
            continue;
        }
        let argv0 = p.cmdline.split(' ').next().unwrap_or("");
        let prog = argv0.rsplit('/').next().unwrap_or(argv0);
        if prog.is_empty() {
            continue;
        }
        if let Some(app_id) = app_for_program(prog) {
            let id = AppIdentity::Desktop {
                app_id,
                launcher: None,
            };
            matched.insert(p.key.pid, id.clone());
            *ident = Some((String::new(), id));
        }
    }
    if matched.is_empty() {
        return;
    }
    let ppid: HashMap<u32, u32> = processes.iter().map(|p| (p.key.pid, p.ppid)).collect();
    for (p, ident) in processes.iter().zip(idents.iter_mut()) {
        if ident.is_some() || p.uid != me {
            continue;
        }
        let mut cur = p.ppid;
        for _ in 0..32 {
            if cur <= 1 {
                break;
            }
            if let Some(id) = matched.get(&cur) {
                *ident = Some((String::new(), id.clone()));
                break;
            }
            match ppid.get(&cur) {
                Some(&next) => cur = next,
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc_sample(pid: u32, ppid: u32, uid: u32, cmdline: &str) -> ProcessSample {
        ProcessSample {
            key: ProcessKey { pid, start_time: 1 },
            ppid,
            name: String::new(),
            cmdline: cmdline.into(),
            uid,
            user: String::new(),
            state: ProcessState::Sleeping,
            cpu_core_percent: 0.0,
            mem_bytes: 0,
            rss_bytes: 0,
            disk_bps: None,
            threads: 1,
            protection: mimamori_core::protocol::Protection::None,
            app: None,
        }
    }

    #[test]
    fn dbus_activated_apps_and_children_are_grouped() {
        let procs = [
            proc_sample(10, 1, 1000, "/usr/libexec/gnome-terminal-server"),
            proc_sample(11, 10, 1000, "bash"),
            proc_sample(12, 11, 1000, "vim notes.txt"),
            proc_sample(20, 1, 1000, "/usr/bin/nautilus --gapplication-service"),
            proc_sample(30, 1, 0, "/usr/libexec/gnome-terminal-server"), // other user
            proc_sample(40, 1, 1000, "/usr/bin/some-daemon"),
            proc_sample(50, 1, 1000, "/usr/bin/firefox"), // already in an app scope
        ];
        let mut idents: Vec<Option<(String, AppIdentity)>> = vec![None; procs.len()];
        let firefox = AppIdentity::Desktop {
            app_id: "firefox".into(),
            launcher: Some("gnome".into()),
        };
        idents[6] = Some((
            "/app.slice/app-gnome-firefox-50.scope".into(),
            firefox.clone(),
        ));
        match_outside_scopes(&procs, &mut idents, 1000, |prog| match prog {
            "gnome-terminal-server" => Some("org.gnome.Terminal".into()),
            "nautilus" => Some("org.gnome.Nautilus".into()),
            _ => None,
        });
        let app = |i: usize| match &idents[i] {
            Some((_, AppIdentity::Desktop { app_id, .. })) => Some(app_id.as_str()),
            _ => None,
        };
        assert_eq!(app(0), Some("org.gnome.Terminal"));
        assert_eq!(
            app(1),
            Some("org.gnome.Terminal"),
            "child shell joins Terminal"
        );
        assert_eq!(
            app(2),
            Some("org.gnome.Terminal"),
            "grandchild joins Terminal"
        );
        assert_eq!(app(3), Some("org.gnome.Nautilus"));
        assert_eq!(app(4), None, "other users' processes are not matched");
        assert_eq!(app(5), None);
        assert_eq!(
            idents[6].as_ref().map(|(_, i)| i),
            Some(&firefox),
            "cgroup identity wins"
        );
        assert!(idents[0].as_ref().is_some_and(|(unit, _)| unit.is_empty()));
    }

    /// A cached stat file must stop answering once its process exits, so a reused PID is
    /// never reported with the old process's data.
    #[test]
    fn cached_stat_files_drop_exited_processes() {
        let mut s = Sampler::new(vec![]);
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        let first = s.read_stat(pid).expect("readable");
        assert!(s.stat_files.contains_key(&pid), "file is cached");
        assert_eq!(s.read_stat(pid).unwrap().start_time, first.start_time);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(s.read_stat(pid).is_none(), "exited process is gone");
        assert!(!s.stat_files.contains_key(&pid), "stale file dropped");
    }

    /// Samples the live system twice and checks basic invariants. This also guards against
    /// panics from processes that exit mid-sample.
    #[test]
    fn live_samples_are_consistent() {
        let mut s = Sampler::new(vec![std::process::id()]);
        let first = s.sample(1000);
        assert!(first.system.cpu_percent.is_none());
        std::thread::sleep(Duration::from_millis(200));
        let second = s.sample(1000);
        assert!(second.system.cpu_percent.is_some());
        assert!(second.system.mem_total > 0);
        assert_ne!(
            second.processes,
            [] as [mimamori_core::protocol::ProcessSample; 0]
        );
        let me = second
            .processes
            .iter()
            .find(|p| p.key.pid == std::process::id())
            .expect("test process is listed");
        assert_eq!(
            me.protection,
            mimamori_core::protocol::Protection::Protected(
                mimamori_core::protocol::ProtectReason::Itself
            )
        );
        for p in &second.processes {
            if let Some(i) = p.app {
                assert!(second.apps[i as usize].members.contains(&p.key));
            }
        }
        let d = s.details(me.key).expect("details for self");
        assert_eq!(d.key, me.key);
        assert!(d.pss_bytes.is_some());
    }
}

#[cfg(test)]
mod profile {
    use super::*;

    /// `cargo test --release -p mimamori-collector profile -- --ignored --nocapture`
    #[test]
    #[ignore = "manual profiling aid"]
    fn sample_cost() {
        let mut s = Sampler::new(vec![]);
        s.sample(1000);
        let n = 40;
        let mut sys_total = Duration::ZERO;
        for _ in 0..n {
            let t0 = Instant::now();
            let _ = s.system_part(Instant::now());
            sys_total += t0.elapsed();
            std::thread::sleep(Duration::from_millis(5));
        }
        let t = Instant::now();
        let mut bytes = 0;
        for _ in 0..n {
            let x = s.sample(1000);
            bytes += postcard::to_stdvec(&mimamori_core::protocol::Event::Sample(Box::new(x)))
                .map_or(0, |v| v.len());
        }
        let per = t.elapsed() / n;
        let t2 = Instant::now();
        let x = s.sample(1000);
        let only_sample = t2.elapsed();
        let t3 = Instant::now();
        let _ = postcard::to_stdvec(&mimamori_core::protocol::Event::Sample(Box::new(x)));
        eprintln!(
            "per tick: {per:?} (system part {:?}, one sample {only_sample:?}, serialize {:?}), {} bytes/tick, {} pids",
            sys_total / n,
            t3.elapsed(),
            bytes / n as usize,
            s.fs.pids().unwrap().len()
        );
    }
}
