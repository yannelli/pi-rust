//! The names a CommonJS file exports, found without running it, as Node's `cjs-module-lexer`
//! finds them: an ES module that imports the file links to these names before the file runs.
//! Like the lexer, the scan matches syntax only, without scopes or control flow.

use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, AssignmentExpression, AssignmentOperator, AssignmentTarget, BinaryExpression,
    BinaryOperator, BindingPattern, CallExpression, Expression, Function, ObjectExpression, ObjectPropertyKind,
    Program, PropertyKey, PropertyKind, Statement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::ScopeFlags;
use serde::{Deserialize, Serialize};

/// What a CommonJS file exports.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CjsExports {
    /// Names set on `exports` or `module.exports`.
    pub exports: Vec<String>,
    /// Specifiers whose exports the file exports again (`module.exports = require("x")`).
    pub reexports: Vec<String>,
}

pub(crate) fn collect(program: &Program<'_>, source: &str) -> CjsExports {
    if !source.contains("export") {
        return CjsExports::default();
    }
    let mut scan = Scan::default();
    scan.top_level(program);
    scan.visit_program(program);
    let unsafe_getters = scan.unsafe_getters;
    let exports = scan.exports.into_iter().filter(|name| !unsafe_getters.contains(name)).collect();
    let mut reexports = scan.star_reexports;
    for specifier in scan.assign_reexports {
        if !reexports.contains(&specifier) {
            reexports.push(specifier);
        }
    }
    CjsExports { exports, reexports }
}

#[derive(Default)]
struct Scan {
    exports: Vec<String>,
    /// Names an `Object.defineProperty` defines in a form the lexer does not read; these are
    /// left out even where another form sets them.
    unsafe_getters: HashSet<String>,
    /// From the last `module.exports = require(..)` or `module.exports = { ...require(..) }`.
    assign_reexports: Vec<String>,
    /// From top-level `__exportStar(require(..))` and Babel's `Object.keys(_x).forEach(..)`.
    star_reexports: Vec<String>,
}

impl Scan {
    fn add(&mut self, name: &str) {
        if !self.exports.iter().any(|known| known == name) {
            self.exports.push(name.to_string());
        }
    }

    fn add_star(&mut self, specifier: &str) {
        if !self.star_reexports.iter().any(|known| known == specifier) {
            self.star_reexports.push(specifier.to_string());
        }
    }

    /// Re-exports the lexer reads only at the top level, as transpilers write them.
    fn top_level(&mut self, program: &Program<'_>) {
        let mut required: HashMap<&str, &str> = HashMap::new();
        for statement in &program.body {
            if let Statement::VariableDeclaration(declaration) = statement {
                for declarator in &declaration.declarations {
                    if let BindingPattern::BindingIdentifier(id) = &declarator.id
                        && let Some(init) = &declarator.init
                        && let Some(specifier) = required_module(init)
                    {
                        required.insert(id.name.as_str(), specifier);
                    }
                }
            }
        }
        for statement in &program.body {
            if let Statement::ExpressionStatement(statement) = statement {
                TopLevelCalls { scan: self, required: &required }.visit_expression(&statement.expression);
            }
        }
    }

    /// `__exportStar(require("x"), exports)`, `tslib.__exportStar(..)`, `__export(require("x"))`,
    /// or Babel's `Object.keys(_x).forEach(function (key) { .. exports[key] = _x[key] .. })`.
    fn star_call(&mut self, call: &CallExpression<'_>, required: &HashMap<&str, &str>) {
        let callee = match &call.callee {
            Expression::Identifier(id) => Some(id.name.as_str()),
            Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
            _ => None,
        };
        if matches!(callee, Some("__export" | "__exportStar")) {
            if let Some(specifier) = call.arguments.first().and_then(Argument::as_expression).and_then(require_call) {
                self.add_star(specifier);
            }
            return;
        }
        if let Expression::StaticMemberExpression(member) = &call.callee
            && member.property.name == "forEach"
            && let Expression::CallExpression(keys) = &member.object
            && is_member(&keys.callee, "Object", "keys")
            && let [Argument::Identifier(source)] = keys.arguments.as_slice()
            && let Some(specifier) = required.get(source.name.as_str())
            && let [callback] = call.arguments.as_slice()
            && copies_keys(callback, source.name.as_str())
        {
            self.add_star(specifier);
        }
    }

