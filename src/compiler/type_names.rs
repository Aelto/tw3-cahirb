use super::symbols::{Symbols, Type};

pub fn map_type_name(key_name: &str, value_name: &str) -> String {
    format!("map:2,0,{key_name},{value_name}")
}

pub fn rtti_name(ty: &Type) -> String {
    match ty {
        Type::Void => "void".to_owned(),
        Type::Bool => "Bool".to_owned(),
        Type::Int => "Int32".to_owned(),
        Type::Float => "Float".to_owned(),
        Type::Byte => "Uint8".to_owned(),
        Type::String => "String".to_owned(),
        Type::Name => "CName".to_owned(),
        Type::Null => "NULL".to_owned(),
        Type::Primitive(name) | Type::Enum(name) | Type::Struct(name) | Type::Class(name) => {
            name.clone()
        }
        Type::Array { element, layout } => layout.type_name(&rtti_name(element)),
        Type::Map { key, value } => map_type_name(&rtti_name(key), &rtti_name(value)),
    }
}

pub fn import_element_name(ty: &Type, symbols: &Symbols) -> String {
    match ty {
        Type::Class(class) => format!("handle:{}", symbols.blob_name(class)),
        Type::Array { element, layout } => {
            layout.type_name(&import_element_name(element, symbols))
        }
        Type::Map { key, value } => map_type_name(
            &import_element_name(key, symbols),
            &import_element_name(value, symbols),
        ),
        other => rtti_name(other),
    }
}

pub fn definition_type_name(ty: &Type, symbols: &Symbols) -> String {
    match ty {
        Type::Class(class) | Type::Struct(class) => symbols.blob_name(class),
        Type::Array { element, layout } => {
            layout.type_name(&definition_type_name(element, symbols))
        }
        Type::Map { key, value } => map_type_name(
            &definition_type_name(key, symbols),
            &definition_type_name(value, symbols),
        ),
        other => rtti_name(other),
    }
}
