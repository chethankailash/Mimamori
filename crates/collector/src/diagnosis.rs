//! "Why is my PC slow?" rules (SRS FR-020..FR-023).
//!
//! Pure functions over a short history of system metrics plus the current app and process
//! samples. Every threshold lives in [`Thresholds`] so the rules are documented in one place
//! and unit-tested.

use mimamori_core::protocol::{
    AppSample, Culprit, Evidence, Finding, FindingKind, ProcessSample, Severity,
};

/// One point of system history, taken every sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HistoryPoint {
    /// Seconds since the collector started.
    pub t: f64,
    pub cpu_percent: Option<f32>,
    pub mem_available_percent: f32,
    pub psi_cpu_some: Option<f32>,
    pub psi_mem_some: Option<f32>,
    pub psi_mem_full: Option<f32>,
    pub psi_io_full: Option<f32>,
    pub swap_in_pps: Option<f64>,
}

/// All rule thresholds. Values are percentages unless noted.
#[derive(Debug, Clone, Copy)]
pub struct Thresholds {
    /// CPU saturation: system CPU above this for the whole window...
    pub cpu_busy: f32,
    /// ...and CPU PSI "some" above this. Without PSI, CPU must exceed `cpu_busy_no_psi`.
    pub cpu_psi_some: f32,
    pub cpu_busy_no_psi: f32,
    /// How long CPU must stay saturated, in seconds.
    pub cpu_window_secs: f64,
    /// Memory pressure: memory PSI "some" above this, or available memory below the next one.
    pub mem_psi_some: f32,
    pub mem_available_min: f32,
    /// Swap thrashing: average pages swapped in per second over the window, with memory PSI
    /// "some" above `swap_mem_psi_some`.
    pub swap_in_pps: f64,
    pub swap_mem_psi_some: f32,
    pub swap_window_secs: f64,
    /// I/O stall: I/O PSI "full" above this.
    pub io_psi_full: f32,
    /// A culprit is named when it accounts for more than this share of the resource's use.
    pub culprit_share: f32,
    /// A finding is critical when its main metric exceeds its threshold by this factor.
    pub critical_factor: f32,
}

pub const THRESHOLDS: Thresholds = Thresholds {
    cpu_busy: 90.0,
    cpu_psi_some: 20.0,
    cpu_busy_no_psi: 95.0,
    cpu_window_secs: 10.0,
    mem_psi_some: 10.0,
    mem_available_min: 5.0,
    swap_in_pps: 100.0,
    swap_mem_psi_some: 5.0,
    swap_window_secs: 10.0,
    io_psi_full: 10.0,
    culprit_share: 50.0,
    critical_factor: 2.0,
};

/// A candidate culprit: an app, or a process that belongs to no app.
struct Candidate<'a> {
    app_id: Option<&'a str>,
    name: &'a str,
    cpu: f64,
    mem: f64,
    disk: f64,
    members: Vec<mimamori_core::process::ProcessKey>,
}

fn candidates<'a>(apps: &'a [AppSample], procs: &'a [ProcessSample]) -> Vec<Candidate<'a>> {
    let mut out: Vec<Candidate<'a>> = apps
        .iter()
        .map(|a| Candidate {
            app_id: Some(&a.id),
            name: &a.name,
            cpu: f64::from(a.cpu_core_percent),
            mem: a.mem_bytes as f64,
            disk: a.disk_bps.unwrap_or(0.0),
            members: a.members.clone(),
        })
        .collect();
    out.extend(procs.iter().filter(|p| p.app.is_none()).map(|p| Candidate {
        app_id: None,
        name: &p.name,
        cpu: f64::from(p.cpu_core_percent),
        mem: p.mem_bytes as f64,
        disk: p.disk_bps.unwrap_or(0.0),
        members: vec![p.key],
    }));
    out
}

