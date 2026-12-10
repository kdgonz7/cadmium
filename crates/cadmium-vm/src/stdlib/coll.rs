use super::*;

pub struct CollModule;

impl StdModule for CollModule {
    fn name(&self) -> &'static str {
        "collections"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.register("list.of", Arity::AtLeast(0), "list.of(...values) -> list", "Builds a list.", |_c, a| Ok(Value::List(Arc::new(a.to_vec()))));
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
