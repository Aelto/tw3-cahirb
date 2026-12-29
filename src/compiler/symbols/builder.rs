use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::super::ast::*;
use super::super::error::{CompileResult, Diagnostic};
use super::super::rtti::Rtti;
use super::super::SourceFile;
use super::model::*;
use super::types::*;

impl Symbols {
    pub fn add_enums(&mut self, files: &[SourceFile], is_script: bool) {
        for file in files {
            for item in &file.items {
                let Item::Enum(decl) = item else { continue };
                if !is_script && self.enums.contains_key(&decl.name) {
                    continue;
                }

                let mut next = 0i64;
                let values = decl
                    .members
                    .iter()
                    .map(|(name, value)| {
                        let value = value.unwrap_or(next);
                        next = value + 1;
                        (name.clone(), value as i32)
                    })
                    .collect::<Vec<_>>();

                for (member, _) in &values {
                    self.enum_members.insert(member.clone(), decl.name.clone());
                }

                self.enums.insert(
                    decl.name.clone(),
                    EnumInfo {
                        name: decl.name.clone(),
                        values,
                        is_script,
                    },
                );
            }
        }
    }

    pub fn add_type_names(&mut self, files: &[SourceFile]) {
        for file in files {
            for item in &file.items {
                let Item::Class(decl) = item else { continue };
                let key = class_key(decl);
                if self.classes.contains_key(&key) {
                    continue;
                }

                let parent = match &decl.state_machine_of {
                    Some(_) => Some(
                        decl.parent
                            .as_ref()
                            .map(|p| state_class_key(decl.state_machine_of.as_ref().unwrap(), p))
                            .unwrap_or_else(|| "CScriptableState".to_owned()),
                    ),
                    None if decl.parent.is_none()
                        && !decl.is_struct
                        && !matches!(decl.name.as_str(), "IScriptable" | "ISerializable") =>
                    {
                        Some("IScriptable".to_owned())
                    }
                    None => decl.parent.clone(),
                };

                self.classes.insert(
                    key.clone(),
                    ClassInfo {
                        name: key,
                        blob_name: decl.name.clone(),
                        parent,
                        is_struct: decl.is_struct,
                        state_machine: decl.state_machine_of.clone(),
                        ..Default::default()
                    },
                );
            }
        }
    }

    pub fn add_members(&mut self, files: &[SourceFile]) -> CompileResult<()> {
        for file in files {
            self.add_members_in_file(file)
                .map_err(|error| error.with_path_if_missing(file.path.clone()))?;
        }
        Ok(())
    }

    fn add_members_in_file(&mut self, file: &SourceFile) -> CompileResult<()> {
        for item in &file.items {
            match item {
                Item::Class(decl) => {
                    let key = class_key(decl);
                    for field in &decl.fields {
                        let ty = self.resolve(&field.ty)?;
                        for name in &field.names {
                            self.add_field(&key, name, ty.clone(), field.specifiers.is_const);
                        }
                    }
                    for method in &decl.methods {
                        let info = self
                            .function_info(method, Some(key.clone()))
                            .map_err(|error| Diagnostic::new(error).with_line(method.line))?;
                        let class = self.classes.get_mut(&key).unwrap();
                        class.methods.entry(method.name.clone()).or_insert(Rc::new(info));
                    }
                }
                Item::Function(decl) => {
                    let target = decl.annotation.as_ref().and_then(|a| a.class.clone());
                    let kind = decl.annotation.as_ref().map(|a| a.kind);

                    match (kind, target) {
                        (Some(AnnotationKind::AddMethod), Some(class)) => {
                            let info = self
                                .function_info(decl, Some(class.clone()))
                                .map_err(|error| Diagnostic::new(error).with_line(decl.line))?;
                            self.classes
                                .get_mut(&class)
                                .ok_or_else(|| {
                                    Diagnostic::new(format!("@addMethod: unknown class {class}"))
                                        .with_line(decl.line)
                                })?
                                .methods
                                .insert(decl.name.clone(), Rc::new(info));
                        }
                        (None, _) => {
                            let info = self
                                .function_info(decl, None)
                                .map_err(|error| Diagnostic::new(error).with_line(decl.line))?;
                            self.functions
                                .entry(decl.name.clone())
                                .or_insert(Rc::new(info));
                        }
                        _ => {}
                    }
                }
                Item::Field(field) => {
                    let Some(class) = field.annotation.as_ref().and_then(|a| a.class.clone())
                    else {
                        continue;
                    };
                    let ty = self.resolve(&field.ty)?;
                    for name in &field.names {
                        self.add_field(&class, name, ty.clone(), field.specifiers.is_const);
                    }
                }
                Item::Enum(_) => {}
            }
        }

        Ok(())
    }

