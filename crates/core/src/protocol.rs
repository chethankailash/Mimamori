//! IPC protocol between the UI and the collector (see `docs/architecture.md`).
//!
//! Message types are defined in milestone M1. The version constant exists from day 1 so
//! the handshake rule in SRS AC-05 is fixed early.

/// Bump on any incompatible change to message layout or semantics.
pub const PROTOCOL_VERSION: u32 = 0;

/// Returns `true` if a peer that speaks `peer` can talk to us.
///
/// Before 1.0, versions must match exactly.
pub const fn is_compatible(peer: u32) -> bool {
    peer == PROTOCOL_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_version_required() {
        assert!(is_compatible(PROTOCOL_VERSION));
        assert!(!is_compatible(PROTOCOL_VERSION + 1));
    }
}
