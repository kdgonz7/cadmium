//! Constant folding / algebraic simplification of literal sub-expressions.
//!
//! Folding is conservative: anything that could fail at run time (integer overflow,
//! division by zero) is left for the VM to report with its normal error path.
//! Semantics mirror the VM exactly: `/` on two ints is truncating integer division,
//! `**` with a negative int exponent yields a float, `&&`/`||` return an operand.

use crate::ast::*;

pub fn fold_program(p: Program) -> Program {
    Program { attrs: p.attrs, items: fold_stmts(p.items) }
}

pub fn fold_stmts(v: Vec<Stmt>) -> Vec<Stmt> {
    v.into_iter().map(fold_stmt).collect()
}

fn fold_stmt(s: Stmt) -> Stmt {
    let kind = match s.kind {
        StmtKind::Let { name, shared, init } => StmtKind::Let { name, shared, init: fold_expr(init) },
        StmtKind::Assign { name, value } => StmtKind::Assign { name, value: fold_expr(value) },
        StmtKind::Expr(e) => StmtKind::Expr(fold_expr(e)),
        StmtKind::While { cond, body } => StmtKind::While { cond: fold_expr(cond), body: fold_stmts(body) },
        StmtKind::If { cond, capture, then, els } => StmtKind::If {
            cond: fold_expr(cond),
            capture,
            then: fold_stmts(then),
            els: els.map(fold_stmts),
        },
        StmtKind::Return(e) => StmtKind::Return(e.map(fold_expr)),
        StmtKind::Fn(f) => StmtKind::Fn(FnDecl { name: f.name, params: f.params, body: fold_stmts(f.body) }),
        StmtKind::Block(b) => StmtKind::Block(fold_stmts(b)),
        other => other,
    };
    Stmt { kind, span: s.span }
}

fn truthy(k: &ExprKind) -> Option<bool> {
    match k {
        ExprKind::Null => Some(false),
        ExprKind::Bool(b) => Some(*b),
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bytes(_) => Some(true),
        _ => None,
    }
}

fn num(k: &ExprKind) -> Option<f64> {
    match k {
        ExprKind::Int(i) => Some(*i as f64),
        ExprKind::Float(f) => Some(*f),
        _ => None,
    }
}

pub fn fold_expr(e: Expr) -> Expr {
    let span = e.span;
    let kind = match e.kind {
        ExprKind::Unary(op, inner) => {
            let inner = fold_expr(*inner);
            match (op, &inner.kind) {
                (UnOp::Neg, ExprKind::Int(i)) if i.checked_neg().is_some() => ExprKind::Int(-i),
                (UnOp::Neg, ExprKind::Float(f)) => ExprKind::Float(-f),
                (UnOp::Not, k) if truthy(k).is_some() => ExprKind::Bool(!truthy(k).unwrap()),
                _ => ExprKind::Unary(op, Box::new(inner)),
            }
        }
        ExprKind::Binary(op, l, r) => {
            let l = fold_expr(*l);
            let r = fold_expr(*r);
            match op {
                BinOp::And => match truthy(&l.kind) {
                    Some(false) => return l,
                    Some(true) => return r,
                    None => ExprKind::Binary(op, Box::new(l), Box::new(r)),
                },
                BinOp::Or => match truthy(&l.kind) {
                    Some(true) => return l,
                    Some(false) => return r,
                    None => ExprKind::Binary(op, Box::new(l), Box::new(r)),
                },
                _ => match fold_bin(op, &l.kind, &r.kind) {
                    Some(k) => k,
                    None => ExprKind::Binary(op, Box::new(l), Box::new(r)),
                },
            }
        }
        ExprKind::Call(c, args) => ExprKind::Call(Box::new(fold_expr(*c)), args.into_iter().map(fold_expr).collect()),
        ExprKind::Member(o, n) => ExprKind::Member(Box::new(fold_expr(*o)), n),
        ExprKind::Closure { params, body } => ExprKind::Closure { params, body: fold_stmts(body) },
        other => other,
    };
    Expr { kind, span }
}

fn cmp_result(op: BinOp, ord: std::cmp::Ordering) -> Option<bool> {
    use std::cmp::Ordering::*;
    Some(match op {
        BinOp::Eq => ord == Equal,
        BinOp::Ne => ord != Equal,
        BinOp::Lt => ord == Less,
        BinOp::Le => ord != Greater,
        BinOp::Gt => ord == Greater,
        BinOp::Ge => ord != Less,
        _ => return None,
    })
}

