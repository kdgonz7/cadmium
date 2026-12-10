//! # cadmium-ini
//!
//! Channel-backed multithreaded INI parser and `ini.*` standard-library module for Cadmium.
//!
//! Files are split into section-aligned chunks, dispatched through a bounded
//! [`cadmium_chan::Channel`] to workers scheduled by [`cadmium_chan::Scheduler`], and
//! merged in deterministic source order.

mod parser;
mod stdlib;

pub use parser::{parse, parse_chunk, parse_parallel, Chunk, IniDocument, IniError};
pub use stdlib::IniModule;
