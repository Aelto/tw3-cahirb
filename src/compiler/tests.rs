use std::path::{Path, PathBuf};

use super::{
    ast::{
        Expr, ExprKind, FunctionDecl, FunctionSpecifiers, Item, Stmt, StmtKind, TypeRef,
    },
    codegen::{
        builder::{BytecodeBuilder, Slot},
        CompiledBody, compile_body, Wrap,
    },
    parser::parse_source,
    symbols::{Symbols, Type},
    tables::{BlobTables, TypeKind},
    SourceFile,
};
use crate::parser::ast::{FunctionDefinition, FunctionRef, ImportTypeRef, Op};
use crate::parser::RsBlob;

fn type_ref(name: &str) -> TypeRef {
    TypeRef {
        name: name.to_owned(),
        args: Vec::new(),
    }
}

fn int_expr(value: i64) -> Expr {
    Expr {
        kind: ExprKind::Int(value),
        line: 1,
    }
}

fn bool_expr(value: bool) -> Expr {
    Expr {
        kind: ExprKind::Bool(value),
        line: 1,
    }
}

fn statement(kind: StmtKind) -> Stmt {
    Stmt { kind, line: 1 }
}

fn function_with_body(body: Vec<Stmt>) -> FunctionDecl {
    FunctionDecl {
        name: "testFunction".to_owned(),
        specifiers: FunctionSpecifiers::default(),
        params: Vec::new(),
        return_type: Some(type_ref("int")),
        body: Some(body),
        annotation: None,
        line: 1,
    }
}

fn symbols_for_file(file: &SourceFile) -> super::CompileResult<Symbols> {
    let mut symbols = Symbols::default();
    symbols.add_type_names(std::slice::from_ref(file));
    symbols.add_members(std::slice::from_ref(file))?;
    Ok(symbols)
}

fn compile_named_function_result(
    source: &str,
    name: &str,
) -> super::CompileResult<(CompiledBody, BlobTables)> {
    let file = SourceFile::new("test.ws", parse_source(source, false)?);
    let symbols = symbols_for_file(&file)?;
    let decl = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(decl) if decl.name == name => Some(decl),
            _ => None,
        })
        .ok_or_else(|| super::Diagnostic::new(format!("function {name} not found")))?;
    let mut tables = BlobTables::default();
    let compiled = compile_body(&symbols, &mut tables, decl, None, Wrap::None)?;
    Ok((compiled, tables))
}

fn compile_source_function_result(
    source: &str,
) -> super::CompileResult<(CompiledBody, BlobTables)> {
    compile_named_function_result(source, "testFunction")
}

fn assemble_source_result(source: &str) -> super::CompileResult<RsBlob> {
    let file = SourceFile::new("test.ws", parse_source(source, false)?);
    let symbols = symbols_for_file(&file)?;
    super::assemble::assemble(&symbols, std::slice::from_ref(&file))
}

fn return_type_name(blob: &RsBlob, function: &FunctionDefinition) -> Option<String> {
    function
        .return_type
        .as_ref()
        .map(|property| blob.string_table[property.type_name.string_index() as usize].clone())
}

