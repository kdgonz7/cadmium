use super::*;

pub struct TextModule;

fn check_enc(enc: &str) -> VmResult<()> {
    match enc.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" | "ascii" => Ok(()),
        other => Err(VmError::rt(format!("unsupported encoding {other:?} (utf-8, ascii)"))),
    }
}

impl StdModule for TextModule {
    fn name(&self) -> &'static str {
        "text"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.register("str.to", Arity::Exactly(2), "str.to(bytes, encoding) -> str", "Decodes bytes into a string (\"utf-8\" or \"ascii\"); fails on invalid input.", |_c, a| {
            let b = arg_bytes(a, 0, "str.to")?;
            let enc = arg_str(a, 1, "str.to")?;
            check_enc(enc)?;
            if enc.eq_ignore_ascii_case("ascii") && !b.is_ascii() {
                return Err(VmError::rt("str.to: bytes are not valid ascii"));
            }
            std::str::from_utf8(b).map(Value::str).map_err(|e| VmError::rt(format!("str.to: invalid utf-8: {e}")))
        });
        lib.register("str.from", Arity::Exactly(2), "str.from(str, encoding) -> bytes", "Encodes a string into bytes.", |_c, a| {
            let s = arg_str(a, 0, "str.from")?;
            let enc = arg_str(a, 1, "str.from")?;
            check_enc(enc)?;
            if enc.eq_ignore_ascii_case("ascii") && !s.is_ascii() {
                return Err(VmError::rt("str.from: string is not ascii"));
            }
            Ok(Value::bytes(s.as_bytes().to_vec()))
        });
        lib.register("str.len", Arity::Exactly(1), "str.len(s) -> int", "Number of characters.", |_c, a| {
            Ok(Value::Int(arg_str(a, 0, "str.len")?.chars().count() as i64))
        });
        lib.register("str.upper", Arity::Exactly(1), "str.upper(s) -> str", "Uppercase.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.upper")?.to_uppercase())));
        lib.register("str.lower", Arity::Exactly(1), "str.lower(s) -> str", "Lowercase.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.lower")?.to_lowercase())));
        lib.register("str.trim", Arity::Exactly(1), "str.trim(s) -> str", "Strips surrounding whitespace.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.trim")?.trim())));
        lib.register("str.contains", Arity::Exactly(2), "str.contains(s, needle) -> bool", "Substring test.", |_c, a| {
            Ok(Value::Bool(arg_str(a, 0, "str.contains")?.contains(arg_str(a, 1, "str.contains")?)))
        });
        lib.register("str.split", Arity::Exactly(2), "str.split(s, sep) -> list", "Splits on a non-empty separator.", |_c, a| {
            let sep = arg_str(a, 1, "str.split")?;
            if sep.is_empty() {
                return Err(VmError::rt("str.split: empty separator"));
            }
            Ok(Value::List(Arc::new(arg_str(a, 0, "str.split")?.split(sep).map(Value::str).collect())))
        });
        lib.register("str.replace", Arity::Exactly(3), "str.replace(s, from, to) -> str", "Replaces all occurrences.", |_c, a| {
            let from = arg_str(a, 1, "str.replace")?;
            if from.is_empty() {
                return Err(VmError::rt("str.replace: empty pattern"));
            }
            Ok(Value::str(arg_str(a, 0, "str.replace")?.replace(from, arg_str(a, 2, "str.replace")?)))
        });
        lib.register("bytes.len", Arity::Exactly(1), "bytes.len(b) -> int", "Number of bytes.", |_c, a| {
            Ok(Value::Int(arg_bytes(a, 0, "bytes.len")?.len() as i64))
        });
    }
}
