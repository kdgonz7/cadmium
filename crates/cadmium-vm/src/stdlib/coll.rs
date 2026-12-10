use super::*;

pub struct CollModule;

impl StdModule for CollModule {
    fn name(&self) -> &'static str {
        "collections"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.register("list.of", Arity::AtLeast(0), "list.of(...values) -> list", "Builds a list.", |_c, a| Ok(Value::List(Arc::new(a.to_vec()))));
        lib.register("list.new", Arity::Exactly(0), "list.new() -> list", "Creates an empty list.", |_c, _a| Ok(Value::List(Arc::new(Vec::new()))));
        lib.register("list.push", Arity::Exactly(2), "list.push(l, value) -> list", "Returns a new list with value appended.", |_c, a| match &a[0] {
            Value::List(l) => {
                let mut next = (**l).clone();
                next.push(a[1].clone());
                Ok(Value::List(Arc::new(next)))
            }
            other => Err(VmError::rt(format!("list.push: expected list, got {}", other.type_name()))),
        });
        lib.register("list.set", Arity::Exactly(3), "list.set(l, index, value) -> list", "Returns a new list with element at index replaced.", |_c, a| match &a[0] {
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
        lib.register("list.len", Arity::Exactly(1), "list.len(l) -> int", "Number of elements.", |_c, a| match &a[0] {
            Value::List(l) => Ok(Value::Int(l.len() as i64)),
            other => Err(VmError::rt(format!("list.len: expected list, got {}", other.type_name()))),
        });
        lib.register("list.get", Arity::Exactly(2), "list.get(l, index) -> value | null", "Element at index (null when out of range).", |_c, a| match &a[0] {
            Value::List(l) => {
                let i = arg_int(a, 1, "list.get")?;
                Ok(usize::try_from(i).ok().and_then(|i| l.get(i)).cloned().unwrap_or(Value::Null))
            }
            other => Err(VmError::rt(format!("list.get: expected list, got {}", other.type_name()))),
        });
        lib.register("map.new", Arity::Exactly(0), "map.new() -> map", "Creates an empty map.", |_c, _a| {
            Ok(Value::Map(Arc::new(std::collections::BTreeMap::new())))
        });
        lib.register("map.set", Arity::Exactly(3), "map.set(m, key, value) -> map", "Returns a new map with key set to value.", |_c, a| match &a[0] {
            Value::Map(m) => {
                let key = arg_str(a, 1, "map.set")?.to_string();
                let mut next = (**m).clone();
                next.insert(key, a[2].clone());
                Ok(Value::Map(Arc::new(next)))
            }
            other => Err(VmError::rt(format!("map.set: expected map, got {}", other.type_name()))),
        });
        lib.register("map.entries", Arity::Exactly(1), "map.entries(m) -> list", "Returns sorted [key, value] pairs.", |_c, a| match &a[0] {
            Value::Map(m) => Ok(Value::List(Arc::new(
                m.iter().map(|(k, v)| Value::List(Arc::new(vec![Value::str(k), v.clone()]))).collect(),
            ))),
            other => Err(VmError::rt(format!("map.entries: expected map, got {}", other.type_name()))),
        });
        lib.register("map.merge", Arity::Exactly(2), "map.merge(a, b) -> map", "Returns a new map with all entries of b merged over a.", |_c, a| match (&a[0], &a[1]) {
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
        lib.register("map.get", Arity::Exactly(2), "map.get(m, key) -> value | null", "Value for key (null if absent).", |_c, a| match &a[0] {
            Value::Map(m) => Ok(m.get(arg_str(a, 1, "map.get")?).cloned().unwrap_or(Value::Null)),
            other => Err(VmError::rt(format!("map.get: expected map, got {}", other.type_name()))),
        });
        lib.register("map.has", Arity::Exactly(2), "map.has(m, key) -> bool", "Whether the key exists.", |_c, a| match &a[0] {
            Value::Map(m) => Ok(Value::Bool(m.contains_key(arg_str(a, 1, "map.has")?))),
            other => Err(VmError::rt(format!("map.has: expected map, got {}", other.type_name()))),
        });
        lib.register("map.keys", Arity::Exactly(1), "map.keys(m) -> list", "Sorted keys.", |_c, a| match &a[0] {
            Value::Map(m) => Ok(Value::List(Arc::new(m.keys().map(Value::str).collect()))),
            other => Err(VmError::rt(format!("map.keys: expected map, got {}", other.type_name()))),
        });
        lib.register("map.len", Arity::Exactly(1), "map.len(m) -> int", "Number of entries.", |_c, a| match &a[0] {
            Value::Map(m) => Ok(Value::Int(m.len() as i64)),
            other => Err(VmError::rt(format!("map.len: expected map, got {}", other.type_name()))),
        });
    }
}
