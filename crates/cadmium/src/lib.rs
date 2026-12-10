//! # cadmium
//!
//! Umbrella crate for the Cadmium channel-only programming language.
//! Combines the channel runtime (`cadmium-chan`), intermediate representation and
//! bytecode backends (`cadmium-ir`), frontend (`cadmium-lang`), virtual machine and
//! extensible standard library (`cadmium-vm`), and parallel INI parser (`cadmium-ini`).

pub use cadmium_chan as chan;
pub use cadmium_ini as ini;
pub use cadmium_ir as ir;
pub use cadmium_lang as lang;
pub use cadmium_vm as vm;

use cadmium_ir::{Backend, CadmiumVmBackend, Module, TextBackend};
use cadmium_vm::{Runtime, RuntimeConfig, Stdlib};
use std::sync::Arc;

/// Returns the full default standard library, including `IniModule`.
pub fn default_stdlib() -> Stdlib {
    let mut lib = Stdlib::with_defaults();
    lib.install(&cadmium_ini::IniModule);
    lib
}

pub fn compile(src: &str) -> Result<Module, String> {
    cadmium_lang::compile(src).map_err(|e| e.to_string())
}

pub fn compile_to_bytecode(src: &str) -> Result<Vec<u8>, String> {
    let module = compile(src)?;
    CadmiumVmBackend.emit(&module).map_err(|e| e.to_string())
}

pub fn disassemble(src: &str) -> Result<String, String> {
    let module = compile(src)?;
    let bytes = TextBackend.emit(&module).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub fn run_source(src: &str, cfg: RuntimeConfig) -> Result<Arc<Runtime>, String> {
    let module = compile(src)?;
    run_module(module, cfg)
}

pub fn run_bytecode(bytes: &[u8], cfg: RuntimeConfig) -> Result<Arc<Runtime>, String> {
    let module = cadmium_ir::bytecode::decode(bytes).map_err(|e| e.to_string())?;
    run_module(module, cfg)
}

pub fn run_module(module: Module, cfg: RuntimeConfig) -> Result<Arc<Runtime>, String> {
    let rt = Runtime::new(module, default_stdlib(), cfg).map_err(|e| e.to_string())?;
    rt.run().map_err(|e| e.to_string())?;
    let errs = rt.worker_errors();
    if !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(rt)
}

/// Runs one or more Cadmium stdlib/bootstrap scripts against a live Runtime before running `main_src`.
pub fn bootstrap_and_run(
    bootstrap_srcs: &[&str],
    main_src: &str,
    cfg: RuntimeConfig,
) -> Result<Arc<Runtime>, String> {
    let main_mod = compile(main_src)?;
    let rt = Runtime::new(main_mod, default_stdlib(), cfg).map_err(|e| e.to_string())?;
    for src in bootstrap_srcs {
        let m = compile(src)?;
        rt.run_module(m).map_err(|e| e.to_string())?;
    }
    rt.run().map_err(|e| e.to_string())?;
    let errs = rt.worker_errors();
    if !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(rt)
}
