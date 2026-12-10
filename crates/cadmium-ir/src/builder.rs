use crate::{Const, Function, Instr, Module, VerifyError};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    UnboundLabel(usize),
    LabelBoundTwice(usize),
    Verify(VerifyError),
    MissingFunction(u32),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::UnboundLabel(l) => write!(f, "label {l} was never bound"),
            BuildError::LabelBoundTwice(l) => write!(f, "label {l} bound twice"),
            BuildError::Verify(e) => write!(f, "{e}"),
            BuildError::MissingFunction(i) => write!(f, "reserved function {i} was never defined"),
        }
    }
}
impl std::error::Error for BuildError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(usize);

/// Anything that accepts a stream of instructions.
pub trait InstructionSink {
    fn emit(&mut self, i: Instr);
    /// Index the next emitted instruction will get.
    fn position(&self) -> u32;
}

pub struct FunctionBuilder {
    name: String,
    arity: u32,
    ncells: u32,
    capture_slots: Vec<u32>,
    code: Vec<Instr>,
    labels: Vec<Option<u32>>,
    fixups: Vec<(usize, Label)>,
    bind_error: Option<usize>,
}

impl InstructionSink for FunctionBuilder {
    fn emit(&mut self, i: Instr) {
        self.code.push(i);
    }
    fn position(&self) -> u32 {
        self.code.len() as u32
    }
}

impl FunctionBuilder {
    /// Parameters occupy cell slots `0..arity`.
    pub fn new(name: impl Into<String>, arity: u32) -> Self {
        FunctionBuilder {
            name: name.into(),
            arity,
            ncells: arity,
            capture_slots: vec![],
            code: vec![],
            labels: vec![],
            fixups: vec![],
            bind_error: None,
        }
    }

    pub fn alloc_cell(&mut self) -> u32 {
        let c = self.ncells;
        self.ncells += 1;
        c
    }

    /// Allocates a cell slot that receives a captured channel.
    pub fn alloc_capture(&mut self) -> u32 {
        let c = self.alloc_cell();
        self.capture_slots.push(c);
        c
    }

    pub fn new_label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    pub fn bind(&mut self, l: Label) {
        if self.labels[l.0].is_some() {
            self.bind_error.get_or_insert(l.0);
        }
        self.labels[l.0] = Some(self.code.len() as u32);
    }

    /// Emits a jump-type instruction (any `Instr` with a target) to `l`.
    pub fn emit_jump(&mut self, template: Instr, l: Label) {
        debug_assert!(template.jump_target().is_some(), "not a jump instruction");
        self.fixups.push((self.code.len(), l));
        self.code.push(template);
    }

    pub fn is_terminated(&self) -> bool {
        matches!(self.code.last(), Some(Instr::Ret))
    }

    pub fn finish(mut self) -> Result<Function, BuildError> {
        if let Some(l) = self.bind_error {
            return Err(BuildError::LabelBoundTwice(l));
        }
        for (pos, l) in &self.fixups {
            let t = self.labels[l.0].ok_or(BuildError::UnboundLabel(l.0))?;
            self.code[*pos] = self.code[*pos].with_target(t);
        }
        Ok(Function {
            name: self.name,
            arity: self.arity,
            ncells: self.ncells,
            capture_slots: self.capture_slots,
            code: self.code,
        })
    }
}

#[derive(Default)]
pub struct ModuleBuilder {
    consts: Vec<Const>,
    names: Vec<String>,
    functions: Vec<Option<Function>>,
    features: Vec<String>,
}

