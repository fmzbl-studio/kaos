//! A live image: a running Rebis that keeps what it has learned between runs
//! and accepts changes while it runs, the way a Common Lisp image does.
//!
//! A host that runs many short programs (an event handler per fact, a planner
//! per ritual) used to rebuild the same world on every run: parse every
//! imported module, type-check the framework, archive its source. An image
//! keeps that work:
//!
//! - **Compiled modules**, keyed by the resolver's fingerprint. Edit a module
//!   and the next run (or the next `(# name)` a running program reaches)
//!   recompiles it; an unchanged module is never parsed again.
//! - **Checked programs.** The categorical check of a resolved program is kept
//!   by the program's canonical text, so a handler that runs a thousand times
//!   is checked once.
//! - **Global definitions.** `define` installs `~` macros in the image itself.
//!   A running program resolves a name it does not define or import against
//!   these at the moment of the call, so redefining one takes effect on the
//!   next call, in every run, including runs already in progress: late
//!   binding, not a snapshot. A program's own definitions and imports still
//!   shadow the image, so no program changes meaning behind its back except
//!   through names it chose to leave to its image.
//!
//! Nothing about the language changes. There are no new forms and no new
//! glyphs: an image is host machinery, ASCII in and ASCII out, and a program
//! that runs in an image means what it means everywhere else. Two observable
//! differences are documented on [`Image::run_with_inlet`]: module sources
//! are archived in a run's record only when the image compiles them (seed a
//! record from [`Image::record`] to have them all), and the expanded program
//! text is not archived a second time.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::agents::{Compiled, Functions};
use crate::{
    ExecutionEvent, Expr, Inlet, ModuleName, ModuleResolver, Oracle, Orchestration, Record,
    RuntimeLimits,
};

/// The most checked programs an image keeps. Old entries are dropped first.
const CHECKED_PROGRAMS: usize = 512;

/// What a categorical check of one resolved program concluded.
#[derive(Clone, Debug)]
pub(crate) struct Checked {
    pub(crate) diagnostics: Vec<crate::CategoryDiagnostic>,
    pub(crate) signatures: BTreeMap<String, crate::Signature>,
    pub(crate) aliases: crate::category::Aliases,
}

impl Checked {
    pub(crate) fn of(program: &Expr) -> Self {
        let mut aliases = crate::category::Aliases::new();
        crate::category::collect_aliases(program, &mut aliases);
        Self {
            diagnostics: crate::category::typecheck(program),
            signatures: crate::category::signatures(program),
            aliases,
        }
    }
}

#[derive(Default)]
struct State {
    /// Compiled exports by module, with the fingerprint they were compiled at.
    modules: Compiled,
    /// Module sources, for [`Image::record`].
    sources: BTreeMap<ModuleName, String>,
    /// Checked programs by the hash of their canonical text, oldest first.
    checked: BTreeMap<u64, (u64, Arc<Checked>)>,
    /// Global definitions, resolved late.
    globals: Functions,
    /// Bumped on every change to `globals` or to a module.
    generation: u64,
    /// Bumped only when `globals` change: part of every check's key.
    definitions_version: u64,
    /// Bookkeeping for [`ImageStats`].
    stats: ImageStats,
    clock: u64,
}

/// Counters a host can show or test against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageStats {
    /// Module compilations the image performed.
    pub modules_compiled: u64,
    /// Module references answered from the image without compiling.
    pub modules_reused: u64,
    /// Programs the image type-checked.
    pub programs_checked: u64,
    /// Programs whose check the image reused.
    pub checks_reused: u64,
    /// Global definitions installed or replaced.
    pub definitions: u64,
}

/// A long-lived Rebis: compiled modules, checked programs and global
/// definitions shared by every run made through it. `Sync`: parallel branches
/// and concurrent runs may share one image.
#[derive(Default)]
pub struct Image {
    state: Mutex<State>,
}

/// One change accepted by [`Image::define`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defined {
    /// The macro's name.
    pub name: String,
    /// Whether it replaced an earlier definition of the same name.
    pub replaced: bool,
}

