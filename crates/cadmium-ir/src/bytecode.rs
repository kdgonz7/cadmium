//! The `CDMV` binary bytecode container.
//!
//! ```text
//! magic "CDMV" | u16 version | u32 entry
//! u32 nfeatures, strings | u32 nconsts, consts | u32 nnames, strings
//! u32 nfunctions, functions
//! function: string name | u32 arity | u32 ncells | u32 ncaps, u32 slots.. | u32 ncode, instrs
//! instr: u8 opcode, 0..2 operands (u32 LE)
//! ```

use crate::{Const, Function, Instr, Module};
use std::fmt;

pub const MAGIC: &[u8; 4] = b"CDMV";
pub const VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    BadMagic,
    UnsupportedVersion(u16),
    UnexpectedEof,
    BadOpcode(u8),
    BadConstTag(u8),
    BadUtf8,
    TrailingBytes,
    Invalid(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::BadMagic => write!(f, "not a Cadmium bytecode file"),
            DecodeError::UnsupportedVersion(v) => write!(f, "unsupported bytecode version {v}"),
            DecodeError::UnexpectedEof => write!(f, "unexpected end of bytecode"),
            DecodeError::BadOpcode(o) => write!(f, "unknown opcode 0x{o:02x}"),
            DecodeError::BadConstTag(t) => write!(f, "unknown constant tag {t}"),
            DecodeError::BadUtf8 => write!(f, "invalid utf-8 in bytecode string"),
            DecodeError::TrailingBytes => write!(f, "trailing bytes after module"),
            DecodeError::Invalid(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for DecodeError {}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

pub fn encode(m: &Module) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend_from_slice(MAGIC);
    o.extend_from_slice(&VERSION.to_le_bytes());
    put_u32(&mut o, m.entry);
    put_u32(&mut o, m.features.len() as u32);
    for f in &m.features {
        put_str(&mut o, f);
    }
    put_u32(&mut o, m.consts.len() as u32);
    for c in &m.consts {
        match c {
            Const::Null => o.push(0),
            Const::Bool(b) => {
                o.push(1);
                o.push(*b as u8);
            }
            Const::Int(i) => {
                o.push(2);
                o.extend_from_slice(&i.to_le_bytes());
            }
            Const::Float(x) => {
                o.push(3);
                o.extend_from_slice(&x.to_bits().to_le_bytes());
            }
            Const::Str(s) => {
                o.push(4);
                put_str(&mut o, s);
            }
            Const::Bytes(b) => {
                o.push(5);
                put_u32(&mut o, b.len() as u32);
                o.extend_from_slice(b);
            }
        }
    }
    put_u32(&mut o, m.names.len() as u32);
    for n in &m.names {
        put_str(&mut o, n);
    }
    put_u32(&mut o, m.functions.len() as u32);
    for f in &m.functions {
        put_str(&mut o, &f.name);
        put_u32(&mut o, f.arity);
        put_u32(&mut o, f.ncells);
        put_u32(&mut o, f.capture_slots.len() as u32);
        for s in &f.capture_slots {
            put_u32(&mut o, *s);
        }
        put_u32(&mut o, f.code.len() as u32);
        for i in &f.code {
            let (op, ops, n) = i.parts();
            o.push(op);
            for v in &ops[..n] {
                put_u32(&mut o, *v);
            }
        }
    }
    o
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::UnexpectedEof)?;
        let s = self.b.get(self.pos..end).ok_or(DecodeError::UnexpectedEof)?;
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, DecodeError> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| DecodeError::BadUtf8)
    }
    /// Count prefix, sanity-checked against the bytes that remain (each item >= `min` bytes).
    fn count(&mut self, min: usize) -> Result<usize, DecodeError> {
        let n = self.u32()? as usize;
        if n.saturating_mul(min) > self.b.len() - self.pos {
            return Err(DecodeError::UnexpectedEof);
        }
        Ok(n)
    }
}

