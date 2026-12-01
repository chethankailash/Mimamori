//! Process identity.

use serde::{Deserialize, Serialize};

/// Uniquely identifies a process across PID reuse.
///
/// `start_time` is field 22 of `/proc/[pid]/stat` (clock ticks since boot). It is fixed for
/// the lifetime of a process, so `(pid, start_time)` never refers to two different processes
/// within one boot. Every action and every UI selection is keyed by this, never by PID alone
/// (SRS FR-042, FR-050).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProcessKey {
    pub pid: u32,
    pub start_time: u64,
}

/// Process scheduler state, from field 3 of `/proc/[pid]/stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessState {
    Running,
    Sleeping,
    /// Uninterruptible sleep (`D`), usually waiting on I/O.
    DiskSleep,
    /// Stopped by a signal (`T`) or traced (`t`).
    Stopped,
    Zombie,
    Dead,
    Idle,
    Other(char),
}

impl ProcessState {
    pub fn from_code(c: char) -> Self {
        match c {
            'R' => Self::Running,
            'S' => Self::Sleeping,
            'D' => Self::DiskSleep,
            'T' | 't' => Self::Stopped,
            'Z' => Self::Zombie,
            'X' | 'x' => Self::Dead,
            'I' => Self::Idle,
            other => Self::Other(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_codes() {
        assert_eq!(ProcessState::from_code('R'), ProcessState::Running);
        assert_eq!(ProcessState::from_code('D'), ProcessState::DiskSleep);
        assert_eq!(ProcessState::from_code('t'), ProcessState::Stopped);
        assert_eq!(ProcessState::from_code('W'), ProcessState::Other('W'));
    }
}