impl Image {
    /// An empty image.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Install every top-level `~` definition in `source` as a global, replacing
    /// any definition of the same name. Takes effect on the next call of each
    /// name, in every run made through this image, including runs in progress.
    ///
    /// # Errors
    ///
    /// Refuses the whole source, installing nothing, when it does not parse or
    /// holds anything other than named `~` definitions (optionally wrapped in a
    /// `/` model route): an image accepts definitions, not effects.
    pub fn define(&self, source: &str) -> Result<Vec<Defined>, String> {
        fn collect(
            expr: Expr,
            model: Option<&crate::ModelSelector>,
            definitions: &mut Vec<(String, crate::agents::Definition)>,
        ) -> Result<(), String> {
            match expr {
                Expr::Program(items) | Expr::Compose(items) if !items.is_empty() => {
                    for item in items {
                        collect(item, model, definitions)?;
                    }
                }
                Expr::Model { selector, body } => collect(*body, Some(&selector), definitions)?,
                Expr::Function { name, params, body } if !name.is_empty() => {
                    let body = match model {
                        Some(selector) => Expr::Model {
                            selector: selector.clone(),
                            body,
                        },
                        None => *body,
                    };
                    definitions.push((name, (params, body)));
                }
                _ => return Err("an image accepts named `~` definitions only".into()),
            }
            Ok(())
        }
        let parsed = crate::parse(source).map_err(|error| error.to_string())?;
        let mut definitions = Vec::new();
        collect(parsed, None, &mut definitions)?;
        let mut state = self.state();
        let mut defined = Vec::new();
        for (name, definition) in definitions {
            let replaced = state.globals.get(&name).is_some();
            state.globals.insert(name.clone(), definition);
            state.stats.definitions += 1;
            defined.push(Defined { name, replaced });
        }
        state.generation += 1;
        state.definitions_version += 1;
        Ok(defined)
    }

    /// Remove a global definition. Answers whether there was one.
    pub fn undefine(&self, name: &str) -> bool {
        let mut state = self.state();
        if state.globals.get(name).is_none() {
            return false;
        }
        let mut kept = Functions::new();
        for (other, definition) in state.globals.clone() {
            if other != name {
                kept.insert(other, definition);
            }
        }
        state.globals = kept;
        state.generation += 1;
        state.definitions_version += 1;
        true
    }

    /// The names of every global definition, sorted.
    #[must_use]
    pub fn definitions(&self) -> Vec<String> {
        self.state().globals.names()
    }

    /// The canonical source of one global definition, as `define` would accept
    /// it back: what an editor shows and what a program can read.
    #[must_use]
    pub fn source_of(&self, name: &str) -> Option<String> {
        let state = self.state();
        let (params, body) = state.globals.get(name)?;
        Some(crate::format(&Expr::Function {
            name: name.to_string(),
            params: params.clone(),
            body: Box::new(body.clone()),
        }))
    }

