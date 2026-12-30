use super::plans::{ClassPlan, FunctionPlan};
use super::super::ast::*;
use super::super::error::Diagnostic;
use super::super::symbols::{FunctionSignature, Type};
use super::super::type_names::definition_type_name;
use super::{Assembler, R};
use crate::parser::ast::{
    ByteCodeRef, ClassDefinition, DefaultValue, DefaultValueDefinition, EnumDefinition, Enumerator,
    FunctionDefinition, PropertyDefinition, StructDefinition,
};

const IMPLICIT_ENUM_VALUE: i32 = 0x7FFF_FFFF;

impl Assembler<'_> {
    pub(super) fn enum_definition(&mut self, decl: &EnumDecl) -> EnumDefinition {
        let name = self.tables.name(&decl.name);
        let enumerators = decl
            .members
            .iter()
            .map(|(name, value)| Enumerator {
                name: self.tables.name(name),
                value: value.map(|v| v as i32).unwrap_or(IMPLICIT_ENUM_VALUE),
            })
            .collect();

        EnumDefinition { name, enumerators }
    }

    pub(super) fn property(&mut self, name: &str, ty: &Type, flags: u32, class: &str) -> PropertyDefinition {
        let type_name = definition_type_name(ty, self.symbols);
        PropertyDefinition {
            name: self.tables.name(name),
            hint: String::new(),
            flags,
            type_name: self.tables.name(&type_name),
            class_name: self.tables.name(class),
            binding: self.tables.name(""),
        }
    }

    pub(super) fn class_property(
        &mut self,
        field: &FieldDecl,
        name: &str,
        class: &str,
    ) -> R<PropertyDefinition> {
        let ty = self.symbols.resolve(&field.ty)?;
        let specifiers = &field.specifiers;

        let mut flags = 0x20
            | match specifiers.visibility {
                Visibility::Private => 0x10000,
                Visibility::Protected => 0x20000,
                _ => 0x40000,
            };
        if specifiers.is_editable {
            flags |= 0x1;
        }
        if specifiers.is_const {
            flags |= 0x2;
        }
        if specifiers.is_import {
            flags |= 0x4000;
        }
        if specifiers.is_saved {
            flags |= 0x8000;
        }

        Ok(self.property(name, &ty, flags, class))
    }

    pub(super) fn default_values(&mut self, decl: &ClassDecl) -> R<Vec<DefaultValueDefinition>> {
        decl.defaults
            .iter()
            .map(|d| {
                Ok(DefaultValueDefinition {
                    name: self.tables.name(&d.field),
                    value: DefaultValue {
                        name: self.tables.name(""),
                        value: default_text(&d.value)?,
                        sub_values: Vec::new(),
                    },
                })
            })
            .collect()
    }

    pub(super) fn struct_definition(&mut self, decl: &ClassDecl) -> R<StructDefinition> {
        let name = self.tables.name(&decl.name);

        let mut properties = Vec::new();
        for field in &decl.fields {
            let ty = self.symbols.resolve(&field.ty)?;
            for field_name in &field.names {
                properties.push(self.property(field_name, &ty, 0, ""));
            }
        }

        Ok(StructDefinition {
            name,
            flags: 0,
            properties,
            default_values: self.default_values(decl)?,
        })
    }

    pub(super) fn class_definition(&mut self, plan: ClassPlan) -> R<ClassDefinition> {
        let decl = plan.decl;
        let name = self.tables.name(&decl.name);
        let parent_name = self.tables.name(match decl.state_machine_of {
            Some(_) => "",
            None => decl.parent.as_deref().unwrap_or(""),
        });
        let machine_name = self
            .tables
            .name(decl.state_machine_of.as_deref().unwrap_or(""));

        let mut properties = Vec::new();
        for field in &decl.fields {
            for field_name in &field.names {
                properties.push(
                    self.class_property(field, field_name, "")
                        .map_err(|error| {
                            let mut error = error;
                            error.message = format!("{}: {}", decl.name, error.message);
                            error
                        })?,
                );
            }
        }

        let functions = self.function_definitions(plan.methods);

        Ok(ClassDefinition {
            name,
            parent_name,
            machine_name,
            is_state: decl.state_machine_of.is_some() as u8,
            flags: decl.is_abstract as u32 | if decl.is_statemachine { 0x400 } else { 0 },
            properties,
            functions,
            default_values: self.default_values(decl).map_err(|error| {
                let mut error = error;
                error.message = format!("{}: {}", decl.name, error.message);
                error
            })?,
        })
    }

    pub(super) fn function_definitions(&mut self, plans: Vec<FunctionPlan>) -> Vec<FunctionDefinition> {
        plans
            .into_iter()
            .filter_map(|plan| {
                let label = plan.label.clone();
                let line = plan.decl.line;
                let source_path = plan.source_path;
                match self.function_definition(plan) {
                    Ok(definition) => definition,
                    Err(error) => {
                        let mut error = error
                            .with_path_if_missing(source_path.to_path_buf())
                            .with_line_if_missing(line);
                        error.message = format!("{label}: {}", error.message);
                        self.errors.push(error);
                        None
                    }
                }
            })
            .collect()
    }

    pub(super) fn function_definition(&mut self, plan: FunctionPlan) -> R<Option<FunctionDefinition>> {
        let Some(compiled) = plan.compiled else {
            return Ok(None);
        };
        let decl = plan.decl;

        let name = self.tables.name(&decl.name);
        let override_class = self.tables.name(&plan.override_class);

        // Annotated bodies are compiled with the target signature, but the
        // blob describes this declaration rather than the wrapped target.
        let signature = FunctionSignature::from_decl(self.symbols, decl)?;
        let return_type = match signature.return_type {
            Type::Void => None,
            ty => Some(self.property("__return", &ty, 0x40, "")),
        };

        let mut parameters = Vec::new();
        for param in &signature.params {
            let flags = 0x80
                | if param.is_out { 0x200 } else { 0 }
                | if param.is_optional { 0x400 } else { 0 };
            parameters.push(self.property(&param.name, &param.ty, flags, ""));
        }

        let locals = compiled
            .locals
            .iter()
            .map(|(name, ty)| self.property(name, ty, 0x100, ""))
            .collect();

        Ok(Some(FunctionDefinition {
            name,
            override_class,
            flags: plan.flags,
            return_type,
            parameters,
            locals,
            bytecode: ByteCodeRef::new(compiled.bytecode),
        }))
    }
}

fn default_text(expr: &Expr) -> R<String> {
    Ok(match &expr.kind {
        ExprKind::Int(v) => v.to_string(),
        ExprKind::Float(_, text) => text.clone(),
        ExprKind::Str(s) | ExprKind::Name(s) => s.clone(),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Ident(name) => name.clone(),
        ExprKind::Unary("-", inner) => format!("-{}", default_text(inner)?),
        ExprKind::Null => "NULL".to_owned(),
        other => {
            return Err(Diagnostic::new(format!(
                "unsupported default value {other:?}"
            )));
        }
    })
}
