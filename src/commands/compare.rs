use crate::parser::{self, RsBlob, WithParsing};

pub fn run_bytes(first_path: &str, second_path: &str) -> bool {
    let (first, second) = read_pair(first_path, second_path);
    compare_rsblob_bytes(&first, &second, first_path, second_path)
}

pub fn run_ast(first_path: &str, second_path: &str, output_path: Option<&str>) -> bool {
    let (first, second) = read_pair(first_path, second_path);
    compare_rsblob_ast_with_output(
        &first,
        &second,
        first_path,
        second_path,
        output_path,
    )
}

fn read_pair(first_path: &str, second_path: &str) -> (Vec<u8>, Vec<u8>) {
    let first = std::fs::read(first_path)
        .unwrap_or_else(|error| panic!("failed to read {first_path}: {error}"));
    let second = std::fs::read(second_path)
        .unwrap_or_else(|error| panic!("failed to read {second_path}: {error}"));
    (first, second)
}

fn compare_rsblob_bytes(first: &[u8], second: &[u8], first_name: &str, second_name: &str) -> bool {
    let (Some((first_header_len, first_payload)), Some((second_header_len, second_payload))) = (
        rsblob_payload_for_comparison(first),
        rsblob_payload_for_comparison(second),
    ) else {
        println!("❌ failed to parse rsblob headers or string-table offsets");
        return false;
    };

    println!(
        "ℹ️ ignoring rsblob headers ({first_header_len} / {second_header_len} bytes); file sizes {} / {} bytes",
        first.len(),
        second.len()
    );
    compare_bytes_at(
        &first_payload,
        &second_payload,
        first_header_len,
        second_header_len,
        first_name,
        second_name,
    )
}

fn rsblob_payload_for_comparison(data: &[u8]) -> Option<(usize, Vec<u8>)> {
    let payload = parser::RsBlob::payload_slice(data)?;
    let header_len = data.len() - payload.len();
    let offset_index = payload.len().checked_sub(4)?;

    // The final u32 is an absolute string-table offset. Make it relative to
    // the payload so different header lengths do not cause a false mismatch.
    let offset_bytes: [u8; 4] = payload.get(offset_index..)?.try_into().ok()?;
    let string_table_offset = u32::from_le_bytes(offset_bytes) as usize;
    let relative_offset = string_table_offset.checked_sub(header_len)?;
    if relative_offset > offset_index {
        return None;
    }

    let mut normalized = payload.to_vec();
    normalized[offset_index..].copy_from_slice(&u32::try_from(relative_offset).ok()?.to_le_bytes());
    Some((header_len, normalized))
}

pub(super) fn compare_bytes(
    first: &[u8],
    second: &[u8],
    first_name: &str,
    second_name: &str,
) -> bool {
    compare_bytes_at(first, second, 0, 0, first_name, second_name)
}

fn compare_bytes_at(
    first: &[u8],
    second: &[u8],
    first_base: usize,
    second_base: usize,
    first_name: &str,
    second_name: &str,
) -> bool {
    if first == second {
        if first_base == 0 && second_base == 0 {
            println!("✔️ byte identical ({} bytes)", first.len());
        } else {
            println!(
                "✔️ payload byte identical ({} bytes; headers ignored)",
                first.len()
            );
        }
        return true;
    }

    let offset =
        first_difference(first, second).expect("different byte slices must have a difference");

    let window = |bytes: &[u8]| -> Vec<u8> {
        let start = offset.saturating_sub(16);
        let end = (offset + 16).min(bytes.len());
        bytes[start.min(end)..end].to_vec()
    };

    if first_base == 0 && second_base == 0 {
        println!(
            "❌ first difference at {offset:#x} ({first_name} {} bytes, {second_name} {} bytes)",
            first.len(),
            second.len()
        );
    } else {
        println!(
            "❌ first difference at {:#x} / {:#x} ({first_name} payload {} bytes, {second_name} payload {} bytes)",
            first_base + offset,
            second_base + offset,
            first.len(),
            second.len()
        );
    }
    match (first.get(offset), second.get(offset)) {
        (Some(first_byte), Some(second_byte)) => println!(
            "  byte values: {first_name} {:#04x}, {second_name} {:#04x}",
            *first_byte, *second_byte
        ),
        (Some(first_byte), None) => println!(
            "  byte values: {first_name} {:#04x}, {second_name} <missing>",
            *first_byte
        ),
        (None, Some(second_byte)) => println!(
            "  byte values: {first_name} <missing>, {second_name} {:#04x}",
            *second_byte
        ),
        (None, None) => unreachable!("different byte slices must have a difference"),
    }
    println!("{first_name}: {:02x?}", window(first));
    println!("{second_name}: {:02x?}", window(second));

    false
}

