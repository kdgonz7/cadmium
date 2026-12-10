use cadmium_chan::Exec;
use cadmium_ir::Module;
use cadmium_vm::{Runtime, RuntimeConfig, Stdlib, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IniError {
    pub line: usize,
    pub message: String,
}

impl IniError {
    pub fn new(line: usize, message: impl Into<String>) -> Self {
        IniError {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for IniError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for IniError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IniDocument {
    sections: BTreeMap<String, BTreeMap<String, String>>,
}

impl IniDocument {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(
        &mut self,
        section: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.sections
            .entry(section.into())
            .or_default()
            .insert(key.into(), value.into());
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(section)
            .and_then(|s| s.get(key))
            .map(String::as_str)
    }

    pub fn section(&self, name: &str) -> Option<&BTreeMap<String, String>> {
        self.sections.get(name)
    }

    pub fn sections(&self) -> Vec<&str> {
        self.sections.keys().map(String::as_str).collect()
    }

    pub fn entry_count(&self) -> usize {
        self.sections.values().map(|s| s.len()).sum()
    }

    pub fn into_inner(self) -> BTreeMap<String, BTreeMap<String, String>> {
        self.sections
    }

    pub fn to_value(&self) -> Value {
        let mut root = BTreeMap::new();
        for (sec, entries) in &self.sections {
            let mut m = BTreeMap::new();
            for (k, v) in entries {
                m.insert(k.clone(), Value::str(v));
            }
            root.insert(sec.clone(), Value::Map(Arc::new(m)));
        }
        Value::Map(Arc::new(root))
    }
}

static INI_MODULE: OnceLock<Module> = OnceLock::new();

fn compiled_ini_module() -> &'static Module {
    INI_MODULE.get_or_init(|| {
        cadmium_lang::compile(include_str!("ini.cadm")).expect("ini.cadm must compile cleanly")
    })
}

pub fn parse(input: &str) -> Result<IniDocument, IniError> {
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    parse_parallel(input, workers, Exec::RoundRobin)
}

/// Parses `input` using the Cadmium-implemented (`ini.cadm`) channel-backed multithreaded parser.
pub fn parse_parallel(input: &str, workers: usize, exec: Exec) -> Result<IniDocument, IniError> {
    let worker_count = workers.max(1);
    let module = compiled_ini_module().clone();
    let cfg = RuntimeConfig {
        lanes: worker_count.max(4),
        ..RuntimeConfig::default()
    };
    let rt = Runtime::new(module, Stdlib::with_defaults(), cfg)
        .map_err(|e| IniError::new(1, format!("ini runtime init error: {e}")))?;

    let val = rt
        .call_function(
            "parse_ini",
            vec![
                Value::str(input),
                Value::Int(worker_count as i64),
                Value::str(exec.name()),
            ],
        )
        .map_err(|e| IniError::new(1, format!("ini execution error: {e}")))?;

    let errs = rt.worker_errors();
    if !errs.is_empty() {
        return Err(IniError::new(1, errs.join("; ")));
    }

    value_to_document(val)
}

fn value_to_document(val: Value) -> Result<IniDocument, IniError> {
    let Value::Map(root) = val else {
        return Err(IniError::new(
            1,
            format!("ini parser returned {}", val.type_name()),
        ));
    };
    if let Some(Value::Str(msg)) = root.get("__ini_error__") {
        let line = match root.get("__ini_line__") {
            Some(Value::Int(n)) => (*n).max(1) as usize,
            _ => 1,
        };
        return Err(IniError::new(line, msg.as_ref()));
    }

    let mut doc = IniDocument::new();
    for (sec, sec_val) in root.iter() {
        let Value::Map(entries) = sec_val else {
            return Err(IniError::new(1, format!("section `{sec}` is not a map")));
        };
        for (k, v) in entries.iter() {
            let Value::Str(s) = v else {
                return Err(IniError::new(1, format!("value for `{k}` is not a str")));
            };
            doc.insert(sec.as_str(), k.as_str(), s.as_ref());
        }
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_global_sections_comments_and_delimiters() {
        let src = r#"
; leading comment
# hash comment
global_key = root_val

[server]
host = 127.0.0.1 ; inline comment
port : 8080 # colon delimiter
color = #ff00ff
empty =
"#;
        let doc = parse(src).unwrap();
        assert_eq!(doc.get("", "global_key"), Some("root_val"));
        assert_eq!(doc.get("server", "host"), Some("127.0.0.1"));
        assert_eq!(doc.get("server", "port"), Some("8080"));
        assert_eq!(doc.get("server", "color"), Some("#ff00ff"));
        assert_eq!(doc.get("server", "empty"), Some(""));
        assert_eq!(doc.sections(), vec!["", "server"]);
        assert_eq!(doc.entry_count(), 5);
    }

    #[test]
    fn quoted_values_and_escapes() {
        let src = r#"
[text]
a = "hello\n\t\"world\"\\" ; comment after quote
b = 'single \'quoted\' # not a comment'
"#;
        let doc = parse(src).unwrap();
        assert_eq!(doc.get("text", "a"), Some("hello\n\t\"world\"\\"));
        assert_eq!(
            doc.get("text", "b"),
            Some("single 'quoted' # not a comment")
        );
    }

    #[test]
    fn duplicate_keys_and_sections_follow_last_write_wins() {
        let src = r#"
[a]
k = 1
k = 2
[b]
x = 10
[a]
k = 3
"#;
        for w in [1, 2, 4] {
            for exec in [Exec::Dedicated, Exec::RoundRobin, Exec::Lottery] {
                let doc = parse_parallel(src, w, exec).unwrap();
                assert_eq!(doc.get("a", "k"), Some("3"));
                assert_eq!(doc.get("b", "x"), Some("10"));
            }
        }
    }

    #[test]
    fn malformed_lines_report_exact_line_numbers() {
        let e = parse("a = 1\n[]\n").unwrap_err();
        assert_eq!(e.line, 2);

        let e = parse("[unclosed\na = 1").unwrap_err();
        assert_eq!(e.line, 1);

        let e = parse("[sec]\n= val").unwrap_err();
        assert_eq!(e.line, 2);

        let e = parse("[sec]\nno_delimiter").unwrap_err();
        assert_eq!(e.line, 2);

        let e = parse("[sec]\nk = \"unclosed").unwrap_err();
        assert_eq!(e.line, 2);

        let e = parse("[sec] junk\nk = 1").unwrap_err();
        assert_eq!(e.line, 1);

        let e = parse("[sec]\nk = \"ok\" junk").unwrap_err();
        assert_eq!(e.line, 2);
    }

    #[test]
    fn parallel_determinism_on_large_ini() {
        let mut src = String::with_capacity(64 * 1024);
        for s in 0..40 {
            src.push_str(&format!("[section_{s:03}]\n"));
            for k in 0..25 {
                src.push_str(&format!("key_{k:03} = \"value_{s}_{k}\" ; note\n"));
            }
        }
        let baseline = parse_parallel(&src, 1, Exec::Dedicated).unwrap();
        assert_eq!(baseline.entry_count(), 1_000);
        for w in [2, 4, 8] {
            for exec in [Exec::Dedicated, Exec::RoundRobin, Exec::Lottery] {
                let got = parse_parallel(&src, w, exec).unwrap();
                assert_eq!(got, baseline, "mismatch for workers={w}, exec={exec:?}");
            }
        }
    }

    #[test]
    fn empty_input_produces_empty_document() {
        let doc = parse("").unwrap();
        assert_eq!(doc.entry_count(), 0);
        assert!(doc.sections().is_empty());
    }
}
