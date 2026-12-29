use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::super::ast::{ClassDecl, FunctionSpecifiers};
use super::types::Type;

#[derive(Debug, Clone)]
pub struct FieldInfo {
    pub name: String,
    pub ty: Type,
    pub owner: String,
    pub is_const: bool,
}

#[derive(Debug, Clone)]
pub struct ParamInfo {
    pub name: String,
    pub ty: Type,
    pub is_optional: bool,
    pub is_out: bool,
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