fn first_difference(original: &[u8], written: &[u8]) -> Option<usize> {
    original
        .iter()
        .zip(written)
        .position(|(a, b)| a != b)
        .or_else(|| (original.len() != written.len()).then(|| original.len().min(written.len())))
}

/// Produces a deterministic, payload-only view of an rsblob AST.
///
/// Names and table references are resolved against the blob being compared,
/// rather than through the process-global `TableManager`. Named collections
/// are sorted so their serialized order does not affect the comparison.
struct Canonicalizer<'a> {
    blob: &'a RsBlob,
}

impl<'a> Canonicalizer<'a> {
    fn new(blob: &'a RsBlob) -> Self {
        Self { blob }
    }

    fn name(&self, name: &parser::ast::CName) -> String {
        match self.blob.string_table.get(name.string_index() as usize) {
            Some(name) => format!("name({name:?})"),
            None => format!("name_index({})", name.string_index()),
        }
    }

    fn import_type(&self, value: &parser::ast::ImportType) -> String {
        format!(
            "ImportType(name={},kind={})",
            self.name(&value.name),
            value.kind
        )
    }

    fn import_type_ref(&self, value: &parser::ast::ImportTypeRef) -> String {
        match self.blob.import_type_table.get(value.index as usize) {
            Some(import_type) => format!("import_type_ref({})", self.import_type(import_type)),
            None => format!("import_type_index({})", value.index),
        }
    }

    fn import_function(&self, value: &parser::ast::ImportFunction) -> String {
        format!(
            "ImportFunction(name={},scope_type={})",
            self.name(&value.name),
            self.import_type_ref(&value.scope_type)
        )
    }

    fn import_function_ref(&self, value: &parser::ast::ImportFunctionRef) -> String {
        match self
            .blob
            .import_function_table
            .get(value.table_index as usize)
        {
            Some(import_function) => {
                format!("import_function_ref({})", self.import_function(import_function))
            }
            None => format!("import_function_index({})", value.table_index),
        }
    }

    fn import_property(&self, value: &parser::ast::ImportProperty) -> String {
        format!(
            "ImportProperty(name={},type_ref={},scope_type={})",
            self.name(&value.name),
            self.import_type_ref(&value.type_ref),
            self.import_type_ref(&value.scope_type)
        )
    }

    fn internal_operator(&self, value: &parser::ast::InternalOperatorRef) -> String {
        match parser::TableManager::try_resolve_internal_operator(value.table_index) {
            Some(operator) => format!("internal_operator({})", *operator),
            None => format!("internal_operator_index({})", value.table_index),
        }
    }

    fn property(&self, value: &parser::ast::PropertyDefinition) -> String {
        format!(
            "Property(name={},hint={:?},flags={},type_name={},class_name={},binding={})",
            self.name(&value.name),
            value.hint,
            value.flags,
            self.name(&value.type_name),
            self.name(&value.class_name),
            self.name(&value.binding)
        )
    }

    fn property_list(&self, values: &[parser::ast::PropertyDefinition]) -> Vec<String> {
        sorted(values.iter().map(|value| self.property(value)).collect())
    }

    fn ordered_property_list(
        &self,
        values: &[parser::ast::PropertyDefinition],
    ) -> Vec<String> {
        values.iter().map(|value| self.property(value)).collect()
    }

