//! Orchestration: a Rebis program run as a system of agents and subagents.
//!
//! The Rebis tree *is* the org chart. Every node is an agent; its operands
//! are its subagents; execution is depth-first with the record as the shared
//! blackboard:
//!
//! - an **atom** is a raw model prompt;
//! - a **square** runs its branch programs and then its bracketed mediator;
//! - an **arrow** routes actual answers between programs without firing itself.
//!
//! Cost bound: at most one model call per atom plus one per square — the
//! node count of the program is a hard ceiling on model calls.

use crate::eval::{eval, Attachment, ExecutionScope, Inlet, Mediation, Oracle, Received};
use crate::number::Number;
use crate::record::{Concept, Record};
use crate::syntax::{
    invert_syntax, parse, Effort, EffortSelector, Expr, ModelSelector, ModuleName,
};
use crate::value::Value;
use crate::Extent;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Every macro in scope: name to parameters and body.
///
/// Shared and copy-on-write. A run enters scopes constantly (every composition,
/// square branch and import), and each entry used to deep-copy every body of
/// every definition in scope, which for a program importing a framework of a
/// few hundred macros was most of what a short run cost. Now entering a scope
/// clones one pointer, a local definition copies the table of pointers once,
/// and a body is shared until something actually replaces it. The same sharing
/// is what lets a long-lived image hand compiled modules to many runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Functions(Arc<BTreeMap<String, Arc<Definition>>>);

/// A macro's parameters and body.
pub(crate) type Definition = (Vec<String>, Expr);
/// Compiled module exports, by module, with the fingerprint compiled at.
pub(crate) type Compiled = BTreeMap<ModuleName, Arc<CompiledModule>>;
/// A compiled module's type declarations, including imported declarations.
pub(crate) type Declared = Vec<Expr>;

/// Exports retain the fingerprints of every transitive import. A parent's
/// source can stay unchanged while one of the definitions it exports changes.
#[derive(Debug)]
pub(crate) struct CompiledModule {
    pub(crate) fingerprint: u64,
    pub(crate) functions: Functions,
    pub(crate) declarations: Declared,
    pub(crate) dependencies: BTreeMap<ModuleName, u64>,
}

impl CompiledModule {
    fn current(&self, fingerprint: u64, resolver: &dyn ModuleResolver) -> bool {
        self.fingerprint == fingerprint
            && self
                .dependencies
                .iter()
                .all(|(name, version)| resolver.fingerprint(name) == *version)
    }

    fn include(&mut self, name: &ModuleName, imported: &Self) {
        self.functions.extend(imported.functions.clone());
        self.declarations.extend(imported.declarations.clone());
        self.dependencies.insert(name.clone(), imported.fingerprint);
        self.dependencies.extend(imported.dependencies.clone());
    }
}

impl Functions {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn insert(&mut self, name: String, definition: (Vec<String>, Expr)) {
        Arc::make_mut(&mut self.0).insert(name, Arc::new(definition));
    }

    pub(crate) fn get(&self, name: &str) -> Option<&(Vec<String>, Expr)> {
        self.0.get(name).map(AsRef::as_ref)
    }

    /// Bring `other`'s definitions into scope, later ones winning, sharing
    /// every body rather than copying it.
    pub(crate) fn extend(&mut self, other: Functions) {
        if self.0.is_empty() {
            *self = other;
            return;
        }
        if Arc::ptr_eq(&self.0, &other.0) || other.0.is_empty() {
            return;
        }
        let table = Arc::make_mut(&mut self.0);
        for (name, definition) in other.0.iter() {
            table.insert(name.clone(), Arc::clone(definition));
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
}

impl IntoIterator for Functions {
    type Item = (String, (Vec<String>, Expr));
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0
            .iter()
            .map(|(name, definition)| (name.clone(), definition.as_ref().clone()))
            .collect::<Vec<_>>()
            .into_iter()
    }
}

/// Whether `expr` is a `(_ f A B)`/`(_ f A B MAX)` type declaration — the
/// literal shape `category::collect_signatures` reads, checked the same way
/// here rather than re-parsing the operands: this only needs to know that
/// the form IS one, not what it says. A module's top level may contain these
/// alongside its `~` definitions and `#` imports; they name no callable
/// macro, so a module compiler skips them when building its export table,
/// rather than treating one as the invalid item it would have been before
/// `_` declarations existed.
fn is_type_declaration(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { name, .. } if name == "_")
}

/// Compact authoring doctrine supplied only to `><`, whose answer is parsed and
/// executed as Rebis. Ordinary prompt atoms never receive this material.
/// Whether this prompt is the runtime asking a model for Rebis SOURCE.
///
/// True for exactly one form: `><`, whose answer is parsed and executed. Every
/// other prompt a host sees is the program's own words, going to a model that
/// will answer in prose.
///
/// Hosts need this because the two are not the same kind of call and should not
/// be given the same context. A generator is writing the program, so the
/// program's own source, its language reference and its authoring doctrine are
/// the material it works from. A prose node is being asked a question, and
/// handing it the whole program is repetition it did not ask for — the language
/// already has `<>` for a node that wants the source, and using it is the
/// program's decision rather than the host's.
///
/// The runtime writes that context itself, ahead of the request, which is what
/// makes this exact rather than a guess: it recognises the runtime's own mark.
#[must_use]
pub fn generates_source(prompt: &str) -> bool {
    // Common to the full context, `:minimal`, and every graph the caller can
    // assemble from `FORM_KNOWLEDGE` — a graph's own opening differs after
    // this point (it names exactly the forms selected), so matching the
    // whole constant only works for the two fixed presets.
    prompt.starts_with("You are generating executable Rebis source. Return source only")
}

const META_AUTHORING_CONTEXT: &str = "You are generating executable Rebis source. Return source only. Use the smallest graph that fits the dependency structure: arrows for sequential evidence, squares for genuinely independent work followed by a mediator, percent for lazy choice, (%? attempt repair) where an attempt may fail and a repair should read why, (</> answer) to stop as soon as the answer is known, (?# text) to turn a model's list into a free list of held text items to spread with ,, backtick `(...) to build a lambda that captures ,names from its scope, bindings for reuse, numeric forms for exact calculation, and invariants or explicit validation for mandatory properties. An arrow routes only the producer's own answer forward, never everything fired before it, so a later stage sees just the stage immediately before it; (.) is the free identity, firing nothing, for a stage that should pass its input through unchanged. The embedded std library includes std/archive for bound snapshots, std/retrieve for limited queries and lazy fallback, std/provenance for origin views, and std/investigate for passing separate trees to worker macros. Bind scope before passing it to these helpers; (within scope) asserts a tree binding. std/measure reads exact context-count/tokens/charge, and std/list exposes charge/span vectors; these add no model calls. Structural context uses ?< selector <refinement> ... >: it reads the host-supplied charged Fibonacci token archive without model calls. Text matches all lexical terms inside each selected entry or subtree. Use (origin output) or (origin chat-user) to restrict provenance, (children) and (parent) to navigate, (charge min max) and (span min max) to filter, and (take n) to bound selection. Nested branches work within the selected scope; siblings union nodes. Bindings and arrows preserve tree values, and $ renders bounded excerpts for a prompt. Source and speculative history can match but are not accepted evidence; ? retains evidence recall. Context work limits fail explicitly. A quoted string is one model prompt, not literal answer text. Generated subsystems need explicit inputs, return values, authority, budgets, lineage, validation, and bounded generation depth. Self-healing must detect, classify, contain, diagnose, propose, validate in isolation, adopt atomically, and observe; retry only transient faults and bound each unchanged fault episode. Self-rewrite is a transaction over versioned source with checkpoints, regression and held-out tests, cost comparison, independent adoption, and rollback. Keep parsing, resource enforcement, checkpoint integrity, authority, and adoption outside the source they validate. Count calls, preserve fees and other real costs in evaluation, ensure the final value is the requested result, and do not invent forms. Types use only ASCII operators: (_ Name T) aliases a type; (_ f A B) declares a macro contract; (? A) is a parametric variable; (.. (* Tag A) ...) is a tagged sum; 0 and 1 are empty and unit types. Names are user identifiers, not type keywords. = binds a value and its inferred type; ! retains its result. Undeclared macros are inferred. (__ T term) checks a closed pure categorical term, and (__ T left right proof) checks an equation, with no host or model calls inside. Use .: for typed functions, .:: for application, .< for product projection, .> for sum injection and .. for exhaustive tagged cases. Predicate % is not tag matching, and ^ is syntax reversal, not a typed inverse. Named model-output contracts do not prove semantic content. (_ f A B MAX FIRES) uses unsigned integers or * for unlimited slots: character limits are enforced on returned answers; call floors can refute FIRES but cannot certify an upper bound, so keep runtime budgets. Resolve imports before checking types; kaos rebis check does strict offline validation, while standalone rebis check only parses. If the source you write itself contains >< (generating and running further Rebis), wrap it in %, {}, or @ — an unguarded >< is flagged as a real risk: nothing bounds what a bad generation could do before it is even read.";

/// The scoped-down authoring context `(>< :minimal …)` selects instead of
/// [`META_AUTHORING_CONTEXT`].
///
/// The full context teaches everything `><` can be used for — generated
/// subsystems, self-healing, self-rewrite, checkpoints — and a caller writing
/// none of that pays for it anyway: every word of it reaches the model ahead
/// of the request, and a model handed vocabulary for a bigger job than the
/// one asked can reach for it unprompted. This names only the forms a small,
/// single-purpose generation needs, and nothing about what a generated
/// program might become.
const META_AUTHORING_CONTEXT_MINIMAL: &str = "You are generating executable Rebis source. Return source only \u{2014} no fence, no prose, no explanation. The forms available: a quoted string fires one model call; ($ a b) joins operands into one prompt and fires it; (-> a b) runs a then b, with b receiving a's answer as input; (<- a b) runs b then a on b's answer; ([m] a b) runs a and b independently, then m over both; (% c yes no) runs c, which must answer exactly 0 or 1, then runs the chosen branch; (%? a b) runs a, and runs b on a's failure only when a answered nothing; (</> a) answers a and stops. Do not invent forms, and do not write anything beyond what the request below actually asks for.";

/// What `(>< '("a" "b" …) …)` selects instead of a named preset: a knowledge
/// graph over the forms themselves, one node per form, so a caller names
/// exactly the vocabulary a firing needs rather than choosing between two
/// fixed sizes of it.
///
/// Each entry is independent — there is no form here whose explanation
/// silently requires another to make sense — so any subset composes into a
/// coherent, if partial, authoring context. A caller who names `%` without
/// `->` gets a model that can gate but was never told how to sequence; that
/// is the caller's choice to make, not a dependency this table resolves for
/// them.
/// The operators `operate` and a bare operator symbol in call-head position
/// both dispatch to — the "run these operands" combinators, shared with
/// `syntax::operator_symbol`'s own list of which glyphs the parser accepts
/// as bare values. `[]` is excluded because its mediator slot is already a
/// full `Expr`, not a bare name, with no gap to close; `=`, `~`, `#`, `+`
/// are binding/definitional forms a flat operand list cannot express — see
/// `apply_operator`'s and `dispatch_operator`'s own docs for the reasoning.
const OPERATOR_NAMES: &[&str] = &[
    "->", "<-", "%", "$", "><", "?", "?~", "?<>", "!", "*", "@", "^", ".", "</>", "%?", "?#",
];

const FORM_KNOWLEDGE: &[(&str, &str)] = &[
    ("?<>", "?< selector <refinement> ... > returns charged Fibonacci subtree values from the whole context archive without model calls. Text matches all lexical terms within an entry; nested selectors refine that scope, siblings union results. Selectors include (within tree) for an explicit bound scope, (children), (parent), (origin input), (span min max), (charge min max), (take count), and identity (.). Numeric crossings [context-count], [context-tokens], [context-charge], [context-charges] and [context-spans] read tree metadata without firing. std/archive, std/retrieve, std/provenance and std/investigate compose these operations. Bindings and arrows retain trees; interpolation renders bounded excerpts. Source and speculative history remain separate from accepted evidence."),
    ("?~", "(?~ query) searches the charged context archive locally and returns bounded excerpts with provenance. It takes one interpolated query and fires no model."),
    ("\"\"", "A quoted string fires one model call; the quoted text is the prompt."),
    ("</>", "`(</> a …)` runs its operands as a group, then CLOSES: that answer becomes the answer of the innermost enclosing `{}` imaginary space, or of the whole run, and nothing after it inside that boundary runs. `(</>)` stops with nothing. It fires nothing of its own, so it only ever lowers what a program spends. The dual of `<>`: `<>` re-enters, `</>` exits."),
    ("%?", "`(%? attempt repair)` runs attempt; if it answered, that is the answer and repair never runs. If it answered nothing, repair runs with the diagnostics attempt raised as its INPUT, and those diagnostics count as handled. Both must answer the same kind of thing. `(%? a (.))` answers the failure itself."),
    ("?#", "`(?# text …)` reads text — interpolated like `$`, nothing fires — for its items: numbered or bulleted lines if any, else every non-blank line. It answers a LIST of held text items `'\"…\"`, which never fire: spread it with `,` into a macro or a square, count it with `([count] …)`. Bind a model's answer with `=` first, then `(?# name)`."),
    ("`", "`` `A `` is a quote whose `,name` holes are filled where it runs, from the names bound there: syntax splices, text arrives as held text `'\"…\"`. Use it to build an anonymous `(~ (x) …)` that captures values from its surroundings: `` (= k (draft) `(~ (x) ($ ,k x))) ``. Unbound `,names` stay holes. `'` fills nothing."),
    ("<>", "`<>` is the program's own source, not the run archive. Interpolated it contributes source text; in an executable position it re-enters the whole program and can repeat its work. Use ?< (origin source) > to select charged source nodes locally; use other origins for run output or chat history."),
    ("><", "`(>< a b …)` joins its operands into one prompt exactly as `$` does, fires it once, and parses the answer as Rebis, which then runs."),
    ("$", "`($ a b …)` joins the operands into one string and fires it as a single prompt."),
    ("->", "`(-> a b)` runs a, then runs b with a's answer as its input."),
    ("<-", "`(<- a b)` runs b, then runs a with b's answer as its input."),
    ("[]", "`([m] a b …)` runs the branches independently, then runs mediator m over all of their results. If m is declared `(_ m ([Tag] A B) C)`, each branch is checked to answer its own factor, in order, before the run."),
    ("%", "`(% c yes no)` runs c, which must answer exactly 0 or 1, then runs the chosen branch. The other branch never runs. If yes and no both name declared macros, they are checked to agree — same object consumed, same object answered — since only one of them ever actually runs and whatever comes after is written against one promise, not two."),
    ("=", "`(= name value body)` runs value once, binds its answer to name, then runs body, which may refer to name. Context answers retain their tree values. An InvalidOperate failure in value stops the dependent body; an empty selection is still a valid value."),
    ("+", "`(+ ctx body)` prefixes ctx ahead of every prompt inside body. ctx itself never fires on its own."),
    ("?", "`(? topic)` recalls what the record already holds on topic. Fires nothing."),
    ("!", "`(! a)` runs a and keeps its answer beyond this run, for a later space to recall."),
    ("#", "`(# module)` imports macros from a module."),
    ("~", "`(~ name (params) body)` defines a macro; calling (name args) expands it."),
    ("{}", "`{a}` runs a; only a's own answer becomes accepted evidence. Its intermediate steps remain in the retained context archive and can be selected by origin; a space does not erase that archive."),
    ("*", "`(* topic body)` runs body and corrects what the record believes about topic with its answer."),
    ("@", "`(@ rule body)` holds an invariant over every arrow inside body."),
    ("^", "`(^ a)` is the orientation dual of a: forward and backward flows exchange roles."),
    (".", "`(.)` is the free identity: it fires nothing and answers with exactly whatever input it already has. `(-> a .)` and `(-> . a)` both equal a."),
    ("__", "`(__ T term)` checks and evaluates a closed pure categorical term at type T with zero model calls. All operators are ASCII: (.) is unit of type 1; strings are data of type $; ([Tag] a b) constructs a product; (.< index tuple) projects; (.: x A body) binds a typed function; (.:: f x) applies it; (.> SUM Tag value) injects into a tagged sum; (.. value ([Tag] x body) ...) requires exactly every declared tag; (.0 A impossible) eliminates 0. Unknown names and effects are refused. `(__ T left right proof)` checks a typed equational certificate: (.) reflexivity, (..) beta/eta or uniqueness, (.< p) symmetry, (.> middle p q) transitivity, and (. p ...) congruence. See docs/CATEGORY.md."),
    ("_", "`(_ f A B)` declares macro f's type \u{2014} f consumes an A and answers a B \u{2014} checked before the program runs: a violated declaration refuses the whole run, firing nothing. A and B are objects, read recursively from symbolic shapes: a bare name is a leaf object; `(-> A B)` is the type of a morphism itself, a macro passed by name and not called; `([Tag] A B ...)` is a Tag-labeled product, matched against a `[]` mediator's own branches, one factor per branch, in order; `(* Tag A)` is A qualified by Tag; `(.. (* Tag1 A1) (* Tag2 A2) ...)` is an n-ary tagged sum with distinct, order-independent tags; `0` or `(..)` is the empty sum and `1` is the empty product. Predicate trees check branch agreement, without claiming tag exhaustiveness; `(? Name)` is a generic variable, scoped to the one declaration it appears in and instantiated fresh at every use, so the same generic macro checks cleanly at two different concrete types \u{2014} and RIGID inside its own definition, so a body may not pick one type for it: `(_ ident (? A) (? A))` cannot be implemented by calling a `Number \u{2192} Number` helper, because it promised to work for every object. Every `->`/`<-` chain, every declared `[]` mediator's branches, every `%` conditional's two branches against each other, a call's single argument against the callee's domain, and every macro's body against its own declared codomain are all checked. A macro with no `_` line is not invisible either \u{2014} its type is inferred from its own body, both halves. ARITY is checked whatever is declared: a macro takes exactly as many arguments as it has parameters, or at least as many as the ones before a gathering `,rest`, and a call that cannot bind is refused before anything fires. A macro's parameter is filled by an ARGUMENT \u{2014} what an arrow routes in is the other channel \u{2014} so `(-> a (f))` on a one-parameter `f` is an arity error, not routing. A name bound by `=` carries the type of what it was bound to, so `(= v (mk \"q\") (want v))` is checked across the binding. A malformed `_` is REFUSED rather than ignored: an unreadable ceiling used to leave the program running with no ceiling at all. A macro's PARAMETERS are typed too, and the SHAPE of a domain says which of Rebis's two input channels it describes: a plain domain is what the macro consumes by whichever channel, and an arrow into it is checked against it; a domain that is a product of the macro's own arity describes the PARAMETER LIST instead, and leaves what an arrow routes in free. So `(_ f ([Args] A B) C)` with `(~ f (x y) ...)` says the first parameter is an A and the second a B, and `(_ wrap ([Rung] (? A)) (? A))` says a wrapper answers whatever its working answers no matter what is routed into it \u{2014} which a plain `(? A) (? A)` would get wrong by claiming the routed value is the answer. Use the product form whenever a macro names its own subject through a parameter and ignores what an arrow hands it, which is what makes an arrow usable for plain sequencing. The same tag may not name products of different arities. COST IS PART OF THE TYPE: every form carries a provable floor on the model calls it cannot avoid firing \u{2014} `(.)` is free, a quoted prompt costs one, `->` sums its stages, a `[]` product SUMS its branches because every branch runs, a `%` coproduct MINS them because exactly one does, and `$`/`><` cost ONE call each rather than one per operand since their operands interpolate as text without firing. A CALL costs whatever its expansion costs \u{2014} the callee's body with the arguments substituted in \u{2014} so an argument has no price of its own: where its parameter sits decides it. `(~ ignore (x) \"fixed\")` never runs its argument, `(~ use (x) ($ \"wrap\" x))` interpolates it into one prompt so it still does not fire, and only a position like `(~ stage (x) (-> \"first\" x))` runs it. Calls under an effort rung are weighted by it (low 1, medium 2, high 4, max 8), and a declared firing budget is checked against that weighted total. Two operands instead of three declares a TYPE ALIAS rather than a morphism: `(_ CodedCase (* Coded ([Case] Narrative Term)))` names that object, and the name may then be used anywhere a type is read, including nested inside another alias or as an arrow type — aliases are transparent, so an alias and the type it names are the same object and compose interchangeably, and a self-referential alias is refused. Name a type whenever the same nested object would otherwise be written more than twice. `(_ f A B MAX)` adds a character ceiling on f's answer, checked once it exists; `(_ f A B MAX FIRES)` adds a ceiling on firings, checked before the run, refusing a program whose own structure already guarantees more calls than it promised. Write `*` for MAX to declare only a firing ceiling. Optional \u{2014} skip it unless asked to type the program."),
];

/// Assemble a scoped authoring context from exactly the forms named.
///
/// Unrecognised names are skipped rather than rejected \u{2014} a name that
/// does not match anything here costs nothing to ignore, and refusing the
/// whole firing over one bad entry would make this less predictable than
/// the presets it sits beside, not more.
fn scoped_authoring_context(names: &[String]) -> String {
    let mut out = String::from(
        "You are generating executable Rebis source. Return source only \u{2014} no fence, no prose, no explanation. The forms available, and only these:",
    );
    for name in names {
        if let Some((_, knowledge)) = FORM_KNOWLEDGE.iter().find(|(key, _)| key == name) {
            out.push_str("\n- ");
            out.push_str(knowledge);
        }
    }
    out.push_str(
        "\nDo not invent forms, and do not write anything beyond what the request below actually asks for.",
    );
    out
}

/// The names `(>< '("a" "b" …) …)` selected, if its first operand is a
/// quoted list (or a quoted single item) of prompts naming forms \u{2014} the
/// one shape [`scoped_authoring_context`] reads. Anything else (a bare
/// symbol, an ordinary prompt meant as content, no leading operand at all)
/// is not this, and the caller falls back to a named preset or the default.
fn quoted_form_names(expr: &Expr) -> Option<Vec<String>> {
    let Expr::Quote(inner) = expr else {
        return None;
    };
    // Quoted strings only — a bare operator glyph cannot spell this list.
    // `'(-> <- ~ [])`'s own first token is `->`, and `parse_group` claims
    // that token as heading a real quoted arrow template (`'(-> a b)`, the
    // shape essentially every macro body in the standard library is built
    // from) before `items_until`'s bare-glyph reading is ever considered —
    // there is no name in this list that is not also one of the operators
    // it names, so the ambiguity is not an edge case here, it is every case.
    // Quoted strings have no such collision (`"->"` is never a template
    // head), so they remain the only way to write this list.
    match inner.as_ref() {
        Expr::Compose(items) => {
            let names: Vec<String> = items
                .iter()
                .filter_map(|item| match item {
                    Expr::Prompt(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            (!names.is_empty()).then_some(names)
        }
        Expr::Prompt(text) => Some(vec![text.clone()]),
        _ => None,
    }
}

/// Structural calls are macros and may expand recursively. This budget bounds a
/// non-terminating expansion.
///
/// It used to be described as protecting the host stack, and it was: every
/// round of a loop cost several Rust frames, so this number was the language's
/// real iteration limit and it was set by how much stack a frame took. Tail
/// positions are trampolined now (see `Engine::run_node`), so a terminating
/// loop of any length costs constant stack, and this is what it says it is —
/// a guard against a macro that expands forever.
///
/// Raising it is therefore a reasonable thing for a host to do. The limit that
/// should stop a long loop is [`MAX_MODEL_CALLS`], because that is the one
/// counting the work.
pub const MAX_MACRO_EXPANSIONS: usize = 256;

/// How deep the interpreter may nest before it stops itself.
///
/// A different question from [`MAX_MACRO_EXPANSIONS`], which counts how MUCH
/// re-entry a run does. This bounds how much of it is on the Rust stack at one
/// moment, and the two are independent: tail positions are trampolined, so a
/// terminating loop of any length costs constant stack, but an operand
/// position is genuine recursion and costs a frame.
///
/// **This is not a statement about how deep a Rebis program may recurse.** It is
/// how deep it may recurse *on the stack the host provided*, and the default is
/// sized for the smallest stack a caller is likely to have: the 2 MiB a spawned
/// thread gets.
///
/// Debug frame sizes vary across compiler versions. Self-application can
/// overflow a 2 MiB thread stack at 128 nested frames on the current toolchain,
/// so the default leaves additional headroom. The source self-application
/// regression tests exercise this bound on the default test thread stack.
///
/// **A host that controls its own threads should give the interpreter a real
/// stack and raise this** with [`RuntimeLimits::with_nesting`]. Kaos runs it on
/// 256 MiB and sets 32768. Stack is virtual address space, committed as it is
/// touched, so depth costs nothing until it is used.
///
/// The honest consequence of the default: on a 2 MiB stack, a program that
/// nests deeply cannot spend the whole of [`MAX_MACRO_EXPANSIONS`], because it
/// runs out of frames first. The two limits answer different questions — how
/// MUCH re-entry, and how much of it at once — and only the second depends on
/// the host. Tail positions are trampolined and cost no frames at all, so this
/// binds only genuine operand-position recursion, which is true of every Lisp
/// and the reason every Lisp runs on a big stack.
pub const MAX_NESTING: usize = 96;
/// Maximum number of distinct uncached modules loaded by one orchestration.
pub const MAX_MODULE_IMPORTS: usize = 64;
/// Maximum model calls made by one default orchestration.
pub const MAX_MODEL_CALLS: usize = 1_024;
/// Default bound on concurrent branch evaluation inside one square. Square
/// branches are semantically unordered; this caps how many evaluate at once
/// under [`orchestrate_parallel`]. `1` reproduces sequential evaluation.
pub const MAX_CONCURRENCY: usize = 4;

thread_local! {
    /// Set for the lifetime of any OS thread spawned to run a `[]` branch
    /// concurrently with its siblings — see [`Engine::run_branches_concurrently`].
    static IN_CONCURRENT_BRANCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Is the calling thread currently evaluating one branch of a concurrently
/// executed `[]`?
///
/// A host [`Oracle`] that pins its own external session to one conversation —
/// a chat backend resuming a Claude/Codex session by id, say — must not do
/// that here: sibling branches have no ordering between them, so two threads
/// finishing their first call at once would both try to CREATE the same
/// session id and the second would be refused. Node-scoped, one-shot
/// semantics (no session persisted at all) are the correct behavior for a
/// branch; only a single serial call outside any branch may safely persist.
#[must_use]
pub fn in_concurrent_branch() -> bool {
    IN_CONCURRENT_BRANCH.with(std::cell::Cell::get)
}

/// Host-configurable, deterministic orchestration resource limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeLimits {
    macro_expansions: usize,
    module_imports: usize,
    model_calls: usize,
    max_concurrency: usize,
    nesting: usize,
    context_visits: usize,
}

impl RuntimeLimits {
    /// Reference production limits used by the convenience entry points.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            macro_expansions: MAX_MACRO_EXPANSIONS,
            module_imports: MAX_MODULE_IMPORTS,
            model_calls: MAX_MODEL_CALLS,
            max_concurrency: MAX_CONCURRENCY,
            nesting: MAX_NESTING,
            context_visits: crate::MAX_CONTEXT_VISITS,
        }
    }

    /// Bound traversal work in one `?< ... >` operation, including its nested
    /// branches, or one numeric context observation including its operand.
    /// Work counts inspected bytes and visited nodes; zero disables these operations.
    #[must_use]
    pub const fn with_context_visits(mut self, limit: usize) -> Self {
        self.context_visits = limit;
        self
    }

    /// Set how deep the interpreter may nest.
    ///
    /// Raise this only alongside a bigger stack. The default is sized for the
    /// smallest stack a caller is likely to have; a host that controls its own
    /// threads can afford far more, and should say so rather than discovering
    /// the ceiling as a crash.
    #[must_use]
    pub const fn with_nesting(mut self, limit: usize) -> Self {
        self.nesting = limit;
        self
    }

    /// Set the maximum number of macro expansions. Zero disables expansion.
    #[must_use]
    pub const fn with_macro_expansions(mut self, limit: usize) -> Self {
        self.macro_expansions = limit;
        self
    }

    /// Set the maximum number of distinct module loads. Zero disables imports.
    #[must_use]
    pub const fn with_module_imports(mut self, limit: usize) -> Self {
        self.module_imports = limit;
        self
    }

    /// Set the maximum number of model calls. Zero makes execution model-silent.
    #[must_use]
    pub const fn with_model_calls(mut self, limit: usize) -> Self {
        self.model_calls = limit;
        self
    }

    /// Bound concurrent branch evaluation within one square under
    /// [`orchestrate_parallel`]. `1` (or `0`) evaluates branches sequentially,
    /// byte-identical to the sequential entry points. The bound applies per
    /// square: nested squares each fan out up to this bound.
    #[must_use]
    pub const fn with_max_concurrency(mut self, limit: usize) -> Self {
        self.max_concurrency = if limit == 0 { 1 } else { limit };
        self
    }
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self::standard()
    }
}

/// Host boundary used by `(# module)`.
///
/// The language core never accesses a filesystem or network. A host maps the
/// symbolic module name to Rebis source under its own policy. A host may make a
/// folder importable by resolving it to a definition-only program containing
/// imports of its children, for example `((# tools/a) (# tools/b))`.
pub trait ModuleResolver {
    /// Return module source, `None` when it does not exist, or a host failure.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when module storage cannot be accessed.
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String>;

    /// A cheap freshness signal for `module` — a modification time, a content
    /// hash, anything that changes when and only when [`resolve`](Self::resolve)
    /// would now return something different.
    ///
    /// A module is compiled once per distinct fingerprint seen for its name and
    /// kept for the rest of the run under that fingerprint — the same
    /// once-per-process cost this always had. The default, a constant, keeps
    /// that exactly: every run sees one fingerprint for a name and compiles it
    /// once, precisely today's behaviour for a host that answers nothing here.
    ///
    /// A host that returns a real signal instead gets a running program that
    /// picks up an edited module on its own next reference to it — no restart,
    /// no host-side signalling, and no cost beyond this call on the same
    /// occasions [`resolve`](Self::resolve) already runs on: once per distinct
    /// module a program imports, not once per call a program makes. A `(#
    /// name)` written inside a macro's own body is what makes "its own next
    /// reference" arrive on a schedule a program chooses — once a round, say,
    /// rather than never again after the first line of it ran.
    fn fingerprint(&self, _module: &ModuleName) -> u64 {
        0
    }
}

/// A host with no external module resolver. Embedded `std/` modules remain
/// available through the normal orchestration entry points.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoModules;

impl ModuleResolver for NoModules {
    fn resolve(&self, _module: &ModuleName) -> Result<Option<String>, String> {
        Ok(None)
    }
}

/// Recursively resolve every `(# module)` reachable from `program` through
/// `modules`, and fold their top-level definitions into one `Expr::Program`
/// — so `category::typecheck`/`category::signatures` see a declaration made
/// in an imported file exactly as they see one made in `program` itself.
///
/// For a host that wants a single, one-shot, whole-program view — a `check`
/// or `typecheck` CLI command, a linter, anything that is not itself about
/// to *run* the program — rather than the budget-aware, cache-sharing
/// resolution `run_orchestration` does internally, which exists because an
/// actual run must never resolve one module twice or resolve one its own
/// module-import budget has already refused. Neither concern applies to a
/// read that happens once and is then thrown away. This version uses a fresh
/// cache and the default module limit: each distinct module name is
/// still resolved at most once *within this one call*, guarded against
/// cycles the same way, but nothing here is meant to be reused afterward.
///
/// Best-effort and silent on failure, matching [`crate::category::typecheck`]'s own
/// tolerance for a shape it does not recognize: a module that fails to
/// resolve, fails to parse, or is not shaped like a module (see
/// `Engine::compile_module`'s own validation, mirrored here) is simply left
/// out of the merge rather than reported, because a resolution diagnostic is
/// a different kind of finding than a type diagnostic, and this function's
/// only job is to give the type checker the fullest picture it can build.
///
/// Wraps `modules` with the same embedded-standard-library fallback every
/// `orchestrate*` entry point already gives a run, so `std/*` resolves here
/// exactly as it would for real execution — a caller that only knows its own
/// files would otherwise see every one of its own modules that imports
/// `std/measure` or the like fail its *whole* resolution the moment that one
/// import comes back unresolvable, losing every declaration and definition
/// in it, not merely the missing piece.
#[must_use]
pub fn resolve_modules(program: &Expr, modules: &dyn ModuleResolver) -> Expr {
    resolve_module_graph(program, modules).0
}

