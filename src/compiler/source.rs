use std::path::PathBuf;

use super::ast;

#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: PathBuf,
    pub items: Vec<ast::Item>,
}

impl SourceFile {
    pub fn new(path: impl Into<PathBuf>, items: Vec<ast::Item>) -> Self {
        Self {
            path: path.into(),
            items,
        }
    }
}

/// The parsed script inputs, kept separate so callers do not have to rely on
/// the position of values in a tuple.
#[derive(Debug, Clone, Default)]
pub struct SourceSet {
    pub mod_files: Vec<SourceFile>,
    pub vanilla_files: Vec<SourceFile>,
}

impl SourceSet {
    pub fn new(mod_files: Vec<SourceFile>, vanilla_files: Vec<SourceFile>) -> Self {
        Self {
            mod_files,
            vanilla_files,
        }
    }
}

/// Compatibility name for the result of script parsing.
pub type ParsedScripts = SourceSet;