    /// `module.exports = { a, b: c, 'd': e, ...require("x") }`: names up to the first property
    /// the lexer does not read.
    fn literal(&mut self, object: &ObjectExpression<'_>) {
        for property in &object.properties {
            let property = match property {
                ObjectPropertyKind::SpreadProperty(spread) => {
                    match (&spread.argument, require_call(&spread.argument)) {
                        (_, Some(specifier)) => self.assign_reexports.push(specifier.to_string()),
                        (Expression::Identifier(_), None) => {}
                        _ => return,
                    }
                    continue;
                }
                ObjectPropertyKind::ObjectProperty(property) => property,
            };
            if property.computed || property.kind != PropertyKind::Init {
                return;
            }
            let (name, identifier) = match &property.key {
                PropertyKey::StaticIdentifier(id) => (id.name.as_str(), true),
                PropertyKey::StringLiteral(literal) => (literal.value.as_str(), false),
                _ => return,
            };
            if property.shorthand {
                self.add(name);
                continue;
            }
            if property.method {
                // The lexer reads `a` of `a() {}` and stops at the parenthesis.
                if identifier {
                    self.add(name);
                }
                return;
            }
            match &property.value {
                Expression::Identifier(_)
                | Expression::BooleanLiteral(_)
                | Expression::NullLiteral(_)
                | Expression::ThisExpression(_) => self.add(name),
                value if starts_with_word(value) => {
                    self.add(name);
                    return;
                }
                _ => return,
            }
        }
    }

    /// `Object.defineProperty(exports, "name", descriptor)`.
    fn define(&mut self, call: &CallExpression<'_>) {
        if !is_member(&call.callee, "Object", "defineProperty") {
            return;
        }
        let [target, Argument::StringLiteral(name), rest @ ..] = call.arguments.as_slice() else { return };
        if !target.as_expression().is_some_and(is_exports) {
            return;
        }
        let name = name.value.as_str();
        if readable_descriptor(rest) {
            self.add(name);
        } else {
            self.unsafe_getters.insert(name.to_string());
        }
    }
}

impl<'a> Visit<'a> for Scan {
    fn visit_assignment_expression(&mut self, assignment: &AssignmentExpression<'a>) {
        if assignment.operator == AssignmentOperator::Assign {
            match &assignment.left {
                AssignmentTarget::StaticMemberExpression(member) if is_exports(&member.object) => {
                    self.add(member.property.name.as_str());
                }
                AssignmentTarget::StaticMemberExpression(member)
                    if is_module_exports(&member.object, member.property.name.as_str()) =>
                {
                    if let Some(specifier) = leading_require(&assignment.right) {
                        self.assign_reexports = vec![specifier.to_string()];
                    } else if let Expression::ObjectExpression(object) = &assignment.right {
                        self.assign_reexports.clear();
                        self.literal(object);
                    }
                }
                AssignmentTarget::ComputedMemberExpression(member) if is_exports(&member.object) => {
                    if let Expression::StringLiteral(name) = &member.expression {
                        self.add(name.value.as_str());
                    }
                }
                _ => {}
            }
        }
        walk::walk_assignment_expression(self, assignment);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.define(call);
        walk::walk_call_expression(self, call);
    }

    /// The lexer reads `exports.a` followed by `=`, so also `typeof exports.a === b`.
    fn visit_binary_expression(&mut self, binary: &BinaryExpression<'a>) {
        if matches!(binary.operator, BinaryOperator::Equality | BinaryOperator::StrictEquality) {
            match last_operand(&binary.left) {
                Expression::StaticMemberExpression(member) if is_exports(&member.object) => {
                    self.add(member.property.name.as_str());
                }
                Expression::ComputedMemberExpression(member) if is_exports(&member.object) => {
                    if let Expression::StringLiteral(name) = &member.expression {
                        self.add(name.value.as_str());
                    }
                }
                _ => {}
            }
        }
        walk::walk_binary_expression(self, binary);
    }
}

