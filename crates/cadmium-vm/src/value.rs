use cadmium_chan::{Channel, Config, Encode, Exec};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

static NEXT_CHANNEL_ID: AtomicU64 = AtomicU64::new(1);

/// A channel as seen by programs: the queue, its id, and where its worker runs.
pub struct VmChannel {
    pub id: u64,
    pub chan: Channel<Value>,
    pub exec: Exec,
}

impl VmChannel {
    pub fn new(cfg: Config, exec: Exec) -> Arc<VmChannel> {
        Arc::new(VmChannel { id: NEXT_CHANNEL_ID.fetch_add(1, Ordering::Relaxed), chan: Channel::new(cfg), exec })
    }

    /// A one-slot "latest" channel holding `v`: the representation of a variable.
    pub fn cell(v: Value) -> Arc<VmChannel> {
        let c = VmChannel::new(Config::latest(), Exec::Dedicated);
        let _ = c.chan.send(v);
        c
    }
}

pub struct Closure {
    pub func: u32,
    pub captures: Vec<Arc<VmChannel>>,
    pub unit: Option<Arc<crate::runtime::CodeUnit>>,
}

pub struct NamespaceObj {
    pub name: String,
    pub full_path: String,
    pub doc: String,
    pub members: RwLock<BTreeMap<String, Value>>,
    pub docs: RwLock<BTreeMap<String, (String, String)>>,
}

impl NamespaceObj {
    fn validate_segment(seg: &str, what: &str) -> VmResult<()> {
        if seg.is_empty() {
            return Err(VmError::rt(format!("{what}: empty namespace or member name")));
        }
        Ok(())
    }

    /// Walks or creates `.`-separated nested child namespaces under `self`.
    pub fn ensure_namespace(&self, path: &str, doc: &str) -> VmResult<Arc<NamespaceObj>> {
        let parts: Vec<&str> = path.split('.').collect();
        for p in &parts {
            Self::validate_segment(p, "namespace")?;
        }
        let mut cur_opt: Option<Arc<NamespaceObj>> = None;
        for (idx, seg) in parts.iter().enumerate() {
            let is_last = idx + 1 == parts.len();
            let next = match &cur_opt {
                None => self.ensure_child(seg, if is_last { doc } else { "" })?,
                Some(parent) => parent.ensure_child(seg, if is_last { doc } else { "" })?,
            };
            cur_opt = Some(next);
        }
        Ok(cur_opt.expect("non-empty path"))
    }

    fn ensure_child(&self, name: &str, doc: &str) -> VmResult<Arc<NamespaceObj>> {
        let mut g = self.members.write().unwrap_or_else(|e| e.into_inner());
        match g.get(name).cloned() {
            Some(Value::Namespace(ns)) => Ok(ns),
            Some(other) => Err(VmError::rt(format!(
                "cannot create namespace `{name}` in `{}`: member already exists as {}",
                self.full_path,
                other.type_name()
            ))),
            None => {
                let ns = Arc::new(NamespaceObj {
                    name: name.to_string(),
                    full_path: format!("{}.{name}", self.full_path),
                    doc: doc.to_string(),
                    members: RwLock::new(BTreeMap::new()),
                    docs: RwLock::new(BTreeMap::new()),
                });
                g.insert(name.to_string(), Value::Namespace(ns.clone()));
                Ok(ns)
            }
        }
    }

    fn insert_member(&self, leaf: &str, val: Value, sig: Option<&str>, doc: Option<&str>) {
        self.members
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(leaf.to_string(), val);
        if sig.is_some() || doc.is_some() {
            let s = sig.unwrap_or(leaf).to_string();
            let d = doc.unwrap_or("").to_string();
            self.docs
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(leaf.to_string(), (s, d));
        }
    }

    /// Defines a member (function, closure, or value) at `path` under `self`, creating intermediate namespaces.
    pub fn define(&self, path: &str, val: Value) -> VmResult<Value> {
        self.define_with_doc(path, val, None, None)
    }

    /// Defines a member with optional signature and documentation metadata for stdlib introspection.
    pub fn define_with_doc(
        &self,
        path: &str,
        val: Value,
        sig: Option<&str>,
        doc: Option<&str>,
    ) -> VmResult<Value> {
        Self::validate_segment(path, "define")?;
        if let Some((prefix, leaf)) = path.rsplit_once('.') {
            Self::validate_segment(leaf, "define")?;
            let target = self.ensure_namespace(prefix, "")?;
            target.insert_member(leaf, val.clone(), sig, doc);
        } else {
            self.insert_member(path, val.clone(), sig, doc);
        }
        Ok(val)
    }

    pub fn keys(&self) -> Vec<String> {
        self.members
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.members
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(name)
    }

