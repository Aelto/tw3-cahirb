use super::types::TypeRef;

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(i64),
    Float(f32, String),
    Str(String),
    Name(String),
    Bool(bool),
    Null,
    Ident(String),
    This,
    Super,
    Parent,
    VirtualParent,
    Member(Box<Expr>, String),
    Call(Box<Expr>, Vec<Option<Expr>>),
    Index(Box<Expr>, Box<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Assign(&'static str, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Cast(TypeRef, Box<Expr>),
    New(TypeRef, Option<Box<Expr>>),
}
