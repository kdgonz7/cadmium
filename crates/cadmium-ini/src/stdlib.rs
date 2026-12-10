use crate::parser::{parse, parse_parallel};
use cadmium_chan::Exec;
use cadmium_vm::stdlib::{arg_int, arg_str, opt};
use cadmium_vm::{Arity, StdModule, Stdlib, Value, VmError, VmResult};
use std::sync::Arc;

pub struct IniModule;

fn parse_opts(args: &[Value], start_idx: usize, who: &str) -> VmResult<(Option<usize>, Exec)> {
    let workers = match opt(args, start_idx) {
        None => None,
        Some(_) => {
            let n = arg_int(args, start_idx, &format!("{who} workers"))?;
            let w = usize::try_from(n).ok().filter(|&v| v > 0).ok_or_else(|| {
                VmError::rt(format!("{who}: workers must be a positive integer"))
            })?;
            Some(w)
        }
    };
    let exec = match opt(args, start_idx + 1) {
        None => Exec::RoundRobin,
        Some(_) => {
            let s = arg_str(args, start_idx + 1, &format!("{who} exec"))?;
            Exec::parse(s).ok_or_else(|| {
                VmError::rt(format!("{who}: unknown exec mode {s:?} (thread, round_robin, lottery)"))
            })?
        }
    };
    Ok((workers, exec))
}

fn run_parse(text: &str, workers: Option<usize>, exec: Exec) -> VmResult<Value> {
    let doc = match workers {
        None => parse(text),
        Some(w) => parse_parallel(text, w, exec),
    }
    .map_err(|e| VmError::rt(format!("ini parse error: {e}")))?;
    Ok(doc.to_value())
}

impl StdModule for IniModule {
    fn name(&self) -> &'static str {
        "ini"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("ini", "Multithreaded Cadmium INI parser.", |ns| {
            ns.register(
                "parse",
                Arity::Range(1, 3),
                "ini.parse(text, [workers, exec]) -> map",
                "Parses an INI string in parallel across channel workers and returns a map of sections.",
                |_c, a| {
                    let text = arg_str(a, 0, "ini.parse")?;
                    let (workers, exec) = parse_opts(a, 1, "ini.parse")?;
                    run_parse(text, workers, exec)
                },
            );
            ns.register(
                "parse_file",
                Arity::Range(1, 3),
                "ini.parse_file(path, [workers, exec]) -> map",
                "Reads and parses an INI file in parallel across channel workers.",
                |_c, a| {
                    let path = arg_str(a, 0, "ini.parse_file")?;
                    let (workers, exec) = parse_opts(a, 1, "ini.parse_file")?;
                    let text = std::fs::read_to_string(path)
                        .map_err(|e| VmError::rt(format!("ini.parse_file({path}): {e}")))?;
                    run_parse(&text, workers, exec)
                },
            );
            ns.register(
                "get",
                Arity::Exactly(3),
                "ini.get(doc, section, key) -> str | null",
                "Looks up a key in a parsed INI document map (use \"\" for global keys).",
                |_c, a| {
                    let doc = match &a[0] {
                        Value::Map(m) => m,
                        other => return Err(VmError::rt(format!("ini.get: expected map, got {}", other.type_name()))),
                    };
                    let sec = arg_str(a, 1, "ini.get section")?;
                    let key = arg_str(a, 2, "ini.get key")?;
                    let val = doc.get(sec).and_then(|v| match v {
                        Value::Map(m) => m.get(key).cloned(),
                        _ => None,
                    });
                    Ok(val.unwrap_or(Value::Null))
                },
            );
            ns.register(
                "sections",
                Arity::Exactly(1),
                "ini.sections(doc) -> list",
                "Returns the sorted list of section names in a parsed INI document.",
                |_c, a| match &a[0] {
                    Value::Map(m) => Ok(Value::List(Arc::new(m.keys().map(Value::str).collect()))),
                    other => Err(VmError::rt(format!("ini.sections: expected map, got {}", other.type_name()))),
                },
            );
        });
    }
}
