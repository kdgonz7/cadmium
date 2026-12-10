use cadmium_chan::{Channel, Config, Exec, Scheduler};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IniError {
    pub line: usize,
    pub message: String,
}

impl IniError {
    pub fn new(line: usize, message: impl Into<String>) -> Self {
        IniError { line, message: message.into() }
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

    pub fn insert(&mut self, section: impl Into<String>, key: impl Into<String>, value: impl Into<String>) {
        self.sections.entry(section.into()).or_default().insert(key.into(), value.into());
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections.get(section).and_then(|s| s.get(key)).map(String::as_str)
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

    pub fn to_value(&self) -> cadmium_vm::Value {
        use cadmium_vm::Value;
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

#[derive(Clone, Debug)]
pub struct Chunk {
    pub id: usize,
    pub start_line: usize,
    pub initial_section: String,
    pub text: String,
}

struct ChunkResult {
    id: usize,
    result: Result<Vec<(String, String, String)>, IniError>,
}

fn parse_section_header(trimmed: &str, line_no: usize) -> Result<String, IniError> {
    let rest = &trimmed[1..];
    let Some(close) = rest.find(']') else {
        return Err(IniError::new(line_no, "unclosed section header `[`"));
    };
    let name = rest[..close].trim();
    if name.is_empty() {
        return Err(IniError::new(line_no, "empty section name `[]`"));
    }
    let after = rest[close + 1..].trim();
    if !after.is_empty() && !after.starts_with(';') && !after.starts_with('#') {
        return Err(IniError::new(line_no, "unexpected trailing characters after section header"));
    }
    Ok(name.to_string())
}

fn parse_value(raw: &str, line_no: usize) -> Result<String, IniError> {
    let trimmed = raw.trim_start();
    if let Some(quote) = trimmed.chars().next().filter(|&c| c == '"' || c == '\'') {
        let mut out = String::new();
        let mut chars = trimmed[1..].char_indices();
        let mut closed_at = None;
        while let Some((idx, ch)) = chars.next() {
            if ch == '\\' {
                let Some((_, esc)) = chars.next() else {
                    return Err(IniError::new(line_no, "unterminated escape in quoted value"));
                };
                match esc {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else if ch == quote {
                closed_at = Some(1 + idx + ch.len_utf8());
                break;
            } else {
                out.push(ch);
            }
        }
        let Some(end) = closed_at else {
            return Err(IniError::new(line_no, format!("unclosed quoted value `{quote}`")));
        };
        let tail = trimmed[end..].trim();
        if !tail.is_empty() && !tail.starts_with(';') && !tail.starts_with('#') {
            return Err(IniError::new(line_no, "unexpected characters after closing quote"));
        }
        return Ok(out);
    }

    // Unquoted value: strip inline comments starting at `;` or `#` after whitespace.
    let mut end = trimmed.len();
    let mut prev_ws = false;
    for (idx, ch) in trimmed.char_indices() {
        if prev_ws && (ch == ';' || ch == '#') {
            end = idx;
            break;
        }
        prev_ws = ch.is_whitespace();
    }
    Ok(trimmed[..end].trim_end().to_string())
}

/// Parses a single section-aligned chunk into `(section, key, value)` entries.
pub fn parse_chunk(chunk: Chunk) -> Result<Vec<(String, String, String)>, IniError> {
    let mut section = chunk.initial_section;
    let mut out = Vec::new();
    for (offset, raw_line) in chunk.text.lines().enumerate() {
        let line_no = chunk.start_line + offset;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            section = parse_section_header(trimmed, line_no)?;
            continue;
        }
        let Some(sep_idx) = trimmed.find(['=', ':']) else {
            return Err(IniError::new(line_no, "expected `=` or `:` in key-value entry"));
        };
        let key = trimmed[..sep_idx].trim();
        if key.is_empty() {
            return Err(IniError::new(line_no, "empty key name"));
        }
        let val = parse_value(&trimmed[sep_idx + 1..], line_no)?;
        out.push((section.clone(), key.to_string(), val));
    }
    Ok(out)
}

fn split_chunks(input: &str, target_chunks: usize) -> Vec<Chunk> {
    if input.is_empty() {
        return Vec::new();
    }
    // First group into section-aligned slices so each slice can be parsed independently.
    struct SectionSlice {
        start_line: usize,
        start_byte: usize,
        end_byte: usize,
    }
    let mut slices: Vec<SectionSlice> = Vec::new();
    let mut cur_start_line = 1usize;
    let mut cur_start_byte = 0usize;
    let mut byte_pos = 0usize;

    for (idx, line) in input.split_inclusive('\n').enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') && byte_pos > cur_start_byte {
            slices.push(SectionSlice {
                start_line: cur_start_line,
                start_byte: cur_start_byte,
                end_byte: byte_pos,
            });
            cur_start_line = line_no;
            cur_start_byte = byte_pos;
        }
        byte_pos += line.len();
    }
    if cur_start_byte < input.len() {
        slices.push(SectionSlice {
            start_line: cur_start_line,
            start_byte: cur_start_byte,
            end_byte: input.len(),
        });
    }

    let n_chunks = target_chunks.clamp(1, slices.len().max(1));
    let total_bytes = input.len();
    let target_bytes = (total_bytes / n_chunks).max(1);

    let mut chunks = Vec::with_capacity(n_chunks);
    let mut group_start: Option<usize> = None;
    let mut group_start_line = 1usize;

    for (i, sl) in slices.iter().enumerate() {
        if group_start.is_none() {
            group_start = Some(sl.start_byte);
            group_start_line = sl.start_line;
        }
        let g_start = group_start.unwrap();
        let remaining_slices = slices.len() - i - 1;
        let remaining_chunks = n_chunks.saturating_sub(chunks.len() + 1);
        let group_len = sl.end_byte - g_start;

        if i + 1 == slices.len() || (group_len >= target_bytes && remaining_slices >= remaining_chunks) {
            chunks.push(Chunk {
                id: chunks.len(),
                start_line: group_start_line,
                initial_section: String::new(),
                text: input[g_start..sl.end_byte].to_string(),
            });
            group_start = None;
        }
    }
    chunks
}

pub fn parse(input: &str) -> Result<IniDocument, IniError> {
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    parse_parallel(input, workers, Exec::RoundRobin)
}

/// Parses `input` across `workers` channel-backed workers scheduled with `exec`.
/// Produces the exact same result as sequential parsing (deterministic chunk merge).
pub fn parse_parallel(input: &str, workers: usize, exec: Exec) -> Result<IniDocument, IniError> {
    let worker_count = workers.max(1);
    let chunks = split_chunks(input, worker_count * 2);
    if chunks.is_empty() {
        return Ok(IniDocument::new());
    }

    let n_chunks = chunks.len();
    let active_workers = worker_count.min(n_chunks);
    let work = Arc::new(Channel::<Chunk>::new(Config::queue(n_chunks).unwrap()));
    let results = Arc::new(Channel::<ChunkResult>::new(Config::queue(n_chunks).unwrap()));

    for c in chunks {
        let _ = work.send(c);
    }
    work.close();

    let sched = Scheduler::new(active_workers);
    let mut handles = Vec::with_capacity(active_workers);
    for _ in 0..active_workers {
        let w = work.clone();
        let r = results.clone();
        handles.push(sched.spawn(
            exec,
            Box::new(move || {
                while let Ok(chunk) = w.recv() {
                    let id = chunk.id;
                    let result = parse_chunk(chunk);
                    let _ = r.send(ChunkResult { id, result });
                }
            }),
        ));
    }

    for h in handles {
        h.wait();
    }
    results.close();

    let mut collected = Vec::with_capacity(n_chunks);
    while let Ok(item) = results.recv() {
        collected.push(item);
    }
    collected.sort_by_key(|r| r.id);

    let mut doc = IniDocument::new();
    let mut first_err: Option<IniError> = None;
    for item in collected {
        match item.result {
            Ok(entries) => {
                if first_err.is_none() {
                    for (sec, k, v) in entries {
                        doc.insert(sec, k, v);
                    }
                }
            }
            Err(e) => {
                if first_err.as_ref().map_or(true, |prev| e.line < prev.line) {
                    first_err = Some(e);
                }
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(doc),
    }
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
        assert_eq!(doc.get("text", "b"), Some("single 'quoted' # not a comment"));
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
    fn parallel_determinism_on_ten_thousand_entries() {
        let mut src = String::with_capacity(256 * 1024);
        for s in 0..100 {
            src.push_str(&format!("[section_{s:03}]\n"));
            for k in 0..100 {
                src.push_str(&format!("key_{k:03} = \"value_{s}_{k}\" ; note\n"));
            }
        }
        let baseline = parse_parallel(&src, 1, Exec::Dedicated).unwrap();
        assert_eq!(baseline.entry_count(), 10_000);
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
