use super::super::ast::{Expr, ExprKind, FunctionDecl};
use super::super::error::Diagnostic;
use super::super::symbols::{FunctionInfo, ParamInfo, Type};
use super::builder::Slot;
use super::expressions::{array_element, map_entry};
use super::{Callee, FunctionCompiler, R, Receiver, Resolved, Wrap};
use crate::parser::ast::{FunctionRef, Op};

/// Validate positional arguments for both ordinary calls and constructors.
/// `required` has one entry per parameter/field. Optional ordinary parameters
/// may be omitted (represented by `None`), but required slots may not be.
pub(super) fn validate_arguments(
    args: &[Option<Expr>],
    required: &[bool],
    exact: bool,
    context: &str,
) -> R<()> {
    if args.len() > required.len() {
        return Err(Diagnostic::new(format!(
            "{context}: too many arguments ({} for {})",
            args.len(),
            required.len()
        )));
    }
    if exact && args.len() != required.len() {
        return Err(Diagnostic::new(format!(
            "{context}: expected {} arguments, got {}",
            required.len(),
            args.len()
        )));
    }

    for (index, is_required) in required.iter().enumerate() {
        if *is_required && args.get(index).and_then(Option::as_ref).is_none() {
            return Err(Diagnostic::new(format!(
                "{context}: missing required argument {}",
                index + 1
            )));
        }
    }

    Ok(())
}

