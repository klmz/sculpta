//! Recursive-descent parser producing a small AST.

use super::lexer::{Tok, Token};

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Ident(String),
    List(Vec<Expr>),
    Comp {
        expr: Box<Expr>,
        var: String,
        iter: Box<Expr>,
        cond: Option<Box<Expr>>,
    },
    Call {
        f: Box<Expr>,
        args: Vec<Arg>,
    },
    /// lhs | f(args): lhs becomes the first positional argument
    Pipe {
        lhs: Box<Expr>,
        f: Box<Expr>,
        args: Vec<Arg>,
    },
    Index(Box<Expr>, Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<String>,
    pub val: Expr,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Assign(String, Expr),
    Def(String, Vec<(String, Option<Expr>)>, Expr),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: usize,
}

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
}

type R<T> = Result<T, String>;

impl Parser {
    pub fn new(toks: Vec<Token>) -> Parser {
        Parser { toks, i: 0 }
    }
    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }
    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[(self.i + k).min(self.toks.len() - 1)].tok
    }
    fn line(&self) -> usize {
        self.toks[self.i].line
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.i].tok.clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Tok::Op(o) if *o == op)
    }
    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == kw)
    }
    fn expect_op(&mut self, op: &str) -> R<()> {
        if self.is_op(op) {
            self.next();
            Ok(())
        } else {
            Err(format!(
                "line {}: expected '{}' but found {}",
                self.line(),
                op,
                desc(self.peek())
            ))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.next() {
            Tok::Ident(s) => Ok(s),
            t => Err(format!(
                "line {}: expected a name but found {}",
                self.line(),
                desc(&t)
            )),
        }
    }

    pub fn program(&mut self) -> R<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            while matches!(self.peek(), Tok::Newline) {
                self.next();
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn stmt(&mut self) -> R<Stmt> {
        let line = self.line();
        let kind = if self.is_kw("def") {
            self.next();
            let name = self.ident()?;
            self.expect_op("(")?;
            let mut params = Vec::new();
            while !self.is_op(")") {
                let p = self.ident()?;
                let d = if self.is_op("=") {
                    self.next();
                    Some(self.expr()?)
                } else {
                    None
                };
                params.push((p, d));
                if !self.is_op(")") {
                    self.expect_op(",")?;
                }
            }
            self.expect_op(")")?;
            self.expect_op("=")?;
            StmtKind::Def(name, params, self.expr()?)
        } else if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::Op("=")) {
            let name = self.ident()?;
            self.next();
            StmtKind::Assign(name, self.expr()?)
        } else {
            StmtKind::Expr(self.expr()?)
        };
        match self.peek() {
            Tok::Newline => {
                self.next();
            }
            Tok::Eof => {}
            t => {
                return Err(format!(
                    "line {}: unexpected {} after statement",
                    self.line(),
                    desc(t)
                ))
            }
        }
        Ok(Stmt { kind, line })
    }

    pub fn expr(&mut self) -> R<Expr> {
        let mut lhs = self.ifexpr()?;
        while self.is_op("|") {
            self.next();
            let f = self.postfix_head()?;
            let args = if self.is_op("(") {
                self.args()?
            } else {
                Vec::new()
            };
            lhs = Expr::Pipe {
                lhs: Box::new(lhs),
                f: Box::new(f),
                args,
            };
        }
        Ok(lhs)
    }

    fn postfix_head(&mut self) -> R<Expr> {
        Ok(Expr::Ident(self.ident()?))
    }

    fn ifexpr(&mut self) -> R<Expr> {
        if self.is_kw("if") {
            self.next();
            let c = self.or()?;
            if !self.is_kw("then") {
                return Err(format!("line {}: expected 'then'", self.line()));
            }
            self.next();
            let a = self.expr()?;
            if !self.is_kw("else") {
                return Err(format!("line {}: expected 'else'", self.line()));
            }
            self.next();
            let b = self.expr()?;
            return Ok(Expr::If(Box::new(c), Box::new(a), Box::new(b)));
        }
        self.or()
    }

    fn or(&mut self) -> R<Expr> {
        let mut a = self.and()?;
        while self.is_kw("or") {
            self.next();
            a = Expr::Bin("or", Box::new(a), Box::new(self.and()?));
        }
        Ok(a)
    }
    fn and(&mut self) -> R<Expr> {
        let mut a = self.not()?;
        while self.is_kw("and") {
            self.next();
            a = Expr::Bin("and", Box::new(a), Box::new(self.not()?));
        }
        Ok(a)
    }
    fn not(&mut self) -> R<Expr> {
        if self.is_kw("not") {
            self.next();
            return Ok(Expr::Not(Box::new(self.not()?)));
        }
        self.cmp()
    }
    fn cmp(&mut self) -> R<Expr> {
        let a = self.add()?;
        for op in ["<=", ">=", "==", "!=", "<", ">"] {
            if self.is_op(op) {
                self.next();
                let b = self.add()?;
                return Ok(Expr::Bin(op, Box::new(a), Box::new(b)));
            }
        }
        Ok(a)
    }
    fn add(&mut self) -> R<Expr> {
        let mut a = self.mul()?;
        loop {
            let op = if self.is_op("+") {
                "+"
            } else if self.is_op("-") {
                "-"
            } else {
                break;
            };
            self.next();
            a = Expr::Bin(op, Box::new(a), Box::new(self.mul()?));
        }
        Ok(a)
    }
    fn mul(&mut self) -> R<Expr> {
        let mut a = self.unary()?;
        loop {
            let op = if self.is_op("*") {
                "*"
            } else if self.is_op("/") {
                "/"
            } else if self.is_op("%") {
                "%"
            } else {
                break;
            };
            self.next();
            a = Expr::Bin(op, Box::new(a), Box::new(self.unary()?));
        }
        Ok(a)
    }
    fn unary(&mut self) -> R<Expr> {
        if self.is_op("-") {
            self.next();
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        if self.is_op("+") {
            self.next();
            return self.unary();
        }
        self.power()
    }
    fn power(&mut self) -> R<Expr> {
        let a = self.postfix()?;
        if self.is_op("^") {
            self.next();
            let b = self.unary()?;
            return Ok(Expr::Bin("^", Box::new(a), Box::new(b)));
        }
        Ok(a)
    }
    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.is_op("(") {
                let args = self.args()?;
                e = Expr::Call {
                    f: Box::new(e),
                    args,
                };
            } else if self.is_op("[") {
                self.next();
                let idx = self.expr()?;
                self.expect_op("]")?;
                e = Expr::Index(Box::new(e), Box::new(idx));
            } else {
                break;
            }
        }
        Ok(e)
    }
    fn args(&mut self) -> R<Vec<Arg>> {
        self.expect_op("(")?;
        let mut out = Vec::new();
        while !self.is_op(")") {
            if matches!(self.peek(), Tok::Ident(_)) && matches!(self.peek_at(1), Tok::Op("=")) {
                let name = self.ident()?;
                self.next();
                out.push(Arg {
                    name: Some(name),
                    val: self.expr()?,
                });
            } else {
                out.push(Arg {
                    name: None,
                    val: self.expr()?,
                });
            }
            if !self.is_op(")") {
                self.expect_op(",")?;
            }
        }
        self.expect_op(")")?;
        Ok(out)
    }
    fn primary(&mut self) -> R<Expr> {
        let line = self.line();
        match self.next() {
            Tok::Num(v) => Ok(Expr::Num(v)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Ident(s) => Ok(match s.as_str() {
                "true" => Expr::Bool(true),
                "false" => Expr::Bool(false),
                _ => Expr::Ident(s),
            }),
            Tok::Op("(") => {
                if self.is_op(")") {
                    self.next();
                    return Ok(Expr::List(vec![]));
                }
                let first = self.expr()?;
                if self.is_op(")") {
                    self.next();
                    return Ok(first);
                }
                let mut items = vec![first];
                while self.is_op(",") {
                    self.next();
                    if self.is_op(")") {
                        break;
                    }
                    items.push(self.expr()?);
                }
                self.expect_op(")")?;
                Ok(Expr::List(items))
            }
            Tok::Op("[") => {
                if self.is_op("]") {
                    self.next();
                    return Ok(Expr::List(vec![]));
                }
                let first = self.expr()?;
                if self.is_kw("for") {
                    self.next();
                    let var = self.ident()?;
                    if !self.is_kw("in") {
                        return Err(format!("line {}: expected 'in'", self.line()));
                    }
                    self.next();
                    let iter = self.or()?;
                    let cond = if self.is_kw("if") {
                        self.next();
                        Some(Box::new(self.or()?))
                    } else {
                        None
                    };
                    self.expect_op("]")?;
                    return Ok(Expr::Comp {
                        expr: Box::new(first),
                        var,
                        iter: Box::new(iter),
                        cond,
                    });
                }
                let mut items = vec![first];
                while self.is_op(",") {
                    self.next();
                    if self.is_op("]") {
                        break;
                    }
                    items.push(self.expr()?);
                }
                self.expect_op("]")?;
                Ok(Expr::List(items))
            }
            t => Err(format!("line {line}: unexpected {}", desc(&t))),
        }
    }
}

fn desc(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("number {v}"),
        Tok::Str(s) => format!("string \"{s}\""),
        Tok::Ident(s) => format!("'{s}'"),
        Tok::Op(o) => format!("'{o}'"),
        Tok::Newline => "end of line".into(),
        Tok::Eof => "end of script".into(),
    }
}
