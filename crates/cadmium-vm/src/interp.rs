//! The interpreter: one `Interp` per OS thread of execution (main or a worker).

use crate::ops;
use crate::runtime::{Runtime, WorkerState};
use crate::stdlib::Ctx;
use crate::value::{Closure, Value, VmChannel, VmError, VmResult};
use cadmium_ir::Instr;
use std::sync::Arc;

struct Frame {
    func: u32,
    pc: usize,
    base: usize,
    /// Cell slots: each variable is a one-slot channel.
    cells: Vec<Option<Arc<VmChannel>>>,
}

pub struct Interp {
    rt: Arc<Runtime>,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    current: Option<Arc<VmChannel>>,
    worker: Option<Arc<WorkerState>>,
}

impl Interp {
    pub fn new(rt: Arc<Runtime>, current: Option<Arc<VmChannel>>, worker: Option<Arc<WorkerState>>) -> Interp {
        Interp { rt, stack: Vec::with_capacity(64), frames: Vec::with_capacity(16), current, worker }
    }

    /// Runs `func` to completion and returns its value. `captures` fill the function's capture slots.
    pub fn run_function(&mut self, func: u32, args: Vec<Value>, captures: &[Arc<VmChannel>]) -> VmResult<Value> {
        self.push_frame(func, args, captures)?;
        match self.exec() {
            Err(VmError::Runtime(m)) => {
                let (name, pc) = match self.frames.last() {
                    Some(f) => (self.rt.module.functions[f.func as usize].name.clone(), f.pc.saturating_sub(1)),
                    None => ("?".into(), 0),
                };
                Err(VmError::Runtime(format!("{m} (in {name}, instruction {pc})")))
            }
            other => other,
        }
    }

    fn push_frame(&mut self, func: u32, args: Vec<Value>, captures: &[Arc<VmChannel>]) -> VmResult<()> {
        if self.frames.len() >= self.rt.cfg.max_frames {
            return Err(VmError::rt("stack overflow (call depth limit reached)"));
        }
        let f = &self.rt.module.functions[func as usize];
        if f.arity as usize != args.len() {
            return Err(VmError::rt(format!("`{}` expects {} argument(s), got {}", f.name, f.arity, args.len())));
        }
        let mut cells: Vec<Option<Arc<VmChannel>>> = vec![None; f.ncells as usize];
        for (i, a) in args.into_iter().enumerate() {
            cells[i] = Some(VmChannel::cell(a));
        }
        for (slot, cap) in f.capture_slots.iter().zip(captures.iter()) {
            cells[*slot as usize] = Some(cap.clone());
        }
        self.frames.push(Frame { func, pc: 0, base: self.stack.len(), cells });
        Ok(())
    }

    fn pop(&mut self) -> VmResult<Value> {
        self.stack.pop().ok_or_else(|| VmError::rt("operand stack underflow (malformed bytecode)"))
    }

    fn pop_n(&mut self, n: usize) -> VmResult<Vec<Value>> {
        let len = self.stack.len();
        let base = self.frames.last().map(|f| f.base).unwrap_or(0);
        if len < base + n {
            return Err(VmError::rt("operand stack underflow (malformed bytecode)"));
        }
        Ok(self.stack.split_off(len - n))
    }

    fn cell(&self, idx: u32) -> VmResult<&Arc<VmChannel>> {
        self.frames
            .last()
            .and_then(|f| f.cells.get(idx as usize))
            .and_then(|c| c.as_ref())
            .ok_or_else(|| VmError::rt("use of an unopened variable"))
    }

