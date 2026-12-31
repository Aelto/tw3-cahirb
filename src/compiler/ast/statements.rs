use super::declarations::FieldDecl;
use super::expressions::Expr;

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Var(FieldDecl),
    /// A declaration collected for the function's local table.
    HoistedVar {
        id: usize,
        decl: FieldDecl,
    },
    /// The original declaration point, retained for initialization and scoping.
    VarInit {
        id: usize,
        decl: FieldDecl,
    },
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    For(Option<Expr>, Option<Expr>, Option<Expr>, Box<Stmt>),
    Switch(Expr, Vec<SwitchItem>),
    Break,
    Continue,
    Return(Option<Expr>),
    Delete(Expr),
    Block(Vec<Stmt>),
    Empty,
}

#[derive(Debug, Clone)]
pub enum SwitchItem {
    Case(Expr),
    Default,
    Stmt(Stmt),
}
