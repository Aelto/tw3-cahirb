use super::expressions::Expr;
use super::statements::Stmt;
use super::types::*;

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub names: Vec<String>,
    pub ty: TypeRef,
    pub specifiers: FieldSpecifiers,
    pub annotation: Option<Annotation>,
    pub initializer: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: TypeRef,
    pub is_out: bool,
    pub is_optional: bool,
}

#[derive(Debug, Clone)]
pub struct FunctionDecl {
    pub name: String,
    pub specifiers: FunctionSpecifiers,
    pub params: Vec<Param>,
    pub return_type: Option<TypeRef>,
    pub body: Option<Vec<Stmt>>,
    pub annotation: Option<Annotation>,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub struct DefaultAssignment {
    pub field: String,
    pub value: Expr,
}

#[derive(Debug, Clone, Default)]
pub struct ClassDecl {
    pub name: String,
    pub parent: Option<String>,
    pub state_machine_of: Option<String>,
    pub is_import: bool,
    pub is_abstract: bool,
    pub is_statemachine: bool,
    pub is_struct: bool,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<FunctionDecl>,
    pub defaults: Vec<DefaultAssignment>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub members: Vec<(String, Option<i64>)>,
}

#[derive(Debug, Clone)]
pub enum Item {
    Class(ClassDecl),
    Enum(EnumDecl),
    Function(FunctionDecl),
    Field(FieldDecl),
}
