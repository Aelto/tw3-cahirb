use std::path::PathBuf;

use super::CompileInput;
use super::ScriptIterator;
use super::SourceFile;

pub fn parse_scripts(input: &CompileInput) -> Result<(Vec<SourceFile>, Vec<SourceFile>), String> {
    use rayon::prelude::*;

    let mod_files = parse_files(
        input
            .script_roots
            .iter()
            .flat_map(|r| ScriptIterator::new(vec![PathBuf::from(r)]))
            .par_bridge(),
        false,
    )?;

    let vanilla_files = parse_files(
        input
            .vanilla_roots
            .iter()
            .flat_map(|r| ScriptIterator::new(vec![PathBuf::from(r)]))
            .par_bridge(),
        true,
    )?;

    Ok((mod_files, vanilla_files))
}

fn parse_files(
    paths: impl rayon::iter::ParallelIterator<Item = PathBuf>,
    skip_bodies: bool,
) -> Result<Vec<SourceFile>, String> {
    use rayon::prelude::*;

    paths
        .map(|path| {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let source = decode_source(&bytes);
            let items = crate::compiler::parser::parse_source(&source, skip_bodies)
                .map_err(|e| format!("{}: {e}", path.display()))?;

            Ok(SourceFile {
                path: path.clone(),
                items,
            })
        })
        .collect()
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
