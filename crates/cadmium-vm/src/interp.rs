//! The interpreter: one `Interp` per OS thread of execution (main or a worker).

use crate::ops;
use crate::runtime::{CodeUnit, Runtime, WorkerState};
use crate::stdlib::Ctx;
use crate::value::{Closure, NamespaceObj, Value, VmChannel, VmError, VmResult};
use cadmium_ir::Instr;
use std::sync::Arc;

struct Frame {
    unit: Arc<CodeUnit>,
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

    pub fn run_function(&mut self, func: u32, args: Vec<Value>, captures: &[Arc<VmChannel>]) -> VmResult<Value> {
        self.run_function_in(self.rt.main_unit.clone(), func, args, captures)
    }

    pub fn run_closure(&mut self, closure: &Closure, args: Vec<Value>) -> VmResult<Value> {
        let unit = closure.unit.clone().unwrap_or_else(|| self.rt.main_unit.clone());
        self.run_function_in(unit, closure.func, args, &closure.captures)
    }

    /// Runs `func` inside `unit` to completion and returns its value.
    pub fn run_function_in(
        &mut self,
        unit: Arc<CodeUnit>,
        func: u32,
        args: Vec<Value>,
        captures: &[Arc<VmChannel>],
    ) -> VmResult<Value> {
        self.push_frame(unit, func, args, captures)?;
        match self.exec() {
            Err(VmError::Runtime(m)) => {
                let (name, pc) = match self.frames.last() {
                    Some(f) => (f.unit.module.functions[f.func as usize].name.clone(), f.pc.saturating_sub(1)),
                    None => ("?".into(), 0),
                };
                Err(VmError::Runtime(format!("{m} (in {name}, instruction {pc})")))
            }
            other => other,
        }
    }

