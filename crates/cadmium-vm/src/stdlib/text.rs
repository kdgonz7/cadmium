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
        lib.namespace("str", "UTF-8 string utilities and methods.", |ns| {
            ns.register("to", Arity::Exactly(2), "str.to(bytes, encoding) -> str", "Decodes bytes into a string (\"utf-8\" or \"ascii\"); fails on invalid input.", |_c, a| {
                let b = arg_bytes(a, 0, "str.to")?;
                let enc = arg_str(a, 1, "str.to")?;
                check_enc(enc)?;
                if enc.eq_ignore_ascii_case("ascii") && !b.is_ascii() {
                    return Err(VmError::rt("str.to: bytes are not valid ascii"));
                }
                std::str::from_utf8(b).map(Value::str).map_err(|e| VmError::rt(format!("str.to: invalid utf-8: {e}")))
            });
            ns.register("from", Arity::Exactly(2), "str.from(str, encoding) -> bytes", "Encodes a string into bytes.", |_c, a| {
                let s = arg_str(a, 0, "str.from")?;
                let enc = arg_str(a, 1, "str.from")?;
                check_enc(enc)?;
                if enc.eq_ignore_ascii_case("ascii") && !s.is_ascii() {
                    return Err(VmError::rt("str.from: string is not ascii"));
                }
                Ok(Value::bytes(s.as_bytes().to_vec()))
            });
            ns.register("len", Arity::Exactly(1), "str.len(s) -> int", "Number of characters.", |_c, a| {
                Ok(Value::Int(arg_str(a, 0, "str.len")?.chars().count() as i64))
            });
            ns.register("upper", Arity::Exactly(1), "str.upper(s) -> str", "Uppercase.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.upper")?.to_uppercase())));
            ns.register("lower", Arity::Exactly(1), "str.lower(s) -> str", "Lowercase.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.lower")?.to_lowercase())));
            ns.register("trim", Arity::Exactly(1), "str.trim(s) -> str", "Strips surrounding whitespace.", |_c, a| Ok(Value::str(arg_str(a, 0, "str.trim")?.trim())));
            ns.register("trim_start", Arity::Exactly(1), "str.trim_start(s) -> str", "Strips leading whitespace.", |_c, a| {
                Ok(Value::str(arg_str(a, 0, "str.trim_start")?.trim_start()))
            });
            ns.register("trim_end", Arity::Exactly(1), "str.trim_end(s) -> str", "Strips trailing whitespace.", |_c, a| {
                Ok(Value::str(arg_str(a, 0, "str.trim_end")?.trim_end()))
            });
            ns.register("starts_with", Arity::Exactly(2), "str.starts_with(s, prefix) -> bool", "Prefix test.", |_c, a| {
                Ok(Value::Bool(arg_str(a, 0, "str.starts_with")?.starts_with(arg_str(a, 1, "str.starts_with")?)))
            });
            ns.register("ends_with", Arity::Exactly(2), "str.ends_with(s, suffix) -> bool", "Suffix test.", |_c, a| {
                Ok(Value::Bool(arg_str(a, 0, "str.ends_with")?.ends_with(arg_str(a, 1, "str.ends_with")?)))
            });
            ns.register("index_of", Arity::Exactly(2), "str.index_of(s, needle) -> int", "Char index of first occurrence, or -1 if not found.", |_c, a| {
                let s = arg_str(a, 0, "str.index_of")?;
                let needle = arg_str(a, 1, "str.index_of")?;
                let idx = match s.find(needle) {
                    Some(byte_idx) => s[..byte_idx].chars().count() as i64,
                    None => -1,
                };
                Ok(Value::Int(idx))
            });
            ns.register("slice", Arity::Exactly(3), "str.slice(s, start, end) -> str", "Char-indexed substring [start..end], clamped to bounds.", |_c, a| {
                let s = arg_str(a, 0, "str.slice")?;
                let start = arg_int(a, 1, "str.slice")?;
                let end = arg_int(a, 2, "str.slice")?;
                let len = s.chars().count();
                let s_idx = usize::try_from(start.max(0)).unwrap_or(len).min(len);
                let e_idx = usize::try_from(end.max(0)).unwrap_or(len).min(len);
                if s_idx >= e_idx {
                    return Ok(Value::str(""));
                }
                let b_start = s.char_indices().nth(s_idx).map(|(i, _)| i).unwrap_or(s.len());
                let b_end = s.char_indices().nth(e_idx).map(|(i, _)| i).unwrap_or(s.len());
                Ok(Value::str(&s[b_start..b_end]))
            });
            ns.register("char_at", Arity::Exactly(2), "str.char_at(s, index) -> str | null", "Single-character string at char index, or null if out of range.", |_c, a| {
                let s = arg_str(a, 0, "str.char_at")?;
                let i = arg_int(a, 1, "str.char_at")?;
                if i < 0 {
                    return Ok(Value::Null);
                }
                Ok(match s.chars().nth(i as usize) {
                    Some(ch) => Value::str(ch.to_string()),
                    None => Value::Null,
                })
            });
            ns.register("lines", Arity::Exactly(1), "str.lines(s) -> list", "Splits string into lines (handling \\n and \\r\\n).", |_c, a| {
                let s = arg_str(a, 0, "str.lines")?;
                Ok(Value::List(Arc::new(s.lines().map(Value::str).collect())))
            });
            ns.register("contains", Arity::Exactly(2), "str.contains(s, needle) -> bool", "Substring test.", |_c, a| {
                Ok(Value::Bool(arg_str(a, 0, "str.contains")?.contains(arg_str(a, 1, "str.contains")?)))
            });
            ns.register("split", Arity::Exactly(2), "str.split(s, sep) -> list", "Splits on a non-empty separator.", |_c, a| {
                let sep = arg_str(a, 1, "str.split")?;
                if sep.is_empty() {
                    return Err(VmError::rt("str.split: empty separator"));
                }
                Ok(Value::List(Arc::new(arg_str(a, 0, "str.split")?.split(sep).map(Value::str).collect())))
            });
            ns.register("replace", Arity::Exactly(3), "str.replace(s, from, to) -> str", "Replaces all occurrences.", |_c, a| {
                let from = arg_str(a, 1, "str.replace")?;
                if from.is_empty() {
                    return Err(VmError::rt("str.replace: empty pattern"));
                }
                Ok(Value::str(arg_str(a, 0, "str.replace")?.replace(from, arg_str(a, 2, "str.replace")?)))
            });
        });
        lib.namespace("bytes", "Byte buffer utilities and methods.", |ns| {
            ns.register("len", Arity::Exactly(1), "bytes.len(b) -> int", "Number of bytes.", |_c, a| {
                Ok(Value::Int(arg_bytes(a, 0, "bytes.len")?.len() as i64))
            });
        });
    }
}
