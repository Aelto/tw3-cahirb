use std::fs;
use std::path::PathBuf;

use super::error::{CompileError, CompileResult};

/// An iterator over a deterministic, recursively collected script file list.
///
/// Filesystem traversal happens when the iterator is constructed so failures
/// can be returned as diagnostics instead of being skipped during iteration.
pub struct ScriptIterator {
    paths: std::vec::IntoIter<PathBuf>,
}

impl ScriptIterator {
    pub fn new(directories: Vec<PathBuf>) -> CompileResult<Self> {
        Ok(Self {
            paths: collect_script_paths(&directories)?.into_iter(),
        })
    }
}

impl Iterator for ScriptIterator {
    type Item = PathBuf;

    fn next(&mut self) -> Option<Self::Item> {
        self.paths.next()
    }
}

/// Collect all non-directory entries below `directories` in sorted order.
pub fn collect_script_paths(directories: &[PathBuf]) -> CompileResult<Vec<PathBuf>> {
    let mut pending: Vec<PathBuf> = directories.to_vec();
    pending.sort();
    pending.reverse();

    let mut paths = Vec::new();
    while let Some(directory) = pending.pop() {
        let read_dir = fs::read_dir(&directory).map_err(|error| {
            CompileError::in_file(
                directory.clone(),
                format!("failed to read directory: {error}"),
            )
        })?;

        let mut entries = Vec::new();
        for entry in read_dir {
            let entry = entry.map_err(|error| {
                CompileError::in_file(
                    directory.clone(),
                    format!("failed to read directory entry: {error}"),
                )
            })?;
            entries.push(entry);
        }
        entries.sort_by_key(|entry| entry.path());

        let mut child_directories = Vec::new();
        for entry in entries {
            let path = entry.path();
            let metadata = entry.metadata().map_err(|error| {
                CompileError::in_file(
                    path.clone(),
                    format!("failed to inspect path: {error}"),
                )
            })?;

            if metadata.is_dir() {
                child_directories.push(path);
            } else {
                paths.push(path);
            }
        }

        // The stack is LIFO; reverse the sorted children to visit them in
        // sorted order as well. The final sort makes the public order explicit.
        pending.extend(child_directories.into_iter().rev());
    }

    paths.sort();
    Ok(paths)
}
