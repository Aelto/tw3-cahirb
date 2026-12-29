use std::collections::HashMap;
use std::rc::Rc;

use super::super::ast::TypeRef;
use super::super::error::{CompileResult, Diagnostic};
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

    /// Check every known class hierarchy. A parent not present in `classes` is
    /// an external vanilla root and is deliberately accepted.
    pub fn validate_inheritance(&self) -> CompileResult<()> {
        let mut class_names = self.classes.keys().cloned().collect::<Vec<_>>();
        class_names.sort();
        for class in class_names {
            self.inheritance_chain(&class)?;
        }
        Ok(())
    }

    /// Return the known hierarchy walk, including an external root name when
    /// one is encountered. The position map makes cycles diagnostic rather than
    /// silently truncating a lookup.
    fn inheritance_chain(&self, class: &str) -> CompileResult<Vec<String>> {
        let mut chain = Vec::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        let mut current = Some(class.to_owned());

        while let Some(name) = current {
            if let Some(start) = positions.get(&name) {
                let mut cycle = chain[*start..].to_vec();
                cycle.push(name);
                return Err(Diagnostic::new(format!(
                    "inheritance cycle: {}",
                    cycle.join(" -> ")
                )));
            }

            positions.insert(name.clone(), chain.len());
            chain.push(name.clone());
            let Some(info) = self.classes.get(&name) else {
                // Unknown external vanilla parents are roots, not errors.
                break;
            };
            if info.parent.as_deref() == Some(name.as_str()) {
                return Err(Diagnostic::new(format!(
                    "class '{name}' cannot inherit from itself"
                )));
            }
            current = info.parent.clone();
        }

        Ok(chain)
    }

    pub fn find_field<'a>(
        &'a self,
        class: &str,
        name: &str,
    ) -> CompileResult<Option<&'a FieldInfo>> {
        for class_name in self.inheritance_chain(class)? {
            if let Some(field) = self
                .classes
                .get(&class_name)
                .and_then(|info| info.fields.get(name))
            {
                return Ok(Some(field));
            }
        }
        Ok(None)
    }

    pub fn find_method(&self, class: &str, name: &str) -> CompileResult<Option<Rc<FunctionInfo>>> {
        for class_name in self.inheritance_chain(class)? {
            if let Some(method) = self
                .classes
                .get(&class_name)
                .and_then(|info| info.methods.get(name))
            {
                return Ok(Some(method.clone()));
            }
        }
        Ok(None)
    }

    pub fn is_subclass(&self, class: &str, ancestor: &str) -> CompileResult<bool> {
        if class == ancestor {
            return Ok(true);
        }
        Ok(self
            .inheritance_chain(class)?
            .iter()
            .any(|name| name == ancestor))
    }

    pub fn blob_name(&self, class: &str) -> String {
        self.classes
            .get(class)
            .map(|c| c.blob_name.clone())
            .unwrap_or_else(|| class.to_owned())
    }
}