fn top_culprit(
    cands: &[Candidate<'_>],
    metric: impl Fn(&Candidate<'_>) -> f64,
    total: f64,
    th: &Thresholds,
) -> Option<Culprit> {
    if total <= 0.0 {
        return None;
    }
    let best = cands
        .iter()
        .max_by(|a, b| metric(a).total_cmp(&metric(b)))?;
    #[allow(clippy::cast_possible_truncation)]
    let share = (metric(best) / total * 100.0).min(100.0) as f32;
    (share > th.culprit_share).then(|| Culprit {
        app_id: best.app_id.map(str::to_owned),
        name: best.name.to_owned(),
        share_percent: share,
        members: best.members.clone(),
    })
}

fn window(history: &[HistoryPoint], secs: f64) -> Option<&[HistoryPoint]> {
    let last = history.last()?;
    let start = history
        .iter()
        .position(|p| last.t - p.t <= secs)
        .unwrap_or(history.len() - 1);
    // The window only counts if the history actually covers it.
    (start > 0 || last.t - history[0].t >= secs).then(|| &history[start..])
}

fn severity(value: f32, threshold: f32, th: &Thresholds) -> Severity {
    if value >= threshold * th.critical_factor {
        Severity::Critical
    } else {
        Severity::Warning
    }
}

/// Produces findings ordered most severe first.
pub fn diagnose(
    history: &[HistoryPoint],
    apps: &[AppSample],
    procs: &[ProcessSample],
    th: &Thresholds,
) -> Vec<Finding> {
    let Some(now) = history.last() else {
        return Vec::new();
    };
    let cands = candidates(apps, procs);
    let mut findings = Vec::new();

    // CPU saturation.
    if let Some(w) = window(history, th.cpu_window_secs) {
        let busy_limit = if now.psi_cpu_some.is_some() {
            th.cpu_busy
        } else {
            th.cpu_busy_no_psi
        };
        let sustained = w
            .iter()
            .all(|p| p.cpu_percent.is_some_and(|c| c > busy_limit));
        let psi_ok = now.psi_cpu_some.is_none_or(|s| s > th.cpu_psi_some);
        if sustained && psi_ok {
            let total: f64 = cands.iter().map(|c| c.cpu).sum();
            findings.push(Finding {
                kind: FindingKind::CpuSaturation,
                severity: now
                    .psi_cpu_some
                    .map_or(Severity::Warning, |s| severity(s, th.cpu_psi_some, th)),
                evidence: Evidence {
                    window_secs: th.cpu_window_secs as u32,
                    cpu_percent: now.cpu_percent,
                    psi_some: now.psi_cpu_some,
                    ..Evidence::default()
                },
                culprit: top_culprit(&cands, |c| c.cpu, total, th),
            });
        }
    }

    // Memory pressure.
    let mem_psi = now.psi_mem_some.is_some_and(|s| s > th.mem_psi_some);
    let mem_low = now.mem_available_percent < th.mem_available_min;
    if mem_psi || mem_low {
        let total: f64 = cands.iter().map(|c| c.mem).sum();
        let sev = match now.psi_mem_some {
            Some(s) if mem_psi => severity(s, th.mem_psi_some, th),
            _ if now.mem_available_percent < th.mem_available_min / th.critical_factor => {
                Severity::Critical
            }
            _ => Severity::Warning,
        };
        findings.push(Finding {
            kind: FindingKind::MemoryPressure,
            severity: sev,
            evidence: Evidence {
                window_secs: 10,
                psi_some: now.psi_mem_some,
                psi_full: now.psi_mem_full,
                mem_available_percent: Some(now.mem_available_percent),
                ..Evidence::default()
            },
            culprit: top_culprit(&cands, |c| c.mem, total, th),
        });
    }

    // Swap thrashing.
    if let Some(w) = window(history, th.swap_window_secs) {
        let rates: Vec<f64> = w.iter().filter_map(|p| p.swap_in_pps).collect();
        if !rates.is_empty() {
            let avg = rates.iter().sum::<f64>() / rates.len() as f64;
            if avg > th.swap_in_pps && now.psi_mem_some.is_some_and(|s| s > th.swap_mem_psi_some) {
                let total: f64 = cands.iter().map(|c| c.mem).sum();
                #[allow(clippy::cast_possible_truncation)]
                let sev = severity(avg as f32, th.swap_in_pps as f32, th);
                findings.push(Finding {
                    kind: FindingKind::SwapThrashing,
                    severity: sev,
                    evidence: Evidence {
                        window_secs: th.swap_window_secs as u32,
                        psi_some: now.psi_mem_some,
                        swap_in_pps: Some(avg),
                        ..Evidence::default()
                    },
                    culprit: top_culprit(&cands, |c| c.mem, total, th),
                });
            }
        }
    }

    // I/O stall.
    if let Some(full) = now.psi_io_full.filter(|f| *f > th.io_psi_full) {
        let total: f64 = cands.iter().map(|c| c.disk).sum();
        findings.push(Finding {
            kind: FindingKind::IoStall,
            severity: severity(full, th.io_psi_full, th),
            evidence: Evidence {
                window_secs: 10,
                psi_full: Some(full),
                ..Evidence::default()
            },
            culprit: top_culprit(&cands, |c| c.disk, total, th),
        });
    }

    findings.sort_by_key(|f| std::cmp::Reverse(f.severity));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimamori_core::process::ProcessKey;

    fn calm(t: f64) -> HistoryPoint {
        HistoryPoint {
            t,
            cpu_percent: Some(10.0),
            mem_available_percent: 60.0,
            psi_cpu_some: Some(0.5),
            psi_mem_some: Some(0.0),
            psi_mem_full: Some(0.0),
            psi_io_full: Some(0.0),
            swap_in_pps: Some(0.0),
        }
    }

    fn app(id: &str, cpu: f32, mem: u64) -> AppSample {
        AppSample {
            id: id.into(),
            name: id.into(),
            displayable: true,
            cpu_core_percent: cpu,
            mem_bytes: mem,
            members: vec![ProcessKey {
                pid: 100,
                start_time: 1,
            }],
            ..AppSample::default()
        }
    }

    fn history(n: usize, f: impl Fn(&mut HistoryPoint)) -> Vec<HistoryPoint> {
        (0..n)
            .map(|i| {
                let mut p = calm(i as f64);
                f(&mut p);
                p
            })
            .collect()
    }

    #[test]
    fn calm_system_has_no_findings() {
        let h = history(30, |_| {});
        assert_eq!(
            diagnose(&h, &[app("a", 10.0, 1)], &[], &THRESHOLDS),
            [] as [mimamori_core::protocol::Finding; 0]
        );
    }

    #[test]
    fn cpu_saturation_needs_sustained_window() {
        let busy = |p: &mut HistoryPoint| {
            p.cpu_percent = Some(99.0);
            p.psi_cpu_some = Some(45.0);
        };
        // 5 s of history is not enough.
        assert_eq!(
            diagnose(&history(5, busy), &[], &[], &THRESHOLDS),
            [] as [mimamori_core::protocol::Finding; 0]
        );
        let apps = [app("hog", 700.0, 1), app("small", 50.0, 1)];
        let f = diagnose(&history(15, busy), &apps, &[], &THRESHOLDS);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].kind, FindingKind::CpuSaturation);
        assert_eq!(f[0].severity, Severity::Critical);
        let c = f[0].culprit.as_ref().unwrap();
        assert_eq!(c.app_id.as_deref(), Some("hog"));
        assert!(c.share_percent > 80.0);
    }

    #[test]
    fn one_dip_breaks_saturation() {
        let mut h = history(15, |p| {
            p.cpu_percent = Some(99.0);
            p.psi_cpu_some = Some(45.0);
        });
        h[10].cpu_percent = Some(40.0);
        assert_eq!(
            diagnose(&h, &[], &[], &THRESHOLDS),
            [] as [mimamori_core::protocol::Finding; 0]
        );
    }

    #[test]
    fn memory_pressure_and_culprit_threshold() {
        let h = history(3, |p| p.psi_mem_some = Some(15.0));
        // Evenly spread memory: no single culprit.
        let f = diagnose(
            &h,
            &[app("a", 0.0, 10), app("b", 0.0, 10)],
            &[],
            &THRESHOLDS,
        );
        assert_eq!(f[0].kind, FindingKind::MemoryPressure);
        assert_eq!(f[0].severity, Severity::Warning);
        assert!(f[0].culprit.is_none());
        let f = diagnose(
            &h,
            &[app("a", 0.0, 90), app("b", 0.0, 10)],
            &[],
            &THRESHOLDS,
        );
        assert_eq!(f[0].culprit.as_ref().unwrap().name, "a");
    }

    #[test]
    fn low_available_memory_without_psi() {
        let h = history(3, |p| {
            p.psi_mem_some = None;
            p.mem_available_percent = 2.0;
        });
        let f = diagnose(&h, &[], &[], &THRESHOLDS);
        assert_eq!(f[0].kind, FindingKind::MemoryPressure);
        assert_eq!(f[0].severity, Severity::Critical);
    }

    #[test]
    fn swap_thrashing_and_io_stall_sorted_by_severity() {
        let h = history(15, |p| {
            p.swap_in_pps = Some(150.0);
            p.psi_mem_some = Some(8.0);
            p.psi_io_full = Some(30.0);
        });
        let f = diagnose(&h, &[], &[], &THRESHOLDS);
        let kinds: Vec<_> = f.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            vec![FindingKind::IoStall, FindingKind::SwapThrashing]
        );
    }
}
