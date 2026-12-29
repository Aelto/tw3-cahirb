use super::error::{CompileResult, Diagnostic};
use super::SourceFile;
use super::ast::*;
use super::symbols::Symbols;
use super::tables::BlobTables;
use crate::parser::RsBlob;
use crate::parser::ast::CDateTime;

mod definitions;
mod flags;
mod plans;

use plans::{ClassPlan, FreeFunctionPlans, SourceClass, class_order};

pub(super) type R<T> = CompileResult<T>;

struct Assembler<'a> {
    symbols: &'a Symbols,
    tables: BlobTables,
    errors: Vec<Diagnostic>,
}

#[derive(Clone, Copy)]
struct SourceItem<'a> {
    file: &'a SourceFile,
    item: &'a Item,
}

pub fn assemble(symbols: &Symbols, mod_files: &[SourceFile]) -> R<RsBlob> {
    let mut assembler = Assembler {
        symbols,
        tables: BlobTables::default(),
        errors: Vec::new(),
    };

    let items: Vec<SourceItem> = mod_files
        .iter()
        .flat_map(|file| {
            file.items
                .iter()
                .map(move |item| SourceItem { file, item })
        })
        .collect();

    let enums: Vec<(&SourceFile, &EnumDecl)> = items
        .iter()
        .filter_map(|source| match source.item {
            Item::Enum(decl) => Some((source.file, decl)),
            _ => None,
        })
        .collect();

    let structs: Vec<(&SourceFile, &ClassDecl)> = items
        .iter()
        .filter_map(|source| match source.item {
            Item::Class(c) if c.is_struct => Some((source.file, c)),
            _ => None,
        })
        .collect();

    for (file, decl) in &structs {
        if decl.parent.is_some() {
            return Err(Diagnostic::in_file(
                file.path.clone(),
                format!("struct inheritance is not supported: {}", decl.name),
            ));
        }
    }

    let classes: Vec<SourceClass> = items
        .iter()
        .filter_map(|source| match source.item {
            Item::Class(c) if !c.is_struct => Some(SourceClass {
                file: source.file,
                decl: c,
            }),
            _ => None,
        })
        .collect();
    let (states, plain): (Vec<SourceClass>, Vec<SourceClass>) = classes
        .iter()
        .copied()
        .partition(|class| class.decl.state_machine_of.is_some());

    let mut class_plans: Vec<ClassPlan> = class_order(&plain)?
        .into_iter()
        .chain(class_order(&states)?)
        .map(|class| {
            let source_path = class.file.path.as_path();
            ClassPlan {
                decl: class.decl,
                source_path,
                methods: assembler.method_plans(class.decl, source_path),
            }
        })
        .collect();

    let mut free = FreeFunctionPlans::default();
    for source in &items {
        if let Item::Function(decl) = source.item {
            let source_path = source.file.path.as_path();
            if let Err(error) = assembler.plan_free_function(decl, source_path, &mut free) {
                let mut error = error
                    .with_path_if_missing(source_path.to_path_buf())
                    .with_line_if_missing(decl.line);
                error.message = format!("function {}: {}", decl.name, error.message);
                assembler.errors.push(error);
            }
        }
    }

    let fields: Vec<(&SourceFile, &FieldDecl)> = items
        .iter()
        .filter_map(|source| match source.item {
            Item::Field(field) => Some((source.file, field)),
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

    for (_, decl) in enums {
        blob.enums.push(assembler.enum_definition(decl));
    }

    for (file, decl) in structs {
        let source_path = file.path.clone();
        blob.structs.push(
            assembler
                .struct_definition(decl)
                .map_err(|error| error.with_path_if_missing(source_path))?,
        );
    }

    for plan in class_plans {
        let source_path = plan.source_path.to_path_buf();
        blob.classes.push(
            assembler
                .class_definition(plan)
                .map_err(|error| {
                    let mut error = error.with_path_if_missing(source_path);
                    error.message = format!("class {}", error.message);
                    error
                })?,
        );
    }

    blob.global_functions = assembler.function_definitions(free.global);
    blob.ext_replace_global_functions = assembler.function_definitions(free.replace_global);
    blob.ext_replace_class_functions = assembler.function_definitions(free.replace_class);
    blob.ext_add_functions = assembler.function_definitions(free.add);
    blob.ext_wrap_functions = assembler.function_definitions(free.wrap);

    for (file, field) in fields {
        let source_path = file.path.clone();
        let class = field
            .annotation
            .as_ref()
            .and_then(|annotation| annotation.class.clone())
            .ok_or_else(|| {
                Diagnostic::in_file(source_path.clone(), "top-level var without @addField")
            })?;
        for name in &field.names {
            let property = assembler
                .class_property(field, name, &class)
                .map_err(|error| error.with_path_if_missing(source_path.clone()))?;
            blob.ext_add_properties.push(property);
        }
    }

    if !assembler.errors.is_empty() {
        return Err(Diagnostic::from_diagnostics(std::mem::take(
            &mut assembler.errors,
        )));
    }

    let tables = assembler.tables;
    blob.string_table = tables.strings;
    blob.import_type_table = tables.import_types;
    blob.import_function_table = tables.import_functions;

    Ok(blob)
}
