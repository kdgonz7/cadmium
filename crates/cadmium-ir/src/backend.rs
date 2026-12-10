//! Backends turn a verified [`Module`] into bytes of *some* format.
//!
//! The language's primary target is [`CadmiumVmBackend`]; implement [`Backend`] to target
//! anything else (another VM, a JSON dump, WebAssembly, ...).

use crate::{bytecode, Const, Instr, Module, VerifyError};
use std::fmt;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmitError {
    Invalid(VerifyError),
    Unsupported(String),
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EmitError::Invalid(e) => write!(f, "{e}"),
            EmitError::Unsupported(s) => write!(f, "unsupported by backend: {s}"),
        }
    }
}
impl std::error::Error for EmitError {}

pub trait Backend {
    /// Short identifier, e.g. `"cdmv"`.
    fn name(&self) -> &'static str;
    /// Conventional file extension for the output.
    fn extension(&self) -> &'static str;
    /// Verifies and emits. Implementations should call [`Module::verify`] first.
    fn emit(&self, module: &Module) -> Result<Vec<u8>, EmitError>;
}

/// The primary backend: binary bytecode the Cadmium VM can load.
pub struct CadmiumVmBackend;

impl Backend for CadmiumVmBackend {
    fn name(&self) -> &'static str {
        "cdmv"
    }
    fn extension(&self) -> &'static str {
        "cdmv"
    }
    fn emit(&self, m: &Module) -> Result<Vec<u8>, EmitError> {
        m.verify().map_err(EmitError::Invalid)?;
        Ok(bytecode::encode(m))
    }
}

/// Human-readable disassembly.
pub struct TextBackend;

impl Backend for TextBackend {
    fn name(&self) -> &'static str {
        "text"
    }
    fn extension(&self) -> &'static str {
        "cdma"
    }
    fn emit(&self, m: &Module) -> Result<Vec<u8>, EmitError> {
        m.verify().map_err(EmitError::Invalid)?;
        let mut s = String::new();
        if !m.features.is_empty() {
            let _ = writeln!(s, "; features: {}", m.features.join(", "));
        }
        for (fi, f) in m.functions.iter().enumerate() {
            let _ = writeln!(
                s,
                "fn#{fi} {} (arity={}, cells={}, captures={:?}){}",
                f.name,
                f.arity,
                f.ncells,
                f.capture_slots,
                if fi as u32 == m.entry { " [entry]" } else { "" }
            );
            for (pc, i) in f.code.iter().enumerate() {
                let note = match *i {
                    Instr::Const(c) => format!("  ; {}", show_const(&m.consts[c as usize])),
                    Instr::CallBuiltin { name, .. } | Instr::CallMethod { name, .. } | Instr::GetField(name) => {
                        format!("  ; {}", m.names[name as usize])
                    }
                    Instr::Call { func, .. } | Instr::FuncRef(func) | Instr::MakeClosure { func, .. } => {
                        format!("  ; {}", m.functions[func as usize].name)
                    }
                    _ => String::new(),
                };
                let _ = writeln!(s, "  {pc:04} {i:?}{note}");
            }
        }
        Ok(s.into_bytes())
    }
}

fn show_const(c: &Const) -> String {
    match c {
        Const::Str(s) => format!("{s:?}"),
        Const::Bytes(b) => format!("b{:?}", String::from_utf8_lossy(b)),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Function;

    fn m() -> Module {
        Module {
            consts: vec![Const::Str("hi".into())],
            names: vec!["println".into()],
            functions: vec![Function {
                name: "<main>".into(),
                arity: 0,
                ncells: 0,
                capture_slots: vec![],
                code: vec![Instr::Const(0), Instr::CallBuiltin { name: 0, argc: 1 }, Instr::Pop, Instr::Const(0), Instr::Ret],
            }],
            entry: 0,
            features: vec![],
        }
    }

    #[test]
    fn vm_backend_emits_decodable_bytecode() {
        let b = CadmiumVmBackend.emit(&m()).unwrap();
        assert_eq!(bytecode::decode(&b).unwrap(), m());
        assert_eq!(CadmiumVmBackend.name(), "cdmv");
    }

    #[test]
    fn text_backend_annotates() {
        let t = String::from_utf8(TextBackend.emit(&m()).unwrap()).unwrap();
        assert!(t.contains("[entry]"));
        assert!(t.contains("; \"hi\""));
        assert!(t.contains("; println"));
    }

    #[test]
    fn backends_refuse_invalid_modules() {
        let mut bad = m();
        bad.functions[0].code = vec![Instr::Pop];
        assert!(CadmiumVmBackend.emit(&bad).is_err());
        assert!(TextBackend.emit(&bad).is_err());
    }
}