    fn push_frame(
        &mut self,
        unit: Arc<CodeUnit>,
        func: u32,
        args: Vec<Value>,
        captures: &[Arc<VmChannel>],
    ) -> VmResult<()> {
        if self.frames.len() >= self.rt.cfg.max_frames {
            return Err(VmError::rt("stack overflow (call depth limit reached)"));
        }
        let f = &unit.module.functions[func as usize];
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
        self.frames.push(Frame { unit, func, pc: 0, base: self.stack.len(), cells });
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

    fn current_unit(&self) -> &Arc<CodeUnit> {
        &self.frames.last().expect("no frame").unit
    }

    fn exec(&mut self) -> VmResult<Value> {
        let rt = self.rt.clone();
        loop {
            let (instr, unit) = {
                let fr = self.frames.last_mut().expect("no frame");
                let code = &fr.unit.module.functions[fr.func as usize].code;
                let i = *code.get(fr.pc).ok_or_else(|| VmError::rt("fell off the end of a function"))?;
                fr.pc += 1;
                (i, fr.unit.clone())
            };
            match instr {
                Instr::Const(c) => self.stack.push(unit.consts[c as usize].clone()),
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
                Instr::GetField(name) => {
                    let obj = self.pop()?;
                    let field = &unit.module.names[name as usize];
                    let val = match &obj {
                        Value::Namespace(ns) => ns
                            .members
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(field)
                            .cloned()
                            .ok_or_else(|| {
                                VmError::rt(format!("unknown builtin `{field}` in namespace `{}`", ns.full_path))
                            })?,
                        Value::Map(m) => m.get(field).cloned().unwrap_or(Value::Null),
                        other => {
                            return Err(VmError::rt(format!(
                                "cannot access field `{field}` on {}",
                                other.type_name()
                            )))
                        }
                    };
                    self.stack.push(val);
                }
                Instr::LoadRoot => {
                    self.stack.push(Value::Namespace(rt.root.clone()));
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
                    let u = self.current_unit().clone();
                    self.push_frame(u, func, args, &[])?;
                }
                Instr::CallValue(argc) => {
                    let args = self.pop_n(argc as usize)?;
                    match self.pop()? {
                        Value::Closure(c) => {
                            let target_unit = c.unit.clone().unwrap_or_else(|| rt.main_unit.clone());
                            self.push_frame(target_unit, c.func, args, &c.captures)?;
                        }
                        Value::NativeFn(b) => {
                            if !b.arity.accepts(args.len()) {
                                return Err(VmError::rt(format!(
                                    "`{}` takes {}, got {}",
                                    b.name,
                                    b.arity,
                                    args.len()
                                )));
                            }
                            let v = {
                                let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                                (b.f)(&mut ctx, &args)?
                            };
                            self.stack.push(v);
                        }
                        other => return Err(VmError::rt(format!("cannot call a value of type {}", other.type_name()))),
                    }
                }
                Instr::FuncRef(f) => self.stack.push(Value::Closure(Arc::new(Closure {
                    func: f,
                    captures: vec![],
                    unit: Some(unit),
                }))),
                Instr::MakeClosure { func, ncap } => {
                    let caps = self.pop_n(ncap as usize)?;
                    let mut chans = Vec::with_capacity(caps.len());
                    for c in caps {
                        match c {
                            Value::Chan(ch, _) => chans.push(ch),
                            _ => return Err(VmError::rt("closure capture is not a channel reference")),
                        }
                    }
                    self.stack.push(Value::Closure(Arc::new(Closure { func, captures: chans, unit: Some(unit) })));
                }
                Instr::CallBuiltin { name, argc } => {
                    let args = self.pop_n(argc as usize)?;
                    if let Some(b) = unit.resolved[name as usize].as_ref() {
                        let v = {
                            let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                            (b.f)(&mut ctx, &args)?
                        };
                        self.stack.push(v);
                    } else {
                        let bname = &unit.module.names[name as usize];
                        let member = rt
                            .root
                            .members
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(bname)
                            .cloned();
                        match member {
                            Some(Value::NativeFn(b)) => {
                                if !b.arity.accepts(args.len()) {
                                    return Err(VmError::rt(format!(
                                        "`{bname}` takes {}, got {}",
                                        b.arity,
                                        args.len()
                                    )));
                                }
                                let v = {
                                    let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                                    (b.f)(&mut ctx, &args)?
                                };
                                self.stack.push(v);
                            }
                            Some(Value::Closure(c)) => {
                                let target_unit = c.unit.clone().unwrap_or_else(|| rt.main_unit.clone());
                                self.push_frame(target_unit, c.func, args, &c.captures)?;
                            }
                            Some(other) => {
                                return Err(VmError::rt(format!(
                                    "cannot call a value of type {}",
                                    other.type_name()
                                )))
                            }
                            None => return Err(VmError::rt(format!("unknown builtin `{bname}`"))),
                        }
                    }
                }
                Instr::CallMethod { name, argc } => {
                    let args = self.pop_n(argc as usize)?;
                    let mname = &unit.module.names[name as usize];
                    match &args[0] {
                        Value::Namespace(ns) => {
                            let member = ns
                                .members
                                .read()
                                .unwrap_or_else(|e| e.into_inner())
                                .get(mname)
                                .cloned();
                            match member {
                                Some(Value::NativeFn(b)) => {
                                    let call_args = &args[1..];
                                    if !b.arity.accepts(call_args.len()) {
                                        return Err(VmError::rt(format!(
                                            "`{mname}` takes {}, got {}",
                                            b.arity,
                                            call_args.len()
                                        )));
                                    }
                                    let v = {
                                        let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                                        (b.f)(&mut ctx, call_args)?
                                    };
                                    self.stack.push(v);
                                }
                                Some(Value::Closure(c)) => {
                                    let target_unit = c.unit.clone().unwrap_or_else(|| rt.main_unit.clone());
                                    self.push_frame(target_unit, c.func, args[1..].to_vec(), &c.captures)?;
                                }
                                Some(other) => {
                                    return Err(VmError::rt(format!(
                                        "cannot call `{mname}` of type {}",
                                        other.type_name()
                                    )))
                                }
                                None => {
                                    let v = self.invoke_namespace_builtin(ns, mname, &args[1..])?;
                                    self.stack.push(v);
                                }
                            }
                        }
                        Value::Map(m) => {
                            if let Some(member) = m.get(mname).cloned() {
                                match member {
                                    Value::Closure(c) => {
                                        let target_unit = c.unit.clone().unwrap_or_else(|| rt.main_unit.clone());
                                        let fn_arity = target_unit.module.functions[c.func as usize].arity as usize;
                                        if fn_arity == args.len() {
                                            self.push_frame(target_unit, c.func, args, &c.captures)?;
                                        } else if fn_arity == args.len() - 1 {
                                            self.push_frame(target_unit, c.func, args[1..].to_vec(), &c.captures)?;
                                        } else {
                                            return Err(VmError::rt(format!(
                                                "method `{mname}` expects {} argument(s), got {}",
                                                fn_arity,
                                                args.len() - 1
                                            )));
                                        }
                                    }
                                    Value::NativeFn(b) => {
                                        let call_args = &args[1..];
                                        if !b.arity.accepts(call_args.len()) {
                                            return Err(VmError::rt(format!(
                                                "`{mname}` takes {}, got {}",
                                                b.arity,
                                                call_args.len()
                                            )));
                                        }
                                        let v = {
                                            let mut ctx = Ctx { rt: &rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                                            (b.f)(&mut ctx, call_args)?
                                        };
                                        self.stack.push(v);
                                    }
                                    other => {
                                        return Err(VmError::rt(format!(
                                            "cannot call field `{mname}` of type {}",
                                            other.type_name()
                                        )))
                                    }
                                }
                            } else {
                                self.invoke_type_method(&rt, "map", mname, args)?;
                            }
                        }
                        other => {
                            let ty = other.type_name();
                            self.invoke_type_method(&rt, ty, mname, args)?;
                        }
                    }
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

    fn invoke_namespace_builtin(&self, ns: &Arc<NamespaceObj>, mname: &str, args: &[Value]) -> VmResult<Value> {
        match mname {
            "namespace" => {
                if !(1..=2).contains(&args.len()) {
                    return Err(VmError::rt(format!("`namespace` takes 1 to 2 arguments, got {}", args.len())));
                }
                let path = match &args[0] {
                    Value::Str(s) => s.as_ref(),
                    other => return Err(VmError::rt(format!("namespace: expected str, got {}", other.type_name()))),
                };
                let doc = match args.get(1) {
                    None | Some(Value::Null) => "",
                    Some(Value::Str(s)) => s.as_ref(),
                    Some(other) => return Err(VmError::rt(format!("namespace doc: expected str, got {}", other.type_name()))),
                };
                ns.ensure_namespace(path, doc).map(Value::Namespace)
            }
            "define" => {
                if !(2..=4).contains(&args.len()) {
                    return Err(VmError::rt(format!("`define` takes 2 to 4 arguments, got {}", args.len())));
                }
                let path = match &args[0] {
                    Value::Str(s) => s.as_ref(),
                    other => return Err(VmError::rt(format!("define: expected str, got {}", other.type_name()))),
                };
                let sig = match args.get(2) {
                    None | Some(Value::Null) => None,
                    Some(Value::Str(s)) => Some(s.as_ref()),
                    Some(other) => return Err(VmError::rt(format!("define sig: expected str, got {}", other.type_name()))),
                };
                let doc = match args.get(3) {
                    None | Some(Value::Null) => None,
                    Some(Value::Str(s)) => Some(s.as_ref()),
                    Some(other) => return Err(VmError::rt(format!("define doc: expected str, got {}", other.type_name()))),
                };
                ns.define_with_doc(path, args[1].clone(), sig, doc)
            }
            "keys" => {
                if !args.is_empty() {
                    return Err(VmError::rt(format!("`keys` takes 0 arguments, got {}", args.len())));
                }
                Ok(Value::List(Arc::new(ns.keys().into_iter().map(Value::str).collect())))
            }
            "has" => {
                if args.len() != 1 {
                    return Err(VmError::rt(format!("`has` takes 1 argument, got {}", args.len())));
                }
                let name = match &args[0] {
                    Value::Str(s) => s.as_ref(),
                    other => return Err(VmError::rt(format!("has: expected str, got {}", other.type_name()))),
                };
                Ok(Value::Bool(ns.has(name)))
            }
            "doc" => {
                if !args.is_empty() {
                    return Err(VmError::rt(format!("`doc` takes 0 arguments, got {}", args.len())));
                }
                Ok(Value::str(&ns.doc))
            }
            _ => Err(VmError::rt(format!(
                "unknown builtin `{mname}` in namespace `{}`",
                ns.full_path
            ))),
        }
    }

    fn invoke_type_method(&mut self, rt: &Arc<Runtime>, ty: &str, mname: &str, args: Vec<Value>) -> VmResult<()> {
        let member = {
            let root = rt.root.members.read().unwrap_or_else(|e| e.into_inner());
            match root.get(ty) {
                Some(Value::Namespace(ns)) => ns
                    .members
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(mname)
                    .cloned(),
                _ => None,
            }
        };
        match member {
            Some(Value::NativeFn(b)) => {
                if !b.arity.accepts(args.len()) {
                    return Err(VmError::rt(format!(
                        "`{ty}.{mname}` takes {}, got {}",
                        b.arity,
                        args.len()
                    )));
                }
                let v = {
                    let mut ctx = Ctx { rt, current: self.current.as_ref(), worker: self.worker.as_ref() };
                    (b.f)(&mut ctx, &args)?
                };
                self.stack.push(v);
                Ok(())
            }
            Some(Value::Closure(c)) => {
                let target_unit = c.unit.clone().unwrap_or_else(|| rt.main_unit.clone());
                self.push_frame(target_unit, c.func, args, &c.captures)?;
                Ok(())
            }
            _ => Err(VmError::rt(format!("no method `{mname}` on a value of type {ty}"))),
        }
    }
}
