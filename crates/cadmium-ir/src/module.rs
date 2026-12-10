use crate::Instr;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub arity: u32,
    /// Number of cell slots a frame of this function needs.
    pub ncells: u32,
    /// Cell slots that receive the closure's captured cell channels, in capture order.
    pub capture_slots: Vec<u32>,
    pub code: Vec<Instr>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Module {
    pub consts: Vec<Const>,
    /// Builtin / method names referenced by `CallBuiltin` and `CallMethod`.
    pub names: Vec<String>,
    pub functions: Vec<Function>,
    pub entry: u32,
    /// Language features enabled via `#[cadm_enable(..)]`.
    pub features: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError(pub String);

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid module: {}", self.0)
    }
}
impl std::error::Error for VerifyError {}

impl Module {
    pub fn has_feature(&self, f: &str) -> bool {
        self.features.iter().any(|x| x == f)
    }

    /// Checks the structural invariants relied upon by backends and the VM:
    /// valid entry, in-range operands, in-range jump targets, matching call arities,
    /// matching closure capture counts, every function ends in `Ret`.
    pub fn verify(&self) -> Result<(), VerifyError> {
        let err = |m: String| Err(VerifyError(m));
        let entry = match self.functions.get(self.entry as usize) {
            Some(f) => f,
            None => return err(format!("entry function {} does not exist", self.entry)),
        };
        if entry.arity != 0 {
            return err("entry function must take no arguments".into());
        }
        for (fi, f) in self.functions.iter().enumerate() {
            let at = |pc: usize| format!("{}#{} pc={}", f.name, fi, pc);
            if f.arity > f.ncells {
                return err(format!("{}: arity exceeds cell count", f.name));
            }
            let mut seen = std::collections::HashSet::new();
            for s in &f.capture_slots {
                if *s >= f.ncells || *s < f.arity || !seen.insert(*s) {
                    return err(format!("{}: bad capture slot {}", f.name, s));
                }
            }
            match f.code.last() {
                Some(Instr::Ret) => {}
                _ => return err(format!("{}: code must end with Ret", f.name)),
            }
            let len = f.code.len() as u32;
            for (pc, i) in f.code.iter().enumerate() {
                if let Some(t) = i.jump_target() {
                    if t >= len {
                        return err(format!("{}: jump target {} out of range", at(pc), t));
                    }
                }
                match *i {
                    Instr::Const(c) if c as usize >= self.consts.len() => {
                        return err(format!("{}: const {} out of range", at(pc), c))
                    }
                    Instr::OpenCell(c) | Instr::LoadCell(c) | Instr::StoreCell(c) | Instr::CellRef(c) | Instr::MoveCell(c)
                        if c >= f.ncells =>
                    {
                        return err(format!("{}: cell {} out of range", at(pc), c))
                    }
                    Instr::CallBuiltin { name, .. } | Instr::CallMethod { name, .. } | Instr::GetField(name)
                        if name as usize >= self.names.len() =>
                    {
                        return err(format!("{}: name {} out of range", at(pc), name))
                    }
                    Instr::CallMethod { argc, .. } if argc == 0 => {
                        return err(format!("{}: method call needs a receiver", at(pc)))
                    }
                    Instr::Call { func, argc } => match self.functions.get(func as usize) {
                        None => return err(format!("{}: function {} out of range", at(pc), func)),
                        Some(t) if t.arity != argc => {
                            return err(format!("{}: call to {} with {} args, expected {}", at(pc), t.name, argc, t.arity))
                        }
                        Some(t) if !t.capture_slots.is_empty() => {
                            return err(format!("{}: direct call to capturing function {}", at(pc), t.name))
                        }
                        _ => {}
                    },
                    Instr::FuncRef(func) => match self.functions.get(func as usize) {
                        None => return err(format!("{}: function {} out of range", at(pc), func)),
                        Some(t) if !t.capture_slots.is_empty() => {
                            return err(format!("{}: FuncRef to capturing function {}", at(pc), t.name))
                        }
                        _ => {}
                    },
                    Instr::MakeClosure { func, ncap } => match self.functions.get(func as usize) {
                        None => return err(format!("{}: function {} out of range", at(pc), func)),
                        Some(t) if t.capture_slots.len() as u32 != ncap => {
                            return err(format!("{}: closure captures {} cells, function wants {}", at(pc), ncap, t.capture_slots.len()))
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
