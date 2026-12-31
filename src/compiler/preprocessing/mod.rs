use super::ast::FunctionDecl;

mod variable_hoisting;
pub use variable_hoisting::PreprocessorVariableHoisting;

/// A preprocessing pass that can transform AST nodes.
pub trait WithPreprocessing: Sized {
    fn function_declaration(self, _function: &mut FunctionDecl) {}
}
