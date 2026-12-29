use super::super::prelude::*;
use super::super::lexer::Tok;
use super::{PResult, Parser};

impl Parser {
    pub(super) fn items(&mut self) -> PResult<Vec<Item>> {
        let mut items = Vec::new();

        while *self.peek() != Tok::Eof {
            if self.eat_punct(";") {
                continue;
            }
            items.push(self.item()?);
        }

        Ok(items)
    }

    fn annotation(&mut self) -> PResult<Option<Annotation>> {
        if !self.eat_punct("@") {
            return Ok(None);
        }

        let kind = match self.ident()?.as_str() {
            "addField" => AnnotationKind::AddField,
            "addMethod" => AnnotationKind::AddMethod,
            "wrapMethod" => AnnotationKind::WrapMethod,
            "replaceMethod" => AnnotationKind::ReplaceMethod,
            other => return self.error(&format!("unknown annotation @{other}")),
        };

        let class = match self.eat_punct("(") {
            true => {
                let class = self.ident()?;
                self.expect_punct(")")?;
                Some(class)
            }
            false => None,
        };

        Ok(Some(Annotation { kind, class }))
    }

    fn item(&mut self) -> PResult<Item> {
        let line = self.line();
        let annotation = self.annotation()?;

        let mut class = ClassDecl::default();
        let mut function_specifiers = FunctionSpecifiers::default();
        let mut field_specifiers = FieldSpecifiers::default();

        loop {
            let Tok::Ident(word) = self.peek().clone() else {
                return self.error("expected declaration");
            };

            match word.as_str() {
                "import" => {
                    class.is_import = true;
                    function_specifiers.is_import = true;
                    field_specifiers.is_import = true;
                }
                "abstract" => class.is_abstract = true,
                "statemachine" => class.is_statemachine = true,
                "class" => {
                    self.advance();
                    return self.class_body(class).map(Item::Class);
                }
                "struct" => {
                    self.advance();
                    class.is_struct = true;
                    return self.class_body(class).map(Item::Class);
                }
                "state" => {
                    self.advance();
                    return self.state(class).map(Item::Class);
                }
                "enum" => {
                    self.advance();
                    return self.enum_decl().map(Item::Enum);
                }
                "var" => {
                    let mut field = self.field(field_specifiers)?;
                    field.annotation = annotation;
                    return Ok(Item::Field(field));
                }
                _ if apply_specifier(&word, &mut function_specifiers, &mut field_specifiers) => {}
                "function" | "event" => {
                    let mut function = self.function(function_specifiers)?;
                    function.annotation = annotation;
                    function.line = line;
                    return Ok(Item::Function(function));
                }
                _ => return self.error("expected declaration"),
            }

            self.advance();
        }
    }

    fn state(&mut self, mut class: ClassDecl) -> PResult<ClassDecl> {
        let name = self.ident()?;
        if !self.eat_keyword("in") {
            return self.error("expected 'in'");
        }
        class.state_machine_of = Some(self.ident()?);
        self.class_body_named(class, name)
    }

    fn class_body(&mut self, class: ClassDecl) -> PResult<ClassDecl> {
        let name = self.ident()?;
        self.class_body_named(class, name)
    }

    fn class_body_named(&mut self, mut class: ClassDecl, name: String) -> PResult<ClassDecl> {
        class.name = name;

        if self.eat_keyword("extends") {
            class.parent = Some(self.ident()?);
        }

        self.expect_punct("{")?;

        while !self.eat_punct("}") {
            if self.eat_punct(";") {
                continue;
            }
            self.member(&mut class)?;
        }

        Ok(class)
    }

    fn member(&mut self, class: &mut ClassDecl) -> PResult<()> {
        let mut function_specifiers = FunctionSpecifiers::default();
        let mut field_specifiers = FieldSpecifiers::default();

        loop {
            let Tok::Ident(word) = self.peek().clone() else {
                return self.error("expected member");
            };

            match word.as_str() {
                "import" => {
                    function_specifiers.is_import = true;
                    field_specifiers.is_import = true;
                }
                "var" => {
                    let field = self.field(field_specifiers)?;
                    class.fields.push(field);
                    return Ok(());
                }
                "autobind" => {
                    self.advance();
                    let name = self.ident()?;
                    self.expect_punct(":")?;
                    let ty = self.type_ref()?;
                    self.skip_until(";")?;
                    class.fields.push(FieldDecl {
                        names: vec![name],
                        ty,
                        specifiers: field_specifiers,
                        annotation: None,
                        initializer: None,
                    });
                    return Ok(());
                }
                "default" => {
                    self.advance();
                    let field = self.ident()?;
                    self.expect_punct("=")?;
                    match self.skip_bodies {
                        true => self.skip_until(";")?,
                        false => {
                            let value = self.expr()?;
                            self.expect_punct(";")?;
                            class.defaults.push(DefaultAssignment { field, value });
                        }
                    }
                    return Ok(());
                }
                "hint" => {
                    self.advance();
                    self.skip_until(";")?;
                    return Ok(());
                }
                "defaults" => {
                    self.advance();
                    self.skip_braces()?;
                    return Ok(());
                }
                _ if apply_specifier(&word, &mut function_specifiers, &mut field_specifiers) => {}
                "function" | "event" => {
                    let function = self.function(function_specifiers)?;
                    class.methods.push(function);
                    return Ok(());
                }
                _ => return self.error("expected member"),
            }

            self.advance();
        }
    }

