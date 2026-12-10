//! # cadmium-chan
//!
//! The channel runtime underneath Cadmium. Everything in Cadmium is a channel:
//! variables are one-slot "latest" channels, workers are bound to channels, and
//! shared buffers travel between channels as reference-counted payloads.
//!
//! Invariants upheld by [`Channel`]:
//! * `capacity >= 1` always (a zero-capacity channel is a configuration error).
//! * `len() <= capacity` at every observable moment.
//! * `sent == received + dropped + len` (see [`Stats`]).
//! * Messages are delivered in FIFO order; a closed channel still drains
//!   already-queued messages before reporting `Closed`.

mod channel;
mod sched;

pub use channel::{
    Channel, Closed, Config, ConfigError, Encode, Overflow, RecvStatus, SendError, SendOutcome,
    Stats,
};
pub use sched::{Exec, Job, Latch, Scheduler, TaskHandle};
