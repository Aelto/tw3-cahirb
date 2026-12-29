use super::SourceFile;
use super::ast::*;
use super::symbols::Symbols;
use super::tables::BlobTables;
use crate::parser::RsBlob;
use crate::parser::ast::CDateTime;

mod definitions;
mod flags;
mod plans;

use plans::{ClassPlan, FreeFunctionPlans, class_order};

pub(super) type R<T> = Result<T, String>;

struct Assembler<'a> {
    symbols: &'a Symbols,
    tables: BlobTables,
    errors: Vec<String>,
}

pub fn assemble(symbols: &Symbols, mod_files: &[SourceFile]) -> R<RsBlob> {
    let mut assembler = Assembler {
        symbols,
        tables: BlobTables::default(),
        errors: Vec::new(),
    };

    let items: Vec<&Item> = mod_files.iter().flat_map(|f| f.items.iter()).collect();

    let enums: Vec<&EnumDecl> = items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(decl) => Some(decl),
            _ => None,
        })
        .collect();

    let structs: Vec<&ClassDecl> = items
        .iter()
        .filter_map(|i| match i {
            Item::Class(c) if c.is_struct => Some(c),
            _ => None,
        })
        .collect();

    let classes: Vec<&ClassDecl> = items
        .iter()
        .filter_map(|i| match i {
            Item::Class(c) if !c.is_struct => Some(c),
            _ => None,
        })
        .collect();
    let (states, plain): (Vec<&ClassDecl>, Vec<&ClassDecl>) =
        classes.iter().partition(|c| c.state_machine_of.is_some());

    let mut class_plans: Vec<ClassPlan> = class_order(&plain)
        .into_iter()
        .chain(class_order(&states))
        .map(|decl| ClassPlan {
            decl,
            methods: assembler.method_plans(decl),
        })
        .collect();

    let mut free = FreeFunctionPlans::default();
    for item in &items {
        if let Item::Function(decl) = item {
            if let Err(e) = assembler.plan_free_function(decl, &mut free) {
                assembler
                    .errors
                    .push(format!("function {}: {e}", decl.name));
            }
        }
    }

    let fields: Vec<&FieldDecl> = items
        .iter()
        .filter_map(|i| match i {
            Item::Field(field) => Some(field),
            _ => None,
        })
        .collect();

    for plan in free
        .global
        .iter_mut()
        .chain(class_plans.iter_mut().flat_map(|c| c.methods.iter_mut()))
        .chain(&mut free.replace_global)
        .chain(&mut free.replace_class)
        .chain(&mut free.add)
        .chain(&mut free.wrap)
    {
        assembler.compile(plan);
    }

    let mut blob = RsBlob {
        content: String::new(),
        format_version: 1,
        build_platform: "x64".to_owned(),
        build_version: "1090143".to_owned(),
        timestamp: CDateTime::now(),
        build_config: "Release".to_owned(),
        string_table: Vec::new(),
        enums: Vec::new(),
        structs: Vec::new(),
        classes: Vec::new(),
        global_functions: Vec::new(),
        ext_replace_global_functions: Vec::new(),
        ext_replace_class_functions: Vec::new(),
        ext_add_functions: Vec::new(),
        ext_wrap_functions: Vec::new(),
        ext_add_properties: Vec::new(),
        import_type_table: Vec::new(),
        import_property_table: Vec::new(),
        import_function_table: Vec::new(),
    };

    for decl in enums {
        blob.enums.push(assembler.enum_definition(decl));
    }

    for decl in structs {
        blob.structs.push(assembler.struct_definition(decl)?);
    }

    for plan in class_plans {
        blob.classes.push(
            assembler
                .class_definition(plan)
                .map_err(|e| format!("class {e}"))?,
        );
    }

    blob.global_functions = assembler.function_definitions(free.global);
    blob.ext_replace_global_functions = assembler.function_definitions(free.replace_global);
    blob.ext_replace_class_functions = assembler.function_definitions(free.replace_class);
    blob.ext_add_functions = assembler.function_definitions(free.add);
    blob.ext_wrap_functions = assembler.function_definitions(free.wrap);

    for field in fields {
        let class = field
            .annotation
            .as_ref()
            .and_then(|a| a.class.clone())
            .ok_or("top-level var without @addField")?;
        for name in &field.names {
            let property = assembler.class_property(field, name, &class)?;
            blob.ext_add_properties.push(property);
        }
    }

    if !assembler.errors.is_empty() {
        return Err(format!(
            "{} errors:\n{}",
            assembler.errors.len(),
            assembler.errors.join("\n")
        ));
    }

    let tables = assembler.tables;
    blob.string_table = tables.strings;
    blob.import_type_table = tables.import_types;
    blob.import_function_table = tables.import_functions;

    Ok(blob)
}
