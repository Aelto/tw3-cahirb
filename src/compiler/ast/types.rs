#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeRef {
    pub name: String,
    pub args: Vec<TypeRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Default,
    Public,
    Protected,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationKind {
    AddField,
    AddMethod,
    WrapMethod,
    ReplaceMethod,
}

#[derive(Debug, Clone)]
pub struct Annotation {
    pub kind: AnnotationKind,
    pub class: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FieldSpecifiers {
    pub visibility: Visibility,
    pub is_import: bool,
    pub is_editable: bool,
    pub is_saved: bool,
    pub is_const: bool,
    pub is_inlined: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FunctionSpecifiers {
    pub visibility: Visibility,
    pub is_import: bool,
    pub is_final: bool,
    pub is_latent: bool,
    pub is_entry: bool,
    pub is_event: bool,
    pub is_timer: bool,
    pub is_exec: bool,
    pub is_quest: bool,
    pub is_storyscene: bool,
    pub is_reward: bool,
    pub is_cleanup: bool,
}
