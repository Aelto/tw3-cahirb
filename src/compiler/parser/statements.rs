use super::super::prelude::*;
use super::super::lexer::Tok;
use super::{PResult, Parser};

impl Parser {
    pub(super) fn block(&mut self) -> PResult<Vec<Stmt>> {
        self.expect_punct("{")?;
        let mut statements = Vec::new();
        while !self.eat_punct("}") {
            statements.push(self.statement()?);
        }
        Ok(statements)
    }

    fn statement(&mut self) -> PResult<Stmt> {
        let start_line = self.line();

        let kind = match self.peek().clone() {
            Tok::Punct("{") => StmtKind::Block(self.block()?),
            Tok::Punct(";") => {
                self.advance();
                StmtKind::Empty
            }
            Tok::Ident(word) => match word.as_str() {
                "var" => StmtKind::Var(self.field(FieldSpecifiers::default())?),
                "if" => {
                    self.advance();
                    let cond = self.paren_expr()?;
                    let line = start_line;
                    let then = Box::new(self.statement()?);
                    let otherwise = match self.eat_keyword("else") {
                        true => Some(Box::new(self.statement()?)),
                        false => None,
                    };
                    return Ok(Stmt {
                        kind: StmtKind::If(cond, then, otherwise),
                        line,
                    });
                }
                "while" => {
                    self.advance();
                    let cond = self.paren_expr()?;
                    let line = self.prev_line();
                    let body = Box::new(self.statement()?);
                    return Ok(Stmt {
                        kind: StmtKind::While(cond, body),
                        line,
                    });
                }
                "do" => {
                    self.advance();
                    let body = Box::new(self.statement()?);
                    if !self.eat_keyword("while") {
                        return self.error("expected 'while'");
                    }
                    let cond = self.paren_expr()?;
                    let line = self.prev_line();
                    self.eat_punct(";");
                    return Ok(Stmt {
                        kind: StmtKind::DoWhile(body, cond),
                        line,
                    });
                }
                "for" => {
                    self.advance();
                    self.expect_punct("(")?;
                    let init = self.optional_expr(";")?;
                    self.expect_punct(";")?;
                    let cond = self.optional_expr(";")?;
                    self.expect_punct(";")?;
                    let step = self.optional_expr(")")?;
                    self.expect_punct(")")?;
                    let line = self.prev_line();
                    let body = Box::new(self.statement()?);
                    return Ok(Stmt {
                        kind: StmtKind::For(init, cond, step, body),
                        line,
                    });
                }
                "switch" => {
                    self.advance();
                    let expr = self.paren_expr()?;
                    let line = self.prev_line();
                    let items = self.switch_items()?;
                    return Ok(Stmt {
                        kind: StmtKind::Switch(expr, items),
                        line,
                    });
                }
                "break" => {
                    self.advance();
                    self.expect_punct(";")?;
                    StmtKind::Break
                }
                "continue" => {
                    self.advance();
                    self.expect_punct(";")?;
                    StmtKind::Continue
                }
                "return" => {
                    self.advance();
                    let value = self.optional_expr(";")?;
                    self.expect_punct(";")?;
                    StmtKind::Return(value)
                }
                "delete" => {
                    self.advance();
                    let value = self.expr()?;
                    self.expect_punct(";")?;
                    StmtKind::Delete(value)
                }
                _ => self.expr_statement()?,
            },
            _ => self.expr_statement()?,
        };

        let line = match kind {
            StmtKind::Block(_) => start_line,
            _ => self.prev_line(),
        };

        Ok(Stmt { kind, line })
    }

    fn expr_statement(&mut self) -> PResult<StmtKind> {
        let expr = self.expr()?;
        self.expect_punct(";")?;
        Ok(StmtKind::Expr(expr))
    }

    fn switch_items(&mut self) -> PResult<Vec<SwitchItem>> {
        self.expect_punct("{")?;
        let mut items = Vec::new();

        while !self.eat_punct("}") {
            if self.eat_keyword("case") {
                let value = self.expr()?;
                self.expect_punct(":")?;
                items.push(SwitchItem::Case(value));
            } else if self.is_keyword("default") && matches!(self.peek_at(1), Tok::Punct(":")) {
                self.advance();
                self.advance();
                items.push(SwitchItem::Default);
            } else {
                items.push(SwitchItem::Stmt(self.statement()?));
            }
        }

        Ok(items)
    }

    fn paren_expr(&mut self) -> PResult<Expr> {
        self.expect_punct("(")?;
        let expr = self.expr()?;
        self.expect_punct(")")?;
        Ok(expr)
    }

    fn optional_expr(&mut self, terminator: &str) -> PResult<Option<Expr>> {
        match self.is_punct(terminator) {
            true => Ok(None),
            false => self.expr().map(Some),
        }
    }

}
