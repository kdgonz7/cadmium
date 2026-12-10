//! AST → IR. Emits through [`FunctionBuilder`] / [`ModuleBuilder`].
//!
//! Variables are *cells*: `let` evaluates the initialiser, then `OpenCell` opens a fresh
//! one-slot channel bound to a compile-time cell index. Closures capture the cell channels
//! themselves (`CellRef` + `MakeClosure`), so captured variables are shared by reference.

use crate::ast::*;
use crate::error::{CompileError, Result, Span};
use crate::opt;
use cadmium_ir::{Const, FunctionBuilder, Instr, InstructionSink, Label, Module, ModuleBuilder};
use std::collections::HashMap;

/// Features accepted by `#[cadm_enable(...)]`.
pub const KNOWN_FEATURES: &[&str] = &["shared_channel_state"];

pub fn compile(src: &str) -> Result<Module> {
    compile_program(&crate::parser::parse(src)?)
}

pub fn compile_program(p: &Program) -> Result<Module> {
    let folded = opt::fold_program(p.clone());
    Compiler::new().run(&folded)
}

struct LoopCtx {
    brk: Label,
    cont: Label,
}

struct FnState {
    fb: FunctionBuilder,
    scopes: Vec<HashMap<String, u32>>,
    is_closure: bool,
    /// Parent cell index for each capture slot, in capture order.
    capture_sources: Vec<u32>,
    loops: Vec<LoopCtx>,
}

impl FnState {
    fn new(name: &str, params: &[String], is_closure: bool, span: Span) -> Result<FnState> {
        let mut scope = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            if scope.insert(p.clone(), i as u32).is_some() {
                return Err(CompileError::new(format!("duplicate parameter `{p}`"), span));
            }
        }
        Ok(FnState {
            fb: FunctionBuilder::new(name, params.len() as u32),
            scopes: vec![scope],
            is_closure,
            capture_sources: vec![],
            loops: vec![],
        })
    }
}

struct Compiler {
    mb: ModuleBuilder,
    fns: HashMap<String, (u32, usize)>,
    stack: Vec<FnState>,
    shared_enabled: bool,
}

fn build_err(e: cadmium_ir::BuildError, span: Span) -> CompileError {
    CompileError::new(format!("internal codegen error: {e}"), span)
}

impl Compiler {
    fn new() -> Self {
        Compiler { mb: ModuleBuilder::new(), fns: HashMap::new(), stack: vec![], shared_enabled: false }
    }

    fn run(mut self, p: &Program) -> Result<Module> {
        for a in &p.attrs {
            if a.name != "cadm_enable" {
                return Err(CompileError::new(format!("unknown attribute `{}`", a.name), a.span));
            }
            for arg in &a.args {
                if !KNOWN_FEATURES.contains(&arg.as_str()) {
                    return Err(CompileError::new(
                        format!("unknown feature `{arg}` (known: {})", KNOWN_FEATURES.join(", ")),
                        a.span,
                    ));
                }
                self.mb.feature(arg);
                if arg == "shared_channel_state" {
                    self.shared_enabled = true;
                }
            }
        }

        let main_idx = self.mb.reserve_function();
        debug_assert_eq!(main_idx, 0);
        let mut decls: Vec<(&FnDecl, u32, Span)> = vec![];
        for s in &p.items {
            if let StmtKind::Fn(f) = &s.kind {
                if self.fns.contains_key(&f.name) {
                    return Err(CompileError::new(format!("function `{}` is defined twice", f.name), s.span));
                }
                let idx = self.mb.reserve_function();
                self.fns.insert(f.name.clone(), (idx, f.params.len()));
                decls.push((f, idx, s.span));
            }
        }

        // <main>
        self.stack.push(FnState::new("<main>", &[], false, Span::default())?);
        for s in &p.items {
            if !matches!(s.kind, StmtKind::Fn(_)) {
                self.stmt(s)?;
            }
        }
        let main = self.finish_fn(Span::default())?;
        self.mb.define_function(main_idx, main.0);

        for (f, idx, span) in decls {
            self.stack.push(FnState::new(&f.name, &f.params, false, span)?);
            self.block_body(&f.body)?;
            let func = self.finish_fn(span)?;
            self.mb.define_function(idx, func.0);
        }
        self.mb.finish(main_idx).map_err(|e| build_err(e, Span::default()))
    }