/// Reads the star re-exports of a top-level statement outside functions, as of
/// `0 && __export(require("x"))`.
struct TopLevelCalls<'s, 'r> {
    scan: &'s mut Scan,
    required: &'s HashMap<&'r str, &'r str>,
}

impl<'a> Visit<'a> for TopLevelCalls<'_, '_> {
    fn visit_function(&mut self, _function: &Function<'a>, _flags: ScopeFlags) {}

    fn visit_arrow_function_expression(&mut self, _arrow: &ArrowFunctionExpression<'a>) {}

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.scan.star_call(call, self.required);
        walk::walk_call_expression(self, call);
    }
}

/// The operand that ends the expression's text: `exports.a` of `typeof exports.a` or `1 + exports.a`.
fn last_operand<'s, 'a>(expression: &'s Expression<'a>) -> &'s Expression<'a> {
    match expression {
        Expression::UnaryExpression(unary) => last_operand(&unary.argument),
        Expression::BinaryExpression(binary) => last_operand(&binary.right),
        expression => expression,
    }
}

/// `exports` or `module.exports`.
fn is_exports(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Identifier(id) => id.name == "exports",
        Expression::StaticMemberExpression(member) => is_module_exports(&member.object, member.property.name.as_str()),
        _ => false,
    }
}

/// Whether `object.property` is `module.exports`.
fn is_module_exports(object: &Expression<'_>, property: &str) -> bool {
    property == "exports" && matches!(object, Expression::Identifier(id) if id.name == "module")
}

fn is_member(expression: &Expression<'_>, object: &str, property: &str) -> bool {
    matches!(expression, Expression::StaticMemberExpression(member)
        if member.property.name == property && matches!(&member.object, Expression::Identifier(id) if id.name == object))
}

/// The specifier of `require("x")`.
fn require_call<'s>(expression: &'s Expression<'_>) -> Option<&'s str> {
    let Expression::CallExpression(call) = expression else { return None };
    match (&call.callee, call.arguments.as_slice()) {
        (Expression::Identifier(callee), [Argument::StringLiteral(specifier)]) if callee.name == "require" => {
            Some(specifier.value.as_str())
        }
        _ => None,
    }
}

/// The specifier of a `require("x")` the expression starts with, as in
/// `module.exports = require("x").y`: the lexer does not read past the call.
fn leading_require<'s>(expression: &'s Expression<'_>) -> Option<&'s str> {
    match expression {
        Expression::StaticMemberExpression(member) => leading_require(&member.object),
        Expression::ComputedMemberExpression(member) => leading_require(&member.object),
        Expression::CallExpression(call) => require_call(expression).or_else(|| leading_require(&call.callee)),
        Expression::LogicalExpression(logical) => leading_require(&logical.left),
        Expression::BinaryExpression(binary) => leading_require(&binary.left),
        Expression::ConditionalExpression(conditional) => leading_require(&conditional.test),
        Expression::SequenceExpression(sequence) => sequence.expressions.first().and_then(leading_require),
        _ => None,
    }
}

/// The specifier of `require("x")` or `_interopRequireWildcard(require("x"))`.
fn required_module<'s>(expression: &'s Expression<'_>) -> Option<&'s str> {
    if let Some(specifier) = require_call(expression) {
        return Some(specifier);
    }
    let Expression::CallExpression(call) = expression else { return None };
    match (&call.callee, call.arguments.as_slice()) {
        (Expression::Identifier(callee), [argument]) if callee.name == "_interopRequireWildcard" => {
            argument.as_expression().and_then(require_call)
        }
        _ => None,
    }
}

