use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use super::flags::{kind_flags, visibility_flags};
use super::super::ast::{AnnotationKind, ClassDecl, FunctionDecl};
use super::super::codegen::{CompiledBody, Wrap, compile_body, compile_body_with_signature};
use super::super::error::Diagnostic;
use super::super::source::SourceFile;
use super::super::symbols::{FunctionInfo, FunctionSignature, Type, class_key, state_class_key};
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
    pub(super) signature: Option<FunctionSignature>,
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

fn parent_key(class: &ClassDecl) -> Option<String> {
    let parent = class.parent.as_ref()?;
    Some(match &class.state_machine_of {
        Some(machine) => state_class_key(machine, parent),
        None => parent.clone(),
    })
}

fn visit_class<'a>(
    index: usize,
    classes: &[SourceClass<'a>],
    keys: &HashMap<String, usize>,
    states: &mut [u8],
    stack: &mut Vec<usize>,
    order: &mut Vec<SourceClass<'a>>,
) -> R<()> {
    if states[index] == 2 {
        return Ok(());
    }
    if states[index] == 1 {
        let start = stack
            .iter()
            .position(|candidate| *candidate == index)
            .unwrap_or(0);
        let mut cycle = stack[start..]
            .iter()
            .map(|index| class_key(classes[*index].decl))
            .collect::<Vec<_>>();
        cycle.push(class_key(classes[index].decl));
        return Err(Diagnostic::in_file(
            classes[index].file.path.clone(),
            format!("inheritance cycle: {}", cycle.join(" -> ")),
        ));
    }

    states[index] = 1;
    stack.push(index);

    if let Some(parent) = parent_key(classes[index].decl)
        .and_then(|key| keys.get(&key).copied())
    {
        if parent == index {
            return Err(Diagnostic::in_file(
                classes[index].file.path.clone(),
                format!(
                    "class '{}' cannot inherit from itself",
                    classes[index].decl.name
                ),
            ));
        }
        visit_class(parent, classes, keys, states, stack, order)?;
    }

    stack.pop();
    states[index] = 2;
    order.push(classes[index]);
    Ok(())
}

pub(super) fn class_order<'a>(classes: &[SourceClass<'a>]) -> R<Vec<SourceClass<'a>>> {
    let keys: HashMap<String, usize> = classes
        .iter()
        .enumerate()
        .map(|(i, class)| (class_key(class.decl), i))
        .collect();
    let mut states = vec![0; classes.len()];
    let mut stack = Vec::new();
    let mut order = Vec::new();

    for index in 0..classes.len() {
        visit_class(
            index,
            classes,
            &keys,
            &mut states,
            &mut stack,
            &mut order,
        )?;
    }
    Ok(order)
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
            signature: None,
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

    pub(super) fn with_signature(mut self, signature: FunctionSignature) -> Self {
        self.signature = Some(signature);
        self
    }
}

impl Assembler<'_> {
    fn target_for_plan(
        &self,
        decl: &FunctionDecl,
        class: Option<&str>,
        kind: AnnotationKind,
    ) -> R<(Rc<FunctionInfo>, FunctionSignature)> {
        let annotation = match kind {
            AnnotationKind::WrapMethod => "@wrapMethod",
            AnnotationKind::ReplaceMethod => "@replaceMethod",
            _ => "@annotation",
        };
        let target_name = class
            .map(|class| format!("{class}.{}", decl.name))
            .unwrap_or_else(|| decl.name.clone());
        let target = match class {
            Some(class) => self.symbols.find_method(class, &decl.name)?,
            None => self.symbols.functions.get(&decl.name).cloned(),
        };
        let target = target.ok_or_else(|| {
            Diagnostic::new(format!("{annotation} target {target_name} not found"))
                .with_line(decl.line)
        })?;

        let declared = FunctionSignature::from_decl(self.symbols, decl)?;
        let signature = target.signature();
        if declared.params != signature.params
            || (decl.return_type.is_some()
                && declared.return_type != signature.return_type)
        {
            return Err(Diagnostic::new(format!(
                "{annotation} signature mismatch for {}",
                decl.name
            ))
            .with_line(decl.line));
        }
        Ok((target, signature))
    }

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
            let flags = 0x2
                | kind_flags(&decl.specifiers)
                | if decl.specifiers.is_exec { 0x100 } else { 0 };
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
                let (target, signature) =
                    self.target_for_plan(decl, Some(class), AnnotationKind::WrapMethod)?;
                let flags = 0x100000 | 0x10000 | kind_flags(&target.specifiers);
                plans.wrap.push(
                    FunctionPlan::new(decl, label, flags, source_path)
                        .on_class(class, class)
                        .wrapping(Wrap::Class(target))
                        .with_signature(signature),
                );
            }
            (AnnotationKind::WrapMethod, None) => {
                let (target, signature) =
                    self.target_for_plan(decl, None, AnnotationKind::WrapMethod)?;
                let flags = 0x100000 | 0x2 | kind_flags(&target.specifiers);
                plans.wrap.push(
                    FunctionPlan::new(decl, label, flags, source_path)
                        .wrapping(Wrap::Global(target))
                        .with_signature(signature),
                );
            }
            (AnnotationKind::ReplaceMethod, Some(class)) => {
                let (target, signature) =
                    self.target_for_plan(decl, Some(class), AnnotationKind::ReplaceMethod)?;
                let flags = 0x40000 | 0x10000 | kind_flags(&target.specifiers);
                plans.replace_class.push(
                    FunctionPlan::new(decl, label, flags, source_path)
                        .on_class(class, class)
                        .with_signature(signature),
                );
            }
            (AnnotationKind::ReplaceMethod, None) => {
                let (target, signature) =
                    self.target_for_plan(decl, None, AnnotationKind::ReplaceMethod)?;
                let flags = 0x40000 | 0x2 | kind_flags(&target.specifiers);
                plans.replace_global.push(
                    FunctionPlan::new(decl, label, flags, source_path)
                        .with_signature(signature),
                );
            }
            (kind, _) => {
                return Err(Diagnostic::new(format!("unsupported annotation {kind:?}")));
            }
        }

        Ok(())
    }

    pub(super) fn compile(&mut self, plan: &mut FunctionPlan) {
        let compiled = match plan.signature.clone() {
            Some(signature) => compile_body_with_signature(
                self.symbols,
                &mut self.tables,
                plan.decl,
                plan.this_class.clone(),
                plan.wrap.clone(),
                signature,
            ),
            None => compile_body(
                self.symbols,
                &mut self.tables,
                plan.decl,
                plan.this_class.clone(),
                plan.wrap.clone(),
            ),
        };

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
            Err(mut error) => {
                error = error
                    .with_path_if_missing(plan.source_path.to_path_buf())
                    .with_line_if_missing(plan.decl.line);
                error.message = format!("{}: {}", plan.label, error.message);
                self.errors.push(error);
            }
        }
    }
}
