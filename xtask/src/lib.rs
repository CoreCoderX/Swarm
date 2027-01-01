//! Repository automation helpers for Swarm.
//!
//! The `xtask` binary is the single entry point for checks and generators that must
//! run identically on every OS (forbidden markers, ignored tests, leaked secrets,
//! stale generated bindings).

#![forbid(unsafe_code)]

pub mod hygiene;
pub mod policy;
pub mod secrets;
