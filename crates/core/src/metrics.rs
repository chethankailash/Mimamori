//! Metric definitions. Each function here implements one row of SRS v0.2 §4.
//! The UI shows only values computed by these functions.

/// Aggregate CPU time counters from the `cpu` line of `/proc/stat`, in clock ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuTimes {
    /// Total time, including steal. `guest`/`guest_nice` are already included in
    /// `user`/`nice` by the kernel, so they are not added again.
    pub fn total(&self) -> u64 {
        self.user
            + self.nice
            + self.system
            + self.idle
            + self.iowait
            + self.irq
            + self.softirq
            + self.steal
    }

    pub fn idle_all(&self) -> u64 {
        self.idle + self.iowait
    }
}

/// **MD-01 — System CPU %**: `1 − Δ(idle + iowait) / Δ(total)`, in 0.0–100.0.
///
/// Returns `None` if no time has elapsed, or if the counters went backwards (CPU hotplug).
pub fn system_cpu_percent(prev: &CpuTimes, cur: &CpuTimes) -> Option<f64> {
    let total = cur.total().checked_sub(prev.total())?;
    let idle = cur.idle_all().checked_sub(prev.idle_all())?;
    if total == 0 || idle > total {
        return None;
    }
    Some((1.0 - idle as f64 / total as f64) * 100.0)
}

/// How a process CPU % is scaled (SRS MD-02, decision D-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CpuScale {
    /// 0–100% means the whole machine (Windows-like). The default.
    #[default]
    WholeMachine,
    /// 0–N×100% where N is the number of logical CPUs (htop-like).
    PerCore,
}

/// **MD-02 — Process CPU %**.
///
/// * `delta_ticks`: Δ(utime + stime) in clock ticks.
/// * `delta_secs`: wall-clock seconds between samples.
/// * `clk_tck`: `sysconf(_SC_CLK_TCK)`, usually 100.
/// * `logical_cpus`: number of online logical CPUs.
pub fn process_cpu_percent(
    delta_ticks: u64,
    delta_secs: f64,
    clk_tck: u64,
    logical_cpus: u32,
    scale: CpuScale,
) -> Option<f64> {
    if delta_secs <= 0.0 || clk_tck == 0 || logical_cpus == 0 {
        return None;
    }
    let per_core = delta_ticks as f64 / (delta_secs * clk_tck as f64) * 100.0;
    let max = 100.0 * f64::from(logical_cpus);
    let per_core = per_core.min(max);
    Some(match scale {
        CpuScale::PerCore => per_core,
        CpuScale::WholeMachine => per_core / f64::from(logical_cpus),
    })
}

/// The subset of `/proc/meminfo` that Mimamori uses, in KiB, as the kernel reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemInfo {
    pub mem_total_kib: u64,
    pub mem_available_kib: u64,
    pub swap_total_kib: u64,
    pub swap_free_kib: u64,
}

impl MemInfo {
    /// **MD-04 — System memory "In use"**: `MemTotal − MemAvailable`, in bytes.
    pub fn used_bytes(&self) -> u64 {
        self.mem_total_kib.saturating_sub(self.mem_available_kib) * 1024
    }

    /// **MD-07 — Swap used**: `SwapTotal − SwapFree`, in bytes.
    pub fn swap_used_bytes(&self) -> u64 {
        self.swap_total_kib.saturating_sub(self.swap_free_kib) * 1024
    }
}

/// One PSI line (`some` or `full`) from `/proc/pressure/*`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PressureLine {
    pub avg10: f64,
    pub avg60: f64,
    pub avg300: f64,
    /// Total stall time, in microseconds.
    pub total_us: u64,
}

/// **MD-10 — Pressure** for one resource. `full` is absent for CPU on older kernels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pressure {
    pub some: PressureLine,
    pub full: Option<PressureLine>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(busy: u64, idle: u64) -> CpuTimes {
        CpuTimes {
            user: busy,
            idle,
            ..CpuTimes::default()
        }
    }

    #[test]
    fn system_cpu_half_busy() {
        let p = system_cpu_percent(&times(100, 100), &times(150, 150)).unwrap();
        assert!((p - 50.0).abs() < 1e-9);
    }

    #[test]
    fn system_cpu_counts_iowait_as_idle() {
        let prev = CpuTimes::default();
        let cur = CpuTimes {
            user: 25,
            iowait: 75,
            ..CpuTimes::default()
        };
        let p = system_cpu_percent(&prev, &cur).unwrap();
        assert!((p - 25.0).abs() < 1e-9);
    }

    #[test]
    fn system_cpu_none_on_no_elapsed_or_backwards() {
        assert_eq!(system_cpu_percent(&times(1, 1), &times(1, 1)), None);
        assert_eq!(system_cpu_percent(&times(10, 10), &times(5, 5)), None);
    }

    #[test]
    fn process_cpu_scales() {
        // 2 full cores busy for 1 s at 100 Hz on an 8-CPU machine.
        let whole = process_cpu_percent(200, 1.0, 100, 8, CpuScale::WholeMachine).unwrap();
        let per = process_cpu_percent(200, 1.0, 100, 8, CpuScale::PerCore).unwrap();
        assert!((whole - 25.0).abs() < 1e-9);
        assert!((per - 200.0).abs() < 1e-9);
    }

    #[test]
    fn process_cpu_clamped_and_guarded() {
        let p = process_cpu_percent(10_000, 1.0, 100, 2, CpuScale::PerCore).unwrap();
        assert!((p - 200.0).abs() < 1e-9);
        assert_eq!(process_cpu_percent(1, 0.0, 100, 2, CpuScale::PerCore), None);
    }

    #[test]
    fn memory_excludes_available() {
        let m = MemInfo {
            mem_total_kib: 1000,
            mem_available_kib: 600,
            swap_total_kib: 500,
            swap_free_kib: 500,
        };
        assert_eq!(m.used_bytes(), 400 * 1024);
        assert_eq!(m.swap_used_bytes(), 0);
    }
}
