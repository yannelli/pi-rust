//! The modules a file asks for: static `import` and `export ... from` specifiers, and string
//! literals passed to `require`. Prefetching follows them to transpile a module graph early.

use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, CallExpression, ConditionalExpression, Expression, Function, IfStatement,
    LogicalExpression, Program, Statement, SwitchStatement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::ScopeFlags;
use serde::{Deserialize, Serialize};

/// Specifiers a file requests, in source order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleRequests {
    /// Static `import` and `export ... from` specifiers that remain at run time.
    pub imports: Vec<String>,
    /// `require("...")` specifiers outside functions and conditions, which run when the module
    /// loads.
    pub requires: Vec<String>,
    /// Whether a static import or export has attributes (`with { type: "json" }`).
    #[serde(default)]
    pub attributes: bool,
}

fn static_imports<'a>(
    program: &'a Program<'a>,
) -> impl Iterator<Item = (&'a str, Option<&'a oxc_ast::ast::WithClause<'a>>)> {
    program.body.iter().filter_map(|statement| {
        let (specifier, with_clause) = match statement {
            Statement::ImportDeclaration(import) if import.import_kind.is_value() => {
                (&import.source.value, &import.with_clause)
            }
            Statement::ExportAllDeclaration(export) if export.export_kind.is_value() => {
                (&export.source.value, &export.with_clause)
            }
            Statement::ExportFromDeclaration(export) if export.export_kind.is_value() => {
                (&export.source.value, &export.with_clause)
            }
            _ => return None,
        };
        Some((specifier.as_str(), with_clause.as_deref()))
    })
}

/// Only reparse files with attributes when a loader hook needs their values.
pub(crate) fn attributed_imports(source: &str) -> serde_json::Value {
    let allocator = oxc_allocator::Allocator::default();
    let parsed = super::parse(&allocator, source, oxc_span::SourceType::mjs());
    static_imports(&parsed.program)
        .map(|(specifier, clause)| {
            let attributes = clause
                .into_iter()
                .flat_map(|c| &c.with_entries)
                .map(|item| {
                    (item.key.as_arena_str().to_string(), serde_json::Value::String(item.value.value.to_string()))
                })
                .collect::<serde_json::Map<_, _>>();
            serde_json::json!({ "specifier": specifier, "attributes": attributes })
        })
        .collect()
}

/// The requests of `program`; for TypeScript, the program after the transform removed the imports
/// that only types use. `source` is the text of the file.
pub(crate) fn collect(program: &Program<'_>, source: &str) -> ModuleRequests {
    let mut imports: Vec<String> = Vec::new();
    let mut attributes = false;
    for (specifier, with_clause) in static_imports(program) {
        attributes |= with_clause.is_some();
        if !imports.iter().any(|known| known == specifier) {
            imports.push(specifier.to_string());
        }
    }
    let mut requires = RequireCalls::default();
    if source.contains("require") {
        requires.visit_program(program);
    }
    ModuleRequests { imports, requires: requires.0, attributes }
}

#[derive(Default)]
struct RequireCalls(Vec<String>);

impl<'a> Visit<'a> for RequireCalls {
    fn visit_function(&mut self, _function: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _arrow: &ArrowFunctionExpression<'a>) {}

    fn visit_if_statement(&mut self, statement: &IfStatement<'a>) {
        self.visit_expression(&statement.test);
    }

    fn visit_conditional_expression(&mut self, expression: &ConditionalExpression<'a>) {
        self.visit_expression(&expression.test);
    }

    fn visit_logical_expression(&mut self, expression: &LogicalExpression<'a>) {
        self.visit_expression(&expression.left);
    }

    fn visit_switch_statement(&mut self, statement: &SwitchStatement<'a>) {
        self.visit_expression(&statement.discriminant);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Expression::Identifier(callee) = &call.callee
            && callee.name.as_str() == "require"
            && let [Argument::StringLiteral(specifier)] = call.arguments.as_slice()
        {
            self.0.push(specifier.value.to_string());
        }
        walk::walk_call_expression(self, call);
    }
}
