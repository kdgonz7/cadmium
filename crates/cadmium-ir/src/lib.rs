//! # cadmium-ir
//!
//! The instruction-level intermediate representation of Cadmium.
//!
//! * [`Instr`] / [`Module`] / [`Function`]: the IR itself.
//! * [`builder`]: `ModuleBuilder` / `FunctionBuilder`, the object that *intakes* instructions
//!   (via [`InstructionSink`]) with label resolution.
//! * [`Module::verify`]: structural invariants every backend and the VM can rely on.
//! * [`backend`]: the [`Backend`] trait (emit any format) with two implementations:
//!   the primary `CadmiumVmBackend` (binary `CDMV` bytecode) and a `TextBackend` disassembler.

pub mod backend;
pub mod builder;
pub mod bytecode;
mod instr;
mod module;

pub use backend::{Backend, CadmiumVmBackend, EmitError, TextBackend};
pub use builder::{BuildError, FunctionBuilder, InstructionSink, Label, ModuleBuilder};
pub use instr::Instr;
pub use module::{Const, Function, Module, VerifyError};
