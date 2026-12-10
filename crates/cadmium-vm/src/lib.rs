//! # cadmium-vm
//!
//! The Cadmium virtual machine: values, the interpreter, channel-backed workers and the
//! extensible standard library.

pub mod interp;
pub mod ops;
pub mod perf;
pub mod runtime;
pub mod stdlib;
pub mod value;

pub use runtime::{Runtime, RuntimeConfig, WorkerState};
pub use stdlib::{Arity, Ctx, StdModule, Stdlib};
pub use value::{ChanCap, Closure, Value, VmChannel, VmError, VmResult};
