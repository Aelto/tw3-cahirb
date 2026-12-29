use std::collections::HashMap;
use std::rc::Rc;

use super::ast::*;
use super::symbols::*;
use super::tables::*;

pub(crate) mod builder;
mod calls;
mod expressions;
mod operators;
mod statements;

use builder::{BytecodeBuilder, Slot};

use crate::parser::ast::{Instruction, Op};

pub(super) type R<T> = Result<T, String>;

pub(super) struct LoopLabels {
    break_label: usize,
    continue_label: Option<usize>,
}

#[derive(Clone)]
pub enum Wrap {
    None,
    Class(Rc<FunctionInfo>),
    Global(Rc<FunctionInfo>),
}

pub(super) enum Resolved {
    Local(Type),
    Param(Type),
    Field(FieldInfo),
    EnumConstant(String, i32),
    Global(Op, Type),
}

pub(super) enum Receiver<'e> {
    ImplicitThis,
    Super,
    Object(&'e Expr),
}

pub(super) enum Callee<'e> {
    Method(Rc<FunctionInfo>, Receiver<'e>),
    Global(Rc<FunctionInfo>),
    Array(&'e str, &'e Expr, Type),
    Map(&'e str, &'e Expr, Type),
    Constructor(String),
    Wrapped(Rc<FunctionInfo>, bool),
}

pub(super) enum BinaryPlan {
    Logic(&'static str),
    HandleAnd,
    Internal {
        name: String,
        left: Type,
        right: Type,
        result: Type,
    },
    Test {
        equal: bool,
        ty: Type,
    },
}

pub struct CompiledBody {
    pub instructions: Vec<Instruction>,
    pub locals: Vec<(String, Type)>,
}

pub struct FunctionCompiler<'a> {
    symbols: &'a Symbols,
    tables: &'a mut BlobTables,
    this_class: Option<String>,
    function_name: String,
    is_global: bool,
    wrap: Wrap,
    params: HashMap<String, Type>,
    locals: HashMap<String, Type>,
    return_type: Type,
    builder: BytecodeBuilder,
    loops: Vec<LoopLabels>,
}

pub fn compile_body(
    symbols: &Symbols,
    tables: &mut BlobTables,
    decl: &FunctionDecl,
    this_class: Option<String>,
    wrap: Wrap,
) -> R<CompiledBody> {
    let mut locals = Vec::new();
    if let Some(body) = &decl.body {
        collect_locals(body, &mut locals);
    }

    let locals = locals
        .into_iter()
        .map(|(name, ty)| symbols.resolve(&ty).map(|t| (name, t)))
        .collect::<R<Vec<_>>>()?;

    let params = decl
        .params
        .iter()
        .map(|p| symbols.resolve(&p.ty).map(|t| (p.name.clone(), t)))
        .collect::<R<HashMap<_, _>>>()?;

    let return_type = match &decl.return_type {
        Some(ty) => symbols.resolve(ty)?,
        None => Type::Void,
    };

    let mut compiler = FunctionCompiler {
        symbols,
        tables,
        is_global: this_class.is_none(),
        this_class,
        function_name: decl.name.clone(),
        wrap,
        params,
        locals: locals.iter().cloned().collect(),
        return_type,
        builder: BytecodeBuilder::new(),
        loops: Vec::new(),
    };

    let body = decl.body.as_deref().unwrap_or_default();
    if decl.specifiers.is_import && decl.body.is_none() {
        compiler.import_forward(decl)?;
    } else if !body.is_empty() {
        for statement in body {
            compiler.statement(statement)?;
        }
        compiler.emit(Op::Nop);
    }

    Ok(CompiledBody {
        instructions: compiler.finish()?,
        locals,
    })
}

fn collect_locals(statements: &[Stmt], out: &mut Vec<(String, TypeRef)>) {
    for statement in statements {
        collect_locals_in(statement, out);
    }
}

fn collect_locals_in(statement: &Stmt, out: &mut Vec<(String, TypeRef)>) {
    match &statement.kind {
        StmtKind::Var(decl) => {
            for name in &decl.names {
                out.push((name.clone(), decl.ty.clone()));
            }
        }
        StmtKind::If(_, then, otherwise) => {
            collect_locals_in(then, out);
            if let Some(otherwise) = otherwise {
                collect_locals_in(otherwise, out);
            }
        }
        StmtKind::While(_, body) | StmtKind::DoWhile(body, _) | StmtKind::For(_, _, _, body) => {
            collect_locals_in(body, out)
        }
        StmtKind::Switch(_, items) => {
            for item in items {
                if let SwitchItem::Stmt(statement) = item {
                    collect_locals_in(statement, out);
                }
            }
        }
        StmtKind::Block(statements) => collect_locals(statements, out),
        _ => {}
    }
}

impl<'a> FunctionCompiler<'a> {
    fn emit(&mut self, op: Op) -> usize {
        self.builder.emit(op)
    }

    fn label(&mut self) -> usize {
        self.builder.label()
    }

    fn place(&mut self, label: usize) {
        self.builder.place(label);
    }

    fn jump_to(&mut self, instruction: usize, slot: Slot, label: usize) {
        self.builder.jump_to(instruction, slot, label);
    }

    fn breakpoint(&mut self, line: u32) {
        self.emit(Op::Breakpoint {
            source_line: line,
            is_set: false,
        });
    }

    fn finish(self) -> R<Vec<Instruction>> {
        self.builder.finish()
    }
}
