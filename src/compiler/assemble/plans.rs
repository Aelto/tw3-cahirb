use std::collections::HashMap;
use std::path::Path;

use super::flags::{kind_flags, visibility_flags};
use super::super::ast::{AnnotationKind, ClassDecl, FunctionDecl};
use super::super::codegen::{CompiledBody, Wrap, compile_body};
use super::super::error::Diagnostic;
use super::super::source::SourceFile;
use super::super::symbols::{Type, class_key, state_class_key};
use super::{Assembler, R};
use crate::parser::WithWriting;
use crate::parser::ast::ParsedFunctionBytecode;

#[derive(Clone, Copy)]
pub(super) struct SourceClass<'a> {
    pub file: &'a SourceFile,
    pub decl: &'a ClassDecl,
}

pub(super) struct FunctionPlan<'d> {
    pub(super) decl: &'d FunctionDecl,
    pub(super) source_path: &'d Path,
    pub(super) label: String,
    pub(super) override_class: String,
    pub(super) flags: u32,
    pub(super) this_class: Option<String>,
    pub(super) wrap: Wrap,
    pub(super) compiled: Option<CompiledFunction>,
}

pub(super) struct CompiledFunction {
    pub(super) locals: Vec<(String, Type)>,
    pub(super) bytecode: Vec<u8>,
}

pub(super) struct ClassPlan<'d> {
    pub(super) decl: &'d ClassDecl,
    pub(super) source_path: &'d Path,
    pub(super) methods: Vec<FunctionPlan<'d>>,
}

#[derive(Default)]
pub(super) struct FreeFunctionPlans<'d> {
    pub(super) global: Vec<FunctionPlan<'d>>,
    pub(super) replace_global: Vec<FunctionPlan<'d>>,
    pub(super) replace_class: Vec<FunctionPlan<'d>>,
    pub(super) add: Vec<FunctionPlan<'d>>,
    pub(super) wrap: Vec<FunctionPlan<'d>>,
}

pub(super) fn class_order<'a>(classes: &[SourceClass<'a>]) -> Vec<SourceClass<'a>> {
    let keys: HashMap<String, usize> = classes
        .iter()
        .enumerate()
        .map(|(i, class)| (class_key(class.decl), i))
        .collect();

    let parent_of = |class: &SourceClass<'_>| -> Option<usize> {
        let class = class.decl;
        let parent = class.parent.as_ref()?;
        let key = match &class.state_machine_of {
            Some(machine) => state_class_key(machine, parent),
            None => parent.clone(),
        };
        keys.get(&key).copied()
    };

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); classes.len()];
    let mut roots = Vec::new();
    for (index, class) in classes.iter().enumerate() {
        match parent_of(class) {
            Some(parent) if parent != index => children[parent].push(index),
            _ => roots.push(index),
        }
    }

    let mut order = Vec::new();
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(index) = stack.pop() {
        order.push(classes[index]);
        stack.extend(children[index].iter().rev());
    }
    order
}

impl<'d> FunctionPlan<'d> {
    pub(super) fn new(
        decl: &'d FunctionDecl,
        label: String,
        flags: u32,
        source_path: &'d Path,
    ) -> Self {
        Self {
            decl,
            source_path,
            label,
            override_class: String::new(),
            flags,
            this_class: None,
            wrap: Wrap::None,
            compiled: None,
        }
    }

    pub(super) fn on_class(mut self, class: &str, override_class: &str) -> Self {
        self.this_class = Some(class.to_owned());
        self.override_class = override_class.to_owned();
        self
    }

    pub(super) fn wrapping(mut self, wrap: Wrap) -> Self {
        self.wrap = wrap;
        self
    }
}

impl Assembler<'_> {
    pub(super) fn method_plans<'d>(
        &self,
        decl: &'d ClassDecl,
        source_path: &'d Path,
    ) -> Vec<FunctionPlan<'d>> {
        let key = class_key(decl);
        decl.methods
            .iter()
            .map(|method| {
                let flags = visibility_flags(method.specifiers.visibility)
                    | kind_flags(&method.specifiers)
                    | if method.body.is_none() { 0x200 } else { 0 };
                FunctionPlan::new(
                    method,
                    format!("{}::{}", decl.name, method.name),
                    flags,
                    source_path,
                )
                .on_class(&key, "")
            })
            .collect()
    }

    pub(super) fn plan_free_function<'d>(
        &self,
        decl: &'d FunctionDecl,
        source_path: &'d Path,
        plans: &mut FreeFunctionPlans<'d>,
    ) -> R<()> {
        let label = format!("function {}", decl.name);
        let Some(annotation) = decl.annotation.as_ref() else {
            let flags = 0x2 | if decl.specifiers.is_exec { 0x100 } else { 0 };
            plans
                .global
                .push(FunctionPlan::new(decl, label, flags, source_path));
            return Ok(());
        };

        match (annotation.kind, annotation.class.as_deref()) {
            (AnnotationKind::AddMethod, Some(class)) => {
                let flags = 0x80000
                    | visibility_flags(decl.specifiers.visibility)
                    | kind_flags(&decl.specifiers)
                    | if decl.specifiers.is_import { 0x201 } else { 0 };
                plans.add.push(
                    FunctionPlan::new(decl, label, flags, source_path).on_class(class, class),
                );
            }
            (AnnotationKind::WrapMethod, Some(class)) => {
                let target = self
                    .symbols
                    .find_method(class, &decl.name)
                    .ok_or_else(|| format!("@wrapMethod target {class}.{} not found", decl.name))?;
                let flags = 0x100000 | 0x10000 | kind_flags(&target.specifiers);
                plans.wrap.push(
                    FunctionPlan::new(decl, label, flags, source_path)
                        .on_class(class, class)
                        .wrapping(Wrap::Class(target)),
                );
            }
            (AnnotationKind::WrapMethod, None) => {
                let target = self
                    .symbols
                    .functions
                    .get(&decl.name)
                    .cloned()
                    .ok_or_else(|| format!("@wrapMethod target {} not found", decl.name))?;
                plans.wrap.push(
                    FunctionPlan::new(decl, label, 0x100000 | 0x2, source_path)
                        .wrapping(Wrap::Global(target)),
                );
            }
            (AnnotationKind::ReplaceMethod, Some(class)) => {
                plans.replace_class.push(
                    FunctionPlan::new(decl, label, 0x40000 | 0x10000, source_path)
                        .on_class(class, class),
                );
            }
            (AnnotationKind::ReplaceMethod, None) => {
                plans
                    .replace_global
                    .push(FunctionPlan::new(decl, label, 0x40000 | 0x2, source_path));
            }
            (kind, _) => {
                return Err(Diagnostic::new(format!("unsupported annotation {kind:?}")));
            }
        }

        Ok(())
    }

    pub(super) fn compile(&mut self, plan: &mut FunctionPlan) {
        let compiled = compile_body(
            self.symbols,
            &mut self.tables,
            plan.decl,
            plan.this_class.clone(),
            plan.wrap.clone(),
        );

        match compiled {
            Ok(CompiledBody {
                instructions,
                locals,
            }) => {
                let bytecode = ParsedFunctionBytecode {
                    instructions,
                    definition_description: String::new(),
                }
                .to_bytes();
                plan.compiled = Some(CompiledFunction { locals, bytecode });
            }
            Err(e) => {
                let mut error = Diagnostic::new(e)
                    .with_path_if_missing(plan.source_path.to_path_buf())
                    .with_line_if_missing(plan.decl.line);
                error.message = format!("{}: {}", plan.label, error.message);
                self.errors.push(error);
            }
        }
    }
}
