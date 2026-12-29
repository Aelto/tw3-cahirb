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
use script_iterator::ScriptIterator;

pub mod ast;
pub(crate) mod prelude;

#[cfg(test)]
mod tests;

use std::{
    fs::ReadDir,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct CompileInput<'a> {
    pub vanilla_roots: &'a [PathBuf],
    pub rtti_dump: &'a Path,
    pub script_roots: &'a [PathBuf],
}

pub struct SourceFile {
    pub path: PathBuf,
    pub items: Vec<ast::Item>,
}

pub fn compile(input: &CompileInput) -> Result<crate::parser::RsBlob, String> {
    check_not_found_directories(input)?;

    let (mod_files, vanilla_files) = script_parsing::parse_scripts(input)?;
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
    symbols.add_rtti_properties(&rtti);

    assemble::assemble(&symbols, &mod_files)
}

fn check_not_found_directories(input: &CompileInput<'_>) -> Result<(), String> {
    let missing: Vec<String> = input
        .script_roots
        .iter()
        .chain(input.vanilla_roots)
        .filter(|root| !root.is_dir())
        .map(|root| root.display().to_string())
        .collect();

    if !missing.is_empty() {
        return Err(format!("directories not found: {}", missing.join(", ")));
    }

    Ok(())
}
