//! Position maps from transpiled code back to the original source, and stack trace rewriting.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::Transpiled;

/// A 1-based line and column in the original file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourcePosition {
    pub line: u32,
    pub column: u32,
}

/// Mapping tokens `[generated line, generated column, original line, original column]`, 0-based
/// and sorted by generated position.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PositionMap {
    pub(super) tokens: Vec<[u32; 4]>,
}

impl PositionMap {
    pub(crate) fn from_source_map(map: &oxc_sourcemap::SourceMap<'_>) -> Self {
        let mut tokens: Vec<[u32; 4]> = map
            .get_tokens()
            .map(|token| [token.get_dst_line(), token.get_dst_col(), token.get_src_line(), token.get_src_col()])
            .collect();
        tokens.sort_unstable();
        Self { tokens }
    }

    pub(super) fn insertions(tokens: Vec<[u32; 4]>) -> Self {
        Self { tokens }
    }

    pub(super) fn remap(&mut self, input: &Self) {
        for [_, _, line, column] in &mut self.tokens {
            if let Some(original) = input.original(*line + 1, *column + 1) {
                *line = original.line - 1;
                *column = original.column - 1;
            }
        }
    }

    /// Map a 1-based generated position to the original one.
    pub fn original(&self, line: u32, column: u32) -> Option<SourcePosition> {
        let key = [line.checked_sub(1)?, column.saturating_sub(1), u32::MAX, u32::MAX];
        let index = self.tokens.partition_point(|token| token <= &key);
        let token = self.tokens.get(index.checked_sub(1)?)?;
        if token[0] != key[0] {
            // No token earlier on this line: use the line's first token.
            let first = self.tokens.get(index).filter(|token| token[0] == key[0])?;
            return Some(SourcePosition { line: first[2] + 1, column: first[3] + 1 });
        }
        Some(SourcePosition { line: token[2] + 1, column: token[3] + 1 + (key[1] - token[1]) })
    }
}

/// The tokens of the map registered for `file`, for `module.findSourceMap`.
pub(crate) fn registered_tokens(file: &str) -> Option<Vec<[u32; 4]>> {
    REGISTRY.with(|registry| registry.borrow().get(file).and_then(|entry| entry.map().map(|map| map.tokens.clone())))
}

struct Registered {
    /// The transpiled file, for its map; `None` when the code is the original text.
    transpiled: Option<Arc<Transpiled>>,
    /// Characters the loader put before the code on the first line.
    first_line_offset: u32,
    /// Transformed CLI modules map stack frames one step further than the diagnostic header.
    stack_map: Option<Box<PositionMap>>,
}

impl Registered {
    fn map(&self) -> Option<&PositionMap> {
        self.transpiled.as_ref()?.map.as_ref()
    }

