/// A single IR / VM instruction.
///
/// The machine has an operand stack (which may hold channel references) and, per call
/// frame, a table of *cells*. A cell is a one-slot "latest" channel: this is how Cadmium
/// models variables without variable storage. All indices are `u32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instr {
    /// Push constant `consts[i]`.
    Const(u32),
    Pop,
    Dup,
    Swap,
    /// Pop a value, open a fresh cell channel holding it, bind it to cell slot `i`.
    OpenCell(u32),
    /// Push the latest value of cell `i` (peek the channel).
    LoadCell(u32),
    /// Pop a value and send it into cell `i` (overwriting the latest value).
    StoreCell(u32),
    /// Push a *reference to the cell channel itself* onto the stack.
    CellRef(u32),
    /// Convert a buffer on top of the stack to a shared (reference-counted) buffer.
    MarkShared,
    /// Move the value out of cell `i` if it is a move type (`Bytes`/`List`/`Map`), leaving the cell empty; otherwise peek.
    MoveCell(u32),
    /// Pop an object/namespace, push field `names[i]`.
    GetField(u32),
    /// Push the root `cadm` namespace object.
    LoadRoot,

    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Neg,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,

    Jump(u32),
    /// Pop; jump when falsy (null or false).
    JumpIfFalse(u32),
    /// Pop; jump when truthy.
    JumpIfTrue(u32),
    /// Peek: if top is null/false, pop it and jump; otherwise leave it for the capture binding.
    JumpIfNullOrFalse(u32),

    /// Call function `func` with `argc` stack arguments.
    Call { func: u32, argc: u32 },
    /// Call the builtin named `names[name]`.
    CallBuiltin { name: u32, argc: u32 },
    /// Method call: `argc` includes the receiver (first argument).
    CallMethod { name: u32, argc: u32 },
    /// Call a closure value located under `argc` arguments.
    CallValue(u32),
    /// Push a closure value for `func` that captures nothing.
    FuncRef(u32),
    /// Pop `ncap` cell references and build a closure over them.
    MakeClosure { func: u32, ncap: u32 },
    Ret,
}

impl Instr {
    pub fn jump_target(&self) -> Option<u32> {
        match *self {
            Instr::Jump(t) | Instr::JumpIfFalse(t) | Instr::JumpIfTrue(t) | Instr::JumpIfNullOrFalse(t) => Some(t),
            _ => None,
        }
    }

    /// Same instruction with its jump target replaced (identity for non-jumps).
    pub fn with_target(&self, t: u32) -> Instr {
        match *self {
            Instr::Jump(_) => Instr::Jump(t),
            Instr::JumpIfFalse(_) => Instr::JumpIfFalse(t),
            Instr::JumpIfTrue(_) => Instr::JumpIfTrue(t),
            Instr::JumpIfNullOrFalse(_) => Instr::JumpIfNullOrFalse(t),
            other => other,
        }
    }

    pub(crate) fn parts(&self) -> (u8, [u32; 2], usize) {
        use Instr::*;
        match *self {
            Const(a) => (0x01, [a, 0], 1),
            Pop => (0x02, [0, 0], 0),
            Dup => (0x03, [0, 0], 0),
            Swap => (0x04, [0, 0], 0),
            OpenCell(a) => (0x05, [a, 0], 1),
            LoadCell(a) => (0x06, [a, 0], 1),
            StoreCell(a) => (0x07, [a, 0], 1),
            CellRef(a) => (0x08, [a, 0], 1),
            MarkShared => (0x09, [0, 0], 0),
            MoveCell(a) => (0x0A, [a, 0], 1),
            GetField(a) => (0x0B, [a, 0], 1),
            LoadRoot => (0x0C, [0, 0], 0),
            Add => (0x10, [0, 0], 0),
            Sub => (0x11, [0, 0], 0),
            Mul => (0x12, [0, 0], 0),
            Div => (0x13, [0, 0], 0),
            Rem => (0x14, [0, 0], 0),
            Pow => (0x15, [0, 0], 0),
            Neg => (0x16, [0, 0], 0),
            Not => (0x17, [0, 0], 0),
            Eq => (0x18, [0, 0], 0),
            Ne => (0x19, [0, 0], 0),
            Lt => (0x1A, [0, 0], 0),
            Le => (0x1B, [0, 0], 0),
            Gt => (0x1C, [0, 0], 0),
            Ge => (0x1D, [0, 0], 0),
            Jump(a) => (0x20, [a, 0], 1),
            JumpIfFalse(a) => (0x21, [a, 0], 1),
            JumpIfTrue(a) => (0x22, [a, 0], 1),
            JumpIfNullOrFalse(a) => (0x23, [a, 0], 1),
            Call { func, argc } => (0x30, [func, argc], 2),
            CallBuiltin { name, argc } => (0x31, [name, argc], 2),
            CallMethod { name, argc } => (0x32, [name, argc], 2),
            CallValue(a) => (0x33, [a, 0], 1),
            FuncRef(a) => (0x34, [a, 0], 1),
            MakeClosure { func, ncap } => (0x35, [func, ncap], 2),
            Ret => (0x36, [0, 0], 0),
        }
    }

    pub(crate) fn operand_count(op: u8) -> Option<usize> {
        Some(match op {
            0x02 | 0x03 | 0x04 | 0x09 | 0x0C | 0x10..=0x1D | 0x36 => 0,
            0x01 | 0x05..=0x08 | 0x0A | 0x0B | 0x20..=0x23 | 0x33 | 0x34 => 1,
            0x30..=0x32 | 0x35 => 2,
            _ => return None,
        })
    }

    pub(crate) fn from_parts(op: u8, a: u32, b: u32) -> Option<Instr> {
        use Instr::*;
        Some(match op {
            0x01 => Const(a),
            0x02 => Pop,
            0x03 => Dup,
            0x04 => Swap,
            0x05 => OpenCell(a),
            0x06 => LoadCell(a),
            0x07 => StoreCell(a),
            0x08 => CellRef(a),
            0x09 => MarkShared,
            0x0A => MoveCell(a),
            0x0B => GetField(a),
            0x0C => LoadRoot,
            0x10 => Add,
            0x11 => Sub,
            0x12 => Mul,
            0x13 => Div,
            0x14 => Rem,
            0x15 => Pow,
            0x16 => Neg,
            0x17 => Not,
            0x18 => Eq,
            0x19 => Ne,
            0x1A => Lt,
            0x1B => Le,
            0x1C => Gt,
            0x1D => Ge,
            0x20 => Jump(a),
            0x21 => JumpIfFalse(a),
            0x22 => JumpIfTrue(a),
            0x23 => JumpIfNullOrFalse(a),
            0x30 => Call { func: a, argc: b },
            0x31 => CallBuiltin { name: a, argc: b },
            0x32 => CallMethod { name: a, argc: b },
            0x33 => CallValue(a),
            0x34 => FuncRef(a),
            0x35 => MakeClosure { func: a, ncap: b },
            0x36 => Ret,
            _ => return None,
        })
    }
}
