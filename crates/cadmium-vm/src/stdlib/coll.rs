use super::*;

pub struct CollModule;

impl StdModule for CollModule {
    fn name(&self) -> &'static str {
        "collections"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("list", "List utilities and methods.", |ns| {
            ns.register("of", Arity::AtLeast(0), "list.of(...values) -> list", "Builds a list.", |_c, a| Ok(Value::List(Arc::new(a.to_vec()))));
            ns.register("new", Arity::Exactly(0), "list.new() -> list", "Creates an empty list.", |_c, _a| Ok(Value::List(Arc::new(Vec::new()))));
            ns.register("push", Arity::Exactly(2), "list.push(l, value) -> list", "Returns a new list with value appended.", |_c, a| match &a[0] {
                Value::List(l) => {
                    let mut next = (**l).clone();
                    next.push(a[1].clone());
                    Ok(Value::List(Arc::new(next)))
                }
                other => Err(VmError::rt(format!("list.push: expected list, got {}", other.type_name()))),
            });
            ns.register("set", Arity::Exactly(3), "list.set(l, index, value) -> list", "Returns a new list with element at index replaced.", |_c, a| match &a[0] {
                Value::List(l) => {
                    let i = arg_int(a, 1, "list.set")?;
                    let idx = usize::try_from(i).ok().filter(|&x| x < l.len()).ok_or_else(|| {
                        VmError::rt(format!("list.set: index {i} out of bounds for len {}", l.len()))
                    })?;
                    let mut next = (**l).clone();
                    next[idx] = a[2].clone();
                    Ok(Value::List(Arc::new(next)))
                }
                other => Err(VmError::rt(format!("list.set: expected list, got {}", other.type_name()))),
            });
            ns.register("len", Arity::Exactly(1), "list.len(l) -> int", "Number of elements.", |_c, a| match &a[0] {
                Value::List(l) => Ok(Value::Int(l.len() as i64)),
                other => Err(VmError::rt(format!("list.len: expected list, got {}", other.type_name()))),
            });
            ns.register("get", Arity::Exactly(2), "list.get(l, index) -> value | null", "Element at index (null when out of range).", |_c, a| match &a[0] {
                Value::List(l) => {
                    let i = arg_int(a, 1, "list.get")?;
                    Ok(usize::try_from(i).ok().and_then(|i| l.get(i)).cloned().unwrap_or(Value::Null))
                }
                other => Err(VmError::rt(format!("list.get: expected list, got {}", other.type_name()))),
            });
            ns.register("slice", Arity::Exactly(3), "list.slice(l, start, end) -> list", "Sub-list [start..end], clamped to bounds.", |_c, a| match &a[0] {
                Value::List(l) => {
                    let s = arg_int(a, 1, "list.slice")?;
                    let e = arg_int(a, 2, "list.slice")?;
                    let len = l.len();
                    let s_idx = usize::try_from(s.max(0)).unwrap_or(len).min(len);
                    let e_idx = usize::try_from(e.max(0)).unwrap_or(len).min(len);
                    let slice = if s_idx >= e_idx { Vec::new() } else { l[s_idx..e_idx].to_vec() };
                    Ok(Value::List(Arc::new(slice)))
                }
                other => Err(VmError::rt(format!("list.slice: expected list, got {}", other.type_name()))),
            });
            ns.register("concat", Arity::Exactly(2), "list.concat(a, b) -> list", "Concatenates two lists.", |_c, a| match (&a[0], &a[1]) {
                (Value::List(la), Value::List(lb)) => {
                    let mut out = Vec::with_capacity(la.len() + lb.len());
                    out.extend_from_slice(la);
                    out.extend_from_slice(lb);
                    Ok(Value::List(Arc::new(out)))
                }
                (Value::List(_), other) => Err(VmError::rt(format!("list.concat: expected list, got {}", other.type_name()))),
                (other, _) => Err(VmError::rt(format!("list.concat: expected list, got {}", other.type_name()))),
            });
            ns.register("contains", Arity::Exactly(2), "list.contains(l, value) -> bool", "Returns true if value is in list.", |_c, a| match &a[0] {
                Value::List(l) => Ok(Value::Bool(l.iter().any(|x| x == &a[1]))),
                other => Err(VmError::rt(format!("list.contains: expected list, got {}", other.type_name()))),
            });
            ns.register("reverse", Arity::Exactly(1), "list.reverse(l) -> list", "Returns a new list in reverse order.", |_c, a| match &a[0] {
                Value::List(l) => {
                    let mut rev = (**l).clone();
                    rev.reverse();
                    Ok(Value::List(Arc::new(rev)))
                }
                other => Err(VmError::rt(format!("list.reverse: expected list, got {}", other.type_name()))),
            });
            ns.register("join", Arity::Exactly(2), "list.join(l, sep) -> str", "Joins stringified list elements with sep.", |_c, a| match &a[0] {
                Value::List(l) => {
                    let sep = arg_str(a, 1, "list.join")?;
                    let parts: Vec<String> = l.iter().map(ToString::to_string).collect();
                    Ok(Value::str(parts.join(sep)))
                }
                other => Err(VmError::rt(format!("list.join: expected list, got {}", other.type_name()))),
            });
        });