    fn enumerator(&self, value: &parser::ast::Enumerator) -> String {
        format!(
            "Enumerator(name={},value={})",
            self.name(&value.name),
            value.value
        )
    }

    fn enumeration(&self, value: &parser::ast::EnumDefinition) -> String {
        let enumerators = sorted(
            value
                .enumerators
                .iter()
                .map(|value| self.enumerator(value))
                .collect(),
        );
        format!(
            "Enum(name={},enumerators={enumerators:?})",
            self.name(&value.name)
        )
    }

    fn default_value(&self, value: &parser::ast::DefaultValue) -> String {
        let sub_values = sorted(
            value
                .sub_values
                .iter()
                .map(|value| self.default_value(value))
                .collect(),
        );
        format!(
            "DefaultValue(name={},value={:?},sub_values={sub_values:?})",
            self.name(&value.name),
            value.value
        )
    }

    fn default_value_definition(&self, value: &parser::ast::DefaultValueDefinition) -> String {
        format!(
            "DefaultValueDefinition(name={},value={})",
            self.name(&value.name),
            self.default_value(&value.value)
        )
    }

    fn default_value_list(&self, values: &[parser::ast::DefaultValueDefinition]) -> Vec<String> {
        sorted(
            values
                .iter()
                .map(|value| self.default_value_definition(value))
                .collect(),
        )
    }

    fn function(&self, value: &parser::ast::FunctionDefinition) -> String {
        let return_type = value.return_type.as_ref().map(|value| self.property(value));
        // Parameter and local order is part of a function signature. Instruction
        // order is handled separately and is significant as well.
        let parameters = self.ordered_property_list(&value.parameters);
        let locals = self.ordered_property_list(&value.locals);
        format!(
            "Function(name={},override_class={},flags={},return_type={return_type:?},parameters={parameters:?},locals={locals:?},bytecode={})",
            self.name(&value.name),
            self.name(&value.override_class),
            value.flags,
            self.bytecode(&value.bytecode)
        )
    }

    fn function_list(&self, values: &[parser::ast::FunctionDefinition]) -> Vec<String> {
        sorted(values.iter().map(|value| self.function(value)).collect())
    }

    fn structure(&self, value: &parser::ast::StructDefinition) -> String {
        let properties = self.property_list(&value.properties);
        let default_values = self.default_value_list(&value.default_values);
        format!(
            "Struct(name={},flags={},properties={properties:?},default_values={default_values:?})",
            self.name(&value.name),
            value.flags
        )
    }

    fn class(&self, value: &parser::ast::ClassDefinition) -> String {
        let properties = self.property_list(&value.properties);
        let functions = self.function_list(&value.functions);
        let default_values = self.default_value_list(&value.default_values);
        format!(
            "Class(name={},parent_name={},machine_name={},is_state={},flags={},properties={properties:?},functions={functions:?},default_values={default_values:?})",
            self.name(&value.name),
            self.name(&value.parent_name),
            self.name(&value.machine_name),
            value.is_state,
            value.flags,
        )
    }

    fn bytecode(&self, value: &parser::ast::ByteCodeRef) -> String {
        let bytes = value.as_ref();
        match parser::ast::ParsedFunctionBytecode::parse(bytes) {
            Ok((remaining, parsed)) if remaining.is_empty() => {
                let runtime_size = bytes.get(..4).map(|bytes| {
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                });
                let instructions = parsed
                    .instructions
                    .iter()
                    .map(|instruction| self.instruction(instruction))
                    .collect::<Vec<_>>();
                format!(
                    "ByteCode(runtime_size={runtime_size:?},instructions={instructions:?})"
                )
            }
            _ => format!("ByteCode(raw={bytes:02x?})"),
        }
    }

    fn instruction(&self, value: &parser::ast::Instruction) -> String {
        let operands = value
            .op
            .operands()
            .into_iter()
            .map(|(name, value)| format!("{name}={}", self.operand(&value)))
            .collect::<Vec<_>>();
        format!("{}({})", value.op.mnemo(), operands.join(","))
    }

