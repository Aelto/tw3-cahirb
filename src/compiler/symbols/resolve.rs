use std::rc::Rc;

use super::super::ast::TypeRef;
use super::model::{FieldInfo, FunctionInfo, Symbols};
use super::types::{ArrayLayout, Type};

impl Symbols {
    pub(super) fn resolve_rtti(&self, name: &str) -> Type {
        if let Some((layout, element_name)) = ArrayLayout::parse(name) {
            return Type::Array {
                element: Box::new(self.resolve_rtti(element_name)),
                layout,
            };
        }
        if let Some(class) = name.strip_prefix("handle:").or_else(|| name.strip_prefix("ptr:")) {
            return Type::Class(class.to_owned());
        }

        let simple = TypeRef {
            name: name.to_owned(),
            args: Vec::new(),
        };
        match self.resolve(&simple) {
            Ok(Type::Class(class)) if !self.classes.contains_key(&class) => Type::Primitive(class),
            Ok(ty) => ty,
            Err(_) => Type::Primitive(name.to_owned()),
        }
    }

    pub fn resolve(&self, ty: &TypeRef) -> Result<Type, String> {
        if ty.name == "array" {
            let inner = ty.args.first().ok_or("array without element type")?;
            return Ok(Type::array(self.resolve(inner)?));
        }
        if ty.name == "map" {
            let [key, value] = ty.args.as_slice() else {
                return Err("map requires key and value types".to_owned());
            };
            return Ok(Type::map(self.resolve(key)?, self.resolve(value)?));
        }

        Ok(match ty.name.as_str() {
            "void" => Type::Void,
            "bool" | "Bool" => Type::Bool,
            "int" | "Int32" => Type::Int,
            "float" | "Float" => Type::Float,
            "byte" | "Uint8" => Type::Byte,
            "string" | "String" => Type::String,
            "name" | "CName" => Type::Name,
            "Uint64" | "Int8" | "Int16" | "Uint16" | "Uint32" | "Int64" | "Double" => {
                Type::Primitive(ty.name.clone())
            }
            name if self.enums.contains_key(name) => Type::Enum(name.to_owned()),
            name => match self.classes.get(name) {
                Some(class) if class.is_struct => Type::Struct(name.to_owned()),
                Some(_) => Type::Class(name.to_owned()),
                None if self.simple_types.contains(name) => Type::Primitive(name.to_owned()),
                None if ty.args.is_empty() => Type::Class(name.to_owned()),
                None => Type::Primitive(name.to_owned()),
            },
        })
    }

    pub fn find_field(&self, class: &str, name: &str) -> Option<&FieldInfo> {
        let mut current = Some(class);
        let mut depth = 0;
        while let Some(class_name) = current {
            let class = self.classes.get(class_name)?;
            if let Some(field) = class.fields.get(name) {
                return Some(field);
            }
            current = class.parent.as_deref();
            depth += 1;
            if depth > 64 {
                return None;
            }
        }
        None
    }

    pub fn find_method(&self, class: &str, name: &str) -> Option<Rc<FunctionInfo>> {
        let mut current = Some(class);
        let mut depth = 0;
        while let Some(class_name) = current {
            let class = self.classes.get(class_name)?;
            if let Some(method) = class.methods.get(name) {
                return Some(method.clone());
            }
            current = class.parent.as_deref();
            depth += 1;
            if depth > 64 {
                return None;
            }
        }
        None
    }

    pub fn is_subclass(&self, class: &str, ancestor: &str) -> bool {
        let mut current = Some(class);
        let mut depth = 0;
        while let Some(name) = current {
            if name == ancestor {
                return true;
            }
            current = self.classes.get(name).and_then(|c| c.parent.as_deref());
            depth += 1;
            if depth > 64 {
                return false;
            }
        }
        false
    }

    pub fn blob_name(&self, class: &str) -> String {
        self.classes
            .get(class)
            .map(|c| c.blob_name.clone())
            .unwrap_or_else(|| class.to_owned())
    }
}
