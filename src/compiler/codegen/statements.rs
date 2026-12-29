use super::super::ast::{Expr, Stmt, StmtKind, SwitchItem};
use super::super::symbols::Type;
use super::builder::Slot;
use super::{FunctionCompiler, LoopLabels, R};
use crate::parser::ast::{Op, VariableRef};

impl<'a> FunctionCompiler<'a> {
    pub(super) fn statement(&mut self, statement: &Stmt) -> R<()> {
        let line = statement.line;

        match &statement.kind {
            StmtKind::Var(decl) => {
                if let Some(init) = &decl.initializer {
                    for name in &decl.names {
                        let ty = self.locals[name].clone();
                        self.breakpoint(line);
                        self.emit(Op::Assign);
                        let name = self.tables.name(name);
                        self.emit(Op::LocalVar {
                            name: VariableRef(name),
                        });
                        self.expr_as(init, &ty)?;
                    }
                }
            }
            StmtKind::Expr(expr) => {
                self.breakpoint(line);
                self.expr(expr)?;
            }
            StmtKind::If(cond, then, otherwise) => {
                self.breakpoint(line);
                let else_label = self.label();
                let at = self.emit(Op::JumpIfFalse { skip_offset: 0 });
                self.jump_to(at, Slot::First, else_label);
                self.expr_as(cond, &Type::Bool)?;
                self.statement(then)?;

                match otherwise {
                    Some(otherwise) => {
                        let end = self.label();
                        let at = self.emit(Op::Jump { skip_offset: 0 });
                        self.jump_to(at, Slot::First, end);
                        self.place(else_label);
                        self.statement(otherwise)?;
                        self.place(end);
                    }
                    None => self.place(else_label),
                }
            }
            StmtKind::While(cond, body) => {
                let start = self.label();
                let end = self.label();
                self.place(start);
                let at = self.emit(Op::JumpIfFalse { skip_offset: 0 });
                self.jump_to(at, Slot::First, end);
                self.breakpoint(line);
                self.expr_as(cond, &Type::Bool)?;
                self.loop_body(body, end, Some(start))?;
                let at = self.emit(Op::Jump { skip_offset: 0 });
                self.jump_to(at, Slot::First, start);
                self.place(end);
            }
            StmtKind::DoWhile(body, cond) => {
                let start = self.label();
                let check = self.label();
                let end = self.label();
                self.place(start);
                self.loop_body(body, end, Some(check))?;
                self.place(check);
                let at = self.emit(Op::JumpIfFalse { skip_offset: 0 });
                self.jump_to(at, Slot::First, end);
                self.breakpoint(line);
                self.expr_as(cond, &Type::Bool)?;
                let at = self.emit(Op::Jump { skip_offset: 0 });
                self.jump_to(at, Slot::First, start);
                self.place(end);
            }
            StmtKind::For(init, cond, step, body) => {
                if let Some(init) = init {
                    self.breakpoint(line);
                    self.expr(init)?;
                }

                let start = self.label();
                let next = self.label();
                let end = self.label();
                self.place(start);

                if let Some(cond) = cond {
                    let at = self.emit(Op::JumpIfFalse { skip_offset: 0 });
                    self.jump_to(at, Slot::First, end);
                    self.expr_as(cond, &Type::Bool)?;
                }

                self.loop_body(body, end, Some(next))?;
                self.place(next);

                if let Some(step) = step {
                    self.breakpoint(line);
                    self.expr(step)?;
                }

                let at = self.emit(Op::Jump { skip_offset: 0 });
                self.jump_to(at, Slot::First, start);
                self.place(end);
            }
            StmtKind::Switch(expr, items) => {
                self.breakpoint(line);
                self.switch(expr, items)?;
            }
            StmtKind::Break => {
                let target = self.loops.last().ok_or("break outside loop")?.break_label;
                self.breakpoint(line);
                let at = self.emit(Op::Jump { skip_offset: 0 });
                self.jump_to(at, Slot::First, target);
            }
            StmtKind::Continue => {
                let target = self
                    .loops
                    .iter()
                    .rev()
                    .find_map(|l| l.continue_label)
                    .ok_or("continue outside loop")?;
                self.breakpoint(line);
                let at = self.emit(Op::Jump { skip_offset: 0 });
                self.jump_to(at, Slot::First, target);
            }
            StmtKind::Return(value) => {
                self.emit(Op::Return);
                match value {
                    Some(value) => {
                        let source = self.type_of(value)?;
                        let target = self.return_type.clone();
                        for op in self.conversion(&source, &target)? {
                            self.emit(op);
                        }
                        self.breakpoint(line);
                        self.expr(value)?;
                    }
                    None => {
                        self.breakpoint(line);
                        self.emit(Op::Nop);
                    }
                }
            }
            StmtKind::Delete(value) => {
                self.breakpoint(line);
                self.emit(Op::Delete);
                self.expr(value)?;
            }
            StmtKind::Block(statements) => {
                for statement in statements {
                    self.statement(statement)?;
                }
            }
            StmtKind::Empty => {}
        }

        Ok(())
    }

