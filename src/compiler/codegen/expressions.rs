use super::super::ast::{Expr, ExprKind};
use super::super::symbols::{FieldInfo, Type};
use super::super::tables::TypeKind;
use super::builder::Slot;
use super::operators::numeric;
use super::{BinaryPlan, Callee, FunctionCompiler, Resolved, R};
use crate::parser::ast::{Op, PropertyRef, VariableRef};

pub(super) fn array_element(array_type: Type) -> R<Type> {
    match array_type {
        Type::Array { element, .. } => Ok(*element),
        other => Err(format!("expected array, got {other:?}").into()),
    }
}

pub(super) fn map_entry(map_type: Type) -> R<(Type, Type)> {
    match map_type {
        Type::Map { key, value } => Ok((*key, *value)),
        other => Err(format!("expected map, got {other:?}").into()),
    }
}

pub(super) fn indexed_element(container_type: Type) -> R<Type> {
    match container_type {
        Type::Map { value, .. } => Ok(*value),
        other => array_element(other),
    }
}

pub(super) fn global_object(name: &str) -> Option<(Op, &'static str)> {
    Some(match name {
        "theGame" => (Op::GetGame, "CR4Game"),
        "thePlayer" => (Op::GetPlayer, "CR4Player"),
        "theCamera" => (Op::GetCamera, "CCameraDirector"),
        "theSound" => (Op::GetSound, "CScriptSoundSystem"),
        "theDebug" => (Op::GetDebug, "CDebugAttributesManager"),
        "theTimer" => (Op::GetTimer, "CTimerScriptKeyword"),
        "theInput" => (Op::GetInput, "CInputManager"),
        "theTelemetry" => (Op::GetTelemetry, "CR4TelemetryScriptProxy"),
        _ => return None,
    })
}


impl<'a> FunctionCompiler<'a> {
    pub(super) fn resolve_ident(&self, name: &str) -> R<Resolved> {
        if let Some(local) = self.local_binding(name) {
            return Ok(Resolved::Local(local));
        }
        if let Some(ty) = self.params.get(name) {
            return Ok(Resolved::Param(ty.clone()));
        }
        if let Some(class) = &self.this_class {
            if let Some(field) = self.symbols.find_field(class, name)? {
                return Ok(Resolved::Field(field.clone()));
            }
        }
        if let Some(enum_name) = self.symbols.enum_members.get(name) {
            let info = &self.symbols.enums[enum_name];
            let value = info.value_of(name).unwrap_or_default();
            return Ok(Resolved::EnumConstant(enum_name.clone(), value));
        }
        if let Some((op, class)) = global_object(name) {
            return Ok(Resolved::Global(op, Type::Class(class.to_owned())));
        }

        Err(format!("unknown identifier '{name}'").into())
    }

    pub(super) fn this_type(&self) -> R<Type> {
        let class = self.this_class.as_ref().ok_or("'this' outside class")?;
        Ok(Type::Class(class.clone()))
    }

    pub(super) fn parent_class(&self) -> R<String> {
        let class = self.this_class.as_ref().ok_or("'super' outside class")?;
        Ok(self
            .symbols
            .classes
            .get(class)
            .and_then(|c| c.parent.clone())
            .ok_or_else(|| format!("{class} has no parent"))?)
    }

    pub(super) fn state_machine(&self) -> R<String> {
        let class = self.this_class.as_ref().ok_or("'parent' outside state")?;
        Ok(self
            .symbols
            .classes
            .get(class)
            .and_then(|c| c.state_machine.clone())
            .ok_or_else(|| format!("'parent' used outside state ({class})"))?)
    }

    pub(super) fn field_of(&self, ty: &Type, name: &str) -> R<FieldInfo> {
        let class = match ty {
            Type::Class(class) | Type::Struct(class) => class,
            other => return Err(format!("field '{name}' on non-object {other:?}").into()),
        };

        Ok(self
            .symbols
            .find_field(class, name)?
            .cloned()
            .ok_or_else(|| format!("unknown field {class}.{name}"))?)
    }