/// Decodes and verifies a module.
pub fn decode(bytes: &[u8]) -> Result<Module, DecodeError> {
    let mut r = Reader { b: bytes, pos: 0 };
    if r.take(4).map_err(|_| DecodeError::BadMagic)? != MAGIC {
        return Err(DecodeError::BadMagic);
    }
    let v = r.u16()?;
    if v != VERSION {
        return Err(DecodeError::UnsupportedVersion(v));
    }
    let entry = r.u32()?;
    let mut m = Module { entry, ..Module::default() };
    for _ in 0..r.count(4)? {
        m.features.push(r.string()?);
    }
    for _ in 0..r.count(1)? {
        let c = match r.u8()? {
            0 => Const::Null,
            1 => Const::Bool(r.u8()? != 0),
            2 => Const::Int(r.u64()? as i64),
            3 => Const::Float(f64::from_bits(r.u64()?)),
            4 => Const::Str(r.string()?),
            5 => {
                let n = r.u32()? as usize;
                Const::Bytes(r.take(n)?.to_vec())
            }
            t => return Err(DecodeError::BadConstTag(t)),
        };
        m.consts.push(c);
    }
    for _ in 0..r.count(4)? {
        m.names.push(r.string()?);
    }
    for _ in 0..r.count(20)? {
        let name = r.string()?;
        let arity = r.u32()?;
        let ncells = r.u32()?;
        let mut capture_slots = vec![];
        for _ in 0..r.count(4)? {
            capture_slots.push(r.u32()?);
        }
        let mut code = vec![];
        for _ in 0..r.count(1)? {
            let op = r.u8()?;
            let n = Instr::operand_count(op).ok_or(DecodeError::BadOpcode(op))?;
            let a = if n >= 1 { r.u32()? } else { 0 };
            let b = if n >= 2 { r.u32()? } else { 0 };
            code.push(Instr::from_parts(op, a, b).ok_or(DecodeError::BadOpcode(op))?);
        }
        m.functions.push(Function { name, arity, ncells, capture_slots, code });
    }
    if r.pos != bytes.len() {
        return Err(DecodeError::TrailingBytes);
    }
    m.verify().map_err(|e| DecodeError::Invalid(e.to_string()))?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Module {
        Module {
            consts: vec![Const::Null, Const::Bool(true), Const::Int(-7), Const::Float(2.5), Const::Str("héllo".into()), Const::Bytes(vec![0, 255, 3])],
            names: vec!["println".into(), "send".into()],
            functions: vec![
                Function {
                    name: "<main>".into(),
                    arity: 0,
                    ncells: 2,
                    capture_slots: vec![],
                    code: vec![
                        Instr::Const(2),
                        Instr::OpenCell(0),
                        Instr::CellRef(0),
                        Instr::MakeClosure { func: 1, ncap: 1 },
                        Instr::Pop,
                        Instr::CallBuiltin { name: 0, argc: 0 },
                        Instr::JumpIfFalse(8),
                        Instr::Jump(8),
                        Instr::Ret,
                    ],
                },
                Function { name: "c".into(), arity: 0, ncells: 1, capture_slots: vec![0], code: vec![Instr::Const(0), Instr::Ret] },
            ],
            entry: 0,
            features: vec!["shared_channel_state".into()],
        }
    }

    #[test]
    fn roundtrip() {
        let m = sample();
        m.verify().unwrap();
        let b = encode(&m);
        assert_eq!(&b[..4], b"CDMV");
        assert_eq!(decode(&b).unwrap(), m);
    }

    #[test]
    fn every_opcode_roundtrips() {
        use Instr::*;
        let all = [
            Const(1), Pop, Dup, Swap, OpenCell(2), LoadCell(3), StoreCell(4), CellRef(5), MarkShared, MoveCell(5),
            GetField(6), LoadRoot, Add, Sub, Mul, Div,
            Rem, Pow, Neg, Not, Eq, Ne, Lt, Le, Gt, Ge, Jump(6), JumpIfFalse(7), JumpIfTrue(8), JumpIfNullOrFalse(9),
            Call { func: 1, argc: 2 }, CallBuiltin { name: 3, argc: 4 }, CallMethod { name: 5, argc: 6 },
            CallValue(7), FuncRef(8), MakeClosure { func: 9, ncap: 10 }, Ret,
        ];
        for i in all {
            let (op, ops, n) = i.parts();
            assert_eq!(Instr::operand_count(op), Some(n));
            assert_eq!(Instr::from_parts(op, ops[0], ops[1]), Some(i));
        }
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(decode(b"nope"), Err(DecodeError::BadMagic));
        assert_eq!(decode(b""), Err(DecodeError::BadMagic));
        let mut b = encode(&sample());
        let mut bad_version = b.clone();
        bad_version[4] = 9;
        assert_eq!(decode(&bad_version), Err(DecodeError::UnsupportedVersion(9)));
        b.push(0);
        assert_eq!(decode(&b), Err(DecodeError::TrailingBytes));
    }

    #[test]
    fn truncation_never_panics() {
        let b = encode(&sample());
        for n in 0..b.len() {
            assert!(decode(&b[..n]).is_err(), "prefix of len {n} decoded");
        }
    }

    #[test]
    fn decode_verifies_semantics() {
        let mut m = sample();
        m.functions[0].code[6] = Instr::JumpIfFalse(99);
        assert!(matches!(decode(&encode(&m)), Err(DecodeError::Invalid(_))));
    }
}