    fn exec(&mut self) -> VmResult<Value> {
        let rt = self.rt.clone();
        loop {
            let (instr, _) = {
                let fr = self.frames.last_mut().expect("no frame");
                let code = &rt.module.functions[fr.func as usize].code;
                let i = *code.get(fr.pc).ok_or_else(|| VmError::rt("fell off the end of a function"))?;
                fr.pc += 1;
                (i, ())
            };
            match instr {
                Instr::Const(c) => self.stack.push(rt.consts[c as usize].clone()),
                Instr::Pop => {
                    self.pop()?;
                }
                Instr::Dup => {
                    let v = self.stack.last().cloned().ok_or_else(|| VmError::rt("operand stack underflow"))?;
                    self.stack.push(v);
                }
                Instr::Swap => {
                    let n = self.stack.len();
                    if n < 2 {
                        return Err(VmError::rt("operand stack underflow"));
                    }
                    self.stack.swap(n - 1, n - 2);
                }
                Instr::OpenCell(i) => {
                    let v = self.pop()?;
                    let fr = self.frames.last_mut().unwrap();
                    fr.cells[i as usize] = Some(VmChannel::cell(v));
                }
                Instr::LoadCell(i) => {
                    let v = self.cell(i)?.chan.peek().ok_or_else(|| VmError::rt("use of moved value"))?;
                    self.stack.push(v);
                }
                Instr::MoveCell(i) => {
                    let cell = self.cell(i)?;
                    let v = cell.chan.peek().ok_or_else(|| VmError::rt("use of moved value"))?;
                    if v.is_move_type() {
                        let _ = cell.chan.try_recv();
                    }
                    self.stack.push(v);
                }
                Instr::StoreCell(i) => {
                    let v = self.pop()?;
                    let c = self.cell(i)?;
                    let _ = c.chan.send(v);
                }
                Instr::CellRef(i) => {
                    let c = self.cell(i)?.clone();
                    self.stack.push(Value::chan(c));
                }
                Instr::MarkShared => {
                    let v = self.pop()?;
                    self.stack.push(match v {
                        Value::Bytes(b) | Value::Shared(b) => Value::Shared(b),
                        other => return Err(VmError::rt(format!("only buffers can be shared, got {}", other.type_name()))),
                    });
                }
                Instr::GetField(_) | Instr::LoadRoot => {
                    return Err(VmError::rt("object/namespace opcodes not yet wired"));
                }
                Instr::Add | Instr::Sub | Instr::Mul | Instr::Div | Instr::Rem | Instr::Pow | Instr::Eq | Instr::Ne
                | Instr::Lt | Instr::Le | Instr::Gt | Instr::Ge => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.stack.push(ops::binary(instr, a, b)?);
                }
                Instr::Neg => {
                    let v = self.pop()?;
                    self.stack.push(ops::negate(v)?);
                }
                Instr::Not => {
                    let v = self.pop()?;
                    self.stack.push(Value::Bool(!v.truthy()));
                }
                Instr::Jump(t) => self.frames.last_mut().unwrap().pc = t as usize,
                Instr::JumpIfFalse(t) => {
                    if !self.pop()?.truthy() {
                        self.frames.last_mut().unwrap().pc = t as usize;
                    }
                }
                Instr::JumpIfTrue(t) => {
                    if self.pop()?.truthy() {
                        self.frames.last_mut().unwrap().pc = t as usize;
                    }
                }
                Instr::JumpIfNullOrFalse(t) => {
                    let falsy = !self.stack.last().ok_or_else(|| VmError::rt("operand stack underflow"))?.truthy();
                    if falsy {
                        self.stack.pop();
                        self.frames.last_mut().unwrap().pc = t as usize;
                    }
                }
                Instr::Call { func, argc } => {
                    let args = self.pop_n(argc as usize)?;
                    self.push_frame(func, args, &[])?;
                }
                Instr::CallValue(argc) => {
                    let args = self.pop_n(argc as usize)?;
                    match self.pop()? {
                        Value::Closure(c) => {
                            let caps = c.captures.clone();
                            self.push_frame(c.func, args, &caps)?;
                        }
                        other => return Err(VmError::rt(format!("cannot call a value of type {}", other.type_name()))),
                    }
                }
                Instr::FuncRef(f) => self.stack.push(Value::Closure(Arc::new(Closure { func: f, captures: vec![] }))),
                Instr::MakeClosure { func, ncap } => {
                    let caps = self.pop_n(ncap as usize)?;
                    let mut chans = Vec::with_capacity(caps.len());
                    for c in caps {
                        match c {
                            Value::Chan(ch, _) => chans.push(ch),
                            _ => return Err(VmError::rt("closure capture is not a channel reference")),
                        }
                    }
                    self.stack.push(Value::Closure(Arc::new(Closure { func, captures: chans })));
                }
                Instr::CallBuiltin { name, argc } => {
                    let args = self.pop_n(argc as usize)?;
                    let b = rt.resolved[name as usize].as_ref().ok_or_else(|| VmError::rt("unresolved builtin"))?;
                    let v = {
                        let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                        (b.f)(&mut ctx, &args)?
                    };
                    self.stack.push(v);
                }
                Instr::CallMethod { name, argc } => {
                    let args = self.pop_n(argc as usize)?;
                    let mname = &rt.module.names[name as usize];
                    let qualified = format!("{}.{}", args[0].type_name(), mname);
                    let b = rt.stdlib.get(&qualified).ok_or_else(|| {
                        VmError::rt(format!("no method `{mname}` on a value of type {}", args[0].type_name()))
                    })?;
                    if !b.arity.accepts(args.len()) {
                        return Err(VmError::rt(format!("`{qualified}` takes {}, got {}", b.arity, args.len())));
                    }
                    let v = {
                        let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                        (b.f)(&mut ctx, &args)?
                    };
                    self.stack.push(v);
                }
                Instr::Ret => {
                    let v = self.pop()?;
                    let fr = self.frames.pop().unwrap();
                    self.stack.truncate(fr.base);
                    if self.frames.is_empty() {
                        return Ok(v);
                    }
                    self.stack.push(v);
                }
            }
        }
    }
}
