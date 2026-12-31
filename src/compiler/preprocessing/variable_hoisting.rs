use super::super::ast::{FieldDecl, FunctionDecl, Stmt, StmtKind, SwitchItem};
use super::WithPreprocessing;

#[derive(Debug, Clone, Copy)]
pub struct PreprocessorVariableHoisting;

impl WithPreprocessing for PreprocessorVariableHoisting {
    fn function_declaration(self, function: &mut FunctionDecl) {
        let Some(body) = function.body.as_mut() else {
            return;
        };

        // Preprocessing is idempotent, including when an already transformed
        // AST is passed through the compiler again.
        if body
            .iter()
            .any(|statement| matches!(&statement.kind, StmtKind::HoistedVar { .. }))
        {
            return;
        }

        let mut hoisted = Vec::new();
        let mut next_id = 0usize;
        for statement in body.iter_mut() {
            self.traverse_ast_and_hoist_var(statement, &mut hoisted, &mut next_id);
        }

        if !hoisted.is_empty() {
            let mut statements = hoisted;
            statements.append(body);
            *body = statements;
        }
    }
}

impl PreprocessorVariableHoisting {
    pub fn new() -> Self {
        Self {}
    }

    fn declaration_only(&self, decl: &FieldDecl) -> FieldDecl {
        let mut declaration = decl.clone();
        declaration.initializer = None;
        declaration
    }

    fn traverse_ast_and_hoist_var(
        &self,
        statement: &mut Stmt,
        hoisted: &mut Vec<Stmt>,
        next_id: &mut usize,
    ) {
        let line = statement.line;
        let mut replacement = None;

        match &mut statement.kind {
            StmtKind::Var(decl) => {
                let id = *next_id;
                *next_id += 1;

                hoisted.push(Stmt {
                    kind: StmtKind::HoistedVar {
                        id,
                        decl: self.declaration_only(decl),
                    },
                    line,
                });

                replacement = Some(StmtKind::VarInit {
                    id,
                    decl: decl.clone(),
                });
            }
            StmtKind::Block(statements) => {
                for statement in statements {
                    self.traverse_ast_and_hoist_var(statement, hoisted, next_id);
                }
            }
            StmtKind::If(_, then, otherwise) => {
                self.traverse_ast_and_hoist_var(then.as_mut(), hoisted, next_id);

                if let Some(otherwise) = otherwise {
                    self.traverse_ast_and_hoist_var(otherwise.as_mut(), hoisted, next_id);
                }
            }
            StmtKind::While(_, body) => {
                self.traverse_ast_and_hoist_var(body.as_mut(), hoisted, next_id)
            }
            StmtKind::DoWhile(body, _) => {
                self.traverse_ast_and_hoist_var(body.as_mut(), hoisted, next_id)
            }
            StmtKind::For(_, _, _, body) => {
                self.traverse_ast_and_hoist_var(body.as_mut(), hoisted, next_id)
            }
            StmtKind::Switch(_, items) => {
                for item in items {
                    if let SwitchItem::Stmt(statement) = item {
                        self.traverse_ast_and_hoist_var(statement, hoisted, next_id);
                    }
                }
            }
            _ => {}
        }

        if let Some(kind) = replacement {
            statement.kind = kind;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::ast::{FunctionDecl, Item, StmtKind};
    use super::super::super::parser::parse_source;
    use super::{PreprocessorVariableHoisting, WithPreprocessing};

    fn function_from_source(source: &str) -> FunctionDecl {
        parse_source(source, false)
            .expect("source should parse")
            .into_iter()
            .find_map(|item| match item {
                Item::Function(function) => Some(function),
                _ => None,
            })
            .expect("function should exist")
    }

    fn hoist(function: &mut FunctionDecl) {
        PreprocessorVariableHoisting::new().function_declaration(function);
    }

    #[test]
    fn hoists_declarations_without_moving_initializers() {
        let mut function = function_from_source(
            r#"function testFunction() {
                first = 1;
                var value: int = 2;
                var other: bool;
            }"#,
        );

        hoist(&mut function);

        let body = function.body.as_ref().expect("body should exist");
        assert_eq!(body.len(), 5);
        assert!(matches!(
            &body[0].kind,
            StmtKind::HoistedVar { id: 0, decl } if decl.initializer.is_none()
        ));
        assert!(matches!(
            &body[1].kind,
            StmtKind::HoistedVar { id: 1, decl } if decl.initializer.is_none()
        ));
        assert!(matches!(&body[2].kind, StmtKind::Expr(_)));
        assert!(matches!(
            &body[3].kind,
            StmtKind::VarInit { id: 0, decl } if decl.initializer.is_some()
        ));
        assert!(matches!(
            &body[4].kind,
            StmtKind::VarInit { id: 1, decl } if decl.initializer.is_none()
        ));
    }

    #[test]
    fn hoists_declarations_from_nested_statements() {
        let mut function = function_from_source(
            r#"function testFunction(flag: bool) {
                if (flag) { var thenValue: int = 1; } else { var elseValue: string = "else"; }
                while (flag) { var loopValue: bool; }
                for (;;) { var forValue: int; }
                switch (flag) { case true: var switchValue: int; }
            }"#,
        );

        hoist(&mut function);

        let body = function.body.as_ref().expect("body should exist");
        assert_eq!(body.len(), 9);
        for (expected_id, statement) in body[..5].iter().enumerate() {
            assert!(matches!(
                &statement.kind,
                StmtKind::HoistedVar { id, .. } if *id == expected_id
            ));
        }
        let names = body[..5]
            .iter()
            .map(|statement| match &statement.kind {
                StmtKind::HoistedVar { decl, .. } => decl.names[0].as_str(),
                _ => panic!("expected hoisted declaration"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "thenValue",
                "elseValue",
                "loopValue",
                "forValue",
                "switchValue"
            ]
        );
    }

    #[test]
    fn keeps_multi_name_declarations_together() {
        let mut function =
            function_from_source("function testFunction() { var first, second: int = 1; }");

        hoist(&mut function);

        let body = function.body.as_ref().expect("body should exist");
        assert_eq!(body.len(), 2);
        match &body[0].kind {
            StmtKind::HoistedVar { id: 0, decl } => {
                assert_eq!(decl.names, vec!["first".to_owned(), "second".to_owned()]);
                assert!(decl.initializer.is_none());
            }
            other => panic!("expected hoisted declaration, got {other:?}"),
        }
        assert!(matches!(
            &body[1].kind,
            StmtKind::VarInit { id: 0, decl }
                if decl.names.len() == 2 && decl.initializer.is_some()
        ));
    }

    #[test]
    fn preprocessing_is_idempotent_and_handles_missing_bodies() {
        let mut function = function_from_source("function testFunction() { var value: int = 1; }");
        hoist(&mut function);
        let before = format!("{function:?}");
        hoist(&mut function);
        assert_eq!(format!("{function:?}"), before);

        let mut declaration_only = function_from_source("function testFunction();");
        let before = format!("{declaration_only:?}");
        hoist(&mut declaration_only);
        assert_eq!(format!("{declaration_only:?}"), before);
    }
}