    pub(super) fn type_of(&self, expr: &Expr) -> R<Type> {
        Ok(match &expr.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(..) => Type::Float,
            ExprKind::Str(_) => Type::String,
            ExprKind::Name(_) => Type::Name,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Null => Type::Null,
            ExprKind::Ident(name) => match self.resolve_ident(name)? {
                Resolved::Local(local) => local.ty,
                Resolved::Param(ty) | Resolved::Global(_, ty) => ty,
                Resolved::Field(field) => field.ty,
                Resolved::EnumConstant(name, _) => Type::Enum(name),
            },
            ExprKind::This => self.this_type()?,
            ExprKind::Super => Type::Class(self.parent_class()?),
            ExprKind::Parent | ExprKind::VirtualParent => Type::Class(self.state_machine()?),
            ExprKind::Member(object, name) => {
                let object_type = match object.kind {
                    ExprKind::Super => self.this_type()?,
                    _ => self.type_of(object)?,
                };
                self.field_of(&object_type, name)?.ty
            }
            ExprKind::Call(callee, _) => match self.resolve_call(callee)? {
                Callee::Method(info, _) | Callee::Global(info) | Callee::Wrapped(info, _) => {
                    info.return_type.clone()
                }
                Callee::Array(method, _, array_type) => match method {
                    "Size" | "FindFirst" | "FindLast" => Type::Int,
                    "Contains" | "Remove" => Type::Bool,
                    "Last" | "PopBack" => array_element(array_type)?,
                    _ => Type::Void,
                },
                Callee::Map(method, _, map_type) => match method {
                    "Size" => Type::Int,
                    "Contains" | "Erase" | "TryGet" => Type::Bool,
                    "Key" => map_entry(map_type)?.0,
                    _ => Type::Void,
                },
                Callee::Constructor(name) => Type::Struct(name),
            },
            ExprKind::Index(container, _) => indexed_element(self.type_of(container)?)?,
            ExprKind::Unary("!", _) => Type::Bool,
            ExprKind::Unary("~", _) => Type::Int,
            ExprKind::Unary(_, operand) => numeric(&self.type_of(operand)?),
            ExprKind::Binary(op, left, right) => {
                match self.plan_binary(op, &self.type_of(left)?, &self.type_of(right)?)? {
                    BinaryPlan::Logic(_) | BinaryPlan::HandleAnd | BinaryPlan::Test { .. } => {
                        Type::Bool
                    }
                    BinaryPlan::Internal { result, .. } => result,
                }
            }
            ExprKind::Assign(_, target, _) => self.type_of(target)?,
            ExprKind::Ternary(_, then, otherwise) => match self.type_of(then)? {
                Type::Null => self.type_of(otherwise)?,
                ty => ty,
            },
            ExprKind::Cast(ty, _) => self.symbols.resolve(ty)?,
            ExprKind::New(ty, _) => self.symbols.resolve(ty)?,
        })
    }

    pub(super) fn expr_as(&mut self, expr: &Expr, target: &Type) -> R<()> {
        let source = self.type_of(expr)?;
        for op in self.conversion(&source, target)? {
            self.emit(op);
        }
        self.expr(expr)
    }

    pub(super) fn property(&mut self, field: &FieldInfo) -> PropertyRef {
        let name = self.tables.name(&field.name);
        let owner_is_state = self
            .symbols
            .classes
            .get(&field.owner)
            .is_some_and(|class| class.state_machine.is_some());
        let scope = match owner_is_state {
            true => self.tables.import_type_named(&field.owner, TypeKind::Class),
            false => self.tables.class_type(&field.owner, self.symbols),
        };

        PropertyRef { name, scope }
    }

    pub(super) fn enum_constant(&mut self, enum_name: &str, value: i32) {
        let info = &self.symbols.enums[enum_name];
        let fits = |range: std::ops::RangeInclusive<i32>| info.values.iter().all(|(_, v)| range.contains(v));

        let op = match info.is_script {
            true if fits(i8::MIN as i32..=i8::MAX as i32) => Op::ByteConst { value: value as u8 },
            true if fits(i16::MIN as i32..=i16::MAX as i32) => Op::ShortConst {
                value: value as i16,
            },
            _ => Op::IntConst { value },
        };
        self.emit(op);
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> R<()> {
        let line = expr.line;

        match &expr.kind {
            ExprKind::Int(0) => {
                self.emit(Op::IntZero);
            }
            ExprKind::Int(1) => {
                self.emit(Op::IntOne);
            }
            ExprKind::Int(value) => {
                self.emit(Op::IntConst {
                    value: *value as i32,
                });
            }
            ExprKind::Float(value, _) => {
                self.emit(Op::FloatConst { value: *value });
            }
            ExprKind::Str(value) => {
                self.emit(Op::StringConst {
                    value: value.clone(),
                });
            }
            ExprKind::Name(value) => {
                let value = self.tables.name(value);
                self.emit(Op::NameConst { value });
            }
            ExprKind::Bool(true) => {
                self.emit(Op::BoolTrue);
            }
            ExprKind::Bool(false) => {
                self.emit(Op::BoolFalse);
            }
            ExprKind::Null => {
                self.emit(Op::Null);
            }
            ExprKind::Ident(name) => match self.resolve_ident(name)? {
                Resolved::Local(local) => {
                    let name = self.tables.name(&local.emitted_name);
                    self.emit(Op::LocalVar {
                        name: VariableRef(name),
                    });
                }
                Resolved::Param(_) => {
                    let name = self.tables.name(name);
                    self.emit(Op::ParamVar {
                        name: VariableRef(name),
                    });
                }
                Resolved::Field(field) => {
                    let property = self.property(&field);
                    self.emit(Op::ObjectVar { property });
                }
                Resolved::EnumConstant(enum_name, value) => self.enum_constant(&enum_name, value),
                Resolved::Global(op, _) => {
                    self.emit(op);
                }
            },
            ExprKind::This => {
                self.emit(Op::This);
            }
            ExprKind::Parent | ExprKind::VirtualParent => {
                self.emit(Op::Parent);
                self.emit(Op::This);
            }
            ExprKind::Super => return Err("bare 'super'".into()),
            ExprKind::Member(object, name) => self.member(object, name)?,
            ExprKind::Call(callee, args) => self.call(callee, args, line)?,
            ExprKind::Index(container, index) => {
                let container_type = self.type_of(container)?;
                let type_ref = self.tables.import_type(&container_type, self.symbols);
                let index_type = match container_type {
                    Type::Map { key, .. } => {
                        self.emit(Op::MapGetOrAdd { type_ref });
                        *key
                    }
                    _ => {
                        self.emit(Op::ArrayElement { type_ref });
                        Type::Int
                    }
                };
                self.expr(container)?;
                self.expr_as(index, &index_type)?;
            }
            ExprKind::Unary(op, operand) => self.unary(op, operand, line)?,
            ExprKind::Binary(op, left, right) => self.binary(op, left, right, line)?,
            ExprKind::Assign(op, target, value) => self.assign(op, target, value, line)?,
            ExprKind::Ternary(cond, then, otherwise) => {
                let ty = self.type_of(expr)?;
                let else_label = self.label();
                let end = self.label();
                let at = self.emit(Op::Conditional {
                    select_offset: 0,
                    skip_offset: 0,
                });
                self.jump_to(at, Slot::First, else_label);
                self.jump_to(at, Slot::Second, end);
                self.expr_as(cond, &Type::Bool)?;
                self.expr_as(then, &ty)?;
                self.place(else_label);
                self.expr_as(otherwise, &ty)?;
                self.place(end);
            }
            ExprKind::Cast(ty, operand) => {
                let target = self.symbols.resolve(ty)?;
                let source = self.type_of(operand)?;
                let dynamic_cast_target = match (&source, &target) {
                    (Type::Class(from), Type::Class(to)) => {
                        if self.symbols.is_subclass(from, to)? {
                            None
                        } else {
                            Some(to.clone())
                        }
                    }
                    _ => None,
                };
                if let Some(to) = dynamic_cast_target {
                    let type_ref = self.tables.class_type(&to, self.symbols);
                    self.emit(Op::DynamicCast { type_ref });
                } else {
                    for op in self.conversion(&source, &target)? {
                        self.emit(op);
                    }
                }
                self.expr(operand)?;
            }
            ExprKind::New(ty, owner) => {
                let class = self.symbols.resolve(ty)?;
                let Type::Class(class) = class else {
                    return Err(format!("new on non-class {}", ty.name).into());
                };
                let type_ref = self.tables.class_type(&class, self.symbols);
                self.emit(Op::New { type_ref });
                match owner {
                    Some(owner) => self.expr(owner)?,
                    None => {
                        self.emit(Op::Null);
                    }
                }
            }
        }

        Ok(())
    }

    pub(super) fn member(&mut self, object: &Expr, name: &str) -> R<()> {
        if matches!(object.kind, ExprKind::Super) {
            let field = self.field_of(&self.this_type()?, name)?;
            let property = self.property(&field);
            self.emit(Op::ObjectVar { property });
            return Ok(());
        }

        let object_type = self.type_of(object)?;
        let field = self.field_of(&object_type, name)?;

        match object_type {
            Type::Struct(_) => {
                let property = self.property(&field);
                self.emit(Op::StructMember { property });
                self.expr(object)
            }
            _ => {
                let end = self.label();
                let at = self.emit(Op::Context { skip_offset: 0 });
                self.jump_to(at, Slot::First, end);
                self.expr(object)?;
                let property = self.property(&field);
                self.emit(Op::ObjectVar { property });
                self.place(end);
                Ok(())
            }
        }
    }
}
