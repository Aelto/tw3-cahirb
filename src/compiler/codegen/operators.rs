use super::super::ast::Expr;
use super::super::symbols::{Symbols, Type};
use super::super::tables::BlobTables;
use super::builder::Slot;
use super::{BinaryPlan, FunctionCompiler, R};
use crate::parser::INTERNAL_OPERATORS;
use crate::parser::ast::{FunctionRef, ImportTypeRef, InternalOperatorRef, Op};

pub(super) fn type_tag(ty: &Type) -> Option<String> {
    match ty {
        Type::Int => Some("Int32".to_owned()),
        Type::Float => Some("Float".to_owned()),
        Type::Byte => Some("Uint8".to_owned()),
        Type::String => Some("String".to_owned()),
        Type::Bool => Some("Bool".to_owned()),
        Type::Struct(name) | Type::Primitive(name) => Some(name.clone()),
        _ => None,
    }
}

pub(super) fn operator_index(name: &str) -> Option<usize> {
    INTERNAL_OPERATORS.iter().position(|o| *o == name)
}

pub(super) fn operator_prefix(op: &str) -> R<&'static str> {
    Ok(match op {
        "+" | "+=" => "Add",
        "-" | "-=" => "Subtract",
        "*" | "*=" => "Multiply",
        "/" | "/=" => "Divide",
        "%" => "Modulo",
        "&" | "&=" => "And",
        "|" | "|=" => "Or",
        "^" => "Xor",
        "==" => "Equal",
        "!=" => "NotEqual",
        "<" => "Less",
        "<=" => "LessEqual",
        ">" => "Greater",
        ">=" => "GreaterEqual",
        other => return Err(format!("unsupported operator {other}").into()),
    })
}

pub(super) fn numeric(ty: &Type) -> Type {
    match ty {
        Type::Enum(_) => Type::Int,
        other => other.clone(),
    }
}


impl<'a> FunctionCompiler<'a> {
    pub(super) fn plan_binary(&self, op: &str, left: &Type, right: &Type) -> R<BinaryPlan> {
        match op {
            "&&" if left.is_class() && right.is_class() => return Ok(BinaryPlan::HandleAnd),
            "&&" => return Ok(BinaryPlan::Logic("LogicAnd_Bool_Bool")),
            "||" => return Ok(BinaryPlan::Logic("LogicOr_Bool_Bool")),
            "+" if *left == Type::String || *right == Type::String => {
                return Ok(BinaryPlan::Internal {
                    name: "Add_String_String".to_owned(),
                    left: Type::String,
                    right: Type::String,
                    result: Type::String,
                });
            }
            _ => {}
        }

        let prefix = operator_prefix(op)?;
        let is_comparison = matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=");
        let left_numeric = numeric(left);
        let right_numeric = numeric(right);

        let mut candidates = vec![(left_numeric.clone(), right_numeric.clone())];
        match (&left_numeric, &right_numeric) {
            (Type::Int, Type::Float) | (Type::Float, Type::Int) => {
                candidates.push((Type::Float, Type::Float))
            }
            (Type::Byte, Type::Int) | (Type::Int, Type::Byte) | (Type::Byte, Type::Byte) => {
                candidates.push((Type::Int, Type::Int));
                candidates.push((Type::Byte, Type::Byte));
            }
            (l, Type::Int) => candidates.push((l.clone(), Type::Float)),
            (Type::Int, r) => candidates.push((Type::Float, r.clone())),
            _ => {}
        }

        for (l, r) in candidates {
            let (Some(lt), Some(rt)) = (type_tag(&l), type_tag(&r)) else {
                continue;
            };
            let name = format!("{prefix}_{lt}_{rt}");
            if operator_index(&name).is_none() {
                continue;
            }

            let result = match (is_comparison, &l, &r) {
                (true, _, _) => Type::Bool,
                (false, Type::Float, Type::Struct(_)) => r.clone(),
                _ => l.clone(),
            };

            return Ok(BinaryPlan::Internal {
                name,
                left: l,
                right: r,
                result,
            });
        }

        match op {
            "==" | "!=" => Ok(BinaryPlan::Test {
                equal: op == "==",
                ty: match left {
                    Type::Null => right.clone(),
                    other => other.clone(),
                },
            }),
            _ => Err(format!("no operator {op} for {left:?} and {right:?}").into()),
        }
    }