    /// Bumped by every accepted change: a definition, a removal, a module
    /// compiled or forgotten. A host can compare it to know whether anything
    /// it rendered from the image is stale.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.state().generation
    }

    /// Counters since the image was made.
    #[must_use]
    pub fn stats(&self) -> ImageStats {
        self.state().stats
    }

    /// Drop a compiled module so its next reference compiles it afresh, even
    /// when the resolver's fingerprint did not change. Answers whether the
    /// image held it.
    pub fn forget_module(&self, module: &ModuleName) -> bool {
        let mut state = self.state();
        let held = state.modules.remove(module).is_some();
        let dependents: Vec<_> = state
            .modules
            .iter()
            .filter(|(_, compiled)| compiled.dependencies.contains_key(module))
            .map(|(name, _)| name.clone())
            .collect();
        for name in dependents {
            state.modules.remove(&name);
            state.sources.remove(&name);
        }
        state.sources.remove(module);
        state.checked.clear();
        if held {
            state.generation += 1;
        }
        held
    }

    /// The modules the image holds, with their fingerprints.
    #[must_use]
    pub fn modules(&self) -> Vec<(ModuleName, u64)> {
        self.state()
            .modules
            .iter()
            .map(|(name, compiled)| (name.clone(), compiled.fingerprint))
            .collect()
    }

    /// A record whose archive already holds the source of every module the
    /// image has compiled, for hosts whose programs select over module source
    /// with `?<`.
    #[must_use]
    pub fn record(&self) -> Record {
        let sources: Vec<String> = self.state().sources.values().cloned().collect();
        let mut record = Record::from_texts::<&str>(&[]);
        for source in &sources {
            record
                .context_mut()
                .append(crate::ContextOrigin::Source, source);
        }
        record
    }

    /// Run `expr` through the image: [`crate::orchestrate_with_inlet`], with
    /// compiled modules, checks and global definitions shared across runs.
    ///
    /// Two differences from a run made without an image, both about the
    /// record rather than about meaning: a module's source is archived only by
    /// the run that compiles it (start from [`Image::record`] to have every
    /// module's source), and the expanded program, the entry program with its
    /// imports folded in, is not archived beside the entry program's own text.
    #[allow(clippy::too_many_arguments)]
    pub fn run_with_inlet<O, R, I, F>(
        &self,
        expr: &Expr,
        record: &mut Record,
        oracle: &O,
        modules: &R,
        inlet: &I,
        limits: RuntimeLimits,
        observer: &mut F,
    ) -> Orchestration
    where
        O: Oracle,
        R: ModuleResolver,
        I: Inlet,
        F: FnMut(&ExecutionEvent),
    {
        crate::agents::orchestrate_in_image(
            self, expr, record, oracle, modules, inlet, limits, observer,
        )
    }

    /// [`Image::run_with_inlet`] with no inlet and standard limits.
    pub fn run<O: Oracle, R: ModuleResolver>(
        &self,
        expr: &Expr,
        record: &mut Record,
        oracle: &O,
        modules: &R,
    ) -> Orchestration {
        self.run_with_inlet(
            expr,
            record,
            oracle,
            modules,
            &crate::agents::NoInletHost,
            RuntimeLimits::standard(),
            &mut |_| {},
        )
    }

    // ---- what the runtime asks of an image ----

    /// A coherent snapshot for checking; actual calls still resolve globals late.
    pub(crate) fn globals(&self) -> (u64, Functions) {
        let state = self.state();
        (state.definitions_version, state.globals.clone())
    }

    pub(crate) fn global(&self, name: &str) -> Option<(Vec<String>, Expr)> {
        self.state().globals.get(name).cloned()
    }

    /// Compiled modules, including declarations, shared rather than copied.
    pub(crate) fn seed(&self) -> Compiled {
        self.state().modules.clone()
    }

    /// Keep only modules successfully compiled by this run.
    pub(crate) fn absorb(&self, modules: &Compiled, sources: &BTreeMap<ModuleName, String>) {
        let mut state = self.state();
        let mut changed = false;
        for (name, source) in sources {
            // Only publish modules this run actually compiled, never the old
            // cache snapshot it started with. Failed compilations publish nothing.
            let Some(compiled) = modules.get(name) else {
                continue;
            };
            state.modules.insert(name.clone(), Arc::clone(compiled));
            state.sources.insert(name.clone(), source.clone());
            state.stats.modules_compiled += 1;
            changed = true;
        }
        // Checks need no clearing: their keys include every touched module's
        // fingerprint, so a check made against an older module can never match.
        if changed {
            state.generation += 1;
        }
    }

    pub(crate) fn reused(&self, count: usize) {
        self.state().stats.modules_reused += count as u64;
    }

    pub(crate) fn checked(&self, key: u64) -> Option<Arc<Checked>> {
        let mut state = self.state();
        state.clock += 1;
        let clock = state.clock;
        let found = state.checked.get_mut(&key).map(|(used, checked)| {
            *used = clock;
            Arc::clone(checked)
        });
        if found.is_some() {
            state.stats.checks_reused += 1;
        }
        found
    }

    pub(crate) fn remember_check(&self, key: u64, checked: Arc<Checked>) {
        let mut state = self.state();
        state.clock += 1;
        let clock = state.clock;
        state.stats.programs_checked += 1;
        if state.checked.len() >= CHECKED_PROGRAMS {
            if let Some(oldest) = state
                .checked
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| *key)
            {
                state.checked.remove(&oldest);
            }
        }
        state.checked.insert(key, (clock, checked));
    }
}

/// The key a check is kept under: the entry program's canonical text and the
/// fingerprint of every module it touched.
pub(crate) fn program_key(text: &str, touched: &[(ModuleName, u64)]) -> u64 {
    let mut key = text_key(text);
    for (module, fingerprint) in touched {
        key = (key ^ text_key(module.as_str())).wrapping_mul(0x0100_0000_01b3) ^ fingerprint;
    }
    key
}

/// FNV-1a over a program's canonical text.
pub(crate) fn text_key(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
