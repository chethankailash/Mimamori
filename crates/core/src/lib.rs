//! Shared types for Mimamori: metric definitions (SRS v0.2 §4), process identity,
//! and the IPC protocol version.
//!
//! This crate must not depend on GTK and must not use `unsafe` (SRS AC-04, NFR-016).
#![forbid(unsafe_code)]

pub mod metrics;
pub mod process;
pub mod protocol;
