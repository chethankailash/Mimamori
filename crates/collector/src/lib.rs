//! Mimamori collector: reads Linux kernel interfaces and produces samples.
//!
//! Parsing is done by pure functions over text (`parse`) so it can be unit-tested against
//! recorded fixtures (SRS NFR-030). Filesystem access goes through [`source::ProcFs`], which
//! can point at the live `/proc` or at a fixture directory.
//!
//! `unsafe` is allowed only at the syscall boundary (pidfd), which arrives in milestone M3.
#![deny(unsafe_code)]

pub mod parse;
pub mod source;