    pub(super) fn conversion(&mut self, from: &Type, to: &Type) -> R<Vec<Op>> {
        if from == to {
            return Ok(Vec::new());
        }

        let enum_ref = |tables: &mut BlobTables, symbols: &Symbols, name: &str| -> ImportTypeRef {
            tables.import_type(&Type::Enum(name.to_owned()), symbols)
        };

        Ok(match (from, to) {
            (Type::Null, _) => vec![],
            (Type::Class(_), Type::Class(_)) => vec![],
            (Type::Class(_), Type::Bool) => vec![Op::ObjectToBool],
            (Type::Class(_), Type::String) => vec![Op::ObjectToString],
            (Type::Int, Type::Float) => vec![Op::IntToFloat],
            (Type::Int, Type::Byte) => vec![Op::IntToByte],
            (Type::Int, Type::Bool) => vec![Op::IntToBool],
            (Type::Int, Type::String) => vec![Op::IntToString],
            (Type::Int, Type::Enum(name)) => vec![Op::IntToEnum {
                type_ref: enum_ref(self.tables, self.symbols, name),
            }],
            (Type::Byte, Type::Int) => vec![Op::ByteToInt],
            (Type::Byte, Type::Float) => vec![Op::ByteToFloat],
            (Type::Byte, Type::Bool) => vec![Op::ByteToBool],
            (Type::Byte, Type::String) => vec![Op::ByteToString],
            (Type::Float, Type::Int) => vec![Op::FloatToInt],
            (Type::Float, Type::Byte) => vec![Op::FloatToByte],
            (Type::Float, Type::Bool) => vec![Op::FloatToBool],
            (Type::Float, Type::String) => vec![Op::FloatToString],
            (Type::Bool, Type::Int) => vec![Op::BoolToInt],
            (Type::Bool, Type::Byte) => vec![Op::BoolToByte],
            (Type::Bool, Type::Float) => vec![Op::BoolToFloat],
            (Type::Bool, Type::String) => vec![Op::BoolToString],
            (Type::Name, Type::String) => vec![Op::NameToString],
            (Type::Name, Type::Bool) => vec![Op::NameToBool],
            (Type::String, Type::Int) => vec![Op::StringToInt],
            (Type::String, Type::Float) => vec![Op::StringToFloat],
            (Type::String, Type::Bool) => vec![Op::StringToBool],
            (Type::String, Type::Byte) => vec![Op::StringToByte],
            (Type::Enum(name), Type::Int) => vec![Op::EnumToInt {
                type_ref: enum_ref(self.tables, self.symbols, name),
            }],
            (Type::Enum(name), Type::String) => vec![Op::EnumToString {
                type_ref: enum_ref(self.tables, self.symbols, name),
            }],
            (Type::Enum(name), other @ (Type::Float | Type::Bool | Type::Byte)) => {
                let mut ops = self.conversion(&Type::Int, other)?;
                ops.push(Op::EnumToInt {
                    type_ref: enum_ref(self.tables, self.symbols, name),
                });
                ops
            }
            (Type::Enum(_), Type::Enum(_)) => vec![],
            (Type::Array { .. }, Type::Array { .. }) => vec![],
            (Type::Map { .. }, Type::Map { .. }) => vec![],
            (Type::Struct(_), Type::Struct(_)) => vec![],
            (Type::Primitive(_), _) | (_, Type::Primitive(_)) => vec![],
            (_, Type::Void) => vec![],
            _ => return Err(format!("cannot convert {from:?} to {to:?}").into()),
        })
    }