fn local_var_names(compiled: &CompiledBody, tables: &BlobTables) -> Vec<String> {
    compiled
        .instructions
        .iter()
        .filter_map(|instruction| match &instruction.op {
            Op::LocalVar { name } => Some(tables.strings[name.0.string_index() as usize].clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn parses_declarations_and_nested_statements() {
    let source = r#"
        enum Color { Red, Green = 4, Blue }
        class Example extends Base {
            var count: int = 1;
            function getValue(flag: bool): int {
                if (flag) { return 1; } else { return 0; }
            }
        }
        function globalFunction(value: int): int { return value; }
    "#;

    let items = parse_source(source, false).expect("source should parse");
    assert_eq!(items.len(), 3);

    match &items[0] {
        Item::Enum(decl) => {
            assert_eq!(decl.name, "Color");
            assert_eq!(decl.members.len(), 3);
        }
        other => panic!("expected enum, got {other:?}"),
    }

    match &items[1] {
        Item::Class(decl) => {
            assert_eq!(decl.name, "Example");
            assert_eq!(decl.parent.as_deref(), Some("Base"));
            assert_eq!(decl.fields.len(), 1);
            assert_eq!(decl.methods.len(), 1);
            let body = decl.methods[0].body.as_ref().expect("body should be present");
            assert!(matches!(body[0].kind, StmtKind::If(..)));
        }
        other => panic!("expected class, got {other:?}"),
    }

    assert!(matches!(&items[2], Item::Function(decl) if decl.name == "globalFunction"));
}

#[test]
fn resolves_nested_array_and_map_types() {
    let symbols = Symbols::default();
    let array = TypeRef {
        name: "array".to_owned(),
        args: vec![type_ref("int")],
    };
    assert!(matches!(
        symbols.resolve(&array).expect("array type should resolve"),
        Type::Array { .. }
    ));

    let map = TypeRef {
        name: "map".to_owned(),
        args: vec![type_ref("string"), type_ref("int")],
    };
    assert!(matches!(
        symbols.resolve(&map).expect("map type should resolve"),
        Type::Map { .. }
    ));
}

#[test]
fn compiles_a_return_and_finalizes_instruction_offsets() {
    let decl = function_with_body(vec![statement(StmtKind::Return(Some(int_expr(1))))]);
    let mut tables = BlobTables::default();
    let compiled = compile_body(
        &Symbols::default(),
        &mut tables,
        &decl,
        None,
        Wrap::None,
    )
    .expect("simple return should compile");

    assert!(!compiled.instructions.is_empty());
    assert!(compiled.locals.is_empty());
    assert!(compiled
        .instructions
        .iter()
        .any(|instruction| matches!(instruction.op, Op::Return)));

    let mut expected_offset = 0;
    for instruction in &compiled.instructions {
        assert_eq!(instruction.offset, expected_offset);
        expected_offset += instruction.op.runtime_size();
    }
}

#[test]
fn finalizes_conditional_fixups() {
    let then_branch = statement(StmtKind::Expr(int_expr(1)));
    let decl = function_with_body(vec![statement(StmtKind::If(
        bool_expr(true),
        Box::new(then_branch),
        None,
    ))]);
    let mut tables = BlobTables::default();
    let compiled = compile_body(
        &Symbols::default(),
        &mut tables,
        &decl,
        None,
        Wrap::None,
    )
    .expect("conditional should compile");

    let skip_offset = compiled
        .instructions
        .iter()
        .find_map(|instruction| match &instruction.op {
            Op::JumpIfFalse { skip_offset } => Some(*skip_offset),
            _ => None,
        })
        .expect("conditional should contain a jump");
    assert!(skip_offset > 0, "fixup should point beyond the jump");
}

#[test]
fn assembles_enum_definitions() {
    let file = SourceFile {
        path: PathBuf::from("enum_test.ws"),
        items: vec![Item::Enum(super::ast::EnumDecl {
            name: "Color".to_owned(),
            members: vec![
                ("Red".to_owned(), None),
                ("Green".to_owned(), Some(4)),
            ],
        })],
    };

    let blob = super::assemble::assemble(&Symbols::default(), &[file])
        .expect("enum-only source should assemble");
    assert_eq!(blob.enums.len(), 1);
    assert_eq!(blob.enums[0].enumerators.len(), 2);
}

#[test]
fn operand_layout_matches_fixup_field_ends() {
    let jump = Op::Jump { skip_offset: 0 };
    assert_eq!(jump.operand_field_end("skip_offset"), Some(3));

    let conditional = Op::Conditional {
        select_offset: 0,
        skip_offset: 0,
    };
    assert_eq!(conditional.operand_field_end("select_offset"), Some(3));
    assert_eq!(conditional.operand_field_end("skip_offset"), Some(5));

    let switch_label = Op::SwitchLabel {
        next_label_offset: 0,
        expr_skip_offset: 0,
    };
    assert_eq!(switch_label.operand_field_end("next_label_offset"), Some(3));
    assert_eq!(switch_label.operand_field_end("expr_skip_offset"), Some(5));

    let switch = Op::Switch {
        expr_type: ImportTypeRef { index: 0 },
        skip_offset: 0,
    };
    assert_eq!(switch.operand_field_end("skip_offset"), Some(11));
}

fn finish_fixup(op: Op, slot: Slot) -> (Op, usize) {
    let runtime_size = op.runtime_size();
    let mut builder = BytecodeBuilder::new();
    let instruction = builder.emit(op);
    let label = builder.label();
    builder.jump_to(instruction, slot, label);
    builder.emit(Op::Nop);
    builder.place(label);

    let mut instructions = builder.finish().expect("fixup should finalize");
    assert_eq!(instructions.len(), 2);
    (instructions.remove(0).op, runtime_size)
}

#[test]
fn builder_finalizes_jump_switch_and_unsigned_fixups() {
    let (op, _) = finish_fixup(Op::Jump { skip_offset: 0 }, Slot::First);
    assert!(matches!(op, Op::Jump { skip_offset: 1 }));

    let (op, _) = finish_fixup(
        Op::Switch {
            expr_type: ImportTypeRef { index: 0 },
            skip_offset: 0,
        },
        Slot::First,
    );
    assert!(matches!(op, Op::Switch { skip_offset: 1, .. }));

    let (op, size) = finish_fixup(Op::Context { skip_offset: 0 }, Slot::First);
    let expected = (size - 2) as u16;
    assert!(matches!(op, Op::Context { skip_offset } if skip_offset == expected));

    let (op, size) = finish_fixup(
        Op::FinalFunc {
            skip_offset: 0,
            source_line: 0,
            function: FunctionRef::CurrentFunction,
        },
        Slot::First,
    );
    let expected = (size - 2) as u16;
    assert!(matches!(op, Op::FinalFunc { skip_offset, .. } if skip_offset == expected));
}

#[test]
fn builder_finalizes_named_conditional_and_switch_label_fields() {
    let (op, _) = finish_fixup(
        Op::Conditional {
            select_offset: 0,
            skip_offset: 0,
        },
        Slot::First,
    );
    assert!(matches!(
        op,
        Op::Conditional {
            select_offset: 3,
            skip_offset: 0
        }
    ));

    let (op, _) = finish_fixup(
        Op::Conditional {
            select_offset: 0,
            skip_offset: 0,
        },
        Slot::Second,
    );
    assert!(matches!(
        op,
        Op::Conditional {
            select_offset: 0,
            skip_offset: 1
        }
    ));

    let (op, _) = finish_fixup(
        Op::SwitchLabel {
            next_label_offset: 0,
            expr_skip_offset: 0,
        },
        Slot::First,
    );
    assert!(matches!(
        op,
        Op::SwitchLabel {
            next_label_offset: 3,
            expr_skip_offset: 0
        }
    ));

    let (op, _) = finish_fixup(
        Op::SwitchLabel {
            next_label_offset: 0,
            expr_skip_offset: 0,
        },
        Slot::Second,
    );
    assert!(matches!(
        op,
        Op::SwitchLabel {
            next_label_offset: 0,
            expr_skip_offset: 1
        }
    ));
}

fn temp_directory(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "tw3-cahirb-{label}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("temporary directory should be created");
    path
}

fn write_test_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("test file parent should be created");
    }
    std::fs::write(path, contents).expect("test file should be written");
}

#[test]
fn diagnostics_preserve_locations_and_convert_strings() {
    fn assert_error<E: std::error::Error>(_: &E) {}

    let error = super::Diagnostic::at_line(7, "bad token").with_path("bad.ws");
    assert_eq!(error.path, Some(PathBuf::from("bad.ws")));
    assert_eq!(error.line, Some(7));
    assert_eq!(error.source_path(), Some(Path::new("bad.ws")));
    assert_eq!(error.source_line(), Some(7));
    assert_eq!(error.to_string(), "bad.ws:7: bad token");
    assert_error(&error);

    let from_string = super::CompileError::from(String::from("plain error"));
    let from_str = super::CompileError::from("plain error");
    assert_eq!(from_string.to_string(), "plain error");
    assert_eq!(from_str, from_string);

    let result: super::CompileResult<()> = Err(String::from("plain error").into());
    assert!(result.is_err());

    let lexer_error = super::lexer::tokenize("\n$")
        .err()
        .expect("invalid character should fail lexing");
    assert_eq!(lexer_error.line, Some(2));

    let combined = super::Diagnostic::from_diagnostics(vec![
        super::Diagnostic::at_line(1, "first").with_path("first.ws"),
        super::Diagnostic::at_line(2, "second").with_path("second.ws"),
    ]);
    assert!(combined.to_string().contains("first.ws:1: first"));
    assert!(combined.to_string().contains("second.ws:2: second"));
}

#[test]
fn script_parser_adds_path_and_line_to_diagnostics() {
    let temp = temp_directory("parser-diagnostic");
    let scripts = temp.join("scripts");
    let vanilla = temp.join("vanilla");
    std::fs::create_dir_all(&vanilla).expect("vanilla directory should be created");
    let bad_path = scripts.join("bad.ws");
    write_test_file(&bad_path, "\n\n@");

    let script_roots = vec![scripts];
    let vanilla_roots = vec![vanilla];
    let rtti_dump = temp.join("rtti.xml");
    let input = super::CompileInput {
        script_roots: &script_roots,
        vanilla_roots: &vanilla_roots,
        rtti_dump: &rtti_dump,
    };

    let error = super::script_parsing::parse_scripts(&input)
        .err()
        .expect("invalid script should fail");
    assert_eq!(error.path.as_deref(), Some(bad_path.as_path()));
    assert_eq!(error.line, Some(3));
    assert!(error.to_string().contains("bad.ws:3"));

    std::fs::remove_dir_all(temp).expect("temporary directory should be removed");
}

#[test]
fn script_parsing_returns_sorted_named_source_sets() {
    let temp = temp_directory("source-set-order");
    let scripts = temp.join("scripts");
    let vanilla = temp.join("vanilla");
    write_test_file(&scripts.join("z.ws"), "enum Zed {}");
    write_test_file(&scripts.join("a.ws"), "enum Alpha {}");
    write_test_file(&scripts.join("nested/m.ws"), "enum Middle {}");
    write_test_file(&vanilla.join("z.ws"), "enum VanillaZed {}");
    write_test_file(&vanilla.join("a.ws"), "enum VanillaAlpha {}");

    let script_roots = vec![scripts.clone()];
    let vanilla_roots = vec![vanilla.clone()];
    let rtti_dump = temp.join("rtti.xml");
    let input = super::CompileInput {
        script_roots: &script_roots,
        vanilla_roots: &vanilla_roots,
        rtti_dump: &rtti_dump,
    };

    let parsed: super::ParsedScripts = super::script_parsing::parse_scripts(&input)
        .expect("valid source sets should parse");
    let mod_paths = parsed
        .mod_files
        .iter()
        .map(|file| file.path.clone())
        .collect::<Vec<_>>();
    let vanilla_paths = parsed
        .vanilla_files
        .iter()
        .map(|file| file.path.clone())
        .collect::<Vec<_>>();

    assert_eq!(
        mod_paths,
        vec![
            scripts.join("a.ws"),
            scripts.join("nested/m.ws"),
            scripts.join("z.ws"),
        ]
    );
    assert_eq!(
        vanilla_paths,
        vec![vanilla.join("a.ws"), vanilla.join("z.ws")]
    );

    std::fs::remove_dir_all(temp).expect("temporary directory should be removed");
}

#[test]
fn script_iterator_reports_traversal_errors() {
    let temp = temp_directory("traversal-error");
    let missing = temp.join("missing");
    let error = super::ScriptIterator::new(vec![missing.clone()])
        .err()
        .expect("missing directory should fail");

    assert_eq!(error.path.as_deref(), Some(missing.as_path()));
    assert!(error.to_string().contains("failed to read directory"));

    std::fs::remove_dir_all(temp).expect("temporary directory should be removed");
}

#[test]
fn rtti_diagnostics_include_dump_location() {
    let temp = temp_directory("rtti-diagnostic");
    let path = temp.join("rtti.xml");
    write_test_file(
        &path,
        "<class Name=\"Base\">\n<property Name=\"value\">\n",
    );

    let error = super::rtti::load(&path)
        .err()
        .expect("malformed RTTI should fail");
    assert_eq!(error.path.as_deref(), Some(path.as_path()));
    assert_eq!(error.line, Some(2));
    assert!(error.to_string().contains("property without Type"));

    write_test_file(&path, "</function>\n");
    let error = super::rtti::load(&path)
        .err()
        .expect("unmatched RTTI closing tag should fail");
    assert_eq!(error.path.as_deref(), Some(path.as_path()));
    assert_eq!(error.line, Some(1));
    assert!(error.to_string().contains("unexpected closing function tag"));

    std::fs::remove_dir_all(temp).expect("temporary directory should be removed");
}

#[test]
fn symbol_diagnostics_include_source_context() {
    let mut decl = function_with_body(Vec::new());
    decl.return_type = Some(TypeRef {
        name: "array".to_owned(),
        args: Vec::new(),
    });
    decl.line = 9;
    let file = SourceFile {
        path: PathBuf::from("bad-symbol.ws"),
        items: vec![Item::Function(decl)],
    };
    let mut symbols = Symbols::default();

    let error = symbols
        .add_members(&[file])
        .err()
        .expect("invalid symbol type should fail");
    assert_eq!(error.path, Some(PathBuf::from("bad-symbol.ws")));
    assert_eq!(error.line, Some(9));
    assert!(error.to_string().contains("array without element type"));
}

#[test]
fn assembler_returns_diagnostics_instead_of_a_partial_blob() {
    let mut decl = function_with_body(vec![statement(StmtKind::Expr(Expr {
        kind: ExprKind::Ident("missing".to_owned()),
        line: 12,
    }))]);
    decl.line = 12;
    let file = SourceFile {
        path: PathBuf::from("bad.ws"),
        items: vec![Item::Function(decl)],
    };

    let error = super::assemble::assemble(&Symbols::default(), &[file])
        .err()
        .expect("invalid function body should fail assembly");
    assert_eq!(error.path, Some(PathBuf::from("bad.ws")));
    assert_eq!(error.line, Some(12));
    assert!(error.to_string().contains("unknown identifier"));
}

#[test]
fn float_default_values_keep_literal_suffix() {
    let blob = assemble_source_result(
        r#"
            class Example {
                default lower = 1.0f;
                default upper = 2.0F;
            }
        "#,
    )
    .expect("float defaults should assemble");

    let values = blob.classes[0]
        .default_values
        .iter()
        .map(|definition| definition.value.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(values, vec!["1.0f", "2.0F"]);
}

#[test]
fn cguid_uses_simple_import_type_kind() {
    let mut tables = BlobTables::default();
    let symbols = Symbols::default();

    let guid = tables.import_type(&Type::Primitive("CGUID".to_owned()), &symbols);
    assert_eq!(
        tables.import_types[guid.index as usize].kind,
        TypeKind::Simple as u32
    );

    let uint64 = tables.import_type(&Type::Primitive("Uint64".to_owned()), &symbols);
    assert_eq!(
        tables.import_types[uint64.index as usize].kind,
        TypeKind::Fundamental as u32
    );
}

#[test]
fn function_signatures_share_explicit_and_default_returns() {
    let source = r#"
        function globalDefault() {}
        function globalExplicit(): int {}
        event globalEvent() {}
        event globalEventExplicit(): string {}
        class Example {
            function methodDefault() {}
            function methodExplicit(): int {}
            event methodEvent() {}
            event methodEventExplicit(): bool {}
        }
    "#;
    let file = SourceFile::new("signatures.ws", parse_source(source, false).unwrap());
    let symbols = symbols_for_file(&file).expect("signatures should resolve");

    assert_eq!(symbols.functions["globalDefault"].return_type, Type::Void);
    assert_eq!(symbols.functions["globalExplicit"].return_type, Type::Int);
    assert_eq!(symbols.functions["globalEvent"].return_type, Type::Bool);
    assert_eq!(
        symbols.functions["globalEventExplicit"].return_type,
        Type::String
    );
    let methods = &symbols.classes["Example"].methods;
    assert_eq!(methods["methodDefault"].return_type, Type::Void);
    assert_eq!(methods["methodExplicit"].return_type, Type::Int);
    assert_eq!(methods["methodEvent"].return_type, Type::Bool);
    assert_eq!(methods["methodEventExplicit"].return_type, Type::Bool);

    let blob = assemble_source_result(source).expect("signatures should assemble");
    let global_returns = blob
        .global_functions
        .iter()
        .map(|function| return_type_name(&blob, function))
        .collect::<Vec<_>>();
    assert_eq!(
        global_returns,
        vec![
            None,
            Some("Int32".to_owned()),
            Some("Bool".to_owned()),
            Some("String".to_owned())
        ]
    );

    let method_returns = blob.classes[0]
        .functions
        .iter()
        .map(|function| return_type_name(&blob, function))
        .collect::<Vec<_>>();
    assert_eq!(
        method_returns,
        vec![
            None,
            Some("Int32".to_owned()),
            Some("Bool".to_owned()),
            Some("Bool".to_owned())
        ]
    );
}

#[test]
fn nested_locals_shadow_without_changing_outer_bindings() {
    let source = r#"
        function testFunction() {
            var value: int = 1;
            {
                var value: string = "nested";
                value = "updated";
            }
            value = 2;
        }
    "#;
    let (compiled, tables) =
        compile_source_function_result(source).expect("nested shadowing should compile");

    assert_eq!(compiled.locals.len(), 2);
    assert_eq!(compiled.locals[0].1, Type::Int);
    assert_eq!(compiled.locals[1].1, Type::String);
    assert_ne!(compiled.locals[0].0, compiled.locals[1].0);
    assert_eq!(
        local_var_names(&compiled, &tables),
        vec![
            compiled.locals[0].0.clone(),
            compiled.locals[1].0.clone(),
            compiled.locals[1].0.clone(),
            compiled.locals[0].0.clone(),
        ]
    );
}

#[test]
fn sibling_scopes_can_reuse_a_local_name() {
    let source = r#"
        function testFunction(flag: bool) {
            if (flag) {
                var item: int = 1;
                item = 2;
            } else {
                var item: string = "else";
                item = "updated";
            }
        }
    "#;
    let (compiled, tables) =
        compile_source_function_result(source).expect("sibling scopes should compile");

    assert_eq!(compiled.locals.len(), 2);
    assert_eq!(compiled.locals[0].1, Type::Int);
    assert_eq!(compiled.locals[1].1, Type::String);
    assert_ne!(compiled.locals[0].0, compiled.locals[1].0);
    assert_eq!(
        local_var_names(&compiled, &tables),
        vec![
            compiled.locals[0].0.clone(),
            compiled.locals[0].0.clone(),
            compiled.locals[1].0.clone(),
            compiled.locals[1].0.clone(),
        ]
    );
}

#[test]
fn duplicate_locals_in_one_scope_are_diagnosed() {
    let error = compile_source_function_result(
        "function testFunction() { var value: int; var value: string; }",
    )
    .err()
    .expect("same-scope duplicate should fail");
    assert!(error.to_string().contains("duplicate declaration 'value'"));

    let error = compile_source_function_result(
        "function testFunction() { { var value: int; var value: string; } }",
    )
    .err()
    .expect("nested same-scope duplicate should fail");
    assert!(error.to_string().contains("duplicate declaration 'value'"));
}

#[test]
fn nested_locals_may_shadow_parameters_but_outer_duplicates_cannot() {
    let source = r#"
        function testFunction(value: int) {
            {
                var value: string = "nested";
                value = "updated";
            }
            value = 1;
        }
    "#;
    let (compiled, tables) =
        compile_source_function_result(source).expect("nested parameter shadowing should compile");
    assert_eq!(compiled.locals.len(), 1);
    assert_eq!(compiled.locals[0].1, Type::String);
    assert_eq!(
        local_var_names(&compiled, &tables),
        vec![compiled.locals[0].0.clone(), compiled.locals[0].0.clone()]
    );

    let error =
        compile_source_function_result("function testFunction(value: int) { var value: string; }")
            .err()
            .expect("parameter/body duplicate should fail");
    assert!(error.to_string().contains("duplicate declaration 'value'"));
}

#[test]
fn normal_calls_validate_required_optional_and_extra_arguments() {
    let missing = compile_named_function_result(
        r#"
            function callee(required: int, optional maybe: string) {}
            function caller() { callee(); }
        "#,
        "caller",
    )
    .err()
    .expect("missing required argument should fail");
    assert!(
        missing.to_string().contains("missing required argument"),
        "{missing:?}"
    );

    let extra = compile_named_function_result(
        r#"
            function callee(required: int, optional maybe: string) {}
            function caller() { callee(1, "x", true); }
        "#,
        "caller",
    )
    .err()
    .expect("extra argument should fail");
    assert!(extra.to_string().contains("too many arguments"));

    compile_named_function_result(
        r#"
            function callee(required: int, optional maybe: string) {}
            function caller() {
                callee(1);
                callee(1,);
            }
        "#,
        "caller",
    )
    .expect("omitted optional parameters should compile");

    compile_named_function_result(
        r#"
            function callee(optional maybe: int, required: string) {}
            function caller() { callee(, "x"); }
        "#,
        "caller",
    )
    .expect("an optional hole should preserve the required argument position");
}

#[test]
fn constructors_allow_omitted_trailing_field_arguments() {
    let compile = |call: &str| {
        compile_named_function_result(
            &format!(
                r#"
                    struct Pair {{ var first: int; var second: string; }}
                    function caller() {{ {call}; }}
                "#
            ),
            "caller",
        )
    };

    let (compiled, _) =
        compile("Pair(1, \"x\")").expect("full constructor arguments should compile");
    assert!(
        compiled
            .instructions
            .iter()
            .any(|instruction| { matches!(instruction.op, Op::Constructor { num_params: 2, .. }) })
    );

    let (compiled, _) = compile("Pair(1)").expect("partial constructor arguments should compile");
    assert!(
        compiled
            .instructions
            .iter()
            .any(|instruction| { matches!(instruction.op, Op::Constructor { num_params: 1, .. }) })
    );

    let (compiled, _) = compile("Pair()").expect("empty constructor arguments should compile");
    assert!(
        compiled
            .instructions
            .iter()
            .any(|instruction| { matches!(instruction.op, Op::Constructor { num_params: 0, .. }) })
    );

    let omitted = compile("Pair(1,)")
        .err()
        .expect("an explicitly omitted constructor field should fail");
    assert!(omitted.to_string().contains("missing required argument"));

    let extra = compile("Pair(1, \"x\", true)")
        .err()
        .expect("extra constructor field should fail");
    assert!(extra.to_string().contains("too many arguments"));
}

#[test]
fn fixed_array_and_map_methods_use_the_shared_arity_checks() {
    let error = compile_source_function_result(
        "function testFunction() { var values: array<int>; values.PushBack(); }",
    )
    .err()
    .expect("missing array argument should fail");
    assert!(error.to_string().contains("expected 1 arguments, got 0"));

    let error = compile_source_function_result(
        "function testFunction() { var values: map<string, int>; values.Contains(1, 2); }",
    )
    .err()
    .expect("extra map argument should fail");
    assert!(error.to_string().contains("too many arguments"));
}

#[test]
fn symbol_inheritance_rejects_cycles_and_self_parents() {
    let cycle = SourceFile::new(
        "cycle.ws",
        parse_source("class A extends B {} class B extends A {}", false).unwrap(),
    );
    let mut symbols = Symbols::default();
    symbols.add_type_names(std::slice::from_ref(&cycle));
    let error = symbols
        .validate_inheritance()
        .err()
        .expect("inheritance cycle should fail");
    assert!(error.to_string().contains("inheritance cycle"));

    let self_parent = SourceFile::new(
        "self.ws",
        parse_source("class A extends A {}", false).unwrap(),
    );
    let mut symbols = Symbols::default();
    symbols.add_type_names(std::slice::from_ref(&self_parent));
    let error = symbols
        .validate_inheritance()
        .err()
        .expect("self-parent should fail");
    assert!(error.to_string().contains("cannot inherit from itself"));
}

#[test]
fn assembly_class_order_reports_cycles_and_self_parents() {
    let error = assemble_source_result("class A extends B {} class B extends A {}")
        .err()
        .expect("assembly should not drop a cyclic class");
    assert!(error.to_string().contains("inheritance cycle"));
    assert_eq!(error.path, Some(PathBuf::from("test.ws")));

    let error = assemble_source_result("class A extends A {}")
        .err()
        .expect("assembly should diagnose a self-parent");
    assert!(error.to_string().contains("cannot inherit from itself"));
}

#[test]
fn rtti_property_inheritance_walk_is_cycle_safe() {
    use super::rtti::{Rtti, RttiClass};

    // Override both symbol classes with acyclic script declarations. This
    // ensures the RTTI-only graph, rather than symbol validation, is exercised.
    let file = SourceFile::new(
        "rtti-cycle.ws",
        parse_source("class A {} class B {}", false).unwrap(),
    );
    let mut symbols = symbols_for_file(&file).expect("script symbols should resolve");
    let rtti = Rtti {
        classes: vec![
            RttiClass {
                name: "A".to_owned(),
                base: Some("B".to_owned()),
                properties: vec![("value".to_owned(), "int".to_owned())],
            },
            RttiClass {
                name: "B".to_owned(),
                base: Some("A".to_owned()),
                properties: Vec::new(),
            },
        ],
        ..Default::default()
    };
    symbols.add_rtti_classes(&rtti);
    let error = symbols
        .add_rtti_properties(&rtti)
        .err()
        .expect("RTTI cycle should fail");
    assert!(error.to_string().contains("RTTI inheritance cycle"));

    let property_free = Rtti {
        classes: vec![
            RttiClass {
                name: "A".to_owned(),
                base: Some("B".to_owned()),
                properties: Vec::new(),
            },
            RttiClass {
                name: "B".to_owned(),
                base: Some("A".to_owned()),
                properties: Vec::new(),
            },
        ],
        ..Default::default()
    };
    let error = symbols
        .add_rtti_properties(&property_free)
        .err()
        .expect("property-free RTTI cycles should also fail");
    assert!(error.to_string().contains("RTTI inheritance cycle"));
}

#[test]
fn valid_inheritance_is_ordered_and_external_parents_are_roots() {
    let source = r#"
        class Child extends Base {}
        class Base { var value: int; }
        class ExternalChild extends VanillaBase {}
    "#;
    let file = SourceFile::new("valid-inheritance.ws", parse_source(source, false).unwrap());
    let symbols = symbols_for_file(&file).expect("valid symbols should resolve");
    symbols.validate_inheritance().expect("valid hierarchy");
    let field = symbols
        .find_field("Child", "value")
        .expect("inheritance lookup should be checked")
        .expect("inherited field should be found");
    assert_eq!(field.owner, "Base");

    let blob = assemble_source_result(source).expect("valid classes should assemble");
    let names = blob
        .classes
        .iter()
        .map(|class| blob.string_table[class.name.string_index() as usize].clone())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["Base", "Child", "ExternalChild"]);
}

#[test]
fn loop_and_switch_bodies_use_nested_scopes() {
    let source = r#"
        function testFunction(flag: bool) {
            var value: int = 0;
            while (flag) {
                var value: string = "loop";
                value = "updated";
                break;
            }
            switch (flag) {
                case true: {
                    var value: bool = true;
                    value = false;
                }
                default: {
                    var value: float = 1.0;
                }
            }
            value = 1;
        }
    "#;
    let (compiled, tables) =
        compile_source_function_result(source).expect("loop and switch scopes should compile");

    assert_eq!(
        compiled
            .locals
            .iter()
            .map(|local| local.1.clone())
            .collect::<Vec<_>>(),
        vec![Type::Int, Type::String, Type::Bool, Type::Float]
    );
    let names = compiled
        .locals
        .iter()
        .map(|local| local.0.clone())
        .collect::<Vec<_>>();
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len());
    assert_eq!(local_var_names(&compiled, &tables).last(), Some(&names[0]));
}

#[test]
fn constructor_parameter_count_cannot_wrap_u8() {
    let fields = (0..256)
        .map(|index| format!("var f{index}: int;"))
        .collect::<String>();
    let args = (0..256)
        .map(|index| index.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let source = format!("struct Huge {{ {fields} }} function caller() {{ Huge({args}); }}");
    let error = compile_named_function_result(&source, "caller")
        .err()
        .expect("256 constructor fields should not wrap num_params");
    assert!(error.to_string().contains("too many arguments (256)"));
}

#[test]
fn return_statements_match_signature_voidness() {
    let invalid = [
        ("function testFunction() { return 1; }", "value return in void function"),
        ("function testFunction(): void { return 1; }", "value return in void function"),
        ("function testFunction(): int { return; }", "bare return in non-void function"),
        ("event testFunction() { return; }", "bare return in non-void function"),
    ];
    for (source, expected) in invalid {
        let error = compile_source_function_result(source)
            .err()
            .expect("invalid return statement should fail");
        assert!(error.to_string().contains(expected), "{source}: {error}");
    }

    let valid = [
        "function testFunction() { return; }",
        "function testFunction(): void { return; }",
        "function testFunction(): int { return 1; }",
        "event testFunction() { return true; }",
        "event testFunction(): void { return; }",
        "event testFunction(): int { return 1; }",
    ];
    for source in valid {
        compile_source_function_result(source)
            .expect("return statement should match its signature");
    }
}

#[test]
fn initializer_resolves_outer_binding_before_shadow_is_installed() {
    let source = r#"
        function testFunction() {
            var value: int = 1;
            {
                var value: string = value;
            }
        }
    "#;
    let (compiled, tables) = compile_source_function_result(source)
        .expect("outer initializer binding should compile");
    let names = compiled.locals.iter().map(|local| local.0.clone()).collect::<Vec<_>>();

    assert!(compiled.instructions.iter().any(|instruction| {
        matches!(instruction.op, Op::IntToString)
    }));
    assert_eq!(
        local_var_names(&compiled, &tables),
        vec![names[0].clone(), names[1].clone(), names[0].clone()]
    );
}

#[test]
fn multi_name_declarations_install_after_initializers_and_reject_duplicates() {
    let source = r#"
        function testFunction() {
            var value: int = 1;
            {
                var value, other: string = value;
                value = "updated";
            }
        }
    "#;
    let (compiled, _) = compile_source_function_result(source)
        .expect("multi-name initializer should use outer bindings");
    assert_eq!(
        compiled.locals.iter().map(|local| local.1.clone()).collect::<Vec<_>>(),
        vec![Type::Int, Type::String, Type::String]
    );
    assert_eq!(
        compiled.instructions.iter().filter(|instruction| {
            matches!(instruction.op, Op::IntToString)
        }).count(),
        2
    );

    let error = compile_source_function_result(
        "function testFunction() { var value, value: int; }",
    )
    .err()
    .expect("duplicate names in one declaration should fail");
    assert!(error.to_string().contains("duplicate declaration 'value'"));
}

#[test]
fn switch_case_labels_use_enclosing_scope() {
    let source = r#"
        function testFunction() {
            var caseValue: int = 1;
            switch (caseValue) {
                case 1: var caseValue: string = "inner";
                case caseValue: {
                }
            }
        }
    "#;
    let (compiled, tables) = compile_source_function_result(source)
        .expect("case label should resolve in the enclosing scope");
    let names = compiled.locals.iter().map(|local| local.0.clone()).collect::<Vec<_>>();

    assert!(!compiled.instructions.iter().any(|instruction| {
        matches!(instruction.op, Op::StringToInt)
    }));
    assert_eq!(local_var_names(&compiled, &tables).last(), Some(&names[0]));
}

#[test]
fn wrap_and_replace_use_target_for_body_and_declaration_for_metadata() {
    let blob = assemble_source_result(
        r#"
            event Foo() {}
            @wrapMethod function Foo() { return wrappedMethod(); }
            function ReplaceTarget(): int {}
            @replaceMethod function ReplaceTarget(): int { return 1; }
        "#,
    )
    .expect("matching wrap and replace declarations should assemble");

    let wrapped = &blob.ext_wrap_functions[0];
    // Compiling the body uses the event target's Bool signature, but the
    // wrapper declaration itself has no return type in the emitted blob.
    assert_eq!(return_type_name(&blob, wrapped), None);
    assert_ne!(wrapped.flags & 0x20, 0);

    let replaced = &blob.ext_replace_global_functions[0];
    assert_eq!(return_type_name(&blob, replaced), Some("Int32".to_owned()));
}

#[test]
fn wrap_and_replace_plans_reject_target_signature_mismatches() {
    let sources = [
        "event Foo() {}\n@wrapMethod function Foo(): string {}",
        "function Foo(value: int): int {}\n@wrapMethod function Foo(value: string): int {}",
        "function Foo(): int {}\n@replaceMethod function Foo(): string {}",
    ];
    for source in sources {
        let error = assemble_source_result(source)
            .err()
            .expect("target signature mismatch should fail");
        assert!(error.to_string().contains("signature mismatch"), "{error}");
    }
}

#[test]
fn unannotated_global_events_emit_kind_flags() {
    let blob = assemble_source_result("event globalEvent() {}")
        .expect("global event should assemble");
    assert_ne!(blob.global_functions[0].flags & 0x20, 0);
}

#[test]
fn struct_inheritance_is_rejected_explicitly() {
    let file = SourceFile::new(
        "struct-inheritance.ws",
        parse_source(
            "struct Base { var value: int; } struct Child extends Base { var other: string; }",
            false,
        )
        .expect("struct inheritance should parse"),
    );
    let error = super::assemble::assemble(&Symbols::default(), std::slice::from_ref(&file))
        .err()
        .expect("unsupported struct inheritance should fail assembly");
    assert!(error.to_string().contains("struct inheritance is not supported"));
    assert_eq!(error.path, Some(PathBuf::from("struct-inheritance.ws")));

    let error = symbols_for_file(&file)
        .err()
        .expect("unsupported struct inheritance should fail symbol building");
    assert!(error.to_string().contains("struct inheritance is not supported"));
}
