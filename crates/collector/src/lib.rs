//! Mimamori collector: reads Linux kernel interfaces and produces samples.
//!
//! Parsing is done by pure functions over text (`parse`) so it can be unit-tested against
//! recorded fixtures (SRS NFR-030). Filesystem access goes through [`source::ProcFs`], which
//! can point at the live `/proc` or at a fixture directory.
//!
//! The collector contains no `unsafe` code: pidfd and system parameters come from `rustix`'s
//! safe API.
#![forbid(unsafe_code)]

pub mod actions;
pub mod autostart;
pub mod desktop;
pub mod diagnosis;
pub mod parse;
pub mod sampler;
pub mod server;
pub mod source;
pub mod users;
