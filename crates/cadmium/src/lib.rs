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

mod cadm_stdlib;
pub use cadm_stdlib::install_cadm_stdlib;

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
    run_with_bootstraps(module, &[], cfg)
}

/// Runs one or more Cadmium stdlib/bootstrap scripts against a live Runtime before running `main_src`.
pub fn bootstrap_and_run(
    bootstrap_srcs: &[&str],
    main_src: &str,
    cfg: RuntimeConfig,
) -> Result<Arc<Runtime>, String> {
    let main_mod = compile(main_src)?;
    run_with_bootstraps(main_mod, bootstrap_srcs, cfg)
}

fn run_with_bootstraps(
    main_mod: Module,
    bootstrap_srcs: &[&str],
    cfg: RuntimeConfig,
) -> Result<Arc<Runtime>, String> {
    let rt = Runtime::new(main_mod, default_stdlib(), cfg).map_err(|e| e.to_string())?;
    if let Err(e) = install_cadm_stdlib(&rt) {
        rt.shutdown();
        return Err(e);
    }
    for src in bootstrap_srcs {
        let m = match compile(src) {
            Ok(m) => m,
            Err(e) => {
                rt.shutdown();
                return Err(e);
            }
        };
        if let Err(e) = rt.run_module(m) {
            rt.shutdown();
            return Err(e.to_string());
        }
    }
    let run_res = rt.run();
    let errs = rt.worker_errors();
    rt.shutdown();
    run_res.map_err(|e| e.to_string())?;
    if !errs.is_empty() {
        return Err(errs.join("; "));
    }
    Ok(rt)
}

fn initialized_stdlib_runtime() -> Result<Arc<Runtime>, String> {
    let empty = compile("")?;
    let rt = Runtime::new(empty, default_stdlib(), RuntimeConfig::default()).map_err(|e| e.to_string())?;
    install_cadm_stdlib(&rt)?;
    rt.shutdown();
    Ok(rt)
}

/// Hierarchical JSON description covering both Rust-backed and Cadmium-bootstrapped stdlib namespaces.
pub fn default_runtime_stdlib_json() -> String {
    initialized_stdlib_runtime()
        .map(|rt| rt.stdlib_to_json())
        .unwrap_or_else(|_| default_stdlib().to_json())
}

/// Lists all stdlib entries (`path`, `signature`, `doc`) covering both Rust-backed and Cadmium-bootstrapped namespaces.
pub fn default_runtime_stdlib_entries() -> Vec<(String, String, String)> {
    initialized_stdlib_runtime()
        .map(|rt| rt.stdlib_entries())
        .unwrap_or_else(|_| {
            default_stdlib()
                .iter()
                .into_iter()
                .map(|(p, b)| (p, b.sig.clone(), b.doc.clone()))
                .collect()
        })
}
