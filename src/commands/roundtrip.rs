use super::compare::compare_bytes;
use crate::parser;

pub fn run(path: &str) -> bool {
    use parser::WithWriting;
    use parser::ast::{ByteCodeRef, ParsedFunctionBytecode};
    use parser::WithParsing;

    let original = std::fs::read(path).expect("failed to read .rsblob bytes");

    let mut blob = parser::RsBlob::from_bytes(&original);
    for function in blob.functions_mut() {
        let (_, decoded) = ParsedFunctionBytecode::parse(function.bytecode.as_ref())
            .expect("function_bytecode_parsing_failure");

        function.bytecode = ByteCodeRef::new(decoded.to_bytes());
    }

    let written = blob.to_bytes();

    compare_bytes(&original, &written, "original", "written")
}
