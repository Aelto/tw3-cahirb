use std::{fs::ReadDir, path::PathBuf};

pub struct ScriptIterator {
    input_directories: Vec<PathBuf>,
    files: Option<ReadDir>, // non recursive iterator over the currently read dir
}

impl ScriptIterator {
    pub fn new(directories: Vec<PathBuf>) -> Self {
        Self {
            input_directories: directories,
            files: None,
        }
    }
}

impl Iterator for ScriptIterator {
    type Item = PathBuf;

    fn next(&mut self) -> Option<PathBuf> {
        use std::fs;

        'outer: loop {
            while let Some(read_dir) = &mut self.files {
                match read_dir.next() {
                    Some(Ok(entry)) => {
                        let path = entry.path();
                        if let Ok(md) = entry.metadata() {
                            if md.is_dir() {
                                self.input_directories.push(path.clone());
                                continue;
                            }
                        }
                        return Some(path);
                    }
                    None => {
                        // we consumed this directory
                        self.files = None;
                        break;
                    }
                    _ => {}
                }
            }
            while let Some(dir) = self.input_directories.pop() {
                let read_dir = fs::read_dir(&dir);
                if let Ok(files) = read_dir {
                    self.files = Some(files);
                    continue 'outer;
                }
            }
            break; // no more files, no more dirs
        }
        return None;
    }
}