/// Resolve imports for an offline whole-program check, without executing terms.
///
/// Uses the runtime's module shapes and embedded standard library, with at most
/// `MAX_MODULE_IMPORTS` distinct loads. No model, inlet or host tool is invoked.
///
/// # Errors
/// Reports missing, unreadable, malformed, cyclic or excessive imports instead
/// of accepting a partial program with missing declarations.
pub fn resolve_modules_checked(
    program: &Expr,
    modules: &dyn ModuleResolver,
) -> Result<Expr, Vec<RuntimeDiagnostic>> {
    let (merged, errors) = resolve_module_graph(program, &crate::stdlib::WithStd(modules));
    if errors.is_empty() {
        Ok(merged)
    } else {
        Err(errors)
    }
}

#[allow(clippy::too_many_lines)]
fn resolve_module_graph(
    program: &Expr,
    modules: &dyn ModuleResolver,
) -> (Expr, Vec<RuntimeDiagnostic>) {
    // Peels through `(: rung body)`/`(/ model body)` wrapping the WHOLE
    // program — `main.rebis`'s own top form is exactly this, one `(: low
    // ...)` around everything, per `loki/metabolism`'s convention — to reach
    // the flat list of top-level forms underneath. A module's own shape is
    // still validated strictly by `module_items` below; this is only about
    // finding where the entry program's own imports live.
    fn items_of(expr: &Expr) -> Vec<Expr> {
        match expr {
            Expr::Program(items) | Expr::Compose(items) => items.clone(),
            Expr::Effort { body, .. } | Expr::Model { body, .. } => items_of(body),
            other => vec![other.clone()],
        }
    }

    fn module_items(parsed: &Expr) -> Option<Vec<Expr>> {
        match parsed {
            Expr::Program(items) | Expr::Compose(items) => Some(items.clone()),
            Expr::Function { .. } | Expr::Import { .. } => Some(vec![parsed.clone()]),
            Expr::Call { .. } if is_type_declaration(parsed) => Some(vec![parsed.clone()]),
            Expr::Model { body, .. }
                if matches!(body.as_ref(), Expr::Function { .. } | Expr::Import { .. }) =>
            {
                Some(vec![parsed.clone()])
            }
            _ => None,
        }
    }

    fn import_module(item: &Expr) -> Option<&ModuleName> {
        match item {
            Expr::Import { module } => Some(module),
            Expr::Model { body, .. } => import_module(body),
            _ => None,
        }
    }

    // Returns both the module's callable exports AND every `_` declaration
    // found anywhere in it or in what it transitively imports. A declaration
    // is not an export — `compile_module`'s own real resolution correctly
    // never puts one in `Functions`, since nothing may *call* a type
    // declaration — but `category::typecheck`/`signatures` read declarations
    // by finding the literal `(_ f A B)` form somewhere in the tree they are
    // given, so one that is resolved here and then dropped would resolve
    // successfully and still never be seen: exactly the gap that made every
    // declaration in an imported module invisible before this existed.
    type ResolvedModule = Result<(Functions, Vec<Expr>), RuntimeDiagnostic>;

    fn resolve_one(
        module: &ModuleName,
        modules: &dyn ModuleResolver,
        seen: &mut BTreeMap<ModuleName, ResolvedModule>,
        stack: &mut Vec<ModuleName>,
    ) -> ResolvedModule {
        if let Some(cached) = seen.get(module) {
            return cached.clone();
        }
        if stack.contains(module) {
            let mut cycle = stack.clone();
            cycle.push(module.clone());
            return Err(RuntimeDiagnostic::ImportCycle { modules: cycle });
        }
        if seen.len() + stack.len() >= MAX_MODULE_IMPORTS {
            return Err(RuntimeDiagnostic::ModuleLimit {
                limit: MAX_MODULE_IMPORTS,
            });
        }
        stack.push(module.clone());
        let resolved = (|| {
            let invalid = |message: String| RuntimeDiagnostic::InvalidModule {
                module: module.clone(),
                message,
            };
            let source = modules
                .resolve(module)
                .map_err(|message| RuntimeDiagnostic::ModuleLoadFailure {
                    module: module.clone(),
                    message,
                })?
                .ok_or_else(|| RuntimeDiagnostic::ModuleNotFound {
                    module: module.clone(),
                })?;
            let parsed = parse(&source).map_err(|error| invalid(error.to_string()))?;
            let items = module_items(&parsed)
                .ok_or_else(|| invalid("expected definitions, declarations or imports".into()))?;
            let mut exports = Functions::new();
            let mut declarations = Vec::new();
            for item in items {
                match item {
                    Expr::Function { name, params, body } => {
                        exports.insert(name, (params, body.as_ref().clone()));
                    }
                    Expr::Import { module: inner } => {
                        let (nested, nested_decls) = resolve_one(&inner, modules, seen, stack)?;
                        exports.extend(nested);
                        declarations.extend(nested_decls);
                    }
                    Expr::Model { selector, body } => match body.as_ref() {
                        Expr::Function { name, params, body } => {
                            exports.insert(
                                name.clone(),
                                (
                                    params.clone(),
                                    Expr::Model {
                                        selector: selector.clone(),
                                        body: body.clone(),
                                    },
                                ),
                            );
                        }
                        Expr::Import { module: inner } => {
                            let (nested, nested_decls) = resolve_one(inner, modules, seen, stack)?;
                            exports.extend(nested);
                            declarations.extend(nested_decls);
                        }
                        _ => {
                            return Err(invalid(
                                "modules may contain only definitions, declarations or imports"
                                    .into(),
                            ))
                        }
                    },
                    item if is_type_declaration(&item) => declarations.push(item),
                    _ => {
                        return Err(invalid(
                            "modules may contain only definitions, declarations or imports".into(),
                        ))
                    }
                }
            }
            Ok((exports, declarations))
        })();
        stack.pop();
        seen.insert(module.clone(), resolved.clone());
        resolved
    }

    let modules = crate::stdlib::WithStd(modules);
    let modules: &dyn ModuleResolver = &modules;
    let mut seen = BTreeMap::new();
    let mut stack = Vec::new();
    let mut all_declarations = Vec::new();
    let mut errors = Vec::new();
    let mut merged = Vec::new();
    for item in items_of(program) {
        if let Some(module) = import_module(&item) {
            match resolve_one(module, modules, &mut seen, &mut stack) {
                Ok((functions, declarations)) => {
                    for (name, (params, body)) in functions {
                        merged.push(Expr::Function {
                            name,
                            params,
                            body: Box::new(body),
                        });
                    }
                    all_declarations.extend(declarations);
                }
                Err(error) => {
                    if !errors.contains(&error) {
                        errors.push(error);
                    }
                }
            }
        } else {
            merged.push(item);
        }
    }
    merged.extend(all_declarations);
    (Expr::Program(merged), errors)
}

/// The default input seam: every port is unavailable. Hosts that never receive
/// external input keep this, and `(& port body)` runs its body with the port
/// unbound.
pub(crate) struct NoInlet;
pub(crate) use NoInlet as NoInletHost;

impl Inlet for NoInlet {
    fn ask(&self, _label: Option<&str>) -> Option<Received> {
        None
    }
}

/// The numeric reading of text: letters to numbers, summed.
///
/// The oldest crossing there is, and mechanically an ordinary hash — which is
/// the point. It is deterministic, free, and reproducible, so the same text
/// always gives the same quantity. What it is NOT is a claim that the number
/// means anything about the text; it is a selector, and the library treats it
/// the way it treats every other free deterministic judge.
///
/// `a`–`z` are 1–26, digits are themselves, and everything else is skipped, so
/// case and punctuation cannot change a reading.
fn gematria(text: &str) -> i128 {
    text.chars()
        .filter_map(|c| {
            let lower = c.to_ascii_lowercase();
            if lower.is_ascii_alphabetic() {
                Some(i128::from(lower as u8 - b'a') + 1)
            } else {
                lower.to_digit(10).map(i128::from)
            }
        })
        .sum()
}

/// A `'static` no-op inlet for concurrent square branches, which cannot borrow
/// the orchestrating engine's inlet across thread boundaries.
static NO_INLET: NoInlet = NoInlet;

/// Counts expansions, so a name renamed in a recursive call stays distinct
/// from the same name renamed in its parent.
static EXPANSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Alpha-rename every binding a macro body writes for itself.
///
/// Without this, a macro's own `=` swallows a caller's name. Not hypothetical:
/// `std/measure`'s `std-cheaper-than` binds `before`, then substitutes the
/// caller's expressions inside that scope, so
///
/// ```text
/// (= before "NINETY-NINE"
///    (std-cheaper-than 5 ("w") ($ "sees: " before) ("no")))
/// ```
///
/// asked the model `sees: 1`. The caller's binding was replaced by one they
/// never wrote and could not see. Every macro binding with `=` carried the same
/// trap, which made a macro's private names part of its public contract — the
/// opposite of what a library is for.
///
/// The rule is Scheme's and needs no operator: a name the BODY writes is
/// renamed; a name arriving as an ARGUMENT keeps the caller's spelling. Two
/// exemptions, both deliberate:
///
/// - **`it`.** The anaphoric macro is the one case where capture is the POINT:
///   a caller writes an argument mentioning `it` knowing the body will bind it,
///   and renaming would break the only form whose contract is that a name
///   crosses the boundary. (`->` also binds `it`, but as a runtime port and
///   only in the numeric plane, so this pass never sees that one.)
/// - **Parameter names.** In an unquoted body a bare symbol matching a
///   parameter is a substitution site, so renaming it would break the call. In
///   a quoted body it cannot be reached except through `,`, so skipping costs
///   nothing. One rule, safe under both spellings.
///
/// Only depth-0 bindings are renamed. A `=` inside a nested quote is a template
/// being *produced*, not a binding being executed, and belongs to whoever
/// eventually runs it.
// Exhaustive over the AST, like `substitute` and for the same reason: every
// variant must appear, so the length tracks the language rather than any
// complexity worth extracting. A wildcard arm here would silently skip a form
// added later, and a form that escapes renaming is a capture bug that only
// shows up in someone else's program.
#[allow(clippy::too_many_lines)]
fn freshen(body: &Expr, params: &[String], tag: u64) -> Expr {
    #[allow(clippy::too_many_lines)]
    fn walk(
        expr: &Expr,
        renames: &BTreeMap<String, String>,
        params: &[String],
        tag: u64,
        depth: usize,
    ) -> Expr {
        if crate::category::is_categorical_template(expr) {
            return expr.clone();
        }
        let go = |e: &Expr| walk(e, renames, params, tag, depth);
        let boxed = |e: &Expr| Box::new(walk(e, renames, params, tag, depth));
        let list = |items: &[Expr]| items.iter().map(&go).collect::<Vec<_>>();
        match expr {
            // A parameter hole: the argument is the caller's, in the caller's
            // names, and nothing here may touch it. This one line is what makes
            // hygiene correct and substitution keep working at the same time.
            Expr::Unquote(inner) if depth == 0 => match inner.as_ref() {
                // Unless the body bound it itself. `(= xs … (f ,xs))` spreads
                // the binding, and a binding is exactly what was renamed a
                // moment ago — so a comma over one has to follow it. Without
                // this the comma points at a name nobody bound, which is
                // silently no spread at all rather than a diagnostic.
                Expr::Symbol(name) if renames.contains_key(name) => {
                    Expr::Unquote(Box::new(Expr::Symbol(renames[name].clone())))
                }
                _ => Expr::Unquote(inner.clone()),
            },
            Expr::Unquote(inner) => {
                Expr::Unquote(Box::new(walk(inner, renames, params, tag, depth - 1)))
            }
            Expr::Quote(inner) => {
                Expr::Quote(Box::new(walk(inner, renames, params, tag, depth + 1)))
            }
            // A backtick's holes follow the body's renames exactly as a
            // template's do, so `,k` over a name this body bound captures that
            // binding and not a stranger's.
            Expr::Quasi(inner) => {
                Expr::Quasi(Box::new(walk(inner, renames, params, tag, depth + 1)))
            }
            Expr::Close(items) => Expr::Close(list(items)),
            Expr::Items(items) => Expr::Items(list(items)),
            Expr::Rescue { body, fallback } => Expr::Rescue {
                body: boxed(body),
                fallback: boxed(fallback),
            },
            Expr::Symbol(name) => match renames.get(name) {
                Some(fresh) => Expr::Symbol(fresh.clone()),
                None => expr.clone(),
            },
            Expr::Bind { name, value, body } => {
                // The value is computed before the name exists, so it sees the
                // renames in force OUTSIDE this binding — the same reading
                // `substitute` already takes of `(= x (f x) …)`.
                let value = boxed(value);
                let exempt = depth > 0 || name == "it" || params.contains(name);
                if exempt {
                    return Expr::Bind {
                        name: name.clone(),
                        value,
                        body: boxed(body),
                    };
                }
                let fresh = format!("{name}\u{1}{tag}");
                let mut inner = renames.clone();
                inner.insert(name.clone(), fresh.clone());
                Expr::Bind {
                    name: fresh,
                    value,
                    body: Box::new(walk(body, &inner, params, tag, depth)),
                }
            }
            // A macro defined inside a macro gets its own scope; its parameters
            // shadow, so any rename of the same name stops at the boundary.
            Expr::Function {
                name,
                params: inner_params,
                body,
            } => {
                let kept: BTreeMap<String, String> = renames
                    .iter()
                    .filter(|(key, _)| !inner_params.contains(key))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                Expr::Function {
                    name: name.clone(),
                    params: inner_params.clone(),
                    body: Box::new(walk(body, &kept, params, tag, depth)),
                }
            }
            Expr::Source | Expr::Ask | Expr::Prompt(_) | Expr::Import { .. } => expr.clone(),
            Expr::Numeric(items) => Expr::Numeric(list(items)),
            Expr::Meta(items) => Expr::Meta(list(items)),
            Expr::Program(items) => Expr::Program(list(items)),
            Expr::Compose(items) => Expr::Compose(list(items)),
            Expr::Imaginary(items) => Expr::Imaginary(list(items)),
            Expr::Concat(items) => Expr::Concat(list(items)),
            Expr::Flashback(items) => Expr::Flashback(list(items)),
            Expr::ContextSearch(items) => Expr::ContextSearch(list(items)),
            Expr::ContextSelect(items) => Expr::ContextSelect(list(items)),
            Expr::Supersede { topic, body } => Expr::Supersede {
                topic: boxed(topic),
                body: boxed(body),
            },
            Expr::Invariant { check, body } => Expr::Invariant {
                check: boxed(check),
                body: boxed(body),
            },
            Expr::Invert(inner) => Expr::Invert(boxed(inner)),
            Expr::Dream(inner) => Expr::Dream(boxed(inner)),
            Expr::Thought(inner) => Expr::Thought(boxed(inner)),
            Expr::Learn(inner) => Expr::Learn(boxed(inner)),
            Expr::Unthought(inner) => Expr::Unthought(boxed(inner)),
            Expr::Effort { level, body } => Expr::Effort {
                level: level.clone(),
                body: boxed(body),
            },
            Expr::Load(path) => Expr::Load(boxed(path)),
            Expr::Model { selector, body } => Expr::Model {
                selector: selector.clone(),
                body: boxed(body),
            },
            Expr::Square { mediator, branches } => Expr::Square {
                mediator: boxed(mediator),
                branches: list(branches),
            },
            Expr::Conditional {
                condition,
                when_yes,
                when_no,
            } => Expr::Conditional {
                condition: boxed(condition),
                when_yes: boxed(when_yes),
                when_no: boxed(when_no),
            },
            Expr::Forward(a, b) => Expr::Forward(boxed(a), boxed(b)),
            Expr::Backflow(a, b) => Expr::Backflow(boxed(a), boxed(b)),
            Expr::Identity => Expr::Identity,
            Expr::Context { context, body } => Expr::Context {
                context: boxed(context),
                body: boxed(body),
            },
            // A call name can now refer to a BINDING as well as a macro, since
            // a name bound to syntax runs when called. So it follows the
            // renames — a macro name is never in the map, because macros are
            // defined rather than bound, and a body calling a name it bound
            // itself has to reach its own.
            Expr::Call { name, args } => Expr::Call {
                name: renames.get(name).unwrap_or(name).clone(),
                args: list(args),
            },
        }
    }
    walk(body, &BTreeMap::new(), params, tag, 0)
}

mod numeric;

/// Text held as a value: `'"…"`, which answers and interpolates as its
/// characters and never fires.
fn held(text: String) -> Expr {
    Expr::Quote(Box::new(Expr::Prompt(text)))
}

/// The enumerated items of an answer, as `?#` reads them.
///
/// Deterministic and documented, because a program's cost and meaning both
/// depend on it:
///
/// 1. When any line opens with an item marker — `-`, `*`, `+` or `•` and a
///    space; `1.` `1)` or `(1)` and a space — the items are those lines, the
///    marker removed. An unmarked line after a marked one continues it; an
///    unmarked line before the first marker is a preamble and is dropped.
/// 2. Otherwise every non-blank line is an item.
///
/// Surrounding whitespace is trimmed and empty items are dropped, so an empty
/// answer reads as `'()`.
pub(crate) fn read_items(text: &str) -> Vec<String> {
    fn marker(line: &str) -> Option<&str> {
        for bullet in ["- ", "* ", "+ ", "• "] {
            if let Some(rest) = line.strip_prefix(bullet) {
                return Some(rest);
            }
        }
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && digits < 4 {
            let rest = &line[digits..];
            for close in [". ", ") "] {
                if let Some(item) = rest.strip_prefix(close) {
                    return Some(item);
                }
            }
        }
        if let Some(inner) = line.strip_prefix('(') {
            let digits = inner.chars().take_while(char::is_ascii_digit).count();
            if digits > 0 && digits < 4 {
                if let Some(item) = inner[digits..].strip_prefix(") ") {
                    return Some(item);
                }
            }
        }
        None
    }
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let marked = lines.iter().any(|line| marker(line).is_some());
    let mut items: Vec<String> = Vec::new();
    if marked {
        let mut open = false;
        for line in lines {
            if let Some(item) = marker(line) {
                items.push(item.trim().to_string());
                open = true;
            } else if line.is_empty() {
                // A blank line ends an item; the next unmarked line is prose.
                open = false;
            } else if open {
                if let Some(last) = items.last_mut() {
                    last.push(' ');
                    last.push_str(line);
                }
            }
        }
    } else {
        items = lines
            .into_iter()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
    }
    items.retain(|item| !item.is_empty());
    items
}

/// Resolve a `,name` selector against a macro's arguments, if it names one.
///
/// A `,name` selector has two readings and they layer rather than compete: at
/// EXPANSION it is a macro parameter, and whatever survives expansion is a name
/// the RUN looks up. So `(~ ask-on (m) '(/ ,m …))` works, and so does
/// `(= m (choose-a-model) (/ ,m …))`, and neither had to be spelled differently.
///
/// Only a bare symbol substitutes. Anything else is not a model selector, and
/// leaving it for the run means the refusal names what it actually got.
fn routed_selector(selector: &ModelSelector, bindings: &BTreeMap<String, Expr>) -> ModelSelector {
    let Some(name) = selector.as_str().strip_prefix(',') else {
        return selector.clone();
    };
    match bindings.get(name) {
        Some(Expr::Symbol(word)) => {
            ModelSelector::try_from(word.as_str()).unwrap_or_else(|_| selector.clone())
        }
        _ => selector.clone(),
    }
}