    fn operand(&self, value: &parser::ast::OperandValue) -> String {
        use parser::ast::OperandValue;

        match value {
            OperandValue::Bool(value) => format!("bool({value})"),
            OperandValue::Unsigned8(value) => format!("unsigned8({value})"),
            OperandValue::Unsigned16(value) => format!("unsigned16({value})"),
            OperandValue::Unsigned32(value) => format!("unsigned32({value})"),
            OperandValue::Integer8(value) => format!("integer8({value})"),
            OperandValue::Integer16(value) => format!("integer16({value})"),
            OperandValue::Integer32(value) => format!("integer32({value})"),
            OperandValue::Float(value) => format!("float({:08x})", value.to_bits()),
            OperandValue::Name(value) => self.name(value),
            OperandValue::String(value) => format!("string({value:?})"),
            OperandValue::ImportFunction(value) => self.import_function_ref(value),
            OperandValue::ImportFunctionInternal(value) => self.internal_operator(value),
            OperandValue::ImportFunctionSelf => "function_self".to_owned(),
            OperandValue::ImportType(value) => self.import_type_ref(value),
            OperandValue::ClassProp { name, type_ref } => format!(
                "class_prop(name={},type_ref={})",
                self.name(name),
                self.import_type_ref(type_ref)
            ),
        }
    }
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

fn push_ast_section(output: &mut String, name: &str, values: Vec<String>) {
    output.push_str(name);
    output.push_str(":\n");
    for value in values {
        output.push_str("  ");
        output.push_str(&value);
        output.push('\n');
    }
}

fn parsed_payload_ast(data: &[u8]) -> Option<String> {
    let blob = RsBlob::try_from_bytes(data)?;
    let canonical = Canonicalizer::new(&blob);
    let mut output = String::new();

    push_ast_section(
        &mut output,
        "string_table",
        sorted(
            blob.string_table
                .iter()
                .map(|value| format!("{value:?}"))
                .collect(),
        ),
    );
    push_ast_section(
        &mut output,
        "enums",
        sorted(blob.enums.iter().map(|value| canonical.enumeration(value)).collect()),
    );
    push_ast_section(
        &mut output,
        "structs",
        sorted(
            blob.structs
                .iter()
                .map(|value| canonical.structure(value))
                .collect(),
        ),
    );
    push_ast_section(
        &mut output,
        "classes",
        sorted(blob.classes.iter().map(|value| canonical.class(value)).collect()),
    );
    push_ast_section(
        &mut output,
        "global_functions",
        canonical.function_list(&blob.global_functions),
    );
    push_ast_section(
        &mut output,
        "ext_replace_global_functions",
        canonical.function_list(&blob.ext_replace_global_functions),
    );
    push_ast_section(
        &mut output,
        "ext_replace_class_functions",
        canonical.function_list(&blob.ext_replace_class_functions),
    );
    push_ast_section(
        &mut output,
        "ext_add_functions",
        canonical.function_list(&blob.ext_add_functions),
    );
    push_ast_section(
        &mut output,
        "ext_wrap_functions",
        canonical.function_list(&blob.ext_wrap_functions),
    );
    push_ast_section(
        &mut output,
        "ext_add_properties",
        canonical.property_list(&blob.ext_add_properties),
    );
    push_ast_section(
        &mut output,
        "import_type_table",
        sorted(
            blob.import_type_table
                .iter()
                .map(|value| canonical.import_type(value))
                .collect(),
        ),
    );
    push_ast_section(
        &mut output,
        "import_property_table",
        sorted(
            blob.import_property_table
                .iter()
                .map(|value| canonical.import_property(value))
                .collect(),
        ),
    );
    push_ast_section(
        &mut output,
        "import_function_table",
        sorted(
            blob.import_function_table
                .iter()
                .map(|value| canonical.import_function(value))
                .collect(),
        ),
    );

    Some(output)
}

fn compare_rsblob_ast(first: &[u8], second: &[u8], first_name: &str, second_name: &str) -> bool {
    compare_rsblob_ast_with_output(first, second, first_name, second_name, None)
}

fn compare_rsblob_ast_with_output(
    first: &[u8],
    second: &[u8],
    first_name: &str,
    second_name: &str,
    output_path: Option<&str>,
) -> bool {
    let first_ast = parsed_payload_ast(first);
    let second_ast = parsed_payload_ast(second);
    let first_parse_failed = first_ast.is_none();
    let second_parse_failed = second_ast.is_none();

    let (Some(first_ast), Some(second_ast)) = (first_ast, second_ast) else {
        if first_parse_failed {
            println!("❌ could not parse {first_name} as an rsblob AST");
        }
        if second_parse_failed {
            println!("❌ could not parse {second_name} as an rsblob AST");
        }
        return false;
    };

    if let Some(output_path) = output_path {
        write_ast_outputs(output_path, &first_ast, &second_ast);
    }

    if first_ast == second_ast {
        println!("✔️ AST payload identical ({first_name} / {second_name})");
        return true;
    }

    println!("❌ AST payload difference ({first_name} vs {second_name})");
    print_ast_difference(&first_ast, &second_ast, first_name, second_name);
    false
}

fn write_ast_outputs(output_path: &str, first_ast: &str, second_ast: &str) {
    let first_output = format!("{output_path}.first");
    let second_output = format!("{output_path}.second");

    std::fs::write(&first_output, first_ast)
        .unwrap_or_else(|error| panic!("failed to write {first_output}: {error}"));
    std::fs::write(&second_output, second_ast)
        .unwrap_or_else(|error| panic!("failed to write {second_output}: {error}"));
}

fn print_ast_difference(first: &str, second: &str, first_name: &str, second_name: &str) {
    let first_lines: Vec<&str> = first.lines().collect();
    let second_lines: Vec<&str> = second.lines().collect();
    let offset = first_lines
        .iter()
        .zip(&second_lines)
        .position(|(first, second)| first != second)
        .or_else(|| {
            (first_lines.len() != second_lines.len())
                .then(|| first_lines.len().min(second_lines.len()))
        });

    let Some(offset) = offset else {
        return;
    };
    let start = offset.saturating_sub(2);
    let first_end = (offset + 3).min(first_lines.len());
    let second_end = (offset + 3).min(second_lines.len());

    println!("  first differing AST line: {}", offset + 1);
    for (index, line) in first_lines[start..first_end].iter().enumerate() {
        println!("  {first_name}:{}: {line}", start + index + 1);
    }
    for (index, line) in second_lines[start..second_end].iter().enumerate() {
        println!("  {second_name}:{}: {line}", start + index + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compare_bytes, compare_rsblob_ast, compare_rsblob_ast_with_output,
        compare_rsblob_bytes, first_difference, parsed_payload_ast,
    };
    use crate::parser::{
        BlobWriter, RsBlob, WithWriting,
        ast::{ByteCodeRef, CDateTime, CName, EnumDefinition, Enumerator, FunctionDefinition},
    };

    fn blob(version: &str, payload: &[u8]) -> Vec<u8> {
        let mut header = BlobWriter::default();
        header.write_u32(1);
        header.write_string("x64");
        header.write_string(version);
        header.write_bytes(&[0; 8]);
        header.write_string("Release");

        let header_len = header.len();
        let mut bytes = header.into_bytes();
        bytes.extend_from_slice(payload);
        let offset_index = bytes.len() - 4;
        bytes[offset_index..].copy_from_slice(&(header_len as u32).to_le_bytes());
        bytes
    }

    fn empty_blob(strings: &[&str]) -> Vec<u8> {
        let mut header = BlobWriter::default();
        header.write_u32(1);
        header.write_string("x64");
        header.write_string("1");
        header.write_bytes(&[0; 8]);
        header.write_string("Release");

        let mut bytes = header.into_bytes();
        // enums, structs, classes, functions, annotations, and import tables
        for _ in 0..12 {
            bytes.push(0);
        }

        let string_table_offset = bytes.len() as u32;
        bytes.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        for string in strings {
            let mut string_bytes = BlobWriter::default();
            string_bytes.write_string(string);
            bytes.extend_from_slice(&string_bytes.into_bytes());
        }
        bytes.extend_from_slice(&string_table_offset.to_le_bytes());
        bytes
    }

    fn payload(class_name_index: u8) -> [u8; 8] {
        [0x80, 0x80, 0x0a, class_name_index, 0, 0, 0, 0]
    }

    fn enumeration(name: u32, enumerators: Vec<(u32, i32)>) -> EnumDefinition {
        EnumDefinition {
            name: CName::new(name),
            enumerators: enumerators
                .into_iter()
                .map(|(name, value)| Enumerator {
                    name: CName::new(name),
                    value,
                })
                .collect(),
        }
    }

    fn blob_with_enums(strings: &[&str], enums: Vec<EnumDefinition>) -> Vec<u8> {
        blob_with_ast(strings, enums, Vec::new())
    }

    fn blob_with_ast(
        strings: &[&str],
        enums: Vec<EnumDefinition>,
        global_functions: Vec<FunctionDefinition>,
    ) -> Vec<u8> {
        RsBlob {
            content: String::new(),
            format_version: 1,
            build_platform: "x64".to_owned(),
            build_version: "1".to_owned(),
            timestamp: CDateTime { date: 0, time: 0 },
            build_config: "Release".to_owned(),
            string_table: strings.iter().map(|value| (*value).to_owned()).collect(),
            enums,
            structs: Vec::new(),
            classes: Vec::new(),
            global_functions,
            ext_replace_global_functions: Vec::new(),
            ext_replace_class_functions: Vec::new(),
            ext_add_functions: Vec::new(),
            ext_wrap_functions: Vec::new(),
            ext_add_properties: Vec::new(),
            import_type_table: Vec::new(),
            import_property_table: Vec::new(),
            import_function_table: Vec::new(),
        }
        .to_bytes()
    }

    fn function_with_name_const(name: u32, class: u32, value: u32) -> FunctionDefinition {
        FunctionDefinition {
            name: CName::new(name),
            override_class: CName::new(class),
            flags: 0,
            return_type: None,
            parameters: Vec::new(),
            locals: Vec::new(),
            // runtime_size = 2, followed by NameConst and a one-byte CName.
            bytecode: ByteCodeRef::new(vec![2, 0, 0, 0, 8, value as u8]),
        }
    }

    #[test]
    fn finds_same_length_byte_difference() {
        assert_eq!(
            first_difference(&[0x10, 0x20, 0x30], &[0x10, 0x21, 0x30]),
            Some(1)
        );
    }

    #[test]
    fn finds_length_difference_after_common_prefix() {
        assert_eq!(first_difference(&[1, 2], &[1, 2, 3]), Some(2));
        assert_eq!(first_difference(&[1, 2, 3], &[1, 2]), Some(2));
    }

    #[test]
    fn returns_none_for_identical_bytes() {
        assert_eq!(first_difference(&[1, 2, 3], &[1, 2, 3]), None);
    }

    #[test]
    fn compare_ignores_headers_with_different_lengths() {
        let first = blob("1", &payload(0x0b));
        let second = blob("1090143", &payload(0x0b));

        assert!(compare_rsblob_bytes(&first, &second, "first", "second"));
    }

    #[test]
    fn compare_still_detects_payload_differences() {
        let first = blob("1", &payload(0x0b));
        let second = blob("1090143", &payload(0x34));

        assert!(!compare_rsblob_bytes(&first, &second, "first", "second"));
    }

    #[test]
    fn raw_comparison_remains_strict_about_headers() {
        let first = blob("1", &payload(0x0b));
        let second = blob("2", &payload(0x0b));

        assert!(!compare_bytes(&first, &second, "first", "second"));
    }

    #[test]
    fn parsed_ast_distinguishes_string_tables() {
        let first = empty_blob(&["first"]);
        let second = empty_blob(&["second"]);

        let first_ast = parsed_payload_ast(&first).expect("first blob should parse");
        let second_ast = parsed_payload_ast(&second).expect("second blob should parse");
        assert_ne!(first_ast, second_ast);
        assert!(!compare_rsblob_bytes(&first, &second, "first", "second"));
    }

    #[test]
    fn ast_comparison_ignores_definition_and_string_table_order() {
        let first = blob_with_enums(
            &["EnumA", "EnumB", "OneA", "OneB"],
            vec![
                enumeration(0, vec![(2, 1), (3, 2)]),
                enumeration(1, vec![(2, 3), (3, 4)]),
            ],
        );
        let second = blob_with_enums(
            &["OneB", "EnumB", "OneA", "EnumA"],
            vec![
                enumeration(1, vec![(0, 4), (2, 3)]),
                enumeration(3, vec![(0, 2), (2, 1)]),
            ],
        );

        assert_ne!(first, second);
        assert_eq!(
            parsed_payload_ast(&first).expect("first blob should parse"),
            parsed_payload_ast(&second).expect("second blob should parse")
        );
        assert!(compare_rsblob_ast(&first, &second, "first", "second"));
    }

    #[test]
    fn ast_comparison_resolves_bytecode_names() {
        let first = blob_with_ast(
            &["Function", "Class", "Name"],
            Vec::new(),
            vec![function_with_name_const(0, 1, 2)],
        );
        let second = blob_with_ast(
            &["Name", "Class", "Function"],
            Vec::new(),
            vec![function_with_name_const(2, 1, 0)],
        );

        assert_ne!(first, second);
        assert!(compare_rsblob_ast(&first, &second, "first", "second"));
    }

    #[test]
    fn ast_comparison_detects_definition_changes() {
        let first = blob_with_enums(
            &["EnumA", "OneA"],
            vec![enumeration(0, vec![(1, 1)])],
        );
        let second = blob_with_enums(
            &["EnumA", "OneA"],
            vec![enumeration(0, vec![(1, 2)])],
        );

        assert!(!compare_rsblob_ast(&first, &second, "first", "second"));
    }

    #[test]
    fn ast_output_writes_first_and_second_files() {
        let first = blob_with_enums(
            &["EnumA", "OneA"],
            vec![enumeration(0, vec![(1, 1)])],
        );
        let second = blob_with_enums(
            &["EnumA", "OneA"],
            vec![enumeration(0, vec![(1, 2)])],
        );
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time should be after the Unix epoch")
            .as_nanos();
        let output = std::env::temp_dir().join(format!(
            "tw3-compare-ast-output-{}-{unique}",
            std::process::id()
        ));
        let output = output.to_string_lossy().into_owned();
        let first_output = format!("{output}.first");
        let second_output = format!("{output}.second");

        assert!(!compare_rsblob_ast_with_output(
            &first,
            &second,
            "first",
            "second",
            Some(&output),
        ));
        assert_eq!(
            std::fs::read_to_string(&first_output).expect("first output should be written"),
            parsed_payload_ast(&first).expect("first blob should parse")
        );
        assert_eq!(
            std::fs::read_to_string(&second_output).expect("second output should be written"),
            parsed_payload_ast(&second).expect("second blob should parse")
        );

        std::fs::remove_file(first_output).expect("first output should be removable");
        std::fs::remove_file(second_output).expect("second output should be removable");
    }

    #[test]
    fn bytecode_debug_uses_instruction_ast() {
        // runtime_size = 1, followed by the Assign opcode.
        let bytecode = crate::parser::ast::ByteCodeRef::new(vec![1, 0, 0, 0, 13]);
        let debug = format!("{:#?}", bytecode);

        assert!(debug.contains("instructions"));
        assert!(debug.contains("Assign"));
    }

    #[test]
    fn parsed_ast_rejects_invalid_blobs() {
        assert!(parsed_payload_ast(&[0xff, 0x00, 0x01]).is_none());

        let mut invalid_offset = blob("1", &payload(0x0b));
        let offset_index = invalid_offset.len() - 4;
        invalid_offset[offset_index..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parsed_payload_ast(&invalid_offset).is_none());
    }
}