        lib.namespace("map", "Map utilities and methods.", |ns| {
            ns.register("new", Arity::Exactly(0), "map.new() -> map", "Creates an empty map.", |_c, _a| {
                Ok(Value::Map(Arc::new(std::collections::BTreeMap::new())))
            });
            ns.register("set", Arity::Exactly(3), "map.set(m, key, value) -> map", "Returns a new map with key set to value.", |_c, a| match &a[0] {
                Value::Map(m) => {
                    let key = arg_str(a, 1, "map.set")?.to_string();
                    let mut next = (**m).clone();
                    next.insert(key, a[2].clone());
                    Ok(Value::Map(Arc::new(next)))
                }
                other => Err(VmError::rt(format!("map.set: expected map, got {}", other.type_name()))),
            });
            ns.register("entries", Arity::Exactly(1), "map.entries(m) -> list", "Returns sorted [key, value] pairs.", |_c, a| match &a[0] {
                Value::Map(m) => Ok(Value::List(Arc::new(
                    m.iter().map(|(k, v)| Value::List(Arc::new(vec![Value::str(k), v.clone()]))).collect(),
                ))),
                other => Err(VmError::rt(format!("map.entries: expected map, got {}", other.type_name()))),
            });
            ns.register("merge", Arity::Exactly(2), "map.merge(a, b) -> map", "Returns a new map with all entries of b merged over a.", |_c, a| match (&a[0], &a[1]) {
                (Value::Map(ma), Value::Map(mb)) => {
                    let mut next = (**ma).clone();
                    for (k, v) in mb.iter() {
                        next.insert(k.clone(), v.clone());
                    }
                    Ok(Value::Map(Arc::new(next)))
                }
                (Value::Map(_), other) => Err(VmError::rt(format!("map.merge: expected map, got {}", other.type_name()))),
                (other, _) => Err(VmError::rt(format!("map.merge: expected map, got {}", other.type_name()))),
            });
            ns.register("get", Arity::Exactly(2), "map.get(m, key) -> value | null", "Value for key (null if absent).", |_c, a| match &a[0] {
                Value::Map(m) => Ok(m.get(arg_str(a, 1, "map.get")?).cloned().unwrap_or(Value::Null)),
                other => Err(VmError::rt(format!("map.get: expected map, got {}", other.type_name()))),
            });
            ns.register("has", Arity::Exactly(2), "map.has(m, key) -> bool", "Whether the key exists.", |_c, a| match &a[0] {
                Value::Map(m) => Ok(Value::Bool(m.contains_key(arg_str(a, 1, "map.has")?))),
                other => Err(VmError::rt(format!("map.has: expected map, got {}", other.type_name()))),
            });
            ns.register("keys", Arity::Exactly(1), "map.keys(m) -> list", "Sorted keys.", |_c, a| match &a[0] {
                Value::Map(m) => Ok(Value::List(Arc::new(m.keys().map(Value::str).collect()))),
                other => Err(VmError::rt(format!("map.keys: expected map, got {}", other.type_name()))),
            });
            ns.register("len", Arity::Exactly(1), "map.len(m) -> int", "Number of entries.", |_c, a| match &a[0] {
                Value::Map(m) => Ok(Value::Int(m.len() as i64)),
                other => Err(VmError::rt(format!("map.len: expected map, got {}", other.type_name()))),
            });
            ns.register("remove", Arity::Exactly(2), "map.remove(m, key) -> map", "Returns a new map without key.", |_c, a| match &a[0] {
                Value::Map(m) => {
                    let key = arg_str(a, 1, "map.remove")?;
                    let mut next = (**m).clone();
                    next.remove(key);
                    Ok(Value::Map(Arc::new(next)))
                }
                other => Err(VmError::rt(format!("map.remove: expected map, got {}", other.type_name()))),
            });
            ns.register("values", Arity::Exactly(1), "map.values(m) -> list", "Values in sorted key order.", |_c, a| match &a[0] {
                Value::Map(m) => Ok(Value::List(Arc::new(m.values().cloned().collect()))),
                other => Err(VmError::rt(format!("map.values: expected map, got {}", other.type_name()))),
            });
        });
    }
}
