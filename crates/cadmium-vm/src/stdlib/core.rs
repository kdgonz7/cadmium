use super::*;
use std::time::Duration;

pub struct CoreModule;

fn join(args: &[Value]) -> String {
    let mut s = String::new();
    for a in args {
        s.push_str(&a.to_string());
    }
    s
}

impl StdModule for CoreModule {
    fn name(&self) -> &'static str {
        "core"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.register("print", Arity::AtLeast(0), "print(...values)", "Prints values with no separator and no newline.", |ctx, args| {
            ctx.rt.write_out(&join(args));
            Ok(Value::Null)
        });
        lib.register("println", Arity::AtLeast(0), "println(...values)", "Prints values with no separator, then a newline.", |ctx, args| {
            let mut s = join(args);
            s.push('\n');
            ctx.rt.write_out(&s);
            Ok(Value::Null)
        });
        lib.register("type_of", Arity::Exactly(1), "type_of(value) -> str", "Name of the value's type.", |_c, a| {
            Ok(Value::str(a[0].type_name()))
        });
        lib.register("to_str", Arity::Exactly(1), "to_str(value) -> str", "Display form of any value.", |_c, a| {
            Ok(Value::str(a[0].to_string()))
        });
        lib.register("to_int", Arity::Exactly(1), "to_int(value) -> int", "Converts ints, floats (truncating) and numeric strings.", |_c, a| {
            match &a[0] {
                Value::Int(i) => Ok(Value::Int(*i)),
                Value::Float(f) if f.is_finite() && f.abs() < 9.2e18 => Ok(Value::Int(*f as i64)),
                Value::Str(s) => s
                    .trim()
                    .parse::<i64>()
                    .map(Value::Int)
                    .map_err(|_| VmError::rt(format!("cannot convert {s:?} to int"))),
                Value::Bool(b) => Ok(Value::Int(*b as i64)),
                other => Err(VmError::rt(format!("cannot convert {} to int", other.type_name()))),
            }
        });
        lib.register("to_float", Arity::Exactly(1), "to_float(value) -> float", "Converts numbers and numeric strings.", |_c, a| {
            match &a[0] {
                Value::Int(i) => Ok(Value::Float(*i as f64)),
                Value::Float(f) => Ok(Value::Float(*f)),
                Value::Str(s) => s
                    .trim()
                    .parse::<f64>()
                    .map(Value::Float)
                    .map_err(|_| VmError::rt(format!("cannot convert {s:?} to float"))),
                other => Err(VmError::rt(format!("cannot convert {} to float", other.type_name()))),
            }
        });
        lib.register("len", Arity::Exactly(1), "len(value) -> int", "Length of a str (chars), buffer (bytes), list or map; queued messages of a chan.", |_c, a| {
            Ok(Value::Int(match &a[0] {
                Value::Str(s) => s.chars().count() as i64,
                Value::Bytes(b) | Value::Shared(b) => b.len() as i64,
                Value::List(l) => l.len() as i64,
                Value::Map(m) => m.len() as i64,
                Value::Chan(c, _) => c.chan.len() as i64,
                other => return Err(VmError::rt(format!("len() of {}", other.type_name()))),
            }))
        });
        lib.register("refs", Arity::Exactly(1), "refs(value) -> int", "Reference count of the value's allocation (shared buffers count every channel holding them).", |_c, a| {
            a[0].ref_count().map(|n| Value::Int(n as i64)).ok_or_else(|| VmError::rt(format!("{} has no reference count", a[0].type_name())))
        });
        lib.register("sleep", Arity::Exactly(1), "sleep(ms)", "Sleeps the calling worker for `ms` milliseconds.", |ctx, a| {
            let ms = arg_int(a, 0, "sleep")?;
            if ms < 0 {
                return Err(VmError::rt("sleep: negative duration"));
            }
            if let Some(w) = ctx.worker {
                w.idle.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(ms as u64));
            if let Some(w) = ctx.worker {
                w.idle.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(Value::Null)
        });
        lib.register("assert", Arity::Range(1, 2), "assert(cond, [message])", "Fails the program if `cond` is falsy.", |_c, a| {
            if a[0].truthy() {
                Ok(Value::Null)
            } else {
                Err(VmError::rt(match a.get(1) {
                    Some(m) => format!("assertion failed: {m}"),
                    None => "assertion failed".to_string(),
                }))
            }
        });
        lib.register("clone", Arity::Exactly(1), "clone(value) -> value", "Deep-clones data structures (bytes, list, map) so the original remains usable after a move.", |_c, a| {
            Ok(a[0].deep_clone())
        });
        lib.register("namespace", Arity::Range(1, 2), "namespace(path, [doc]) -> namespace", "Opens or creates a nested namespace under cadm.", |ctx, a| {
            let p = arg_str(a, 0, "namespace")?;
            let doc = match opt(a, 1) {
                None => "",
                Some(_) => arg_str(a, 1, "namespace doc")?,
            };
            ctx.rt.root.ensure_namespace(p, doc).map(Value::Namespace)
        });
        lib.register("define", Arity::Range(2, 4), "define(path, value, [sig, doc]) -> value", "Defines a builtin function or value at path under cadm (creating intermediate namespaces).", |ctx, a| {
            let p = arg_str(a, 0, "define")?;
            let sig = match opt(a, 2) {
                None => None,
                Some(_) => Some(arg_str(a, 2, "define sig")?),
            };
            let doc = match opt(a, 3) {
                None => None,
                Some(_) => Some(arg_str(a, 3, "define doc")?),
            };
            ctx.rt.root.define_with_doc(p, a[1].clone(), sig, doc)
        });
    }
}
