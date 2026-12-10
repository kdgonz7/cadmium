use cadmium_ir::Module;
use cadmium_vm::Runtime;
use std::sync::{Arc, OnceLock};

const MODULES: &[(&str, &str)] = &[
    ("sync", include_str!("stdlib/sync.cadm")),
    ("context", include_str!("stdlib/context.cadm")),
    ("iter", include_str!("stdlib/iter.cadm")),
    ("result", include_str!("stdlib/result.cadm")),
    ("strings", include_str!("stdlib/strings.cadm")),
    ("flow", include_str!("stdlib/flow.cadm")),
];

static COMPILED_STDLIB: OnceLock<Vec<(&'static str, Module)>> = OnceLock::new();

fn compiled_modules() -> &'static [(&'static str, Module)] {
    COMPILED_STDLIB.get_or_init(|| {
        MODULES
            .iter()
            .map(|(name, src)| {
                let m = cadmium_lang::compile(src)
                    .unwrap_or_else(|e| panic!("failed to compile embedded stdlib `{name}.cadm`: {e}"));
                (*name, m)
            })
            .collect()
    })
}

/// Runs the Cadmium-implemented Go-style standard library modules against `rt`.
pub fn install_cadm_stdlib(rt: &Arc<Runtime>) -> Result<(), String> {
    for (name, m) in compiled_modules() {
        rt.run_module(m.clone())
            .map_err(|e| format!("failed to bootstrap stdlib `{name}`: {e}"))?;
    }
    Ok(())
}
