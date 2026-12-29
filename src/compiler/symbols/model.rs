use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::super::ast::{ClassDecl, FunctionDecl, FunctionSpecifiers};
use super::super::error::{CompileResult, Diagnostic};
use super::types::Type;

#[derive(Debug, Clone)]
pub struct FieldInfo {
    pub name: String,
    pub ty: Type,
    pub owner: String,
    pub is_const: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamInfo {
    pub name: String,
    pub ty: Type,
    pub is_optional: bool,
    pub is_out: bool,
}

/// The parameter and return types shared by symbol lookup, code generation,
/// and assembly. Keeping this calculation in one place is important for event
/// functions, whose implicit return type is not the same as a plain function's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSignature {
    pub params: Vec<ParamInfo>,
    pub return_type: Type,
}

impl FunctionSignature {
    pub fn from_decl(symbols: &Symbols, decl: &FunctionDecl) -> CompileResult<Self> {
        let params = decl
            .params
            .iter()
            .map(|param| {
                Ok(ParamInfo {
                    name: param.name.clone(),
                    ty: symbols.resolve(&param.ty).map_err(|error| {
                        Diagnostic::new(format!("{}: {error}", decl.name)).with_line(decl.line)
                    })?,
                    is_optional: param.is_optional,
                    is_out: param.is_out,
                })
            })
            .collect::<CompileResult<Vec<_>>>()?;

        let return_type = match &decl.return_type {
            Some(ty) => symbols.resolve(ty).map_err(|error| {
                Diagnostic::new(format!("{}: {error}", decl.name)).with_line(decl.line)
            })?,
            None if decl.specifiers.is_event => Type::Bool,
            None => Type::Void,
        };

        Ok(Self {
            params,
            return_type,
        })
    }
}

#[derive(Debug, Clone)]
pub struct FunctionInfo {
    pub name: String,
    pub owner: Option<String>,
    pub params: Vec<ParamInfo>,
    pub return_type: Type,
    pub specifiers: FunctionSpecifiers,
}

impl FunctionInfo {
    pub fn is_final_call(&self) -> bool {
        self.owner.is_none() || self.specifiers.is_final
    }

    pub fn signature(&self) -> FunctionSignature {
        FunctionSignature {
            params: self.params.clone(),
            return_type: self.return_type.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClassInfo {
    pub name: String,
    pub blob_name: String,
    pub parent: Option<String>,
    pub is_struct: bool,
    pub state_machine: Option<String>,
    pub fields: HashMap<String, FieldInfo>,
    pub field_order: Vec<String>,
    pub methods: HashMap<String, Rc<FunctionInfo>>,
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub name: String,
    pub values: Vec<(String, i32)>,
    pub is_script: bool,
}

impl EnumInfo {
    pub fn value_of(&self, member: &str) -> Option<i32> {
        self.values.iter().find(|(n, _)| n == member).map(|(_, v)| *v)
    }
}

#[derive(Default)]
pub struct Symbols {
    pub classes: HashMap<String, ClassInfo>,
    pub enums: HashMap<String, EnumInfo>,
    pub enum_members: HashMap<String, String>,
    pub functions: HashMap<String, Rc<FunctionInfo>>,
    pub simple_types: HashSet<String>,
}

pub fn state_class_key(machine: &str, state: &str) -> String {
    format!("{machine}State{state}")
}

pub fn class_key(decl: &ClassDecl) -> String {
    match &decl.state_machine_of {
        Some(machine) => state_class_key(machine, &decl.name),
        None => decl.name.clone(),
    }
}
