use super::*;
use crate::interp::Interp;
use std::collections::BTreeMap;

pub struct ObjModule;

const TYPE_KEY: &str = "__type__";

impl StdModule for ObjModule {
    fn name(&self) -> &'static str {
        "obj"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("obj", "Typed object helpers and method dispatch.", |ns| {
            ns.register(
                "new",
                Arity::Exactly(1),
                "obj.new(type_name) -> map",
                "Creates a typed object map tagged with __type__.",
                |_c, a| {
                    let ty = arg_str(a, 0, "obj.new")?.to_string();
                    let mut m = BTreeMap::new();
                    m.insert(TYPE_KEY.to_string(), Value::str(ty));
                    Ok(Value::Map(Arc::new(m)))
                },
            );
            ns.register(
                "from",
                Arity::Exactly(2),
                "obj.from(type_name, fields_map) -> map",
                "Creates a typed object map initialized from fields_map.",
                |_c, a| {
                    let ty = arg_str(a, 0, "obj.from")?.to_string();
                    let fields = arg_map(a, 1, "obj.from")?;
                    let mut m = (**fields).clone();
                    m.insert(TYPE_KEY.to_string(), Value::str(ty));
                    Ok(Value::Map(Arc::new(m)))
                },
            );
            ns.register(
                "type",
                Arity::Exactly(1),
                "obj.type(obj) -> str | null",
                "Returns the object's __type__ tag, or null if untyped.",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.type")?;
                    Ok(match m.get(TYPE_KEY) {
                        Some(Value::Str(s)) => Value::Str(s.clone()),
                        _ => Value::Null,
                    })
                },
            );
            ns.register(
                "is",
                Arity::Exactly(2),
                "obj.is(obj, type_name) -> bool",
                "Returns true if obj is a typed object map matching type_name.",
                |_c, a| {
                    let ty = arg_str(a, 1, "obj.is")?;
                    Ok(Value::Bool(match &a[0] {
                        Value::Map(m) => matches!(m.get(TYPE_KEY), Some(Value::Str(s)) if s.as_ref() == ty),
                        _ => false,
                    }))
                },
            );
            ns.register(
                "get",
                Arity::Range(2, 3),
                "obj.get(obj, field, [default]) -> value",
                "Returns field value, or default (null if omitted) when absent.",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.get")?;
                    let field = arg_str(a, 1, "obj.get")?;
                    if let Some(v) = m.get(field) {
                        Ok(v.clone())
                    } else {
                        Ok(a.get(2).cloned().unwrap_or(Value::Null))
                    }
                },
            );
            ns.register(
                "set",
                Arity::Exactly(3),
                "obj.set(obj, field, value) -> map",
                "Returns a new object map with field set to value.",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.set")?;
                    let field = arg_str(a, 1, "obj.set")?;
                    if field == TYPE_KEY {
                        return Err(VmError::rt("obj.set: cannot overwrite `__type__`"));
                    }
                    let mut next = (**m).clone();
                    next.insert(field.to_string(), a[2].clone());
                    Ok(Value::Map(Arc::new(next)))
                },
            );
            ns.register(
                "remove",
                Arity::Exactly(2),
                "obj.remove(obj, field) -> map",
                "Returns a new object map without field (preserves __type__).",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.remove")?;
                    let field = arg_str(a, 1, "obj.remove")?;
                    if field == TYPE_KEY {
                        return Err(VmError::rt("obj.remove: cannot remove `__type__`"));
                    }
                    let mut next = (**m).clone();
                    next.remove(field);
                    Ok(Value::Map(Arc::new(next)))
                },
            );
            ns.register(
                "fields",
                Arity::Exactly(1),
                "obj.fields(obj) -> list",
                "Returns sorted field names excluding __type__.",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.fields")?;
                    let keys = m.keys().filter(|k| k.as_str() != TYPE_KEY).map(Value::str).collect();
                    Ok(Value::List(Arc::new(keys)))
                },
            );
            ns.register(
                "with",
                Arity::Exactly(2),
                "obj.with(obj, patch_map) -> map",
                "Merges patch_map into obj while preserving obj's __type__.",
                |_c, a| {
                    let m = arg_map(a, 0, "obj.with")?;
                    let patch = arg_map(a, 1, "obj.with")?;
                    let mut next = (**m).clone();
                    for (k, v) in patch.iter() {
                        if k != TYPE_KEY {
                            next.insert(k.clone(), v.clone());
                        }
                    }
                    Ok(Value::Map(Arc::new(next)))
                },
            );
            ns.register(
                "call",
                Arity::AtLeast(2),
                "obj.call(obj, method, ...args) -> value",
                "Invokes closure stored at obj[method] with (obj, ...args).",
                |ctx, a| {
                    let m = arg_map(a, 0, "obj.call")?;
                    let method = arg_str(a, 1, "obj.call")?;
                    let closure = match m.get(method) {
                        Some(Value::Closure(c)) => c.clone(),
                        Some(other) => {
                            return Err(VmError::rt(format!(
                                "obj.call: field `{method}` is {}, expected function",
                                other.type_name()
                            )))
                        }
                        None => return Err(VmError::rt(format!("obj.call: method `{method}` not found"))),
                    };
                    let mut call_args = Vec::with_capacity(a.len() - 1);
                    call_args.push(a[0].clone());
                    call_args.extend(a[2..].iter().cloned());
                    let mut it = Interp::new(ctx.rt.clone(), ctx.current.cloned(), ctx.worker.cloned());
                    it.run_function(closure.func, call_args, &closure.captures)
                },
            );
        });
    }
}
