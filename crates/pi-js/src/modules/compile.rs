//! ES modules compiled to QuickJS bytecode on the prefetch workers and handed to the JavaScript
//! thread of the same process, which loads the bytecode in place of parsing the source again.
//! This module needs FFI: QuickJS cannot check bytecode, so loading it is `unsafe`.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::{Declared, WriteOptions};
use rquickjs::{Context, Ctx, Module, Runtime};

use crate::transpile::Transpiled;

/// Source text one context compiles before a new one replaces it and frees its modules.
const CONTEXT_SOURCE_BYTES: usize = 4 * 1024 * 1024;

/// Bytecode [`Compiler::compile`] produced in this process.
pub(crate) struct Bytecode(Vec<u8>);

impl Bytecode {
    pub(crate) fn load<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Module<'js, Declared>> {
        // SAFETY: only `Compiler::compile` makes a `Bytecode`, from `JS_WriteObject` of the
        // QuickJS linked into this process, and nothing changes the bytes in between.
        unsafe { Module::load(ctx.clone(), &self.0) }
    }
}

/// A QuickJS engine that only compiles. Every import resolves to one empty module: compiling
/// needs a module for each request, and exports are not looked up before linking.
pub(crate) struct Compiler {
    runtime: Runtime,
    context: Context,
    compiled: usize,
}

struct EmptyModules;

impl Resolver for EmptyModules {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        _base: &str,
        _name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        Ok("empty".into())
    }
}

impl Loader for EmptyModules {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        Module::declare(ctx.clone(), name, "")
    }
}

impl Compiler {
    pub(crate) fn new(max_stack_size: usize) -> rquickjs::Result<Self> {
        let runtime = Runtime::new()?;
        runtime.set_max_stack_size(max_stack_size);
        runtime.set_loader(EmptyModules, EmptyModules);
        let context = Context::full(&runtime)?;
        Ok(Self { runtime, context, compiled: 0 })
    }

    /// The bytecode of module `name`; `None` when it does not compile, which the JavaScript
    /// thread then reports from the source.
    pub(crate) fn compile(&mut self, name: &str, text: String) -> Option<Bytecode> {
        if self.compiled > CONTEXT_SOURCE_BYTES {
            self.context = Context::full(&self.runtime).ok()?;
            self.compiled = 0;
        }
        self.compiled += text.len();
        self.context.with(|ctx| {
            let bytes =
                Module::declare(ctx.clone(), name, text).and_then(|module| module.write(WriteOptions::default()));
            if bytes.is_err() {
                ctx.catch();
            }
            bytes.ok().map(Bytecode)
        })
    }
}

/// Bytecode by module key, until the JavaScript thread loads the module.
#[derive(Default)]
pub(crate) struct CompiledModules {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    slots: HashMap<String, Slot>,
    /// The prefetch round that may add bytecode; work of an earlier one is dropped.
    round: u64,
}

enum Slot {
    Compiling,
    Ready(Arc<Transpiled>, Bytecode),
    /// The JavaScript thread loaded the module or is compiling it itself.
    Loaded,
}

/// A claimed compile; dropping it without a result leaves the module to the JavaScript thread.
pub(crate) struct Claim<'a> {
    modules: &'a CompiledModules,
    key: &'a str,
    round: u64,
    result: Option<(Arc<Transpiled>, Bytecode)>,
}

impl Claim<'_> {
    pub(crate) fn finish(mut self, transpiled: Arc<Transpiled>, code: Bytecode) {
        self.result = Some((transpiled, code));
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut state = self.modules.lock();
        if state.round == self.round {
            match self.result.take() {
                Some((transpiled, code)) => state.slots.insert(self.key.into(), Slot::Ready(transpiled, code)),
                None => state.slots.remove(self.key),
            };
        }
        drop(state);
        self.modules.changed.notify_all();
    }
}

impl CompiledModules {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// Claim `key` for a worker of `round`; `None` when the round ended, or when the module is
    /// compiled, being compiled, or loaded.
    pub(crate) fn claim<'a>(&'a self, key: &'a str, round: u64) -> Option<Claim<'a>> {
        let mut state = self.lock();
        if state.round != round || state.slots.contains_key(key) {
            return None;
        }
        state.slots.insert(key.into(), Slot::Compiling);
        Some(Claim { modules: self, key, round, result: None })
    }

    /// The bytecode of `key` compiled from `transpiled`, waiting while a worker compiles it. With
    /// `None` the caller compiles the module, and workers leave it alone.
    pub(crate) fn take(&self, key: &str, transpiled: &Arc<Transpiled>) -> Option<Bytecode> {
        let mut state = self.lock();
        while matches!(state.slots.get(key), Some(Slot::Compiling)) {
            state = self.changed.wait(state).unwrap_or_else(|poison| poison.into_inner());
        }
        match state.slots.insert(key.into(), Slot::Loaded) {
            Some(Slot::Ready(source, code)) if Arc::ptr_eq(&source, transpiled) => Some(code),
            _ => None,
        }
    }

    /// Begin `round`: drop the bytecode nothing loaded, and what workers still compile.
    pub(crate) fn clear(&self, round: u64) {
        let mut state = self.lock();
        state.round = round;
        state.slots.retain(|_, slot| matches!(slot, Slot::Loaded));
        drop(state);
        self.changed.notify_all();
    }

    /// Whether the JavaScript thread has the module, so visiting it again is of no use.
    pub(crate) fn is_loaded(&self, key: &str) -> bool {
        matches!(self.lock().slots.get(key), Some(Slot::Loaded))
    }

    #[cfg(test)]
    pub(crate) fn ready(&self) -> usize {
        self.lock().slots.values().filter(|slot| matches!(slot, Slot::Ready(..))).count()
    }
}
