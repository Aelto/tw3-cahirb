use std::path::PathBuf;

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