    fn original(&self, line: u32, column: u32) -> Option<SourcePosition> {
        let column = if line == 1 { column.saturating_sub(self.first_line_offset).max(1) } else { column };
        match self.map() {
            Some(map) => map.original(line, column),
            None => Some(SourcePosition { line, column }),
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<HashMap<String, Registered>> = RefCell::new(HashMap::new());
    static TYPED: RefCell<HashMap<String, HashMap<String, Registered>>> = RefCell::new(HashMap::new());
}

/// Record how the module named `file` maps back to its source, for stack rewriting.
pub(crate) fn register_source_map(file: &str, transpiled: Option<Arc<Transpiled>>, first_line_offset: u32) {
    REGISTRY.with(|registry| {
        registry.borrow_mut().insert(file.to_string(), Registered { transpiled, first_line_offset, stack_map: None });
    });
}

pub(super) fn register_input(file: &str, transpiled: Option<Arc<Transpiled>>, stack_map: Option<PositionMap>) {
    REGISTRY.with(|registry| {
        let entry = Registered { transpiled, first_line_offset: 0, stack_map: stack_map.map(Box::new) };
        registry.borrow_mut().insert(file.to_string(), entry);
    });
}

/// Hook sources can differ for each effective import type at the same URL.
pub(crate) fn register_module_map(
    file: &str,
    kind: Option<&str>,
    transpiled: Option<Arc<Transpiled>>,
    first_line_offset: u32,
) {
    let Some(kind) = kind else { return register_source_map(file, transpiled, first_line_offset) };
    TYPED.with_borrow_mut(|maps| {
        let registry = maps.entry(kind.to_owned()).or_default();
        registry.insert(file.to_owned(), Registered { transpiled, first_line_offset, stack_map: None });
    });
}

pub(crate) fn remap_stack(stack: &str) -> String {
    remap_typed_stack(stack, &[])
}

/// Rewrite QuickJS stack frames without changing the filenames visible to JavaScript.
pub(crate) fn remap_typed_stack(stack: &str, types: &[Option<String>]) -> String {
    REGISTRY.with_borrow(|registry| {
        TYPED.with_borrow(|typed| {
            if registry.is_empty() && typed.is_empty() {
                return stack.to_owned();
            }
            stack
                .lines()
                .enumerate()
                .map(|(index, line)| match types.get(index).and_then(Option::as_deref) {
                    Some(kind) => typed.get(kind).map_or_else(|| line.to_owned(), |maps| remap_frame(line, maps)),
                    None => remap_frame(line, registry),
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    })
}

fn remap_frame(line: &str, registry: &HashMap<String, Registered>) -> String {
    let (head, location, tail) = match line.rfind('(') {
        Some(open) if line.ends_with(')') => (&line[..=open], &line[open + 1..line.len() - 1], ")"),
        _ => match line.find("at ") {
            Some(at) => (&line[..at + 3], &line[at + 3..], ""),
            None => return line.to_string(),
        },
    };
    let Some((file, line_number, column)) = split_location(location) else {
        return line.to_string();
    };
    let Some(entry) = registry.get(file) else {
        return line.to_string();
    };
    match entry.original(line_number, column) {
        Some(position) => {
            if let Some(map) = &entry.stack_map
                && let Some(base) = file.strip_suffix("[eval1]")
                && let Some(original) = map.original(position.line, position.column)
            {
                return format!("{head}{base}[eval]:{}:{}{tail}", original.line, original.column);
            }
            format!("{head}{file}:{}:{}{tail}", position.line, position.column)
        }
        None => line.to_string(),
    }
}

/// The position in the file as written of a QuickJS position in `file`; the same position for a
/// file the loader did not register.
pub(crate) fn original_position(file: &str, line: u32, column: u32) -> Option<SourcePosition> {
    REGISTRY.with(|registry| match registry.borrow().get(file) {
        Some(entry) => entry.original(line, column),
        None => Some(SourcePosition { line, column }),
    })
}

fn split_location(location: &str) -> Option<(&str, u32, u32)> {
    let (rest, column) = location.rsplit_once(':')?;
    let (file, line) = rest.rsplit_once(':')?;
    Some((file, line.parse().ok()?, column.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_generated_positions_to_original_ones() {
        let map = PositionMap { tokens: vec![[0, 0, 2, 0], [0, 6, 2, 10], [3, 2, 7, 4]] };
        assert_eq!(map.original(1, 1), Some(SourcePosition { line: 3, column: 1 }));
        assert_eq!(map.original(1, 8), Some(SourcePosition { line: 3, column: 12 }));
        assert_eq!(map.original(4, 1), Some(SourcePosition { line: 8, column: 5 }));
        assert_eq!(map.original(9, 1), None);
    }

    #[test]
    fn rewrites_registered_frames_only() {
        let map = PositionMap { tokens: vec![[1, 0, 4, 2]] };
        let transpiled = Transpiled {
            code: String::new(),
            format: crate::transpile::ModuleFormat::Esm,
            free_globals: Default::default(),
            map: Some(map),
            requests: Default::default(),
            cjs_exports: Default::default(),
        };
        register_source_map("/x/a.ts", Some(Arc::new(transpiled)), 0);
        register_source_map("/x/b.js", None, 10);
        let stack = "    at f (/x/a.ts:2:5)\n    at /x/b.js:1:15\n    at g (/x/c.js:1:1)";
        assert_eq!(remap_stack(stack), "    at f (/x/a.ts:5:7)\n    at /x/b.js:1:5\n    at g (/x/c.js:1:1)");
    }
}