    /// Collects `(dotted_path, signature, doc)` entries across all live functions and nested namespaces.
    pub fn collect_entries(&self, prefix: &str, out: &mut Vec<(String, String, String)>) {
        let members = self.members.read().unwrap_or_else(|e| e.into_inner()).clone();
        let docs = self.docs.read().unwrap_or_else(|e| e.into_inner()).clone();
        for (name, val) in &members {
            let full = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            match val {
                Value::Namespace(child) => child.collect_entries(&full, out),
                Value::NativeFn(b) => out.push((full, b.sig.clone(), b.doc.clone())),
                _ => {
                    let (sig, doc) = docs
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| (full.clone(), String::new()));
                    out.push((full, sig, doc));
                }
            }
        }
    }

    /// Serializes this live namespace tree into the hierarchical `stdlib.json` schema.
    pub fn to_json(&self) -> String {
        use crate::stdlib::json_esc;

        fn write_ns(ns: &NamespaceObj, indent: usize, out: &mut String) {
            let pad = "  ".repeat(indent);
            let pad1 = "  ".repeat(indent + 1);
            let pad2 = "  ".repeat(indent + 2);
            let members = ns.members.read().unwrap_or_else(|e| e.into_inner()).clone();
            let docs = ns.docs.read().unwrap_or_else(|e| e.into_inner()).clone();

            let mut fns: Vec<(String, String, String)> = Vec::new();
            let mut children: Vec<(String, Arc<NamespaceObj>)> = Vec::new();
            for (name, val) in members {
                match val {
                    Value::Namespace(child) => children.push((name, child)),
                    Value::NativeFn(b) => fns.push((name, b.sig.clone(), b.doc.clone())),
                    _ => {
                        let (sig, doc) = docs
                            .get(&name)
                            .cloned()
                            .unwrap_or_else(|| (name.clone(), String::new()));
                        fns.push((name, sig, doc));
                    }
                }
            }

            out.push_str("{\n");
            out.push_str(&format!("{pad1}\"name\": \"{}\",\n", json_esc(&ns.name)));
            out.push_str(&format!("{pad1}\"doc\": \"{}\",\n", json_esc(&ns.doc)));
            if fns.is_empty() {
                out.push_str(&format!("{pad1}\"functions\": [],\n"));
            } else {
                out.push_str(&format!("{pad1}\"functions\": [\n"));
                let total_fns = fns.len();
                for (i, (name, sig, doc)) in fns.into_iter().enumerate() {
                    let comma = if i + 1 < total_fns { "," } else { "" };
                    out.push_str(&format!(
                        "{pad2}{{\"name\": \"{}\", \"signature\": \"{}\", \"doc\": \"{}\"}}{comma}\n",
                        json_esc(&name),
                        json_esc(&sig),
                        json_esc(&doc)
                    ));
                }
                out.push_str(&format!("{pad1}],\n"));
            }
            if children.is_empty() {
                out.push_str(&format!("{pad1}\"namespaces\": {{}}\n"));
            } else {
                out.push_str(&format!("{pad1}\"namespaces\": {{\n"));
                let total = children.len();
                for (i, (cname, child)) in children.into_iter().enumerate() {
                    out.push_str(&format!("{pad2}\"{}\": ", json_esc(&cname)));
                    write_ns(&child, indent + 2, out);
                    if i + 1 < total {
                        out.push_str(",\n");
                    } else {
                        out.push('\n');
                    }
                }
                out.push_str(&format!("{pad1}}}\n"));
            }
            out.push_str(&format!("{pad}}}"));
        }

        let mut out = String::new();
        write_ns(self, 0, &mut out);
        out.push('\n');
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChanCap {
    Both,
    SendOnly,
    RecvOnly,
}

impl ChanCap {
    pub fn can_send(&self) -> bool {
        !matches!(self, ChanCap::RecvOnly)
    }
    pub fn can_recv(&self) -> bool {
        !matches!(self, ChanCap::SendOnly)
    }
}

#[derive(Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Arc<str>),
    /// Mutable-by-copy/move buffer.
    Bytes(Arc<Vec<u8>>),
    /// Shared buffer (`let shared`): sending it shares the allocation (reference counted).
    Shared(Arc<Vec<u8>>),
    List(Arc<Vec<Value>>),
    Map(Arc<BTreeMap<String, Value>>),
    Chan(Arc<VmChannel>, ChanCap),
    Closure(Arc<Closure>),
    Namespace(Arc<NamespaceObj>),
    NativeFn(Arc<crate::stdlib::Builtin>),
}

