//! The standard library: a tree of first-class [`Namespace`] objects holding [`Builtin`] functions.
//!
//! ## Adding to the standard library
//!
//! Implement [`StdModule`] and install it:
//!
//! ```
//! use cadmium_vm::stdlib::{Arity, StdModule, Stdlib};
//! use cadmium_vm::Value;
//!
//! struct Greeting;
//! impl StdModule for Greeting {
//!     fn name(&self) -> &'static str { "greeting" }
//!     fn install(&self, lib: &mut Stdlib) {
//!         lib.namespace("greeting", "Greeting helpers.", |ns| {
//!             ns.register(
//!                 "hello",                       // reachable as cadm.greeting.hello(..)
//!                 Arity::Exactly(1),
//!                 "greeting.hello(name) -> str",
//!                 "Greets someone.",
//!                 |_ctx, args| Ok(Value::str(format!("hello, {}", args[0]))),
//!             );
//!         });
//!     }
//! }
//!
//! let mut lib = Stdlib::with_defaults();
//! lib.install(&Greeting);
//! assert!(lib.get("greeting.hello").is_some());
//! ```
//!
//! Namespaces named after a value type (`chan`, `str`, `list`, `map`, `bytes`) also provide
//! method dispatch: `x.send(v)` on a channel dispatches to `cadm.chan.send(x, v)`.

mod chan;
mod coll;
mod core;
mod fs;
mod math;
mod obj;
mod perfmod;
mod pi;
mod sys;
mod text;

use crate::runtime::{Runtime, WorkerState};
use crate::value::{ChanCap, NamespaceObj, Value, VmChannel, VmError, VmResult};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arity {
    Exactly(usize),
    Range(usize, usize),
    AtLeast(usize),
}

impl Arity {
    pub fn accepts(&self, n: usize) -> bool {
        match *self {
            Arity::Exactly(k) => n == k,
            Arity::Range(a, b) => (a..=b).contains(&n),
            Arity::AtLeast(a) => n >= a,
        }
    }
}

impl fmt::Display for Arity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Arity::Exactly(k) => write!(f, "exactly {k} argument(s)"),
            Arity::Range(a, b) => write!(f, "{a} to {b} arguments"),
            Arity::AtLeast(a) => write!(f, "at least {a} argument(s)"),
        }
    }
}

/// What a builtin sees of the machine that called it.
pub struct Ctx<'a> {
    pub rt: &'a Arc<Runtime>,
    /// The channel whose worker is executing (None on the main thread).
    pub current: Option<&'a Arc<VmChannel>>,
    pub worker: Option<&'a Arc<WorkerState>>,
}

