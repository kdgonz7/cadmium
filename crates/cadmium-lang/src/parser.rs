//! Recursive-descent parser. Expressions use precedence climbing:
//!
//! ```text
//! ||  <  &&  <  == !=  <  < <= > >=  <  + -  <  * / %  <  unary (- !)  <  **  <  postfix
//! ```
//! `**` is right associative and binds tighter than unary minus (`-2 ** 2 == -4`).

use crate::ast::*;
use crate::error::{CompileError, Result, Span};
use crate::lexer::{lex, Tok, Token};

const MAX_DEPTH: u32 = 200;

pub fn parse(src: &str) -> Result<Program> {
    let mut p = Parser { toks: lex(src)?, pos: 0, depth: 0 };
    p.program()
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    depth: u32,
}

fn binop(t: &Tok) -> Option<(BinOp, u8)> {
    Some(match t {
        Tok::OrOr => (BinOp::Or, 1),
        Tok::AndAnd => (BinOp::And, 2),
        Tok::EqEq => (BinOp::Eq, 3),
        Tok::NotEq => (BinOp::Ne, 3),
        Tok::Lt => (BinOp::Lt, 4),
        Tok::Le => (BinOp::Le, 4),
        Tok::Gt => (BinOp::Gt, 4),
        Tok::Ge => (BinOp::Ge, 4),
        Tok::Plus => (BinOp::Add, 5),
        Tok::Minus => (BinOp::Sub, 5),
        Tok::Star => (BinOp::Mul, 6),
        Tok::Slash => (BinOp::Div, 6),
        Tok::Percent => (BinOp::Rem, 6),
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn span(&self) -> Span {
        self.toks[self.pos].span
    }
    fn advance(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == t {
            self.advance();
            true
        } else {
            false
        }
    }
    fn err<T>(&self, msg: impl Into<String>) -> Result<T> {
        Err(CompileError::new(msg, self.span()))
    }
    fn expect(&mut self, t: &Tok, what: &str) -> Result<Token> {
        if self.peek() == t {
            Ok(self.advance())
        } else {
            self.err(format!("expected {what}, found {}", describe(self.peek())))
        }
    }
    fn ident(&mut self, what: &str) -> Result<String> {
        match self.peek().clone() {
            Tok::Ident(n) => {
                self.advance();
                Ok(n)
            }
            other => self.err(format!("expected {what}, found {}", describe(&other))),
        }
    }
    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("expression or block nested too deeply");
        }
        Ok(())
    }
    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn program(&mut self) -> Result<Program> {
        let mut prog = Program::default();
        while *self.peek() != Tok::Eof {
            if *self.peek() == Tok::Hash {
                prog.attrs.push(self.attr()?);
            } else {
                prog.items.push(self.stmt()?);
            }
        }
        Ok(prog)
    }

    fn attr(&mut self) -> Result<Attr> {
        let span = self.span();
        self.expect(&Tok::Hash, "`#`")?;
        self.expect(&Tok::LBracket, "`[`")?;
        let name = self.ident("attribute name")?;
        let mut args = vec![];
        if self.eat(&Tok::LParen) {
            while *self.peek() != Tok::RParen {
                args.push(self.ident("attribute argument")?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(&Tok::RParen, "`)`")?;
        }
        self.expect(&Tok::RBracket, "`]`")?;
        Ok(Attr { name, args, span })
    }

    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.enter()?;
        self.expect(&Tok::LBrace, "`{`")?;
        let mut out = vec![];
        while *self.peek() != Tok::RBrace {
            if *self.peek() == Tok::Eof {
                return self.err("unclosed block: expected `}`");
            }
            out.push(self.stmt()?);
        }
        self.advance();
        self.leave();
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt> {
        let span = self.span();
        let kind = match self.peek().clone() {
            Tok::Let => {
                self.advance();
                let shared = self.eat(&Tok::Shared);
                let name = self.ident("variable name")?;
                self.expect(&Tok::Assign, "`=`")?;
                let init = self.expr()?;
                self.expect(&Tok::Semi, "`;`")?;
                StmtKind::Let { name, shared, init }
            }
            Tok::Fn => {
                self.advance();
                let name = self.ident("function name")?;
                self.expect(&Tok::LParen, "`(`")?;
                let mut params = vec![];
                while *self.peek() != Tok::RParen {
                    params.push(self.ident("parameter name")?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RParen, "`)`")?;
                let body = self.block()?;
                StmtKind::Fn(FnDecl { name, params, body })
            }
            Tok::While => {
                self.advance();
                let cond = self.expr()?;
                let body = self.block()?;
                StmtKind::While { cond, body }
            }
            Tok::If => self.if_stmt()?,
            Tok::Return => {
                self.advance();
                let v = if *self.peek() == Tok::Semi { None } else { Some(self.expr()?) };
                self.expect(&Tok::Semi, "`;`")?;
                StmtKind::Return(v)
            }
            Tok::Break => {
                self.advance();
                self.expect(&Tok::Semi, "`;`")?;
                StmtKind::Break
            }
            Tok::Continue => {
                self.advance();
                self.expect(&Tok::Semi, "`;`")?;
                StmtKind::Continue
            }
            Tok::LBrace => StmtKind::Block(self.block()?),
            Tok::Ident(name) if matches!(self.peek_at(1), Tok::Assign | Tok::PlusEq | Tok::MinusEq | Tok::StarEq | Tok::SlashEq) => {
                self.advance();
                let op_tok = self.advance();
                let rhs = self.expr()?;
                self.expect(&Tok::Semi, "`;`")?;
                let op = match op_tok.tok {
                    Tok::PlusEq => Some(BinOp::Add),
                    Tok::MinusEq => Some(BinOp::Sub),
                    Tok::StarEq => Some(BinOp::Mul),
                    Tok::SlashEq => Some(BinOp::Div),
                    _ => None,
                };
                let value = match op {
                    None => rhs,
                    Some(op) => Expr {
                        span: op_tok.span,
                        kind: ExprKind::Binary(
                            op,
                            Box::new(Expr { kind: ExprKind::Ident(name.clone()), span }),
                            Box::new(rhs),
                        ),
                    },
                };
                StmtKind::Assign { name, value }
            }
            _ => {
                let e = self.expr()?;
                self.expect(&Tok::Semi, "`;`")?;
                StmtKind::Expr(e)
            }
        };
        Ok(Stmt { kind, span })
    }

    fn if_stmt(&mut self) -> Result<StmtKind> {
        self.expect(&Tok::If, "`if`")?;
        let cond = self.expr()?;
        let capture = if self.eat(&Tok::Pipe) {
            let n = self.ident("capture name")?;
            self.expect(&Tok::Pipe, "closing `|`")?;
            Some(n)
        } else {
            None
        };
        let then = self.block()?;
        let els = if self.eat(&Tok::Else) {
            if *self.peek() == Tok::If {
                let span = self.span();
                self.enter()?;
                let nested = self.if_stmt()?;
                self.leave();
                Some(vec![Stmt { kind: nested, span }])
            } else {
                Some(self.block()?)
            }
        } else {
            None
        };
        Ok(StmtKind::If { cond, capture, then, els })
    }

    pub(crate) fn expr(&mut self) -> Result<Expr> {
        self.enter()?;
        let e = self.binary(1);
        self.leave();
        e
    }

    fn binary(&mut self, min: u8) -> Result<Expr> {
        let mut lhs = self.unary()?;
        while let Some((op, prec)) = binop(self.peek()) {
            if prec < min {
                break;
            }
            let span = self.span();
            self.advance();
            let rhs = self.binary(prec + 1)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr> {
        let span = self.span();
        let op = match self.peek() {
            Tok::Minus => UnOp::Neg,
            Tok::Bang => UnOp::Not,
            _ => return self.power(),
        };
        self.advance();
        self.enter()?;
        let inner = self.unary();
        self.leave();
        Ok(Expr { kind: ExprKind::Unary(op, Box::new(inner?)), span })
    }

    fn power(&mut self) -> Result<Expr> {
        let base = self.postfix()?;
        if *self.peek() == Tok::StarStar {
            let span = self.span();
            self.advance();
            self.enter()?;
            let exp = self.unary(); // right associative, allows 2 ** -1
            self.leave();
            return Ok(Expr { kind: ExprKind::Binary(BinOp::Pow, Box::new(base), Box::new(exp?)), span });
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            let span = self.span();
            match self.peek() {
                Tok::LParen => {
                    self.advance();
                    let mut args = vec![];
                    while *self.peek() != Tok::RParen {
                        args.push(self.expr()?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(&Tok::RParen, "`)` after arguments")?;
                    e = Expr { kind: ExprKind::Call(Box::new(e), args), span };
                }
                Tok::Dot => {
                    self.advance();
                    let name = self.ident("member name after `.`")?;
                    e = Expr { kind: ExprKind::Member(Box::new(e), name), span };
                }
                _ => return Ok(e),
            }
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let span = self.span();
        let kind = match self.peek().clone() {
            Tok::Int(i) => {
                self.advance();
                ExprKind::Int(i)
            }
            Tok::Float(f) => {
                self.advance();
                ExprKind::Float(f)
            }
            Tok::Str(s) => {
                self.advance();
                ExprKind::Str(s)
            }
            Tok::Bytes(b) => {
                self.advance();
                ExprKind::Bytes(b)
            }
            Tok::True => {
                self.advance();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.advance();
                ExprKind::Bool(false)
            }
            Tok::Null => {
                self.advance();
                ExprKind::Null
            }
            Tok::Ident(n) => {
                self.advance();
                ExprKind::Ident(n)
            }
            Tok::LParen => {
                self.advance();
                let inner = self.expr()?;
                self.expect(&Tok::RParen, "`)`")?;
                return Ok(inner);
            }
            Tok::OrOr | Tok::Pipe => {
                let mut params = vec![];
                if self.eat(&Tok::Pipe) {
                    while *self.peek() != Tok::Pipe {
                        params.push(self.ident("closure parameter")?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(&Tok::Pipe, "closing `|`")?;
                } else {
                    self.advance(); // `||`
                }
                self.expect(&Tok::Arrow, "`->` before closure body")?;
                let body = if *self.peek() == Tok::LBrace {
                    self.block()?
                } else {
                    let e = self.expr()?;
                    let s = e.span;
                    vec![Stmt { kind: StmtKind::Return(Some(e)), span: s }]
                };
                ExprKind::Closure { params, body }
            }
            other => return self.err(format!("expected expression, found {}", describe(&other))),
        };
        Ok(Expr { kind, span })
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Eof => "end of input".into(),
        Tok::Ident(n) => format!("identifier `{n}`"),
        other => format!("`{other:?}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expr(src: &str) -> Expr {
        let p = parse(&format!("{src};")).unwrap();
        match p.items.into_iter().next().unwrap().kind {
            StmtKind::Expr(e) => e,
            other => panic!("not an expression statement: {other:?}"),
        }
    }

    /// Fully parenthesised rendering to assert precedence/associativity.
    fn show(e: &Expr) -> String {
        match &e.kind {
            ExprKind::Int(i) => i.to_string(),
            ExprKind::Float(f) => f.to_string(),
            ExprKind::Ident(n) => n.clone(),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Unary(op, x) => format!("({}{})", if *op == UnOp::Neg { "-" } else { "!" }, show(x)),
            ExprKind::Binary(op, l, r) => format!("({} {:?} {})", show(l), op, show(r)),
            ExprKind::Call(c, a) => format!("{}({})", show(c), a.iter().map(show).collect::<Vec<_>>().join(",")),
            ExprKind::Member(o, n) => format!("{}.{}", show(o), n),
            other => format!("{other:?}"),
        }
    }

    fn s(src: &str) -> String {
        show(&expr(src))
    }

    #[test]
    fn arithmetic_precedence() {
        assert_eq!(s("1 + 2 * 3"), "(1 Add (2 Mul 3))");
        assert_eq!(s("(1 + 2) * 3"), "((1 Add 2) Mul 3)");
        assert_eq!(s("a - b - c"), "((a Sub b) Sub c)");
        assert_eq!(s("a / b % c"), "((a Div b) Rem c)");
    }

    #[test]
    fn power_is_right_associative_and_tighter_than_unary_minus() {
        assert_eq!(s("2 ** 3 ** 2"), "(2 Pow (3 Pow 2))");
        assert_eq!(s("-2 ** 2"), "(-(2 Pow 2))");
        assert_eq!(s("2 ** -1"), "(2 Pow (-1))");
        assert_eq!(s("a * b ** c"), "(a Mul (b Pow c))");
    }

    #[test]
    fn logic_and_comparison_precedence() {
        assert_eq!(s("a || b && c"), "(a Or (b And c))");
        assert_eq!(s("a + 1 < b * 2 == true"), "(((a Add 1) Lt (b Mul 2)) Eq true)");
        assert_eq!(s("!a && b"), "((!a) And b)");
    }

    #[test]
    fn calls_and_member_chains() {
        assert_eq!(s("cadm.str.to(b, \"x\")"), "cadm.str.to(b,Str(\"x\"))".replace("Str(\"x\")", "Str(\"x\")"));
        assert_eq!(s("f(1)(2)"), "f(1)(2)");
        assert_eq!(s("x.send(m + 1,)"), "x.send((m Add 1))");
    }

    #[test]
    fn closures_parse() {
        match expr("|a, b| -> a + b").kind {
            ExprKind::Closure { params, body } => {
                assert_eq!(params, vec!["a", "b"]);
                assert!(matches!(body[0].kind, StmtKind::Return(Some(_))));
            }
            _ => panic!(),
        }
        match expr("|| -> { x.send(1); }").kind {
            ExprKind::Closure { params, body } => {
                assert!(params.is_empty());
                assert_eq!(body.len(), 1);
            }
            _ => panic!(),
        }
        assert!(parse("let f = || { };").is_err(), "arrow is required");
    }

    #[test]
    fn statements() {
        let p = parse("let shared m = 1; m = 2; m += 3; while true { break; } fn f(a, b) { return a; }").unwrap();
        assert!(matches!(&p.items[0].kind, StmtKind::Let { shared: true, .. }));
        assert!(matches!(&p.items[1].kind, StmtKind::Assign { .. }));
        match &p.items[2].kind {
            StmtKind::Assign { value, .. } => assert_eq!(show(value), "(m Add 3)"),
            _ => panic!(),
        }
        assert!(matches!(&p.items[3].kind, StmtKind::While { .. }));
        assert!(matches!(&p.items[4].kind, StmtKind::Fn(f) if f.params.len() == 2));
    }

    #[test]
    fn if_with_capture_and_else_chain() {
        let p = parse("if (f()) | b | { g(b); } else if x { } else { }").unwrap();
        match &p.items[0].kind {
            StmtKind::If { capture, els, .. } => {
                assert_eq!(capture.as_deref(), Some("b"));
                let els = els.as_ref().unwrap();
                assert!(matches!(els[0].kind, StmtKind::If { capture: None, els: Some(_), .. }));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn attributes() {
        let p = parse("#[cadm_enable(shared_channel_state, other)]\nlet x = 1;").unwrap();
        assert_eq!(p.attrs[0].name, "cadm_enable");
        assert_eq!(p.attrs[0].args, vec!["shared_channel_state", "other"]);
        assert_eq!(p.items.len(), 1);
    }

    #[test]
    fn errors_have_positions() {
        let e = parse("let x = ;").unwrap_err();
        assert_eq!((e.span.line, e.span.col), (1, 9));
        assert!(parse("let x = 1").is_err());
        assert!(parse("{ ").is_err());
        assert!(parse("f(1").is_err());
        assert!(parse("x.;").is_err());
    }

    #[test]
    fn deep_nesting_is_rejected_not_overflowed() {
        let src = format!("{}1{};", "(".repeat(5000), ")".repeat(5000));
        assert!(parse(&src).is_err());
        let src = format!("let x = {}1;", "-".repeat(5000));
        assert!(parse(&src).is_err());
    }

    #[test]
    fn spec_example_parses() {
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/hello.cadm")).unwrap();
        let p = parse(&src).unwrap();
        assert_eq!(p.attrs.len(), 1);
        assert!(p.items.len() >= 6);
    }
}
