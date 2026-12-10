//! Arithmetic / comparison semantics. Must stay in lock-step with `cadmium-lang`'s `opt` module.

use crate::value::{Value, VmError, VmResult};
use cadmium_ir::Instr;
use std::cmp::Ordering;

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

fn type_err(op: &str, a: &Value, b: &Value) -> VmError {
    VmError::rt(format!("cannot apply `{op}` to {} and {}", a.type_name(), b.type_name()))
}

pub fn compare(a: &Value, b: &Value, op: &str) -> VmResult<Ordering> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(x.cmp(y)),
        (Value::Str(x), Value::Str(y)) => Ok(x.cmp(y)),
        _ => match (num(a), num(b)) {
            (Some(x), Some(y)) => x.partial_cmp(&y).ok_or_else(|| VmError::rt("cannot order NaN")),
            _ => Err(type_err(op, a, b)),
        },
    }
}

pub fn binary(op: Instr, a: Value, b: Value) -> VmResult<Value> {
    use Value::*;
    match op {
        Instr::Eq => return Ok(Bool(a == b)),
        Instr::Ne => return Ok(Bool(a != b)),
        Instr::Lt => return Ok(Bool(compare(&a, &b, "<")? == Ordering::Less)),
        Instr::Le => return Ok(Bool(compare(&a, &b, "<=")? != Ordering::Greater)),
        Instr::Gt => return Ok(Bool(compare(&a, &b, ">")? == Ordering::Greater)),
        Instr::Ge => return Ok(Bool(compare(&a, &b, ">=")? != Ordering::Less)),
        _ => {}
    }
    let sym = match op {
        Instr::Add => "+",
        Instr::Sub => "-",
        Instr::Mul => "*",
        Instr::Div => "/",
        Instr::Rem => "%",
        Instr::Pow => "**",
        _ => return Err(VmError::rt(format!("not a binary operator: {op:?}"))),
    };
    if op == Instr::Add {
        match (&a, &b) {
            (Str(x), _) => return Ok(Value::str(format!("{x}{b}"))),
            (_, Str(y)) => return Ok(Value::str(format!("{a}{y}"))),
            (Bytes(x) | Shared(x), Bytes(y) | Shared(y)) => {
                let mut v = (**x).clone();
                v.extend_from_slice(y);
                return Ok(Value::bytes(v));
            }
            _ => {}
        }
    }
    if let (Int(x), Int(y)) = (&a, &b) {
        let (x, y) = (*x, *y);
        let overflow = || VmError::rt(format!("integer overflow in {x} {sym} {y}"));
        return Ok(match op {
            Instr::Add => Int(x.checked_add(y).ok_or_else(overflow)?),
            Instr::Sub => Int(x.checked_sub(y).ok_or_else(overflow)?),
            Instr::Mul => Int(x.checked_mul(y).ok_or_else(overflow)?),
            Instr::Div | Instr::Rem if y == 0 => return Err(VmError::rt("division by zero")),
            Instr::Div => Int(x.checked_div(y).ok_or_else(overflow)?),
            Instr::Rem => Int(x.checked_rem(y).ok_or_else(overflow)?),
            Instr::Pow => {
                if y >= 0 {
                    Int(u32::try_from(y).ok().and_then(|e| x.checked_pow(e)).ok_or_else(overflow)?)
                } else {
                    Float((x as f64).powf(y as f64))
                }
            }
            _ => unreachable!(),
        });
    }
    match (num(&a), num(&b)) {
        (Some(x), Some(y)) => Ok(Float(match op {
            Instr::Add => x + y,
            Instr::Sub => x - y,
            Instr::Mul => x * y,
            Instr::Div => x / y,
            Instr::Rem => x % y,
            Instr::Pow => x.powf(y),
            _ => unreachable!(),
        })),
        _ => Err(type_err(sym, &a, &b)),
    }
}

pub fn negate(v: Value) -> VmResult<Value> {
    match v {
        Value::Int(i) => i.checked_neg().map(Value::Int).ok_or_else(|| VmError::rt("integer overflow in negation")),
        Value::Float(f) => Ok(Value::Float(-f)),
        other => Err(VmError::rt(format!("cannot negate {}", other.type_name()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;

    fn b(op: Instr, x: Value, y: Value) -> VmResult<Value> {
        binary(op, x, y)
    }

    #[test]
    fn int_arithmetic() {
        assert_eq!(b(Instr::Add, Int(2), Int(3)).unwrap(), Int(5));
        assert_eq!(b(Instr::Div, Int(7), Int(2)).unwrap(), Int(3));
        assert_eq!(b(Instr::Rem, Int(-7), Int(3)).unwrap(), Int(-1));
        assert_eq!(b(Instr::Pow, Int(2), Int(10)).unwrap(), Int(1024));
        assert_eq!(b(Instr::Pow, Int(2), Int(-1)).unwrap(), Float(0.5));
    }

    #[test]
    fn int_errors_are_reported_not_wrapped() {
        assert!(b(Instr::Div, Int(1), Int(0)).is_err());
        assert!(b(Instr::Rem, Int(1), Int(0)).is_err());
        assert!(b(Instr::Add, Int(i64::MAX), Int(1)).is_err());
        assert!(b(Instr::Mul, Int(i64::MAX), Int(2)).is_err());
        assert!(b(Instr::Div, Int(i64::MIN), Int(-1)).is_err());
        assert!(b(Instr::Pow, Int(2), Int(64)).is_err());
        assert!(negate(Int(i64::MIN)).is_err());
    }

    #[test]
    fn floats_and_mixed() {
        assert_eq!(b(Instr::Add, Int(1), Float(0.5)).unwrap(), Float(1.5));
        assert_eq!(b(Instr::Div, Float(1.0), Int(0)).unwrap(), Float(f64::INFINITY));
        assert_eq!(negate(Float(1.0)).unwrap(), Float(-1.0));
    }

    #[test]
    fn string_and_bytes_concat() {
        assert_eq!(b(Instr::Add, Value::str("a"), Int(1)).unwrap(), Value::str("a1"));
        assert_eq!(b(Instr::Add, Int(1), Value::str("a")).unwrap(), Value::str("1a"));
        assert_eq!(b(Instr::Add, Value::bytes(vec![1]), Value::bytes(vec![2])).unwrap(), Value::bytes(vec![1, 2]));
        assert!(b(Instr::Sub, Value::str("a"), Int(1)).is_err());
        assert!(b(Instr::Add, Null, Int(1)).is_err());
    }

    #[test]
    fn comparisons() {
        assert_eq!(b(Instr::Lt, Int(1), Float(1.5)).unwrap(), Bool(true));
        assert_eq!(b(Instr::Ge, Value::str("b"), Value::str("a")).unwrap(), Bool(true));
        assert_eq!(b(Instr::Eq, Null, Null).unwrap(), Bool(true));
        assert_eq!(b(Instr::Ne, Int(1), Value::str("1")).unwrap(), Bool(true));
        assert!(b(Instr::Lt, Null, Int(1)).is_err());
        assert!(b(Instr::Lt, Float(f64::NAN), Int(1)).is_err());
    }
}