    pub(super) fn loop_body(&mut self, body: &Stmt, end: usize, next: Option<usize>) -> R<()> {
        self.loops.push(LoopLabels {
            break_label: end,
            continue_label: next,
        });
        let result = self.statement(body);
        self.loops.pop();
        result
    }

    pub(super) fn switch(&mut self, expr: &Expr, items: &[SwitchItem]) -> R<()> {
        let ty = self.type_of(expr)?;
        let expr_type = self.tables.import_type(&ty, self.symbols);
        let end = self.label();
        let default_label = self.label();
        let has_default = items.iter().any(|i| matches!(i, SwitchItem::Default));

        let switch_at = self.emit(Op::Switch {
            expr_type,
            skip_offset: 0,
        });
        self.expr(expr)?;

        let mut groups: Vec<Vec<(usize, usize)>> = Vec::new();
        let mut in_group = false;

        self.loops.push(LoopLabels {
            break_label: end,
            continue_label: None,
        });

        for item in items {
            match item {
                SwitchItem::Case(value) => {
                    let label = self.label();
                    self.place(label);
                    let at = self.emit(Op::SwitchLabel {
                        next_label_offset: 0,
                        expr_skip_offset: 0,
                    });

                    match in_group {
                        true => {
                            let group = groups.last_mut().unwrap();
                            let (_, previous) = *group.last().unwrap();
                            self.jump_to(at, Slot::First, previous);
                            groups.last_mut().unwrap().push((at, label));
                        }
                        false => groups.push(vec![(at, label)]),
                    }
                    in_group = true;

                    self.case_value(at, value, &ty)?;
                }
                SwitchItem::Default => {
                    in_group = false;
                    self.place(default_label);
                    self.emit(Op::SwitchDefault);
                }
                SwitchItem::Stmt(statement) => {
                    in_group = false;
                    self.statement(statement)?;
                }
            }
        }

        self.loops.pop();
        self.place(end);

        let fallback = if has_default { default_label } else { end };
        let entry_of = |group: Option<&Vec<(usize, usize)>>| {
            group.and_then(|g| g.last()).map(|(_, label)| *label).unwrap_or(fallback)
        };

        self.jump_to(switch_at, Slot::First, entry_of(groups.first()));
        for index in 0..groups.len() {
            let (head_at, _) = groups[index][0];
            let next = entry_of(groups.get(index + 1));
            self.jump_to(head_at, Slot::First, next);
        }

        Ok(())
    }

    pub(super) fn case_value(&mut self, label_at: usize, value: &Expr, ty: &Type) -> R<()> {
        let after = self.label();
        self.jump_to(label_at, Slot::Second, after);
        self.expr_as(value, ty)?;
        self.place(after);
        Ok(())
    }
}
