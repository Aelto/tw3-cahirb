use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use super::ast::*;
use super::error::{CompileResult, Diagnostic};
use super::preprocessing::{PreprocessorVariableHoisting, WithPreprocessing};
use super::symbols::*;
use super::tables::*;

pub(crate) mod builder;
mod calls;
mod expressions;
mod operators;
mod statements;

use builder::{BytecodeBuilder, Slot};

use crate::parser::ast::{Instruction, Op};

pub(super) type R<T> = CompileResult<T>;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct LocalId(pub usize);

#[derive(Debug, Clone)]
pub(super) struct LocalBinding {
    pub id: LocalId,
    pub source_name: String,
    pub emitted_name: String,
    pub ty: Type,
}

#[derive(Default)]
struct LocalScope {
    bindings: HashMap<String, LocalId>,
}

pub(super) enum Resolved {
    Local(LocalBinding),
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
    /// Blob locals are kept in declaration order. Shadowed declarations get a
    /// stable, unique emitted name so their bytecode references stay distinct.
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
    scopes: Vec<LocalScope>,
    locals: Vec<LocalBinding>,
    hoisted_bindings: BTreeMap<usize, Vec<LocalBinding>>,
    used_local_names: HashSet<String>,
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
    let signature = FunctionSignature::from_decl(symbols, decl)?;
    compile_body_with_signature(symbols, tables, decl, this_class, wrap, signature)
}

pub fn compile_body_with_signature(
    symbols: &Symbols,
    tables: &mut BlobTables,
    decl: &FunctionDecl,
    this_class: Option<String>,
    wrap: Wrap,
    signature: FunctionSignature,
) -> R<CompiledBody> {
    let mut preprocessed = decl.clone();
    PreprocessorVariableHoisting::new().function_declaration(&mut preprocessed);
    let decl = &preprocessed;

    let mut params = HashMap::new();
    for param in &signature.params {
        if params.contains_key(&param.name) {
            return Err(Diagnostic::at_line(
                decl.line,
                format!("duplicate parameter '{}'", param.name),
            ));
        }
        params.insert(param.name.clone(), param.ty.clone());
    }

    let used_local_names = params.keys().cloned().collect();
    let mut compiler = FunctionCompiler {
        symbols,
        tables,
        is_global: this_class.is_none(),
        this_class,
        function_name: decl.name.clone(),
        wrap,
        params,
        scopes: vec![LocalScope::default()],
        locals: Vec::new(),
        hoisted_bindings: BTreeMap::new(),
        used_local_names,
        return_type: signature.return_type,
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

    let locals = compiler
        .ordered_locals()
        .iter()
        .map(|local| (local.emitted_name.clone(), local.ty.clone()))
        .collect();
    let instructions = compiler.finish()?;

    Ok(CompiledBody {
        instructions,
        locals,
    })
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
        Ok(self.builder.finish()?)
    }

    /// Run a closure with a fresh lexical scope, always restoring the parent
    /// scope even when compilation reports an error.
    pub(super) fn with_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.scopes.push(LocalScope::default());
        let result = f(self);
        self.scopes.pop();
        result
    }

    /// Compile an expression in the enclosing scope while temporarily hiding
    /// the innermost scope. The scope is restored on both success and error.
    pub(super) fn with_enclosing_scope<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> R<T>,
    ) -> R<T> {
        let scope = self.scopes.pop().expect("an inner scope must be active");
        let result = f(self);
        self.scopes.push(scope);
        result
    }

    /// A control-flow body without braces gets its own scope. A braced body
    /// already creates one in `statement`, so it must not get a second scope.
    pub(super) fn scoped_statement(&mut self, statement: &Stmt) -> R<()> {
        if matches!(&statement.kind, StmtKind::Block(_)) {
            return self.statement(statement);
        }
        self.with_scope(|compiler| compiler.statement(statement))
    }

    pub(super) fn local_binding(&self, name: &str) -> Option<LocalBinding> {
        self.scopes.iter().rev().find_map(|scope| {
            scope.bindings.get(name).map(|id| {
                self.locals
                    .get(id.0)
                    .expect("local IDs always index the declaration list")
                    .clone()
            })
        })
    }

    fn ordered_locals(&self) -> Vec<LocalBinding> {
        let mut ordered = Vec::with_capacity(self.locals.len());
        let mut included = HashSet::new();

        // VarInit IDs follow the hoisted declaration order assigned by the
        // preprocessing pass. Append any legacy locals defensively.
        for bindings in self.hoisted_bindings.values() {
            for binding in bindings {
                included.insert(binding.id.0);
                ordered.push(binding.clone());
            }
        }

        ordered.extend(
            self.locals
                .iter()
                .filter(|binding| !included.contains(&binding.id.0))
                .cloned(),
        );

        ordered
    }

    fn unique_local_name(&mut self, source_name: &str, id: LocalId) -> String {
        if self.used_local_names.insert(source_name.to_owned()) {
            return source_name.to_owned();
        }

        let base = format!("{source_name}__local_{}", id.0);
        let mut candidate = base.clone();
        let mut suffix = 0usize;
        while !self.used_local_names.insert(candidate.clone()) {
            suffix += 1;
            candidate = format!("{base}_{suffix}");
        }
        candidate
    }

    /// Prepare all names in one var statement without making them visible to
    /// its initializer. The returned bindings preserve declaration order.
    pub(super) fn prepare_locals(&mut self, decl: &FieldDecl, line: u32) -> R<Vec<LocalBinding>> {
        let ty = self
            .symbols
            .resolve(&decl.ty)
            .map_err(|error| Diagnostic::at_line(line, error))?;
        let mut names_in_declaration = HashSet::new();

        // Validate the whole declaration before allocating or installing any
        // names, including duplicates within a multi-name declaration.
        for source_name in &decl.names {
            let duplicate_in_scope = self
                .scopes
                .last()
                .is_some_and(|scope| scope.bindings.contains_key(source_name));
            // Parameters and the function's outermost body share a scope for
            // duplicate checking. Nested blocks may shadow parameters.
            let duplicate_parameter = self.scopes.len() == 1 && self.params.contains_key(source_name);
            if duplicate_in_scope
                || duplicate_parameter
                || !names_in_declaration.insert(source_name.clone())
            {
                return Err(Diagnostic::at_line(
                    line,
                    format!("duplicate declaration '{source_name}' in the same scope"),
                ));
            }
        }

        let mut bindings = Vec::with_capacity(decl.names.len());
        for source_name in &decl.names {
            let id = LocalId(self.locals.len());
            let emitted_name = self.unique_local_name(source_name, id);
            let binding = LocalBinding {
                id,
                source_name: source_name.clone(),
                emitted_name,
                ty: ty.clone(),
            };
            self.locals.push(binding.clone());
            bindings.push(binding);
        }

        Ok(bindings)
    }

    /// Install prepared bindings only after all initializer expressions have
    /// been compiled, so they cannot resolve to their own new declarations.
    pub(super) fn install_locals(&mut self, bindings: &[LocalBinding]) {
        let scope = self
            .scopes
            .last_mut()
            .expect("a function always has a root scope");
        for binding in bindings {
            scope
                .bindings
                .insert(binding.source_name.clone(), binding.id);
        }
    }
}
