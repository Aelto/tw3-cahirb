#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Void,
    Bool,
    Int,
    Float,
    Byte,
    String,
    Name,
    Null,
    Primitive(String),
    Enum(String),
    Struct(String),
    Class(String),
    Array {
        element: Box<Type>,
        layout: ArrayLayout,
    },
    Map {
        key: Box<Type>,
        value: Box<Type>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArrayLayout {
    pub memory_class: u32,
    pub memory_pool: u32,
}

impl Default for ArrayLayout {
    fn default() -> Self {
        Self {
            memory_class: 2,
            memory_pool: 0,
        }
    }
}

impl ArrayLayout {
    pub fn type_name(&self, element_name: &str) -> String {
        format!(
            "array:{},{},{element_name}",
            self.memory_class, self.memory_pool
        )
    }

    pub(crate) fn parse(rtti_name: &str) -> Option<(Self, &str)> {
        let mut parts = rtti_name.strip_prefix("array:")?.splitn(3, ',');
        let memory_class = parts.next()?.parse().ok()?;
        let memory_pool = parts.next()?.parse().ok()?;
        let element_name = parts.next()?;

        Some((
            Self {
                memory_class,
                memory_pool,
            },
            element_name,
        ))
    }
}

impl Type {
    pub fn array(element: Type) -> Self {
        Type::Array {
            element: Box::new(element),
            layout: ArrayLayout::default(),
        }
    }

    pub fn map(key: Type, value: Type) -> Self {
        Type::Map {
            key: Box::new(key),
            value: Box::new(value),
        }
    }

    pub fn rtti_name(&self) -> String {
        super::super::type_names::rtti_name(self)
    }

    pub fn is_class(&self) -> bool {
        matches!(self, Type::Class(_) | Type::Null)
    }
}
