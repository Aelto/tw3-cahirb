use std::path::{Path, PathBuf};

use super::{
    ast::{
        Expr, ExprKind, FunctionDecl, FunctionSpecifiers, Item, Stmt, StmtKind, TypeRef,
    },
    codegen::{
        builder::{BytecodeBuilder, Slot},
        compile_body, Wrap,
    },
    parser::parse_source,
    symbols::{Symbols, Type},
    tables::BlobTables,
    SourceFile,
};
use crate::parser::ast::{FunctionRef, ImportTypeRef, Op};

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