impl Value {
    pub fn str(s: impl AsRef<str>) -> Value {
        Value::Str(Arc::from(s.as_ref()))
    }
    pub fn bytes(b: Vec<u8>) -> Value {
        Value::Bytes(Arc::new(b))
    }
    pub fn chan(c: Arc<VmChannel>) -> Value {
        Value::Chan(c, ChanCap::Both)
    }
    pub fn chan_cap(c: Arc<VmChannel>, cap: ChanCap) -> Value {
        Value::Chan(c, cap)
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::Bytes(_) | Value::Shared(_) => "bytes",
            Value::List(_) => "list",
            Value::Map(_) => "map",
            Value::Chan(_, _) => "chan",
            Value::Closure(_) | Value::NativeFn(_) => "fn",
            Value::Namespace(_) => "namespace",
        }
    }

    /// Only `null` and `false` are falsy.
    pub fn truthy(&self) -> bool {
        !matches!(self, Value::Null | Value::Bool(false))
    }

    /// Number of live references to the underlying allocation, if it has one.
    pub fn ref_count(&self) -> Option<usize> {
        Some(match self {
            Value::Str(a) => Arc::strong_count(a),
            Value::Bytes(a) | Value::Shared(a) => Arc::strong_count(a),
            Value::List(a) => Arc::strong_count(a),
            Value::Map(a) => Arc::strong_count(a),
            Value::Chan(a, _) => Arc::strong_count(a),
            Value::Closure(a) => Arc::strong_count(a),
            Value::Namespace(a) => Arc::strong_count(a),
            Value::NativeFn(a) => Arc::strong_count(a),
            _ => return None,
        })
    }

    /// Data structures subject to move semantics (`Bytes`, `List`, `Map`).
    /// `Shared` buffers, primitives, and channel handles are copyable/shareable.
    pub fn is_move_type(&self) -> bool {
        matches!(self, Value::Bytes(_) | Value::List(_) | Value::Map(_))
    }

    /// Zero-copy ownership transfer on `send` (caller's cell is drained on move).
    pub fn for_send(&self) -> Value {
        self.clone()
    }

    pub fn deep_clone(&self) -> Value {
        match self {
            Value::Bytes(b) => Value::Bytes(Arc::new((**b).clone())),
            Value::Shared(b) => Value::Shared(Arc::new((**b).clone())),
            Value::List(l) => Value::List(Arc::new(l.iter().map(Value::deep_clone).collect())),
            Value::Map(m) => Value::Map(Arc::new(m.iter().map(|(k, v)| (k.clone(), v.deep_clone())).collect())),
            other => other.clone(),
        }
    }

    pub fn deep_clone_for_broadcast(&self) -> Value {
        match self {
            Value::Bytes(b) => Value::Bytes(Arc::new((**b).clone())),
            Value::Shared(b) => Value::Shared(b.clone()),
            Value::List(l) => Value::List(Arc::new(l.iter().map(Value::deep_clone_for_broadcast).collect())),
            Value::Map(m) => {
                Value::Map(Arc::new(m.iter().map(|(k, v)| (k.clone(), v.deep_clone_for_broadcast())).collect()))
            }
            other => other.clone(),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool {
        use Value::*;
        match (self, o) {
            (Null, Null) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Float(a), Float(b)) => a == b,
            (Int(a), Float(b)) | (Float(b), Int(a)) => (*a as f64) == *b,
            (Str(a), Str(b)) => a == b,
            (Bytes(a) | Shared(a), Bytes(b) | Shared(b)) => a == b,
            (List(a), List(b)) => a == b,
            (Map(a), Map(b)) => a == b,
            (Chan(a, _), Chan(b, _)) => Arc::ptr_eq(a, b),
            (Closure(a), Closure(b)) => Arc::ptr_eq(a, b),
            (Namespace(a), Namespace(b)) => Arc::ptr_eq(a, b),
            (NativeFn(a), NativeFn(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Encode for Value {
    /// Bit-level view of a value (MSB first): buffers/strings as their bytes,
    /// ints as 8 little-endian bytes, bools as one byte; others have no bits.
    fn encode(&self) -> Vec<u8> {
        match self {
            Value::Bytes(b) | Value::Shared(b) => (**b).clone(),
            Value::Str(s) => s.as_bytes().to_vec(),
            Value::Int(i) => i.to_le_bytes().to_vec(),
            Value::Float(f) => f.to_bits().to_le_bytes().to_vec(),
            Value::Bool(b) => vec![*b as u8],
            _ => vec![],
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => write!(f, "null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => {
                if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e15 {
                    write!(f, "{x:.1}")
                } else {
                    write!(f, "{x}")
                }
            }
            Value::Str(s) => write!(f, "{s}"),
            Value::Bytes(b) | Value::Shared(b) => {
                write!(f, "b\"")?;
                for &c in b.iter() {
                    match c {
                        b'"' => write!(f, "\\\"")?,
                        b'\\' => write!(f, "\\\\")?,
                        0x20..=0x7e => write!(f, "{}", c as char)?,
                        _ => write!(f, "\\x{c:02x}")?,
                    }
                }
                write!(f, "\"")
            }
            Value::List(l) => {
                write!(f, "[")?;
                for (i, v) in l.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match v {
                        Value::Str(s) => write!(f, "{s:?}")?,
                        other => write!(f, "{other}")?,
                    }
                }
                write!(f, "]")
            }
            Value::Map(m) => {
                write!(f, "{{")?;
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match v {
                        Value::Str(s) => write!(f, "{k:?}: {s:?}")?,
                        other => write!(f, "{k:?}: {other}")?,
                    }
                }
                write!(f, "}}")
            }
            Value::Chan(c, ChanCap::Both) => write!(f, "chan#{}", c.id),
            Value::Chan(c, ChanCap::SendOnly) => write!(f, "chan#{}(send)", c.id),
            Value::Chan(c, ChanCap::RecvOnly) => write!(f, "chan#{}(recv)", c.id),
            Value::Closure(c) => write!(f, "<fn#{}>", c.func),
            Value::Namespace(n) => write!(f, "<namespace {}>", n.full_path),
            Value::NativeFn(b) => write!(f, "<native fn {}>", b.name),
        }
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.type_name(), self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VmError {
    Runtime(String),
    /// A worker's channel was closed and drained; ends the worker cleanly.
    ChannelClosed,
    Load(String),
}

impl VmError {
    pub fn rt(msg: impl Into<String>) -> VmError {
        VmError::Runtime(msg.into())
    }
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmError::Runtime(m) => write!(f, "runtime error: {m}"),
            VmError::ChannelClosed => write!(f, "runtime error: channel closed"),
            VmError::Load(m) => write!(f, "load error: {m}"),
        }
    }
}
impl std::error::Error for VmError {}

pub type VmResult<T> = Result<T, VmError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthiness() {
        assert!(!Value::Null.truthy());
        assert!(!Value::Bool(false).truthy());
        assert!(Value::Int(0).truthy());
        assert!(Value::bytes(vec![]).truthy());
    }

    #[test]
    fn display_forms() {
        assert_eq!(Value::Float(2.0).to_string(), "2.0");
        assert_eq!(Value::Float(2.5).to_string(), "2.5");
        assert_eq!(Value::bytes(b"a\"\n".to_vec()).to_string(), "b\"a\\\"\\x0a\"");
        assert_eq!(Value::List(Arc::new(vec![Value::Int(1), Value::str("x")])).to_string(), "[1, \"x\"]");
    }

    #[test]
    fn equality_is_structural_but_channels_are_identity() {
        assert_eq!(Value::Int(1), Value::Float(1.0));
        assert_eq!(Value::bytes(vec![1]), Value::Shared(Arc::new(vec![1])));
        assert_ne!(Value::Int(1), Value::str("1"));
        let a = VmChannel::new(Config::default(), Exec::Dedicated);
        let b = VmChannel::new(Config::default(), Exec::Dedicated);
        assert_eq!(Value::chan(a.clone()), Value::chan(a.clone()));
        assert_ne!(Value::chan(a), Value::chan(b));
    }

    #[test]
    fn move_and_shared_transfer_semantics() {
        let plain = Value::bytes(b"hi".to_vec());
        assert!(plain.is_move_type());
        let cloned = plain.deep_clone();
        assert_eq!(plain.ref_count(), Some(1), "deep_clone allocates a fresh buffer");
        assert_eq!(plain, cloned);

        let shared = Value::Shared(Arc::new(b"hi".to_vec()));
        assert!(!shared.is_move_type());
        let s1 = shared.for_send();
        let s2 = shared.for_send();
        assert_eq!(shared.ref_count(), Some(3));
        drop((s1, s2));
        assert_eq!(shared.ref_count(), Some(1), "dropping sends releases references");
    }

    #[test]
    fn cells_hold_the_latest_value() {
        let c = VmChannel::cell(Value::Int(1));
        let _ = c.chan.send(Value::Int(2));
        assert_eq!(c.chan.peek(), Some(Value::Int(2)));
        assert_eq!(c.chan.len(), 1);
    }

    #[test]
    fn bit_encoding() {
        assert_eq!(Value::Bool(true).encode(), vec![1]);
        assert_eq!(Value::Int(1).encode().len(), 8);
        assert!(Value::Null.encode().is_empty());
    }
}
