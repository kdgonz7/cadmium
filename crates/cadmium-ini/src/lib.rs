//! # cadmium-ini
//!
//! Channel-backed multithreaded INI parser written in Cadmium (`ini.cadm`) and exposed
//! through the `ini.*` standard-library module and Rust API.
//!
//! `ini.cadm` splits files into section-aligned chunks, distributes them via `pi.fan_out`
//! to channel workers (`Dedicated`, `RoundRobin`, or `Lottery`), collects parsed sections
//! via `pi.fan_in`, and merges them in deterministic source order.

mod parser;
mod stdlib;

pub use parser::{parse, parse_parallel, IniDocument, IniError};
pub use stdlib::IniModule;
