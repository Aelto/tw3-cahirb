use crate::parser::ast::{Instruction, Op};

#[derive(Clone, Copy)]
pub enum Slot {
    First,
    Second,
}

struct Fixup {
    instruction: usize,
    slot: Slot,
    label: usize,
}

#[derive(Default)]
pub struct BytecodeBuilder {
    code: Vec<Op>,
    fixups: Vec<Fixup>,
    labels: Vec<Option<usize>>,
}

impl BytecodeBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn emit(&mut self, op: Op) -> usize {
        self.code.push(op);
        self.code.len() - 1
    }

    pub fn label(&mut self) -> usize {
        self.labels.push(None);
        self.labels.len() - 1
    }

    pub fn place(&mut self, label: usize) {
        self.labels[label] = Some(self.code.len());
    }

    pub fn jump_to(&mut self, instruction: usize, slot: Slot, label: usize) {
        self.fixups.push(Fixup {
            instruction,
            slot,
            label,
        });
    }

    pub fn finish(self) -> Result<Vec<Instruction>, String> {
        let mut offsets = Vec::with_capacity(self.code.len() + 1);
        let mut offset = 0usize;
        for op in &self.code {
            offsets.push(offset);
            offset += op.runtime_size();
        }
        offsets.push(offset);

        let mut code = self.code;

        for fixup in &self.fixups {
            let target_index = self.labels[fixup.label].ok_or("unplaced label")?;
            let target = offsets[target_index] as i64;
            let base = offsets[fixup.instruction] as i64;
            let op = &mut code[fixup.instruction];

            let field = match (&*op, fixup.slot) {
                (Op::SwitchLabel { .. }, Slot::First) => "next_label_offset",
                (Op::SwitchLabel { .. }, Slot::Second) => "expr_skip_offset",
                (Op::Conditional { .. }, Slot::First) => "select_offset",
                (Op::Conditional { .. }, Slot::Second) => "skip_offset",
                _ => "skip_offset",
            };
            let field_end = op
                .operand_field_end(field)
                .ok_or_else(|| format!("fixup operand {field} not found on {}", op.mnemo()))?;
            let value = target - (base + field_end as i64);

            match (op, fixup.slot) {
                (Op::Jump { skip_offset }, _)
                | (Op::JumpIfFalse { skip_offset }, _)
                | (Op::Skip { skip_offset }, _)
                | (Op::Switch { skip_offset, .. }, _) => *skip_offset = value as i16,
                (Op::SwitchLabel { next_label_offset, .. }, Slot::First) => {
                    *next_label_offset = value as i16
                }
                (Op::SwitchLabel { expr_skip_offset, .. }, Slot::Second) => {
                    *expr_skip_offset = value as i16
                }
                (Op::Conditional { select_offset, .. }, Slot::First) => {
                    *select_offset = value as i16
                }
                (Op::Conditional { skip_offset, .. }, Slot::Second) => {
                    *skip_offset = value as i16
                }
                (Op::Context { skip_offset }, _)
                | (Op::FinalFunc { skip_offset, .. }, _)
                | (Op::VirtualFunc { skip_offset, .. }, _)
                | (Op::VirtualParentFunc { skip_offset, .. }, _)
                | (Op::EntryFunc { skip_offset, .. }, _) => *skip_offset = value as u16,
                _ => return Err("fixup on non-jump op".to_owned()),
            }
        }

        Ok(code
            .into_iter()
            .zip(offsets)
            .map(|(op, offset)| Instruction::new(op, offset))
            .collect())
    }
}
