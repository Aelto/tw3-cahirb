mod compare;
mod compile;
mod decompile;
mod roundtrip;

use crate::parser;

pub fn run(args: Vec<String>) {
  match args.as_slice() {
    [command, path] if command == "roundtrip" => {
      if !roundtrip::run(path) {
        std::process::exit(1);
      }
    }
    [command, mode, first, second] if command == "compare" && mode == "bytes" => {
      if !compare::run_bytes(first, second) {
        std::process::exit(1);
      }
    }
    [command, mode, first, second, output] if command == "compare" && mode == "ast" => {
      if !compare::run_ast(first, second, Some(output)) {
        std::process::exit(1);
      }
    }
    [command, mode, first, second] if command == "compare" && mode == "ast" => {
      if !compare::run_ast(first, second, None) {
        std::process::exit(1);
      }
    }
    [command, ..] if command == "compare" => {
      eprintln!(
        "usage: compare bytes <first> <second>\n       compare ast <first> <second> [output]"
      );
      std::process::exit(2);
    }
    [command, output, vanilla, rtti_dump, roots @ ..] if command == "compile" => {
      compile::run(output, vanilla, rtti_dump, roots);
    }
    [command, mode, ..] if command == "decompile" && mode == "instructions" => {
      println!("decompiling `precompiled.rsblob` into bytecode instructions");

      let mut blob = parser::RsBlob::from_file("precompiled.rsblob");
      parser::TableManager::init(&mut blob);
      decompile::parse_and_emit_instructions(blob);
    }
    _ => {
      let mut blob = parser::RsBlob::from_file("precompiled.rsblob");
      parser::TableManager::init(&mut blob);
      decompile::decompile_bytecode(blob);
    }
  }
}
