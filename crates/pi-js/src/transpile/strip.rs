//! Syntax that requires code generation rather than erasure in Node's TypeScript input.

use oxc_ast::ast::{
    Declaration, FormalParameter, Program, Statement, TSAsExpression, TSEnumDeclaration, TSExportAssignment,
    TSImportEqualsDeclaration, TSNamespaceDeclaration, TSNamespaceDeclarationBody, TSNamespaceDeclarationKind,
    TSNonNullExpression, TSSatisfiesExpression, TSTypeAnnotation, TSTypeAssertion, TSTypeParameterDeclaration,
    TSTypeParameterInstantiation,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::{GetSpan, Span};

use crate::JsError;

pub(super) fn display_source(program: &Program<'_>, source: &str) -> Result<String, JsError> {
    let mut visitor = StripOnly { source, ..Default::default() };
    visitor.visit_program(program);
    if let Some((span, message)) = visitor.first {
        return Err(syntax_error(source, span, "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX", message));
    }
    // Node displays the stripped text at the original positions, not the generated JS.
    let mut bytes = source.as_bytes().to_owned();
    for span in visitor.erased {
        for byte in &mut bytes[span.start as usize..span.end as usize] {
            if !matches!(*byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    }
    Ok(String::from_utf8(bytes).expect("AST spans end on UTF-8 boundaries"))
}

pub(super) fn invalid(source: &str, diagnostic: &oxc_diagnostics::OxcDiagnostic) -> JsError {
    let offset = diagnostic.labels.first().map_or(0, |label| label.offset() as usize);
    let mut start = offset.min(source.len());
    while !source.is_char_boundary(start) {
        start -= 1;
    }
    let token = source[start..].chars().next();
    let end = start + token.map_or(0, char::len_utf8);
    let message = match (diagnostic.message.as_ref(), token) {
        ("Unexpected token", Some(token)) if source[..start].trim_end().ends_with(':') => format!(
            "Unexpected token `{token}`. Expected an identifier, void, yield, null, await, break, a string literal, a numeric literal, true, false, `, -, import, this, typeof, {{, [, ("
        ),
        ("Unexpected token", _) => "Expression expected".to_owned(),
        _ => diagnostic.message.to_string(),
    };
    syntax_error(source, Span::new(start as u32, end as u32), "ERR_INVALID_TYPESCRIPT_SYNTAX", message)
}

fn syntax_error(source: &str, span: Span, code: &str, message: String) -> JsError {
    let (line, column) = super::line_column(source, span.start as usize);
    let affected = span.source_text(source);
    let height = affected.matches('\n').count();
    let mut header = format!("[eval]:{line}\n");
    for (index, text) in source.lines().enumerate().take(line + height).skip(line.saturating_sub(2)) {
        if height > 0 {
            header.push_str(if index + 1 == line || index + 1 == line + height { "  > " } else { "    " });
        }
        header.push_str(text);
        header.push('\n');
    }
    if height == 0 {
        header.push_str(&" ".repeat(column - 1));
        header.push_str(&"^".repeat(affected.chars().count().max(1)));
        header.push('\n');
    }
    JsError::with_name("SyntaxError", message).with_code(code).with_data("header", header)
}

#[derive(Default)]
struct StripOnly<'s> {
    source: &'s str,
    first: Option<(Span, String)>,
    erased: Vec<Span>,
}

impl StripOnly<'_> {
    fn unsupported(&mut self, span: Span, kind: &str) {
        self.first.get_or_insert_with(|| (span, format!("TypeScript {kind} is not supported in strip-only mode")));
    }
}

fn has_runtime_code(body: &TSNamespaceDeclarationBody<'_>) -> bool {
    match body {
        TSNamespaceDeclarationBody::TSNamespaceDeclaration(inner) => has_runtime_code(&inner.body),
        TSNamespaceDeclarationBody::TSModuleBlock(block) => block.body.iter().any(|statement| {
            let declaration = match statement {
                Statement::ExportDeclaration(export) => Some(&export.declaration),
                _ => statement.as_declaration(),
            };
            match declaration {
                Some(Declaration::TSNamespaceDeclaration(inner)) => !inner.declare && has_runtime_code(&inner.body),
                Some(decl) => !decl.declare() && !decl.is_type(),
                None => !statement.is_typescript_syntax(),
            }
        }),
    }
}

impl<'a> Visit<'a> for StripOnly<'_> {
    fn visit_statement(&mut self, it: &Statement<'a>) {
        let declaration = match it {
            Statement::ExportDeclaration(export) => Some(&export.declaration),
            _ => it.as_declaration(),
        };
        let erased = match declaration {
            Some(Declaration::TSNamespaceDeclaration(ns)) if ns.kind == TSNamespaceDeclarationKind::Module => false,
            Some(decl) => decl.is_type() || decl.declare(),
            None => matches!(it, Statement::ImportDeclaration(decl) if decl.import_kind.is_type()),
        };
        if erased {
            self.erased.push(it.span());
        } else {
            walk::walk_statement(self, it);
        }
    }

    fn visit_ts_type_annotation(&mut self, it: &TSTypeAnnotation<'a>) {
        self.erased.push(it.span);
    }

    fn visit_ts_type_parameter_declaration(&mut self, it: &TSTypeParameterDeclaration<'a>) {
        self.erased.push(it.span);
    }

    fn visit_ts_type_parameter_instantiation(&mut self, it: &TSTypeParameterInstantiation<'a>) {
        self.erased.push(it.span);
    }

    fn visit_ts_as_expression(&mut self, it: &TSAsExpression<'a>) {
        self.visit_expression(&it.expression);
        self.erased.push(Span::new(it.expression.span().end, it.span.end));
    }

    fn visit_ts_satisfies_expression(&mut self, it: &TSSatisfiesExpression<'a>) {
        self.visit_expression(&it.expression);
        self.erased.push(Span::new(it.expression.span().end, it.span.end));
    }

    fn visit_ts_non_null_expression(&mut self, it: &TSNonNullExpression<'a>) {
        self.visit_expression(&it.expression);
        self.erased.push(Span::new(it.expression.span().end, it.span.end));
    }

    fn visit_ts_enum_declaration(&mut self, it: &TSEnumDeclaration<'a>) {
        if !it.declare {
            self.unsupported(it.span, "enum");
        }
    }

    fn visit_ts_namespace_declaration(&mut self, it: &TSNamespaceDeclaration<'a>) {
        if it.kind == TSNamespaceDeclarationKind::Module {
            self.first.get_or_insert_with(|| {
                let prefix = Span::new(it.span.start, it.id.span.start).source_text(self.source);
                let start = it.span.start + prefix.find("module").unwrap_or(0) as u32;
                (Span::new(start, it.id.span.end), "`module` keyword is not supported. Use `namespace` instead.".into())
            });
        } else if !it.declare && has_runtime_code(&it.body) {
            self.unsupported(it.span, "namespace declaration");
        } else {
            self.erased.push(it.span);
        }
    }

    fn visit_formal_parameter(&mut self, it: &FormalParameter<'a>) {
        if it.has_modifier() {
            self.unsupported(Span::new(it.pattern.span().start, it.span.end), "parameter property");
        } else {
            walk::walk_formal_parameter(self, it);
        }
    }

    fn visit_ts_type_assertion(&mut self, it: &TSTypeAssertion<'a>) {
        self.first.get_or_insert_with(|| (it.span, "The angle-bracket syntax for type assertions, `<T>expr`, is not supported in type strip mode. Instead, use the 'as' syntax: `expr as T`.".into()));
    }

    fn visit_ts_import_equals_declaration(&mut self, it: &TSImportEqualsDeclaration<'a>) {
        if !it.import_kind.is_type() {
            self.unsupported(it.span, "import equals declaration");
        } else {
            self.erased.push(it.span);
        }
    }

    fn visit_ts_export_assignment(&mut self, it: &TSExportAssignment<'a>) {
        self.unsupported(it.span, "export assignment");
    }
}
