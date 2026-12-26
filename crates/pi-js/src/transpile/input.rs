//! Await sites for Node's unsettled top-level await warning in --input-type=module.

use std::collections::HashMap;
use std::path::Path;

use oxc_ast::ast::{ArrowFunctionExpression, AwaitExpression, Function, Program};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::ScopeFlags;
use oxc_span::GetSpan;

use super::{Entry, PositionMap, TranspileOptions, Transpiled, TypeScriptMode, await_context, sourcemap};
use crate::JsError;

pub(crate) struct CliInput {
    pub module: Transpiled,
    pub stripped: Option<String>,
    pub generated: Option<String>,
    stack_map: Option<PositionMap>,
}

impl CliInput {
    pub fn register(self, file: &str) {
        let mapped = self.module.map.is_some().then(|| self.module.into());
        sourcemap::register_input(file, mapped, self.stack_map);
    }
}

pub(crate) fn cli_input(path: &Path, source: &str, mode: TypeScriptMode) -> Result<CliInput, JsError> {
    let mut entry = Entry { mode, stripped: None };
    let module = super::transpile_source(path, source, &TranspileOptions::default(), Some(&mut entry))?;
    let mut input = CliInput { module, stripped: entry.stripped, generated: None, stack_map: None };
    if mode == TypeScriptMode::Transform {
        // Node prints generated lines in the header but remaps ESM frames to the TypeScript.
        let map = input.module.map.take();
        if input.module.format == super::ModuleFormat::Esm {
            input.stack_map = map;
        }
        if input.module.code.contains("await") {
            let allocator = oxc_allocator::Allocator::default();
            let parsed = super::parse(&allocator, &input.module.code, super::source_type_for(path));
            if let Some((code, map)) = instrument(&input.module.code, &parsed.program) {
                input.generated = Some(std::mem::replace(&mut input.module.code, code));
                input.module.map = Some(map);
            }
        }
    }
    Ok(input)
}

#[derive(Default)]
struct Sites(HashMap<usize, u32>);

impl<'a> Visit<'a> for Sites {
    fn visit_function(&mut self, _: &Function<'a>, _: ScopeFlags) {}
    fn visit_arrow_function_expression(&mut self, _: &ArrowFunctionExpression<'a>) {}

    fn visit_await_expression(&mut self, expr: &AwaitExpression<'a>) {
        self.0.insert(expr.argument.span().start as usize, expr.span.start);
        walk::walk_await_expression(self, expr);
    }
}

pub(super) fn instrument(source: &str, program: &Program<'_>) -> Option<(String, PositionMap)> {
    if !source.contains("await") {
        return None;
    }
    let mut sites = Sites::default();
    sites.visit_program(program);
    let mut output = String::with_capacity(source.len());
    let mut tokens = vec![[0, 0, 0, 0]];
    let mut start = 0;
    let mut line = 0;
    let mut line_start = 0;
    let mut added = 0;
    for (offset, text) in await_context::edits(program) {
        for (i, _) in source[start..offset].match_indices('\n') {
            line += 1;
            tokens.push([line, 0, line, 0]);
            line_start = start + i + 1;
            added = 0;
        }
        output.push_str(&source[start..offset]);
        let before = output.len();
        // Only record the site once the operand has evaluated. A nested await can suspend first.
        if text == "__pi_aw("
            && let Some(site) = sites.0.get(&offset)
        {
            output.push_str(&format!("__pi_internal.commandLine.wait({site}, "));
        } else {
            output.push_str(text);
        }
        added += (output.len() - before) as u32;
        let column = (offset - line_start) as u32;
        tokens.push([line, column + added, line, column]);
        start = offset;
    }
    if start == 0 {
        return None;
    }
    for _ in source[start..].matches('\n') {
        line += 1;
        tokens.push([line, 0, line, 0]);
    }
    output.push_str(&source[start..]);
    Some((output, PositionMap::insertions(tokens)))
}
