use super::*;
use std::collections::BTreeMap;

pub struct SysModule;

fn escape_json_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json(v: &Value, out: &mut String) -> VmResult<()> {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => {
            if !f.is_finite() {
                return Err(VmError::rt("json.stringify: cannot serialize non-finite float"));
            }
            out.push_str(&f.to_string());
        }
        Value::Str(s) => escape_json_str(s, out),
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(item, out)?;
            }
            out.push(']');
        }
        Value::Map(map) => {
            out.push('{');
            for (i, (k, val)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_json_str(k, out);
                out.push(':');
                write_json(val, out)?;
            }
            out.push('}');
        }
        other => {
            return Err(VmError::rt(format!(
                "json.stringify: cannot serialize value of type {}",
                other.type_name()
            )))
        }
    }
    Ok(())
}

struct JsonParser<'a> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while matches!(self.src.get(self.pos), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn err(&self, msg: impl Into<String>) -> VmError {
        VmError::rt(format!("json.parse at byte {}: {}", self.pos, msg.into()))
    }

    fn parse_value(&mut self) -> VmResult<Value> {
        if self.depth > 256 {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => self.lit(b"null", Value::Null),
            Some(b't') => self.lit(b"true", Value::Bool(true)),
            Some(b'f') => self.lit(b"false", Value::Bool(false)),
            Some(b'"') => self.parse_str().map(Value::str),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(c) => Err(self.err(format!("unexpected character {:?}", c as char))),
            None => Err(self.err("unexpected end of input")),
        }
    }

    fn lit(&mut self, expected: &[u8], val: Value) -> VmResult<Value> {
        if self.src[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(val)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn parse_hex4(&mut self) -> VmResult<u16> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self.bump().ok_or_else(|| self.err("incomplete \\u escape"))?;
            let d = (b as char)
                .to_digit(16)
                .ok_or_else(|| self.err("invalid hex digit in \\u escape"))?;
            val = (val << 4) | (d as u16);
        }
        Ok(val)
    }

    fn parse_str(&mut self) -> VmResult<String> {
        if self.bump() != Some(b'"') {
            return Err(self.err("expected '\"'"));
        }
        let mut out = String::new();
        loop {
            let b = self.bump().ok_or_else(|| self.err("unterminated string"))?;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.bump().ok_or_else(|| self.err("unterminated escape"))?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0c'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(self.err("unpaired high surrogate"));
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.err("invalid low surrogate"));
                                }
                                let cp = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                let ch = char::from_u32(cp).ok_or_else(|| self.err("invalid unicode scalar"))?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(code as u32)
                                    .ok_or_else(|| self.err("invalid unicode codepoint"))?;
                                out.push(ch);
                            }
                        }
                        other => return Err(self.err(format!("invalid escape \\{}", other as char))),
                    }
                }
                c if c < 0x20 => return Err(self.err("unescaped control character in string")),
                c if c < 0x80 => out.push(c as char),
                _ => {
                    let start = self.pos - 1;
                    let rest = std::str::from_utf8(&self.src[start..])
                        .map_err(|_| self.err("invalid UTF-8 in string"))?;
                    let ch = rest.chars().next().ok_or_else(|| self.err("invalid UTF-8"))?;
                    self.pos = start + ch.len_utf8();
                    out.push(ch);
                }
            }
        }
    }

    fn parse_number(&mut self) -> VmResult<Value> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("invalid number")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit after '.'"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected exponent digit"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).unwrap();
        if !is_float {
            if let Ok(i) = text.parse::<i64>() {
                return Ok(Value::Int(i));
            }
        }
        text.parse::<f64>()
            .map(Value::Float)
            .map_err(|_| self.err("number out of range"))
    }

    fn parse_array(&mut self) -> VmResult<Value> {
        self.bump(); // '['
        self.depth += 1;
        let mut out = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.bump();
            self.depth -= 1;
            return Ok(Value::List(Arc::new(out)));
        }
        loop {
            out.push(self.parse_value()?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err(self.err("expected ',' or ']'")),
            }
        }
        self.depth -= 1;
        Ok(Value::List(Arc::new(out)))
    }

    fn parse_object(&mut self) -> VmResult<Value> {
        self.bump(); // '{'
        self.depth += 1;
        let mut out = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.bump();
            self.depth -= 1;
            return Ok(Value::Map(Arc::new(out)));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected string key in object"));
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            let val = self.parse_value()?;
            out.insert(key, val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(self.err("expected ',' or '}'")),
            }
        }
        self.depth -= 1;
        Ok(Value::Map(Arc::new(out)))
    }
}

impl StdModule for SysModule {
    fn name(&self) -> &'static str {
        "sys"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("env", "Process environment and host information.", |ns| {
            ns.register("get", Arity::Range(1, 2), "env.get(name, [default]) -> str | null", "Reads an environment variable, returning default (or null) if unset.", |_c, a| {
                let key = arg_str(a, 0, "env.get")?;
                Ok(match std::env::var(key) {
                    Ok(v) => Value::str(v),
                    Err(_) => a.get(1).cloned().unwrap_or(Value::Null),
                })
            });
            ns.register("cwd", Arity::Exactly(0), "env.cwd() -> str", "Returns the current working directory.", |_c, _a| {
                std::env::current_dir()
                    .map(|p| Value::str(p.to_string_lossy()))
                    .map_err(|e| VmError::rt(format!("env.cwd: {e}")))
            });
            ns.register("os", Arity::Exactly(0), "env.os() -> str", "Returns the operating system name.", |_c, _a| {
                Ok(Value::str(std::env::consts::OS))
            });
            ns.register("cpus", Arity::Exactly(0), "env.cpus() -> int", "Returns available CPU parallelism.", |_c, _a| {
                let n = std::thread::available_parallelism().map(|v| v.get()).unwrap_or(1);
                Ok(Value::Int(n as i64))
            });
        });

        lib.namespace("json", "JSON serialization and parsing.", |ns| {
            ns.register("stringify", Arity::Exactly(1), "json.stringify(value) -> str", "Serializes a value (null, bool, int, float, str, list, map) to JSON.", |_c, a| {
                let mut out = String::new();
                write_json(&a[0], &mut out)?;
                Ok(Value::str(out))
            });
            ns.register("parse", Arity::Exactly(1), "json.parse(text) -> value", "Parses a JSON string into Cadmium values.", |_c, a| {
                let text = arg_str(a, 0, "json.parse")?;
                let mut p = JsonParser { src: text.as_bytes(), pos: 0, depth: 0 };
                let v = p.parse_value()?;
                p.skip_ws();
                if p.pos != p.src.len() {
                    return Err(p.err("trailing characters after JSON value"));
                }
                Ok(v)
            });
        });
    }
}