fn fold_bin(op: BinOp, l: &ExprKind, r: &ExprKind) -> Option<ExprKind> {
    use ExprKind::*;
    match (l, r) {
        (Int(a), Int(b)) => {
            let (a, b) = (*a, *b);
            Some(match op {
                BinOp::Add => Int(a.checked_add(b)?),
                BinOp::Sub => Int(a.checked_sub(b)?),
                BinOp::Mul => Int(a.checked_mul(b)?),
                BinOp::Div => Int(a.checked_div(b)?),
                BinOp::Rem => Int(a.checked_rem(b)?),
                BinOp::Pow => {
                    if b >= 0 {
                        Int(a.checked_pow(u32::try_from(b).ok()?)?)
                    } else {
                        Float((a as f64).powf(b as f64))
                    }
                }
                _ => Bool(cmp_result(op, a.cmp(&b))?),
            })
        }
        (Str(a), Str(b)) => match op {
            BinOp::Add => Some(Str(format!("{a}{b}"))),
            _ => Some(Bool(cmp_result(op, a.cmp(b))?)),
        },
        (Bool(a), Bool(b)) if matches!(op, BinOp::Eq | BinOp::Ne) => Some(Bool((a == b) == (op == BinOp::Eq))),
        _ => {
            let (a, b) = (num(l)?, num(r)?);
            Some(match op {
                BinOp::Add => Float(a + b),
                BinOp::Sub => Float(a - b),
                BinOp::Mul => Float(a * b),
                BinOp::Div => Float(a / b),
                BinOp::Rem => Float(a % b),
                BinOp::Pow => Float(a.powf(b)),
                _ => Bool(cmp_result(op, a.partial_cmp(&b)?)?),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn folded(src: &str) -> ExprKind {
        let p = fold_program(parse(&format!("{src};")).unwrap());
        match p.items.into_iter().next().unwrap().kind {
            StmtKind::Expr(e) => e.kind,
            _ => panic!(),
        }
    }

    #[test]
    fn folds_integer_algebra() {
        assert_eq!(folded("1 + 2 * 3"), ExprKind::Int(7));
        assert_eq!(folded("2 ** 10 - 24"), ExprKind::Int(1000));
        assert_eq!(folded("7 / 2"), ExprKind::Int(3));
        assert_eq!(folded("-7 % 3"), ExprKind::Int(-1));
        assert_eq!(folded("-2 ** 2"), ExprKind::Int(-4));
        assert_eq!(folded("2 ** -1"), ExprKind::Float(0.5));
    }

    #[test]
    fn folds_floats_and_mixed() {
        assert_eq!(folded("1 + 0.5"), ExprKind::Float(1.5));
        assert_eq!(folded("3.0 * 2"), ExprKind::Float(6.0));
        assert_eq!(folded("1 < 1.5"), ExprKind::Bool(true));
    }

    #[test]
    fn leaves_runtime_errors_alone() {
        assert!(matches!(folded("1 / 0"), ExprKind::Binary(..)));
        assert!(matches!(folded("9223372036854775807 + 1"), ExprKind::Binary(..)));
        assert!(matches!(folded("2 ** 64"), ExprKind::Binary(..)));
    }

    #[test]
    fn folds_strings_and_logic() {
        assert_eq!(folded("\"a\" + \"b\""), ExprKind::Str("ab".into()));
        assert_eq!(folded("!true"), ExprKind::Bool(false));
        assert_eq!(folded("\"a\" == \"a\""), ExprKind::Bool(true));
        assert_eq!(folded("false && x"), ExprKind::Bool(false));
        assert_eq!(folded("true && 5"), ExprKind::Int(5));
        assert_eq!(folded("null || 3"), ExprKind::Int(3));
        assert!(matches!(folded("x && true"), ExprKind::Binary(..)), "non-literal lhs must not fold");
    }

    #[test]
    fn folds_inside_calls_and_closures() {
        match folded("f(1 + 1, || -> 2 * 2)") {
            ExprKind::Call(_, args) => {
                assert_eq!(args[0].kind, ExprKind::Int(2));
                match &args[1].kind {
                    ExprKind::Closure { body, .. } => {
                        assert!(matches!(&body[0].kind, StmtKind::Return(Some(e)) if e.kind == ExprKind::Int(4)))
                    }
                    _ => panic!(),
                }
            }
            _ => panic!(),
        }
    }
}
