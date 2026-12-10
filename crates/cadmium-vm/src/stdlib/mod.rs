//! The standard library: a registry of named builtins.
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
//!         lib.register(
//!             "greeting.hello",                  // reachable as cadm.greeting.hello(..)
//!             Arity::Exactly(1),
//!             "hello(name) -> str",              // shown in editor completion
//!             "Greets someone.",
//!             |_ctx, args| Ok(Value::str(format!("hello, {}", args[0]))),
//!         );
//!     }
//! }
//!
//! let mut lib = Stdlib::with_defaults();
//! lib.install(&Greeting);
//! assert!(lib.get("greeting.hello").is_some());
//! ```
//!
//! Names of the form `type.method` (e.g. `chan.send`) are also callable as methods:
//! `x.send(v)` on a channel dispatches to `chan.send`.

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
use crate::value::{ChanCap, Value, VmChannel, VmError, VmResult};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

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

#[derive(Clone, Default)]
pub struct Stdlib {
    map: BTreeMap<String, Builtin>,
}

impl Stdlib {
    pub fn empty() -> Stdlib {
        Stdlib::default()
    }

    /// Core, channels, math, text, collections and perf.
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

    /// Registers (or replaces) a builtin.
    pub fn register<F>(&mut self, name: &str, arity: Arity, sig: &str, doc: &str, f: F)
    where
        F: Fn(&mut Ctx<'_>, &[Value]) -> VmResult<Value> + Send + Sync + 'static,
    {
        self.map.insert(
            name.to_string(),
            Builtin { name: name.to_string(), arity, sig: sig.to_string(), doc: doc.to_string(), f: Arc::new(f) },
        );
    }

    pub fn get(&self, name: &str) -> Option<&Builtin> {
        self.map.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Builtin> {
        self.map.values()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// JSON description used to generate editor completions (`cadmium stdlib --json`).
    pub fn to_json(&self) -> String {
        fn esc(s: &str) -> String {
            let mut o = String::new();
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                    c => o.push(c),
                }
            }
            o
        }
        let items: Vec<String> = self
            .map
            .values()
            .map(|b| {
                format!(
                    "  {{\"name\": \"{}\", \"signature\": \"{}\", \"doc\": \"{}\"}}",
                    esc(&b.name),
                    esc(&b.sig),
                    esc(&b.doc)
                )
            })
            .collect();
        format!("[\n{}\n]\n", items.join(",\n"))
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
