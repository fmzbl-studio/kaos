#![forbid(unsafe_code)]
//! Rebis — an atomic language to program AI.
//!
//! Quoted strings are raw prompts; bare atoms are Lisp-like symbols:
//!
//! ```text
//! program := expr+ EOF
//! expr := primary ('/' model)?
//! primary := prompt | symbol | '\'' primary | '`' primary | ',' primary | '(' form ')'
//! form := '~' symbol '(' symbol* ')' expr
//!       | '#' module | '[' expr ']' expr+
//!       | '$' expr+
//!       | '^' expr
//!       | '%' expr expr expr
//!       | '%?' expr expr
//!       | '</>' expr*
//!       | '?#' expr+
//!       | op expr expr+ | symbol expr* | expr+
//! op   := '->' | '<-'
//! model := host-defined provider/model selector
//! ```
//!
//! A program may contain multiple top-level forms, like a Lisp source file;
//! they share one lexical definition scope without requiring an outer group.
//! The program *is* the symbol: `([m] a b)` is the mediator square, with
//! executable mediator program `m` between its branches and result. `(% c a b)`
//! is the separate lazy control gate: it evaluates `c`, accepts only `yes` or
//! `no`, and evaluates exactly one continuation. `->` and `<-` route actual
//! agent answers in their written direction. A bare group composes. There are
//! no keywords or numbers.
//!
//! Two languages merged, dividing the work as algebra and calculus do. The
//! **algebra** is the three forms themselves. The **calculus** is the
//! evaluation: every expression is evaluated against a [`Record`] — meaning
//! is a quantity computed from evidence, never string equality:
//!
//! - a **quoted prompt** is sent to the model exactly (and resolves to
//!   matching evidence in the optional deterministic record calculus);
//! - a **routing form** `(/ provider:model expr)` routes every model call
//!   in that subtree through the host-defined selector. Nested bindings
//!   override their parent; unbound expressions inherit the host default;
//! - a **macro abstraction** `(~ name (parameter ...) body)` receives raw
//!   Rebis syntax; `'` quotes an output template and `,` splices syntax into
//!   it. A macro may call itself, so `%` gates can express
//!   loops without a dedicated recursion form;
//! - a **module import** `(# name)` asks a host [`ModuleResolver`] for a
//!   definition-only compilation unit; the core remains I/O-free;
//! - a **group** composes concepts and raises its children one
//!   abstraction level; singleton groups are therefore significant;
//! - the **square** `([m] a b)` runs its branches, then runs `m` over their
//!   ordered model results. In deterministic record evaluation it exposes
//!   a compatibility collision view over mediator and branch concepts;
//!   record's co-occurrence graph and returns their *common ground*: shared
//!   evidence, scored by overlap. In agent evaluation this is the generative
//!   site — the model speaks into the square, never into a score;
//! - the **binary gate** `(% condition when-one when-zero)` evaluates the
//!   condition first, requires an exact `0` or `1` answer, and evaluates
//!   only the selected continuation. A square is never conditional by shape;
//! - the **arrows** `(-> a b)` / `(<- a b)` route actual model results from
//!   `a` to `b`, or from `b` back to `a`. The optional record evaluator keeps
//!   the corresponding deterministic refinement interpretation.
//! - the **composition** `($ a b ...)` interpolates its operands to one string
//!   — a prompt's characters, a symbol's name, a macro's expanded text, a nested
//!   composition — and yields that string. It is pure text construction: nothing
//!   inside `$` fires or runs, and the assembled string fires only where it
//!   sits, like any literal. It is the one operator over the language's
//!   fundamental value; variables are macro parameters.
//! - the **syntax inverter** `(^ expr)` recursively exchanges `->` and `<-`
//!   without calling a model. It is involutive, leaves atoms and `$` text
//!   fixed, and expands a macro call before inverting its resulting syntax.
//!
//! Rebis owns composition and judgment. A host supplies the record and, for
//! agent programs, an [`Oracle`]. Nothing here chooses a vendor, and the
//! evaluator performs no I/O. [`memdex`] is the one host-support module that
//! touches the filesystem — the indexed, content-addressed memory hosts share
//! across conversations, runs and agents — and the evaluator never calls it.

mod agents;
mod borrow;
mod category;
mod checkpoint;
mod context;
mod eval;
mod extent;
mod guard;
mod image;
#[doc = include_str!("../docs/SYMBOLIC_MEMORY.md")]
pub mod memdex;
pub mod memory;
mod model;
mod number;
mod record;
pub mod reference;
mod selection;
mod stdlib;
mod syntax;
mod tree;
mod value;

pub use agents::{
    generates_source, in_concurrent_branch, orchestrate, orchestrate_parallel,
    orchestrate_parallel_with_inlet, orchestrate_with_inlet, orchestrate_with_limits,
    orchestrate_with_observer, orchestrate_with_runtime, resolve_modules, resolve_modules_checked,
    ExecutionEvent, Firing, FlowDirection, ModuleResolver, NoModules, Orchestration,
    RuntimeDiagnostic, RuntimeLimits, MAX_CONCURRENCY, MAX_MACRO_EXPANSIONS, MAX_MODEL_CALLS,
    MAX_MODULE_IMPORTS,
};
pub use borrow::{check_budget, BorrowDiagnostic, Budget, ContextReport};
pub use category::{
    check_categorical, normalize_categorical, signatures, solve, typecheck, CategoryDiagnostic,
    Cost, Object, Signature, Solved,
};
pub use checkpoint::{Bundle, Checkpointed, Journal, Replay};
pub use context::{
    ChargedToken, ContextEntry, ContextHit, ContextNode, ContextOrigin, ContextTree,
};
pub use eval::{
    eval, gate_answer, holonomy, holonomy_reflected, learned_function_id, parse_embedded, reflect,
    run, Attachment, ExecutionScope, GateAnswer, Inlet, LearnCall, Mediation, NodeAnswer, Oracle,
    OracleCall, Received, Thinking, FLASHBACK_CHARS, FLASHBACK_LINES,
};
pub use extent::{Extent, LARGEST_IDENTITY};
pub use guard::{check_generation_guards, GuardDiagnostic};
pub use image::{Defined, Image, ImageStats};
pub use model::{ModelGraph, ModelNode, Training};
pub use number::{Number, NumberError};
pub use record::{
    content_tokens, content_tokens_with, Concept, Record, DEFAULT_STOPWORDS, MIN_TOKEN_CHARS,
};
pub use selection::{
    ContextBudget, ContextSelection, ContextSlice, MAX_CONTEXT_SELECTIONS, MAX_CONTEXT_VISITS,
};
pub use stdlib::std_modules;
pub use syntax::{
    format, invert_syntax, parse, pretty_format, tokens, Effort, EffortSelector, Error, Expr,
    InvalidEffort, InvalidModelSelector, InvalidModuleName, ModelSelector, ModuleName, Token,
    TokenKind, MAX_SOURCE_BYTES, MAX_SYNTAX_DEPTH,
};
pub use tree::{mandala, mandala_typed, tree, tree_scored};
pub use value::Value;

/// The display name of the language, shared by its text renderers.
pub const REBIS_SIGIL: &str = "Rebis";
