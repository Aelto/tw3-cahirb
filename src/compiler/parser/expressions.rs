use super::super::prelude::*;
use super::super::lexer::Tok;
use super::{PResult, Parser};

const ASSIGN_OPS: [&str; 7] = ["=", "+=", "-=", "*=", "/=", "&=", "|="];

const BINARY_LEVELS: [&[&str]; 9] = [
    &["||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!="],
    &["<", "<=", ">", ">="],
    &["+", "-"],
    &["*", "/", "%"],
];

impl Parser {
    pub fn expr(&mut self) -> PResult<Expr> {
        let target = self.ternary()?;

        let op = ASSIGN_OPS.iter().find(|op| self.is_punct(op)).copied();
        let Some(op) = op else {
            return Ok(target);
        };

        self.advance();
        let value = self.expr()?;
        let line = self.line();

        Ok(Expr {
            kind: ExprKind::Assign(op, Box::new(target), Box::new(value)),
            line,
        })
    }

    fn ternary(&mut self) -> PResult<Expr> {
        let cond = self.binary(0)?;
        if !self.eat_punct("?") {
            return Ok(cond);
        }

        let then = self.expr()?;
        self.expect_punct(":")?;
        let otherwise = self.ternary()?;
        let line = self.line();

        Ok(Expr {
            kind: ExprKind::Ternary(Box::new(cond), Box::new(then), Box::new(otherwise)),
            line,
        })
    }

    fn binary(&mut self, level: usize) -> PResult<Expr> {
        if level == BINARY_LEVELS.len() {
            return self.unary();
        }

        let mut left = self.binary(level + 1)?;

        loop {
            let op = BINARY_LEVELS[level]
                .iter()
                .find(|op| self.is_punct(op))
                .copied();
            let Some(op) = op else {
                return Ok(left);
            };

            self.advance();
            let right = self.binary(level + 1)?;
            let line = self.line();

            left = Expr {
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                line,
            };
        }
    }

    fn unary(&mut self) -> PResult<Expr> {
        for op in ["!", "-", "~"] {
            if self.eat_punct(op) {
                let operand = self.unary()?;
                let line = self.line();
                return Ok(Expr {
                    kind: ExprKind::Unary(op, Box::new(operand)),
                    line,
                });
            }
        }

        if self.is_cast() {
            self.advance();
            let ty = self.type_ref()?;
            self.expect_punct(")")?;
            let operand = self.unary()?;
            let line = self.line();
            return Ok(Expr {
                kind: ExprKind::Cast(ty, Box::new(operand)),
                line,
            });
        }

        self.postfix()
    }

    fn is_cast(&self) -> bool {
        if !self.is_punct("(") {
            return false;
        }
        let Tok::Ident(name) = self.peek_at(1) else {
            return false;
        };
        if matches!(name.as_str(), "this" | "super" | "parent" | "NULL" | "true" | "false") {
            return false;
        }
        if !matches!(self.peek_at(2), Tok::Punct(")")) {
            return false;
        }

        match self.peek_at(3) {
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Name(_) => true,
            Tok::Punct("(") => true,
            _ => false,
        }
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut expr = self.primary()?;

        loop {
            if self.eat_punct(".") {
                let member = self.ident()?;
                let line = self.prev_line();
                expr = Expr {
                    kind: ExprKind::Member(Box::new(expr), member),
                    line,
                };
            } else if self.eat_punct("(") {
                let args = self.arguments()?;
                let line = self.prev_line();
                expr = Expr {
                    kind: ExprKind::Call(Box::new(expr), args),
                    line,
                };
            } else if self.eat_punct("[") {
                let index = self.expr()?;
                self.expect_punct("]")?;
                let line = self.line();
                expr = Expr {
                    kind: ExprKind::Index(Box::new(expr), Box::new(index)),
                    line,
                };
            } else {
                return Ok(expr);
            }
        }
    }

    fn arguments(&mut self) -> PResult<Vec<Option<Expr>>> {
        let mut args = Vec::new();
        if self.eat_punct(")") {
            return Ok(args);
        }

        loop {
            match self.is_punct(",") || self.is_punct(")") {
                true => args.push(None),
                false => args.push(Some(self.expr()?)),
            }

            if self.eat_punct(")") {
                return Ok(args);
            }
            self.expect_punct(",")?;
        }
    }

    fn primary(&mut self) -> PResult<Expr> {
        let token = self.advance();
        let line = token.line;

        let kind = match token.tok {
            Tok::Int(v) => ExprKind::Int(v),
            Tok::Float(v) => ExprKind::Float(v, token.text.trim_end_matches(['f', 'F']).to_owned()),
            Tok::Str(s) => ExprKind::Str(s),
            Tok::Name(s) => ExprKind::Name(s),
            Tok::Punct("(") => {
                let inner = self.expr()?;
                self.expect_punct(")")?;
                return Ok(inner);
            }
            Tok::Ident(word) => match word.as_str() {
                "true" => ExprKind::Bool(true),
                "false" => ExprKind::Bool(false),
                "NULL" => ExprKind::Null,
                "this" => ExprKind::This,
                "super" => ExprKind::Super,
                "parent" => ExprKind::Parent,
                "virtual_parent" => ExprKind::VirtualParent,
                "new" => {
                    let ty = self.type_ref()?;
                    let owner = match self.eat_keyword("in") {
                        true => Some(Box::new(self.postfix()?)),
                        false => None,
                    };
                    ExprKind::New(ty, owner)
                }
                _ => ExprKind::Ident(word),
            },
            _ => {
                self.pos -= 1;
                return self.error("expected expression");
            }
        };

        Ok(Expr { kind, line })
    }}
