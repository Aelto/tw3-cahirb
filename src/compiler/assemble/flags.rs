use super::super::ast::{FunctionSpecifiers, Visibility};

pub(super) fn visibility_flags(visibility: Visibility) -> u32 {
    match visibility {
        Visibility::Private => 0x4000,
        Visibility::Protected => 0x8000,
        _ => 0x10000,
    }
}

pub(super) fn kind_flags(specifiers: &FunctionSpecifiers) -> u32 {
    let mut flags = 0;
    if specifiers.is_event {
        flags |= 0x20;
    }
    if specifiers.is_timer {
        flags |= 0x400;
    }
    if specifiers.is_entry {
        flags |= 0x80;
    }
    flags
}
