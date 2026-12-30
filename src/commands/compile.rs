use crate::compiler;

pub fn run(output: &str, vanilla: &str, rtti_dump: &str, roots: &[String]) {
    use crate::parser::WithWriting;
    use std::path::{Path, PathBuf};

    let started = std::time::Instant::now();
    let input = compiler::CompileInput {
        vanilla_roots: &[PathBuf::from(vanilla)],
        rtti_dump: Path::new(rtti_dump),
        script_roots: &roots.iter().map(PathBuf::from).collect::<Vec<_>>(),
    };

    match compiler::compile(&input) {
        Ok(blob) => {
            std::fs::write(output, blob.to_bytes()).expect("failed to write .rsblob");
            println!("☑️ wrote {output} in {:?}", started.elapsed());
        }
        Err(error) => {
            println!("❌ {error}");
            std::process::exit(1);
        }
    }
}
