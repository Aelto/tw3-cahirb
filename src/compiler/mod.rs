pub mod error;
pub mod preprocessing;
pub mod source;

mod assemble;
mod codegen;
mod lexer;
mod rtti;
mod script_parsing;
mod symbols;
mod tables;
mod type_names;

mod parser;

mod script_iterator;
pub use script_iterator::ScriptIterator;

pub mod ast;
pub(crate) mod prelude;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

pub use error::{CompileError, CompileResult, Diagnostic};
pub use source::{ParsedScripts, SourceFile, SourceSet};

#[derive(Debug)]
pub struct CompileInput<'a> {
    pub vanilla_roots: &'a [PathBuf],
    pub rtti_dump: &'a Path,
    pub script_roots: &'a [PathBuf],
}

pub fn compile(input: &CompileInput) -> CompileResult<crate::parser::RsBlob> {
    check_not_found_directories(input)?;

    let scripts = script_parsing::parse_scripts(input)?;
    let mod_files = scripts.mod_files;
    let vanilla_files = scripts.vanilla_files;
    let rtti = rtti::load(input.rtti_dump)?;

    let mut symbols = symbols::Symbols::default();
    symbols.add_enums(&mod_files, true);
    symbols.add_enums(&vanilla_files, true);
    symbols.add_rtti_enums(&rtti);
    symbols.add_rtti_simple_types(&rtti);

    symbols.add_type_names(&mod_files);
    symbols.add_type_names(&vanilla_files);
    symbols.add_rtti_classes(&rtti);

    symbols.add_members(&mod_files)?;
    symbols.add_members(&vanilla_files)?;
    symbols.validate_inheritance()?;
    symbols.add_rtti_properties(&rtti)?;

    assemble::assemble(&symbols, &mod_files)
}

fn check_not_found_directories(input: &CompileInput<'_>) -> CompileResult<()> {
    let mut missing = Vec::new();
    for root in input.script_roots.iter().chain(input.vanilla_roots) {
        match std::fs::metadata(root) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => missing.push(root.clone()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(root.clone());
            }
            Err(error) => {
                return Err(Diagnostic::in_file(
                    root.clone(),
                    format!("failed to inspect directory: {error}"),
                ));
            }
        }
    }

    if !missing.is_empty() {
        let message = format!(
            "directories not found: {}",
            missing
                .iter()
                .map(|root| root.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let error = Diagnostic::new(message);
        return Err(if missing.len() == 1 {
            error.with_path(missing[0].clone())
        } else {
            error
        });
    }

    Ok(())
}