    fn skip_until(&mut self, punct: &str) -> PResult<()> {
        let mut depth = 0i32;
        loop {
            match self.peek() {
                Tok::Eof => return self.error(&format!("expected '{punct}'")),
                Tok::Punct("(" | "{" | "[") => depth += 1,
                Tok::Punct(")" | "}" | "]") => depth -= 1,
                Tok::Punct(p) if *p == punct && depth == 0 => {
                    self.advance();
                    return Ok(());
                }
                _ => {}
            }
            self.advance();
        }
    }

    fn skip_braces(&mut self) -> PResult<()> {
        self.expect_punct("{")?;
        let mut depth = 1;
        while depth > 0 {
            match self.advance().tok {
                Tok::Punct("{") => depth += 1,
                Tok::Punct("}") => depth -= 1,
                Tok::Eof => return self.error("unbalanced braces"),
                _ => {}
            }
        }
        Ok(())
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        let name = self.ident()?;
        self.expect_punct("{")?;

        let mut members = Vec::new();
        while !self.eat_punct("}") {
            let member = self.ident()?;
            let value = match self.eat_punct("=") {
                true => {
                    let negative = self.eat_punct("-");
                    match self.advance().tok {
                        Tok::Int(v) => Some(if negative { -v } else { v }),
                        _ => return self.error("expected enum value"),
                    }
                }
                false => None,
            };
            members.push((member, value));

            if !self.eat_punct(",") {
                self.expect_punct("}")?;
                break;
            }
        }

        Ok(EnumDecl { name, members })
    }

    pub(super) fn field(&mut self, specifiers: FieldSpecifiers) -> PResult<FieldDecl> {
        if !self.eat_keyword("var") {
            return self.error("expected 'var'");
        }

        let mut names = vec![self.ident()?];
        while self.eat_punct(",") {
            names.push(self.ident()?);
        }
        self.expect_punct(":")?;
        let ty = self.type_ref()?;

        let initializer = match self.eat_punct("=") {
            true => Some(self.expr()?),
            false => None,
        };
        self.expect_punct(";")?;

        Ok(FieldDecl {
            names,
            ty,
            specifiers,
            annotation: None,
            initializer,
        })
    }

    pub(super) fn type_ref(&mut self) -> PResult<TypeRef> {
        let name = self.ident()?;
        let mut args = Vec::new();

        if self.eat_punct("<") {
            args.push(self.type_ref()?);
            while self.eat_punct(",") {
                args.push(self.type_ref()?);
            }
            self.expect_punct(">")?;
        }

        Ok(TypeRef { name, args })
    }

    fn function(&mut self, mut specifiers: FunctionSpecifiers) -> PResult<FunctionDecl> {
        let line = self.line();
        if self.eat_keyword("event") {
            specifiers.is_event = true;
        } else if !self.eat_keyword("function") {
            return self.error("expected 'function'");
        }

        let name = self.ident()?;
        self.expect_punct("(")?;

        let mut params = Vec::new();
        while !self.eat_punct(")") {
            let mut is_out = false;
            let mut is_optional = false;
            loop {
                if self.eat_keyword("out") {
                    is_out = true;
                } else if self.eat_keyword("optional") {
                    is_optional = true;
                } else {
                    break;
                }
            }

            let mut names = vec![self.ident()?];
            while self.eat_punct(",") {
                names.push(self.ident()?);
            }
            self.expect_punct(":")?;
            let ty = self.type_ref()?;

            params.extend(names.into_iter().map(|name| Param {
                name,
                ty: ty.clone(),
                is_out,
                is_optional,
            }));

            if !self.eat_punct(",") {
                self.expect_punct(")")?;
                break;
            }
        }

        let return_type = match self.eat_punct(":") {
            true => Some(self.type_ref()?),
            false => None,
        };

        let body = match self.is_punct("{") {
            true if self.skip_bodies => {
                self.skip_braces()?;
                Some(Vec::new())
            }
            true => Some(self.block()?),
            false => {
                self.expect_punct(";")?;
                None
            }
        };

        Ok(FunctionDecl {
            name,
            specifiers,
            params,
            return_type,
            body,
            annotation: None,
            line,
        })
    }

}

fn apply_specifier(
    word: &str,
    function: &mut FunctionSpecifiers,
    field: &mut FieldSpecifiers,
) -> bool {
    let visibility = match word {
        "private" => Some(Visibility::Private),
        "protected" => Some(Visibility::Protected),
        "public" => Some(Visibility::Public),
        _ => None,
    };

    if let Some(visibility) = visibility {
        function.visibility = visibility;
        field.visibility = visibility;
        return true;
    }

    match word {
        "final" => function.is_final = true,
        "latent" => function.is_latent = true,
        "entry" => function.is_entry = true,
        "timer" => function.is_timer = true,
        "exec" => function.is_exec = true,
        "quest" => function.is_quest = true,
        "storyscene" => function.is_storyscene = true,
        "reward" => function.is_reward = true,
        "cleanup" => function.is_cleanup = true,
        "native" => {}
        "editable" => field.is_editable = true,
        "saved" => field.is_saved = true,
        "const" => field.is_const = true,
        "inlined" => field.is_inlined = true,
        "optional" => {}
        _ => return false,
    }
    true
}