impl ModuleBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns a constant (floats compare by bit pattern).
    pub fn constant(&mut self, c: Const) -> u32 {
        let same = |a: &Const| match (a, &c) {
            (Const::Float(x), Const::Float(y)) => x.to_bits() == y.to_bits(),
            _ => a == &c,
        };
        if let Some(i) = self.consts.iter().position(same) {
            return i as u32;
        }
        self.consts.push(c);
        (self.consts.len() - 1) as u32
    }

    pub fn name(&mut self, n: &str) -> u32 {
        if let Some(i) = self.names.iter().position(|x| x == n) {
            return i as u32;
        }
        self.names.push(n.to_string());
        (self.names.len() - 1) as u32
    }

    pub fn feature(&mut self, f: &str) {
        if !self.features.iter().any(|x| x == f) {
            self.features.push(f.to_string());
        }
    }

    /// Reserves an index so functions can refer to each other before being defined.
    pub fn reserve_function(&mut self) -> u32 {
        self.functions.push(None);
        (self.functions.len() - 1) as u32
    }

    pub fn define_function(&mut self, idx: u32, f: Function) {
        self.functions[idx as usize] = Some(f);
    }

    pub fn add_function(&mut self, f: Function) -> u32 {
        self.functions.push(Some(f));
        (self.functions.len() - 1) as u32
    }

    pub fn finish(self, entry: u32) -> Result<Module, BuildError> {
        let mut functions = Vec::with_capacity(self.functions.len());
        for (i, f) in self.functions.into_iter().enumerate() {
            functions.push(f.ok_or(BuildError::MissingFunction(i as u32))?);
        }
        let m = Module { consts: self.consts, names: self.names, functions, entry, features: self.features };
        m.verify().map_err(BuildError::Verify)?;
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny(code: Vec<Instr>) -> Module {
        Module {
            consts: vec![Const::Null],
            names: vec![],
            functions: vec![Function { name: "main".into(), arity: 0, ncells: 1, capture_slots: vec![], code }],
            entry: 0,
            features: vec![],
        }
    }

    #[test]
    fn labels_resolve_forward_and_backward() {
        let mut f = FunctionBuilder::new("main", 0);
        let top = f.new_label();
        let end = f.new_label();
        f.bind(top);
        f.emit_jump(Instr::JumpIfFalse(0), end);
        f.emit_jump(Instr::Jump(0), top);
        f.bind(end);
        f.emit(Instr::Ret);
        let func = f.finish().unwrap();
        assert_eq!(func.code, vec![Instr::JumpIfFalse(2), Instr::Jump(0), Instr::Ret]);
    }

    #[test]
    fn unbound_and_double_bound_labels_fail() {
        let mut f = FunctionBuilder::new("m", 0);
        let l = f.new_label();
        f.emit_jump(Instr::Jump(0), l);
        f.emit(Instr::Ret);
        assert_eq!(f.finish().unwrap_err(), BuildError::UnboundLabel(0));

        let mut f = FunctionBuilder::new("m", 0);
        let l = f.new_label();
        f.bind(l);
        f.bind(l);
        f.emit(Instr::Ret);
        assert_eq!(f.finish().unwrap_err(), BuildError::LabelBoundTwice(0));
    }

    #[test]
    fn constants_and_names_are_interned() {
        let mut m = ModuleBuilder::new();
        assert_eq!(m.constant(Const::Int(1)), m.constant(Const::Int(1)));
        assert_ne!(m.constant(Const::Int(1)), m.constant(Const::Int(2)));
        assert_eq!(m.constant(Const::Float(f64::NAN)), m.constant(Const::Float(f64::NAN)));
        assert_eq!(m.name("a"), m.name("a"));
    }

    #[test]
    fn capture_slots_follow_params() {
        let mut f = FunctionBuilder::new("c", 2);
        assert_eq!(f.alloc_capture(), 2);
        assert_eq!(f.alloc_cell(), 3);
        f.emit(Instr::Ret);
        let func = f.finish().unwrap();
        assert_eq!(func.capture_slots, vec![2]);
        assert_eq!(func.ncells, 4);
    }

    #[test]
    fn reserved_function_must_be_defined() {
        let mut m = ModuleBuilder::new();
        let i = m.reserve_function();
        assert_eq!(m.finish(i).unwrap_err(), BuildError::MissingFunction(0));
    }

    #[test]
    fn verify_rejects_bad_modules() {
        assert!(tiny(vec![Instr::Const(0), Instr::Ret]).verify().is_ok());
        assert!(tiny(vec![Instr::Const(5), Instr::Ret]).verify().is_err(), "const range");
        assert!(tiny(vec![Instr::Jump(9), Instr::Ret]).verify().is_err(), "jump range");
        assert!(tiny(vec![Instr::Const(0)]).verify().is_err(), "must end in Ret");
        assert!(tiny(vec![Instr::LoadCell(1), Instr::Ret]).verify().is_err(), "cell range");
        assert!(tiny(vec![Instr::Call { func: 3, argc: 0 }, Instr::Ret]).verify().is_err());
        assert!(tiny(vec![Instr::CallBuiltin { name: 0, argc: 0 }, Instr::Ret]).verify().is_err());
        assert!(tiny(vec![]).verify().is_err(), "empty code");
        let mut m = tiny(vec![Instr::Ret]);
        m.entry = 4;
        assert!(m.verify().is_err());
    }

    #[test]
    fn verify_checks_call_arity_and_closure_captures() {
        let mut m = tiny(vec![Instr::Call { func: 1, argc: 0 }, Instr::Ret]);
        m.functions.push(Function { name: "f".into(), arity: 1, ncells: 1, capture_slots: vec![], code: vec![Instr::Ret] });
        assert!(m.verify().is_err(), "arity mismatch");
        m.functions[0].code = vec![Instr::MakeClosure { func: 1, ncap: 1 }, Instr::Ret];
        assert!(m.verify().is_err(), "capture mismatch");
        m.functions[0].code = vec![Instr::Const(0), Instr::Call { func: 1, argc: 1 }, Instr::Ret];
        assert!(m.verify().is_ok());
    }
}