    /// Terminates and pops the current function. Returns it with its capture sources.
    fn finish_fn(&mut self, span: Span) -> Result<(cadmium_ir::Function, Vec<u32>)> {
        self.constant(Const::Null);
        self.emit(Instr::Ret);
        let st = self.stack.pop().expect("function stack underflow");
        let f = st.fb.finish().map_err(|e| build_err(e, span))?;
        Ok((f, st.capture_sources))
    }

    fn cur(&mut self) -> &mut FnState {
        self.stack.last_mut().expect("no current function")
    }
    fn emit(&mut self, i: Instr) {
        self.cur().fb.emit(i);
    }
    fn constant(&mut self, c: Const) {
        let idx = self.mb.constant(c);
        self.emit(Instr::Const(idx));
    }
    fn jump(&mut self, template: Instr, l: Label) {
        self.cur().fb.emit_jump(template, l);
    }

    fn lookup(&mut self, level: usize, name: &str) -> Option<u32> {
        for s in self.stack[level].scopes.iter().rev() {
            if let Some(i) = s.get(name) {
                return Some(*i);
            }
        }
        if level == 0 || !self.stack[level].is_closure {
            return None;
        }
        let parent_cell = self.lookup(level - 1, name)?;
        let st = &mut self.stack[level];
        let slot = st.fb.alloc_capture();
        st.scopes[0].insert(name.to_string(), slot);
        st.capture_sources.push(parent_cell);
        Some(slot)
    }

    fn local(&mut self, name: &str) -> Option<u32> {
        let lvl = self.stack.len() - 1;
        self.lookup(lvl, name)
    }

    fn declare(&mut self, name: &str) -> u32 {
        let st = self.cur();
        let idx = st.fb.alloc_cell();
        st.scopes.last_mut().unwrap().insert(name.to_string(), idx);
        idx
    }