/// A `forEach` callback that copies each `key` of `source` to `exports`, by assignment or with
/// `Object.defineProperty`, possibly behind an `if`.
fn copies_keys(callback: &Argument<'_>, source: &str) -> bool {
    let Argument::FunctionExpression(function) = callback else { return false };
    let Some(body) = &function.body else { return false };
    let copies = |statement: &Statement<'_>| {
        let Statement::ExpressionStatement(statement) = statement else { return false };
        match &statement.expression {
            Expression::AssignmentExpression(assignment) => {
                matches!(&assignment.left, AssignmentTarget::ComputedMemberExpression(member) if is_exports(&member.object))
                    && matches!(&assignment.right, Expression::ComputedMemberExpression(member)
                        if matches!(&member.object, Expression::Identifier(id) if id.name == source))
            }
            Expression::CallExpression(call) => {
                is_member(&call.callee, "Object", "defineProperty")
                    && call.arguments.first().and_then(Argument::as_expression).is_some_and(is_exports)
            }
            _ => false,
        }
    };
    body.statements.iter().any(|statement| match statement {
        Statement::IfStatement(branch) => copies(&branch.consequent),
        statement => copies(statement),
    })
}

/// A descriptor the lexer reads: `{ value: .. }` or `{ get() { return a.b } }`, either after
/// `enumerable: true`.
fn readable_descriptor(rest: &[Argument<'_>]) -> bool {
    let [Argument::ObjectExpression(descriptor), extra @ ..] = rest else { return false };
    let properties: Vec<_> = descriptor
        .properties
        .iter()
        .map(|property| match property {
            ObjectPropertyKind::ObjectProperty(property)
                if !property.computed && !property.shorthand && property.kind == PropertyKind::Init =>
            {
                match &property.key {
                    PropertyKey::StaticIdentifier(id) => Some((id.name.as_str(), property)),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    let mut index = 0;
    if let Some(Some(("enumerable", property))) = properties.first()
        && !property.method
        && matches!(&property.value, Expression::BooleanLiteral(value) if value.value)
    {
        index = 1;
    }
    match properties.get(index) {
        Some(Some(("value", property))) => !property.method,
        Some(Some(("get", property))) => {
            index + 1 == properties.len() && extra.is_empty() && returns_reference(&property.value)
        }
        _ => false,
    }
}

/// `function () { return a; }`, also `return a.b` or `return a["b"]`.
fn returns_reference(value: &Expression<'_>) -> bool {
    let Expression::FunctionExpression(function) = value else { return false };
    if function.r#async || function.generator || !function.params.items.is_empty() || function.params.rest.is_some() {
        return false;
    }
    let Some(body) = &function.body else { return false };
    if !body.directives.is_empty() {
        return false;
    }
    let [Statement::ReturnStatement(statement)] = body.statements.as_slice() else { return false };
    match &statement.argument {
        Some(Expression::Identifier(_)) => true,
        Some(Expression::StaticMemberExpression(member)) => matches!(&member.object, Expression::Identifier(_)),
        Some(Expression::ComputedMemberExpression(member)) => {
            matches!(&member.object, Expression::Identifier(_))
                && matches!(&member.expression, Expression::StringLiteral(_))
        }
        _ => false,
    }
}

/// Whether the expression's text starts with a word (an identifier or keyword), which the lexer
/// reads as a property value before it stops at the next token.
fn starts_with_word(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Identifier(_)
        | Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::ThisExpression(_)
        | Expression::Super(_)
        | Expression::FunctionExpression(_)
        | Expression::ClassExpression(_)
        | Expression::NewExpression(_)
        | Expression::AwaitExpression(_)
        | Expression::YieldExpression(_)
        | Expression::ImportMeta(_)
        | Expression::NewTarget(_)
        | Expression::ImportExpression(_) => true,
        Expression::UnaryExpression(unary) => unary.operator.is_keyword(),
        Expression::StaticMemberExpression(member) => starts_with_word(&member.object),
        Expression::ComputedMemberExpression(member) => starts_with_word(&member.object),
        Expression::PrivateFieldExpression(member) => starts_with_word(&member.object),
        Expression::CallExpression(call) => starts_with_word(&call.callee),
        Expression::TaggedTemplateExpression(tagged) => starts_with_word(&tagged.tag),
        Expression::BinaryExpression(binary) => starts_with_word(&binary.left),
        Expression::LogicalExpression(logical) => starts_with_word(&logical.left),
        Expression::ConditionalExpression(conditional) => starts_with_word(&conditional.test),
        Expression::SequenceExpression(sequence) => sequence.expressions.first().is_some_and(starts_with_word),
        _ => false,
    }
}

#[cfg(test)]
#[path = "cjs_exports_tests.rs"]
mod tests;
