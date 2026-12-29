use std::path::PathBuf;

use super::error::{CompileResult, Diagnostic};
use super::script_iterator::ScriptIterator;
use super::{CompileInput, ParsedScripts, SourceFile, SourceSet};

pub fn parse_scripts(input: &CompileInput) -> CompileResult<ParsedScripts> {
    let mod_paths = ScriptIterator::new(input.script_roots.to_vec())?.collect::<Vec<_>>();
    let vanilla_paths =
        ScriptIterator::new(input.vanilla_roots.to_vec())?.collect::<Vec<_>>();

    let mod_files = parse_files(mod_paths, false)?;
    let vanilla_files = parse_files(vanilla_paths, true)?;

    Ok(SourceSet::new(mod_files, vanilla_files))
}

fn parse_files(paths: Vec<PathBuf>, skip_bodies: bool) -> CompileResult<Vec<SourceFile>> {
    use rayon::prelude::*;

    // Parse in parallel, but collect the results in the sorted input order.
    // Collecting the Result afterwards also makes error selection deterministic.
    let parsed: Vec<CompileResult<SourceFile>> = paths
        .into_par_iter()
        .map(|path| parse_file(path, skip_bodies))
        .collect();

    parsed.into_iter().collect()
}

fn parse_file(path: PathBuf, skip_bodies: bool) -> CompileResult<SourceFile> {
    let bytes = std::fs::read(&path).map_err(|error| {
        Diagnostic::in_file(
            path.clone(),
            format!("failed to read script: {error}"),
        )
    })?;
    let source = decode_source(&bytes);
    let items = crate::compiler::parser::parse_source(&source, skip_bodies)
        .map_err(|error| error.with_path_if_missing(path.clone()))?;

    Ok(SourceFile { path, items })
}

fn decode_source(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }

    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
