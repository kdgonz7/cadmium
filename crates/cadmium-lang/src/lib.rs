//! # cadmium-lang
//!
//! The Cadmium front end: [`lexer`] → [`parser`] (recursive descent / precedence climbing)
//! → [`opt`] (constant folding) → [`codegen`] (emits `cadmium-ir` through a `ModuleBuilder`).
//!
//! In Cadmium there are no variable slots: `let` opens a one-slot *cell channel*, names are
//! resolved at compile time to references to those channels, and closures capture the
//! channels themselves (so captured variables are genuinely shared).

pub mod ast;
pub mod codegen;
pub mod error;
pub mod lexer;
pub mod opt;
pub mod parser;

pub use codegen::{compile, compile_program, KNOWN_FEATURES};
pub use error::CompileError;
pub use parser::parse;