    fn block_body(&mut self, body: &[Stmt]) -> Result<()> {
        self.cur().scopes.push(HashMap::new());
        for s in body {
            self.stmt(s)?;
        }
        self.cur().scopes.pop();
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Result<()> {
        match &s.kind {
            StmtKind::Let { name, shared, init } => {
                self.expr_move(init)?;
                if *shared {
                    if !self.shared_enabled {
                        return Err(CompileError::new(
                            "`let shared` requires #[cadm_enable(shared_channel_state)]",
                            s.span,
                        ));
                    }
                    self.emit(Instr::MarkShared);
                }
                let idx = self.declare(name);
                self.emit(Instr::OpenCell(idx));
            }
            StmtKind::Assign { name, value } => {
                self.expr_move(value)?;
                match self.local(name) {
                    Some(idx) => self.emit(Instr::StoreCell(idx)),
                    None => return Err(CompileError::new(format!("assignment to undeclared variable `{name}`"), s.span)),
                }
            }
            StmtKind::Expr(e) => {
                self.expr(e)?;
                self.emit(Instr::Pop);
            }
            StmtKind::While { cond, body } => {
                let top = self.cur().fb.new_label();
                let end = self.cur().fb.new_label();
                self.cur().fb.bind(top);
                self.expr(cond)?;
                self.jump(Instr::JumpIfFalse(0), end);
                self.cur().loops.push(LoopCtx { brk: end, cont: top });
                if self.is_pure_read_incoming_loop(cond, body) {
                    self.emit_optimized_await_if(&body[0])?;
                } else {
                    self.block_body(body)?;
                }
                self.cur().loops.pop();
                self.jump(Instr::Jump(0), top);
                self.cur().fb.bind(end);
            }
            StmtKind::If { cond, capture, then, els } => {
                let else_l = self.cur().fb.new_label();
                let end_l = self.cur().fb.new_label();
                self.expr(cond)?;
                match capture {
                    None => {
                        self.jump(Instr::JumpIfFalse(0), else_l);
                        self.block_body(then)?;
                    }
                    Some(name) => {
                        self.jump(Instr::JumpIfNullOrFalse(0), else_l);
                        self.cur().scopes.push(HashMap::new());
                        let idx = self.declare(name);
                        self.emit(Instr::OpenCell(idx));
                        for st in then {
                            self.stmt(st)?;
                        }
                        self.cur().scopes.pop();
                    }
                }
                self.jump(Instr::Jump(0), end_l);
                self.cur().fb.bind(else_l);
                if let Some(e) = els {
                    self.block_body(e)?;
                }
                self.cur().fb.bind(end_l);
            }
            StmtKind::Return(v) => {
                match v {
                    Some(e) => self.expr(e)?,
                    None => self.constant(Const::Null),
                }
                self.emit(Instr::Ret);
            }
            StmtKind::Break | StmtKind::Continue => {
                let target = match self.cur().loops.last() {
                    Some(l) => {
                        if matches!(s.kind, StmtKind::Break) {
                            l.brk
                        } else {
                            l.cont
                        }
                    }
                    None => return Err(CompileError::new("`break`/`continue` outside of a loop", s.span)),
                };
                self.jump(Instr::Jump(0), target);
            }
            StmtKind::Fn(f) => {
                return Err(CompileError::new(
                    format!("function `{}` must be declared at the top level (use a closure instead)", f.name),
                    s.span,
                ))
            }
            StmtKind::Block(b) => self.block_body(b)?,
        }
        Ok(())
    }

    /// Returns true for `while true { if (cadm.read_incoming()) |x| { ... } }` with no `else` or sibling statements.
    fn is_pure_read_incoming_loop(&mut self, cond: &Expr, body: &[Stmt]) -> bool {
        if !matches!(cond.kind, ExprKind::Bool(true)) || body.len() != 1 {
            return false;
        }
        let StmtKind::If { cond: if_cond, capture: Some(_), els: None, .. } = &body[0].kind else {
            return false;
        };
        let ExprKind::Call(callee, args) = &if_cond.kind else {
            return false;
        };
        args.is_empty() && self.cadm_path(callee).as_deref() == Some(["read_incoming".to_string()].as_slice())
    }

    fn emit_optimized_await_if(&mut self, s: &Stmt) -> Result<()> {
        let StmtKind::If { capture: Some(name), then, .. } = &s.kind else {
            unreachable!()
        };
        let else_l = self.cur().fb.new_label();
        let end_l = self.cur().fb.new_label();
        let await_name = self.mb.name("await_incoming");
        self.emit(Instr::LoadRoot);
        self.emit(Instr::CallMethod { name: await_name, argc: 1 });
        self.jump(Instr::JumpIfNullOrFalse(0), else_l);
        self.cur().scopes.push(HashMap::new());
        let idx = self.declare(name);
        self.emit(Instr::OpenCell(idx));
        for st in then {
            self.stmt(st)?;
        }
        self.cur().scopes.pop();
        self.jump(Instr::Jump(0), end_l);
        self.cur().fb.bind(else_l);
        self.cur().fb.bind(end_l);
        Ok(())
    }

    /// If `e` is `cadm` / `cadm.a` / `cadm.a.b` (and `cadm` is not shadowed), returns `["a","b"]`.
    fn cadm_path(&mut self, e: &Expr) -> Option<Vec<String>> {
        match &e.kind {
            ExprKind::Ident(n) if n == "cadm" => {
                if self.local("cadm").is_some() {
                    None
                } else {
                    Some(vec![])
                }
            }
            ExprKind::Member(o, n) => {
                let mut p = self.cadm_path(o)?;
                p.push(n.clone());
                Some(p)
            }
            _ => None,
        }
    }

    fn args(&mut self, args: &[Expr]) -> Result<()> {
        for a in args {
            self.expr(a)?;
        }
        Ok(())
    }

    fn args_with_move(&mut self, args: &[Expr], move_idx: usize) -> Result<()> {
        for (i, a) in args.iter().enumerate() {
            if i == move_idx {
                self.expr_move(a)?;
            } else {
                self.expr(a)?;
            }
        }
        Ok(())
    }

    /// Evaluates `e`, emitting `MoveCell` when `e` is a direct local cell identifier.
    fn expr_move(&mut self, e: &Expr) -> Result<()> {
        if let ExprKind::Ident(n) = &e.kind {
            if let Some(idx) = self.local(n) {
                self.emit(Instr::MoveCell(idx));
                return Ok(());
            }
        }
        self.expr(e)
    }

    fn expr(&mut self, e: &Expr) -> Result<()> {
        match &e.kind {
            ExprKind::Int(i) => self.constant(Const::Int(*i)),
            ExprKind::Float(f) => self.constant(Const::Float(*f)),
            ExprKind::Str(s) => self.constant(Const::Str(s.clone())),
            ExprKind::Bytes(b) => self.constant(Const::Bytes(b.clone())),
            ExprKind::Bool(b) => self.constant(Const::Bool(*b)),
            ExprKind::Null => self.constant(Const::Null),
            ExprKind::Ident(n) => {
                if let Some(idx) = self.local(n) {
                    self.emit(Instr::LoadCell(idx));
                } else if n == "cadm" {
                    self.emit(Instr::LoadRoot);
                } else if let Some((f, _)) = self.fns.get(n).copied() {
                    self.emit(Instr::FuncRef(f));
                } else {
                    return Err(CompileError::new(format!("unknown variable `{n}`"), e.span));
                }
            }
            ExprKind::Unary(op, x) => {
                self.expr(x)?;
                self.emit(match op {
                    UnOp::Neg => Instr::Neg,
                    UnOp::Not => Instr::Not,
                });
            }
            ExprKind::Binary(BinOp::And, l, r) | ExprKind::Binary(BinOp::Or, l, r) => {
                let is_and = matches!(e.kind, ExprKind::Binary(BinOp::And, ..));
                let end = self.cur().fb.new_label();
                self.expr(l)?;
                self.emit(Instr::Dup);
                self.jump(if is_and { Instr::JumpIfFalse(0) } else { Instr::JumpIfTrue(0) }, end);
                self.emit(Instr::Pop);
                self.expr(r)?;
                self.cur().fb.bind(end);
            }
            ExprKind::Binary(op, l, r) => {
                self.expr(l)?;
                self.expr(r)?;
                self.emit(match op {
                    BinOp::Add => Instr::Add,
                    BinOp::Sub => Instr::Sub,
                    BinOp::Mul => Instr::Mul,
                    BinOp::Div => Instr::Div,
                    BinOp::Rem => Instr::Rem,
                    BinOp::Pow => Instr::Pow,
                    BinOp::Eq => Instr::Eq,
                    BinOp::Ne => Instr::Ne,
                    BinOp::Lt => Instr::Lt,
                    BinOp::Le => Instr::Le,
                    BinOp::Gt => Instr::Gt,
                    BinOp::Ge => Instr::Ge,
                    BinOp::And | BinOp::Or => unreachable!(),
                });
            }
            ExprKind::Call(callee, args) => self.call(e.span, callee, args)?,
            ExprKind::Member(obj, field) => {
                self.expr(obj)?;
                let name = self.mb.name(field);
                self.emit(Instr::GetField(name));
            }
            ExprKind::Closure { params, body } => {
                self.stack.push(FnState::new("<closure>", params, true, e.span)?);
                self.block_body(body)?;
                let (func, sources) = self.finish_fn(e.span)?;
                let ncap = sources.len() as u32;
                let fidx = self.mb.add_function(func);
                if ncap == 0 {
                    self.emit(Instr::FuncRef(fidx));
                } else {
                    for s in sources {
                        self.emit(Instr::CellRef(s));
                    }
                    self.emit(Instr::MakeClosure { func: fidx, ncap });
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, span: Span, callee: &Expr, args: &[Expr]) -> Result<()> {
        let argc = args.len() as u32;
        match &callee.kind {
            ExprKind::Ident(n) => {
                if self.local(n).is_some() {
                    self.expr(callee)?;
                    self.args(args)?;
                    self.emit(Instr::CallValue(argc));
                } else if let Some((f, arity)) = self.fns.get(n).copied() {
                    if arity != args.len() {
                        return Err(CompileError::new(
                            format!("function `{n}` takes {arity} argument(s), got {}", args.len()),
                            span,
                        ));
                    }
                    self.args(args)?;
                    self.emit(Instr::Call { func: f, argc });
                } else {
                    self.args(args)?;
                    let name = self.mb.name(n);
                    self.emit(Instr::CallBuiltin { name, argc });
                }
            }
            ExprKind::Member(obj, method) => {
                let is_cadm_move = self
                    .cadm_path(obj)
                    .map(|mut p| {
                        p.push(method.clone());
                        matches!(
                            p.join(".").as_str(),
                            "pi.request" | "pi.request_async" | "pi.reply" | "chan.send"
                        )
                    })
                    .unwrap_or(false);
                self.expr(obj)?;
                if is_cadm_move {
                    self.args_with_move(args, 1)?;
                } else if method == "send" {
                    self.args_with_move(args, 0)?;
                } else {
                    self.args(args)?;
                }
                let name = self.mb.name(method);
                self.emit(Instr::CallMethod { name, argc: argc + 1 });
            }
            _ => {
                self.expr(callee)?;
                self.args(args)?;
                self.emit(Instr::CallValue(argc));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadmium_ir::{Backend, TextBackend};

    fn ok(src: &str) -> Module {
        match compile(src) {
            Ok(m) => m,
            Err(e) => panic!("compile failed: {e}\n{src}"),
        }
    }
    fn err(src: &str) -> String {
        compile(src).unwrap_err().to_string()
    }
    fn main_code(m: &Module) -> &[Instr] {
        &m.functions[m.entry as usize].code
    }

    #[test]
    fn let_opens_a_cell_and_moves_or_loads_it() {
        let m = ok("let a = 1; let b = a; let c = a + 1;");
        assert_eq!(
            main_code(&m),
            &[
                Instr::Const(0),
                Instr::OpenCell(0),
                Instr::MoveCell(0),
                Instr::OpenCell(1),
                Instr::LoadCell(0),
                Instr::Const(0),
                Instr::Add,
                Instr::OpenCell(2),
                Instr::Const(1),
                Instr::Ret,
            ]
        );
        assert_eq!(m.functions[0].ncells, 3);
    }

    #[test]
    fn constants_fold_before_codegen() {
        let m = ok("let a = 2 ** 3 + 1;");
        assert_eq!(main_code(&m)[0], Instr::Const(0));
        assert_eq!(m.consts[0], Const::Int(9));
    }

    #[test]
    fn unknown_names_and_assignments_fail() {
        assert!(err("let a = b;").contains("unknown variable `b`"));
        assert!(err("a = 1;").contains("undeclared variable"));
        assert!(err("break;").contains("outside of a loop"));
        assert!(err("{ let a = 1; } let b = a;").contains("unknown variable"), "block scoping");
    }

    #[test]
    fn shadowing_and_init_sees_old_binding() {
        let m = ok("let a = 1; let a = a + 1;");
        let c = main_code(&m);
        assert_eq!(c[2], Instr::LoadCell(0));
        assert!(matches!(c[5], Instr::OpenCell(1)));
    }

    #[test]
    fn shared_requires_feature() {
        assert!(err("let shared m = b\"x\";").contains("shared_channel_state"));
        let m = ok("#[cadm_enable(shared_channel_state)]\nlet shared m = b\"x\";");
        assert!(m.has_feature("shared_channel_state"));
        assert!(main_code(&m).contains(&Instr::MarkShared));
    }

    #[test]
    fn unknown_attributes_and_features() {
        assert!(err("#[cadm_enable(nope)]").contains("unknown feature"));
        assert!(err("#[derive(x)]").contains("unknown attribute"));
    }

    #[test]
    fn functions_calls_and_arity() {
        let m = ok("fn add(a, b) { return a + b; } let r = add(1, 2); let f = add;");
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::Call { argc: 2, .. })));
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::FuncRef(_))));
        assert!(err("fn f(a) { } f();").contains("takes 1 argument"));
        assert!(err("fn f() { } fn f() { }").contains("defined twice"));
        assert!(err("fn f(a, a) { }").contains("duplicate parameter"));
        assert!(err("{ fn g() { } }").contains("top level"));
    }

    #[test]
    fn forward_and_recursive_calls_resolve() {
        ok("fn a() { b(); } fn b() { a(); }");
    }

    #[test]
    fn closures_capture_cells_by_reference() {
        let m = ok("let x = 1; let f = || -> { x = x + 1; };");
        let main = main_code(&m);
        assert!(main.contains(&Instr::CellRef(0)));
        assert!(main.iter().any(|i| matches!(i, Instr::MakeClosure { ncap: 1, .. })));
        let c = &m.functions[1];
        assert_eq!(c.capture_slots, vec![0]);
        assert!(c.code.contains(&Instr::StoreCell(0)));
    }

    #[test]
    fn nested_closures_capture_transitively() {
        let m = ok("let x = 1; let f = || -> { let g = || -> { x = 2; }; };");
        // inner closure captures from the outer closure, which captures from main
        assert_eq!(m.functions.iter().filter(|f| !f.capture_slots.is_empty()).count(), 2);
    }

    #[test]
    fn named_functions_cannot_capture() {
        assert!(err("let x = 1; fn f() { return x; }").contains("unknown variable `x`"));
    }

    #[test]
    fn capture_free_closure_uses_funcref() {
        let m = ok("let f = || -> 1;");
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::FuncRef(_))));
    }

    #[test]
    fn cadm_paths_become_namespace_lookups_and_methods() {
        let m = ok("let x = cadm.channel(); x.send(1); cadm.str.to(b\"a\", \"utf-8\"); let j = cadm.json; let p = j.parse; println(\"hi\");");
        assert!(m.names.contains(&"channel".to_string()));
        assert!(m.names.contains(&"str".to_string()));
        assert!(m.names.contains(&"to".to_string()));
        assert!(m.names.contains(&"send".to_string()));
        assert!(m.names.contains(&"json".to_string()));
        assert!(m.names.contains(&"parse".to_string()));
        assert!(m.names.contains(&"println".to_string()));
        assert!(main_code(&m).contains(&Instr::LoadRoot));
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::GetField(_))));
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::CallMethod { argc: 2, .. })));
    }

    #[test]
    fn shadowed_cadm_is_a_normal_variable() {
        let m = ok("let cadm = cadm.channel(); cadm.send(1);");
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::CallMethod { .. })));
    }

    #[test]
    fn if_capture_uses_null_or_false_jump() {
        let m = ok("fn f() { return null; } if (f()) | v | { let q = v; } else { }");
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::JumpIfNullOrFalse(_))));
        assert!(err("if (1) | v | { } let z = v;").contains("unknown variable `v`"));
    }

    #[test]
    fn loops_with_break_and_continue() {
        let m = ok("let i = 0; while i < 3 { i += 1; if i == 2 { continue; } if i == 3 { break; } }");
        m.verify().unwrap();
    }

    #[test]
    fn short_circuit_codegen() {
        let m = ok("let a = 1; let b = a && a || a;");
        assert!(main_code(&m).contains(&Instr::JumpIfFalse(0)) == false);
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::JumpIfFalse(_))));
        assert!(main_code(&m).iter().any(|i| matches!(i, Instr::JumpIfTrue(_))));
    }

    #[test]
    fn spec_example_compiles_and_disassembles() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/hello.cadm")).unwrap();
        let m = ok(&src);
        m.verify().unwrap();
        let text = String::from_utf8(TextBackend.emit(&m).unwrap()).unwrap();
        assert!(text.contains("run_worker"));
        assert!(text.contains("converge"));
    }

    #[test]
    fn pure_read_incoming_loop_optimizes_to_await_incoming() {
        let m = ok("fn w() { while true { if (cadm.read_incoming()) |m| { println(m); } } }");
        assert!(m.names.contains(&"await_incoming".to_string()));
        assert!(!m.names.contains(&"read_incoming".to_string()));

        // Extra statements or an `else` branch must keep polling `read_incoming`.
        let m2 = ok("fn w() { while true { println(\"tick\"); if (cadm.read_incoming()) |m| { println(m); } } }");
        assert!(m2.names.contains(&"read_incoming".to_string()));
        assert!(!m2.names.contains(&"await_incoming".to_string()));

        let m3 = ok("fn w() { while true { if (cadm.read_incoming()) |m| { println(m); } else { println(\"idle\"); } } }");
        assert!(m3.names.contains(&"read_incoming".to_string()));
        assert!(!m3.names.contains(&"await_incoming".to_string()));
    }
}