    pub(super) fn internal_call(
        &mut self,
        name: &str,
        line: u32,
        operands: impl FnOnce(&mut Self) -> R<()>,
    ) -> R<()> {
        let table_index = operator_index(name).ok_or_else(|| format!("unknown operator {name}"))?;
        let end = self.label();
        let at = self.emit(Op::FinalFunc {
            skip_offset: 0,
            source_line: line as u16,
            function: FunctionRef::InternalOperator(InternalOperatorRef { table_index }),
        });
        self.jump_to(at, Slot::First, end);
        operands(self)?;
        self.emit(Op::ParamEnd);
        self.place(end);
        Ok(())
    }

    pub(super) fn unary(&mut self, op: &str, operand: &Expr, line: u32) -> R<()> {
        match op {
            "!" => self.internal_call("LogicNot_Bool", line, |c| c.expr_as(operand, &Type::Bool)),
            "~" => self.internal_call("BitNot_Int32", line, |c| c.expr_as(operand, &Type::Int)),
            _ => {
                let ty = numeric(&self.type_of(operand)?);
                let tag = type_tag(&ty).ok_or_else(|| format!("cannot negate {ty:?}"))?;
                self.internal_call(&format!("Neg_{tag}"), line, |c| c.expr_as(operand, &ty))
            }
        }
    }

    pub(super) fn binary(&mut self, op: &str, left: &Expr, right: &Expr, line: u32) -> R<()> {
        let left_type = self.type_of(left)?;
        let right_type = self.type_of(right)?;

        match self.plan_binary(op, &left_type, &right_type)? {
            BinaryPlan::Logic(name) => self.internal_call(name, line, |c| {
                c.expr_as(left, &Type::Bool)?;
                let after = c.label();
                let at = c.emit(Op::Skip { skip_offset: 0 });
                c.jump_to(at, Slot::First, after);
                c.expr_as(right, &Type::Bool)?;
                c.place(after);
                Ok(())
            }),
            BinaryPlan::HandleAnd => {
                self.internal_call("LogicAnd_handle_IScriptable_handle_IScriptable", line, |c| {
                    c.expr(left)?;
                    c.expr(right)
                })
            }
            BinaryPlan::Internal {
                name,
                left: lt,
                right: rt,
                ..
            } => self.internal_call(&name, line, |c| {
                c.expr_as(left, &lt)?;
                c.expr_as(right, &rt)
            }),
            BinaryPlan::Test { equal, ty } => {
                let type_ref = self.tables.import_type(&ty, self.symbols);
                self.emit(match equal {
                    true => Op::TestEqual { type_ref },
                    false => Op::TestNotEqual { type_ref },
                });
                self.expr_as(left, &ty)?;
                self.expr_as(right, &ty)
            }
        }
    }

    pub(super) fn assign(&mut self, op: &str, target: &Expr, value: &Expr, line: u32) -> R<()> {
        let target_type = self.type_of(target)?;

        if op == "=" {
            self.emit(Op::Assign);
            self.expr(target)?;
            return self.expr_as(value, &target_type);
        }

        let value_type = numeric(&self.type_of(value)?);
        let prefix = operator_prefix(op)?;
        let target_tag = type_tag(&target_type).ok_or_else(|| format!("cannot {op} on {target_type:?}"))?;

        let candidates = [value_type.clone(), target_type.clone(), Type::Float, Type::Int];
        for candidate in candidates {
            let Some(tag) = type_tag(&candidate) else { continue };
            let name = format!("Assign{prefix}_{target_tag}_{tag}");
            if operator_index(&name).is_some() {
                return self.internal_call(&name, line, |c| {
                    c.expr(target)?;
                    c.expr_as(value, &candidate)
                });
            }
        }

        Err(format!("no operator {op} for {target_type:?} and {value_type:?}").into())
    }
}