    pub fn add_rtti_enums(&mut self, rtti: &Rtti) {
        for native in &rtti.enums {
            if self.enums.contains_key(&native.name) {
                continue;
            }

            for (member, _) in &native.options {
                self.enum_members
                    .entry(member.clone())
                    .or_insert_with(|| native.name.clone());
            }

            self.enums.insert(
                native.name.clone(),
                EnumInfo {
                    name: native.name.clone(),
                    values: native.options.clone(),
                    is_script: false,
                },
            );
        }
    }

    pub fn add_rtti_simple_types(&mut self, rtti: &Rtti) {
        self.simple_types.extend(rtti.simple_types.iter().cloned());
    }

    pub fn add_rtti_classes(&mut self, rtti: &Rtti) {
        for native in &rtti.classes {
            if self.classes.contains_key(&native.name) {
                continue;
            }

            self.classes.insert(
                native.name.clone(),
                ClassInfo {
                    name: native.name.clone(),
                    blob_name: native.name.clone(),
                    parent: native.base.clone(),
                    is_struct: native.is_struct(),
                    ..Default::default()
                },
            );
        }
    }

    pub fn add_rtti_properties(&mut self, rtti: &Rtti) {
        let declared: HashMap<&str, (Option<&str>, HashSet<&str>)> = rtti
            .classes
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    (
                        c.base.as_deref(),
                        c.properties.iter().map(|(n, _)| n.as_str()).collect(),
                    ),
                )
            })
            .collect();

        let inherited = |class: &str, property: &str| {
            let mut current = declared.get(class).and_then(|(base, _)| *base);
            while let Some(name) = current {
                let Some((base, properties)) = declared.get(name) else {
                    return false;
                };
                if properties.contains(property) {
                    return true;
                }
                current = *base;
            }
            false
        };

        for native in &rtti.classes {
            for (name, type_name) in &native.properties {
                if inherited(&native.name, name) {
                    continue;
                }
                let ty = self.resolve_rtti(type_name);
                self.set_native_field(&native.name, name, ty);
            }
        }
    }

    fn set_native_field(&mut self, class: &str, name: &str, ty: Type) {
        let declared_field = self
            .classes
            .get_mut(class)
            .and_then(|info| info.fields.get_mut(name));

        match declared_field {
            Some(field) => field.ty = ty,
            None => self.add_field(class, name, ty, false),
        }
    }

    fn add_field(&mut self, class: &str, name: &str, ty: Type, is_const: bool) {
        let Some(info) = self.classes.get_mut(class) else {
            return;
        };
        if info.fields.contains_key(name) {
            return;
        }
        info.field_order.push(name.to_owned());
        info.fields.insert(
            name.to_owned(),
            FieldInfo {
                name: name.to_owned(),
                ty,
                owner: class.to_owned(),
                is_const,
            },
        );
    }

    pub fn function_info(
        &self,
        decl: &FunctionDecl,
        owner: Option<String>,
    ) -> Result<FunctionInfo, String> {
        let params = decl
            .params
            .iter()
            .map(|p| {
                Ok(ParamInfo {
                    name: p.name.clone(),
                    ty: self.resolve(&p.ty)?,
                    is_optional: p.is_optional,
                    is_out: p.is_out,
                })
            })
            .collect::<Result<Vec<_>, String>>()
            .map_err(|e| format!("{}: {e}", decl.name))?;

        let return_type = match &decl.return_type {
            Some(ty) => self.resolve(ty).map_err(|e| format!("{}: {e}", decl.name))?,
            None if decl.specifiers.is_event => Type::Bool,
            None => Type::Void,
        };

        Ok(FunctionInfo {
            name: decl.name.clone(),
            owner,
            params,
            return_type,
            specifiers: decl.specifiers.clone(),
        })
    }

}