impl<'a> FunctionCompiler<'a> {
    pub(super) fn resolve_call<'e>(&self, callee: &'e Expr) -> R<Callee<'e>> {
        match &callee.kind {
            ExprKind::Ident(name) => {
                if name == "wrappedMethod" {
                    match &self.wrap {
                        Wrap::Class(info) => return Ok(Callee::Wrapped(info.clone(), true)),
                        Wrap::Global(info) => return Ok(Callee::Wrapped(info.clone(), false)),
                        Wrap::None => {}
                    }
                }

                if let Some(class) = &self.this_class {
                    if let Some(method) = self.symbols.find_method(class, name)? {
                        return Ok(Callee::Method(method, Receiver::ImplicitThis));
                    }
                }

                if let Some(function) = self.symbols.functions.get(name) {
                    return Ok(Callee::Global(function.clone()));
                }

                match self.symbols.classes.get(name) {
                    Some(class) if class.is_struct => Ok(Callee::Constructor(name.clone())),
                    _ => Err(format!("unknown function '{name}'").into()),
                }
            }
            ExprKind::Member(object, name) => {
                if let ExprKind::Super = object.kind {
                    let parent = self.parent_class()?;
                    let method = self
                        .symbols
                        .find_method(&parent, name)?
                        .ok_or_else(|| format!("unknown method super.{name}"))?;
                    return Ok(Callee::Method(method, Receiver::Super));
                }

                match self.type_of(object)? {
                    array_type @ Type::Array { .. } => Ok(Callee::Array(name, object, array_type)),
                    map_type @ Type::Map { .. } => Ok(Callee::Map(name, object, map_type)),
                    Type::Class(class) => {
                        let method = self
                            .symbols
                            .find_method(&class, name)?
                            .ok_or_else(|| format!("unknown method {class}.{name}"))?;
                        Ok(Callee::Method(method, Receiver::Object(object)))
                    }
                    other => Err(format!("method call {name} on {other:?}").into()),
                }
            }
            _ => Err("unsupported call target".into()),
        }
    }

    pub(super) fn args(
        &mut self,
        params: &[ParamInfo],
        args: &[Option<Expr>],
        context: &str,
    ) -> R<()> {
        let required = params
            .iter()
            .map(|param| !param.is_optional)
            .collect::<Vec<_>>();
        validate_arguments(args, &required, false, context)?;

        for (index, param) in params.iter().enumerate() {
            match args.get(index).and_then(Option::as_ref) {
                Some(arg) => self.expr_as(arg, &param.ty)?,
                None => {
                    self.emit(Op::Nop);
                }
            }
        }

        Ok(())
    }

    pub(super) fn call(&mut self, callee: &Expr, args: &[Option<Expr>], line: u32) -> R<()> {
        match self.resolve_call(callee)? {
            Callee::Wrapped(info, is_class) => {
                let end = self.label();
                let at = match is_class {
                    true => {
                        let function = self.tables.name("@self");
                        self.emit(Op::VirtualFunc {
                            skip_offset: 0,
                            source_line: line as u16,
                            function,
                        })
                    }
                    false => self.emit(Op::FinalFunc {
                        skip_offset: 0,
                        source_line: line as u16,
                        function: FunctionRef::CurrentFunction,
                    }),
                };
                self.jump_to(at, Slot::First, end);
                self.args(&info.params, args, &info.name)?;
                self.emit(Op::ParamEnd);
                self.place(end);
            }
            Callee::Global(info) => {
                let end = self.label();
                let function = match self.is_global && info.name == self.function_name {
                    true => FunctionRef::CurrentFunction,
                    false => FunctionRef::Import(self.tables.import_function(
                        &info.name,
                        None,
                        self.symbols,
                    )),
                };
                let at = self.emit(Op::FinalFunc {
                    skip_offset: 0,
                    source_line: line as u16,
                    function,
                });
                self.jump_to(at, Slot::First, end);
                self.args(&info.params, args, &info.name)?;
                self.emit(Op::ParamEnd);
                self.place(end);
            }
            Callee::Method(info, receiver) => {
                let context_end = match receiver {
                    Receiver::Object(object) => {
                        let end = self.label();
                        let at = self.emit(Op::Context { skip_offset: 0 });
                        self.jump_to(at, Slot::First, end);
                        self.expr(object)?;
                        Some(end)
                    }
                    _ => None,
                };

                let static_dispatch = match receiver {
                    Receiver::Super => true,
                    Receiver::Object(object) => {
                        matches!(object.kind, ExprKind::Parent | ExprKind::VirtualParent)
                    }
                    Receiver::ImplicitThis => false,
                };
                self.invoke(&info, args, line, static_dispatch)?;

                if let Some(end) = context_end {
                    self.place(end);
                }
            }
            Callee::Array(method, array, array_type) => {
                let type_ref = self.tables.import_type(&array_type, self.symbols);
                let element = array_element(array_type)?;

                let by_value = match args.first().and_then(Option::as_ref).map(|arg| &arg.kind) {
                    Some(
                        ExprKind::Call(..)
                        | ExprKind::Name(_)
                        | ExprKind::This
                        | ExprKind::Parent
                        | ExprKind::VirtualParent,
                    ) => true,
                    Some(ExprKind::Ident(name)) => match self.resolve_ident(name)? {
                        Resolved::Global(..) => true,
                        Resolved::Field(field) => field.is_const,
                        _ => false,
                    },
                    _ => false,
                };

                let (op, params): (Op, Vec<Type>) = match method {
                    "Size" => (Op::ArraySize { type_ref }, vec![]),
                    "Clear" => (Op::ArrayClear { type_ref }, vec![]),
                    "PushBack" => (Op::ArrayPushBack { type_ref }, vec![element]),
                    "PopBack" => (Op::ArrayPopBack { type_ref }, vec![]),
                    "Insert" => (Op::ArrayInsert { type_ref }, vec![Type::Int, element]),
                    "Remove" if by_value => (Op::ArrayRemove { type_ref }, vec![element]),
                    "Remove" => (Op::ArrayRemoveFast { type_ref }, vec![element]),
                    "Contains" if by_value => (Op::ArrayContains { type_ref }, vec![element]),
                    "Contains" => (Op::ArrayContainsFast { type_ref }, vec![element]),
                    "FindFirst" if by_value => (Op::ArrayFindFirst { type_ref }, vec![element]),
                    "FindFirst" => (Op::ArrayFindFirstFast { type_ref }, vec![element]),
                    "FindLast" if by_value => (Op::ArrayFindLast { type_ref }, vec![element]),
                    "FindLast" => (Op::ArrayFindLastFast { type_ref }, vec![element]),
                    "Resize" => (Op::ArrayResize { type_ref }, vec![Type::Int]),
                    "Grow" => (Op::ArrayGrow { type_ref }, vec![Type::Int]),
                    "Erase" => (Op::ArrayErase { type_ref }, vec![Type::Int]),
                    "EraseFast" => (Op::ArrayEraseFast { type_ref }, vec![Type::Int]),
                    "Last" => (Op::ArrayLast { type_ref }, vec![]),
                    other => return Err(format!("unknown array method {other}").into()),
                };

                let required = vec![true; params.len()];
                validate_arguments(args, &required, true, &format!("array {method}"))?;

                self.emit(op);
                self.expr(array)?;
                for (arg, ty) in args.iter().zip(&params) {
                    let arg = arg.as_ref().ok_or("missing array argument")?;
                    self.expr_as(arg, ty)?;
                }
            }
            Callee::Map(method, map, map_type) => {
                let type_ref = self.tables.import_type(&map_type, self.symbols);
                let (key, value) = map_entry(map_type)?;

                let (op, params): (Op, Vec<Type>) = match method {
                    "Clear" => (Op::MapClear { type_ref }, vec![]),
                    "Size" => (Op::MapSize { type_ref }, vec![]),
                    "Contains" => (Op::MapContains { type_ref }, vec![key]),
                    "Erase" => (Op::MapErase { type_ref }, vec![key]),
                    "TryGet" => (Op::MapTryGet { type_ref }, vec![key, value]),
                    "Key" => (Op::MapKey { type_ref }, vec![Type::Int]),
                    other => return Err(format!("unknown map method {other}").into()),
                };

                let required = vec![true; params.len()];
                validate_arguments(args, &required, true, &format!("map {method}"))?;

                self.emit(op);
                self.expr(map)?;
                for (arg, ty) in args.iter().zip(&params) {
                    let arg = arg.as_ref().ok_or("missing map argument")?;
                    self.expr_as(arg, ty)?;
                }
            }
            Callee::Constructor(name) => {
                let struct_type = Type::Struct(name.clone());
                let fields: Vec<Type> = {
                    let class = &self.symbols.classes[&name];
                    class
                        .field_order
                        .iter()
                        .map(|f| class.fields[f].ty.clone())
                        .collect()
                };
                // Struct constructors may omit trailing fields; the VM leaves
                // those fields at their defaults. Only positions explicitly
                // present in the argument list are required.
                let required = (0..fields.len())
                    .map(|index| index < args.len())
                    .collect::<Vec<_>>();

                validate_arguments(args, &required, false, &format!("constructor {name}"))?;
                let num_params = u8::try_from(args.len()).map_err(|_| {
                    Diagnostic::new(format!(
                        "constructor {name}: too many arguments ({})",
                        args.len()
                    ))
                })?;
                let type_ref = self.tables.import_type(&struct_type, self.symbols);
                self.emit(Op::Constructor {
                    num_params,
                    type_ref,
                });
                for (arg, ty) in args.iter().zip(&fields) {
                    let arg = arg.as_ref().ok_or("missing constructor argument")?;
                    self.expr_as(arg, ty)?;
                }
            }
        }

        Ok(())
    }

    pub(super) fn import_forward(&mut self, decl: &FunctionDecl) -> R<()> {
        if self.return_type != Type::Void {
            self.emit(Op::Return);
        }
        let end = self.label();
        let at = self.emit(Op::FinalFunc {
            skip_offset: 0,
            source_line: decl.line as u16,
            function: FunctionRef::CurrentFunction,
        });
        self.jump_to(at, Slot::First, end);
        for param in &decl.params {
            self.expr(&Expr {
                kind: ExprKind::Ident(param.name.clone()),
                line: decl.line,
            })?;
        }
        self.emit(Op::ParamEnd);
        self.place(end);
        self.emit(Op::Nop);
        Ok(())
    }

    pub(super) fn invoke(
        &mut self,
        info: &FunctionInfo,
        args: &[Option<Expr>],
        line: u32,
        is_super: bool,
    ) -> R<()> {
        let end = self.label();

        let at = if info.specifiers.is_entry && !is_super {
            let function = self.tables.name(&info.name);
            self.emit(Op::EntryFunc {
                skip_offset: 0,
                function,
            })
        } else if is_super || info.is_final_call() {
            let owner = info.owner.as_deref().ok_or("method without owner")?;
            let function = FunctionRef::Import(self.tables.import_function(
                &info.name,
                Some(owner),
                self.symbols,
            ));
            self.emit(Op::FinalFunc {
                skip_offset: 0,
                source_line: line as u16,
                function,
            })
        } else {
            let is_wrap = !matches!(self.wrap, Wrap::None);
            let name = match !is_wrap && info.name == self.function_name {
                true => "@self",
                false => info.name.as_str(),
            };
            let function = self.tables.name(name);
            self.emit(Op::VirtualFunc {
                skip_offset: 0,
                source_line: line as u16,
                function,
            })
        };

        self.jump_to(at, Slot::First, end);
        self.args(&info.params, args, &info.name)?;
        self.emit(Op::ParamEnd);
        self.place(end);
        Ok(())
    }
}
