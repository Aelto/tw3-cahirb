mod declarations;
mod statements;
mod expressions;

use super::error::{CompileError, CompileResult};
use super::prelude::*;
use super::lexer::{Tok, Token, tokenize};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    skip_bodies: bool,
}

type PResult<T> = CompileResult<T>;

pub fn parse_source(source: &str, skip_bodies: bool) -> PResult<Vec<Item>> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        skip_bodies,
    };

    parser.items()
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }

    fn peek_at(&self, offset: usize) -> &Tok {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)].tok
    }

    fn line(&self) -> u32 {
        self.tokens[self.pos].line
    }

    fn prev_line(&self) -> u32 {
        self.tokens[self.pos.saturating_sub(1)].line
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        token
    }

    fn error<T>(&self, message: &str) -> PResult<T> {
        let token = &self.tokens[self.pos];
        Err(CompileError::at_line(
            token.line,
            format!("{message}, found '{}'", token.text),
        ))
    }

    fn is_punct(&self, punct: &str) -> bool {
        matches!(self.peek(), Tok::Punct(p) if *p == punct)
    }

    fn is_keyword(&self, keyword: &str) -> bool {
        matches!(self.peek(), Tok::Ident(i) if i == keyword)
    }

    fn eat_punct(&mut self, punct: &str) -> bool {
        let found = self.is_punct(punct);
        if found {
            self.advance();
        }
        found
    }

    fn eat_keyword(&mut self, keyword: &str) -> bool {
        let found = self.is_keyword(keyword);
        if found {
            self.advance();
        }
        found
    }

    fn expect_punct(&mut self, punct: &str) -> PResult<()> {
        match self.eat_punct(punct) {
            true => Ok(()),
            false => self.error(&format!("expected '{punct}'")),
        }
    }

    fn ident(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Ident(name) => {
                self.advance();
                Ok(name)
            }
            _ => self.error("expected identifier"),
        }
    }

}
