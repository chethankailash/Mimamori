//! IPC protocol between the UI and the collector (`docs/architecture.md`).
//!
//! Transport: the collector's stdin/stdout. Every message is a frame of a 4-byte little-endian
//! length followed by a `postcard`-encoded payload. Both sides send [`Request::Hello`] /
//! [`Event::Hello`] first. The UI refuses a collector whose version differs (SRS AC-05).

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::process::{ProcessKey, ProcessState};

/// Bump on any incompatible change to message layout or semantics.
pub const PROTOCOL_VERSION: u32 = 2;

/// Upper bound for one frame; protects both sides from a corrupt length prefix.
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Returns `true` if a peer that speaks `peer` can talk to us. Before 1.0, versions must match
/// exactly.
pub const fn is_compatible(peer: u32) -> bool {
    peer == PROTOCOL_VERSION
}

// ---------------------------------------------------------------------------------------------
// UI → collector

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Hello {
        version: u32,
    },
    /// Sampling interval in milliseconds (SRS FR-004). Clamped to 250..=10 000.
    SetInterval {
        ms: u32,
    },
    Pause,
    Resume,
    /// Sends `signal` to each target via pidfd (SRS FR-050). Answered by `Event::SignalResult`.
    Signal {
        id: u64,
        targets: Vec<ProcessKey>,
        signal: SignalKind,
    },
    /// Answered by `Event::Details`.
    Details {
        id: u64,
        key: ProcessKey,
    },
    /// Answered by `Event::Autostart`.
    ListAutostart,
    /// Enables or disables a user autostart entry, then answers with `Event::Autostart`.
    SetAutostart {
        file_name: String,
        enabled: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalKind {
    /// SIGTERM: ask the process to close.
    Term,
    /// SIGKILL: force quit.
    Kill,
    /// SIGSTOP: suspend.
    Stop,
    /// SIGCONT: resume.
    Cont,
}

// ---------------------------------------------------------------------------------------------
// collector → UI

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Hello {
        version: u32,
        collector_pid: u32,
    },
    Sample(Box<Sample>),
    SignalResult {
        id: u64,
        results: Vec<(ProcessKey, SignalOutcome)>,
    },
    Details {
        id: u64,
        details: Option<Box<ProcessDetails>>,
    },
    Autostart(Vec<AutostartEntry>),
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalOutcome {
    Sent,
    /// The process exited, or its PID now belongs to a different process.
    Gone,
    /// The process belongs to another user; authorization is required (SRS FR-051).
    PermissionDenied,
    Refused(ProtectReason),
    /// Any other OS error (raw errno).
    Failed(i32),
}

/// Whether a process may be acted on (SRS FR-052).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Protection {
    #[default]
    None,
    /// Ending it may log the user out; the UI must ask for confirmation.
    SessionCritical,
    /// Never signalled.
    Protected(ProtectReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtectReason {
    Init,
    KernelThread,
    Itself,
    DisplayServer,
    SessionLeader,
}

/// One refresh tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Sample {
    /// Milliseconds since the collector started.
    pub elapsed_ms: u64,
    pub interval_ms: u32,
    pub system: SystemSample,
    /// Every non-kernel process the collector could read.
    pub processes: Vec<ProcessSample>,
    pub apps: Vec<AppSample>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SystemSample {
    pub logical_cpus: u32,
    /// MD-01. `None` on the very first sample.
    pub cpu_percent: Option<f32>,
    pub per_core_percent: Vec<f32>,
    pub mem_total: u64,
    /// MD-04.
    pub mem_used: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    /// MD-07.
    pub swap_used: u64,
    /// MD-10. `None` when PSI is unavailable.
    pub pressure_cpu: Option<PressureSnapshot>,
    pub pressure_memory: Option<PressureSnapshot>,
    pub pressure_io: Option<PressureSnapshot>,
    /// MD-08 (physical disks only), bytes per second.
    pub disk_read_bps: Option<f64>,
    pub disk_write_bps: Option<f64>,
    /// MD-09 (excluding loopback), bytes per second.
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    /// Pages swapped in per second (from `/proc/vmstat`).
    pub swap_in_pps: Option<f64>,
    pub process_count: u32,
    pub kernel_threads: u32,
    /// False when app grouping falls back to heuristics (SRS FR-034).
    pub cgroup_v2: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct PressureSnapshot {
    pub some_avg10: f32,
    pub full_avg10: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessSample {
    pub key: ProcessKey,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub uid: u32,
    pub user: String,
    pub state: ProcessState,
    /// MD-02 on the per-core scale (0–N×100). The UI converts to whole-machine if configured.
    pub cpu_core_percent: f32,
    /// MD-05 (fast path): resident minus shared pages, approximately USS.
    pub mem_bytes: u64,
    pub rss_bytes: u64,
    /// `None` when `/proc/[pid]/io` is not readable (other users' processes).
    pub disk_bps: Option<f64>,
    pub threads: u32,
    pub protection: Protection,
    /// Index into `Sample::apps`.
    pub app: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppStatus {
    #[default]
    Running,
    /// MD-11.
    NotResponding,
    /// Every process in the app is stopped (SIGSTOP).
    Suspended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AppSample {
    /// Stable merge key; several desktop IDs can map to one app (for example the two Chrome
    /// desktop files).
    pub id: String,
    pub name: String,
    /// A themed icon name or an absolute path (`gio::Icon::for_string`).
    pub icon: Option<String>,
    pub desktop_id: Option<String>,
    /// False for helpers that have no visible launcher (`NoDisplay=true` or no desktop file).
    /// The UI lists those under "Background processes".
    pub displayable: bool,
    pub status: AppStatus,
    /// MD-03, per-core scale.
    pub cpu_core_percent: f32,
    /// MD-06.
    pub mem_bytes: u64,
    pub disk_bps: Option<f64>,
    pub members: Vec<ProcessKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingKind {
    CpuSaturation,
    MemoryPressure,
    SwapThrashing,
    IoStall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    Warning,
    Critical,
}

/// One "Why is my PC slow?" finding (SRS FR-020..FR-023). The UI formats the text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub severity: Severity,
    pub evidence: Evidence,
    pub culprit: Option<Culprit>,
}

/// The numbers behind a finding, so the UI can show *why*.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Evidence {
    pub window_secs: u32,
    pub cpu_percent: Option<f32>,
    pub psi_some: Option<f32>,
    pub psi_full: Option<f32>,
    pub mem_available_percent: Option<f32>,
    pub swap_in_pps: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Culprit {
    /// `Some` when the culprit is an app (`AppSample::id`); `None` for a single process.
    pub app_id: Option<String>,
    pub name: String,
    /// The culprit's share of the constrained resource's use, in percent.
    pub share_percent: f32,
    pub members: Vec<ProcessKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessDetails {
    pub key: ProcessKey,
    pub name: String,
    pub cmdline: String,
    pub exe: Option<String>,
    pub uid: u32,
    pub user: String,
    pub ppid: u32,
    /// Unix time (seconds) when the process started.
    pub started_unix: Option<u64>,
    pub state: ProcessState,
    pub threads: u32,
    pub nice: i32,
    pub rss_bytes: u64,
    /// MD-05; `None` if `smaps_rollup` is not readable.
    pub pss_bytes: Option<u64>,
    pub cgroup: Option<String>,
    pub app_id: Option<String>,
    /// For example `flatpak` or `snap`.
    pub sandbox: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartEntry {
    /// For example `org.gnome.Evolution-alarm-notify.desktop`.
    pub file_name: String,
    pub name: String,
    pub comment: Option<String>,
    pub icon: Option<String>,
    pub enabled: bool,
    /// True if the entry exists only in the user's autostart directory.
    pub user_only: bool,
    /// `NoDisplay=true`: a background helper rather than an app the user launched. Listed
    /// separately and only on request.
    pub background: bool,
}

// ---------------------------------------------------------------------------------------------
// Framing

/// Writes one frame. The caller flushes.
pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let bytes =
        postcard::to_stdvec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let len = u32::try_from(bytes.len())
        .ok()
        .filter(|&l| l as usize <= MAX_FRAME_BYTES)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(&bytes)
}

/// Reads one frame. Returns `Ok(None)` on a clean end of stream.
pub fn read_frame<R: Read, T: DeserializeOwned>(
    r: &mut R,
    buf: &mut Vec<u8>,
) -> io::Result<Option<T>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    buf.resize(len, 0);
    r.read_exact(buf)?;
    postcard::from_bytes(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_version_required() {
        assert!(is_compatible(PROTOCOL_VERSION));
        assert!(!is_compatible(PROTOCOL_VERSION + 1));
    }

    #[test]
    fn frames_round_trip() {
        let key = ProcessKey {
            pid: 42,
            start_time: 7,
        };
        let msgs = vec![
            Event::Hello {
                version: PROTOCOL_VERSION,
                collector_pid: 1,
            },
            Event::SignalResult {
                id: 9,
                results: vec![(key, SignalOutcome::Refused(ProtectReason::Init))],
            },
            Event::Sample(Box::new(Sample {
                processes: vec![ProcessSample {
                    key,
                    ppid: 1,
                    name: "näme".into(),
                    cmdline: "x --y".into(),
                    uid: 1000,
                    user: "u".into(),
                    state: ProcessState::Sleeping,
                    cpu_core_percent: 12.5,
                    mem_bytes: 1 << 20,
                    rss_bytes: 2 << 20,
                    disk_bps: None,
                    threads: 3,
                    protection: Protection::None,
                    app: Some(0),
                }],
                ..Sample::default()
            })),
        ];
        let mut wire = Vec::new();
        for m in &msgs {
            write_frame(&mut wire, m).unwrap();
        }
        let mut r = wire.as_slice();
        let mut buf = Vec::new();
        for m in &msgs {
            let got: Event = read_frame(&mut r, &mut buf).unwrap().unwrap();
            assert_eq!(&got, m);
        }
        assert!(read_frame::<_, Event>(&mut r, &mut buf).unwrap().is_none());
    }

    #[test]
    fn rejects_oversized_length() {
        let wire = u32::MAX.to_le_bytes();
        let mut r = wire.as_slice();
        assert!(read_frame::<_, Event>(&mut r, &mut Vec::new()).is_err());
    }
}