/// The same layering for a rung: at expansion `,name` is a macro parameter,
/// and whatever survives expansion is a name the run looks up.
///
/// A parameter bound to something that is not a rung is left as it was written,
/// exactly as a bad selector is — the diagnostic belongs to the run, which can
/// say what the name actually stood for, not to expansion, which cannot.
fn effort_level(level: &EffortSelector, bindings: &BTreeMap<String, Expr>) -> EffortSelector {
    let EffortSelector::Named(name) = level else {
        return level.clone();
    };
    match bindings.get(name) {
        Some(Expr::Symbol(word)) => {
            Effort::try_from(word.as_str()).map_or_else(|_| level.clone(), EffortSelector::Said)
        }
        _ => level.clone(),
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn substitute(expr: &Expr, bindings: &BTreeMap<String, Expr>) -> Expr {
    // `__` owns its binders, type names and tags. It is checked as a closed
    // term, so a same-named host parameter must never rewrite its interior.
    if crate::category::is_categorical_template(expr) {
        return expr.clone();
    }
    match expr {
        // Resolved against the ROOT at run time, so expansion leaves it alone.
        Expr::Source => Expr::Source,
        Expr::Numeric(items) => {
            Expr::Numeric(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::Meta(items) => Expr::Meta(items.iter().map(|e| substitute(e, bindings)).collect()),
        Expr::Supersede { topic, body } => Expr::Supersede {
            topic: Box::new(substitute(topic, bindings)),
            body: Box::new(substitute(body, bindings)),
        },
        Expr::Invariant { check, body } => Expr::Invariant {
            check: Box::new(substitute(check, bindings)),
            body: Box::new(substitute(body, bindings)),
        },
        Expr::Program(forms) => Expr::Program(
            forms
                .iter()
                .map(|form| substitute(form, bindings))
                .collect(),
        ),
        Expr::Symbol(name) => bindings.get(name).cloned().unwrap_or_else(|| expr.clone()),
        // A quote is an expansion boundary. Only explicit unquotes inside it
        // may see the macro's bindings.
        Expr::Prompt(_) | Expr::Quote(_) | Expr::Import { .. } | Expr::Ask => expr.clone(),
        // A backtick is not a boundary to a macro's own parameters: its `,`
        // holes that name one are filled now, and the rest wait for the run.
        Expr::Quasi(inner) => Expr::Quasi(Box::new(fill_holes(inner, bindings))),
        Expr::Close(items) => Expr::Close(items.iter().map(|e| substitute(e, bindings)).collect()),
        Expr::Items(items) => Expr::Items(items.iter().map(|e| substitute(e, bindings)).collect()),
        Expr::Rescue { body, fallback } => Expr::Rescue {
            body: Box::new(substitute(body, bindings)),
            fallback: Box::new(substitute(fallback, bindings)),
        },
        Expr::Model { selector, body } => Expr::Model {
            selector: routed_selector(selector, bindings),
            body: Box::new(substitute(body, bindings)),
        },
        Expr::Unquote(inner) => substitute(inner, bindings),
        Expr::Invert(inner) => Expr::Invert(Box::new(substitute(inner, bindings))),
        Expr::Dream(inner) => Expr::Dream(Box::new(substitute(inner, bindings))),
        Expr::Thought(inner) => Expr::Thought(Box::new(substitute(inner, bindings))),
        Expr::Learn(inner) => Expr::Learn(Box::new(substitute(inner, bindings))),
        Expr::Unthought(inner) => Expr::Unthought(Box::new(substitute(inner, bindings))),
        Expr::Effort { level, body } => Expr::Effort {
            level: effort_level(level, bindings),
            body: Box::new(substitute(body, bindings)),
        },
        Expr::Compose(items) => {
            Expr::Compose(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::Imaginary(items) => {
            Expr::Imaginary(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::Concat(items) => {
            Expr::Concat(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::Flashback(items) => {
            Expr::Flashback(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::ContextSearch(items) => {
            Expr::ContextSearch(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::ContextSelect(items) => {
            Expr::ContextSelect(items.iter().map(|e| substitute(e, bindings)).collect())
        }
        Expr::Square { mediator, branches } => Expr::Square {
            // A BARE name in mediator position is the mediation's name, not a
            // hole. The rule is the language's own — a parameter reaches a body
            // through `,` and a written name does not — and mediator position
            // is where breaking it is silent: a macro whose parameter happened
            // to be called `sum` turned `([sum] ,sum 2)` into `([5] 5 2)` and
            // reported "`5` is not a numeric mediation", naming the argument
            // and not the collision. `[,judge]` still substitutes, which is how
            // every judge in std is passed.
            mediator: match mediator.as_ref() {
                Expr::Symbol(_) => mediator.clone(),
                other => Box::new(substitute(other, bindings)),
            },
            branches: branches.iter().map(|e| substitute(e, bindings)).collect(),
        },
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => Expr::Conditional {
            condition: Box::new(substitute(condition, bindings)),
            when_yes: Box::new(substitute(when_yes, bindings)),
            when_no: Box::new(substitute(when_no, bindings)),
        },
        Expr::Forward(a, b) => Expr::Forward(
            Box::new(substitute(a, bindings)),
            Box::new(substitute(b, bindings)),
        ),
        Expr::Backflow(a, b) => Expr::Backflow(
            Box::new(substitute(a, bindings)),
            Box::new(substitute(b, bindings)),
        ),
        Expr::Identity => Expr::Identity,
        Expr::Call { name, args } => {
            let substituted_args: Vec<Expr> =
                args.iter().map(|e| substitute(e, bindings)).collect();
            match bindings.get(name) {
                Some(Expr::Symbol(bound)) => Expr::Call {
                    name: bound.clone(),
                    args: substituted_args,
                },
                // A parameter bound to an actual lambda/macro VALUE (not just a
                // name) cannot be expressed as `Call { name, .. }` — `name` is a
                // bare String, and there is no string that means "this value,
                // whatever it is". Rewritten as a `Compose` with the function in
                // head position instead, the exact shape the unquote idiom
                // (`'(,f x)`) already produces after `expand_quoted`/`normalize`
                // — so this reaches the SAME direct-application special case in
                // `run_node_inner`'s `Compose` arm, unchanged. Without this arm,
                // an ordinary `(f x)` with `f` bound to a lambda value silently
                // left `f` as an unresolved callee and failed as `UndefinedMacro`.
                Some(function @ Expr::Function { .. }) => {
                    let mut items = vec![function.clone()];
                    items.extend(substituted_args);
                    Expr::Compose(items)
                }
                _ => Expr::Call {
                    name: name.clone(),
                    args: substituted_args,
                },
            }
        }
        Expr::Function { name, params, body } => {
            let inner = bindings
                .iter()
                .filter(|(key, _)| !params.contains(key))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Expr::Function {
                name: name.clone(),
                params: params.clone(),
                body: Box::new(substitute(body, &inner)),
            }
        }
        // The bound name shadows a macro binding of the same name inside the
        // BODY only. The value is evaluated before the name exists, so it is
        // outside its own scope — `(= x (f x) …)` computes with the caller's
        // `x`, which is the only reading under which the form is a binding
        // rather than a definition.
        Expr::Bind { name, value, body } => {
            let inner = bindings
                .iter()
                .filter(|(key, _)| *key != name)
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            Expr::Bind {
                name: name.clone(),
                value: Box::new(substitute(value, bindings)),
                body: Box::new(substitute(body, &inner)),
            }
        }
        Expr::Load(path) => Expr::Load(Box::new(substitute(path, bindings))),
        Expr::Context { context, body } => Expr::Context {
            context: Box::new(substitute(context, bindings)),
            body: Box::new(substitute(body, bindings)),
        },
    }
}

/// Expand one implicitly quasiquoted macro template. At depth zero an
/// unquote is replaced by its structurally substituted expression. Nested
/// quotes remain syntax and require a corresponding nested unquote.
#[allow(clippy::too_many_lines)]
fn expand_quoted(expr: &Expr, bindings: &BTreeMap<String, Expr>, depth: usize) -> Expr {
    expand_quoted_with(expr, bindings, depth, false)
}

/// Fill a backtick's holes: every `,name` at its own level whose name is in
/// `bindings` is replaced, and every other `,name` is KEPT, for a macro or a
/// lambda's own parameters to fill later. Unlike a macro template, a
/// backtick reaches through nested `'` quotes — capture is the point of it —
/// and stops only at a nested backtick, which owns its own holes.
pub(crate) fn fill_holes(expr: &Expr, bindings: &BTreeMap<String, Expr>) -> Expr {
    expand_quoted_with(expr, bindings, 0, true)
}

#[allow(clippy::too_many_lines)]
fn expand_quoted_with(
    expr: &Expr,
    bindings: &BTreeMap<String, Expr>,
    depth: usize,
    keep: bool,
) -> Expr {
    if crate::category::is_categorical_template(expr) {
        return expr.clone();
    }
    match expr {
        Expr::Source => Expr::Source,
        Expr::Numeric(items) => Expr::Numeric(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Meta(items) => Expr::Meta(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Supersede { topic, body } => Expr::Supersede {
            topic: Box::new(expand_quoted_with(topic, bindings, depth, keep)),
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Invariant { check, body } => Expr::Invariant {
            check: Box::new(expand_quoted_with(check, bindings, depth, keep)),
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Program(forms) => Expr::Program(
            forms
                .iter()
                .map(|form| expand_quoted_with(form, bindings, depth, keep))
                .collect(),
        ),
        Expr::Unquote(inner) if depth == 0 => match inner.as_ref() {
            // A hole nothing fills yet stays a hole.
            Expr::Symbol(name) if keep && !bindings.contains_key(name) => expr.clone(),
            _ => substitute(inner, bindings),
        },
        Expr::Unquote(inner) => Expr::Unquote(Box::new(expand_quoted_with(
            inner,
            bindings,
            depth - 1,
            keep,
        ))),
        // Under a backtick a nested `'` is data the backtick still reaches
        // into; under a template it is a level of its own.
        Expr::Quote(inner) => Expr::Quote(Box::new(expand_quoted_with(
            inner,
            bindings,
            if keep { depth } else { depth + 1 },
            keep,
        ))),
        Expr::Quasi(inner) => Expr::Quasi(Box::new(expand_quoted_with(
            inner,
            bindings,
            depth + 1,
            keep,
        ))),
        Expr::Close(items) => Expr::Close(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Items(items) => Expr::Items(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Rescue { body, fallback } => Expr::Rescue {
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
            fallback: Box::new(expand_quoted_with(fallback, bindings, depth, keep)),
        },
        Expr::Invert(inner) => {
            Expr::Invert(Box::new(expand_quoted_with(inner, bindings, depth, keep)))
        }
        Expr::Dream(inner) => {
            Expr::Dream(Box::new(expand_quoted_with(inner, bindings, depth, keep)))
        }
        Expr::Learn(inner) => {
            Expr::Learn(Box::new(expand_quoted_with(inner, bindings, depth, keep)))
        }
        Expr::Thought(inner) => {
            Expr::Thought(Box::new(expand_quoted_with(inner, bindings, depth, keep)))
        }
        Expr::Unthought(inner) => {
            Expr::Unthought(Box::new(expand_quoted_with(inner, bindings, depth, keep)))
        }
        Expr::Effort { level, body } => Expr::Effort {
            // Only at depth zero, as with a selector: a rung inside a nested
            // quote belongs to the template being produced, not to this
            // expansion.
            level: if depth == 0 {
                effort_level(level, bindings)
            } else {
                level.clone()
            },
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Bind { name, value, body } => Expr::Bind {
            name: name.clone(),
            value: Box::new(expand_quoted_with(value, bindings, depth, keep)),
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Prompt(_) | Expr::Symbol(_) | Expr::Import { .. } | Expr::Ask => expr.clone(),
        Expr::Model { selector, body } => Expr::Model {
            // Only at depth zero: a selector inside a nested quote belongs to
            // the template being produced, not to this expansion.
            selector: if depth == 0 {
                routed_selector(selector, bindings)
            } else {
                selector.clone()
            },
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Compose(items) => Expr::Compose(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Imaginary(items) => Expr::Imaginary(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Concat(items) => Expr::Concat(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Flashback(items) => Expr::Flashback(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::ContextSearch(items) => Expr::ContextSearch(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::ContextSelect(items) => Expr::ContextSelect(
            items
                .iter()
                .map(|item| expand_quoted_with(item, bindings, depth, keep))
                .collect(),
        ),
        Expr::Square { mediator, branches } => Expr::Square {
            mediator: Box::new(expand_quoted_with(mediator, bindings, depth, keep)),
            branches: branches
                .iter()
                .map(|branch| expand_quoted_with(branch, bindings, depth, keep))
                .collect(),
        },
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => Expr::Conditional {
            condition: Box::new(expand_quoted_with(condition, bindings, depth, keep)),
            when_yes: Box::new(expand_quoted_with(when_yes, bindings, depth, keep)),
            when_no: Box::new(expand_quoted_with(when_no, bindings, depth, keep)),
        },
        Expr::Forward(a, b) => Expr::Forward(
            Box::new(expand_quoted_with(a, bindings, depth, keep)),
            Box::new(expand_quoted_with(b, bindings, depth, keep)),
        ),
        Expr::Backflow(a, b) => Expr::Backflow(
            Box::new(expand_quoted_with(a, bindings, depth, keep)),
            Box::new(expand_quoted_with(b, bindings, depth, keep)),
        ),
        Expr::Identity => Expr::Identity,
        Expr::Function { name, params, body } => Expr::Function {
            name: name.clone(),
            params: params.clone(),
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Load(path) => Expr::Load(Box::new(expand_quoted_with(path, bindings, depth, keep))),
        Expr::Context { context, body } => Expr::Context {
            context: Box::new(expand_quoted_with(context, bindings, depth, keep)),
            body: Box::new(expand_quoted_with(body, bindings, depth, keep)),
        },
        Expr::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| expand_quoted_with(arg, bindings, depth, keep))
                .collect(),
        },
    }
}

/// Turn every `Compose` whose first item is a bare `Symbol` into the `Call`
/// it means once a program actually runs: quoted source stores `(f x)` as
/// structural DATA — a group of two symbols — because nothing at parse time
/// yet knows `f` names a macro rather than a value being handed somewhere
/// else. This is the one pass that resolves that ambiguity, structurally,
/// with no model call and no binding lookup: a leading bare symbol in a
/// group is read as a call head, exactly the reading `substitute`/
/// `expand_quoted` already commit to once a template is actually applied.
///
/// `category::walk` calls this on a declared macro's own body before typing
/// it, for exactly the reason `expand_macro` already calls it on a body
/// about to run: a `(_ f A B)` declaration is a promise about what happens
/// when `f` is *called*, and every real call inside an ordinary macro
/// definition is written inside that macro's own quoted template — so a
/// checker that never normalized would see every nested call as an anonymous
/// group of symbols, never as the call it becomes, and could not verify
/// anything but a composition written directly, unquoted, at the very top of
/// a program.
pub(crate) fn normalize(expr: Expr) -> Expr {
    match expr {
        Expr::Compose(items) => {
            let mut items: Vec<_> = items.into_iter().map(normalize).collect();
            if matches!(items.first(), Some(Expr::Symbol(_))) {
                let Expr::Symbol(name) = items.remove(0) else {
                    unreachable!()
                };
                Expr::Call { name, args: items }
            } else {
                Expr::Compose(items)
            }
        }
        Expr::Concat(items) => Expr::Concat(items.into_iter().map(normalize).collect()),
        Expr::Flashback(items) => Expr::Flashback(items.into_iter().map(normalize).collect()),
        Expr::ContextSearch(items) => {
            Expr::ContextSearch(items.into_iter().map(normalize).collect())
        }
        Expr::ContextSelect(items) => {
            Expr::ContextSelect(items.into_iter().map(normalize).collect())
        }
        Expr::Square { mediator, branches } => Expr::Square {
            mediator: Box::new(normalize(*mediator)),
            branches: branches.into_iter().map(normalize).collect(),
        },
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => Expr::Conditional {
            condition: Box::new(normalize(*condition)),
            when_yes: Box::new(normalize(*when_yes)),
            when_no: Box::new(normalize(*when_no)),
        },
        Expr::Forward(a, b) => Expr::Forward(Box::new(normalize(*a)), Box::new(normalize(*b))),
        Expr::Backflow(a, b) => Expr::Backflow(Box::new(normalize(*a)), Box::new(normalize(*b))),
        Expr::Identity => Expr::Identity,
        Expr::Function { name, params, body } => Expr::Function {
            name,
            params,
            body: Box::new(normalize(*body)),
        },
        Expr::Call { name, args } => Expr::Call {
            name,
            args: args.into_iter().map(normalize).collect(),
        },
        // A nested quote is DATA, not a template being built, so the
        // application reading stays undone inside it. `expand_macro` has
        // already stripped the body's own quote before normalizing, so what
        // is left here is a list a program will hold — and normalizing it
        // would turn `'(1 2 3)` back into a call to `1`.
        quoted @ (Expr::Quote(_) | Expr::Quasi(_)) => quoted,
        Expr::Close(items) => Expr::Close(items.into_iter().map(normalize).collect()),
        Expr::Items(items) => Expr::Items(items.into_iter().map(normalize).collect()),
        Expr::Rescue { body, fallback } => Expr::Rescue {
            body: Box::new(normalize(*body)),
            fallback: Box::new(normalize(*fallback)),
        },
        Expr::Unquote(inner) => Expr::Unquote(Box::new(normalize(*inner))),
        Expr::Invert(inner) => Expr::Invert(Box::new(normalize(*inner))),
        Expr::Dream(inner) => Expr::Dream(Box::new(normalize(*inner))),
        Expr::Thought(inner) => Expr::Thought(Box::new(normalize(*inner))),
        Expr::Learn(inner) => Expr::Learn(Box::new(normalize(*inner))),
        Expr::Unthought(inner) => Expr::Unthought(Box::new(normalize(*inner))),
        Expr::Bind { name, value, body } => Expr::Bind {
            name,
            value: Box::new(normalize(*value)),
            body: Box::new(normalize(*body)),
        },
        Expr::Ask => Expr::Ask,
        Expr::Load(path) => Expr::Load(Box::new(normalize(*path))),
        Expr::Context { context, body } => Expr::Context {
            context: Box::new(normalize(*context)),
            body: Box::new(normalize(*body)),
        },
        Expr::Model { selector, body } => Expr::Model {
            selector,
            body: Box::new(normalize(*body)),
        },
        Expr::Import { .. } => expr,
        // Every boundary that holds sub-programs, or this stops at it. A
        // higher-order call written `(,op ,x)` is a Compose until it is
        // normalized, so a form that does not recurse silently leaves one
        // unresolved — and the failure surfaces far away, as a symbol that
        // is not bound to anything.
        Expr::Numeric(items) => Expr::Numeric(items.into_iter().map(normalize).collect()),
        Expr::Imaginary(items) => Expr::Imaginary(items.into_iter().map(normalize).collect()),
        Expr::Meta(items) => Expr::Meta(items.into_iter().map(normalize).collect()),
        Expr::Supersede { topic, body } => Expr::Supersede {
            topic: Box::new(normalize(*topic)),
            body: Box::new(normalize(*body)),
        },
        Expr::Invariant { check, body } => Expr::Invariant {
            check: Box::new(normalize(*check)),
            body: Box::new(normalize(*body)),
        },
        leaf => leaf,
    }
}

fn expand_macro(body: &Expr, bindings: &BTreeMap<String, Expr>) -> Expr {
    let expanded = match body {
        Expr::Quote(template) => expand_quoted(template, bindings, 0),
        _ => substitute(body, bindings),
    };
    normalize(expanded)
}

/// The teacher's trace of a learned block: each prompt that fired while it ran, matched to the
/// first not-yet-matched module of the same name in the model graph's source order. Prompts that
/// match no module (expanded macros, nested programs) are left out.
fn node_answers(model: &crate::ModelGraph, fired: &[Firing]) -> Vec<crate::NodeAnswer> {
    let modules: Vec<(&str, &str)> = model
        .modules()
        .into_iter()
        .filter_map(|n| match n {
            crate::ModelNode::Module { id, name } => Some((id.as_str(), name.as_str())),
            _ => None,
        })
        .collect();
    let mut used = vec![false; modules.len()];
    let mut out = Vec::new();
    for firing in fired {
        let (Some(word), Some(answer)) = (prompt_word(&firing.agent), firing.answer.as_ref())
        else {
            continue;
        };
        if let Some(k) = (0..modules.len()).find(|&k| !used[k] && modules[k].1 == word) {
            used[k] = true;
            out.push(crate::NodeAnswer {
                node: modules[k].0.to_string(),
                name: word.to_string(),
                answer: answer.clone(),
            });
        }
    }
    out
}

/// The prompt text of a prompt firing (`"○ prompt WORD · abstraction N"`), or None.
fn prompt_word(agent: &str) -> Option<&str> {
    agent
        .strip_prefix("○ prompt ")?
        .rsplit_once(" · abstraction ")
        .map(|(word, _)| word)
}

/// One agent firing in the orchestration trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firing {
    /// Which quoted prompt fired.
    pub agent: String,
    /// The architected prompt it received.
    pub prompt: String,
    /// The answer, or None when the oracle declined.
    pub answer: Option<String>,
    /// Parenthesis depth at which this agent executes.
    pub abstraction: usize,
}

/// Direction in which an arrow routes a produced value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowDirection {
    /// `(-> producer consumer)`.
    Forward,
    /// `(<- consumer producer)`.
    Backflow,
}

/// A typed runtime problem discovered while orchestrating valid Rebis syntax.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeDiagnostic {
    /// A numeric plane could not be read as a quantity.
    ///
    /// Reported rather than answered with zero: a program that divided by
    /// nothing, or asked for the gematria of a name it never bound, asked a
    /// question with no answer, and inventing one is how a wrong number reaches
    /// a report.
    Quantity {
        /// What the reading objected to.
        message: String,
    },
    /// A `><` produced text that is not a Rebis program.
    ///
    /// Reported rather than skipped, and carrying what was written: a
    /// generator that produced nonsense and one that legitimately declined
    /// are different runs, and nothing downstream could tell them apart.
    GeneratedSyntax {
        /// What the parser objected to.
        message: String,
        /// The text the model wrote, so the failure can be read.
        source: String,
    },
    /// A call names no macro visible in its lexical group.
    UndefinedMacro {
        /// The unresolved name.
        name: String,
    },
    /// A macro received a different number of arguments than it declares.
    ArityMismatch {
        /// Macro name.
        name: String,
        /// Declared parameter count.
        expected: usize,
        /// Supplied argument count.
        actual: usize,
    },
    /// Recursive structural expansion exhausted the deterministic safety budget.
    ExpansionLimit {
        /// Macro being expanded when the limit was reached.
        name: String,
        /// Configured maximum number of expansions.
        limit: usize,
    },
    /// The host declined a model a run chose for itself.
    ///
    /// Only ever a computed selector. A written one is not asked about.
    ModelRefused {
        /// The name that was looked up, as written.
        name: String,
        /// The model it stood for, which the host will not run.
        selector: String,
    },
    /// The interpreter nested deeper than it can safely go.
    ///
    /// Distinct from [`RuntimeDiagnostic::ExpansionLimit`], which counts how
    /// much re-entry a run has done. This counts how deep it currently is, and
    /// it is the one that stops a self-applying program from ending the process
    /// instead of the run.
    NestingLimit {
        /// Configured maximum interpreter depth.
        limit: usize,
    },
    /// A `%` binary gate's answer held no `0` and no `1`.
    ///
    /// The answer was about something other than the question — a refusal, a
    /// restatement, or a word where a token was asked for.
    InvalidCondition {
        /// Returned text, or `None` when the condition declined to answer.
        value: Option<String>,
    },
    /// A `%` binary gate's answer held more than one `0`-or-`1` token.
    ///
    /// Distinct from [`RuntimeDiagnostic::InvalidCondition`], and a different
    /// authoring problem: the model did answer, but the answer carries two
    /// verdicts and picking one would be guessing. `"I found 0 issues, so the
    /// answer is 1"` is the shape. It usually means the condition prompt is
    /// inviting prose rather than a verdict.
    AmbiguousCondition {
        /// The returned text, which held several verdict tokens.
        value: String,
    },
    /// The host model adapter failed before producing a response.
    OracleFailure {
        /// Host-provided failure description.
        message: String,
    },
    /// No module source exists for an imported name.
    ModuleNotFound {
        /// Missing module.
        module: ModuleName,
    },
    /// The host failed while resolving module storage.
    ModuleLoadFailure {
        /// Requested module.
        module: ModuleName,
        /// Host-provided failure description.
        message: String,
    },
    /// A module did not parse or contained executable top-level forms.
    InvalidModule {
        /// Invalid module.
        module: ModuleName,
        /// Parse or structure diagnostic.
        message: String,
    },
    /// Nested imports formed a cycle.
    ImportCycle {
        /// Ordered cycle ending with the repeated module.
        modules: Vec<ModuleName>,
    },
    /// A program exceeded the bounded number of distinct module loads.
    ModuleLimit {
        /// Configured module limit.
        limit: usize,
    },
    /// A program attempted more model calls than its host budget permits.
    ModelCallLimit {
        /// Configured call limit.
        limit: usize,
    },
    /// A `(= name A …)` binding's value declined, so its name stands for
    /// nothing in the body.
    UnboundValue {
        /// The name bound to nothing.
        name: String,
    },
    /// A `(& port …)` input had no value available from the host inlet, so its
    /// body ran with the port unbound.
    InputUnavailable {
        /// The port that could not be received.
        port: String,
    },
    /// `operate` could not dispatch: its first operand was not a recognised
    /// operator name, or the remaining operands did not match that
    /// operator's arity.
    ///
    /// One variant covering several causes, the way `Quantity` and
    /// `GeneratedSyntax` do — `operate`'s failures are all "this was not a
    /// valid dispatch," and a reader wants the message, not which of several
    /// similarly-shaped checks produced it.
    InvalidOperate {
        /// What the dispatch objected to.
        message: String,
    },
    /// A program declared at least one `(_ f A B)` morphism signature
    /// (`src/category.rs`, `docs/CATEGORY.md`), and `typecheck` found a
    /// composition that does not honor it.
    ///
    /// Unlike every other diagnostic here, this one is reported *instead of*
    /// running the program, not alongside a partial run: a program that
    /// opted into declared types and then violated one is refused outright —
    /// nothing fires, nothing costs a call — the same "measure before you
    /// spend" discipline `RuntimeLimits` already gives budgets, extended to
    /// types. A program with no declarations is never affected: `typecheck`
    /// reports nothing for one, so this variant is never produced for it.
    TypeMismatch {
        /// What `typecheck` found wrong.
        message: String,
    },
    /// A macro declared `(_ f A B MAX)` answered with more than `MAX`
    /// characters (`src/category.rs`'s `Signature::max_chars`).
    ///
    /// Unlike [`Self::TypeMismatch`], this cannot be known before the call
    /// runs — nothing refuses in advance, and nothing else in the run is
    /// affected. The call's OWN answer becomes nothing rather than a
    /// silently truncated fragment: this module never guesses at what a
    /// caller did not ask for, and cutting a model's words at an arbitrary
    /// character is exactly that guess. A caller who wants a shorter answer
    /// instead of a declined one composes `std-bounded`
    /// (`std/assurance.rebis`) explicitly, in their own words.
    OverBudget {
        /// The declared macro whose answer was over budget.
        name: String,
        /// The declared ceiling.
        max_chars: usize,
        /// How long the actual answer was.
        actual_chars: usize,
    },
}

impl fmt::Display for RuntimeDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Quantity { message } => write!(formatter, "not a quantity: {message}"),
            Self::GeneratedSyntax { message, source } => {
                // The written text is quoted, and cut: a generator that ran
                // away should not fill a terminal with what it wrote.
                let head: String = source.chars().take(200).collect();
                let tail = if source.chars().count() > 200 { "…" } else { "" };
                write!(
                    formatter,
                    "`><` wrote something that is not a program: {message} — wrote {head:?}{tail}"
                )
            }
            Self::UndefinedMacro { name } => write!(formatter, "undefined macro `{name}`"),
            Self::ArityMismatch {
                name,
                expected,
                actual,
            } => write!(
                formatter,
                "macro `{name}` expected {expected} argument(s), received {actual}"
            ),
            Self::ExpansionLimit { name, limit } => write!(
                formatter,
                "macro expansion limit ({limit}) reached while expanding `{name}`"
            ),
            Self::ModelRefused { name, selector } => write!(
                formatter,
                "the host will not route to `{selector}`, which is what `{name}` stands for"
            ),
            Self::NestingLimit { limit } => write!(
                formatter,
                "nesting limit ({limit}) reached: a form re-entered itself deeper than the runtime can follow"
            ),
            Self::InvalidCondition { value: Some(value) } => write!(
                formatter,
                "binary gate found no `0` or `1` in {value:?}"
            ),
            Self::InvalidCondition { value: None } => {
                formatter.write_str("binary gate must return `0` or `1`, but returned no value")
            }
            Self::AmbiguousCondition { value } => write!(
                formatter,
                "binary gate found more than one `0` or `1` in {value:?}, so the answer decided nothing"
            ),
            Self::OracleFailure { message } => write!(formatter, "oracle failure: {message}"),
            Self::ModuleNotFound { module } => write!(formatter, "module `{module}` was not found"),
            Self::ModuleLoadFailure { module, message } => {
                write!(formatter, "could not load module `{module}`: {message}")
            }
            Self::InvalidModule { module, message } => {
                write!(formatter, "invalid module `{module}`: {message}")
            }
            Self::ImportCycle { modules } => write!(
                formatter,
                "module import cycle: {}",
                modules
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" -> ")
            ),
            Self::ModuleLimit { limit } => {
                write!(formatter, "module import limit ({limit}) reached")
            }
            Self::ModelCallLimit { limit } => {
                write!(formatter, "model call limit ({limit}) reached")
            }
            Self::InputUnavailable { port } => {
                write!(formatter, "no input available for port `{port}`")
            }
            Self::UnboundValue { name } => {
                write!(formatter, "`{name}` stands for nothing: its value declined")
            }
            Self::InvalidOperate { message } => write!(formatter, "invalid `operate`: {message}"),
            Self::TypeMismatch { message } => {
                write!(formatter, "refused to run: {message}")
            }
            Self::OverBudget {
                name,
                max_chars,
                actual_chars,
            } => write!(
                formatter,
                "`{name}` declined: its answer was {actual_chars} characters, over the \
                 declared {max_chars}-character budget (docs/CATEGORY.md)"
            ),
        }
    }
}

impl std::error::Error for RuntimeDiagnostic {}

/// An observable event emitted synchronously while a Rebis program executes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionEvent {
    /// A `,name` route resolved to a model.
    ///
    /// Emitted because the source no longer says which model ran a subtree —
    /// that is the whole point of a computed selector — so the trace has to.
    ModelRouted {
        /// The name that was looked up, as written.
        name: String,
        /// What it stood for.
        selector: String,
    },
    /// A `(* …)` buried evidence the record had held.
    ///
    /// Carries what it buried, because this is the one operation that makes
    /// evidence unreachable and one that did it quietly would be worse than
    /// not having it at all.
    Superseded {
        /// The subject the correction was about.
        topic: String,
        /// The raw text of every line buried, in record order.
        buried: Vec<String>,
    },
    /// An invariant refused an arrow, and the chain stopped there.
    InvariantBroken {
        /// The value flowing into the stage.
        before: String,
        /// What the stage answered.
        after: String,
    },
    /// A learned function `(' block)` was answered by the host from what it has
    /// learned; the block did not run.
    LearnRecalled {
        /// The function's identity (`lf-…`).
        function: String,
        /// The argument it was called with.
        input: Option<String>,
        /// What the host recalled.
        answer: String,
    },
    /// A learned function's block ran as its own teacher and the host was shown
    /// its argument and answer.
    LearnObserved {
        /// The function's identity (`lf-…`).
        function: String,
        /// The argument it was called with.
        input: Option<String>,
        /// What the block answered.
        answer: String,
    },
    /// A prompt is about to be handed to the host model.
    PromptStarted {
        /// Fully routed prompt, including any input value.
        prompt: String,
        /// Parenthesis abstraction depth.
        abstraction: usize,
    },
    /// A model call completed and was added to the firing trace.
    PromptFinished(Firing),
    /// An arrow routed the collected non-`nothing` results of one side.
    FlowRouted {
        /// Arrow direction.
        direction: FlowDirection,
        /// Exact value supplied to the consumer.
        value: String,
    },
    /// All ordinary square branches completed and mediation is starting.
    MediatorStarted {
        /// Number of branch programs mediated.
        branches: usize,
    },
    /// A lazy two-way square selected exactly one branch.
    BranchSelected {
        /// `true` selects the first branch; `false` selects the second.
        decision: bool,
    },
    /// A host-supplied mediator judged the square in the calculus's place.
    ///
    /// Emitted instead of [`ExecutionEvent::MediatorResolved`], never beside
    /// it: a square is judged once, and a trace that showed both would not say
    /// which one decided. No model fired either way.
    MediatorHosted {
        /// The mediator's symbols as written, joined by spaces.
        name: String,
        /// 1-based index of the winning accepted answer, in source order, or
        /// `None` where the host refused every branch.
        result: Option<usize>,
        /// What the host said about a refusal. Empty on a choice.
        why: String,
    },
    /// A pure-symbol mediator judged its branches deterministically — no
    /// model call. The branch whose answer best round-trips onto the
    /// mediator's tokens becomes the square's result.
    MediatorResolved {
        /// 1-based index of the winning accepted answer, in source order.
        result: usize,
        /// The winner's holonomy as a percentage `0..=100`: `0` is a
        /// perfect round-trip, `100` cannot round-trip at all.
        holonomy: u8,
    },
    /// A macro expanded successfully.
    MacroExpanded {
        /// Expanded macro name.
        name: String,
        /// Remaining expansion budget.
        remaining: usize,
    },
    /// A `^` form applied the pure orientation dual to its operand.
    SyntaxInverted,
    /// A `(= name A …)` binding ran its value and bound the answer.
    ValueBound {
        /// The name the answer was bound to.
        name: String,
        /// The answer, which the body may now mention as often as it likes.
        value: String,
    },
    /// A `(& port …)` input received a value from the host inlet and bound it.
    InputReceived {
        /// The port that was received.
        port: String,
        /// The value the host supplied.
        value: String,
        /// How many files came with it, in scope for the body.
        attachments: usize,
    },
    /// A definition-only module was resolved and added to lexical scope.
    ModuleLoaded {
        /// Imported module name.
        module: ModuleName,
        /// Number of macros made available, including re-exported imports.
        definitions: usize,
    },
    /// A typed runtime problem occurred.
    Diagnostic(RuntimeDiagnostic),
    /// A `(</> A)` closed its boundary.
    Closed {
        /// What it closed with, rendered, or `None` for a bare `(</>)` stop.
        answer: Option<String>,
    },
    /// A `(%? A B)` is about to run its attempt.
    ///
    /// Paired with exactly one [`ExecutionEvent::AttemptKept`] or
    /// [`ExecutionEvent::Rescued`], and nested the way the forms nest — so a
    /// host whose oracle keeps state (a planner, a transaction) can take a
    /// snapshot here and restore it when the attempt is rescued, making the
    /// failed attempt leave nothing behind.
    AttemptStarted,
    /// The attempt answered — or closed, or was refused by an invariant — and
    /// its answer stands; the repair did not run.
    AttemptKept,
    /// A `(%? A B)` caught its attempt's failure and ran the repair.
    ///
    /// The caught diagnostics leave the run's diagnostics — they were handled —
    /// and are carried here instead, so the trace still shows every one.
    Rescued {
        /// Each caught diagnostic, rendered, in the order it was raised.
        diagnostics: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;
    use std::cell::RefCell;

    struct Scripted {
        answers: RefCell<Vec<String>>,
        prompts: RefCell<Vec<String>>,
    }
    impl Oracle for Scripted {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.prompts.borrow_mut().push(prompt.to_string());
            let mut answers = self.answers.borrow_mut();
            (!answers.is_empty()).then(|| answers.remove(0))
        }
    }

    /// An oracle that counts every call, so a test can prove a form is free.
    struct Counting {
        answers: RefCell<Vec<String>>,
        prompts: RefCell<Vec<String>>,
        calls: std::cell::Cell<usize>,
    }
    impl Counting {
        fn new(answers: &[&str]) -> Counting {
            Counting {
                answers: RefCell::new(answers.iter().map(|a| (*a).to_string()).collect()),
                prompts: RefCell::new(Vec::new()),
                calls: std::cell::Cell::new(0),
            }
        }
    }
    impl Oracle for Counting {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.calls.set(self.calls.get() + 1);
            self.prompts.borrow_mut().push(prompt.to_string());
            let mut answers = self.answers.borrow_mut();
            (!answers.is_empty()).then(|| answers.remove(0))
        }
    }

    #[test]
    fn a_flashback_recalls_a_prior_answer_and_fires_nothing() {
        // One prompt runs; the flashback that follows asks the record, not the
        // model. This is the property that makes `?` sound: it adds no calls, so
        // every other form keeps "one occurrence is one execution".
        let oracle =
            Counting::new(&["The retry queue dropped messages after the third redelivery."]);
        let expr = parse(r#"("Why did the retry queue fail?" (? "retry queue"))"#).unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let out = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.calls.get(), 1, "the flashback fired a model");
        let recalled = out
            .firings
            .iter()
            .find(|firing| firing.agent.starts_with("? flashback"))
            .expect("the flashback appears in the trace");
        assert!(
            recalled
                .answer
                .as_deref()
                .is_some_and(|text| text.contains("redelivery")),
            "recalled {:?}",
            recalled.answer
        );
        assert!(recalled.prompt.is_empty(), "recall has no prompt");
    }

    #[test]
    fn a_flashback_never_grows_the_record() {
        // Recall that appended its own answer would feed on itself: each reading
        // would raise the topic's own co-occurrence weights and the next recall
        // would find its own echo ranked above the evidence.
        let oracle = Counting::new(&["the gate rejected the patch"]);
        let expr = parse(r#"("What did the gate say?" (? gate) (? gate) (? gate))"#).unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(record.len(), 1, "only the fired answer is evidence");
    }

    #[test]
    fn a_topic_the_record_never_saw_recalls_nothing() {
        let oracle = Counting::new(&[]);
        let expr = parse(r#"(? "a topic nobody mentioned")"#).unwrap();
        let mut record = Record::from_texts(&["unrelated evidence about deployment"]);
        let out = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.calls.get(), 0);
        assert_eq!(out.output, None, "an empty recall answers with nothing");
    }

    #[test]
    fn a_flashback_interpolates_its_memory_into_a_surrounding_prompt() {
        // `$` is pure text construction and so is recall, so a prompt can be
        // written around what the run already learned.
        let oracle = Counting::new(&["The parser mishandles nested quotes.", "second answer"]);
        let expr = parse(
            r#"("What is the bug?" ($ "Given what we found: " (? "parser quotes") " — propose a fix."))"#,
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts.len(), 2);
        assert!(
            prompts[1].contains("nested quotes") && prompts[1].contains("propose a fix"),
            "the second prompt carried no memory: {:?}",
            prompts[1]
        );
    }

    #[test]
    fn a_flashback_reaches_what_the_record_associates_with_its_topic() {
        // The topic is broadened one hop, so recall is associative and not a
        // substring search: `deadlock` was never written next to `queue`, but
        // both co-occur with `retry`, so asking about one reaches the other.
        let mut record = Record::from_texts(&[
            "the retry queue stalled",
            "retry caused a deadlock in the worker",
        ]);
        let oracle = Counting::new(&[]);
        let expr = parse("(? queue)").unwrap();
        let out = orchestrate(&expr, &mut record, &oracle);
        let text = out.output.expect("the record holds the topic");
        assert!(
            text.contains("stalled"),
            "direct evidence missing: {text:?}"
        );
        assert!(
            text.contains("deadlock"),
            "association not reached: {text:?}"
        );
        // The direct hit outranks the associated one.
        assert!(
            text.find("stalled") < text.find("deadlock"),
            "ranking is wrong: {text:?}"
        );
    }

    #[test]
    fn arrows_add_no_model_calls_of_their_own() {
        // An arrow is transport, not a judgement: it hands one stage's answer to the
        // next and fires nothing to decide anything about it. So a chain of three
        // prompts costs three calls, and inverting it costs the same three — the
        // property that lets every cost note in the standard library count only the
        // workings.
        //
        // Recovered from a test module that had been disabled behind `cfg(any())`
        // and so never compiled; the rest of that module tested bare atoms as
        // prompts, which the language stopped doing.
        for source in [
            r#"(-> "one" "two" "three")"#,
            r#"(<- "three" "two" "one")"#,
            r#"(^ (-> "one" "two" "three"))"#,
        ] {
            let oracle = Counting::new(&["first", "second", "third"]);
            let expr = parse(source).expect("the fixture parses");
            let mut record = Record::from_texts::<&str>(&[]);
            let out = orchestrate(&expr, &mut record, &oracle);
            assert_eq!(
                oracle.calls.get(),
                3,
                "{source} fired {} times for three prompts",
                oracle.calls.get()
            );
            assert!(
                out.firings
                    .iter()
                    .all(|firing| !firing.agent.contains("judge")),
                "{source}: an arrow authored a judgement"
            );
        }
    }

    #[test]
    fn square_runs_branches_then_its_embedded_mediator() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["inspection".into(), "trace".into(), "final".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("([\"Combine the reports\"] \"Inspect the code\" \"Trace the failure\")")
            .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let out = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts[0], "Inspect the code");
        assert_eq!(prompts[1], "Trace the failure");
        assert!(prompts[2].starts_with("Combine the reports\n\nINPUT:\n"));
        assert!(prompts[2].contains("RESULT 1:\ninspection"));
        assert!(prompts[2].contains("RESULT 2:\ntrace"));
        assert_eq!(out.firings.len(), 3);
    }

    #[test]
    fn arrows_route_actual_answers_in_their_written_direction() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["found the cause".into(), "wrote the patch".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(-> \"Find the cause\" \"Write the patch\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts[0], "Find the cause");
        assert_eq!(prompts[1], "Write the patch\n\nINPUT:\nfound the cause");
    }

    #[test]
    fn named_functions_substitute_prompt_arguments_structurally() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["analysis".into(), "report".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse(
            "((~ inspect (target) (-> target \"Write report\")) (inspect \"Inspect parser\"))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts[0], "Inspect parser");
        assert!(prompts[1].starts_with("Write report\n\nINPUT:\n"));
    }

    #[test]
    fn functions_can_receive_named_functions_as_arguments() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["inspection".into(), "report".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse(
            "((~ apply (worker target) (worker target)) \
              (~ inspect (target) (-> target \"Write report\")) \
              (apply inspect \"Inspect parser\"))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts[0], "Inspect parser");
        assert_eq!(prompts[1], "Write report\n\nINPUT:\ninspection");
    }

    #[test]
    fn quoted_macro_templates_splice_unquoted_arguments() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["first".into(), "second".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr =
            parse("((~ twice (work) '(-> ,work ,work)) (twice \"Improve this code\"))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(
            oracle.prompts.borrow().as_slice(),
            ["Improve this code", "Improve this code\n\nINPUT:\nfirst"]
        );
    }

    #[test]
    fn unquote_can_generate_a_call_head() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse(
            "((~ apply (worker value) '(,worker ,value)) \
              (~ inspect (value) ',value) \
              (apply inspect \"Inspect parser\"))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.prompts.borrow().as_slice(), ["Inspect parser"]);
    }

    #[test]
    fn function_definitions_do_not_leak_out_of_their_group() {
        let oracle = Scripted {
            answers: RefCell::new(Vec::new()),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(((~ hidden (x) x)) (hidden \"must not fire\"))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert!(oracle.prompts.borrow().is_empty());
    }

    #[test]
    fn percent_conditional_is_lazy() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["1".into(), "selected".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse(
            "((~ choose () \"Return exactly 0 or 1\") \
              (% (choose) \"one branch\" \"zero branch\"))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(
            oracle.prompts.borrow().as_slice(),
            ["Return exactly 0 or 1", "one branch"]
        );
    }

    #[test]
    fn macros_can_express_a_runtime_loop_by_self_calling() {
        let oracle = Scripted {
            answers: RefCell::new(vec![
                "original".into(),
                "0".into(),
                "original".into(),
                "improved".into(),
                "1".into(),
                "original".into(),
                "improved".into(),
            ]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse(
            "((~ step (value) (-> value \"Improve once\")) \
              (~ done (value) (-> value \"Return exactly 0 or 1\")) \
              (~ loop (value work stop) \
                (% (stop value) value (loop (work value) work stop))) \
              (loop \"original program\" step done))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(
            prompts
                .iter()
                .filter(|prompt| prompt.starts_with("Return exactly 0 or 1"))
                .count(),
            2
        );
        assert_eq!(
            prompts
                .iter()
                .filter(|prompt| prompt.starts_with("Improve once"))
                .count(),
            2
        );
    }

    #[test]
    fn composition_assembles_operand_text_into_one_prompt() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // A macro parameter woven into a `$` composition contributes its bound
        // text, not a separate model call: the whole square fires once.
        let expr = parse(
            "((~ case (self rival) ($ \"the case that \" self \" beats \" rival)) \
              (case \"Jay-Z\" \"Kanye\"))",
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(
            oracle.prompts.borrow().as_slice(),
            ["the case that Jay-Z beats Kanye"]
        );
    }

    #[test]
    fn composition_interpolates_a_macros_text_without_firing_it() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // `$` never executes an operand: `(color)` is expanded to its text and
        // woven in, it does NOT fire. Only the one assembled string reaches the
        // model — the whole point of `$` being interpolation, not execution.
        let expr = parse("((~ color () \"blue\") ($ \"the color is \" (color)))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.prompts.borrow().as_slice(), ["the color is blue"]);
    }

    #[test]
    fn nested_composition_assembles_without_extra_calls() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("($ \"a\" ($ \"b\" \"c\"))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.prompts.borrow().as_slice(), ["abc"]);
    }

    #[test]
    fn a_program_operand_in_composition_contributes_nothing_and_does_not_run() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // `$` is a string constructor: an operand that is a program (here an
        // arrow) is not a string, so it contributes nothing and — crucially —
        // is never executed. No error, no stray firing; the arrow's inner
        // prompts do not run. A computed value reaches a prompt through `->`.
        let expr = parse("($ \"answer: \" (-> \"think\" \"conclude\"))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        // Only the assembled string fires; "think"/"conclude" never run.
        assert_eq!(oracle.prompts.borrow().as_slice(), ["answer: "]);
    }

    #[test]
    fn a_quoted_program_is_a_running_template() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["first".into(), "second".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // `'` is unchanged: a quoted program is a macro template that expands
        // and runs when the macro is called in execution position, so both
        // prompts fire.
        let expr = parse("((~ twice (work) '(-> ,work ,work)) (twice \"Improve this\"))").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts[0], "Improve this");
        assert_eq!(prompts[1], "Improve this\n\nINPUT:\nfirst");
    }

    #[test]
    fn orchestration_exposes_the_structurally_returned_answer() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["source".into(), "forward result".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(-> \"source\" \"consumer\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(result.output.as_deref(), Some("forward result"));
    }

    #[test]
    fn mediator_answer_is_the_square_output() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["left".into(), "right".into(), "synthesis".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("([\"combine\"] \"left\" \"right\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(result.output.as_deref(), Some("synthesis"));
    }

    #[test]
    fn a_generative_mediator_runs_what_it_writes() {
        // `[(>< …)]`: the mediator's own firing is not the square's answer —
        // its answer is Rebis, which then RUNS, and that run's answer is
        // what the square returns. Four calls, in order: the two branches,
        // the mediator's generation call, and the generated program's own
        // firing.
        let oracle = Scripted {
            answers: RefCell::new(vec![
                "left".into(),
                "right".into(),
                "\"restate the winner\"".into(),
                "right, unanimously".into(),
            ]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("([(>< \"decide and write a program\")] \"left\" \"right\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(result.output.as_deref(), Some("right, unanimously"));
        let prompts = oracle.prompts.borrow();
        assert_eq!(prompts.len(), 4);
        // The branch results reached the mediator's own generation call as
        // its INPUT, the same way any other mediator sees them.
        assert!(prompts[2].contains("RESULT 1:\nleft"));
        assert!(prompts[2].contains("RESULT 2:\nright"));
        // The generated program's own firing still carries the branch
        // reports as its input — the continuation runs IN the mediator's
        // context, not detached from what it was asked to decide about.
        assert_eq!(
            prompts[3],
            "restate the winner\n\nINPUT:\nRESULT 1:\nleft\n\nRESULT 2:\nright"
        );
    }

    #[test]
    fn a_generative_mediator_that_writes_nonsense_diagnoses_rather_than_answers() {
        // Same contract as a top-level `><`: a generator that wrote something
        // unparseable is a diagnostic, never a silent empty answer — a
        // mediator that declined and one that malfunctioned must not read
        // the same to a caller.
        let oracle = Scripted {
            answers: RefCell::new(vec![
                "left".into(),
                "right".into(),
                "not rebis at all {{{".into(),
            ]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("([(>< \"decide and write a program\")] \"left\" \"right\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert!(result.output.is_none());
        assert!(!result.diagnostics.is_empty());
    }

    #[test]
    fn a_leading_minimal_marker_selects_the_scoped_context() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< :minimal \"write something\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(result.output.as_deref(), Some("done"));
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].starts_with(META_AUTHORING_CONTEXT_MINIMAL));
        assert!(!prompts[0].contains("Self-healing"));
        // The marker chooses the context; it is not itself part of the
        // interpolated request text.
        assert!(!prompts[0].contains(":minimal"));
        assert!(prompts[0].contains("write something"));
    }

    #[test]
    fn an_explicit_full_marker_keeps_the_full_context() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< :full \"write something\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].starts_with(META_AUTHORING_CONTEXT));
        assert!(!prompts[0].contains(":full"));
    }

    #[test]
    fn no_marker_at_all_keeps_the_full_context_exactly_as_before() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< \"write something\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].starts_with(META_AUTHORING_CONTEXT));
        assert!(prompts[0].contains("Self-healing"));
    }

    #[test]
    fn a_bare_symbol_that_is_not_a_recognised_marker_is_ordinary_content() {
        // `:minimal` and `:full` are the only two names taken from the
        // request; anything else a program writes as its first operand is
        // interpolated exactly as it always was.
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< something-else \"write it\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].starts_with(META_AUTHORING_CONTEXT));
        assert!(prompts[0].contains("something-else"));
    }

    #[test]
    fn a_quoted_list_of_form_names_assembles_only_those_forms() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< '(\"->\" \"%\") \"write a plan\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(result.output.as_deref(), Some("done"));
        let prompts = oracle.prompts.borrow();
        // Named forms are present, worded exactly as `FORM_KNOWLEDGE` states.
        assert!(prompts[0].contains("(-> a b)"));
        assert!(prompts[0].contains("(% c yes no)"));
        // Unnamed forms are absent, including ones close in spelling.
        assert!(!prompts[0].contains("(<- a b)"));
        assert!(!prompts[0].contains("($ a b"));
        assert!(!prompts[0].contains("Self-healing"));
        // The list itself is not interpolated into the request text.
        assert!(!prompts[0].contains("\"->\""));
        assert!(prompts[0].contains("write a plan"));
    }

    #[test]
    fn a_quoted_list_headed_by_an_operator_glyph_is_a_template_not_a_name_list() {
        // `'(-> <- ~ [])` cannot spell the knowledge-graph list unquoted:
        // `parse_group` claims `->` as heading a real quoted arrow template
        // — `'(-> a b)` is how nearly every macro body in the standard
        // library is built — before `items_until`'s bare-glyph reading is
        // ever considered, and every name this list could possibly want to
        // name is also one of these operators, so the collision is not an
        // edge case here, it is every case. `quoted_form_names` therefore
        // only ever matches `Expr::Prompt` items; a list headed by a bare
        // operator glyph parses to something else entirely, and `><`
        // degrades to the full, unscoped authoring context exactly as it
        // would for any other unrecognised first operand.
        let expr = parse("'(-> <- ~ [])").unwrap();
        let Expr::Quote(inner) = &expr else {
            panic!("expected a quote")
        };
        assert!(
            matches!(inner.as_ref(), Expr::Forward(..)),
            "expected a quoted arrow template, got {inner:?}"
        );
        assert_eq!(quoted_form_names(&expr), None);

        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< '(-> <- ~ []) \"write a plan\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        // The full authoring context, not the four-form scoped one — this is
        // the same fallback an unrecognised first operand always gets.
        assert!(prompts[0].contains("Self-healing"));
    }

    #[test]
    fn a_quoted_single_form_name_is_the_one_item_list() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< '(\"?\") \"recall it\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].contains("(? topic)"));
        assert!(!prompts[0].contains("(-> a b)"));
    }

    #[test]
    fn an_unrecognised_name_in_the_list_is_skipped_not_refused() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< '(\"->\" \"not-a-form\") \"write a plan\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let result = orchestrate(&expr, &mut record, &oracle);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let prompts = oracle.prompts.borrow();
        assert!(prompts[0].contains("(-> a b)"));
    }

    #[test]
    fn generates_source_recognises_a_graph_context_as_well_as_the_presets() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["\"finish\"".into(), "done".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        let expr = parse("(>< '(\"->\") \"write it\")").unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let _ = orchestrate(&expr, &mut record, &oracle);
        let prompts = oracle.prompts.borrow();
        assert!(generates_source(&prompts[0]));
    }

    struct MapInlet(std::collections::BTreeMap<String, String>);
    impl Inlet for MapInlet {
        // The bare ask answers with whatever is filed under the label, so a
        // fixture can still script several distinct obtains by naming them
        // with `=`.
        fn ask(&self, label: Option<&str>) -> Option<Received> {
            self.0.get(label.unwrap_or_default()).map(|text| Received {
                text: text.clone(),
                attachments: Vec::new(),
            })
        }
        fn load(&self, source: &str) -> Option<Received> {
            self.0.get(source).map(|text| Received {
                text: text.clone(),
                attachments: Vec::new(),
            })
        }
    }

    fn run_with_inlet(src: &str, oracle: &Scripted, ports: &[(&str, &str)]) -> Orchestration {
        let inlet = MapInlet(
            ports
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        );
        let expr = parse(src).unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        orchestrate_with_inlet(
            &expr,
            &mut record,
            oracle,
            &NoModules,
            &inlet,
            RuntimeLimits::standard(),
            &mut |_| {},
        )
    }

    #[test]
    fn input_port_round_trips_through_the_formatter() {
        for source in [
            "(&)",
            "(&: \"./spec.md\")",
            "(= brief (&) (-> brief \"lorem\"))",
            "(+ (&: \"./CONTEXT.md\") (\"one\" \"two\"))",
            "(&: ($ dir \"/spec.md\"))",
        ] {
            let expr = parse(source).unwrap();
            assert_eq!(crate::syntax::format(&expr), source, "{source}");
        }
    }

    #[test]
    fn a_received_input_flows_into_a_prompt_as_its_input() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["written".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // The obtained value flows straight into the arrow. Obtaining fires no
        // model, so only "lorem" reaches the oracle, with the value as its
        // INPUT section.
        let _ = run_with_inlet("(-> (&) \"lorem\")", &oracle, &[("", "from another agent")]);
        // The port value flows exactly like any other arrow result — raw,
        // because `&` reuses the arrow transport rather than inventing its
        // own.
        assert_eq!(
            oracle.prompts.borrow().as_slice(),
            ["lorem\n\nINPUT:\nfrom another agent"]
        );
    }

    #[test]
    fn an_unwired_port_diagnoses_but_still_runs_the_body() {
        let oracle = Scripted {
            answers: RefCell::new(vec!["written".into()]),
            prompts: RefCell::new(Vec::new()),
        };
        // Nothing to obtain: the run reports it and the rest still executes.
        // The absent value survives the hop as `None`, not an empty string,
        // so the arrow routes no `INPUT:` section at all.
        let out = run_with_inlet("(-> (&) \"lorem\")", &oracle, &[]);
        assert!(out
            .diagnostics
            .iter()
            .any(|d| matches!(d, RuntimeDiagnostic::InputUnavailable { .. })));
        assert_eq!(oracle.prompts.borrow().as_slice(), ["lorem"]);
    }

    #[test]
    fn a_bare_received_port_is_the_programs_output() {
        let oracle = Scripted {
            answers: RefCell::new(Vec::new()),
            prompts: RefCell::new(Vec::new()),
        };
        // `&` is an expression: it obtains a value and IS that value. No name,
        // no body, no model call.
        let out = run_with_inlet("(&)", &oracle, &[("", "the value")]);
        assert_eq!(out.output.as_deref(), Some("the value"));
        assert!(oracle.prompts.borrow().is_empty(), "no model should fire");
    }
}

/// The result of running a program through the agent system: the final
/// concept plus the complete firing trace.
#[derive(Debug)]
pub struct Orchestration {
    /// What the program evaluated to after all agents ran.
    pub concept: Concept,
    /// The textual value returned by the program's structural output path.
    pub output: Option<String>,
    /// The original typed result, before rendering at the host boundary.
    pub value: Option<Value>,
    /// Every model call, in execution order.
    pub firings: Vec<Firing>,
    /// Every typed execution transition, in the order it occurred.
    pub events: Vec<ExecutionEvent>,
    /// Runtime problems that prevented part of the program from executing.
    pub diagnostics: Vec<RuntimeDiagnostic>,
    /// Every answer a `(! A)` dream marked to outlive this run, in the order
    /// the dreams finished.
    ///
    /// The language decides WHAT is worth keeping; the host decides what
    /// keeping means. A host with no durable memory ignores this and the
    /// program still means the same thing — which is the only way a language
    /// can have a memory operator without also having a filesystem.
    pub kept: Vec<String>,
}

struct NodeResult {
    concept: Concept,
    /// What this node answered, or `None` where it refused.
    ///
    /// A [`Value`] rather than a `String` since the syntax kind exists: `'` and
    /// `<>` have always produced syntax and the runtime used to discard it.
    /// Every arm that only ever produces text uses [`NodeResult::spoke`], so the
    /// text path reads exactly as it did.
    output: Option<Value>,
}

impl NodeResult {
    /// A node that answered with text.
    fn spoke(concept: Concept, text: impl Into<String>) -> NodeResult {
        NodeResult {
            concept,
            output: Some(Value::text(text)),
        }
    }

    /// The answer as text, borrowed where it already is text.
    ///
    /// Syntax renders through the one formatter, so a caller comparing against
    /// a literal sees what the page shows.
    fn text(&self) -> Option<String> {
        self.output.as_ref().map(Value::render)
    }
}

fn silent(concept: Concept) -> NodeResult {
    NodeResult {
        concept,
        output: None,
    }
}

/// Orchestration budgets, shared across every engine of one run. Atomics so
/// square branches evaluating concurrently draw from the same allowances.
struct Budgets {
    expansions: AtomicUsize,
    modules: AtomicUsize,
    model_calls: AtomicUsize,
    model_limit_reported: AtomicBool,
}

impl Budgets {
    fn new(limits: RuntimeLimits) -> Self {
        Self {
            expansions: AtomicUsize::new(limits.macro_expansions),
            modules: AtomicUsize::new(limits.module_imports),
            model_calls: AtomicUsize::new(limits.model_calls),
            model_limit_reported: AtomicBool::new(false),
        }
    }
}

/// Claim one unit from a budget. Returns the new remaining count, or `None`
/// when the budget is exhausted.
fn claim(budget: &AtomicUsize) -> Option<usize> {
    budget
        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
        .ok()
        .map(|previous| previous - 1)
}

/// The oracle seam, split by thread-shareability. Sequential entry points
/// accept any [`Oracle`]; concurrent branch evaluation additionally requires
/// `Sync`, so the capability is carried in the reference itself.
#[derive(Clone, Copy)]
enum OracleRef<'a> {
    Sequential(&'a dyn Oracle),
    Shareable(&'a (dyn Oracle + Sync)),
}

impl<'a> OracleRef<'a> {
    fn as_dyn(self) -> &'a dyn Oracle {
        match self {
            Self::Sequential(oracle) => oracle,
            Self::Shareable(oracle) => oracle,
        }
    }
}

/// The module-resolver seam, split the same way as [`OracleRef`].
#[derive(Clone, Copy)]
enum ResolverRef<'a> {
    Sequential(&'a dyn ModuleResolver),
    Shareable(&'a (dyn ModuleResolver + Sync)),
}

impl<'a> ResolverRef<'a> {
    fn as_dyn(self) -> &'a dyn ModuleResolver {
        match self {
            Self::Sequential(modules) => modules,
            Self::Shareable(modules) => modules,
        }
    }
}

/// The input seam, split by thread-shareability like [`OracleRef`].
#[derive(Clone, Copy)]
enum InletRef<'a> {
    Sequential(&'a dyn Inlet),
    Shareable(&'a (dyn Inlet + Sync)),
}

impl<'a> InletRef<'a> {
    fn as_dyn(self) -> &'a dyn Inlet {
        match self {
            Self::Sequential(inlet) => inlet,
            Self::Shareable(inlet) => inlet,
        }
    }

    fn shareable(self) -> Option<&'a (dyn Inlet + Sync)> {
        match self {
            Self::Sequential(_) => None,
            Self::Shareable(inlet) => Some(inlet),
        }
    }
}

/// Whether a mediator is **pure symbols** — `Symbol` and `Compose` nodes
/// only, with at least one symbol. Quoted prompts describe work; symbols
/// describe structure — so a mediator of pure symbols asks for no work and
/// judges its branches deterministically instead of firing a model.
fn pure_symbols(expr: &Expr) -> bool {
    fn walk(expr: &Expr, symbols: &mut usize) -> bool {
        match expr {
            Expr::Symbol(_) => {
                *symbols += 1;
                true
            }
            Expr::Program(items) | Expr::Compose(items) => {
                items.iter().all(|item| walk(item, symbols))
            }
            Expr::Invert(inner) | Expr::Model { body: inner, .. } => walk(inner, symbols),
            _ => false,
        }
    }
    let mut symbols = 0;
    walk(expr, &mut symbols) && symbols > 0
}

/// The judged task of a pure-symbol mediator: its symbols, joined as text so
/// the calculus's tokenizer defines the wanted terms.
fn symbol_text(expr: &Expr) -> String {
    fn collect(expr: &Expr, out: &mut Vec<String>) {
        match expr {
            Expr::Symbol(word) => out.push(word.clone()),
            Expr::Program(items) | Expr::Compose(items) => {
                for item in items {
                    collect(item, out);
                }
            }
            Expr::Invert(inner) | Expr::Model { body: inner, .. } => collect(inner, out),
            _ => {}
        }
    }
    let mut words = Vec::new();
    collect(expr, &mut words);
    words.join(" ")
}

/// Everything one branch thread produced, merged back in source order.
struct BranchOutcome {
    evidence: Vec<String>,
    context: Vec<std::sync::Arc<crate::ContextEntry>>,
    trace: Vec<Firing>,
    events: Vec<ExecutionEvent>,
    diagnostics: Vec<RuntimeDiagnostic>,
    kept: Vec<String>,
    /// Marks a branch made inside an imaginary space, already committed.
    imagined: Vec<String>,
    module_cache: Compiled,
    /// A close the branch made that no space inside it caught.
    // Outer: whether a close happened. Inner: what it closed with — a bare
    // `(</>)` closes with nothing, which is not the same as not closing.
    #[allow(clippy::option_option)]
    closing: Option<Option<Value>>,
}

struct Engine<'a> {
    flow_value: Option<Value>,
    context_visits: usize,
    record: &'a mut Record,
    oracle: OracleRef<'a>,
    modules: ResolverRef<'a>,
    inlet: InletRef<'a>,
    scope: ExecutionScope,
    /// Postfix model selector inherited by the current subtree. `None` asks
    /// the host to use its default model.
    model: Option<ModelSelector>,
    /// Thought modality inherited by the current subtree — `<->` and `>-<`.
    /// `Unsaid` leaves it to the host, exactly as before either wrapper existed.
    thinking: crate::eval::Thinking,
    /// Effort inherited by the current subtree — `(: level …)`. `None` leaves
    /// it to the host.
    ///
    /// Beside `thinking` rather than inside it, because the two are orthogonal:
    /// one says WHERE the reasoning goes and the other HOW MUCH of it to ask
    /// for, and `(: max (<-> A))` needs both to survive the inner wrapper.
    effort: Option<Effort>,
    /// Prompt position local to `scope`, stable across branch scheduling.
    next_prompt: usize,
    /// Square occurrence local to `scope`, used to derive child scopes.
    next_square: usize,
    /// Port names bound by an enclosing `(& port …)` to their received values.
    ///
    /// [`Value`], not `String`, so a name can stand for syntax as readily as for
    /// text — which is what `(= p '(…) …)` needs and what the runtime used to
    /// make impossible.
    ports: BTreeMap<String, Value>,
    /// How many interpreter frames are currently on the Rust stack.
    ///
    /// Shared by every recursive path — [`Engine::run_node`], the numeric
    /// evaluator, and interpolation. Guarding only one of the three left the
    /// other two able to overflow, which is how this was found.
    nesting: usize,
    /// The configured ceiling for `nesting`. See [`MAX_NESTING`].
    nesting_limit: usize,
    /// Framings from the enclosing `(+ …)` forms, outermost first.
    context: Vec<String>,
    /// The numeric plane's half of the same thing: shifts from enclosing `(+ …)`
    /// forms, outermost first.
    ///
    /// Kept apart from `context` rather than sharing it because the two planes
    /// never nest inside one framing — a `+` is read as one or the other by the
    /// plane it is written in — and a single stack would have to carry a value
    /// it could not use half the time.
    shifts: Vec<Number>,
    /// The program itself — the root syntax `@` resolves to.
    ///
    /// Every program knows itself. This is the sight half of what Kaos calls
    /// the God Agent, brought into the language and made ordinary: not a form
    /// to invoke and not a scope to enter, one operator any program may write.
    ///
    /// The SYNTAX, not a rendering of it. Rebis is homoiconic, so a program is
    /// a value like any other and `<>` needs no special rule: interpolated it
    /// contributes its text, executed it runs, quoted it is syntax to splice.
    /// Holding the text instead would have made the first of those work and
    /// quietly broken the other two.
    ///
    /// Resolved here rather than at parse time because a tree containing
    /// itself is not a tree.
    root: &'a Expr,
    /// Every `(_ f A B)` (or `(_ f A B MAX)`) declared anywhere in the
    /// program, for enforcing [`crate::category::Signature::max_chars`] at
    /// the point a declared macro's own call resolves to an answer — see
    /// [`Engine::run_node`]'s use of this. `typecheck` (run once, before
    /// `Engine` is even constructed) already checked composition; this is
    /// the one thing about a declaration that cannot be known until an
    /// answer exists.
    signatures: &'a BTreeMap<String, crate::category::Signature>,
    categorical_aliases: &'a crate::category::Aliases,
    /// Set when an invariant has refused an edge, and cleared when the scope
    /// that declared it closes.
    ///
    /// A returned value is not enough to stop a chain. `(-> a b c)` is
    /// left-associative, and the outer arrow rebuilds what it routes from the
    /// TRACE rather than from its producer's value — so a refused inner arrow
    /// still fed the stage after it. Nothing short of a flag reaches that.
    broken: bool,
    /// Set when a `(</> A)` has closed, holding what it closed with, and taken
    /// by the boundary it closes: the innermost imaginary space, or the run.
    ///
    /// A flag for the same reason `broken` is one: a close has to stop every
    /// form between it and its boundary, and the forms that would run next are
    /// scattered over the Rust stack rather than lined up in one loop.
    ///
    /// Two levels on purpose: whether a close happened, and what it closed
    /// with — a bare `(</>)` closes with nothing, which is not not closing.
    #[allow(clippy::option_option)]
    closing: Option<Option<Value>>,
    /// The invariants holding over the form being run, outermost first.
    ///
    /// Emptied while a check itself runs: an invariant that applied inside its
    /// own check would check the edges of the check, and so on without end.
    invariants: Vec<Expr>,
    /// How many imaginary boundaries enclose the form being run.
    ///
    /// Zero is the real plane. Anything else means a dream marks the plane
    /// rather than the run — the only thing this depth decides.
    imaginary: usize,
    /// What dreams made inside imaginary spaces have kept, run-wide.
    ///
    /// The plane's own durable memory, and the reason a space can explore
    /// without either polluting the record or forgetting what it already
    /// tried. Every space reads it on the way in; a space's marks join it on
    /// the way out. It never reaches the record, and it is never `kept`.
    imagined: Vec<String>,
    /// Marks made inside the space currently open, not yet committed.
    ///
    /// Staged rather than committed immediately so a mark cannot be read back
    /// by the space that made it — it is already in that space's working
    /// record as an ordinary answer, and injecting it again would double it.
    staged: Vec<String>,
    /// The name a value being obtained will be bound to, when `=` is running
    /// its value — so a host that must ask a person can say what it is asking
    /// for without the language needing port names to carry it.
    awaiting: Option<String>,
    /// Files supplied by an obtained value, in scope where it is.
    ///
    /// A stack rather than a map: what a prompt can see is decided by which
    /// boundaries it is written inside, not by which name it mentions — so
    /// scope is the whole addressing scheme and a port name is not needed to
    /// look one up.
    attached: Vec<Attachment>,
    observer: &'a mut dyn FnMut(&ExecutionEvent),
    trace: Vec<Firing>,
    events: Vec<ExecutionEvent>,
    diagnostics: Vec<RuntimeDiagnostic>,
    /// Answers marked by `(! A)` to outlive the run.
    kept: Vec<String>,
    budgets: &'a Budgets,
    expansion_limit: usize,
    module_limit: usize,
    model_call_limit: usize,
    max_concurrency: usize,
    module_cache: Compiled,
    module_stack: Vec<ModuleName>,
    /// The live image this run belongs to, if any: where a name the program
    /// neither defines nor imports is looked up, at the moment of the call.
    image: Option<&'a crate::image::Image>,
    /// Module sources this run compiled, handed back to its image.
    compiled_sources: BTreeMap<ModuleName, String>,
}

impl Engine<'_> {
    fn emit(&mut self, event: ExecutionEvent) {
        (self.observer)(&event);
        self.events.push(event);
    }

    fn diagnose(&mut self, diagnostic: RuntimeDiagnostic) {
        // Once a close is unwinding, a form that finds its operand silent is
        // not a problem: it is being skipped. Reporting it would blame the
        // close's own mechanism on the program.
        if self.closing.is_some() {
            return;
        }
        self.record
            .context_mut()
            .append(crate::ContextOrigin::Diagnostic, &diagnostic.to_string());
        self.emit(ExecutionEvent::Diagnostic(diagnostic.clone()));
        self.diagnostics.push(diagnostic);
    }

    fn answers_since(&self, start: usize) -> String {
        self.trace[start..]
            .iter()
            .filter_map(|firing| firing.answer.as_deref())
            .filter(|answer| !answer.trim().eq_ignore_ascii_case("nothing"))
            .enumerate()
            .map(|(i, answer)| format!("RESULT {}:\n{}", i + 1, answer))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn scout(&mut self, word: &str, abstraction: usize, input: Option<&str>) -> Option<String> {
        if claim(&self.budgets.model_calls).is_none() {
            if !self
                .budgets
                .model_limit_reported
                .swap(true, Ordering::SeqCst)
            {
                self.diagnose(RuntimeDiagnostic::ModelCallLimit {
                    limit: self.model_call_limit,
                });
            }
            return None;
        }
        let prompt = input.map_or_else(
            || word.to_string(),
            |value| format!("{word}\n\nINPUT:\n{value}"),
        );
        // Framing goes in FRONT of everything: the context a program set with
        // `+`, then the prompt's own text, then the material an arrow
        // delivered. That is the order a reader takes it in, and it is the one
        // place the runtime puts anything ahead of the program's own words —
        // and even here the words are the program's, never the runtime's.
        let prompt = if self.context.is_empty() {
            prompt
        } else {
            format!("{}\n\n{prompt}", self.context.join("\n\n"))
        };
        self.record
            .context_mut()
            .append(crate::ContextOrigin::Prompt, &prompt);
        self.emit(ExecutionEvent::PromptStarted {
            prompt: prompt.clone(),
            abstraction,
        });
        let call = self.next_prompt;
        self.next_prompt += 1;
        let answer = match self.oracle.as_dyn().try_fire_call(crate::OracleCall {
            prompt: &prompt,
            input: input.map(|value| (prompt.len() - value.len(), prompt.len())),
            attached: &self.attached,
            model: self.model.as_ref().map(ModelSelector::as_str),
            thinking: self.thinking,
            effort: self.effort,
            scope: &self.scope,
            call,
        }) {
            Ok(answer) => answer,
            Err(message) => {
                self.diagnose(RuntimeDiagnostic::OracleFailure { message });
                None
            }
        };
        if let Some(text) = &answer {
            if text.trim().eq_ignore_ascii_case("nothing") {
                self.record
                    .context_mut()
                    .append(crate::ContextOrigin::Refusal, text);
            } else {
                self.record.append_evidence(text);
                let origin = if self.imaginary == 0 {
                    crate::ContextOrigin::Output
                } else {
                    crate::ContextOrigin::ImaginedOutput
                };
                self.record.context_mut().append(origin, text);
            }
        }
        let firing = Firing {
            agent: format!("○ prompt {word} · abstraction {abstraction}"),
            prompt,
            answer: answer.clone(),
            abstraction,
        };
        self.emit(ExecutionEvent::PromptFinished(firing.clone()));
        self.trace.push(firing);
        answer.filter(|text| !text.trim().eq_ignore_ascii_case("nothing"))
    }

    fn resolve_module(&mut self, module: &ModuleName) -> Result<Functions, RuntimeDiagnostic> {
        let fingerprint = self.modules.as_dyn().fingerprint(module);
        if let Some(cached) = self.module_cache.get(module) {
            if cached.current(fingerprint, self.modules.as_dyn()) {
                return Ok(cached.functions.clone());
            }
        }
        self.module_cache.remove(module);
        if let Some(start) = self
            .module_stack
            .iter()
            .position(|candidate| candidate == module)
        {
            let mut modules = self.module_stack[start..].to_vec();
            modules.push(module.clone());
            return Err(RuntimeDiagnostic::ImportCycle { modules });
        }
        if claim(&self.budgets.modules).is_none() {
            return Err(RuntimeDiagnostic::ModuleLimit {
                limit: self.module_limit,
            });
        }
        self.module_stack.push(module.clone());
        let result = self.compile_module(module, fingerprint);
        self.module_stack.pop();
        result.map(|compiled| {
            let functions = compiled.functions.clone();
            self.module_cache.insert(module.clone(), Arc::new(compiled));
            functions
        })
    }

    fn compile_module(
        &mut self,
        module: &ModuleName,
        fingerprint: u64,
    ) -> Result<CompiledModule, RuntimeDiagnostic> {
        let source = self
            .modules
            .as_dyn()
            .resolve(module)
            .map_err(|message| RuntimeDiagnostic::ModuleLoadFailure {
                module: module.clone(),
                message,
            })?
            .ok_or_else(|| RuntimeDiagnostic::ModuleNotFound {
                module: module.clone(),
            })?;
        self.record.context_mut().append_source(&source);
        if self.image.is_some() {
            self.compiled_sources.insert(module.clone(), source.clone());
        }
        let expr = parse(&source).map_err(|error| RuntimeDiagnostic::InvalidModule {
            module: module.clone(),
            message: error.to_string(),
        })?;
        let items: &[Expr] = match &expr {
            Expr::Program(items) | Expr::Compose(items) => items,
            Expr::Function { .. } | Expr::Import { .. } => std::slice::from_ref(&expr),
            Expr::Call { .. } if is_type_declaration(&expr) => std::slice::from_ref(&expr),
            Expr::Model { body, .. }
                if matches!(body.as_ref(), Expr::Function { .. } | Expr::Import { .. }) =>
            {
                std::slice::from_ref(&expr)
            }
            _ => {
                return Err(RuntimeDiagnostic::InvalidModule {
                    module: module.clone(),
                    message: "modules contain only top-level `~` definitions, `#` imports, \
                              and `_` type declarations"
                        .to_string(),
                })
            }
        };
        let mut compiled = CompiledModule {
            fingerprint,
            functions: Functions::new(),
            declarations: Vec::new(),
            dependencies: BTreeMap::new(),
        };
        for item in items {
            match item {
                Expr::Function { name, params, body } => {
                    compiled
                        .functions
                        .insert(name.clone(), (params.clone(), body.as_ref().clone()));
                }
                Expr::Import { module } => {
                    self.resolve_module(module)?;
                    compiled.include(module, &self.module_cache[module]);
                }
                // A `(_ f A B)`/`(_ f A B MAX)` type declaration exports
                // nothing — it names no callable macro — but it is not an
                // invalid module item either: it is read back out of the
                // fully resolved program by `category::signatures`/
                // `category::typecheck`, not out of this `Functions` map, so
                // skipping it here is exactly right rather than a gap.
                item if is_type_declaration(item) => compiled.declarations.push(item.clone()),
                Expr::Model { selector, body } => match body.as_ref() {
                    Expr::Function { name, params, body } => {
                        compiled.functions.insert(
                            name.clone(),
                            (
                                params.clone(),
                                Expr::Model {
                                    selector: selector.clone(),
                                    body: body.clone(),
                                },
                            ),
                        );
                    }
                    Expr::Import { module } => {
                        self.resolve_module(module)?;
                        compiled.include(module, &self.module_cache[module]);
                    }
                    _ => unreachable!("module item shape checked above"),
                },
                _ => {
                    return Err(RuntimeDiagnostic::InvalidModule {
                        module: module.clone(),
                        message: "modules contain only top-level `~` definitions, `#` imports, \
                                  and `_` type declarations"
                            .to_string(),
                    })
                }
            }
        }
        Ok(compiled)
    }

    fn import_into_scope(&mut self, module: &ModuleName, functions: &mut Functions) {
        match self.resolve_module(module) {
            Ok(imported) => {
                let definitions = imported.len();
                functions.extend(imported);
                self.emit(ExecutionEvent::ModuleLoaded {
                    module: module.clone(),
                    definitions,
                });
            }
            Err(diagnostic) => self.diagnose(diagnostic),
        }
    }

    fn run_compose(
        &mut self,
        expr: &Expr,
        items: &[Expr],
        abstraction: usize,
        input: Option<&str>,
        functions: &Functions,
    ) -> NodeResult {
        let mut local = functions.clone();
        for item in items {
            match item {
                Expr::Function { name, params, body } => {
                    let body = match &self.model {
                        Some(selector) => Expr::Model {
                            selector: selector.clone(),
                            body: body.clone(),
                        },
                        None => body.as_ref().clone(),
                    };
                    local.insert(name.clone(), (params.clone(), body));
                }
                Expr::Model { selector, body } => match body.as_ref() {
                    Expr::Function { name, params, body } => {
                        local.insert(
                            name.clone(),
                            (
                                params.clone(),
                                Expr::Model {
                                    selector: selector.clone(),
                                    body: body.clone(),
                                },
                            ),
                        );
                    }
                    Expr::Import { module } => self.import_into_scope(module, &mut local),
                    _ => {}
                },
                Expr::Import { module } => self.import_into_scope(module, &mut local),
                _ => {}
            }
        }
        let mut last = silent(eval(expr, self.record));
        for item in items {
            let bound_static = matches!(
                item,
                Expr::Model { body, .. }
                    if matches!(body.as_ref(), Expr::Function { .. } | Expr::Import { .. })
            );
            if !matches!(item, Expr::Function { .. } | Expr::Import { .. }) && !bound_static {
                last = self.run_node(item, abstraction + 1, input, &mut local);
            }
        }
        last
    }

    /// Non-`nothing` answers fired since `start`, individually, in source order.
    fn accepted_since(&self, start: usize) -> Vec<String> {
        self.trace[start..]
            .iter()
            .filter_map(|firing| firing.answer.as_deref())
            .filter(|answer| !answer.trim().eq_ignore_ascii_case("nothing"))
            .map(str::to_string)
            .collect()
    }

    /// Who decides a symbol mediator's square, and what they decided.
    ///
    /// The host is asked first, and for *every* symbol mediator rather than for
    /// a reserved list of them: the language holds no table of mediator names,
    /// and acquiring one here would make `[merger]` and `[judge]` mean
    /// different things depending on who was running the program. A host that
    /// owns no names declines — the default — and this costs one virtual call
    /// and changes nothing, which is why the seam is additive.
    fn judge(&mut self, mediator: &Expr, answers: &[String]) -> Option<String> {
        match self
            .oracle
            .as_dyn()
            .mediate(&symbol_text(mediator), answers)
        {
            Mediation::Declined => self.resolve_mediation(mediator, answers),
            Mediation::Chose(index) if index < answers.len() => {
                self.emit(ExecutionEvent::MediatorHosted {
                    name: symbol_text(mediator),
                    result: Some(index + 1),
                    why: String::new(),
                });
                Some(answers[index].clone())
            }
            // A host that names a branch it was never shown has a bug, and
            // silently taking the nearest one would hide it inside an answer.
            Mediation::Chose(index) => {
                self.diagnose(RuntimeDiagnostic::OracleFailure {
                    message: format!(
                        "mediator `{}` chose branch {index} of {} accepted answers",
                        symbol_text(mediator),
                        answers.len()
                    ),
                });
                None
            }
            Mediation::Refused { why } => {
                self.emit(ExecutionEvent::MediatorHosted {
                    name: symbol_text(mediator),
                    result: None,
                    why,
                });
                None
            }
            Mediation::Failed { message } => {
                self.diagnose(RuntimeDiagnostic::OracleFailure { message });
                None
            }
        }
    }

    /// Deterministic mediation: judge accepted branch answers by round-trip
    /// holonomy against the mediator's own tokens — the calculus is the
    /// judge, and no model fires. The lowest holonomy wins (ties resolve to
    /// source order); an answer that cannot round-trip at all (`1.0`) is
    /// refused, and if every answer is refused the square yields nothing.
    fn resolve_mediation(&mut self, mediator: &Expr, answers: &[String]) -> Option<String> {
        let task = symbol_text(mediator);
        let record = Record::from_texts(answers);
        let mut best: Option<(f32, usize)> = None;
        for (index, answer) in answers.iter().enumerate() {
            let h = crate::eval::holonomy_reflected(&task, answer, &record);
            if h < 1.0 && best.as_ref().is_none_or(|(b, _)| h < *b) {
                best = Some((h, index));
            }
        }
        best.map(|(holonomy, index)| {
            // Scores are coarse evidence ratios; the percentage is exact
            // enough for the trace and keeps the event `Eq`.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let percent = (holonomy * 100.0).round() as u8;
            self.emit(ExecutionEvent::MediatorResolved {
                result: index + 1,
                holonomy: percent,
            });
            answers[index].clone()
        })
    }

    /// `[same]`, `[less]`, `[more]` over text — answered without firing.
    ///
    /// The operands are INTERPOLATED, not run, for the same reason `$`
    /// interpolates: reading is free and firing is not, and a comparison that
    /// fired its own operands would cost exactly what it exists to save.
    ///
    /// Ordering is the calculus's own token order, so `[less]` on text means
    /// lexicographic — a total order a program can sort and gate on, and the
    /// same one the formatter and the record use.
    fn compare_text(
        &mut self,
        mediator: &Expr,
        branches: &[Expr],
        functions: &Functions,
    ) -> Option<NodeResult> {
        let operation = symbol_text(mediator);
        if !matches!(operation.as_str(), "same" | "less" | "more") {
            return None;
        }
        let [left, right] = branches else {
            return None;
        };
        // A numeral pair belongs to the numeric plane's reading of these names,
        // reached by writing the comparison inside `| |`. Here both sides are
        // text, and text is what gets compared.
        let (left, right) = (
            self.interpolate(left, functions),
            self.interpolate(right, functions),
        );
        // Two numerals compared HERE would be compared as text, and text
        // order is not number order: `"10" < "9"` holds and `10 < 9` does not.
        // Answering either way is a silent wrong answer to half the programs
        // that write it, so this refuses and names the fix.
        //
        // The numeric plane is one character away, and asking for it is the
        // whole difference between a comparison that means digits and one that
        // means letters.
        if Number::looks_numeric(left.trim()) && Number::looks_numeric(right.trim()) {
            self.diagnose(RuntimeDiagnostic::Quantity {
                message: format!(
                    "`{operation}` compared {left:?} and {right:?} as text, where order is                      lexicographic — write it inside `| |` to compare them as quantities"
                ),
            });
            return Some(silent(eval(mediator, self.record)));
        }
        let holds = match operation.as_str() {
            "same" => left == right,
            "less" => left < right,
            _ => left > right,
        };
        Some(NodeResult::spoke(
            eval(mediator, self.record),
            if holds { "1" } else { "0" },
        ))
    }

    /// The crossing back, shared by both planes: every branch is read as its
    /// own quantity or extent — never assembled with `$`, whose numeric monoid
    /// is addition and would fold `[text] 72 101 108` into 281, one wrong
    /// letter in the shape of a right one. A spread list answers the same as
    /// bare branches, so `([text] ([ords] …))` round-trips in either plane.
    // Preserve the numeric-to-text crossing's low-32-bit wrapping semantics.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn read_text(
        &mut self,
        branches: &[Expr],
        functions: &mut Functions,
    ) -> Result<String, String> {
        let read = |extent: &Extent| -> Result<Vec<u32>, String> {
            match extent {
                Extent::One(number) => Ok(vec![number.truncated() as u32]),
                Extent::Many(items) => items
                    .iter()
                    .map(|item| {
                        item.number("a `[text]` codepoint")
                            .map(|number| number.truncated() as u32)
                    })
                    .collect(),
            }
        };
        let codes = branches
            .iter()
            .map(|branch| self.quantity(branch, functions))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|extents| {
                extents.iter().try_fold(Vec::new(), |mut out, extent| {
                    read(extent).map(|codes| {
                        out.extend(codes);
                        out
                    })
                })
            })?;
        let mut out = String::new();
        for code in codes {
            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
        }
        Ok(out)
    }

    fn run_square(
        &mut self,
        mediator: &Expr,
        branches: &[Expr],
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        // The crossing back: codepoints read as text. `[ords]` on the numeric
        // plane carries a text into a vector of quantities; `[text]` carries
        // that vector back. Together they are the pair that lets a cipher be
        // WRITTEN in the language — shift, wrap, re-read — instead of only
        // being summed, and neither fires a model: both are free, exact, and
        // deterministic, which is the only kind of seam a secret can survive.
        if symbol_text(mediator) == "text" {
            return match self.read_text(branches, functions) {
                Ok(text) => NodeResult::spoke(eval(mediator, self.record), text),
                Err(message) => {
                    self.diagnose(RuntimeDiagnostic::Quantity {
                        message: message.clone(),
                    });
                    silent(eval(mediator, self.record))
                }
            };
        }
        // The comparisons the numeric plane already owns, read over TEXT.
        //
        // Before this, `([same] "a" "a")` in the text plane fired both branches
        // and then answered `InvalidCondition` — it paid two calls and produced
        // nothing usable, which is the worst of both outcomes. The names are
        // already reserved on the other plane, so giving them the same meaning
        // here costs no vocabulary and removes a trap.
        //
        // Free and exact: it settles the one question a model is both expensive
        // and unreliable at, which is whether two strings are the same.
        if let Some(answer) = self.compare_text(mediator, branches, functions) {
            return answer;
        }
        // A list spread into branches becomes the branches.
        let spread = self.spread_branches(branches);
        let branches: &[Expr] = &spread;
        let start = self.trace.len();
        let square = self.next_square;
        self.next_square += 1;
        let child_scopes = (0..branches.len())
            .map(|branch| self.scope.branch(square, branch))
            .collect::<Vec<_>>();
        let mut ran_parallel = false;
        // Square branches are semantically unordered and mutually isolated:
        // each evaluates against a branch-scoped definition table, and — under
        // a shareable oracle — concurrently against a snapshot of the record.
        // Answers, events, and diagnostics always merge in source order.
        match (self.oracle, self.modules) {
            (OracleRef::Shareable(oracle), ResolverRef::Shareable(modules))
                if self.max_concurrency > 1 && branches.len() > 1 =>
            {
                match oracle.begin_parallel(&self.scope, &child_scopes) {
                    Ok(true) => {
                        self.run_branches_concurrently(
                            oracle,
                            modules,
                            branches,
                            &child_scopes,
                            abstraction,
                            input,
                            functions,
                        );
                        ran_parallel = true;
                    }
                    Ok(false) => {
                        for branch in branches {
                            let mut scoped = functions.clone();
                            self.run_node(branch, abstraction + 1, input, &mut scoped);
                        }
                    }
                    Err(message) => {
                        self.diagnose(RuntimeDiagnostic::OracleFailure { message });
                        for branch in branches {
                            let mut scoped = functions.clone();
                            self.run_node(branch, abstraction + 1, input, &mut scoped);
                        }
                    }
                }
            }
            _ => {
                for branch in branches {
                    let mut scoped = functions.clone();
                    self.run_node(branch, abstraction + 1, input, &mut scoped);
                }
            }
        }
        if ran_parallel {
            if let Err(message) = self
                .oracle
                .as_dyn()
                .finish_parallel(&self.scope, &child_scopes)
            {
                self.diagnose(RuntimeDiagnostic::OracleFailure { message });
            }
        }
        self.emit(ExecutionEvent::MediatorStarted {
            branches: branches.len(),
        });
        // A mediator of pure symbols judges deterministically — the calculus
        // scores each accepted answer's round-trip onto the mediator's tokens
        // and no model fires. Any other mediator is a program that runs with
        // the ordered RESULT blocks as its input.
        if pure_symbols(mediator) {
            let answers = self.accepted_since(start);
            let output = self.judge(mediator, &answers);
            return NodeResult {
                concept: eval(mediator, self.record),
                output: output.map(Value::text),
            };
        }
        let reports = self.answers_since(start);
        let prior_value = self.flow_value.take();
        let result = self.run_node(mediator, abstraction + 1, Some(&reports), functions);
        self.flow_value = prior_value;
        result
    }

    /// Evaluate square branches concurrently, bounded by `max_concurrency`
    /// per wave. Each branch gets a snapshot of the record, a branch-scoped
    /// definition table, and buffered trace/events; everything merges back in
    /// source order, so the orchestration is deterministic in structure
    /// regardless of completion order.
    #[allow(clippy::too_many_arguments)]
    /// Merge a branch's plane marks into the run's, in source order.
    ///
    /// Deduplicated because sibling branches inside one space commonly reach
    /// the same conclusion, and the plane is read as evidence: the same line
    /// twice would rank itself above what it was compared against.
    fn absorb_plane(&mut self, marks: Vec<String>) {
        for line in marks {
            if !self.imagined.contains(&line) {
                self.imagined.push(line);
            }
        }
    }

    // Eight arguments, and they are the eight things a detached branch cannot
    // borrow from its parent across a thread boundary. Bundling them into a
    // struct would name the same eight values in another file.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn run_branches_concurrently(
        &mut self,
        oracle: &(dyn Oracle + Sync),
        modules: &(dyn ModuleResolver + Sync),
        branches: &[Expr],
        child_scopes: &[ExecutionScope],
        abstraction: usize,
        input: Option<&str>,
        functions: &Functions,
    ) {
        let mut outcomes: Vec<BranchOutcome> = Vec::with_capacity(branches.len());
        for (wave, scope_wave) in branches
            .chunks(self.max_concurrency)
            .zip(child_scopes.chunks(self.max_concurrency))
        {
            let wave_outcomes = std::thread::scope(|scope| {
                let handles: Vec<_> = wave
                    .iter()
                    .zip(scope_wave)
                    .map(|(branch, branch_scope)| {
                        let mut branch_record = self.record.clone();
                        let context_start = branch_record.context().entries().len();
                        let evidence_start = branch_record.len();
                        let mut branch_functions = functions.clone();
                        let branch_ports = self.ports.clone();
                        let branch_attached = self.attached.clone();
                        let branch_context = self.context.clone();
                        let branch_shifts = self.shifts.clone();
                        let nesting_limit = self.nesting_limit;
                        let context_visits = self.context_visits;
                        let flow_value = self.flow_value.clone();
                        let branch_root = self.root;
                        let branch_signatures = self.signatures;
                        let branch_invariants = self.invariants.clone();
                        let branch_imaginary = self.imaginary;
                        let branch_imagined = self.imagined.clone();
                        let branch_cache = self.module_cache.clone();
                        let branch_image = self.image;
                        let branch_stack = self.module_stack.clone();
                        let budgets = self.budgets;
                        let expansion_limit = self.expansion_limit;
                        let module_limit = self.module_limit;
                        let model_call_limit = self.model_call_limit;
                        let max_concurrency = self.max_concurrency;
                        let branch_scope = branch_scope.clone();
                        let branch_model = self.model.clone();
                        let branch_thinking = self.thinking;
                        let branch_effort = self.effort;
                        let inlet = self.inlet.shareable();
                        let branch_aliases = self.categorical_aliases;
                        scope.spawn(move || {
                            IN_CONCURRENT_BRANCH.with(|flag| flag.set(true));
                            let mut silent_observer = |_: &ExecutionEvent| {};
                            let mut engine = Engine {
                                context_visits,
                                flow_value,
                                record: &mut branch_record,
                                oracle: OracleRef::Shareable(oracle),
                                modules: ResolverRef::Shareable(modules),
                                // A shareable host inlet remains available in
                                // branches. Sequential entry points retain the
                                // historical no-inlet branch behavior.
                                inlet: inlet
                                    .map_or(InletRef::Shareable(&NO_INLET), InletRef::Shareable),
                                scope: branch_scope,
                                model: branch_model,
                                thinking: branch_thinking,
                                effort: branch_effort,
                                next_prompt: 0,
                                next_square: 0,
                                ports: branch_ports,
                                context: branch_context,
                                shifts: branch_shifts,
                                // A branch starts its own stack.
                                nesting: 0,
                                nesting_limit,
                                root: branch_root,
                                signatures: branch_signatures,
                                categorical_aliases: branch_aliases,
                                broken: false,
                                closing: None,
                                invariants: branch_invariants,
                                // A branch inside a space is still inside it,
                                // and reads the plane its square could read.
                                imaginary: branch_imaginary,
                                imagined: branch_imagined,
                                staged: Vec::new(),
                                awaiting: None,
                                // A branch inherits what its square could see.
                                attached: branch_attached,
                                observer: &mut silent_observer,
                                trace: Vec::new(),
                                events: Vec::new(),
                                diagnostics: Vec::new(),
                                kept: Vec::new(),
                                budgets,
                                expansion_limit,
                                module_limit,
                                model_call_limit,
                                max_concurrency,
                                module_cache: branch_cache,
                                module_stack: branch_stack,
                                image: branch_image,
                                compiled_sources: BTreeMap::new(),
                            };
                            engine.run_node(branch, abstraction + 1, input, &mut branch_functions);
                            BranchOutcome {
                                evidence: (evidence_start..engine.record.len())
                                    .filter_map(|id| engine.record.raw(id).map(str::to_string))
                                    .collect(),
                                context: engine.record.context().entries()[context_start..]
                                    .to_vec(),
                                trace: engine.trace,
                                events: engine.events,
                                diagnostics: engine.diagnostics,
                                kept: engine.kept,
                                imagined: engine.imagined,
                                module_cache: engine.module_cache,
                                closing: engine.closing,
                            }
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| match handle.join() {
                        Ok(outcome) => outcome,
                        Err(panic) => std::panic::resume_unwind(panic),
                    })
                    .collect::<Vec<_>>()
            });
            outcomes.extend(wave_outcomes);
        }
        for outcome in outcomes {
            for entry in outcome.context {
                self.record.context_mut().append_entry(entry);
            }
            // Merge actual evidence, not pure retrieval firings. A search
            // returns context but must never promote it into accepted evidence.
            for answer in outcome.evidence {
                self.record.append_evidence(&answer);
            }
            for event in outcome.events {
                self.emit(event);
            }
            self.trace.extend(outcome.trace);
            self.diagnostics.extend(outcome.diagnostics);
            self.kept.extend(outcome.kept);
            self.absorb_plane(outcome.imagined);
            self.module_cache.extend(outcome.module_cache);
            // Siblings already in flight finish, but the first close in source
            // order is the one that closes — the same order everything else
            // here merges in, so the answer does not depend on which thread won.
            if self.closing.is_none() {
                self.closing = outcome.closing;
            }
        }
    }

    /// `(! A)` — run `A`, answer exactly what it answered, and mark that answer
    /// to outlive the run.
    ///
    /// Every answer already enters the record as it is produced, which is what
    /// makes a flashback work mid-run; a dream is not what makes something
    /// rememberable, it is what keeps it from being forgotten when the run
    /// ends. It appears in the trace as a flashback does — no prompt, no cost —
    /// because a run must show what it decided to keep as plainly as what it
    /// asked.
    fn run_dream(
        &mut self,
        body: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        let result = self.run_node(body, abstraction, input, functions);
        if let Some(answer) = result.text() {
            // `nothing` is the language's way of declining, and a declined
            // answer is not evidence — the same rule every other append here
            // follows.
            if !answer.trim().eq_ignore_ascii_case("nothing") {
                // A dream keeps its answer for whichever plane it was made
                // in. In the real plane that is the run, and the host drains
                // it afterwards. Inside an imaginary space it is the space's
                // own plane: the mark cannot outlive a run the space did not
                // happen in, but it can outlive the SPACE, which is what lets
                // the next exploration know what the last one already tried.
                if self.imaginary > 0 {
                    self.staged.push(answer.clone());
                } else {
                    self.kept.push(answer.clone());
                }
            }
        }
        let firing = Firing {
            agent: format!("! dream · abstraction {abstraction}"),
            prompt: String::new(),
            answer: result.text(),
            abstraction,
        };
        self.emit(ExecutionEvent::PromptFinished(firing.clone()));
        self.trace.push(firing);
        result
    }

    /// `(-> a b)` / `(<- b a)` — associative composition. The routed value
    /// is `a`'s own returned answer, never everything fired since some
    /// earlier start — which is what makes this associative
    /// (`docs/ALGEBRA.md`).
    fn run_flow(
        &mut self,
        producer: &Expr,
        consumer: &Expr,
        direction: FlowDirection,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        let upstream = self.run_node(producer, abstraction, input, functions);
        // A producer's own answer can be absent — `(.)` at the head of a
        // chain with nothing before it answers with exactly `input`, `None`
        // included. Routing `Some("")` in that case would hand the consumer
        // a real, if empty, `INPUT:` section — a different value than no
        // section at all — so the absence has to survive the hop for
        // `(-> . a) ≡ a` to hold in the fully general case, not just when
        // something already produced text.
        let routed = upstream.text();
        self.emit(ExecutionEvent::FlowRouted {
            direction,
            value: routed.clone().unwrap_or_default(),
        });
        let prior_value = std::mem::replace(&mut self.flow_value, upstream.output.clone());
        let result = self.run_node(consumer, abstraction, routed.as_deref(), functions);
        self.flow_value = prior_value;
        if self.invariants.is_empty() {
            return result;
        }
        let routed = routed.unwrap_or_default();
        let after = result.text().unwrap_or_default();
        if self.holds_across(&routed, &after, abstraction, functions) {
            result
        } else {
            // A violated invariant stops the chain. One that reported and
            // carried on would not be an invariant — it would be a comment
            // that costs a model call.
            NodeResult {
                concept: eval(consumer, self.record),
                output: None,
            }
        }
    }

    /// `(.)` — the free identity: answers with whatever `input` already is,
    /// firing nothing. `(-> a .)` and `(-> . a)` both equal `a` for every
    /// `a` — see `docs/ALGEBRA.md` — which is the one property nothing
    /// built from a real firing could ever have, since a firing is always a
    /// cost and an identity, by definition, is not one.
    fn run_identity(&self, input: Option<&str>) -> NodeResult {
        NodeResult {
            concept: eval(&Expr::Identity, self.record),
            output: self
                .flow_value
                .clone()
                .or_else(|| input.map(|text| Value::text(text.to_string()))),
        }
    }

    /// Whether every active invariant accepts this edge.
    ///
    /// The stack is emptied for the duration: an invariant that applied inside
    /// its own check would check the check's arrows, and those checks' arrows,
    /// without end.
    fn holds_across(
        &mut self,
        before: &str,
        after: &str,
        abstraction: usize,
        functions: &mut Functions,
    ) -> bool {
        let held = std::mem::take(&mut self.invariants);
        // The two sides travel as ordinary `RESULT n:` blocks, not as labels of
        // this form's own invention. The runtime authors no prompt text — a
        // model only ever receives quoted program prompts plus the documented
        // transport — and an edge handed to a check is structurally the same
        // thing a square hands a mediator: two values, in order.
        let pair = format!("RESULT 1:\n{before}\n\nRESULT 2:\n{after}");
        let mut ok = true;
        for check in &held {
            let prior_value = self.flow_value.take();
            let verdict = self.run_node(check, abstraction + 1, Some(&pair), functions);
            self.flow_value = prior_value;
            let answered = verdict.text();
            // The same reading `%` uses, for the same reason and by the same
            // function: an invariant is a binary gate wearing another name.
            match answered.as_deref().map(crate::eval::gate_answer) {
                Some(crate::eval::GateAnswer::One) => {}
                Some(crate::eval::GateAnswer::Zero) => {
                    self.emit(ExecutionEvent::InvariantBroken {
                        before: before.to_string(),
                        after: after.to_string(),
                    });
                    self.broken = true;
                    ok = false;
                    break;
                }
                // Neither is the same failure `%` reports, and for the same
                // reason: a rule that answered prose decided nothing.
                Some(crate::eval::GateAnswer::Ambiguous) => {
                    self.diagnose(RuntimeDiagnostic::AmbiguousCondition {
                        value: answered.unwrap_or_default(),
                    });
                    self.broken = true;
                    ok = false;
                    break;
                }
                _ => {
                    self.diagnose(RuntimeDiagnostic::InvalidCondition { value: answered });
                    self.broken = true;
                    ok = false;
                    break;
                }
            }
        }
        self.invariants = held;
        ok
    }

    /// `(&)` and `(&: source)` — obtain a value from outside.
    ///
    /// One method for both, because they differ only in whether the program
    /// named a source. `None` is the ask: the host decides how, and may block
    /// until a value arrives, which is what makes this the language's "stop
    /// until it receives input". `Some(name)` is the load: the host is handed
    /// the name and decides whether it may be read at all — the core reads no
    /// file, so a sandboxed host simply answers with nothing.
    ///
    /// The value is the form's answer and nothing more. It is not bound to a
    /// name here (that is `=`) and it frames nothing (that is `+`), which is
    /// what makes this operator placeable anywhere an expression goes.
    ///
    /// Attachments ride the value. They reach a model when something puts the
    /// value in scope — `+` — rather than from here, because obtaining a
    /// picture and showing it to a prompt are two different acts.
    fn run_obtain(&mut self, source: Option<String>, _functions: &Functions) -> NodeResult {
        let received = match &source {
            None => self.inlet.as_dyn().ask(self.awaiting.as_deref()),
            Some(name) => self.inlet.as_dyn().load(name),
        };
        let Some(received) = received else {
            self.diagnose(RuntimeDiagnostic::InputUnavailable {
                port: source.unwrap_or_else(|| "input".to_string()),
            });
            return NodeResult {
                concept: eval(&Expr::Ask, self.record),
                output: None,
            };
        };
        self.emit(ExecutionEvent::InputReceived {
            // As written, not as renamed. A port whose name came from a macro's
            // own binding carries a hygiene mark, and the mark is machinery —
            // it must not reach a trace someone is reading.
            port: source.as_deref().map_or_else(
                || "input".to_string(),
                |name| crate::syntax::source_name(name).to_string(),
            ),
            value: received.text.clone(),
            attachments: received.attachments.len(),
        });
        if !received.text.trim().eq_ignore_ascii_case("nothing") {
            self.record.append_text(&received.text);
        }
        self.attached.extend(received.attachments);
        // Obtaining appears in the trace, with no prompt and no cost — exactly
        // as a flashback does, and for two reasons. A run must show what it was
        // handed as plainly as what it asked; and an arrow reads its producer's
        // value out of the trace, so a value that left no mark there could not
        // flow.
        let firing = Firing {
            agent: match &source {
                None => "& input".to_string(),
                Some(name) => format!("&: load {name}"),
            },
            prompt: String::new(),
            answer: Some(received.text.clone()),
            abstraction: 0,
        };
        self.emit(ExecutionEvent::PromptFinished(firing.clone()));
        self.trace.push(firing);
        NodeResult::spoke(eval(&Expr::Ask, self.record), received.text)
    }

    /// Expand one macro call structurally: look it up, check arity, claim the
    /// expansion budget, and substitute its arguments. Returns the expanded body
    /// (no model call — expansion is pure), or `None` after diagnosing an
    /// undefined name, an arity mismatch, or an exhausted budget.
    fn expand_call(&mut self, name: &str, args: &[Expr], functions: &Functions) -> Option<Expr> {
        // `operate` is reserved (`parse_function`/`parse_bind` refuse to
        // define or bind it), so it cannot collide with anything in
        // `functions` or `self.ports` — checked first and unconditionally,
        // the same way `#` never reaches ordinary macro lookup either.
        if name == "operate" {
            return self.apply_operator(args);
        }
        // `_` is reserved the same way: a morphism-signature declaration —
        // `(_ f A B)` declares `f : A -> B` — read only by
        // `src/category.rs`'s static checker, never dispatched. It is
        // genuinely inert here — expanding to the free identity, which
        // fires nothing and simply answers with whatever `input` already
        // is — rather than falling through to `UndefinedMacro`, so a
        // declaration left in a program that is actually orchestrated
        // costs nothing and reports nothing.
        if name == "_" {
            return Some(Expr::Identity);
        }
        // A bare operator glyph reaching call-head position: `(combine -> a
        // b)` with `op` bound to `Expr::Symbol("->")` substitutes the call's
        // own name to `"->"` (the same rule any bound-to-a-name parameter
        // already gets, `substitute`'s `Expr::Call` branch), and this is
        // where it is finally recognised rather than falling through to
        // `UndefinedMacro` — no macro named `->` was ever going to exist.
        // Reserved names cannot collide here either: `#`/`~` are the only
        // ones a macro could be named, and neither is in `OPERATOR_NAMES`.
        if OPERATOR_NAMES.contains(&name) {
            return self.dispatch_operator(name, args.to_vec());
        }
        // Spreading happens in `apply`, once per operand, because there are two
        // requests for it — a written `,` and a gathering parameter — and an
        // operand that answered one of them must not answer the other as well.
        // A list of lists is where that shows: spread twice, a matrix arrives
        // as a run of loose numbers with its rows gone.
        // A name the program neither defines nor imports may live in its image.
        // Looked up now, at the call, so a redefinition reaches the next call.
        let found = functions
            .get(name)
            .cloned()
            .or_else(|| self.image.and_then(|image| image.global(name)));
        let Some((params, body)) = found else {
            // Not a macro. A name bound to SYNTAX runs it — which is `eval`,
            // and it needs no operator: `(= p '(…) (p))` is the whole of it.
            //
            // Macros are looked up first, so nothing written before this
            // existed can change meaning: a name bound to syntax and called
            // was an `UndefinedMacro` diagnostic and nothing else.
            //
            // This is safe for cost readability only because of what CANNOT
            // reach here. `Value::Syntax` has exactly two written constructors,
            // `'` and `<>`, and one earned one, `><`, which fires. No path
            // turns text into structure, so the prompts a run can produce stay
            // bounded by what was written plus what was paid for — the
            // invariant, enforced by the constructor set rather than by a rule
            // someone has to keep.
            // A name bound to an anonymous `~` is a function: called with
            // arguments, it binds them and runs the body. Called with none, a
            // name bound to a plain program runs that program. Both are the
            // same rule — a syntax value in operator position runs — and which
            // one applies is decided by what the value is.
            if let Some(Value::Syntax(held)) = self.ports.get(name) {
                if let Expr::Function {
                    params: lambda_params,
                    body: lambda_body,
                    ..
                } = held.as_ref()
                {
                    let (lambda_params, lambda_body) =
                        (lambda_params.clone(), lambda_body.as_ref().clone());
                    return self.apply(name, lambda_params, &lambda_body, args);
                }
            }
            if self.spread(args).is_empty() {
                if let Some(Value::Syntax(program)) = self.ports.get(name) {
                    let program = program.as_ref().clone();
                    let Some(remaining) = claim(&self.budgets.expansions) else {
                        self.diagnose(RuntimeDiagnostic::ExpansionLimit {
                            name: name.to_string(),
                            limit: self.expansion_limit,
                        });
                        return None;
                    };
                    self.emit(ExecutionEvent::MacroExpanded {
                        name: name.to_string(),
                        remaining,
                    });
                    return Some(program);
                }
            }
            self.diagnose(RuntimeDiagnostic::UndefinedMacro {
                name: name.to_string(),
            });
            return None;
        };
        self.apply(name, params, &body, args)
    }

    /// `(operate "name" a b …)` — dynamically dispatch to the operator
    /// `name` names, with `a b …` as its operands.
    ///
    /// The one way an operator becomes a value a macro parameter can hold:
    /// `name` is an ordinary quoted string, substituted exactly like any
    /// other parameter — `(~ combine (op a b) (operate op a b))` called as
    /// `(combine "->" x y)` needs no new substitution rule at all, since
    /// `op` is just a `Prompt`-valued parameter like any other.
    ///
    /// Limited to the "run these operands" combinators — `[]`'s mediator is
    /// already a full `Expr`, not a bare name, so a mediator can already be
    /// dynamic with no gap to close here; `=`, `~`, `#`, `+` are
    /// binding/definitional forms that do not fit "apply to a flat operand
    /// list," the same reason `docs/SPEC.md`'s "Scope discipline" declines
    /// closures — building dispatch for a shape nothing here needs.
    ///
    /// Arity is checked here, at expansion time, rather than by the parser,
    /// because the operand count is only known once `operate`'s own
    /// arguments are — the same rules the parser enforces for the written
    /// form (`fold_arrow`'s "at least two" for `->`/`<-`, exactly three for
    /// `%`, non-empty for `$`/`><`/`?`), just checked one step later.
    fn apply_operator(&mut self, args: &[Expr]) -> Option<Expr> {
        let Some((op, rest)) = args.split_first() else {
            self.diagnose(RuntimeDiagnostic::InvalidOperate {
                message: "needs an operator name and its operands".to_string(),
            });
            return None;
        };
        let Expr::Prompt(name) = op else {
            self.diagnose(RuntimeDiagnostic::InvalidOperate {
                message: "the first operand must be a quoted operator name".to_string(),
            });
            return None;
        };
        if !OPERATOR_NAMES.contains(&name.as_str()) {
            self.diagnose(RuntimeDiagnostic::InvalidOperate {
                message: format!("`{name}` is not an operator `operate` knows"),
            });
            return None;
        }
        self.dispatch_operator(name, rest.to_vec())
    }

    /// The shared core of `operate` and a bare operator symbol reaching call
    /// head: build the real `Expr` a written `->`/`%`/etc. would have parsed
    /// to, from `operands` known only at expansion time. `name` is assumed
    /// already checked against [`OPERATOR_NAMES`] by the caller.
    #[allow(clippy::too_many_lines)] // One dispatch table for syntax constructors.
    fn dispatch_operator(&mut self, name: &str, operands: Vec<Expr>) -> Option<Expr> {
        let arity_error = |message: String| RuntimeDiagnostic::InvalidOperate { message };
        let built = match name {
            "->" | "<-" => {
                if operands.len() < 2 {
                    self.diagnose(arity_error(format!(
                        "`{name}` needs at least two operands, received {}",
                        operands.len()
                    )));
                    return None;
                }
                let forward = name == "->";
                let mut items = operands.into_iter();
                let mut acc = items.next().expect("length checked");
                for item in items {
                    acc = if forward {
                        Expr::Forward(Box::new(acc), Box::new(item))
                    } else {
                        Expr::Backflow(Box::new(acc), Box::new(item))
                    };
                }
                acc
            }
            "%" => {
                if operands.len() != 3 {
                    self.diagnose(arity_error(format!(
                        "`%` needs exactly three operands, received {}",
                        operands.len()
                    )));
                    return None;
                }
                let mut items = operands.into_iter();
                Expr::Conditional {
                    condition: Box::new(items.next().expect("length checked")),
                    when_yes: Box::new(items.next().expect("length checked")),
                    when_no: Box::new(items.next().expect("length checked")),
                }
            }
            "$" => {
                if operands.is_empty() {
                    self.diagnose(arity_error("`$` needs at least one operand".to_string()));
                    return None;
                }
                Expr::Concat(operands)
            }
            "><" => {
                if operands.is_empty() {
                    self.diagnose(arity_error("`><` needs at least one operand".to_string()));
                    return None;
                }
                Expr::Meta(operands)
            }
            "?<>" => {
                if operands.is_empty()
                    || operands[1..]
                        .iter()
                        .any(|branch| !matches!(branch, Expr::ContextSelect(_)))
                {
                    self.diagnose(arity_error(
                        "`?<>` needs one selector followed by context branches".into(),
                    ));
                    return None;
                }
                Expr::ContextSelect(operands)
            }
            "?~" => {
                if operands.len() != 1 {
                    self.diagnose(arity_error("`?~` needs exactly one query".to_string()));
                    return None;
                }
                Expr::ContextSearch(operands)
            }
            "?" => {
                if operands.is_empty() {
                    self.diagnose(arity_error("`?` needs at least one topic".to_string()));
                    return None;
                }
                Expr::Flashback(operands)
            }
            "!" => {
                if operands.len() != 1 {
                    self.diagnose(arity_error(format!(
                        "`!` needs exactly one operand, received {}",
                        operands.len()
                    )));
                    return None;
                }
                Expr::Dream(Box::new(
                    operands.into_iter().next().expect("length checked"),
                ))
            }
            "^" => {
                if operands.len() != 1 {
                    self.diagnose(arity_error(format!(
                        "`^` needs exactly one operand, received {}",
                        operands.len()
                    )));
                    return None;
                }
                Expr::Invert(Box::new(
                    operands.into_iter().next().expect("length checked"),
                ))
            }
            "*" | "@" => {
                if operands.len() < 2 {
                    self.diagnose(arity_error(format!(
                        "`{name}` needs a topic/rule and the body it holds over, received {} operand(s)",
                        operands.len()
                    )));
                    return None;
                }
                let mut operands = operands;
                let first = operands.remove(0);
                let body = if operands.len() == 1 {
                    operands.into_iter().next().expect("length checked")
                } else {
                    Expr::Compose(operands)
                };
                if name == "*" {
                    Expr::Supersede {
                        topic: Box::new(first),
                        body: Box::new(body),
                    }
                } else {
                    Expr::Invariant {
                        check: Box::new(first),
                        body: Box::new(body),
                    }
                }
            }
            "</>" => Expr::Close(operands),
            "%?" => {
                if operands.len() != 2 {
                    self.diagnose(arity_error(format!(
                        "`%?` needs exactly two operands, received {}",
                        operands.len()
                    )));
                    return None;
                }
                let mut items = operands.into_iter();
                Expr::Rescue {
                    body: Box::new(items.next().expect("length checked")),
                    fallback: Box::new(items.next().expect("length checked")),
                }
            }
            "?#" => {
                if operands.is_empty() {
                    self.diagnose(arity_error("`?#` needs the text to read".to_string()));
                    return None;
                }
                Expr::Items(operands)
            }
            "." => {
                if !operands.is_empty() {
                    self.diagnose(arity_error(format!(
                        "`.` takes no operands, received {}",
                        operands.len()
                    )));
                    return None;
                }
                Expr::Identity
            }
            _ => unreachable!("caller must check name against OPERATOR_NAMES first"),
        };
        Some(built)
    }

    /// Bind arguments to parameters and produce the expanded body.
    ///
    /// Shared by macros and by anonymous `~` bound to a name, because they are
    /// the same operation: the only difference is where the parameters came
    /// from, and nothing below this line depends on that.
    fn apply(
        &mut self,
        name: &str,
        params: Vec<String>,
        body: &Expr,
        args: &[Expr],
    ) -> Option<Expr> {
        // A gathering parameter — written `,rest` — collects everything left
        // over into a list, so arity becomes a floor rather than an equality.
        let gathers = params.last().is_some_and(|param| param.starts_with(','));
        // And it is itself the request to SPREAD: a macro that gathers is
        // asking for elements, so a list handed to one becomes its contents.
        //
        // Written `,` still works and is what a caller reaches for, but it
        // cannot be the only route — substitution consumes the unquote, so a
        // list travelling through a macro body arrives as a bare value with no
        // comma left on it. The callee's shape survives that, and says the same
        // thing.
        //
        // Either way it happens exactly once. `(f ,m)` on a matrix spreads its
        // ROWS; spreading again would take the rows apart too, and a macro that
        // asked for a list of lists would receive a run of numbers.
        let gathered = if gathers {
            self.spread_branches(args)
        } else {
            self.spread(args)
        };
        let args: &[Expr] = &gathered;
        let required = if gathers {
            params.len() - 1
        } else {
            params.len()
        };
        if (gathers && args.len() < required) || (!gathers && params.len() != args.len()) {
            self.diagnose(RuntimeDiagnostic::ArityMismatch {
                name: name.to_string(),
                expected: required,
                actual: args.len(),
            });
            return None;
        }
        let Some(remaining) = claim(&self.budgets.expansions) else {
            self.diagnose(RuntimeDiagnostic::ExpansionLimit {
                name: name.to_string(),
                limit: self.expansion_limit,
            });
            return None;
        };
        // Hygiene, before substitution: the body's own bindings become unique
        // to this expansion, so the caller's names cannot be swallowed by names
        // the caller never wrote. Doing it first is what makes the two passes
        // independent — after substitution, a `=` from the body and a `=` from
        // an argument are indistinguishable.
        let tag = EXPANSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let body = match body {
            // A quoted body is a template; `expand_macro` unwraps it and works
            // at depth 0, so this must enter it the same way or nothing inside
            // would ever be renamed.
            Expr::Quote(template) => Expr::Quote(Box::new(freshen(template, &params, tag))),
            other => freshen(other, &params, tag),
        };
        let bindings: BTreeMap<String, Expr> = if gathers {
            let mut bound: BTreeMap<String, Expr> = params[..required]
                .iter()
                .cloned()
                .zip(args.iter().take(required).cloned())
                .collect();
            // Bound as a QUOTED sequence, because that is what a list is. The
            // body reaches it with `,rest`, and what arrives is a value `$` can
            // append to and `[first]` can read — not a bare group that would
            // run.
            let rest = Expr::Quote(Box::new(Expr::Compose(args[required..].to_vec())));
            let name = params[required].trim_start_matches(',').to_string();
            bound.insert(name, rest);
            bound
        } else {
            params.into_iter().zip(args.iter().cloned()).collect()
        };
        let expanded = expand_macro(&body, &bindings);
        self.emit(ExecutionEvent::MacroExpanded {
            name: name.to_string(),
            remaining,
        });
        Some(expanded)
    }

    fn run_invert(
        &mut self,
        inner: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        self.emit(ExecutionEvent::SyntaxInverted);
        match inner {
            // Cancellation is structural and does not need macro expansion.
            Expr::Invert(original) => self.run_node(original, abstraction, input, functions),
            // A call must reveal its body before arrows can be exchanged.
            Expr::Call { name, args } => match self.expand_call(name, args, functions) {
                Some(expanded) => {
                    let inverted = invert_syntax(&expanded);
                    self.run_node(&inverted, abstraction, input, functions)
                }
                None => silent(eval(inner, self.record)),
            },
            _ => {
                let inverted = invert_syntax(inner);
                self.run_node(&inverted, abstraction, input, functions)
            }
        }
    }

    /// Interpolate a `$` operand to its text. This is pure string construction:
    /// it never fires a model and never runs a subprogram.
    ///
    /// - a prompt or symbol contributes its characters / name;
    /// - a nested `$` contributes its assembled text;
    /// - a macro call is *expanded* (structural, no firing) and its expansion
    ///   is interpolated in turn, so a text macro contributes its text;
    /// - anything else is a program, not a string, so it contributes nothing —
    ///   `$` builds text, and a computed value reaches a prompt through `->`.
    fn interpolate(&mut self, expr: &Expr, functions: &Functions) -> String {
        // Interpolation walks a whole subtree and calls itself per operand, so
        // it is a third path onto the stack. An unguarded one is as good as no
        // guard at all.
        if !self.enter() {
            return String::new();
        }
        let text = self.interpolate_inner(expr, functions);
        self.leave();
        text
    }

    fn interpolate_inner(&mut self, expr: &Expr, functions: &Functions) -> String {
        match expr {
            Expr::Prompt(text) => text.clone(),
            // A bound name contributes what it is bound to, not its own
            // spelling. This is what the specification has always said about a
            // port used as a `$` operand — "yields the received text as its
            // result" — and it is the only reading under which a binding is
            // useful, since most reuse of an answer is inside a prompt written
            // around it. An unbound symbol still contributes its name, which is
            // how a structural word reaches a composed prompt.
            // A bound name wins, so a program that binds `self` keeps its own
            // meaning and nothing written before this existed can break.
            Expr::Symbol(name) => self
                .ports
                .get(name)
                .map_or_else(|| name.clone(), Value::render),
            // Syntax contributes its text and does not run — the same rule a
            // macro's expanded body follows as a `$` operand. Canonical, so
            // what a program reads of itself is what the formatter prints and
            // the mandala draws: one text, three consumers.
            Expr::Source => crate::syntax::format(self.root),
            // A quote contributes the text of what it quotes, by the same rule,
            // and `'<>` contributes the program. Nothing fires: quoting says
            // "this is syntax, not work", and reading syntax is not work.
            // Held text contributes its characters, as its value is them.
            Expr::Quote(inner) => match inner.as_ref() {
                Expr::Source => crate::syntax::format(self.root),
                Expr::Prompt(text) => text.clone(),
                other => crate::syntax::format(other),
            },
            // A backtick contributes the text of what it fills to.
            Expr::Quasi(inner) => match inner.as_ref() {
                Expr::Source => crate::syntax::format(self.root),
                Expr::Prompt(text) => text.clone(),
                other => crate::syntax::format(&self.fill_from_scope(other)),
            },
            // Items read and renumber: the list a prompt sees is the list a
            // program would spread, one item to a line.
            Expr::Items(items) => self.items_text(items, functions),
            Expr::Concat(items) => items
                .iter()
                .map(|item| self.interpolate(item, functions))
                .collect(),
            Expr::Call { name, args } => match self.expand_call(name, args, functions) {
                Some(expanded) => self.interpolate(&expanded, functions),
                None => String::new(),
            },
            // Recall is pure — it reads the record and fires nothing — so a
            // flashback contributes its remembered text to an interpolation.
            // This is what lets a prompt be written around its own memory:
            // `($ "given what we found: " (? retry queue) " — now decide")`.
            Expr::Flashback(items) => self.recall(items, functions).0,
            Expr::ContextSearch(items) => self.search_context(items, functions).0,
            Expr::ContextSelect(items) => match self.select_context(items, functions) {
                Ok(selection) => selection.render(crate::FLASHBACK_CHARS),
                Err(message) => {
                    self.diagnose(RuntimeDiagnostic::InvalidOperate { message });
                    String::new()
                }
            },
            Expr::Model { body, .. } => self.interpolate(body, functions),
            // A quantity contributes its own figures. The plane fires nothing,
            // so reading one costs no call — the same reason a flashback and a
            // load interpolate.
            //
            // This is the crossing back. `[gematria]` and the rest carry text
            // into the numeric plane; this carries the answer out, and without
            // it a program could compute a bound and then have no way to say
            // what it was: `($ "keep it under " |(std-times 2 n)| " lines")`.
            // A quantity that will not read as one contributes nothing rather
            // than stopping the run, exactly as a refused branch does — the
            // diagnostic says which form and why.
            Expr::Numeric(items) => {
                let sequence = Expr::Compose(items.clone());
                match self.quantity(&sequence, functions) {
                    // One quantity contributes its figures; many contribute the
                    // list they are, rendered by the one formatter — so a
                    // computed vector reads in a prompt exactly as a written
                    // one does.
                    Ok(value) => value.to_string(),
                    Err(message) => {
                        self.diagnose(RuntimeDiagnostic::Quantity { message });
                        String::new()
                    }
                }
            }
            // Obtaining is a read, so it interpolates — the same reason a
            // flashback does. This is what lets `(+ (&: "./CONTEXT.md") …)`
            // frame a block with a file, and `($ "in " (&: p))` write a
            // prompt around one. Nothing fires: reading is not asking.
            Expr::Ask | Expr::Load(_) => {
                let named = match expr {
                    Expr::Load(path) => Some(self.interpolate(path, functions)),
                    _ => None,
                };
                self.run_obtain(named, functions)
                    .output
                    .map(Value::into_text)
                    .unwrap_or_default()
            }
            // Everything else contributes no text to an interpolation.
            _ => String::new(),
        }
    }

    fn select_context(
        &mut self,
        items: &[Expr],
        functions: &Functions,
    ) -> Result<crate::ContextSelection, String> {
        let mut budget = crate::ContextBudget::new(self.context_visits);
        self.select_context_budgeted(items, functions, &mut budget)
    }

    fn select_context_budgeted(
        &mut self,
        items: &[Expr],
        functions: &Functions,
        budget: &mut crate::ContextBudget,
    ) -> Result<crate::ContextSelection, String> {
        budget.claim(1)?;
        let explicit = match items.first() {
            Some(Expr::Call { name, args }) if name == "within" => {
                Some(self.context_scope_operand(args, budget)?)
            }
            _ => None,
        };
        let bound = items.first().and_then(|selector| match selector {
            Expr::Symbol(name) => self.ports.get(name).and_then(Value::as_context),
            _ => None,
        });
        let scope = if let Some(selection) = explicit {
            selection
        } else if let Some(selection) =
            bound.or_else(|| self.flow_value.as_ref().and_then(Value::as_context))
        {
            selection.clone()
        } else {
            crate::ContextSelection::all(self.record.context(), budget)?
        };
        self.select_context_items(items, &scope, functions, budget)
    }

    /// A scope assertion must never fall back to interpreting a name as a query.
    fn context_scope_operand(
        &self,
        args: &[Expr],
        budget: &mut crate::ContextBudget,
    ) -> Result<crate::ContextSelection, String> {
        let [operand] = args else {
            return Err("context `within` expects one bound tree operand".into());
        };
        budget.claim(1)?;
        let value = match operand {
            Expr::Symbol(name) => self.ports.get(name),
            Expr::Identity => self.flow_value.as_ref(),
            // Selector argument lists retain their literal call syntax.
            Expr::Call { name, args } if name == "." && args.is_empty() => self.flow_value.as_ref(),
            _ => None,
        };
        let tree = value
            .and_then(Value::as_context)
            .ok_or("context `within` requires a bound tree or incoming tree identity")?;
        budget.claim(tree.nodes().len())?;
        Ok(tree.clone())
    }

    fn select_context_items(
        &mut self,
        items: &[Expr],
        scope: &crate::ContextSelection,
        functions: &Functions,
        budget: &mut crate::ContextBudget,
    ) -> Result<crate::ContextSelection, String> {
        if !self.enter() {
            return Err("context selection nesting limit exceeded".into());
        }
        let result = (|| {
            budget.claim(1)?;
            let (selector, branches) = items
                .split_first()
                .ok_or("a context selection needs a selector")?;
            let selected = self.context_selector(selector, scope, functions, budget)?;
            if branches.is_empty() {
                return Ok(selected);
            }
            let mut result = crate::ContextSelection::default();
            for branch in branches {
                let Expr::ContextSelect(nested) = branch else {
                    return Err("context branches must use `< selector ... >`".into());
                };
                let child = self.select_context_items(nested, &selected, functions, budget)?;
                result = result.union(&child, budget)?;
            }
            Ok(result)
        })();
        self.leave();
        result
    }

    fn context_text(
        &mut self,
        expr: &Expr,
        functions: &Functions,
        budget: &mut crate::ContextBudget,
    ) -> Result<String, String> {
        if !self.enter() {
            return Err("context selector nesting limit exceeded".into());
        }
        let result = (|| {
            budget.claim(1)?;
            match expr {
                Expr::Prompt(text) => {
                    budget.claim(text.len())?;
                    Ok(text.clone())
                }
                Expr::Symbol(name) => match self.ports.get(name) {
                    Some(Value::Text(text)) => {
                        budget.claim(text.len())?;
                        Ok(text.clone())
                    }
                    Some(_) => {
                        Err("this context selector needs text, not a tree or syntax value".into())
                    }
                    None => {
                        budget.claim(name.len())?;
                        Ok(name.clone())
                    }
                },
                Expr::Concat(parts) => {
                    let mut text = String::new();
                    for part in parts {
                        text.push_str(&self.context_text(part, functions, budget)?);
                    }
                    Ok(text)
                }
                Expr::Call { name, args } => {
                    let expanded = self
                        .expand_call(name, args, functions)
                        .ok_or("context selector did not expand")?;
                    self.context_text(&expanded, functions, budget)
                }
                _ => Err(
                    "context text selectors accept literals, bound text, `$`, and text macros"
                        .into(),
                ),
            }
        })();
        self.leave();
        result
    }

    fn context_selector(
        &mut self,
        selector: &Expr,
        scope: &crate::ContextSelection,
        functions: &Functions,
        budget: &mut crate::ContextBudget,
    ) -> Result<crate::ContextSelection, String> {
        budget.claim(1)?;
        match selector {
            Expr::Call { name, args } if name == "within" => {
                let tree = self.context_scope_operand(args, budget)?;
                if scope == &tree {
                    Ok(tree)
                } else {
                    scope.intersection(&tree, budget)
                }
            }
            Expr::Identity => Ok(scope.clone()),
            Expr::Symbol(name) if name == "." => Ok(scope.clone()),
            Expr::Symbol(name) if self.ports.get(name).and_then(Value::as_context).is_some() => {
                let selected = self.ports[name].as_context().expect("checked above");
                if scope == selected {
                    Ok(scope.clone())
                } else {
                    scope.intersection(selected, budget)
                }
            }
            Expr::Call { name, args }
                if matches!(
                    name.as_str(),
                    "children" | "parent" | "charge" | "span" | "origin" | "take"
                ) =>
            {
                let expected = match name.as_str() {
                    "children" | "parent" => 0,
                    "charge" | "span" => 2,
                    _ => 1,
                };
                if args.len() != expected {
                    return Err(format!("context `{name}` expects {expected} operands"));
                }
                let mut arguments = Vec::new();
                for arg in args {
                    arguments.push(self.context_text(arg, functions, budget)?);
                }
                let number = |index: usize| -> Result<u64, String> {
                    arguments[index]
                        .parse()
                        .map_err(|_| format!("context `{name}` needs nonnegative integer bounds"))
                };
                match name.as_str() {
                    "children" => scope.children(budget),
                    "parent" => scope.parents(budget),
                    "charge" => scope.by_charge(number(0)?, number(1)?, budget),
                    "span" => scope.by_span(
                        usize::try_from(number(0)?).map_err(|_| "context span is too large")?,
                        usize::try_from(number(1)?).map_err(|_| "context span is too large")?,
                        budget,
                    ),
                    "take" => Ok(scope.take(
                        usize::try_from(number(0)?).map_err(|_| "context count is too large")?,
                    )),
                    "origin" => {
                        use crate::ContextOrigin;
                        let origin = match arguments[0].as_str() {
                            "source" => ContextOrigin::Source,
                            "input" => ContextOrigin::Input,
                            "prompt" => ContextOrigin::Prompt,
                            "output" => ContextOrigin::Output,
                            "imagined-output" => ContextOrigin::ImaginedOutput,
                            "refusal" => ContextOrigin::Refusal,
                            "diagnostic" => ContextOrigin::Diagnostic,
                            "trace" => ContextOrigin::Trace,
                            "chat-user" => ContextOrigin::ChatUser,
                            "chat-assistant" => ContextOrigin::ChatAssistant,
                            other => return Err(format!("unknown context origin `{other}`")),
                        };
                        scope.by_origin(origin, budget)
                    }
                    _ => unreachable!(),
                }
            }
            Expr::Call { name, args } => {
                if !self.enter() {
                    return Err("context selector nesting limit exceeded".into());
                }
                let result = match self.expand_call(name, args, functions) {
                    Some(expanded) => self.context_selector(&expanded, scope, functions, budget),
                    None => Err("context selector did not expand".into()),
                };
                self.leave();
                result
            }
            _ => {
                let query = self.context_text(selector, functions, budget)?;
                scope.matching(&query, budget)
            }
        }
    }

    /// Search archived tokens without promoting retrieved text to evidence.
    fn search_context(&mut self, items: &[Expr], functions: &Functions) -> (String, String) {
        let topic: String = items
            .iter()
            .map(|item| self.interpolate(item, functions))
            .collect();
        let text = self
            .record
            .context()
            .search_text(&topic, 8, crate::eval::FLASHBACK_CHARS);
        (text, topic)
    }

    /// Resolve a flashback: build its topic exactly as `$` builds a string,
    /// then answer with what the record already holds. Returns the recalled
    /// text (empty when nothing was remembered) and the topic, for the trace.
    ///
    /// Nothing fires and nothing is appended to the record. A flashback is a
    /// read, so it costs zero calls — which is what preserves the language's
    /// invariant that one written occurrence is one execution.
    fn recall(&mut self, items: &[Expr], functions: &Functions) -> (String, String) {
        let topic: String = items
            .iter()
            .map(|item| self.interpolate(item, functions))
            .collect();
        let found = self.record.recall(
            &topic,
            crate::eval::FLASHBACK_LINES,
            crate::eval::FLASHBACK_CHARS,
        );
        (
            found.text_within(self.record, crate::eval::FLASHBACK_CHARS),
            topic,
        )
    }

    /// Run one form, iterating through tail positions instead of recursing.
    ///
    /// Three forms hand their result straight back to their caller with no work
    /// left to do: a macro call answers with its expansion, a `%` answers with
    /// the branch it selected, and a `=` answers with its body. Written as
    /// ordinary Rust recursion, each of those cost a stack frame per round of a
    /// loop — and since a Rebis loop IS a macro calling itself through a gate,
    /// the language's iteration depth was bounded by the host's stack. That is
    /// what `MAX_MACRO_EXPANSIONS` was really protecting, and its own comment
    /// says so.
    ///
    /// Here those three are a loop. What each contributes before its tail — the
    /// expansion, the condition, the bound value — still runs by ordinary
    /// recursion, because that part is not in tail position and is bounded by
    /// how deeply a program is *written* rather than by how long it runs. Only
    /// the tail continues around.
    ///
    /// A binding has work to do after its body, so it cannot simply jump: its
    /// restore is pushed onto a stack and performed when the trampoline lands.
    /// That is the difference between a tail call and a jump, and eliding it
    /// would leak every loop's bindings into the scope that follows it.
    #[allow(clippy::too_many_lines)]
    /// Spread any `,list` operand into the elements it holds.
    ///
    /// `,` means *a list goes here* wherever it is written. In a parameter list
    /// it GATHERS arguments into one; at a call site or a fold it SPREADS one
    /// back into many. Same glyph, same meaning, direction decided by position
    /// — which is how the operators read across planes too.
    ///
    /// This is `apply`. `(f ,xs)` calls `f` with the elements of `xs` as its
    /// arguments, and `([sum] ,xs)` folds over them, so a macro written for
    /// three things works on a list of three without knowing where it came
    /// from.
    ///
    /// An unquote of something that is not a list is left exactly as it is:
    /// after macro expansion a bare `,x` should not normally survive, and
    /// silently dropping one would hide the mistake.
    fn spread(&self, operands: &[Expr]) -> Vec<Expr> {
        if !operands.iter().any(|item| matches!(item, Expr::Unquote(_))) {
            return operands.to_vec();
        }
        let mut out = Vec::with_capacity(operands.len());
        for operand in operands {
            match operand {
                Expr::Unquote(inner) => match self.list_operand(inner) {
                    Some(items) => out.extend(items),
                    None => out.push(operand.clone()),
                },
                other => out.push(other.clone()),
            }
        }
        out
    }

    /// Spread for a FOLD, where a list operand is its elements even without a
    /// written `,`.
    ///
    /// `[M]` converges many into one, and given a list the many is what the
    /// list holds — so `([sum] '(2 4 9))` is fifteen. At a call site the
    /// comma stays required, because there a list is usually one argument and
    /// guessing would take that away.
    fn spread_branches(&self, operands: &[Expr]) -> Vec<Expr> {
        let mut out = Vec::with_capacity(operands.len());
        for operand in operands {
            let inner = match operand {
                Expr::Unquote(inner) => inner.as_ref(),
                other => other,
            };
            match self.list_operand(inner) {
                // A spread element stands where it would have been written, so
                // it reads as written there: `(worker x)` in branch position is
                // a call. A list is stored unapplied — `'(1 2 3)` must not call
                // `1` — and this is the one place its elements become branches,
                // so this is where the application reading is restored.
                Some(items) => out.extend(items.into_iter().map(normalize)),
                None => out.push(operand.clone()),
            }
        }
        out
    }

    /// The list an operand denotes, if it denotes one — without running it.
    ///
    /// `$` interpolates its operands rather than executing them, and that is
    /// load-bearing: a text constant is a macro whose body is a prompt, and `$`
    /// reads it without firing. So the syntax reading has to be decidable from
    /// the form itself plus what names are bound, never by evaluating.
    ///
    /// Two ways an operand denotes a list: it is written as one (`'(…)`), or it
    /// is a name standing for one. Anything else — a prompt, a call, a fold —
    /// is not, and `$` falls back to assembling text, which is what it has
    /// always done.
    fn list_operand(&self, expr: &Expr) -> Option<Vec<Expr>> {
        let syntax = match expr {
            Expr::Quote(inner) => match inner.as_ref() {
                Expr::Source => self.root.clone(),
                other => other.clone(),
            },
            Expr::Quasi(inner) => self.fill_from_scope(inner),
            // `?#` denotes a list without running anything, so it can be
            // spread where it is written — when what it reads is plain text or
            // a name. Anything that would have to be interpolated through a
            // macro is bound with `=` first, which runs it once.
            Expr::Items(items) => {
                let mut text = String::new();
                for item in items {
                    match item {
                        Expr::Prompt(part) => text.push_str(part),
                        Expr::Quote(inner) => match inner.as_ref() {
                            Expr::Prompt(part) => text.push_str(part),
                            _ => return None,
                        },
                        Expr::Symbol(name) => match self.ports.get(name) {
                            Some(value) => text.push_str(&value.render()),
                            None => text.push_str(name),
                        },
                        _ => return None,
                    }
                }
                return Some(read_items(&text).into_iter().map(held).collect());
            }
            Expr::Symbol(name) => match self.ports.get(name)? {
                Value::Syntax(program) => program.as_ref().clone(),
                Value::Text(_) | Value::Context(_) => return None,
            },
            _ => return None,
        };
        match syntax {
            // A sequence is a list. Anything else is one program, not a list of
            // them, and appending to it would be a guess.
            Expr::Compose(items) => Some(items),
            _ => None,
        }
    }

    // The four forms below are written as methods of their own, and kept out
    // of line, for the reason `Value` is boxed: every form that recurses does
    // so through `run_form`, so each byte its frame holds is multiplied by the
    // nesting depth, and `(-> <> "…")` recursing to the expansion budget has
    // to fit on the smallest stack a host is likely to give.

    /// `{ … }` — an imaginary space. Out of line for the same reason as
    /// `run_closing_forms`: it holds a snapshot of the record, and `run_form`'s
    /// frame is paid once per level of nesting.
    #[inline(never)]
    fn run_imaginary(
        &mut self,
        expr: &Expr,
        items: &[Expr],
        abstraction: usize,
        input: Option<&str>,
        functions: &Functions,
    ) -> NodeResult {
        let snapshot = self.record.clone();
        let dreams = self.kept.len();
        // What earlier spaces marked is readable here, and only here.
        // This is what keeps a space from being amnesiac: without it,
        // three explorations of one subject explore the same dead
        // ends three times, because the record that would have told
        // the second one is exactly the record a space discards.
        //
        // Injected into the working copy, which is thrown away on the
        // way out, so the plane never becomes real evidence. Lines
        // already present are skipped: a nested space inherits its
        // parent's working record, which may already hold them.
        for line in &self.imagined {
            if !self.record.holds(line) {
                self.record.append_evidence(line);
            }
        }
        let marks = self.staged.len();
        self.imaginary += 1;
        let result = self.run_compose(expr, items, abstraction, input, functions);
        self.imaginary -= 1;
        // A space is the boundary a `</>` inside it closes: what it
        // closed with is the space's answer, and the space's own
        // continuation runs as usual.
        let result = match self.closing.take() {
            Some(closed) => NodeResult {
                concept: result.concept,
                output: closed,
            },
            None => result,
        };
        // Archive every observed output, with imaginary provenance, while
        // restoring the calculus's accepted evidence exactly as before.
        let context = std::mem::take(self.record.context_mut());
        *self.record = snapshot;
        *self.record.context_mut() = context;
        // A dream inside a space cannot reach the run: a mark made in
        // something that did not happen must not outlive the run it
        // did not happen in. It reaches the PLANE instead, committed
        // here rather than when it was made, so the space that made it
        // cannot read it back and double it — its own record already
        // holds that answer.
        self.kept.truncate(dreams);
        let committed: Vec<String> = self.staged.drain(marks..).collect();
        // An enclosing space is still open, and it read the plane when
        // IT opened — before this space existed. Without this it would
        // be the one place unable to see its own child's finding,
        // while a later sibling saw it. Injecting here makes the rule
        // uniform: a mark is readable by everything imaginary that
        // runs after the space that made it closed.
        if self.imaginary > 0 {
            for line in &committed {
                if !self.record.holds(line) {
                    self.record.append_evidence(line);
                }
            }
        }
        self.imagined.extend(committed);
        if let Some(answer) = result.text() {
            if !answer.trim().eq_ignore_ascii_case("nothing") {
                self.record.append_evidence(&answer);
                let origin = if self.imaginary == 0 {
                    crate::ContextOrigin::Output
                } else {
                    crate::ContextOrigin::ImaginedOutput
                };
                self.record.context_mut().append(origin, &answer);
            }
        }
        result
    }

    /// Dispatch for held text and the four forms that close the language's
    /// control and data gaps.
    ///
    /// One call site in `run_form` rather than five, and never inlined: every
    /// form that recurses does so through `run_form`, an unoptimised build
    /// gives each arm's temporaries a stack slot of their own, and each byte
    /// of that frame is multiplied by the nesting depth — `(-> <> "…")` has to
    /// reach the nesting limit on the smallest stack a host is likely to give.
    #[inline(never)]
    fn run_closing_forms(
        &mut self,
        expr: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        match expr {
            Expr::Quote(inner) => match inner.as_ref() {
                Expr::Prompt(text) => self.run_held(expr, text, abstraction),
                _ => silent(eval(expr, self.record)),
            },
            Expr::Quasi(inner) => self.run_quasi(expr, inner),
            Expr::Close(items) => self.run_close(expr, items, abstraction, input, functions),
            Expr::Rescue { body, fallback } => {
                self.run_rescue(body, fallback, abstraction, input, functions)
            }
            Expr::Items(items) => self.run_items(expr, items, abstraction, functions),
            _ => silent(eval(expr, self.record)),
        }
    }

    /// `(?# A …)` interpolated: the items renumbered one per line, so the list a
    /// prompt sees is the list a program would spread.
    #[inline(never)]
    fn items_text(&mut self, items: &[Expr], functions: &Functions) -> String {
        let text: String = items
            .iter()
            .map(|item| self.interpolate(item, functions))
            .collect();
        read_items(&text)
            .iter()
            .enumerate()
            .map(|(index, item)| format!("{}. {item}", index + 1))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `'"…"` executed: held text answers its characters, traced like a bound
    /// name so a mediator over held items reads them as `RESULT` blocks.
    #[inline(never)]
    fn run_held(&mut self, expr: &Expr, text: &str, abstraction: usize) -> NodeResult {
        self.trace.push(Firing {
            agent: format!("' held text · abstraction {abstraction}"),
            prompt: String::new(),
            answer: Some(text.to_string()),
            abstraction,
        });
        NodeResult::spoke(eval(expr, self.record), text)
    }

    /// `` `A `` executed: syntax with its holes filled from the names in scope.
    #[inline(never)]
    fn run_quasi(&mut self, expr: &Expr, inner: &Expr) -> NodeResult {
        let filled = match inner {
            Expr::Source => self.root.clone(),
            other => self.fill_from_scope(other),
        };
        NodeResult {
            concept: eval(expr, self.record),
            output: Some(Value::syntax(filled)),
        }
    }

    /// `(</> A …)`: run the operands as a group would, then close the boundary
    /// with their answer. The boundary takes the value; this form's own answer
    /// is only what a caller mid-unwind would see, and nothing reads it.
    #[inline(never)]
    fn run_close(
        &mut self,
        expr: &Expr,
        items: &[Expr],
        abstraction: usize,
        input: Option<&str>,
        functions: &Functions,
    ) -> NodeResult {
        let result = if items.is_empty() {
            silent(eval(expr, self.record))
        } else {
            self.run_compose(expr, items, abstraction, input, functions)
        };
        // An inner close already won; this one never ran to its end.
        if self.closing.is_none() {
            self.emit(ExecutionEvent::Closed {
                answer: result.output.as_ref().map(Value::render),
            });
            self.closing = Some(result.output.clone());
        }
        result
    }

    /// `(%? A B)`: A, or B given A's failure.
    #[inline(never)]
    fn run_rescue(
        &mut self,
        body: &Expr,
        fallback: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        let mark = self.diagnostics.len();
        self.emit(ExecutionEvent::AttemptStarted);
        let attempt = self.run_node(body, abstraction, input, functions);
        // A close or a refused invariant is not a failure to repair: both are
        // the program meaning to stop.
        if self.closing.is_some() || self.broken {
            self.emit(ExecutionEvent::AttemptKept);
            return attempt;
        }
        let answered = attempt.output.as_ref().is_some_and(|value| match value {
            Value::Text(text) => {
                let text = text.trim();
                !text.is_empty() && !text.eq_ignore_ascii_case("nothing")
            }
            Value::Syntax(_) | Value::Context(_) => true,
        });
        if answered {
            self.emit(ExecutionEvent::AttemptKept);
            return attempt;
        }
        let caught: Vec<String> = self
            .diagnostics
            .drain(mark..)
            .map(|diagnostic| diagnostic.to_string())
            .collect();
        self.emit(ExecutionEvent::Rescued {
            diagnostics: caught.clone(),
        });
        // With a diagnostic, the repair reads what went wrong. Without one the
        // attempt simply declined, and the repair receives what the attempt was
        // given — so `(%? (.) seed)` reads "the value I was handed, or the seed"
        // with no text of the runtime's own appended to the seed's prompt.
        if caught.is_empty() {
            return self.run_node(fallback, abstraction, input, functions);
        }
        let failure = caught.join("\n");
        self.run_node(fallback, abstraction, Some(&failure), functions)
    }

    /// `(?# A …)`: the items of an answer, as a list of held text. Traced like
    /// a flashback — a read, with no prompt and no cost.
    #[inline(never)]
    fn run_items(
        &mut self,
        expr: &Expr,
        items: &[Expr],
        abstraction: usize,
        functions: &Functions,
    ) -> NodeResult {
        let text: String = items
            .iter()
            .map(|item| self.interpolate(item, functions))
            .collect();
        let found = read_items(&text);
        let value = Value::syntax(Expr::Compose(found.into_iter().map(held).collect()));
        let firing = Firing {
            agent: format!("?# items · abstraction {abstraction}"),
            prompt: String::new(),
            answer: Some(value.render()),
            abstraction,
        };
        self.emit(ExecutionEvent::PromptFinished(firing.clone()));
        self.trace.push(firing);
        NodeResult {
            concept: eval(expr, self.record),
            output: Some(value),
        }
    }

    /// Fill a backtick's holes from the names in scope.
    ///
    /// Syntax splices as itself. Text arrives as held text `'"…"` — it may
    /// fill a hole, and it never becomes structure. A name bound to nothing
    /// stays a hole.
    fn fill_from_scope(&self, expr: &Expr) -> Expr {
        let bindings: BTreeMap<String, Expr> = self
            .ports
            .iter()
            .map(|(name, value)| {
                let hole = match value {
                    Value::Syntax(program) => program.as_ref().clone(),
                    Value::Text(text) => held(text.clone()),
                    Value::Context(selection) => held(selection.render(crate::FLASHBACK_CHARS)),
                };
                (name.clone(), hole)
            })
            .collect();
        fill_holes(expr, &bindings)
    }

    /// The model a `,name` route resolves to.
    ///
    /// Routing decides WHERE a firing goes, never whether one happens, so
    /// letting a run choose costs nothing in readable firings — the count is
    /// still exactly what is written. What it does cost is that the page no
    /// longer says which model runs a subtree, so the choice is emitted as an
    /// event: the trace answers what the source no longer can.
    ///
    /// A name standing for nothing, or for something that is not a usable
    /// selector, refuses. Routing silently to a model nobody named is how a run
    /// bills an expensive backend without anyone having chosen it.
    /// The rung `(: ,name …)` asked for, or `None` with a diagnostic.
    ///
    /// The twin of [`Self::routed_to`], and declining for the same reasons: an
    /// unbound name and a value that names no rung are both the program's
    /// mistake rather than the host's, and neither is worth ending a run over.
    /// Unlike a route there is nothing to sanction — the four rungs are the
    /// language's, not a backend nobody agreed to pay for.
    fn effort_named(&mut self, name: &str) -> Option<Effort> {
        let Some(value) = self.ports.get(name) else {
            self.diagnose(RuntimeDiagnostic::UnboundValue {
                name: crate::syntax::source_name(name).to_string(),
            });
            return None;
        };
        let wanted = value.render();
        match Effort::try_from(wanted.trim()) {
            Ok(level) => Some(level),
            Err(error) => {
                self.diagnose(RuntimeDiagnostic::Quantity {
                    message: format!(
                        "`{}` stands for {wanted:?}, which is not an effort — {error}",
                        crate::syntax::source_name(name)
                    ),
                });
                None
            }
        }
    }

    fn routed_to(&mut self, name: &str) -> Option<ModelSelector> {
        let Some(value) = self.ports.get(name) else {
            self.diagnose(RuntimeDiagnostic::UnboundValue {
                name: crate::syntax::source_name(name).to_string(),
            });
            return None;
        };
        let wanted = value.render();
        match ModelSelector::try_from(wanted.trim()) {
            Ok(selector) if !selector.as_str().starts_with(',') => {
                // The host has the last word on a model the RUN chose. A
                // written selector is never asked about — that one is a
                // person's decision.
                if !self.oracle.as_dyn().permits_model(selector.as_str()) {
                    self.diagnose(RuntimeDiagnostic::ModelRefused {
                        name: crate::syntax::source_name(name).to_string(),
                        selector: selector.as_str().to_string(),
                    });
                    return None;
                }
                self.emit(ExecutionEvent::ModelRouted {
                    name: crate::syntax::source_name(name).to_string(),
                    selector: selector.as_str().to_string(),
                });
                Some(selector)
            }
            _ => {
                self.diagnose(RuntimeDiagnostic::Quantity {
                    message: format!(
                        "`{}` stands for {wanted:?}, which is not a model selector",
                        crate::syntax::source_name(name)
                    ),
                });
                None
            }
        }
    }

    /// Claim one interpreter frame, or report that there are none left.
    ///
    /// Every path that recurses on the Rust stack goes through here: the
    /// interpreter proper, the numeric evaluator, and interpolation. Guarding
    /// one of the three is worth nothing — a program simply overflows through
    /// whichever is unguarded, which is what `|(std-fold-times …)|` did at a
    /// depth the interpreter's own guard would have caught.
    fn enter(&mut self) -> bool {
        if self.nesting >= self.nesting_limit {
            self.diagnose(RuntimeDiagnostic::NestingLimit {
                limit: self.nesting_limit,
            });
            return false;
        }
        self.nesting += 1;
        true
    }

    fn leave(&mut self) {
        self.nesting -= 1;
    }

    /// Depth accounting around the interpreter proper.
    ///
    /// A program that nests past the limit gets a diagnostic and an answer of
    /// nothing, which is what every other exhausted budget does. Aborting the
    /// process was the alternative, and a language whose pitch is an auditable
    /// run cannot end one with `fatal runtime error`.
    fn run_node(
        &mut self,
        expr: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        if !self.enter() {
            return silent(eval(expr, self.record));
        }
        let mut result = self.run_node_inner(expr, abstraction, input, functions);
        self.leave();
        self.enforce_budget(expr, &mut result);
        result
    }

    /// `(_ f A B MAX)`'s runtime half: `typecheck` cannot know how long an
    /// answer will be before one exists, so a declared character budget is
    /// checked here, once `expr`'s own call has resolved to a value.
    ///
    /// A violation does not truncate the answer — this codebase never
    /// guesses at what a caller did not ask for (`[round]`'s docs, this
    /// module's own `category` gate, `borrow.rs`'s "an unknown contributes
    /// an unknown, never a guess"), and silently cutting a model's own words
    /// is exactly that kind of guess, made worse by how it can land mid-word
    /// or mid-token. Instead the call's answer becomes nothing — the same
    /// "declined" reading `=` already gives an unbound value — and the
    /// violation is reported, so a caller who wants a shorter answer INSTEAD
    /// of a declined one reaches for `std-bounded` (`std/assurance.rebis`),
    /// which revises in the caller's own words rather than mutilating text.
    fn enforce_budget(&mut self, expr: &Expr, result: &mut NodeResult) {
        let Expr::Call { name, .. } = expr else {
            return;
        };
        let Some(max_chars) = self.signatures.get(name).and_then(|sig| sig.max_chars) else {
            return;
        };
        let Some(Value::Text(text)) = &result.output else {
            return;
        };
        let actual_chars = text.chars().count();
        if actual_chars <= max_chars {
            return;
        }
        self.diagnose(RuntimeDiagnostic::OverBudget {
            name: name.clone(),
            max_chars,
            actual_chars,
        });
        result.output = None;
    }

    // The interpreter proper: one match over every executable form, plus the
    // tail trampoline. Exhaustive by design, like `substitute` and `freshen` —
    // the length tracks the language.
    #[allow(clippy::too_many_lines)]
    fn run_node_inner(
        &mut self,
        expr: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        // Borrowed until the first tail step, which is the common case: a form
        // that is not a tail form never allocates here at all.
        // Once a rule has refused an edge, the rest of its scope does not run.
        // Checked here rather than at each form: this is the one door every
        // form goes through.
        if self.broken || self.closing.is_some() {
            return silent(eval(expr, self.record));
        }
        let mut here;
        let mut current = expr;
        let mut restores: Vec<(String, Option<Value>)> = Vec::new();
        let mut depth = abstraction;
        let result = loop {
            match current {
                Expr::Call { name, .. } if name == "__" => {
                    break self.run_categorical(current);
                }
                Expr::Call { name, args } => {
                    let Some(expanded) = self.expand_call(name, args, functions) else {
                        break silent(eval(current, self.record));
                    };
                    here = Some(expanded);
                }
                Expr::Conditional {
                    condition,
                    when_yes,
                    when_no,
                } => {
                    let answer = self.run_node(condition, depth + 1, input, functions);
                    // The gate READS a verdict out of the answer rather than
                    // demanding the answer be nothing else — see
                    // `crate::eval::gate_answer`. An answer that carries no
                    // verdict, or two, is a diagnostic and runs nothing.
                    let decision = match answer.text().as_deref().map(crate::eval::gate_answer) {
                        Some(crate::eval::GateAnswer::One) => true,
                        Some(crate::eval::GateAnswer::Zero) => false,
                        Some(crate::eval::GateAnswer::Ambiguous) => {
                            self.diagnose(RuntimeDiagnostic::AmbiguousCondition {
                                value: answer.text().unwrap_or_default(),
                            });
                            break silent(eval(current, self.record));
                        }
                        _ => {
                            self.diagnose(RuntimeDiagnostic::InvalidCondition {
                                value: answer.text(),
                            });
                            break silent(eval(current, self.record));
                        }
                    };
                    self.emit(ExecutionEvent::BranchSelected { decision });
                    depth += 1;
                    here = Some(if decision {
                        when_yes.as_ref().clone()
                    } else {
                        when_no.as_ref().clone()
                    });
                }
                Expr::Bind { name, value, body } => {
                    // The host is told what the value will be called, so an ask
                    // can name what it wants. See `Inlet::ask`.
                    let asked = self.awaiting.replace(name.clone());
                    let diagnostic_start = self.diagnostics.len();
                    let bound = self.run_node(value, depth, input, functions);
                    self.awaiting = asked;
                    // Invalid structural operations (including failed context
                    // selection) are errors, not absent evidence. Do not let
                    // a dependent worker run against an empty substitute.
                    if bound.output.is_none()
                        && self.diagnostics[diagnostic_start..]
                            .iter()
                            .any(|diagnostic| {
                                matches!(diagnostic, RuntimeDiagnostic::InvalidOperate { .. })
                            })
                    {
                        break bound;
                    }
                    // A value that declined binds the name to NOTHING, rather
                    // than leaving it unbound. The difference matters: an
                    // unbound name contributes its own spelling, so a body that
                    // asks whether its value said anything would be judging the
                    // word it chose for the name. Bound to nothing, the same
                    // body reads an empty answer and can act on it — which is
                    // how a cache is written (std/correspondence's std-memo:
                    // recall, and pay for the work only when nothing came
                    // back). The decline is still reported; it is information,
                    // not a failure.
                    // The VALUE, not a rendering of it. A name bound to
                    // syntax has to still be syntax when the body reads it —
                    // otherwise `(= p '(…) (p))` binds a picture of a program
                    // and there is nothing left to run.
                    let answer = bound.output.filter(|answer| match answer {
                        Value::Text(text) => !text.trim().eq_ignore_ascii_case("nothing"),
                        // Syntax never declines: a program is not an answer
                        // that could have said `nothing`.
                        Value::Syntax(_) | Value::Context(_) => true,
                    });
                    match &answer {
                        // Both carry the name AS WRITTEN. A binding that came
                        // from a macro's own body has a hygiene mark on it, and
                        // the mark is machinery — it must never reach a trace,
                        // a diagnostic, or a record that someone is reading.
                        Some(answer) => self.emit(ExecutionEvent::ValueBound {
                            name: crate::syntax::source_name(name).to_string(),
                            value: answer.render(),
                        }),
                        None => self.diagnose(RuntimeDiagnostic::UnboundValue {
                            name: crate::syntax::source_name(name).to_string(),
                        }),
                    }
                    let answer = answer.unwrap_or_else(|| Value::text(String::new()));
                    restores.push((name.clone(), self.ports.insert(name.clone(), answer)));
                    here = Some(body.as_ref().clone());
                }
                // Both hand a PROGRAM straight back with nothing left to do,
                // which is what a tail form IS — and both are the shape a
                // whole-program loop is built from, so recursing here bounded
                // iteration by the host's stack: `("work" <>)` overflowed
                // before this arm existed. The spec is explicit that tail
                // position takes no depth limit beyond the stated budgets.
                Expr::Source => {
                    // The expansion budget still guards NON-TERMINATION: a
                    // cycle that fires nothing would otherwise spin forever at
                    // no cost. What bounds a loop that does work is the
                    // model-call budget, which counts the work — exactly the
                    // division the specification draws.
                    let Some(remaining) = claim(&self.budgets.expansions) else {
                        self.diagnose(RuntimeDiagnostic::ExpansionLimit {
                            name: "<>".to_string(),
                            limit: self.expansion_limit,
                        });
                        break silent(eval(current, self.record));
                    };
                    self.emit(ExecutionEvent::MacroExpanded {
                        name: "<>".to_string(),
                        remaining,
                    });
                    // The root outlives this loop, so re-entering costs no
                    // clone. Every other tail step owns its successor only
                    // because it has just built one.
                    current = self.root;
                    continue;
                }
                Expr::Meta(items) => {
                    let Some(remaining) = claim(&self.budgets.expansions) else {
                        self.diagnose(RuntimeDiagnostic::ExpansionLimit {
                            name: "><".to_string(),
                            limit: self.expansion_limit,
                        });
                        break silent(eval(current, self.record));
                    };
                    // An optional context selector as the FIRST operand
                    // chooses what authoring context this firing gets;
                    // anything else, including no marker at all, keeps the
                    // full context every `><` has always had. Three shapes:
                    // `:minimal` and `:full` are the two named presets; a
                    // quoted list of prompts naming forms — `'("->" "%")` —
                    // is the graph, assembled from exactly those forms and
                    // no others. A symbol or a quote was never meaningful
                    // here before this (their content would simply have
                    // been interpolated as itself), so recognising these
                    // takes nothing away from a program that used one as
                    // ordinary content by accident — vanishingly unlikely
                    // for a leading `:minimal`/`:full` or a leading quoted
                    // list of form names, and if it happens the operand is
                    // still interpolated, just under the context it named.
                    let (context, operands): (String, &[Expr]) = match items.first() {
                        Some(Expr::Symbol(name)) if name == ":minimal" => {
                            (META_AUTHORING_CONTEXT_MINIMAL.to_string(), &items[1..])
                        }
                        Some(Expr::Symbol(name)) if name == ":full" => {
                            (META_AUTHORING_CONTEXT.to_string(), &items[1..])
                        }
                        Some(first) if quoted_form_names(first).is_some() => (
                            scoped_authoring_context(
                                &quoted_form_names(first).expect("checked above"),
                            ),
                            &items[1..],
                        ),
                        _ => (META_AUTHORING_CONTEXT.to_string(), items.as_slice()),
                    };
                    let word: String = operands
                        .iter()
                        .map(|item| self.interpolate(item, functions))
                        .collect();
                    let request = format!("{context}\n\nREQUEST:\n{word}");
                    let Some(written) = self.scout(&request, depth, input) else {
                        break silent(eval(current, self.record));
                    };
                    match crate::syntax::parse(&written) {
                        Ok(program) => {
                            self.emit(ExecutionEvent::MacroExpanded {
                                name: "><".to_string(),
                                remaining,
                            });
                            here = Some(program);
                        }
                        // Never a silent skip: a generator that wrote nonsense
                        // and one that legitimately declined are different
                        // runs, and nothing downstream could tell them apart.
                        Err(error) => {
                            self.diagnose(RuntimeDiagnostic::GeneratedSyntax {
                                message: error.to_string(),
                                source: written,
                            });
                            break silent(eval(current, self.record));
                        }
                    }
                }
                other => break self.run_form(other, depth, input, functions),
            }
            current = here
                .as_ref()
                .expect("a tail step always sets its successor");
        };
        // Innermost first, so a name shadowed twice comes back to what it was.
        for (name, previous) in restores.into_iter().rev() {
            match previous {
                Some(prior) => self.ports.insert(name, prior),
                None => self.ports.remove(&name),
            };
        }
        result
    }

    // Keep kernel temporaries out of the interpreter's recursive frame.
    fn run_categorical(&mut self, expr: &Expr) -> NodeResult {
        match crate::category::normalize_with_aliases(expr, self.categorical_aliases) {
            Ok(normal) => NodeResult {
                concept: eval(expr, self.record),
                output: Some(Value::syntax(normal)),
            },
            Err(problem) => {
                self.diagnose(RuntimeDiagnostic::TypeMismatch {
                    message: problem.message,
                });
                silent(eval(expr, self.record))
            }
        }
    }

    /// Every form that is not a tail form.
    ///
    /// One arm per form, which is what puts it over the line limit: splitting
    /// it would scatter a single dispatch over helpers with one caller each and
    /// hide which forms are handled where.
    #[allow(clippy::too_many_lines)]
    fn run_form(
        &mut self,
        expr: &Expr,
        abstraction: usize,
        input: Option<&str>,
        functions: &mut Functions,
    ) -> NodeResult {
        match expr {
            Expr::Model { selector, body } => {
                // `,name` is a selector a run decides: the model is whatever
                // the name stands for. Everything else is the model written on
                // the page, exactly as before.
                let chosen = match selector.as_str().strip_prefix(',') {
                    None => Some(selector.clone()),
                    Some(name) => self.routed_to(name),
                };
                let Some(chosen) = chosen else {
                    return silent(eval(expr, self.record));
                };
                let previous = self.model.replace(chosen);
                let result = self.run_node(body, abstraction, input, functions);
                self.model = previous;
                result
            }
            // `(' block)`: ask the host to recall, else run the block as its own
            // teacher and show the host what it answered. The function is named
            // by the block's canonical source (after expansion), the argument is
            // the routed input. Nothing here fires a model: a recall is the
            // host's, and a taught call fires exactly the block's own prompts.
            Expr::Learn(body) => {
                let model = crate::ModelGraph::of(body);
                let graph = model.to_sexp();
                let (source, function) = (&model.source, &model.function);
                let scope = self.scope.clone();
                let call = crate::LearnCall {
                    function,
                    source,
                    input,
                    scope: &scope,
                    graph: &graph,
                };
                let recalled = match self.oracle.as_dyn().try_recall(call) {
                    Ok(answer) => answer,
                    Err(message) => {
                        self.diagnose(RuntimeDiagnostic::OracleFailure { message });
                        None
                    }
                };
                if let Some(answer) = recalled {
                    // Into the record exactly as the block's own answer would go.
                    self.record.append_evidence(&answer);
                    let origin = if self.imaginary == 0 {
                        crate::ContextOrigin::Output
                    } else {
                        crate::ContextOrigin::ImaginedOutput
                    };
                    self.record.context_mut().append(origin, &answer);
                    self.emit(ExecutionEvent::LearnRecalled {
                        function: function.clone(),
                        input: input.map(str::to_string),
                        answer: answer.clone(),
                    });
                    return NodeResult {
                        concept: eval(body, self.record),
                        output: Some(Value::text(answer)),
                    };
                }
                let fired_before = self.trace.len();
                let result = self.run_node(body, abstraction, input, functions);
                if let Some(output) = &result.output {
                    let answer = output.render();
                    let nodes = node_answers(&model, &self.trace[fired_before..]);
                    self.oracle.as_dyn().observe_trace(call, &answer, &nodes);
                    self.emit(ExecutionEvent::LearnObserved {
                        function: function.clone(),
                        input: input.map(str::to_string),
                        answer,
                    });
                }
                result
            }
            // The same shape as a route, for the same reason: a modality that
            // holds over a subtree and is restored when the subtree closes.
            Expr::Thought(body) | Expr::Unthought(body) => {
                let wanted = if matches!(expr, Expr::Thought(_)) {
                    crate::eval::Thinking::Kept
                } else {
                    crate::eval::Thinking::Closed
                };
                let previous = std::mem::replace(&mut self.thinking, wanted);
                let result = self.run_node(body, abstraction, input, functions);
                self.thinking = previous;
                result
            }
            // And the same shape again for how MUCH to deliberate.
            //
            // One deliberate difference from a route: a rung that names nothing
            // is declined, and the BODY STILL RUNS at whatever effort was
            // already in scope. A refused route skips its body because routing
            // silently to a model nobody named is how a run bills an expensive
            // backend nobody chose — there is no safe fallback, so there is no
            // fallback. An effort has one: the four rungs are the language's
            // own and cost the host nothing it had not already agreed to, and
            // the ambient effort is exactly what an unwrapped subtree gets. So
            // a typo in a macro parameter loses the rung, where skipping would
            // silently delete the work.
            Expr::Effort { level, body } => {
                let wanted = match level {
                    EffortSelector::Said(level) => Some(*level),
                    // `None` here is the decline: `effort_named` has already
                    // said what went wrong, and this reads as "no rung", which
                    // is what the subtree would have had without the form.
                    EffortSelector::Named(name) => self.effort_named(name).or(self.effort),
                };
                let previous = std::mem::replace(&mut self.effort, wanted);
                let result = self.run_node(body, abstraction, input, functions);
                self.effort = previous;
                result
            }
            Expr::Prompt(word) => {
                let output = self.scout(word, abstraction, input);
                NodeResult {
                    concept: eval(expr, self.record),
                    output: output.map(Value::text),
                }
            }
            // A symbol bound to an input port produces that value as its answer,
            // so it flows through arrows exactly like a fired prompt's answer —
            // no model runs.
            Expr::Symbol(name) if self.ports.contains_key(name) => {
                let value = self.ports[name].clone();
                let firing = Firing {
                    agent: format!("& input {name} · abstraction {abstraction}"),
                    prompt: String::new(),
                    answer: Some(value.render()),
                    abstraction,
                };
                self.trace.push(firing);
                // The VALUE, not a rendering of it: a port bound to syntax
                // answers with the syntax, which is what lets a program pass one
                // around. The trace above shows the rendering, because that is
                // what a reader needs.
                NodeResult {
                    concept: eval(expr, self.record),
                    output: Some(value),
                }
            }
            // `Source` and `Meta` are tail forms, taken by `run_node`'s loop
            // before it falls through to here — answered silently rather than
            // panicked on, because an unreachable arm that turns out to be
            // reachable should degrade, not abort a run.
            // `'A` answers with A AS SYNTAX. It has always produced syntax —
            // that is what quoting is — and the runtime used to discard it for
            // want of a value kind to carry it. Nothing fires: quoting is the
            // operator that says "this is syntax, not work".
            //
            // The quote is stripped, so `'A` answers with A rather than with
            // `'A`. Otherwise every use would have to unwrap a wrapper the
            // program can already see, and `(= p '(…) (p))` would run a quote
            // instead of a program.
            // Held text, `'"…"`: see `run_held`.
            Expr::Quote(inner) if matches!(inner.as_ref(), Expr::Prompt(_)) => {
                self.run_closing_forms(expr, abstraction, input, functions)
            }
            Expr::Quote(inner) => {
                // `'<>` is the program as DATA. `<>` alone runs — that is the
                // sight half of the God Agent and what makes a self-driving
                // loop work — so the two readings are `run me` and `here I am`,
                // which is exactly the distinction `'` already draws.
                let quoted = match inner.as_ref() {
                    Expr::Source => self.root.clone(),
                    // `'"…"` is HELD TEXT: a prompt that is not asked. A
                    // prompt's syntax is its characters — there is nothing
                    // structural in it to hold — so the quote answers them,
                    // and they can flow, interpolate and be judged without
                    // ever firing. This is the element `?#` builds its lists
                    // from and what a backtick fills a text hole with.
                    // It is traced like a bound name is, with no prompt and no
                    // cost, because it is an answer: a mediator over held items
                    // reads them as its RESULT blocks.
                    other => other.clone(),
                };
                NodeResult {
                    concept: eval(expr, self.record),
                    output: Some(Value::syntax(quoted)),
                }
            }
            // `` `A ``, `(</> …)`, `(%? A B)`, `(?# …)` and held text `'"…"`:
            // one call site, out of line — see `run_closing_forms`.
            Expr::Quasi(_) | Expr::Close(_) | Expr::Rescue { .. } | Expr::Items(_) => {
                self.run_closing_forms(expr, abstraction, input, functions)
            }
            // A NUMERAL answers with its own figures. Every other bare symbol
            // stays silent, as it always has.
            //
            // Without this, `(= n 5 …)` declined — the value produced nothing,
            // so the name stood for nothing — and a program had to write
            // `(= n |5| …)` to bind a constant it had already written plainly.
            // Nothing could depend on the old behaviour, because the old
            // behaviour was an answer of nothing.
            Expr::Symbol(name) if crate::number::Number::looks_numeric(name) => {
                NodeResult::spoke(eval(expr, self.record), name.clone())
            }
            Expr::Symbol(_) | Expr::Unquote(_) | Expr::Source | Expr::Meta(_) => {
                silent(eval(expr, self.record))
            }
            Expr::Invert(inner) => {
                // `^` is an involution wherever it is written: orientation in
                // the text plane, sign in the numeric one, ORDER over a list.
                // `(^ (^ E))` is `E` in all three.
                if let Some(items) = self.list_operand(inner) {
                    let reversed: Vec<Expr> = items.into_iter().rev().collect();
                    return NodeResult {
                        concept: eval(expr, self.record),
                        output: Some(Value::syntax(Expr::Compose(reversed))),
                    };
                }
                self.run_invert(inner, abstraction, input, functions)
            }
            Expr::Ask => self.run_obtain(None, functions),
            Expr::Load(path) => {
                let named = self.interpolate(path, functions);
                self.run_obtain(Some(named), functions)
            }
            Expr::Context { context, body } => {
                // `+` frames, and a framing reaches everything INSIDE its scope
                // rather than the scope's answer. Over a list, the things inside
                // are its elements, so the framing goes in front of each one:
                //
                //   (+ 'tag '(a b))   ->   ((tag a) (tag b))
                //
                // The same statement as "every prompt in the body sees it" and
                // "every quantity in the body is shifted", with a list's own
                // values in it.
                if let Some(items) = self.list_operand(body) {
                    let framing = match context.as_ref() {
                        Expr::Quote(inner) => inner.as_ref().clone(),
                        other => other.clone(),
                    };
                    let framed: Vec<Expr> = items
                        .into_iter()
                        .map(|item| Expr::Compose(vec![framing.clone(), item]))
                        .collect();
                    return NodeResult {
                        concept: eval(expr, self.record),
                        output: Some(Value::syntax(Expr::Compose(framed))),
                    };
                }
                // The framing is interpolated ONCE, where the `+` is written —
                // not per prompt. A context that re-read its source for every
                // prompt in the body would be a different framing each time,
                // and the point of framing is that it does not move.
                let files = self.attached.len();
                let framing = self.interpolate(context, functions);
                let depth = self.context.len();
                if !framing.trim().is_empty() {
                    self.context.push(framing);
                }
                let result = self.run_node(body, abstraction, input, functions);
                self.context.truncate(depth);
                // Anything the framing loaded leaves with the framing: a
                // picture is in scope exactly where the words that frame it
                // are.
                self.attached.truncate(files);
                result
            }
            Expr::Program(items) | Expr::Compose(items) => {
                // Direct application of an anonymous `~`: `((~ (v) body) arg)`,
                // which is how a Lisp writes a lambda call and how a mapped
                // function arrives once `,f` has been substituted.
                //
                // A named macro in head position was turned into a `Call` long
                // before this; only a lambda reaches here still wearing its own
                // shape, and running it as a sequence would evaluate the
                // arguments and throw the abstraction away.
                if let Some(Expr::Function { name, params, body }) = items.first() {
                    if name.is_empty() {
                        let (params, body) = (params.clone(), body.as_ref().clone());
                        let args = items[1..].to_vec();
                        return match self.apply("", params, &body, &args) {
                            Some(expanded) => {
                                self.run_node(&expanded, abstraction, input, functions)
                            }
                            None => silent(eval(expr, self.record)),
                        };
                    }
                }
                self.run_compose(expr, items, abstraction, input, functions)
            }
            // `(* topic A)` — supersede.
            //
            // The mark is taken BEFORE the body runs, and that is the whole
            // trick: the body's own answer is appended by the prompt that
            // produced it, so it already sits at or past the mark and cannot
            // bury itself. Without the mark this form would tombstone its own
            // correction and look like it did nothing.
            Expr::Supersede { topic, body } => {
                let subject = self.interpolate(topic, functions);
                let mark = self.record.len();
                let result = self.run_node(body, abstraction, input, functions);
                // A correction that declined corrects nothing. Burying on a
                // `nothing` would delete the old belief and leave none.
                let answered = result
                    .text()
                    .is_some_and(|answer| !answer.trim().eq_ignore_ascii_case("nothing"));
                if answered {
                    let buried = self.record.supersede(&subject, mark);
                    if !buried.is_empty() {
                        self.emit(ExecutionEvent::Superseded {
                            topic: subject,
                            buried,
                        });
                    }
                }
                result
            }
            // `(@ check A)` — an invariant over every arrow in A.
            Expr::Invariant { check, body } => {
                self.invariants.push(check.as_ref().clone());
                let outer = std::mem::replace(&mut self.broken, false);
                let result = self.run_node(body, abstraction, input, functions);
                let refused = std::mem::replace(&mut self.broken, outer);
                self.invariants.pop();
                // The scope is where a violation stops. Everything inside was
                // skipped from the refusal onward; the scope itself answers
                // nothing, because what it would answer was computed from a
                // step the rule rejected.
                if refused {
                    return NodeResult {
                        concept: eval(expr, self.record),
                        output: None,
                    };
                }
                result
            }
            // `| … |` — the numeric plane.
            //
            // The other pole. Nothing inside fires, so the whole block costs
            // zero model calls and cost stays readable off the page. What comes
            // out is the quantity's decimal form, which is why a value bound
            // here is usable as text and a numeral read back in is itself.
            Expr::Numeric(items) => {
                // The crossing back belongs to the plane boundary, not to the
                // text plane alone: `|([text] 72 101 108)|` is how a quantity
                // computed here is read out as text, and refusing it would
                // leave a cipher that could shift but never re-read. Same
                // rule, same helper, as the text plane's `[text]`.
                if items.len() == 1 {
                    if let Expr::Square { mediator, branches } = &items[0] {
                        if symbol_text(mediator) == "text" {
                            return match self.read_text(branches, functions) {
                                Ok(text) => NodeResult::spoke(eval(expr, self.record), text),
                                Err(message) => {
                                    self.diagnose(RuntimeDiagnostic::Quantity { message });
                                    NodeResult {
                                        concept: eval(expr, self.record),
                                        output: None,
                                    }
                                }
                            };
                        }
                    }
                }
                let sequence = Expr::Compose(items.clone());
                match self.quantity(&sequence, functions) {
                    // A lone quantity crosses out as its decimal form. Many
                    // crosses out as the list it is — syntax rather than a
                    // rendering of syntax, so the value a `=` binds spreads,
                    // destructures and counts exactly as a written list does,
                    // and reads back into this plane as the same extent.
                    Ok(crate::extent::Extent::One(number)) => {
                        NodeResult::spoke(eval(expr, self.record), number.to_string())
                    }
                    Ok(many) => NodeResult {
                        concept: eval(expr, self.record),
                        output: Some(Value::syntax(many.to_expr())),
                    },
                    Err(message) => {
                        self.diagnose(RuntimeDiagnostic::Quantity { message });
                        NodeResult {
                            concept: eval(expr, self.record),
                            output: None,
                        }
                    }
                }
            }
            // `{ … }` — an imaginary space.
            //
            // The body runs against the live record, so its own later stages
            // recall what its earlier ones answered and an arc inside a space
            // works exactly as it does outside one. The record is then restored
            // to the snapshot taken here, and the space's own answer alone is
            // appended — real, at this moment, in ordinary production order.
            // Nothing is inserted retroactively, so the record stays strictly
            // ordered by production and a recall that already resolved cannot
            // change its mind.
            //
            // Nesting falls out of that: an inner space restores its enclosing
            // space's snapshot and appends into it, so its answer is real only
            // relative to the frame it crossed into. Only the outermost
            // crossing reaches the run's own record.
            //
            // The work still happened. Every firing inside is in the trace,
            // because a run must show what it speculated as plainly as what it
            // concluded — a space suppresses evidence, never observability.
            Expr::Imaginary(items) => {
                self.run_imaginary(expr, items, abstraction, input, functions)
            }
            Expr::Concat(items) => {
                // `$` is the monoid operation of whatever it is given. Over text
                // it concatenates; over quantity it adds; over LISTS it appends,
                // with `'()` as the identity — the same operator, the same
                // meaning, a third kind of value.
                //
                // Every operand has to be a list, or this is an ordinary text
                // assembly. Mixing them would have to invent a reading for the
                // text half, and `$` has never invented anything.
                // EVERY operand must be a list, or this is an ordinary text
                // assembly.
                //
                // Lifting a lone scalar into a one-element list — so that
                // `($ 1 '(2 3))` would cons — was tried and reverted: it makes
                // `($ "list=" '(1 2 3))` append rather than interpolate, and
                // writing a list into a prompt is the commoner thing by far.
                // `$` reads its operands rather than running them, so it cannot
                // ask which was meant; the rule that keeps both readable is
                // that a mixed `$` is text.
                if !items.is_empty() {
                    let lists: Option<Vec<Vec<Expr>>> =
                        items.iter().map(|item| self.list_operand(item)).collect();
                    if let Some(lists) = lists {
                        let joined: Vec<Expr> = lists.into_iter().flatten().collect();
                        return NodeResult {
                            concept: eval(expr, self.record),
                            output: Some(Value::syntax(Expr::Compose(joined))),
                        };
                    }
                }
                // `$` interpolates its operands to one string — pure text
                // construction, nothing inside it fires. The assembled string is
                // itself a prompt in this (execution) position, so it fires once,
                // exactly like a written literal would.
                let word: String = items
                    .iter()
                    .map(|item| self.interpolate(item, functions))
                    .collect();
                let output = self.scout(&word, abstraction, input);
                NodeResult {
                    concept: eval(expr, self.record),
                    output: output.map(Value::text),
                }
            }
            // `?` answers from memory instead of from a model. It appears in the
            // trace like any other step — a run must show what it remembered as
            // plainly as what it asked — but with no prompt and no cost.
            Expr::ContextSelect(items) => match self.select_context(items, functions) {
                Ok(selection) => {
                    let value = Value::context(selection);
                    let firing = Firing {
                        agent: format!("?<> context selection · abstraction {abstraction}"),
                        prompt: String::new(),
                        answer: Some(value.render()),
                        abstraction,
                    };
                    self.emit(ExecutionEvent::PromptFinished(firing.clone()));
                    self.trace.push(firing);
                    NodeResult {
                        concept: eval(expr, self.record),
                        output: Some(value),
                    }
                }
                Err(message) => {
                    self.diagnose(RuntimeDiagnostic::InvalidOperate { message });
                    silent(eval(expr, self.record))
                }
            },
            Expr::Flashback(items) | Expr::ContextSearch(items) => {
                let searching = matches!(expr, Expr::ContextSearch(_));
                let (text, topic) = if searching {
                    self.search_context(items, functions)
                } else {
                    self.recall(items, functions)
                };
                let answer = (!text.trim().is_empty()).then_some(text);
                let firing = Firing {
                    agent: format!(
                        "{} {topic} · abstraction {abstraction}",
                        if searching {
                            "?~ context search"
                        } else {
                            "? flashback"
                        }
                    ),
                    prompt: String::new(),
                    answer: answer.clone(),
                    abstraction,
                };
                self.emit(ExecutionEvent::PromptFinished(firing.clone()));
                self.trace.push(firing);
                NodeResult {
                    concept: eval(expr, self.record),
                    output: answer.map(Value::text),
                }
            }
            Expr::Dream(body) => self.run_dream(body, abstraction, input, functions),
            Expr::Bind { name, value, body } => self.run_node(
                &Expr::Bind {
                    name: name.clone(),
                    value: value.clone(),
                    body: body.clone(),
                },
                abstraction,
                input,
                functions,
            ),
            Expr::Conditional { .. } | Expr::Call { .. } => {
                self.run_node(expr, abstraction, input, functions)
            }
            Expr::Square { mediator, branches } => {
                self.run_square(mediator, branches, abstraction, input, functions)
            }
            Expr::Forward(a, b) => {
                self.run_flow(a, b, FlowDirection::Forward, abstraction, input, functions)
            }
            Expr::Backflow(a, b) => {
                self.run_flow(b, a, FlowDirection::Backflow, abstraction, input, functions)
            }
            Expr::Identity => self.run_identity(input),
            Expr::Function { name, params, body } => {
                let body = match &self.model {
                    Some(selector) => Expr::Model {
                        selector: selector.clone(),
                        body: body.clone(),
                    },
                    None => body.as_ref().clone(),
                };
                // An anonymous `~` defines nothing. It ANSWERS with itself, as
                // syntax — a value `=` can name and a call site can run, which
                // is the path a quoted program already takes. Lambda needed no
                // operator either; it needed a value kind, and phase 1 built it.
                if name.is_empty() {
                    return NodeResult {
                        concept: eval(expr, self.record),
                        output: Some(Value::syntax(Expr::Function {
                            name: String::new(),
                            params: params.clone(),
                            body: Box::new(body),
                        })),
                    };
                }
                functions.insert(name.clone(), (params.clone(), body));
                silent(eval(expr, self.record))
            }

            Expr::Import { module } => {
                self.import_into_scope(module, functions);
                silent(eval(expr, self.record))
            }
        }
    }
}

/// Run a program while synchronously observing typed execution events.
///
/// The observer is called before each model request and immediately after every
/// execution transition, making this entry point suitable for streaming hosts.
#[must_use]
pub fn orchestrate_with_observer<O, F>(
    expr: &Expr,
    record: &mut Record,
    oracle: &O,
    observer: &mut F,
) -> Orchestration
where
    O: Oracle,
    F: FnMut(&ExecutionEvent),
{
    orchestrate_with_runtime(expr, record, oracle, &NoModules, observer)
}

/// Run a program with both a host module resolver and a live event observer.
///
/// This is the foundational host entry point used for saved hypersigils today
/// alongside the embedded standard library (which resolves `std/*` first).
#[must_use]
pub fn orchestrate_with_runtime<O, R, F>(
    expr: &Expr,
    record: &mut Record,
    oracle: &O,
    modules: &R,
    observer: &mut F,
) -> Orchestration
where
    O: Oracle,
    R: ModuleResolver,
    F: FnMut(&ExecutionEvent),
{
    orchestrate_with_limits(
        expr,
        record,
        oracle,
        modules,
        RuntimeLimits::standard(),
        observer,
    )
}

/// Run with explicit host budgets, module resolution, and live observation.
#[must_use]
pub fn orchestrate_with_limits<O, R, F>(
    expr: &Expr,
    record: &mut Record,
    oracle: &O,
    modules: &R,
    limits: RuntimeLimits,
    observer: &mut F,
) -> Orchestration
where
    O: Oracle,
    R: ModuleResolver,
    F: FnMut(&ExecutionEvent),
{
    let budgets = Budgets::new(limits);
    // The embedded standard library resolves `std/*` before the host and
    // reserves the namespace; everything else stays host policy.
    let modules = crate::stdlib::WithStd(modules);
    run_orchestration(
        expr,
        record,
        OracleRef::Sequential(oracle),
        ResolverRef::Sequential(&modules),
        InletRef::Sequential(&NoInlet),
        // Sequential seams cannot cross threads; concurrency stays off.
        1,
        &budgets,
        limits,
        observer,
        None,
    )
}

/// Run with a host **input seam** so `(& port body)` can receive external
/// values. The inlet resolves each port; a blocking inlet parks the run until
/// its value arrives, which is how a host implements "stop until it receives
/// input." Otherwise identical to [`orchestrate_with_limits`].
#[must_use]
pub fn orchestrate_with_inlet<O, R, I, F>(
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
    let budgets = Budgets::new(limits);
    let modules = crate::stdlib::WithStd(modules);
    run_orchestration(
        expr,
        record,
        OracleRef::Sequential(oracle),
        ResolverRef::Sequential(&modules),
        InletRef::Sequential(inlet),
        1,
        &budgets,
        limits,
        observer,
        None,
    )
}

/// Run with explicit budgets and **concurrent square-branch evaluation**.
///
/// Square branches are semantically unordered and mutually isolated, so under
/// a thread-shareable oracle and module resolver they may evaluate in
/// parallel, bounded by [`RuntimeLimits::with_max_concurrency`]. Arrows, the
/// `%` conditionals, and group children remain sequential — ordering in
/// Rebis is expressed by arrows, and only arrows. Answers, events, firings,
/// and diagnostics are merged in source order, so the orchestration's
/// structure is deterministic regardless of completion order; a
/// `max_concurrency` of `1` is byte-identical to [`orchestrate_with_limits`].
///
/// The observer runs on the orchestrating thread only: branch events buffer
/// and replay in source order at each square's join.
#[must_use]
pub fn orchestrate_parallel<O, R, F>(
    expr: &Expr,
    record: &mut Record,
    oracle: &O,
    modules: &R,
    limits: RuntimeLimits,
    observer: &mut F,
) -> Orchestration
where
    O: Oracle + Sync,
    R: ModuleResolver + Sync,
    F: FnMut(&ExecutionEvent),
{
    let budgets = Budgets::new(limits);
    let modules = crate::stdlib::WithStdSync(modules);
    run_orchestration(
        expr,
        record,
        OracleRef::Shareable(oracle),
        ResolverRef::Shareable(&modules),
        InletRef::Shareable(&NoInlet),
        limits.max_concurrency.max(1),
        &budgets,
        limits,
        observer,
        None,
    )
}

/// Run inside a live [`crate::image::Image`]; see [`crate::image::Image::run_with_inlet`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn orchestrate_in_image<O, R, I, F>(
    image: &crate::image::Image,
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
    let budgets = Budgets::new(limits);
    let modules = crate::stdlib::WithStd(modules);
    run_orchestration(
        expr,
        record,
        OracleRef::Sequential(oracle),
        ResolverRef::Sequential(&modules),
        InletRef::Sequential(inlet),
        1,
        &budgets,
        limits,
        observer,
        Some(image),
    )
}

/// Run with concurrent square branches and a thread-shareable host input seam.
///
/// This combines [`orchestrate_parallel`] with [`orchestrate_with_inlet`].
/// A port bound outside a square is copied into every branch; a fresh `&`
/// inside a branch calls the shared inlet synchronously.
#[must_use]
pub fn orchestrate_parallel_with_inlet<O, R, I, F>(
    expr: &Expr,
    record: &mut Record,
    oracle: &O,
    modules: &R,
    inlet: &I,
    limits: RuntimeLimits,
    observer: &mut F,
) -> Orchestration
where
    O: Oracle + Sync,
    R: ModuleResolver + Sync,
    I: Inlet + Sync,
    F: FnMut(&ExecutionEvent),
{
    let budgets = Budgets::new(limits);
    let modules = crate::stdlib::WithStdSync(modules);
    run_orchestration(
        expr,
        record,
        OracleRef::Shareable(oracle),
        ResolverRef::Shareable(&modules),
        InletRef::Shareable(inlet),
        limits.max_concurrency.max(1),
        &budgets,
        limits,
        observer,
        None,
    )
}

// Peels through `(: rung body)`/`(/ model body)` wrapping the WHOLE
// program — `main.rebis`'s own top form is exactly this, one `(: low
// ...)` around everything, per `loki/metabolism`'s convention — to reach
// the flat list of top-level forms underneath. A module's own shape is
// still validated strictly by `module_items` below; this is only about
// finding where the entry program's own imports live.
fn program_items(expr: &Expr) -> Vec<Expr> {
    match expr {
        Expr::Program(items) | Expr::Compose(items) => items.clone(),
        Expr::Effort { body, .. } | Expr::Model { body, .. } => program_items(body),
        other => vec![other.clone()],
    }
}

fn imported_module(item: &Expr) -> Option<&ModuleName> {
    match item {
        Expr::Import { module } => Some(module),
        Expr::Model { body, .. } => imported_module(body),
        _ => None,
    }
}

/// Build the checker input from the exact modules the resolution pass accepted.
/// This never calls the resolver or spends a second import budget.
fn merged_program(expr: &Expr, cache: &Compiled) -> Expr {
    let mut merged = Vec::new();
    let mut declarations = Vec::new();
    for item in program_items(expr) {
        if let Some(module) = imported_module(&item) {
            if let Some(compiled) = cache.get(module) {
                for (name, (params, body)) in compiled.functions.clone() {
                    merged.push(Expr::Function {
                        name,
                        params,
                        body: Box::new(body),
                    });
                }
                declarations.extend(compiled.declarations.clone());
            }
        } else {
            merged.push(item);
        }
    }
    merged.extend(declarations);
    Expr::Program(merged)
}

/// Recursively resolve every `(# module)` reachable from `expr` and fold their
/// top-level definitions into one `Expr::Program`, so `category::typecheck`
/// and `category::signatures` see a declaration made in an imported file
/// exactly as they see one made in the entry file, and a composition inside
/// an imported macro's body exactly as they see one written at the top level.
///
/// Without this, a `(_ f A B)` declared anywhere but the file passed to
/// `run_orchestration` is silently never checked and its `MAX` budget, if it
/// has one, silently never enforced — a program built the ordinary way, as a
/// small entry file importing the modules that do the actual work, would
/// have every one of its declarations sit there unread by the very passes
/// whose entire job is to read them.
///
/// Mirrors `Engine::resolve_module`/`compile_module`'s own cache, cycle, and
/// budget rules exactly, rather than a naive re-resolve of everything: the
/// returned cache is handed to the `Engine` this call is preparing for, so a
/// module resolved here to build the merge is not resolved *again* when
/// execution actually reaches its `(# ...)` — one request per distinct
/// module for the whole run, the same guarantee `Engine`'s own cache already
/// gives, just reached one caller earlier. A module the budget will not
/// permit is silently left out of the merge — not reported here, because
/// raising it is `Engine::resolve_module`'s own job, at the moment real
/// execution actually reaches it — so this pass never turns a resolution
/// problem into a spurious type diagnostic, a spurious budget violation, or
/// a request the budget did not actually authorize.
///
/// What resolving a program's imports produced: the merged program (empty
/// when not asked for), the compiled modules (with declarations), the sources
/// compiled now, and every module touched with the fingerprint it had.
type Resolved = (
    Expr,
    Compiled,
    BTreeMap<ModuleName, String>,
    Vec<(ModuleName, u64)>,
);

#[allow(clippy::too_many_lines)]
fn resolve_for_typecheck(
    expr: &Expr,
    modules: ResolverRef<'_>,
    budgets: &Budgets,
    seed: Option<Compiled>,
    merge: bool,
) -> Resolved {
    // A module's top-level shape, validated exactly as `Engine::compile_module`
    // validates it: only a list of items, or a single `~`/`#` (optionally
    // `Model`-wrapped), is a module body at all. Anything else — an
    // executable form, a bare prompt — is not a resolution failure this pass
    // may paper over with an empty export set: doing that would cache a
    // wrong "successful, empty" answer that masks the real
    // `RuntimeDiagnostic::InvalidModule` real execution would otherwise
    // raise the moment it reaches the same `(# ...)`.
    fn module_items(parsed: &Expr) -> Option<Vec<Expr>> {
        match parsed {
            Expr::Program(items) | Expr::Compose(items) => Some(items.clone()),
            Expr::Function { .. } | Expr::Import { .. } => Some(vec![parsed.clone()]),
            Expr::Call { .. } if is_type_declaration(parsed) => Some(vec![parsed.clone()]),
            Expr::Model { body, .. }
                if matches!(body.as_ref(), Expr::Function { .. } | Expr::Import { .. }) =>
            {
                Some(vec![parsed.clone()])
            }
            _ => None,
        }
    }

    // Match runtime cache, cycle and budget rules. Each compiled module keeps
    // both its declarations and transitive fingerprints, including cache hits.
    #[allow(clippy::too_many_arguments)]
    fn resolve_one(
        module: &ModuleName,
        modules: ResolverRef<'_>,
        budgets: &Budgets,
        cache: &mut Compiled,
        sources: &mut BTreeMap<ModuleName, String>,
        stack: &mut Vec<ModuleName>,
        touched: &mut Vec<(ModuleName, u64)>,
    ) -> Option<Functions> {
        let fingerprint = modules.as_dyn().fingerprint(module);
        touched.push((module.clone(), fingerprint));
        if let Some(cached) = cache.get(module) {
            if cached.current(fingerprint, modules.as_dyn()) {
                touched.extend(
                    cached
                        .dependencies
                        .iter()
                        .map(|(name, version)| (name.clone(), *version)),
                );
                return Some(cached.functions.clone());
            }
        }
        cache.remove(module);
        if stack.contains(module) {
            return None;
        }
        claim(&budgets.modules)?;
        stack.push(module.clone());
        let resolved = (|| {
            let source = modules.as_dyn().resolve(module).ok().flatten()?;
            let parsed = parse(&source).ok()?;
            sources.insert(module.clone(), source);
            let items = module_items(&parsed)?;
            let mut exports = Functions::new();
            let mut declarations = Vec::new();
            let mut dependencies = BTreeMap::new();
            for item in items {
                match item {
                    Expr::Function { name, params, body } => {
                        exports.insert(name, (params, body.as_ref().clone()));
                    }
                    Expr::Import { module: inner } => {
                        exports.extend(resolve_one(
                            &inner, modules, budgets, cache, sources, stack, touched,
                        )?);
                        let nested = &cache[&inner];
                        declarations.extend(nested.declarations.clone());
                        dependencies.insert(inner, nested.fingerprint);
                        dependencies.extend(nested.dependencies.clone());
                    }
                    Expr::Model { selector, body } => match body.as_ref() {
                        Expr::Function { name, params, body } => {
                            exports.insert(
                                name.clone(),
                                (
                                    params.clone(),
                                    Expr::Model {
                                        selector: selector.clone(),
                                        body: body.clone(),
                                    },
                                ),
                            );
                        }
                        Expr::Import { module: inner } => {
                            exports.extend(resolve_one(
                                inner, modules, budgets, cache, sources, stack, touched,
                            )?);
                            let nested = &cache[inner];
                            declarations.extend(nested.declarations.clone());
                            dependencies.insert(inner.clone(), nested.fingerprint);
                            dependencies.extend(nested.dependencies.clone());
                        }
                        _ => return None,
                    },
                    item if is_type_declaration(&item) => declarations.push(item),
                    _ => return None,
                }
            }
            Some(CompiledModule {
                fingerprint,
                functions: exports,
                declarations,
                dependencies,
            })
        })();
        stack.pop();
        resolved.map(|compiled| {
            let functions = compiled.functions.clone();
            cache.insert(module.clone(), Arc::new(compiled));
            functions
        })
    }

    let mut cache = seed.unwrap_or_default();
    let mut sources = BTreeMap::new();
    let mut touched = Vec::new();
    let mut stack = Vec::new();
    for item in program_items(expr) {
        if let Some(module) = imported_module(&item) {
            resolve_one(
                module,
                modules,
                budgets,
                &mut cache,
                &mut sources,
                &mut stack,
                &mut touched,
            );
        }
    }
    let merged = if merge {
        merged_program(expr, &cache)
    } else {
        Expr::Program(Vec::new())
    };
    touched.sort();
    touched.dedup();
    (merged, cache, sources, touched)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn run_orchestration(
    expr: &Expr,
    record: &mut Record,
    oracle: OracleRef<'_>,
    modules: ResolverRef<'_>,
    inlet: InletRef<'_>,
    max_concurrency: usize,
    budgets: &Budgets,
    limits: RuntimeLimits,
    observer: &mut dyn FnMut(&ExecutionEvent),
    image: Option<&crate::image::Image>,
) -> Orchestration {
    // A program that declared at least one `(_ f A B)` morphism signature
    // is checked before anything else runs: `typecheck` is cheap (a pure
    // read of `expr`, no model calls of its own) relative to the run it
    // would otherwise gate, and a program with no declarations always
    // reports nothing here, so this costs an untyped program exactly
    // nothing. A violation refuses the run outright — no engine is even
    // constructed, so nothing fires and nothing costs a call — rather than
    // running partway and reporting the mismatch alongside a real answer.
    //
    // Checked against the fully resolved program, not the raw entry file:
    // see `resolve_for_typecheck` for why an unresolved view would miss
    // every declaration living in an imported module. `module_cache` is
    // handed to `Engine` below unchanged, so a module resolved here to build
    // the merge is not resolved a second time once real execution reaches
    // its `(# ...)`.
    let (merged, module_cache, module_sources, touched) = resolve_for_typecheck(
        expr,
        modules,
        budgets,
        image.map(crate::image::Image::seed),
        image.is_none(),
    );
    // In an image, a program is checked once per distinct text and module
    // versions: the key is the entry text and the fingerprint of every module
    // it touched, so the merged program is only built when a check is due.
    let checked = match image {
        Some(image) => {
            let (definitions_version, globals) = image.globals();
            let key = crate::image::program_key(&crate::format(expr), &touched)
                ^ definitions_version.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            image.checked(key).unwrap_or_else(|| {
                let merged = merged_program(expr, &module_cache);
                // The image's own definitions are part of what the program
                // calls, so they are checked with it; the program's own
                // definitions and imports, later in the list, still win.
                let merged = match merged {
                    Expr::Program(items) => {
                        let mut all: Vec<Expr> = globals
                            .into_iter()
                            .map(|(name, (params, body))| Expr::Function {
                                name,
                                params,
                                body: Box::new(body),
                            })
                            .collect();
                        all.extend(items);
                        Expr::Program(all)
                    }
                    other => other,
                };
                let checked = std::sync::Arc::new(crate::image::Checked::of(&merged));
                // A budget-limited or unresolved import must not poison a
                // later run with a check that omitted some of its definitions.
                if touched
                    .iter()
                    .all(|(name, _)| module_cache.contains_key(name))
                {
                    image.remember_check(key, std::sync::Arc::clone(&checked));
                }
                checked
            })
        }
        None => std::sync::Arc::new(crate::image::Checked::of(&merged)),
    };
    if let Some(image) = image {
        image.reused(
            touched
                .iter()
                .filter(|(name, _)| {
                    module_cache.contains_key(name) && !module_sources.contains_key(name)
                })
                .count(),
        );
        image.absorb(&module_cache, &module_sources);
    }
    let type_diagnostics = checked.diagnostics.clone();
    if !type_diagnostics.is_empty() {
        return Orchestration {
            concept: eval(expr, record),
            output: None,
            value: None,
            firings: Vec::new(),
            events: Vec::new(),
            diagnostics: type_diagnostics
                .into_iter()
                .map(|diagnostic| RuntimeDiagnostic::TypeMismatch {
                    message: diagnostic.message,
                })
                .collect(),
            kept: Vec::new(),
        };
    }
    // Cheap the same way `typecheck` is: a pure read of `expr`, empty for a
    // program with no `_` declarations at all. Read from `merged`, not
    // `expr`, for the same reason `type_diagnostics` above is: a `MAX`
    // budget declared in an imported module must be enforced exactly as one
    // declared in the entry file.
    let signatures = checked.signatures.clone();
    let categorical_aliases = checked.aliases.clone();
    let source = crate::format(expr);
    record.context_mut().append_source(&source);
    if image.is_some() {
        for source in module_sources.values() {
            record.context_mut().append_source(source);
        }
    }
    // An image archives module sources once, where they are compiled, and
    // offers them all through `Image::record`; re-tokenising the expanded
    // program on every run was most of what a short run cost.
    if image.is_none() {
        let expanded_source = crate::format(&merged);
        if !module_cache.is_empty() && expanded_source != source {
            record.context_mut().append_source(&expanded_source);
        }
    }
    let mut engine = Engine {
        flow_value: None,
        context_visits: limits.context_visits,
        record,
        oracle,
        modules,
        inlet,
        thinking: crate::eval::Thinking::Unsaid,
        effort: None,
        root: expr,
        signatures: &signatures,
        categorical_aliases: &categorical_aliases,
        broken: false,
        closing: None,
        invariants: Vec::new(),
        scope: ExecutionScope::root(),
        model: None,
        next_prompt: 0,
        next_square: 0,
        ports: BTreeMap::new(),
        context: Vec::new(),
        shifts: Vec::new(),
        nesting: 0,
        nesting_limit: limits.nesting,
        imaginary: 0,
        imagined: Vec::new(),
        staged: Vec::new(),
        awaiting: None,
        attached: Vec::new(),
        observer,
        trace: Vec::new(),
        events: Vec::new(),
        diagnostics: Vec::new(),
        kept: Vec::new(),
        budgets,
        expansion_limit: limits.macro_expansions,
        module_limit: limits.module_imports,
        model_call_limit: limits.model_calls,
        max_concurrency,
        module_cache,
        module_stack: Vec::new(),
        image,
        compiled_sources: BTreeMap::new(),
    };
    let mut result = engine.run_node(expr, 0, None, &mut Functions::new());
    if let Some(image) = image {
        // Modules a running program reached (a `(# name)` inside a macro's
        // body, an edited module recompiled mid-run) stay compiled.
        image.absorb(&engine.module_cache, &engine.compiled_sources);
    }
    // The run is the outermost boundary: a close no space caught ends it, and
    // what it closed with is the run's answer.
    if let Some(closed) = engine.closing.take() {
        result.output = closed;
    }
    Orchestration {
        concept: result.concept,
        // The public surface stays textual. A host consumes an answer, and
        // syntax renders canonically — so nothing outside the language has to
        // know the value kind exists in order to keep working.
        output: result.output.as_ref().map(Value::render),
        value: result.output,
        firings: engine.trace,
        events: engine.events,
        diagnostics: engine.diagnostics,
        kept: engine.kept,
    }
}

/// Run a program through the agent system: every quoted prompt a subagent,
/// every square a mediator agent, and every arrow an answer-flow edge.
#[must_use]
pub fn orchestrate<O: Oracle>(expr: &Expr, record: &mut Record, oracle: &O) -> Orchestration {
    orchestrate_with_observer(expr, record, oracle, &mut |_| {})
}