pub type BuiltinFn = dyn Fn(&mut Ctx<'_>, &[Value]) -> VmResult<Value> + Send + Sync;

#[derive(Clone)]
pub struct Builtin {
    pub name: String,
    pub arity: Arity,
    pub sig: String,
    pub doc: String,
    pub f: Arc<BuiltinFn>,
}

pub trait StdModule {
    fn name(&self) -> &'static str;
    fn install(&self, lib: &mut Stdlib);
}

/// A hierarchical namespace of builtin functions and nested child namespaces.
#[derive(Clone, Default)]
pub struct Namespace {
    pub name: String,
    pub doc: String,
    pub functions: BTreeMap<String, Builtin>,
    pub children: BTreeMap<String, Namespace>,
}

pub(crate) fn json_esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

impl Namespace {
    pub fn new(name: impl Into<String>, doc: impl Into<String>) -> Self {
        Namespace {
            name: name.into(),
            doc: doc.into(),
            functions: BTreeMap::new(),
            children: BTreeMap::new(),
        }
    }

    /// Registers a function in this namespace (supporting dotted sub-paths like `"a.b.fn"`).
    pub fn register<F>(&mut self, path: &str, arity: Arity, sig: &str, doc: &str, f: F)
    where
        F: Fn(&mut Ctx<'_>, &[Value]) -> VmResult<Value> + Send + Sync + 'static,
    {
        if let Some((head, tail)) = path.split_once('.') {
            let child = self
                .children
                .entry(head.to_string())
                .or_insert_with(|| Namespace::new(head, ""));
            child.register(tail, arity, sig, doc, f);
        } else {
            self.functions.insert(
                path.to_string(),
                Builtin {
                    name: path.to_string(),
                    arity,
                    sig: sig.to_string(),
                    doc: doc.to_string(),
                    f: Arc::new(f),
                },
            );
        }
    }

    /// Opens (or creates) a nested child namespace (supporting dotted paths like `"math.trig"`).
    pub fn namespace<F>(&mut self, path: &str, doc: &str, build: F)
    where
        F: FnOnce(&mut Namespace),
    {
        if let Some((head, tail)) = path.split_once('.') {
            let child = self
                .children
                .entry(head.to_string())
                .or_insert_with(|| Namespace::new(head, ""));
            child.namespace(tail, doc, build);
        } else {
            let child = self
                .children
                .entry(path.to_string())
                .or_insert_with(|| Namespace::new(path, doc));
            if !doc.is_empty() && child.doc.is_empty() {
                child.doc = doc.to_string();
            }
            build(child);
        }
    }

    /// Resolves a dotted path (e.g. `"json.parse"` or `"println"`) to its builtin.
    pub fn get_path(&self, path: &str) -> Option<&Builtin> {
        if let Some((head, tail)) = path.split_once('.') {
            self.children.get(head)?.get_path(tail)
        } else {
            self.functions.get(path)
        }
    }

    pub fn function_count(&self) -> usize {
        self.functions.len() + self.children.values().map(Namespace::function_count).sum::<usize>()
    }

    pub fn collect<'a>(&'a self, prefix: &str, out: &mut Vec<(String, &'a Builtin)>) {
        for (name, b) in &self.functions {
            let full = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            out.push((full, b));
        }
        for (cname, child) in &self.children {
            let next = if prefix.is_empty() {
                cname.clone()
            } else {
                format!("{prefix}.{cname}")
            };
            child.collect(&next, out);
        }
    }

    /// Materializes this static namespace definition into live VM `NamespaceObj` values.
    pub fn materialize(&self, full_path: &str) -> Arc<NamespaceObj> {
        let mut members = BTreeMap::new();
        for (name, b) in &self.functions {
            members.insert(name.clone(), Value::NativeFn(Arc::new(b.clone())));
        }
        for (cname, child) in &self.children {
            let child_path = format!("{full_path}.{cname}");
            members.insert(cname.clone(), Value::Namespace(child.materialize(&child_path)));
        }
        Arc::new(NamespaceObj {
            name: self.name.clone(),
            full_path: full_path.to_string(),
            doc: self.doc.clone(),
            members: RwLock::new(members),
            docs: RwLock::new(BTreeMap::new()),
        })
    }

    pub fn to_json(&self) -> String {
        fn write_ns(ns: &Namespace, indent: usize, out: &mut String) {
            let pad = "  ".repeat(indent);
            let pad1 = "  ".repeat(indent + 1);
            let pad2 = "  ".repeat(indent + 2);
            out.push_str("{\n");
            out.push_str(&format!("{pad1}\"name\": \"{}\",\n", json_esc(&ns.name)));
            out.push_str(&format!("{pad1}\"doc\": \"{}\",\n", json_esc(&ns.doc)));
            if ns.functions.is_empty() {
                out.push_str(&format!("{pad1}\"functions\": [],\n"));
            } else {
                out.push_str(&format!("{pad1}\"functions\": [\n"));
                for (i, b) in ns.functions.values().enumerate() {
                    let comma = if i + 1 < ns.functions.len() { "," } else { "" };
                    out.push_str(&format!(
                        "{pad2}{{\"name\": \"{}\", \"signature\": \"{}\", \"doc\": \"{}\"}}{comma}\n",
                        json_esc(&b.name),
                        json_esc(&b.sig),
                        json_esc(&b.doc)
                    ));
                }
                out.push_str(&format!("{pad1}],\n"));
            }
            if ns.children.is_empty() {
                out.push_str(&format!("{pad1}\"namespaces\": {{}}\n"));
            } else {
                out.push_str(&format!("{pad1}\"namespaces\": {{\n"));
                let total = ns.children.len();
                for (i, (cname, child)) in ns.children.iter().enumerate() {
                    out.push_str(&format!("{pad2}\"{}\": ", json_esc(cname)));
                    write_ns(child, indent + 2, out);
                    if i + 1 < total {
                        out.push_str(",\n");
                    } else {
                        out.push('\n');
                    }
                }
                out.push_str(&format!("{pad1}}}\n"));
            }
            out.push_str(&format!("{pad}}}"));
        }
        let mut out = String::new();
        write_ns(self, 0, &mut out);
        out.push('\n');
        out
    }
}

#[derive(Clone)]
pub struct Stdlib {
    pub root: Namespace,
}

impl Default for Stdlib {
    fn default() -> Self {
        Stdlib::empty()
    }
}

impl Stdlib {
    pub fn empty() -> Stdlib {
        Stdlib {
            root: Namespace::new("cadm", "Cadmium standard library root."),
        }
    }

    /// Installs all built-in standard library modules.
    pub fn with_defaults() -> Stdlib {
        let mut s = Stdlib::empty();
        for m in default_modules() {
            s.install(m.as_ref());
        }
        s
    }

    pub fn install(&mut self, m: &dyn StdModule) {
        m.install(self);
    }

    pub fn namespace<F>(&mut self, path: &str, doc: &str, build: F)
    where
        F: FnOnce(&mut Namespace),
    {
        self.root.namespace(path, doc, build);
    }

    /// Registers (or replaces) a builtin by path (e.g. `"println"` or `"math.sqrt"`).
    pub fn register<F>(&mut self, path: &str, arity: Arity, sig: &str, doc: &str, f: F)
    where
        F: Fn(&mut Ctx<'_>, &[Value]) -> VmResult<Value> + Send + Sync + 'static,
    {
        self.root.register(path, arity, sig, doc, f);
    }

    pub fn get(&self, path: &str) -> Option<&Builtin> {
        self.root.get_path(path)
    }

    pub fn iter(&self) -> Vec<(String, &Builtin)> {
        let mut out = Vec::new();
        self.root.collect("", &mut out);
        out
    }

    pub fn len(&self) -> usize {
        self.root.function_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hierarchical JSON description used by editors (`cadmium stdlib --json`).
    pub fn to_json(&self) -> String {
        self.root.to_json()
    }
}

pub fn default_modules() -> Vec<Box<dyn StdModule>> {
    vec![
        Box::new(core::CoreModule),
        Box::new(chan::ChanModule),
        Box::new(pi::PiModule),
        Box::new(math::MathModule),
        Box::new(text::TextModule),
        Box::new(coll::CollModule),
        Box::new(obj::ObjModule),
        Box::new(fs::FsModule),
        Box::new(sys::SysModule),
        Box::new(perfmod::PerfModule),
    ]
}

// ---- argument helpers shared by modules --------------------------------------------------

pub fn arg_int(args: &[Value], i: usize, what: &str) -> VmResult<i64> {
    match args.get(i) {
        Some(Value::Int(n)) => Ok(*n),
        Some(other) => Err(VmError::rt(format!("{what}: expected int, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

pub fn arg_num(args: &[Value], i: usize, what: &str) -> VmResult<f64> {
    match args.get(i) {
        Some(Value::Int(n)) => Ok(*n as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(other) => Err(VmError::rt(format!("{what}: expected number, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

pub fn arg_str<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a str> {
    match args.get(i) {
        Some(Value::Str(s)) => Ok(s),
        Some(other) => Err(VmError::rt(format!("{what}: expected str, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

pub fn arg_chan_cap<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<(&'a Arc<VmChannel>, ChanCap)> {
    match args.get(i) {
        Some(Value::Chan(c, cap)) => Ok((c, *cap)),
        Some(other) => Err(VmError::rt(format!("{what}: expected chan, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

pub fn arg_chan<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a Arc<VmChannel>> {
    arg_chan_cap(args, i, what).map(|(c, _)| c)
}

pub fn arg_chan_send<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a Arc<VmChannel>> {
    let (c, cap) = arg_chan_cap(args, i, what)?;
    if !cap.can_send() {
        return Err(VmError::rt("pi-calculus capability error: channel is receive-only"));
    }
    Ok(c)
}

pub fn arg_chan_recv<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a Arc<VmChannel>> {
    let (c, cap) = arg_chan_cap(args, i, what)?;
    if !cap.can_recv() {
        return Err(VmError::rt("pi-calculus capability error: channel is send-only"));
    }
    Ok(c)
}

pub fn arg_bytes<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a [u8]> {
    match args.get(i) {
        Some(Value::Bytes(b)) | Some(Value::Shared(b)) => Ok(b),
        Some(other) => Err(VmError::rt(format!("{what}: expected bytes, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

pub fn arg_map<'a>(args: &'a [Value], i: usize, what: &str) -> VmResult<&'a Arc<BTreeMap<String, Value>>> {
    match args.get(i) {
        Some(Value::Map(m)) => Ok(m),
        Some(other) => Err(VmError::rt(format!("{what}: expected map, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

/// Optional argument: `null` or absent counts as not provided.
pub fn opt<'a>(args: &'a [Value], i: usize) -> Option<&'a Value> {
    match args.get(i) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v),
    }
}
