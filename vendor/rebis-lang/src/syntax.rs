//! Pure S-expression syntax with executable mediator squares.
//!
//! ```text
//! expr   := primary
//! primary := prompt | symbol | '\'' primary | ',' primary | '(' seq ')'
//! seq    := '~' symbol '(' symbol* ')' expr
//!         | '#' module | square expr+
//!         | '$' expr+
//!         | '?' expr+
//!         | '!' expr
//!         | '=' symbol expr expr+
//!         | '&' | '&:' expr
//!         | '+' expr expr+
//!         | '/' model expr+
//!         | '^' expr | '%' expr expr expr
//!         | '->' expr expr+ | '<-' expr expr+ | symbol expr* | expr+
//! square := '[' expr ']'
//! model  := host-defined selector, e.g. `ollama:qwen3:4b` or `claude:opus5`
//! ```
//!
//! In `([M] A B)`, `A` and `B` are branches and `M` is the Rebis program that
//! mediates their ordered results. `(% C A B)` evaluates `C` first and lazily
//! chooses `A` for `1` or `B` for `0`. Only quoted strings are model
//! prompts; bare atoms are Lisp-like symbols used for definitions and calls.
//!
//! `($ A B ...)` interpolates its operands to one string — a prompt's
//! characters, a symbol's name, a macro's expanded text — and yields that
//! string, firing it only where it sits. It is pure text construction: nothing
//! inside `$` runs. It is the one operator over the language's fundamental
//! value; variables are macro parameters.
//!
//! `(? A B ...)` is a **flashback**: it builds its topic exactly as `$` builds
//! its string, then answers with what the record already holds on that topic
//! instead of firing a model. It is the language's only read of memory, and it
//! is free — a flashback is zero executions, so every other form keeps the
//! property that one occurrence is one firing.
//!
//! `(= n A B …)` is a **binding**: it runs `A` once, names its answer `n` for
//! the extent of the body, and answers what the body answers. It is the only
//! way to mention one answer twice. A macro parameter binds *syntax*, so a
//! parameter written in two places runs in two places and — a model not being a
//! function — produces two different answers; a binding runs once, so the value
//! judged and the value returned are the same value. Its cost is stated as
//! plainly as every other form's: one written `=` is one firing of `A`, and the
//! name is free wherever it appears.
//!
//! `(! A)` is a **dream**: it runs `A`, answers exactly what `A` answered, and
//! marks that answer to be kept beyond the run. Every answer already enters the
//! record as it is produced, so `!` is not what makes a thing rememberable
//! within a run — it is what makes it survive one. Forgetting is the default,
//! because a memory that keeps everything a program ever said is a memory a
//! flashback cannot find anything in; `!` is how one answer opts out of being
//! forgotten. It fires nothing of its own: one occurrence of `(! A)` is exactly
//! as many executions as `A`.

use std::fmt;

/// Maximum accepted source size for one parsed Rebis expression.
pub const MAX_SOURCE_BYTES: usize = 1_048_576;
/// Maximum parenthesis, square, or prefix quote nesting accepted by the parser.
///
/// A refusal, not a crash: source deeper than this is rejected with a
/// diagnostic. The value has to be one the PARSER can actually reach, because
/// parsing a nested form is genuine recursion — one Rust frame per level — and
/// a declared limit above what the stack holds is a limit that aborts the
/// process instead of reporting.
///
/// Measured in a debug build on a default test stack: 200 levels parse, 256
/// overflows. Set to 128 so the margin survives a smaller stack, a larger
/// `Expr`, or a build with fatter frames — all three of which have moved during
/// this language's life, and the last time the margin was thin the failure was
/// `fatal runtime error` rather than a diagnostic.
///
/// 128 levels of nesting is far past anything a written program reaches; the
/// deepest form in the standard library nests seven.
pub const MAX_SYNTAX_DEPTH: usize = 128;

/// A validated, host-neutral module path such as `tools` or `std/loops`.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ModuleName(String);

impl ModuleName {
    /// Borrow the canonical module path.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ModuleName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Reason a symbolic module path is invalid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidModuleName;

impl fmt::Display for InvalidModuleName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "module names contain non-empty `/`-separated ASCII letters, numbers, `-`, or `_`",
        )
    }
}

impl std::error::Error for InvalidModuleName {}

impl TryFrom<&str> for ModuleName {
    type Error = InvalidModuleName;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let valid = !value.is_empty()
            && value.split('/').all(|segment| {
                !segment.is_empty()
                    && segment != "."
                    && segment != ".."
                    && segment.chars().all(|character| {
                        character.is_ascii_alphanumeric() || "-_".contains(character)
                    })
            });
        valid
            .then(|| Self(value.to_string()))
            .ok_or(InvalidModuleName)
    }
}

/// An opaque, host-defined model selector attached to an expression.
///
/// Rebis preserves this value and passes it to the host's [`crate::Oracle`];
/// it never interprets provider or model names itself.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ModelSelector(String);

impl ModelSelector {
    /// Borrow the selector exactly as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ModelSelector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Reason a model selector is invalid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidModelSelector;

impl fmt::Display for InvalidModelSelector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .write_str("model selectors contain ASCII letters, numbers, `.`, `-`, `_`, `:`, or `/`")
    }
}

impl std::error::Error for InvalidModelSelector {}

impl TryFrom<&str> for ModelSelector {
    type Error = InvalidModelSelector;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        // A leading `,` marks a selector that is a NAME to be looked up rather
        // than a model to route to. `,` cannot appear in a written selector, so
        // it is unambiguous — the same trick a gathering parameter uses, and
        // the same meaning: a value goes here.
        let (mark, rest) = match value.strip_prefix(',') {
            Some(rest) => (",", rest),
            None => ("", value),
        };
        let valid = !rest.is_empty()
            && rest.chars().all(|character| {
                character.is_ascii_alphanumeric() || ".-_:/\\".contains(character)
            });
        let value = format!("{mark}{rest}");
        let value = value.as_str();
        valid
            .then(|| Self(value.to_string()))
            .ok_or(InvalidModelSelector)
    }
}

/// How hard a reasoning model is asked to think over a subtree.
///
/// The rungs a program may write, and only those. `off` is not among them
/// because `>-<` already closes deliberation, and there is no rung for "the
/// model's own default" because `<->` already asks for exactly that — the two
/// wrappers are the ends of this ladder and this names the steps between.
///
/// Opaque to Rebis in the way a [`ModelSelector`] is not quite: the language
/// fixes the vocabulary, and the host decides what each rung costs it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Effort {
    /// The least deliberation a reasoning model will do while still reasoning.
    Low,
    /// The middle of the ladder.
    Medium,
    /// Sustained deliberation, at the cost of room for the answer.
    High,
    /// As much as the model will spend.
    Max,
}

impl Effort {
    /// Every rung, least to most, for a host or an interface to enumerate.
    pub const ALL: &'static [Effort] = &[Effort::Low, Effort::Medium, Effort::High, Effort::Max];

    /// The written form, which is also what a host is handed.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A written effort that names no rung on the ladder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidEffort;

impl fmt::Display for InvalidEffort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `off` and the model's default are the two things people reach for
        // that are not rungs, and both already have a glyph. Saying so here is
        // worth more than listing the four names twice.
        f.write_str(
            "an effort names one of `low`, `medium`, `high`, `max` — \
             `>-<` closes deliberation and `<->` asks for the model's own",
        )
    }
}

impl std::error::Error for InvalidEffort {}

impl TryFrom<&str> for Effort {
    type Error = InvalidEffort;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "max" => Ok(Self::Max),
            _ => Err(InvalidEffort),
        }
    }
}

/// Which rung a `:` form asks for: one written on the page, or one a run picks.
///
/// The same two cases routing has, kept as an enum rather than as a marked
/// string because there are exactly four rungs and a name is not one of them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffortSelector {
    /// A rung written where it is read — a person's decision.
    Said(Effort),
    /// `,name` — the rung is whatever `name` stands for when the form runs.
    Named(String),
}

impl fmt::Display for EffortSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Said(level) => f.write_str(level.label()),
            Self::Named(name) => write!(f, ",{}", source_name(name)),
        }
    }
}

/// One executable Rebis expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A Lisp-style sequence of two or more top-level forms. The parser creates
    /// this node implicitly; no surrounding parentheses are required.
    Program(Vec<Expr>),
    /// One quoted raw model prompt.
    Prompt(String),
    /// A Lisp-like name or lexical parameter.
    Symbol(String),
    /// `expr/model`: run every model call in `expr` through this host selector.
    ///
    /// Bindings inherit through the whole subtree. A nested binding overrides
    /// its parent, while an unbound subtree uses the host's default model.
    Model {
        /// Opaque provider/model selector understood by the host.
        selector: ModelSelector,
        /// The expression evaluated under this binding.
        body: Box<Expr>,
    },
    /// `'expr`: inert Rebis syntax returned by a macro.
    Quote(Box<Expr>),
    /// `(' expr)`: a learned function — the block, made learnable.
    ///
    /// The quote is followed by whitespace, which is what tells it apart from a
    /// group whose first item is quoted (`('x y)` is unchanged). The wrapped
    /// expression — one prompt or a whole block — is the function's definition
    /// and its teacher: its canonical source is the function's identity, the
    /// routed input is the argument. At run time the host is asked to *recall*
    /// an answer for that input ([`crate::Oracle::try_recall`]); when it has
    /// none it trusts, the block runs exactly as if unwrapped and the host
    /// *observes* the input and the answer ([`crate::Oracle::observe`]), so a
    /// learning host can take the block over as it becomes reliable. A host
    /// that learns nothing sees the block run every time: the wrapper is then
    /// the identity.
    Learn(Box<Expr>),
    /// `,expr`: syntax inserted into the surrounding quote.
    Unquote(Box<Expr>),
    /// `(^ expr)`: the pure, involutive orientation dual of `expr`.
    ///
    /// Forward and backflow arrows exchange roles recursively. Atoms and `$`
    /// text composition are fixed points; a runtime defers macro calls until
    /// their structural expansion is available.
    Invert(Box<Expr>),
    /// An abstraction boundary containing a local prompt and/or subprograms.
    Compose(Vec<Expr>),
    /// `<>`: source — the program itself.
    ///
    /// Not a string of the program — the program. Rebis is homoiconic, so this
    /// is a syntax value like any other, and what it means is decided by the
    /// position it sits in, by rules that already exist:
    ///
    /// - as a `$` or `?` operand it contributes its **text**, the same way a
    ///   macro contributes its expanded text without firing;
    /// - in an executable position it **runs**, because that is what a program
    ///   in an executable position does;
    /// - inside a quote it is **syntax**, to be spliced like any other.
    ///
    /// It resolves at run time rather than at parse time, and it has to: a tree
    /// containing itself is not a tree. The runtime holds the root and answers
    /// `@` with it, so a program can read, quote, or re-enter what it is.
    ///
    /// Running it is genuine self-application and has no base case of its own.
    /// The expansion and model-call budgets are the backstop, exactly as they
    /// are for a recursive macro.
    Source,
    /// `(>< A B ...)`: meta — a prompt whose answer is Rebis, and runs.
    ///
    /// The operands interpolate to one prompt exactly as under `$`, that
    /// prompt fires once, and the answer is **parsed as Rebis**. What comes
    /// back is a program, so what happens to it is decided by the position
    /// this form sits in, by the same rule [`Expr::Source`] follows: in an
    /// executable position it runs, interpolated it contributes its text.
    ///
    /// The generated program runs in the live definition scope, so it may call
    /// the macros this program imported — expansion is interleaved with
    /// execution rather than a pass that has already finished.
    ///
    /// A generated program that does not parse is a diagnostic and answers
    /// nothing. It is never silently skipped: a run that generated nonsense
    /// must say so, because nothing downstream could tell the difference
    /// between that and a program that legitimately declined.
    ///
    /// Charged to the macro-expansion budget, like `<>` and a recursive macro,
    /// because it is the same thing: structure that was not written down.
    Meta(Vec<Expr>),
    /// `(</> A B ...)`: close — end the enclosing boundary with this answer.
    ///
    /// The other half of [`Expr::Source`]. `<>` opens the program again; `</>`
    /// closes it. The operands run in order exactly as a group's do, and their
    /// answer becomes the answer of the innermost enclosing imaginary space,
    /// or of the whole run when there is none. Nothing written after the close
    /// inside that boundary runs.
    ///
    /// It fires nothing of its own, so it can only lower what a program
    /// spends: cost read off the page stays an upper bound. `(</>)` with no
    /// operand closes with nothing — a stop, not an answer.
    ///
    /// It is not authority. A run that finishes itself directs nothing outside
    /// itself, which is the line `<>` already draws between sight and command.
    Close(Vec<Expr>),
    /// `(%? A B)`: rescue — `A`, or `B` when `A` failed.
    ///
    /// `%` chooses on a verdict; `%?` chooses on whether there was an answer
    /// at all. `A` runs. When it answers, that is the answer and `B` never
    /// runs. When it answers nothing, `B` runs with what went wrong — the
    /// diagnostics `A` raised, rendered — as its `INPUT:`, so a repair stage
    /// reads the failure it is repairing.
    ///
    /// Caught diagnostics are handled: they leave the run's diagnostics and
    /// are reported as a [`crate::agents::ExecutionEvent::Rescued`] instead, so
    /// the trace still shows them and a host no longer counts them as the
    /// run's failure. Cost stays readable: `A`, plus `B` at most.
    Rescue {
        /// The attempt.
        body: Box<Expr>,
        /// What runs, given the failure as input, when the attempt answered
        /// nothing.
        fallback: Box<Expr>,
    },
    /// `(?# A B ...)`: items — an answer's enumerated items, as a list.
    ///
    /// One of the reading forms, beside `?`, `?~` and `?<`: the operands
    /// interpolate to text exactly as under `$`, nothing fires, and the text is
    /// read for its items — numbered or bulleted lines when it has any, every
    /// non-blank line when it has none. Each item is **held text**, `'"…"`:
    /// executed it answers its characters, interpolated it contributes them,
    /// and it never fires. So a model's list becomes a list a program can
    /// spread, count and fold over for free, and text still never becomes
    /// structure.
    Items(Vec<Expr>),
    /// `` `A ``: quasiquote — syntax with its holes filled where it is written.
    ///
    /// Everything `'` is, except that each `,name` inside is replaced by what
    /// `name` is bound to at the moment the backtick runs: syntax splices as
    /// itself, text arrives as held text `'"…"`. This is lexical capture made
    /// visible — every captured name is marked on the page where it is used —
    /// so an anonymous `~` can carry its surroundings without a hidden
    /// environment. A `,name` that names nothing bound stays as written, for a
    /// macro or a lambda's own parameters to fill later.
    Quasi(Box<Expr>),
    /// `(* topic A)`: supersede — correct what the record believes.
    ///
    /// The topic interpolates by the rules `$` uses and never fires; `A` runs
    /// and its answer is this form's answer, unchanged. Between the two, every
    /// line the topic reaches DIRECTLY and that is older than this form is
    /// buried: a later flashback on the subject returns the correction and not
    /// what it corrected.
    ///
    /// The language's only operation that makes evidence unreachable, and the
    /// answer to a limit the record otherwise has — a run that changes its mind
    /// holds both beliefs, and the older one keeps winning recalls it should
    /// have lost.
    ///
    /// Burying is a tombstone, not a deletion: ids stay stable, append order
    /// stays intact, and the buried text is still in the trace. Invisible to
    /// memory, visible in the account.
    Supersede {
        /// What the correction is about. Interpolated, never fired.
        topic: Box<Expr>,
        /// The work that produces the correction. Runs once.
        body: Box<Expr>,
    },
    /// `(@ check A)`: an invariant holding across every arrow in `A`.
    ///
    /// `+` reaches every prompt inside a subtree; this reaches every ARROW.
    /// After each stage, `check` runs with the pair as `INPUT:` and must answer
    /// exactly `0` or `1`. A `0` stops the chain and is reported, naming the
    /// edge — because an invariant that is violated and carries on is not one.
    ///
    /// It is not a macro, and cannot be: a macro wraps a form, but it cannot
    /// reach into a chain the caller wrote and instrument the arrows between
    /// its stages. That is the same reason `+` is an operator.
    ///
    /// Invariants do not apply inside their own check — otherwise checking an
    /// edge would check the edges of the check, forever.
    Invariant {
        /// The 0/1 rule. Receives `BEFORE:` and `AFTER:` as input.
        check: Box<Expr>,
        /// The scope it holds over.
        body: Box<Expr>,
    },
    /// `|A B ...|`: the numeric plane — quantity, and the operators read as
    /// arithmetic.
    ///
    /// The other pole of the emblem. Inside it nothing fires: a prompt is
    /// *read* rather than asked, and every form means what its abstract sense
    /// becomes when the values are quantities — `$` is the monoid operation and
    /// so addition, `[M]` is a fold, `^` is the inverse, `%` branches on sign,
    /// `/` is the regime the arithmetic works in.
    ///
    /// That is what makes `-` available at all: subtraction has no glyph in the
    /// text plane because 256 of 257 library macro names are hyphenated, and
    /// inside this boundary there are no macro names to break.
    ///
    /// **Free, always.** A numeric plane costs zero model calls, so cost stays
    /// readable off the page: you see the boundary, you know it spends nothing.
    /// The single exception is `><`, which must ask to have anything at all.
    ///
    /// A quantity crossing out is its decimal form, and a numeral crossing back
    /// in reads as itself — which is what lets a value bound in one plane be
    /// used in the other.
    Numeric(Vec<Expr>),
    /// `{A B ...}`: an imaginary space — work that leaves no evidence.
    ///
    /// Identical to [`Expr::Compose`] in nesting, operand order, and value.
    /// The one difference is what survives it: everything inside runs against a
    /// snapshot of the record which is discarded when the boundary closes, and
    /// only the space's own answer is appended — real, in ordinary production
    /// order, at the moment it crosses out.
    ///
    /// This is what lets a program explore without remembering the exploration.
    /// Six candidate routes cost six answers in the record, and a later
    /// flashback on the subject recalls five dead ends ranked against the one
    /// finding. Inside an imaginary space it recalls the finding alone.
    ///
    /// Nesting makes the modality relative: an inner space's answer crosses
    /// into its enclosing space's snapshot, not into the run's record. Only the
    /// outermost crossing is real.
    ///
    /// The wrapper is free, like a dream and a flashback and for the same
    /// reason: `{A}` costs exactly what `A` costs. What it changes is memory,
    /// never work — and never the trace, which shows everything that ran.
    Imaginary(Vec<Expr>),
    /// `($ A B ...)`: string composition. Each operand is interpolated to text
    /// (a prompt's characters, a symbol's name, a macro's expanded text, a
    /// nested composition) — nothing runs — and the assembled string then fires
    /// like a prompt in the position it occupies.
    Concat(Vec<Expr>),
    /// `(= name A body)`: run `A` once and name its answer for the body.
    ///
    /// The language's only binding of a *value*. A macro parameter binds
    /// syntax, which re-executes at every occurrence; a port binds something
    /// the host supplies. This binds what an expression here answered, so one
    /// answer can reach more than one place — and so the value a program
    /// judges is the value it returns.
    ///
    /// Eager and positional: `A` runs where the binding is written, before the
    /// body, exactly once. That is what keeps the cost of a program readable
    /// off the page.
    Bind {
        /// The name the answer is bound to for the extent of `body`.
        name: String,
        /// The expression whose answer is bound. Runs once.
        value: Box<Expr>,
        /// The scope in which the name stands for that answer.
        body: Box<Expr>,
    },
    /// `(! A)`: a dream — keep this answer beyond the run.
    ///
    /// Answers exactly what `A` answered and fires nothing of its own. Every
    /// answer already enters the record as it is produced; a dream is the mark
    /// that one of them should still be there tomorrow. Hosts that keep no
    /// durable memory may ignore the mark, and the program still means the
    /// same thing — which is why this is a wrapper and not a store.
    Dream(Box<Expr>),
    /// `(<-> A)` — think, and keep the thinking somewhere else.
    ///
    /// A model's reasoning is not its answer. It is usually longer than the
    /// answer, it is about how the answer was reached rather than about the
    /// subject, and a record that swallows it answers every later flashback
    /// with deliberation instead of findings. But it is also the most
    /// informative thing a run produces about WHY it did what it did, and
    /// discarding it is how a system becomes unable to explain itself.
    ///
    /// So this keeps both: the reasoning inside `A` is asked for and retained
    /// in its own context, and only the answer crosses into the record. The
    /// separation is the whole point — a program that wants the thinking asks
    /// for it, and one that wants the finding is not made to read around it.
    ///
    /// A wrapper, like a dream and an imaginary space and for the same reason:
    /// `(<-> A)` costs exactly what `A` costs. What it changes is where the
    /// thinking goes, never how much work is done.
    Thought(Box<Expr>),
    /// `(>-< A)` — answer without deliberating.
    ///
    /// The dual, and it closes rather than opens: no reasoning is asked for
    /// inside `A`. A reasoning model shares one budget between thinking and
    /// answering, so a gate that needs one token back should not spend three
    /// hundred deciding to say it — and a `%` condition, a judge, a
    /// classifier are exactly the places where deliberation buys nothing and
    /// crowds out the reply.
    ///
    /// Also a wrapper, and the cheaper of the two: it can only reduce what a
    /// call spends.
    Unthought(Box<Expr>),
    /// `(: level A)` — deliberate at a named effort over the whole of `A`.
    ///
    /// The rung between the two wrappers. `>-<` closes deliberation and `<->`
    /// asks for the model's own default; this asks for a stated amount of it,
    /// and it is the only one of the three that changes how much work is done
    /// rather than only where the thinking is kept. The two axes are
    /// orthogonal and compose: `(: max (<-> A))` thinks hard AND keeps the
    /// reasoning apart.
    ///
    /// Shaped like `(/ selector body)` because it is the same kind of thing —
    /// a modality that holds over a subtree, that an inner one overrides, and
    /// that is restored when the subtree closes. Several body forms are one
    /// body, as under `/`, `=` and `+`.
    ///
    /// `(: ,name A)` takes the rung from a value the run decided, exactly as
    /// `(/ ,m A)` takes a model.
    Effort {
        /// The rung asked for, or the name of one a run decides.
        level: EffortSelector,
        /// The expression evaluated under this binding.
        body: Box<Expr>,
    },
    /// `(? A B ...)`: a flashback — recall, not execution.
    ///
    /// The operands interpolate to a topic exactly as under `$`; the topic then
    /// resolves against the record and the remembered evidence becomes this
    /// form's answer. No model fires, and the answer is not appended back to
    /// the record, so recall neither costs a call nor feeds on itself. A topic
    /// the record holds nothing on answers with nothing.
    Flashback(Vec<Expr>),
    /// `(?~ topic)` searches the full charged context without calling a model.
    ContextSearch(Vec<Expr>),
    /// `?< selector <selector> ... >`: a structural context value.
    ContextSelect(Vec<Expr>),
    /// `([M] A B ...)`: branches execute first; `M` mediates their results.
    Square {
        /// Rebis code executed after all branches, with their ordered results.
        mediator: Box<Expr>,
        /// Independent worker expressions.
        branches: Vec<Expr>,
    },
    /// `(% condition when-one when-zero)`: a lazy binary gate.
    Conditional {
        /// Expression whose final answer must be exactly `0` or `1`.
        condition: Box<Expr>,
        /// Expression evaluated when the condition answers `1`.
        when_yes: Box<Expr>,
        /// Expression evaluated when the condition answers `0`.
        when_no: Box<Expr>,
    },
    /// `(-> a b)`: associative composition — run `a`, then run `b` with ONLY
    /// `a`'s own top-level answer as input, never anything fired before `a`
    /// or along the way. That is what makes it associative: `(-> (-> a b)
    /// c)` and `(-> a (-> b c))` both hand `c` `b`'s answer and nothing
    /// else, because neither grouping can see further back than the stage
    /// immediately before it — see `docs/ALGEBRA.md`. Real function
    /// composition, not accumulating context.
    Forward(Box<Expr>, Box<Expr>),
    /// `(<- a b)`: `Forward`'s dual — the same composition with its
    /// operands swapped: `(<- a b) ≡ (-> b a)` exactly.
    Backflow(Box<Expr>, Box<Expr>),
    /// `(.)`: the free identity — answers with whatever `input` already is,
    /// unchanged, firing nothing. `Forward`'s one true identity:
    /// `(-> a (.)) ≡ a` and `(-> (.) a) ≡ a` for every `a`, which nothing
    /// built from a real firing could ever satisfy — an arrow's stage is
    /// always a cost, and an identity, by definition, is not one.
    Identity,
    /// `(~ name (parameter ...) body)`: a named structural macro abstraction.
    Function {
        /// Function name.
        name: String,
        /// Lexically scoped parameter names.
        params: Vec<String>,
        /// Function body.
        body: Box<Expr>,
    },
    /// `(name argument ...)`.
    Call {
        /// Function name.
        name: String,
        /// Structural arguments.
        args: Vec<Expr>,
    },
    /// `(# module)`: load top-level macro definitions through the host resolver.
    Import {
        /// Host-defined module name.
        module: ModuleName,
    },
    /// `(&)`: obtain a value from outside, with no source named.
    ///
    /// The host decides how — a prompt, a queue, a waiting line of stdin — and
    /// may block until one arrives, so this is the language's "stop until it
    /// receives input". It answers with what it obtained and does nothing
    /// else: naming the value is `=`'s job and framing a block with it is
    /// `+`'s. One operator, one job.
    Ask,
    /// `(&: path)`: obtain a value the program named.
    ///
    /// The operand interpolates exactly as a `$` operand does — nothing fires —
    /// so a path can be built from parts. The core reads no file: the host is
    /// handed the name and decides whether it may be read at all, so a
    /// sandboxed host simply answers with nothing.
    Load(Box<Expr>),
    /// `(+ context body)`: frame everything in `body` with `context`.
    ///
    /// The context interpolates as a `$` operand does and fires nothing, so
    /// `+` costs exactly what its body costs. It reaches every prompt inside,
    /// ahead of the prompt's own text, and nested contexts accumulate
    /// outermost-first — nesting is narrowing, the same thing indentation
    /// means everywhere else.
    Context {
        /// The framing, interpolated once where the `+` is written.
        context: Box<Expr>,
        /// The scope it frames.
        body: Box<Expr>,
    },
}

/// Return the orientation dual of one expression without executing it.
///
/// This transformation is involutive: applying it twice returns the original
/// expression. Arrow direction is exchanged recursively, while prompts,
/// symbols, imports, macro definitions, and `$` text composition remain fixed.
/// Calls are wrapped in [`Expr::Invert`] so orchestration can expand their macro body first;
/// deterministic record evaluation treats an unresolved call as a fixed point.
#[must_use]
pub fn invert_syntax(expr: &Expr) -> Expr {
    match expr {
        Expr::Program(forms) => Expr::Program(forms.iter().map(invert_syntax).collect()),
        // Definitions stay fixed. Their calls are the expansion boundary, so
        // inverting both a definition body and its call would apply the dual
        // twice when they share a scope.
        // A flashback reads the record; it has no orientation to exchange, so
        // like `$` it is a fixed point of the dual.
        // Every fixed point of the dual: text has no orientation, and neither
        // has a name, an import, or an obtain.
        // An identity is a leaf with no sub-expression to recurse into and,
        // like `Ask`, no orientation of its own — a fixed point trivially.
        // Reading an answer's items and holding syntax have no orientation.
        Expr::Source
        | Expr::Meta(_)
        | Expr::Items(_)
        | Expr::Prompt(_)
        | Expr::Symbol(_)
        | Expr::Ask
        | Expr::Concat(_)
        | Expr::ContextSelect(_)
        | Expr::ContextSearch(_)
        | Expr::Flashback(_)
        | Expr::Function { .. }
        | Expr::Identity
        | Expr::Import { .. } => expr.clone(),
        Expr::Model { selector, body } => Expr::Model {
            selector: selector.clone(),
            body: Box::new(invert_syntax(body)),
        },
        // The name is fixed; both the expression that produces the value and
        // the scope that uses it still dualize.
        Expr::Bind { name, value, body } => Expr::Bind {
            name: name.clone(),
            value: Box::new(invert_syntax(value)),
            body: Box::new(invert_syntax(body)),
        },
        // A dream marks an answer; it has no orientation of its own, and the
        // expression whose answer is kept dualizes like any other.
        Expr::Dream(body) => Expr::Dream(Box::new(invert_syntax(body))),
        // Thought has no orientation to exchange — it is a modality of where
        // reasoning is kept, not a direction anything flows — so like `$` these
        // invert their body and stay themselves.
        Expr::Thought(body) => Expr::Thought(Box::new(invert_syntax(body))),
        Expr::Unthought(body) => Expr::Unthought(Box::new(invert_syntax(body))),
        // And an effort is a quantity of the same modality, so it inverts the
        // same way: the rung is fixed, the body dualizes.
        Expr::Effort { level, body } => Expr::Effort {
            level: level.clone(),
            body: Box::new(invert_syntax(body)),
        },
        Expr::Load(path) => Expr::Load(Box::new(invert_syntax(path))),
        Expr::Context { context, body } => Expr::Context {
            context: context.clone(),
            body: Box::new(invert_syntax(body)),
        },
        Expr::Quote(inner) => Expr::Quote(Box::new(invert_syntax(inner))),
        Expr::Learn(body) => Expr::Learn(Box::new(invert_syntax(body))),
        Expr::Quasi(inner) => Expr::Quasi(Box::new(invert_syntax(inner))),
        Expr::Unquote(inner) => Expr::Unquote(Box::new(invert_syntax(inner))),
        // A close ends a boundary; what it closes with dualizes like any group.
        Expr::Close(items) => Expr::Close(items.iter().map(invert_syntax).collect()),
        Expr::Rescue { body, fallback } => Expr::Rescue {
            body: Box::new(invert_syntax(body)),
            fallback: Box::new(invert_syntax(fallback)),
        },
        Expr::Invert(inner) => inner.as_ref().clone(),
        Expr::Compose(items) => Expr::Compose(items.iter().map(invert_syntax).collect()),
        Expr::Supersede { topic, body } => Expr::Supersede {
            topic: topic.clone(),
            body: Box::new(invert_syntax(body)),
        },
        Expr::Invariant { check, body } => Expr::Invariant {
            check: check.clone(),
            body: Box::new(invert_syntax(body)),
        },
        // Modality is not orientation. The dual recurses through an imaginary
        // space without touching the boundary itself, so a route drawn inside
        // one still inverts into its retrograde and `(^ (^ E))` is still `E`.
        Expr::Imaginary(items) => Expr::Imaginary(items.iter().map(invert_syntax).collect()),
        // Arithmetic has no orientation, so the plane is a fixed point entire.
        Expr::Numeric(items) => Expr::Numeric(items.clone()),
        Expr::Square { mediator, branches } => Expr::Square {
            mediator: Box::new(invert_syntax(mediator)),
            branches: branches.iter().map(invert_syntax).collect(),
        },
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => Expr::Conditional {
            condition: Box::new(invert_syntax(condition)),
            when_yes: Box::new(invert_syntax(when_yes)),
            when_no: Box::new(invert_syntax(when_no)),
        },
        Expr::Forward(left, right) => Expr::Backflow(
            Box::new(invert_syntax(left)),
            Box::new(invert_syntax(right)),
        ),
        Expr::Backflow(left, right) => Expr::Forward(
            Box::new(invert_syntax(left)),
            Box::new(invert_syntax(right)),
        ),
        // A call's syntax does not reveal its arrows. Preserve a deferred
        // inverter so the runtime can expand the macro before taking its dual.
        Expr::Call { .. } => Expr::Invert(Box::new(expr.clone())),
    }
}

/// A syntax error and its source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// Human-readable diagnostic.
    pub message: String,
    /// UTF-8 byte offset, when available.
    pub offset: Option<usize>,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
impl Error {
    fn at(message: impl Into<String>, offset: usize) -> Self {
        Self {
            message: message.into(),
            offset: Some(offset),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Open,
    Close,
    OpenSquare,
    CloseSquare,
    OpenBrace,
    CloseBrace,
    Source,
    Meta,
    /// `</>` — close.
    Finish,
    /// `%?` — rescue.
    Rescue,
    /// `?#` — items.
    Items,
    /// `` ` `` — quasiquote.
    Quasi,
    Thought,
    Unthought,
    Star,
    At,
    Bar,
    Forward,
    Backflow,
    Tilde,
    Quote,
    Unquote,
    Dollar,
    Question,
    /// `?~` — charged context search.
    ContextSearch,
    /// `?<` opens a structural context operation.
    ContextSelect,
    /// A nested context delimiter.
    ContextAngle,
    CloseContext,
    Bang,
    Equals,
    Load,
    Plus,
    Amp,
    Invert,
    Percent,
    Model,
    Effort,
    Prompt(String),
    Word(String),
}
struct Spanned {
    tok: Tok,
    offset: usize,
}

/// The lexical class of a token, for both parsing and syntax highlighting.
///
/// A highlighter maps these directly to colors; [`parse`] ignores
/// [`TokenKind::Whitespace`] and [`TokenKind::Comment`] and rejects
/// [`TokenKind::Invalid`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    /// `(` or `)`.
    Paren,
    /// `[` or `]`.
    Bracket,
    /// `{` or `}`.
    Brace,
    /// `<>` — source: the program itself.
    Source,
    /// `><` — meta: a prompt whose answer is Rebis.
    Meta,
    /// `</>` — close: end the enclosing boundary with an answer.
    Close,
    /// `%?` — rescue: an attempt, or a repair given its failure.
    Rescue,
    /// `?#` — items: an answer's enumerated items as a list.
    Items,
    /// `` ` `` — quasiquote: syntax with `,name` holes filled where it runs.
    Quasi,
    /// `<->` — thought kept, in its own context.
    Thought,
    /// `>-<` — thought closed: answer without deliberating.
    Unthought,
    /// `*` — supersede: correct what the record believes.
    Star,
    /// `@` — an invariant over every arrow in a subtree.
    At,
    /// `|` — the numeric plane.
    Bar,
    /// `~`.
    Tilde,
    /// `'`.
    Quote,
    /// `,`.
    Unquote,
    /// `$`.
    Dollar,
    /// `?`.
    Question,
    /// `?~` — charged context search.
    ContextSearch,
    /// `?<` opens a structural context operation.
    ContextSelect,
    /// A nested context delimiter.
    ContextAngle,
    /// `!`.
    Bang,
    /// `=`.
    Equals,
    /// `&:` — the two-character load.
    Load,
    /// `+`.
    Plus,
    /// `&`.
    Amp,
    /// `^`.
    Invert,
    /// `%`.
    Percent,
    /// The `/` that heads a routing form.
    Model,
    /// The `:` that heads an effort form.
    Effort,
    /// `->` — associative composition, with `(.)` as its identity.
    Forward,
    /// `<-` — the same composition, operands swapped.
    Backflow,
    /// A `"…"` quoted prompt; the span includes both quotes.
    Prompt,
    /// A bare word or symbol, including the `#` import head.
    Symbol,
    /// A `;` line comment, up to but not including the newline.
    Comment,
    /// A run of whitespace.
    Whitespace,
    /// A malformed run the parser rejects, such as an unterminated prompt.
    Invalid,
}

/// A lexical token and its UTF-8 byte span `start..end` in the source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    /// The token's lexical class.
    pub kind: TokenKind,
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

/// Decode a `"…"` prompt token's text into its string value. `text` begins with
/// the opening quote; `start` is its byte offset, used to place errors. Walks
/// the token honoring escapes, so it correctly reports an unterminated prompt
/// (no closing quote reached) regardless of how the lexer spanned it.
fn decode_prompt(text: &str, start: usize) -> Result<String, Error> {
    let mut out = String::new();
    let mut chars = text.char_indices();
    chars.next(); // opening quote
    loop {
        match chars.next() {
            None => return Err(Error::at("unterminated quoted prompt", start)),
            Some((_, '"')) => return Ok(out),
            Some((_, '\\')) => match chars.next() {
                None => return Err(Error::at("unterminated escape in prompt", start)),
                Some((escaped_rel, escaped)) => out.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    '"' => '"',
                    '\\' => '\\',
                    other => {
                        return Err(Error::at(
                            format!("unknown escape `\\{other}` in prompt"),
                            start + escaped_rel,
                        ))
                    }
                }),
            },
            Some((_, ch)) => out.push(ch),
        }
    }
}

/// True for a character that breaks a bare word: whitespace, a structural
/// punctuation mark, or a quote. Shared by the word scan so the lexer and any
/// re-scan agree on symbol boundaries.
fn breaks_word(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '(' | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '~'
                | '\''
                | ','
                | '$'
                | '?'
                | '!'
                | '='
                | '&'
                | '+'
                | '^'
                | '%'
                | '*'
                | '@'
                | '|'
                | '"'
                | ';'
                | '`'
        )
}

/// The single-character structural token a character heads, if any.
fn single_kind(c: char) -> Option<TokenKind> {
    match c {
        '(' | ')' => Some(TokenKind::Paren),
        '[' | ']' => Some(TokenKind::Bracket),
        '{' | '}' => Some(TokenKind::Brace),
        '*' => Some(TokenKind::Star),
        '|' => Some(TokenKind::Bar),
        '@' => Some(TokenKind::At),
        '~' => Some(TokenKind::Tilde),
        '\'' => Some(TokenKind::Quote),
        ',' => Some(TokenKind::Unquote),
        '$' => Some(TokenKind::Dollar),
        '+' => Some(TokenKind::Plus),
        '?' => Some(TokenKind::Question),
        '!' => Some(TokenKind::Bang),
        '=' => Some(TokenKind::Equals),
        '&' => Some(TokenKind::Amp),
        '^' => Some(TokenKind::Invert),
        '%' => Some(TokenKind::Percent),
        '`' => Some(TokenKind::Quasi),
        _ => None,
    }
}

/// Advance past a `"…"` prompt at char index `start` (the opening quote),
/// honoring escapes; returns the char index just past it, or the end of input
/// when the prompt is never closed.
fn scan_prompt(chars: &[(usize, char)], start: usize) -> usize {
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i].1 {
            // Skip the escape and its target; the bound stops a trailing `\`.
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// Advance past a bare word at char index `start`; returns the char index just
/// past it. `->` and `<-` end a word so an arrow is never absorbed into one.
fn scan_word(chars: &[(usize, char)], start: usize, context: bool) -> usize {
    let mut i = start;
    while i < chars.len() {
        let ch = chars[i].1;
        let next = chars.get(i + 1).map(|x| x.1);
        if breaks_word(ch)
            || (context && matches!(ch, '<' | '>'))
            || (ch == '-' && next == Some('>'))
            // Only the WHOLE `>-<` ends a word. Breaking on `>-` alone was a
            // hang: `>-<` is a token but `>-x` is not, so a word starting with
            // one broke at its own first character, scanned nothing, and the
            // tokenizer sat on a zero-length token forever. `->` needs no such
            // care because the arrow is always a token.
            || (ch == '>'
                && next == Some('-')
                && chars.get(i + 2).map(|x| x.1) == Some('<'))
            || (ch == '<' && next == Some('-'))
            || (ch == '<' && next == Some('>'))
            || (ch == '<' && next == Some('/') && chars.get(i + 2).map(|x| x.1) == Some('>'))
            || (ch == '>' && next == Some('<'))
        {
            break;
        }
        i += 1;
    }
    i
}

/// Tokenize source into a lossless, in-order sequence of spanned tokens.
///
/// Every byte of `src` belongs to exactly one token — whitespace and comments
/// included — so a syntax highlighter can color an entire buffer by mapping
/// each [`TokenKind`] to a style, with no lexer of its own. This never fails:
/// an unterminated prompt still yields a [`TokenKind::Prompt`] span so text
/// being typed stays highlighted. [`parse`] applies the remaining rules —
/// escape validity, prompt termination, nesting depth — that decide whether a
/// lexically spanned program is a syntax error.
#[must_use]
pub fn tokens(src: &str) -> Vec<Token> {
    let chars: Vec<(usize, char)> = src.char_indices().collect();
    let bytes = src.len();
    let end_of = |idx: usize| chars.get(idx).map_or(bytes, |(at, _)| *at);
    let arrow_at = |i: usize, head: char, tail: char| {
        chars[i].1 == head && chars.get(i + 1).map(|x| x.1) == Some(tail)
    };
    // The thought pair is three characters over the same glyphs the arrows and
    // `<>` / `><` are built from — the language adds no token for this.
    let angle3_at = |i: usize, head: char, mid: char, tail: char| {
        chars[i].1 == head
            && chars.get(i + 1).map(|x| x.1) == Some(mid)
            && chars.get(i + 2).map(|x| x.1) == Some(tail)
    };
    let mut out = Vec::new();
    let mut i = 0;
    let mut grouping = 0usize;
    let mut context_frames = Vec::new();
    while i < chars.len() {
        let in_context = context_frames.last() == Some(&grouping);
        let (at, c) = chars[i];
        // Each arm reports the token's kind and the char index just past it; the
        // push and the cursor advance happen once, below.
        let (kind, next) = if arrow_at(i, '&', ':') {
            // Two characters, checked before the one-character arm so a bare
            // `&` never swallows the `:` that makes it a load.
            (TokenKind::Load, i + 2)
        } else if arrow_at(i, '?', '<') {
            (TokenKind::ContextSelect, i + 2)
        } else if in_context
            && ((c == '>' && !angle3_at(i, '>', '-', '<'))
                || (c == '<' && !arrow_at(i, '<', '-') && !arrow_at(i, '<', '>')))
        {
            (TokenKind::ContextAngle, i + 1)
        } else if arrow_at(i, '?', '~') {
            (TokenKind::ContextSearch, i + 2)
        // Two characters over glyphs that already mean something, checked
        // before the one-character arm for the same reason `?~` is: `%?` is
        // `%` choosing on whether there was an answer, and `?#` is the reading
        // family counting items. Neither pair meant anything unspaced.
        } else if arrow_at(i, '?', '#') {
            (TokenKind::Items, i + 2)
        } else if arrow_at(i, '%', '?') {
            (TokenKind::Rescue, i + 2)
        } else if let Some(kind) = single_kind(c) {
            (kind, i + 1)
        } else if c.is_whitespace() {
            let mut j = i;
            while j < chars.len() && chars[j].1.is_whitespace() {
                j += 1;
            }
            (TokenKind::Whitespace, j)
        } else if c == ';' {
            // A `;` outside a prompt comments to end of line; inside a prompt it
            // is text, consumed by the prompt scan before reaching here.
            let mut j = i;
            while j < chars.len() && chars[j].1 != '\n' {
                j += 1;
            }
            (TokenKind::Comment, j)
        } else if c == '"' {
            (TokenKind::Prompt, scan_prompt(&chars, i))
        } else if c == '/' && i > 0 && chars[i - 1].1 == '(' {
            // A slash immediately after an opening parenthesis heads a routing
            // form. Requiring adjacency to the `(` keeps `/` available inside
            // symbols — `std/loops` is one word — and lets an invalid module
            // path such as `/root` reach the module-name validator unchanged.
            (TokenKind::Model, i + 1)
        } else if c == ':' && i > 0 && chars[i - 1].1 == '(' {
            // The same rule as the slash, for the same reason: a colon heads an
            // effort form only where a form can start. Everywhere else it stays
            // an ordinary word character, which is what keeps `claude:opus5` and
            // every other provider selector one word.
            (TokenKind::Effort, i + 1)
        // Three characters first: `<->` would otherwise lex as `<-` and a
        // stray `>`, which is the arrow it is deliberately built out of.
        } else if angle3_at(i, '<', '-', '>') {
            (TokenKind::Thought, i + 3)
        // The closing tag of `<>`: the same pair, with the slash that closes.
        } else if angle3_at(i, '<', '/', '>') {
            (TokenKind::Close, i + 3)
        } else if angle3_at(i, '>', '-', '<') {
            (TokenKind::Unthought, i + 3)
        } else if arrow_at(i, '-', '>') {
            (TokenKind::Forward, i + 2)
        } else if arrow_at(i, '<', '-') {
            (TokenKind::Backflow, i + 2)
        // Both are two characters over the same pair the arrows use, so they
        // are checked here, beside them, where the distinction is one glyph.
        } else if arrow_at(i, '<', '>') {
            (TokenKind::Source, i + 2)
        } else if arrow_at(i, '>', '<') {
            (TokenKind::Meta, i + 2)
        } else {
            (TokenKind::Symbol, scan_word(&chars, i, in_context))
        };
        match kind {
            TokenKind::ContextSelect => context_frames.push(grouping),
            TokenKind::ContextAngle if c == '<' => context_frames.push(grouping),
            TokenKind::ContextAngle => {
                context_frames.pop();
            }
            TokenKind::Paren | TokenKind::Bracket | TokenKind::Brace => {
                if matches!(c, '(' | '[' | '{') {
                    grouping += 1;
                } else {
                    grouping = grouping.saturating_sub(1);
                }
            }
            _ => {}
        }
        out.push(Token {
            kind,
            start: at,
            end: end_of(next),
        });
        // Every arm must consume at least one character. One that does not
        // leaves the cursor where it was and the loop never ends — a hang
        // rather than a parse error, which is the worst way for a lexer to be
        // wrong: nothing is reported and the process simply stops responding.
        debug_assert!(next > i, "token rule consumed nothing at {i}");
        i = next.max(i + 1);
    }
    out
}

/// Adapt the lossless token stream to the parser's significant-token view:
/// whitespace and comments are dropped, prompt escapes are decoded, and a
/// malformed token becomes a syntax error at its offset.
fn lex(src: &str) -> Result<Vec<Spanned>, Error> {
    let mut out = Vec::new();
    for Token { kind, start, end } in tokens(src) {
        let text = &src[start..end];
        let tok = match kind {
            TokenKind::Whitespace | TokenKind::Comment => continue,
            TokenKind::Paren if text == "(" => Tok::Open,
            TokenKind::Paren => Tok::Close,
            TokenKind::Bracket if text == "[" => Tok::OpenSquare,
            TokenKind::Bracket => Tok::CloseSquare,
            TokenKind::Brace if text == "{" => Tok::OpenBrace,
            TokenKind::Brace => Tok::CloseBrace,
            TokenKind::Source => Tok::Source,
            TokenKind::Meta => Tok::Meta,
            TokenKind::Close => Tok::Finish,
            TokenKind::Rescue => Tok::Rescue,
            TokenKind::Items => Tok::Items,
            TokenKind::Quasi => Tok::Quasi,
            TokenKind::Thought => Tok::Thought,
            TokenKind::Unthought => Tok::Unthought,
            TokenKind::Star => Tok::Star,
            TokenKind::At => Tok::At,
            TokenKind::Bar => Tok::Bar,
            TokenKind::Tilde => Tok::Tilde,
            TokenKind::Quote => Tok::Quote,
            TokenKind::Unquote => Tok::Unquote,
            TokenKind::Dollar => Tok::Dollar,
            TokenKind::Question => Tok::Question,
            TokenKind::ContextSearch => Tok::ContextSearch,
            TokenKind::ContextSelect => Tok::ContextSelect,
            TokenKind::ContextAngle if text == "<" => Tok::ContextAngle,
            TokenKind::ContextAngle => Tok::CloseContext,
            TokenKind::Bang => Tok::Bang,
            TokenKind::Equals => Tok::Equals,
            TokenKind::Load => Tok::Load,
            TokenKind::Plus => Tok::Plus,
            TokenKind::Amp => Tok::Amp,
            TokenKind::Invert => Tok::Invert,
            TokenKind::Percent => Tok::Percent,
            // The token is the bare `/`. Its selector is the word after it,
            // validated where the form is parsed — so an invalid selector is
            // reported as a bad routing form rather than as a stray token.
            TokenKind::Model => Tok::Model,
            // As with the slash: the token is the bare `:`, and the rung after
            // it is validated where the form is parsed, so `(: wombat …)` is
            // reported as a bad effort form rather than as a stray token.
            TokenKind::Effort => Tok::Effort,
            TokenKind::Forward => Tok::Forward,
            TokenKind::Backflow => Tok::Backflow,
            TokenKind::Prompt => Tok::Prompt(decode_prompt(text, start)?),
            TokenKind::Symbol => Tok::Word(text.to_string()),
            TokenKind::Invalid => {
                return Err(Error::at(
                    format!(
                        "unexpected character `{}`",
                        text.chars().next().unwrap_or(' ')
                    ),
                    start,
                ))
            }
        };
        out.push(Spanned { tok, offset: start });
    }
    Ok(out)
}

fn validate_limits(toks: &[Spanned]) -> Result<(), Error> {
    let mut structural_depth = 0usize;
    let mut prefix_depth = 0usize;
    for token in toks {
        match token.tok {
            Tok::Open
            | Tok::OpenSquare
            | Tok::OpenBrace
            | Tok::ContextSelect
            | Tok::ContextAngle => {
                structural_depth += 1;
                prefix_depth = 0;
                if structural_depth > MAX_SYNTAX_DEPTH {
                    return Err(Error::at("maximum syntax depth exceeded", token.offset));
                }
            }
            Tok::Close | Tok::CloseSquare | Tok::CloseBrace | Tok::CloseContext => {
                structural_depth = structural_depth.saturating_sub(1);
                prefix_depth = 0;
            }
            Tok::Quote | Tok::Quasi | Tok::Unquote => {
                prefix_depth += 1;
                if prefix_depth > MAX_SYNTAX_DEPTH {
                    return Err(Error::at("maximum syntax depth exceeded", token.offset));
                }
            }
            _ => prefix_depth = 0,
        }
    }
    Ok(())
}

/// Parse one Rebis expression or a Lisp-style sequence of top-level forms.
///
/// # Errors
///
/// Returns a diagnostic with a UTF-8 byte offset when the source is malformed.
/// Multiple top-level forms become one implicit [`Expr::Program`], preserving
/// the lexical scope of definitions without changing what parentheses mean.
pub fn parse(src: &str) -> Result<Expr, Error> {
    if src.len() > MAX_SOURCE_BYTES {
        return Err(Error::at("maximum source size exceeded", MAX_SOURCE_BYTES));
    }
    let toks = lex(src)?;
    validate_limits(&toks)?;
    let mut pos = 0;
    let mut forms = Vec::new();
    while pos < toks.len() {
        forms.push(parse_expr(&toks, &mut pos, src.len())?);
    }
    match forms.len() {
        0 => Err(Error {
            message: "empty expression".into(),
            offset: Some(src.len()),
        }),
        1 => forms.into_iter().next().ok_or_else(|| Error {
            message: "empty expression".into(),
            offset: Some(src.len()),
        }),
        _ => Ok(Expr::Program(forms)),
    }
}

/// The delimiter a run of operands is gathered up to.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Closer {
    Paren,
    Square,
    Brace,
    Bar,
}

impl Closer {
    /// The token that ends this run.
    fn matches(self, tok: &Tok) -> bool {
        matches!(
            (self, tok),
            (Closer::Paren, Tok::Close)
                | (Closer::Square, Tok::CloseSquare)
                | (Closer::Brace, Tok::CloseBrace)
                | (Closer::Bar, Tok::Bar)
        )
    }

    /// What to say when the source ran out before it arrived.
    fn unbalanced(self) -> &'static str {
        match self {
            Closer::Paren => "unbalanced `(`",
            Closer::Square => "unbalanced `[`",
            Closer::Brace => "unbalanced `{`",
            Closer::Bar => "unbalanced `|`",
        }
    }
}

/// An operator glyph found where a value was expected, not where `(`
/// already committed it to heading a fresh form — `(-> a b)` still parses
/// exactly as it always has, since `parse_group` claims that token before
/// `items_until` ever sees it. This is the *other* place the same glyph can
/// appear: as a bare, unquoted operand — `(combine -> a b)` — becoming a
/// value a macro parameter can hold, exactly the way a name already can.
///
/// This is a NAME, not necessarily a dispatchable one: whether `expand_call`
/// can dynamically build the operator this name stands for (see
/// `agents::apply_operator`, `agents::OPERATOR_NAMES`) is a separate,
/// narrower question from whether the glyph can be written as a value at
/// all. `~` is included here — a bare `~` is a legal value, the same way
/// `'("~")` already named it for `><`'s own knowledge-graph context — but
/// stays out of `OPERATOR_NAMES`, since `(~ (params) body)` already has its
/// own complete first-class-value story as an anonymous macro and defining
/// one dynamically from a flat operand list is not a shape anything needs.
/// `=`, `#`, `+` remain excluded: binding/definitional forms a flat operand
/// list cannot express, and neither reserved nor collision-prone enough to
/// need a bare reading. `[]` has no single token here — see
/// `mediator_symbol` just below, called from `items_until` directly for its
/// two-token case.
const fn operator_symbol(tok: &Tok) -> Option<&'static str> {
    match tok {
        Tok::Forward => Some("->"),
        Tok::Backflow => Some("<-"),
        Tok::Percent => Some("%"),
        Tok::Dollar => Some("$"),
        Tok::Meta => Some("><"),
        Tok::Finish => Some("</>"),
        Tok::Rescue => Some("%?"),
        Tok::Items => Some("?#"),
        Tok::Question => Some("?"),
        Tok::ContextSearch => Some("?~"),
        Tok::Bang => Some("!"),
        Tok::Star => Some("*"),
        Tok::At => Some("@"),
        Tok::Invert => Some("^"),
        Tok::Tilde => Some("~"),
        _ => None,
    }
}

fn items_until(
    toks: &[Spanned],
    pos: &mut usize,
    end: usize,
    closer: Closer,
) -> Result<Vec<Expr>, Error> {
    let mut items = Vec::new();
    loop {
        match toks.get(*pos) {
            Some(Spanned { tok, .. }) if closer.matches(tok) => break,
            None => return Err(Error::at(closer.unbalanced(), end)),
            Some(Spanned {
                tok:
                    Tok::Word(_)
                    | Tok::Prompt(_)
                    | Tok::Quote
                    | Tok::Quasi
                    | Tok::Unquote
                    | Tok::Open
                    | Tok::OpenBrace
                    | Tok::Bar
                    | Tok::ContextSelect
                    | Tok::Source,
                ..
            }) => items.push(parse_expr(toks, pos, end)?),
            Some(Spanned { tok, .. }) if operator_symbol(tok).is_some() => {
                items.push(Expr::Symbol(
                    operator_symbol(tok).expect("checked above").to_string(),
                ));
                *pos += 1;
            }
            // `[]` — the mediator square, unapplied, as a bare name. Unlike
            // every other glyph here it has no single token: a real
            // mediator square always opens with `(` immediately before it
            // (`parse_group`'s own head check claims that), so `[` reaching
            // this loop at all already means it is not one — and the only
            // other legal reading left for it is the empty pair naming the
            // form itself, exactly as `'("[]")` already could for `><`'s
            // knowledge-graph context.
            Some(Spanned {
                tok: Tok::OpenSquare,
                ..
            }) if matches!(
                toks.get(*pos + 1).map(|next| &next.tok),
                Some(Tok::CloseSquare)
            ) =>
            {
                items.push(Expr::Symbol("[]".to_string()));
                *pos += 2;
            }
            Some(Spanned { offset, .. }) => {
                return Err(Error::at("unexpected structural token", *offset))
            }
        }
    }
    Ok(items)
}

fn fold_arrow(mut items: Vec<Expr>, forward: bool, at: usize) -> Result<Expr, Error> {
    if items.len() < 2 {
        return Err(Error::at("an arrow needs at least two operands", at));
    }
    let mut acc = items.remove(0);
    for item in items {
        acc = if forward {
            Expr::Forward(Box::new(acc), Box::new(item))
        } else {
            Expr::Backflow(Box::new(acc), Box::new(item))
        };
    }
    Ok(acc)
}

#[allow(clippy::too_many_lines)] // Validate the complete macro header and body.
fn parse_function(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    // `~` may omit its name: `(~ (v) body)` is the anonymous abstraction, and
    // the two are told apart by what follows — a list opens a parameter list, a
    // word names the macro. Unambiguous, and no new glyph.
    //
    // An anonymous macro is not defined anywhere; it is a VALUE, produced like
    // any other syntax. `=` names it, and calling that name runs it — the same
    // path a quoted program already takes.
    let anonymous = matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Open));
    let name = if anonymous {
        // The one name no source can write, so it can never collide with a
        // macro someone defined. Bound sites replace it with the caller's
        // spelling, so nothing a person reads carries it.
        String::new()
    } else {
        match toks.get(*pos) {
            Some(Spanned {
                tok: Tok::Word(name),
                ..
            }) => name.clone(),
            Some(token) => return Err(Error::at("expected function name", token.offset)),
            None => return Err(Error::at("unfinished function definition", end)),
        }
    };
    if !anonymous && name == "#" {
        return Err(Error::at("`#` is reserved for module imports", at));
    }
    if !anonymous && name == "operate" {
        return Err(Error::at(
            "`operate` is reserved for dynamically dispatching an operator by name",
            at,
        ));
    }
    if !anonymous && name == "." {
        return Err(Error::at(
            "`.` is reserved for the free identity, `->`'s neutral element",
            at,
        ));
    }
    if !anonymous && matches!(name.as_str(), "_" | "__") {
        return Err(Error::at(
            "`_` and `__` are reserved for declarations and checked categorical terms \
             (docs/CATEGORY.md)",
            at,
        ));
    }
    if !anonymous {
        *pos += 1;
    }
    if !matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Open)) {
        return Err(Error::at("function parameters must be a list", at));
    }
    *pos += 1;
    let mut params = Vec::new();
    while let Some(token) = toks.get(*pos) {
        match &token.tok {
            Tok::Word(param) => {
                if params.contains(param) {
                    return Err(Error::at(
                        format!("duplicate function parameter `{param}`"),
                        token.offset,
                    ));
                }
                params.push(param.clone());
                *pos += 1;
            }
            // `,rest` GATHERS. `,` means *a list goes here* wherever it is
            // written; at a call site it spreads a list into arguments, and
            // here it collects arguments back into one. Same glyph, same
            // meaning, direction decided by position — which is how the two
            // planes read the other operators too.
            //
            // Stored as written, comma and all, so the formatter round-trips
            // for free and the name can never collide with an ordinary
            // parameter: `,` is punctuation and no word token contains it.
            Tok::Unquote => {
                let Some(Spanned {
                    tok: Tok::Word(param),
                    ..
                }) = toks.get(*pos + 1)
                else {
                    return Err(Error::at("`,` needs a parameter name", token.offset));
                };
                if params.contains(param) {
                    return Err(Error::at(
                        format!("duplicate function parameter `{param}`"),
                        token.offset,
                    ));
                }
                params.push(format!(",{param}"));
                *pos += 2;
                // Everything after it would never be reached, so saying so is
                // better than binding it to nothing.
                if !matches!(toks.get(*pos).map(|t| &t.tok), Some(Tok::Close)) {
                    return Err(Error::at(
                        "a gathering parameter is the last one",
                        token.offset,
                    ));
                }
            }
            Tok::Close => break,
            _ => {
                return Err(Error::at(
                    "function parameters must be symbols",
                    token.offset,
                ))
            }
        }
    }
    if !matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Close)) {
        return Err(Error::at("unbalanced function parameter list", end));
    }
    *pos += 1;
    let body = parse_expr(toks, pos, end)?;
    if !matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Close)) {
        return Err(Error::at("a function definition has exactly one body", at));
    }
    *pos += 1;
    Ok(Expr::Function {
        name,
        params,
        body: Box::new(body),
    })
}

/// `(/ selector body …)` — routing.
fn parse_route(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    let selector = match toks.get(*pos) {
        Some(Spanned {
            tok: Tok::Word(word),
            offset,
        }) => {
            let selector = ModelSelector::try_from(word.as_str())
                .map_err(|error| Error::at(error.to_string(), *offset))?;
            *pos += 1;
            selector
        }
        // `(/ ,m …)` — the model is whatever `m` stands for. A program that
        // chooses its correspondent at run time could not be written before
        // this: the selector was fixed where it was typed, so a macro could not
        // take one and a run could not decide one.
        Some(Spanned {
            tok: Tok::Unquote,
            offset,
        }) => {
            let Some(Spanned {
                tok: Tok::Word(name),
                ..
            }) = toks.get(*pos + 1)
            else {
                return Err(Error::at("`,` needs a name to look up", *offset));
            };
            let selector = ModelSelector::try_from(format!(",{name}").as_str())
                .map_err(|error| Error::at(error.to_string(), *offset))?;
            *pos += 2;
            selector
        }
        _ => {
            return Err(Error::at(
                "a `/` route needs a bare model selector, or `,name` for one a run decides",
                at,
            ))
        }
    };
    let operands = items_until(toks, pos, end, Closer::Paren)?;
    if operands.is_empty() {
        return Err(Error::at(
            "a `/` route needs something to route — `(/ selector body)`",
            at,
        ));
    }
    *pos += 1;
    // Several body forms are one body, as under `=` and `+`.
    let body = if operands.len() == 1 {
        operands.into_iter().next().expect("length checked")
    } else {
        Expr::Compose(operands)
    };
    Ok(Expr::Model {
        selector,
        body: Box::new(body),
    })
}

/// `(: level body …)` — effort.
///
/// A clone of [`parse_route`]'s shape, because it is the same kind of form: a
/// modality that holds over a subtree. The only difference is the vocabulary —
/// there are four rungs and the language knows all of them, where a model
/// selector is opaque and the host knows what it means.
fn parse_effort(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    let level = match toks.get(*pos) {
        Some(Spanned {
            tok: Tok::Word(word),
            offset,
        }) => {
            let level = Effort::try_from(word.as_str())
                .map_err(|error| Error::at(error.to_string(), *offset))?;
            *pos += 1;
            EffortSelector::Said(level)
        }
        // `(: ,e …)` — the rung is whatever `e` stands for, so a macro can take
        // one and a loop can raise its own effort as it closes on an answer.
        Some(Spanned {
            tok: Tok::Unquote,
            offset,
        }) => {
            let Some(Spanned {
                tok: Tok::Word(name),
                ..
            }) = toks.get(*pos + 1)
            else {
                return Err(Error::at("`,` needs a name to look up", *offset));
            };
            *pos += 2;
            EffortSelector::Named(name.clone())
        }
        _ => {
            return Err(Error::at(
                "a `:` effort needs a rung — `low`, `medium`, `high` or `max` — \
                 or `,name` for one a run decides",
                at,
            ))
        }
    };
    let operands = items_until(toks, pos, end, Closer::Paren)?;
    if operands.is_empty() {
        return Err(Error::at(
            "a `:` effort needs something to think about — `(: level body)`",
            at,
        ));
    }
    *pos += 1;
    // Several body forms are one body, as under `/`, `=` and `+`.
    let body = if operands.len() == 1 {
        operands.into_iter().next().expect("length checked")
    } else {
        Expr::Compose(operands)
    };
    Ok(Expr::Effort {
        level,
        body: Box::new(body),
    })
}

/// `(+ context body …)` — framing.
///
/// Its own function for the same reason `parse_bind` is: the dispatch is
/// entered once per level of nesting and pays for every local any arm declares.
fn parse_context(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    let mut operands = items_until(toks, pos, end, Closer::Paren)?;
    if operands.len() < 2 {
        return Err(Error::at(
            "a `+` needs a framing and a body — `(+ context body)`",
            at,
        ));
    }
    *pos += 1;
    let context = operands.remove(0);
    // Several body forms are one body, as under `=`.
    let body = if operands.len() == 1 {
        operands.into_iter().next().expect("length checked")
    } else {
        Expr::Compose(operands)
    };
    Ok(Expr::Context {
        context: Box::new(context),
        body: Box::new(body),
    })
}

/// `(= name A body …)` — a binding.
///
/// Its own function for the same reason `parse_dream` is: the dispatch is
/// entered once per level of nesting and pays for every local any arm declares.
fn parse_bind(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    let name = match toks.get(*pos) {
        Some(Spanned {
            tok: Tok::Word(name),
            ..
        }) => {
            *pos += 1;
            name.clone()
        }
        _ => return Err(Error::at("a `=` binding needs a bare name", at)),
    };
    if name == "#" {
        return Err(Error::at("`#` is reserved for module imports", at));
    }
    if name == "operate" {
        return Err(Error::at(
            "`operate` is reserved for dynamically dispatching an operator by name",
            at,
        ));
    }
    if name == "." {
        return Err(Error::at(
            "`.` is reserved for the free identity, `->`'s neutral element",
            at,
        ));
    }
    if matches!(name.as_str(), "_" | "__") {
        return Err(Error::at(
            "`_` and `__` are reserved for declarations and checked categorical terms \
             (docs/CATEGORY.md)",
            at,
        ));
    }
    let mut operands = items_until(toks, pos, end, Closer::Paren)?;
    if operands.len() < 2 {
        return Err(Error::at(
            "a `=` binding needs a value and a body — `(= name value body)`",
            at,
        ));
    }
    *pos += 1;
    let value = operands.remove(0);
    // Several body forms are one body, exactly as they are under `&`.
    let body = if operands.len() == 1 {
        operands.into_iter().next().expect("length checked")
    } else {
        Expr::Compose(operands)
    };
    Ok(Expr::Bind {
        name,
        value: Box::new(value),
        body: Box::new(body),
    })
}

/// `(! A)` — a dream, which keeps exactly one expression's answer.
///
/// Its own function rather than an arm of the dispatch, like `parse_function`:
/// the dispatch is entered once per nesting level, so a local it only needs
/// for one form is stack every other form pays for. A `Vec` and an `Expr` of
/// it were enough to overflow a test thread at the documented maximum depth.
fn parse_dream(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    let mut operands = items_until(toks, pos, end, Closer::Paren)?;
    // Exactly one: a dream keeps ITS ANSWER, and a form with two operands has
    // two answers. `(! (a b))` is how you keep the answer of a group.
    if operands.len() != 1 {
        return Err(Error::at(
            if operands.is_empty() {
                "a `!` dream needs one expression to keep"
            } else {
                "a `!` dream keeps exactly one expression — group them with `( )`"
            },
            at,
        ));
    }
    let body = operands.pop().expect("exactly one operand");
    *pos += 1;
    Ok(Expr::Dream(Box::new(body)))
}

// One recursive-descent arm per prefix form. Splitting it would scatter a
// single dispatch over helpers that only ever have one caller, and hide which
// forms are handled here.
#[allow(clippy::too_many_lines)]
fn parse_group(toks: &[Spanned], pos: &mut usize, end: usize, at: usize) -> Result<Expr, Error> {
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Tilde)) {
        *pos += 1;
        return parse_function(toks, pos, end, at);
    }
    if matches!(
        toks.get(*pos).map(|token| &token.tok),
        Some(Tok::OpenSquare)
    ) {
        *pos += 1;
        let mediator_items = items_until(toks, pos, end, Closer::Square)?;
        if mediator_items.len() != 1 {
            return Err(Error::at(
                "a mediator square contains exactly one atom or Rebis block",
                at,
            ));
        }
        *pos += 1;
        let branches = items_until(toks, pos, end, Closer::Paren)?;
        if branches.is_empty() {
            return Err(Error::at("a mediator square needs at least one branch", at));
        }
        *pos += 1;
        return Ok(Expr::Square {
            mediator: Box::new(mediator_items.into_iter().next().expect("length checked")),
            branches,
        });
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Star)) {
        *pos += 1;
        let mut operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() < 2 {
            return Err(Error::at(
                "a `*` needs a topic and the work that corrects it — `(* topic body)`",
                at,
            ));
        }
        *pos += 1;
        let topic = operands.remove(0);
        // Several body forms are one body, as under `=` and `+`.
        let body = if operands.len() == 1 {
            operands.into_iter().next().expect("length checked")
        } else {
            Expr::Compose(operands)
        };
        return Ok(Expr::Supersede {
            topic: Box::new(topic),
            body: Box::new(body),
        });
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::At)) {
        *pos += 1;
        let mut operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() < 2 {
            return Err(Error::at(
                "an `@` needs a rule and the scope it holds over — `(@ check body)`",
                at,
            ));
        }
        *pos += 1;
        let check = operands.remove(0);
        let body = if operands.len() == 1 {
            operands.into_iter().next().expect("length checked")
        } else {
            Expr::Compose(operands)
        };
        return Ok(Expr::Invariant {
            check: Box::new(check),
            body: Box::new(body),
        });
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Meta)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.is_empty() {
            return Err(Error::at("a `><` needs something to write about", at));
        }
        *pos += 1;
        return Ok(Expr::Meta(operands));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Finish)) {
        *pos += 1;
        // Zero operands is legal: `(</>)` closes with nothing, a stop rather
        // than an answer. Several are one group, as under `{ }`.
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        *pos += 1;
        return Ok(Expr::Close(operands));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Rescue)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() != 2 {
            return Err(Error::at(
                "a `%?` rescue needs exactly two operands — `(%? attempt repair)`",
                at,
            ));
        }
        *pos += 1;
        let mut operands = operands.into_iter();
        return Ok(Expr::Rescue {
            body: Box::new(operands.next().expect("length checked")),
            fallback: Box::new(operands.next().expect("length checked")),
        });
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Items)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.is_empty() {
            return Err(Error::at("a `?#` needs the text to read items from", at));
        }
        *pos += 1;
        return Ok(Expr::Items(operands));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Dollar)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.is_empty() {
            return Err(Error::at(
                "a `$` composition needs at least one operand",
                at,
            ));
        }
        *pos += 1;
        return Ok(Expr::Concat(operands));
    }
    if matches!(
        toks.get(*pos).map(|token| &token.tok),
        Some(Tok::ContextSearch)
    ) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() != 1 {
            return Err(Error::at("a `?~` search needs exactly one query", at));
        }
        *pos += 1;
        return Ok(Expr::ContextSearch(operands));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Question)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.is_empty() {
            return Err(Error::at("a `?` flashback needs at least one topic", at));
        }
        *pos += 1;
        return Ok(Expr::Flashback(operands));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Bang)) {
        *pos += 1;
        return parse_dream(toks, pos, end, at);
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Equals)) {
        *pos += 1;
        return parse_bind(toks, pos, end, at);
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Amp)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if !operands.is_empty() {
            return Err(Error::at(
                "`&` takes nothing — it obtains a value and answers with it. \
                 Name it with `=`, or load a named one with `&:`",
                at,
            ));
        }
        *pos += 1;
        return Ok(Expr::Ask);
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Load)) {
        *pos += 1;
        let mut operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() != 1 {
            return Err(Error::at(
                "a `&:` load needs exactly one source to name",
                at,
            ));
        }
        *pos += 1;
        return Ok(Expr::Load(Box::new(
            operands.pop().expect("length checked"),
        )));
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Plus)) {
        *pos += 1;
        return parse_context(toks, pos, end, at);
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Model)) {
        *pos += 1;
        return parse_route(toks, pos, end, at);
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Effort)) {
        *pos += 1;
        return parse_effort(toks, pos, end, at);
    }
    // `(' expr)`: a learned function. The quote must stand alone — whitespace
    // between it and its operand — so `('x y)`, a group whose first item is a
    // quoted `x`, keeps meaning what it always meant.
    if let (
        Some(Spanned {
            tok: Tok::Quote,
            offset,
        }),
        Some(next),
    ) = (toks.get(*pos), toks.get(*pos + 1))
    {
        if next.offset > offset + 1 {
            *pos += 1;
            let operands = items_until(toks, pos, end, Closer::Paren)?;
            if operands.is_empty() {
                return Err(Error::at(
                    "a learned function `(' …)` needs the block it learns",
                    at,
                ));
            }
            *pos += 1;
            let body = if operands.len() == 1 {
                operands.into_iter().next().expect("length checked")
            } else {
                Expr::Compose(operands)
            };
            return Ok(Expr::Learn(Box::new(body)));
        }
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Invert)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() != 1 {
            return Err(Error::at(
                "a `^` syntax inverter needs exactly one operand",
                at,
            ));
        }
        *pos += 1;
        return Ok(Expr::Invert(Box::new(
            operands.into_iter().next().expect("length checked"),
        )));
    }
    for (tok, glyph) in [(Tok::Thought, "<->"), (Tok::Unthought, ">-<")] {
        if toks.get(*pos).map(|token| &token.tok) == Some(&tok) {
            *pos += 1;
            let mut operands = items_until(toks, pos, end, Closer::Paren)?;
            if operands.len() != 1 {
                return Err(Error::at(
                    if operands.is_empty() {
                        "a thought wrapper needs an expression to wrap"
                    } else {
                        "a thought wrapper takes exactly one expression — group them with `( )`"
                    },
                    at,
                ));
            }
            *pos += 1;
            let body = Box::new(operands.pop().expect("exactly one operand"));
            let _ = glyph;
            return Ok(if tok == Tok::Thought {
                Expr::Thought(body)
            } else {
                Expr::Unthought(body)
            });
        }
    }
    if matches!(toks.get(*pos).map(|token| &token.tok), Some(Tok::Percent)) {
        *pos += 1;
        let operands = items_until(toks, pos, end, Closer::Paren)?;
        if operands.len() != 3 {
            return Err(Error::at(
                "a `%` binary gate needs exactly three operands",
                at,
            ));
        }
        *pos += 1;
        let mut operands = operands.into_iter();
        return Ok(Expr::Conditional {
            condition: Box::new(operands.next().expect("length checked")),
            when_yes: Box::new(operands.next().expect("length checked")),
            when_no: Box::new(operands.next().expect("length checked")),
        });
    }
    let arrow = match toks.get(*pos).map(|token| &token.tok) {
        Some(Tok::Forward) => {
            *pos += 1;
            Some(true)
        }
        Some(Tok::Backflow) => {
            *pos += 1;
            Some(false)
        }
        _ => None,
    };
    let items = items_until(toks, pos, end, Closer::Paren)?;
    *pos += 1;
    if let Some(forward) = arrow {
        fold_arrow(items, forward, at)
    } else if items.is_empty() {
        Err(Error::at("empty group", at))
    } else if matches!(items.first(), Some(Expr::Symbol(name)) if name == "#") {
        match items.as_slice() {
            [Expr::Symbol(_), Expr::Symbol(module)] => ModuleName::try_from(module.as_str())
                .map(|module| Expr::Import { module })
                .map_err(|error| Error::at(error.to_string(), at)),
            _ => Err(Error::at(
                "a `#` import has exactly one bare module name",
                at,
            )),
        }
    } else if let Some(Expr::Symbol(name)) = items.first() {
        Ok(Expr::Call {
            name: name.clone(),
            args: items[1..].to_vec(),
        })
    } else {
        Ok(Expr::Compose(items))
    }
}

/// Undo the parser's application reading, throughout a quoted form.
///
/// `parse_group` turns any group whose head is a symbol into a [`Expr::Call`],
/// because outside a quote that is what one is. Inside a quote it is not: `'(1
/// 2 3)` is a LIST, and reading it as an application of `1` is why a list of
/// numerals had no representation and `[first]` had no single shape to work on.
///
/// Lisp draws the same distinction and draws it later — the reader always
/// builds a list, and only evaluation reads a leading symbol as a call. This
/// puts Rebis in the same place without moving the decision for every program:
/// quoted forms become sequences here, and `normalize` turns them back into
/// calls at expansion, which it already did for `(,op ,x)` and has always been
/// trusted to do.
///
/// Round-trips through the formatter unchanged: a `Call` and a `Compose` print
/// as the same parentheses, so nothing a person reads or writes moves.
fn unapply(expr: Expr) -> Expr {
    match expr {
        Expr::Call { name, args } => {
            let mut items = Vec::with_capacity(args.len() + 1);
            items.push(Expr::Symbol(name));
            items.extend(args.into_iter().map(unapply));
            Expr::Compose(items)
        }
        Expr::Compose(items) => Expr::Compose(items.into_iter().map(unapply).collect()),
        Expr::Program(items) => Expr::Program(items.into_iter().map(unapply).collect()),
        Expr::Concat(items) => Expr::Concat(items.into_iter().map(unapply).collect()),
        Expr::Flashback(items) => Expr::Flashback(items.into_iter().map(unapply).collect()),
        Expr::ContextSearch(items) => Expr::ContextSearch(items.into_iter().map(unapply).collect()),
        Expr::ContextSelect(items) => Expr::ContextSelect(items.into_iter().map(unapply).collect()),
        Expr::Numeric(items) => Expr::Numeric(items.into_iter().map(unapply).collect()),
        Expr::Imaginary(items) => Expr::Imaginary(items.into_iter().map(unapply).collect()),
        Expr::Meta(items) => Expr::Meta(items.into_iter().map(unapply).collect()),
        Expr::Close(items) => Expr::Close(items.into_iter().map(unapply).collect()),
        Expr::Items(items) => Expr::Items(items.into_iter().map(unapply).collect()),
        Expr::Rescue { body, fallback } => Expr::Rescue {
            body: Box::new(unapply(*body)),
            fallback: Box::new(unapply(*fallback)),
        },
        Expr::Square { mediator, branches } => Expr::Square {
            mediator: Box::new(unapply(*mediator)),
            branches: branches.into_iter().map(unapply).collect(),
        },
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => Expr::Conditional {
            condition: Box::new(unapply(*condition)),
            when_yes: Box::new(unapply(*when_yes)),
            when_no: Box::new(unapply(*when_no)),
        },
        Expr::Bind { name, value, body } => Expr::Bind {
            name,
            value: Box::new(unapply(*value)),
            body: Box::new(unapply(*body)),
        },
        Expr::Function { name, params, body } => Expr::Function {
            name,
            params,
            body: Box::new(unapply(*body)),
        },
        Expr::Model { selector, body } => Expr::Model {
            selector,
            body: Box::new(unapply(*body)),
        },
        Expr::Context { context, body } => Expr::Context {
            context: Box::new(unapply(*context)),
            body: Box::new(unapply(*body)),
        },
        Expr::Supersede { topic, body } => Expr::Supersede {
            topic: Box::new(unapply(*topic)),
            body: Box::new(unapply(*body)),
        },
        Expr::Invariant { check, body } => Expr::Invariant {
            check: Box::new(unapply(*check)),
            body: Box::new(unapply(*body)),
        },
        Expr::Forward(a, b) => Expr::Forward(Box::new(unapply(*a)), Box::new(unapply(*b))),
        Expr::Backflow(a, b) => Expr::Backflow(Box::new(unapply(*a)), Box::new(unapply(*b))),
        Expr::Identity => Expr::Identity,
        Expr::Quote(inner) => Expr::Quote(Box::new(unapply(*inner))),
        Expr::Learn(body) => Expr::Learn(Box::new(unapply(*body))),
        Expr::Quasi(inner) => Expr::Quasi(Box::new(unapply(*inner))),
        Expr::Unquote(inner) => Expr::Unquote(Box::new(unapply(*inner))),
        Expr::Invert(inner) => Expr::Invert(Box::new(unapply(*inner))),
        Expr::Dream(inner) => Expr::Dream(Box::new(unapply(*inner))),
        Expr::Thought(inner) => Expr::Thought(Box::new(unapply(*inner))),
        Expr::Unthought(inner) => Expr::Unthought(Box::new(unapply(*inner))),
        Expr::Effort { level, body } => Expr::Effort {
            level,
            body: Box::new(unapply(*body)),
        },
        Expr::Load(path) => Expr::Load(Box::new(unapply(*path))),
        leaf @ (Expr::Symbol(_)
        | Expr::Prompt(_)
        | Expr::Source
        | Expr::Ask
        | Expr::Import { .. }) => leaf,
    }
}

/// Is there an empty `()` at this position?
///
/// A free function rather than an inline `matches!` because [`parse_primary`]
/// recurses once per nesting level and the parser permits thousands — every
/// local it holds is multiplied by the depth. Written inline, this check alone
/// grew the frame enough to overflow the stack on the parser's own depth test.
fn empty_group_at(toks: &[Spanned], pos: usize) -> bool {
    matches!(toks.get(pos), Some(Spanned { tok: Tok::Open, .. }))
        && matches!(
            toks.get(pos + 1),
            Some(Spanned {
                tok: Tok::Close,
                ..
            })
        )
}

fn parse_context_selection(toks: &[Spanned], pos: &mut usize, end: usize) -> Result<Expr, Error> {
    let at = toks[*pos].offset;
    *pos += 1;
    let selector = parse_expr(toks, pos, end)?;
    let mut items = vec![selector];
    while matches!(
        toks.get(*pos).map(|token| &token.tok),
        Some(Tok::ContextAngle)
    ) {
        items.push(parse_context_selection(toks, pos, end)?);
    }
    if !matches!(
        toks.get(*pos).map(|token| &token.tok),
        Some(Tok::CloseContext)
    ) {
        return Err(Error::at(
            "a context selection needs one selector, nested `< ... >` branches, and a closing `>`",
            toks.get(*pos).map_or(at, |token| token.offset),
        ));
    }
    let closed_at = toks[*pos].offset;
    *pos += 1;
    if let Some(Spanned {
        tok: Tok::Word(word),
        offset,
    }) = toks.get(*pos)
    {
        if *offset == closed_at + 1 && word.starts_with('>') {
            return Err(Error::at("unmatched closing context angle", *offset));
        }
    }
    Ok(Expr::ContextSelect(items))
}

// One arm per primary; the two quote heads are each a short arm of their own.
#[allow(clippy::too_many_lines)]
fn parse_primary(toks: &[Spanned], pos: &mut usize, end: usize) -> Result<Expr, Error> {
    match toks.get(*pos) {
        Some(Spanned {
            tok: Tok::ContextSelect,
            ..
        }) => parse_context_selection(toks, pos, end),
        Some(Spanned {
            tok: Tok::Quote,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            if *pos == toks.len() {
                return Err(Error::at("quote needs an expression", at));
            }
            // `'()` is the empty list, and the ONLY position where an empty
            // group is legal. Everywhere else it stays the error it has always
            // been, because everywhere else it means nothing: an empty
            // composition has no forms to run and an empty fold has nothing to
            // fold. Quoted, it is data — the base case every list recursion
            // ends at, without which `length`, `map` and `filter` cannot
            // terminate at all.
            //
            // Dispatched by position, like the two planes: the same characters
            // read as one thing here and another elsewhere, and the reading is
            // decided by where they are written rather than by a new glyph.
            if empty_group_at(toks, *pos) {
                *pos += 2;
                return Ok(Expr::Quote(Box::new(Expr::Compose(Vec::new()))));
            }
            Ok(Expr::Quote(Box::new(unapply(parse_primary(
                toks, pos, end,
            )?))))
        }
        // A quasiquote parses exactly as a quote does, `'()` included; what
        // differs is only when its `,` holes are filled.
        Some(Spanned {
            tok: Tok::Quasi,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            if *pos == toks.len() {
                return Err(Error::at("quasiquote needs an expression", at));
            }
            if empty_group_at(toks, *pos) {
                *pos += 2;
                return Ok(Expr::Quasi(Box::new(Expr::Compose(Vec::new()))));
            }
            Ok(Expr::Quasi(Box::new(unapply(parse_primary(
                toks, pos, end,
            )?))))
        }
        Some(Spanned {
            tok: Tok::Unquote,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            if *pos == toks.len() {
                return Err(Error::at("unquote needs an expression", at));
            }
            Ok(Expr::Unquote(Box::new(parse_primary(toks, pos, end)?)))
        }
        Some(Spanned {
            tok: Tok::Word(word),
            ..
        }) => {
            *pos += 1;
            Ok(Expr::Symbol(word.clone()))
        }
        // `@` is an atom, not a head: it takes no operands, because it names
        // something the runtime already holds rather than computing anything.
        Some(Spanned {
            tok: Tok::Source, ..
        }) => {
            *pos += 1;
            Ok(Expr::Source)
        }
        Some(Spanned {
            tok: Tok::Prompt(prompt),
            ..
        }) => {
            *pos += 1;
            Ok(Expr::Prompt(prompt.clone()))
        }
        Some(Spanned {
            tok: Tok::Open,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            parse_group(toks, pos, end, at)
        }
        // `{ … }` is a boundary, not a head: it takes no operator, because it
        // is a compose circle standing on the imaginary axis rather than a
        // different kind of form.
        // `| … |` is a boundary, not a head — the other pole, marked the way
        // the compose circle is rather than by an operator inside it.
        Some(Spanned {
            tok: Tok::Bar,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            let items = items_until(toks, pos, end, Closer::Bar)?;
            if items.is_empty() {
                return Err(Error::at("a numeric plane needs a quantity", at));
            }
            *pos += 1;
            Ok(Expr::Numeric(items))
        }
        Some(Spanned {
            tok: Tok::OpenBrace,
            offset,
        }) => {
            let at = *offset;
            *pos += 1;
            let items = items_until(toks, pos, end, Closer::Brace)?;
            if items.is_empty() {
                return Err(Error::at("an imaginary space needs an expression", at));
            }
            *pos += 1;
            Ok(Expr::Imaginary(items))
        }
        Some(Spanned { offset, .. }) => Err(Error::at("expected an atom or `(`", *offset)),
        None => Err(Error {
            message: "empty expression".into(),
            offset: Some(end),
        }),
    }
}

fn parse_expr(toks: &[Spanned], pos: &mut usize, end: usize) -> Result<Expr, Error> {
    // Routing used to bind AFTER an expression, which made it the one thing in
    // the language that was not a form — and so the one thing a drawing could
    // not show. `(/ selector body)` is shaped like every other scope, so a
    // mandala can draw which part of a program runs on which model.
    parse_primary(toks, pos, end)
}

/// Write a quoted prompt, escaping the characters the lexer treats specially.
fn write_escaped_prompt(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            ch => out.push(ch),
        }
    }
    out.push('"');
}

fn write_context_selection(items: &[Expr], out: &mut String, root: bool) {
    out.push_str(if root { "?< " } else { "< " });
    if let Some((selector, branches)) = items.split_first() {
        out.push_str(&format(selector));
        for branch in branches {
            out.push(' ');
            if let Expr::ContextSelect(nested) = branch {
                write_context_selection(nested, out, false);
            } else {
                out.push_str(&format(branch));
            }
        }
    }
    out.push_str(" >");
}

/// Render a parsed expression as canonical Rebis source.
///
/// The name as it was written, with any hygiene mark removed.
///
/// Macro expansion renames the bindings a macro body writes for itself, so a
/// caller's name cannot be swallowed by one it never chose — see `freshen` in
/// `agents.rs`. The mark is `\u{1}`, which no source can contain, and it is
/// stripped everywhere a name is shown: formatter, mandala, diagnostics,
/// trace. A run that renamed nothing looks identical; a run that renamed
/// something looks like what was written rather than like the machinery.
///
/// This is what makes hygiene affordable here. Auditability is what the
/// language sells, and a record full of `before\u{1}7` would have cost more
/// than the capture it prevents.
#[must_use]
pub fn source_name(name: &str) -> &str {
    match name.split_once('\u{1}') {
        Some((written, _)) => written,
        None => name,
    }
}

/// One exhaustive match over the AST: every variant must appear, so the length
/// tracks the language rather than any complexity worth extracting.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn format(expr: &Expr) -> String {
    fn write(expr: &Expr, out: &mut String) {
        match expr {
            Expr::Program(forms) => {
                for (index, form) in forms.iter().enumerate() {
                    if index > 0 {
                        out.push('\n');
                    }
                    write(form, out);
                }
            }
            Expr::Source => out.push_str("<>"),
            Expr::Prompt(text) => write_escaped_prompt(text, out),
            Expr::Symbol(name) => out.push_str(source_name(name)),
            Expr::Model { selector, body } => {
                out.push_str("(/ ");
                out.push_str(selector.as_str());
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Effort { level, body } => {
                out.push_str("(: ");
                out.push_str(&level.to_string());
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Quote(inner) => {
                out.push('\'');
                write(inner, out);
            }
            Expr::Learn(body) => {
                out.push_str("(' ");
                write(body, out);
                out.push(')');
            }
            Expr::Quasi(inner) => {
                out.push('`');
                write(inner, out);
            }
            Expr::Close(items) => {
                out.push_str("(</>");
                for item in items {
                    out.push(' ');
                    write(item, out);
                }
                out.push(')');
            }
            Expr::Items(items) => {
                out.push_str("(?#");
                for item in items {
                    out.push(' ');
                    write(item, out);
                }
                out.push(')');
            }
            Expr::Rescue { body, fallback } => {
                out.push_str("(%? ");
                write(body, out);
                out.push(' ');
                write(fallback, out);
                out.push(')');
            }
            Expr::Unquote(inner) => {
                out.push(',');
                write(inner, out);
            }
            Expr::Invert(inner) => {
                out.push_str("(^ ");
                write(inner, out);
                out.push(')');
            }
            Expr::Compose(items) => {
                out.push('(');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    write(item, out);
                }
                out.push(')');
            }
            Expr::Imaginary(items) => {
                out.push('{');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    write(item, out);
                }
                out.push('}');
            }
            Expr::Numeric(items) => {
                out.push('|');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    write(item, out);
                }
                out.push('|');
            }
            Expr::Supersede { topic, body } => {
                out.push_str("(* ");
                write(topic, out);
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Invariant { check, body } => {
                out.push_str("(@ ");
                write(check, out);
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Meta(items) => {
                out.push_str("(><");
                for item in items {
                    out.push(' ');
                    write(item, out);
                }
                out.push(')');
            }
            Expr::Concat(items) => {
                out.push_str("($");
                for item in items {
                    out.push(' ');
                    write(item, out);
                }
                out.push(')');
            }
            Expr::ContextSelect(items) => write_context_selection(items, out, true),
            Expr::Flashback(items) | Expr::ContextSearch(items) => {
                out.push_str(if matches!(expr, Expr::ContextSearch(_)) {
                    "(?~"
                } else {
                    "(?"
                });
                for item in items {
                    out.push(' ');
                    write(item, out);
                }
                out.push(')');
            }
            Expr::Dream(body) => {
                out.push_str("(! ");
                write(body, out);
                out.push(')');
            }
            Expr::Thought(body) => {
                out.push_str("(<-> ");
                write(body, out);
                out.push(')');
            }
            Expr::Unthought(body) => {
                out.push_str("(>-< ");
                write(body, out);
                out.push(')');
            }
            Expr::Bind { name, value, body } => {
                out.push_str("(= ");
                out.push_str(source_name(name));
                out.push(' ');
                write(value, out);
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Ask => out.push_str("(&)"),
            Expr::Load(path) => {
                out.push_str("(&: ");
                write(path, out);
                out.push(')');
            }
            Expr::Context { context, body } => {
                out.push_str("(+ ");
                write(context, out);
                out.push(' ');
                write(body, out);
                out.push(')');
            }
            Expr::Square { mediator, branches } => {
                out.push_str("([");
                write(mediator, out);
                out.push(']');
                for branch in branches {
                    out.push(' ');
                    write(branch, out);
                }
                out.push(')');
            }
            Expr::Conditional {
                condition,
                when_yes,
                when_no,
            } => {
                out.push_str("(% ");
                write(condition, out);
                out.push(' ');
                write(when_yes, out);
                out.push(' ');
                write(when_no, out);
                out.push(')');
            }
            Expr::Forward(a, b) => {
                out.push_str("(-> ");
                write(a, out);
                out.push(' ');
                write(b, out);
                out.push(')');
            }
            Expr::Backflow(a, b) => {
                out.push_str("(<- ");
                write(a, out);
                out.push(' ');
                write(b, out);
                out.push(')');
            }
            Expr::Identity => out.push_str("(.)"),
            Expr::Function { name, params, body } => {
                out.push_str("(~ ");
                // An anonymous macro has no name to print, and printing the
                // separator anyway would emit a double space that does not
                // parse back to the same tree.
                if !name.is_empty() {
                    out.push_str(name);
                    out.push(' ');
                }
                out.push('(');
                out.push_str(&params.join(" "));
                out.push_str(") ");
                write(body, out);
                out.push(')');
            }
            Expr::Call { name, args } => {
                out.push('(');
                out.push_str(name);
                for arg in args {
                    out.push(' ');
                    write(arg, out);
                }
                out.push(')');
            }
            Expr::Import { module } => {
                out.push_str("(# ");
                out.push_str(module.as_str());
                out.push(')');
            }
        }
    }
    let mut out = String::new();
    write(expr, &mut out);
    out
}

/// Render a parsed expression as readable, indented Rebis source.
///
/// Unlike [`format()`], this is intended for an interactive editor: structural
/// forms are spread over rows while atoms and prompt contents remain intact.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn pretty_format(expr: &Expr) -> String {
    fn indent(out: &mut String, depth: usize) {
        out.extend(std::iter::repeat_n(' ', depth * 2));
    }

    fn child(expr: &Expr, out: &mut String, depth: usize) {
        out.push('\n');
        indent(out, depth);
        write(expr, out, depth);
    }

    fn write(expr: &Expr, out: &mut String, depth: usize) {
        match expr {
            Expr::Program(forms) => {
                for (index, form) in forms.iter().enumerate() {
                    if index > 0 {
                        out.push_str("\n\n");
                    }
                    write(form, out, depth);
                }
            }
            Expr::Source => out.push_str("<>"),
            Expr::Prompt(text) => write_escaped_prompt(text, out),
            Expr::Symbol(name) => out.push_str(source_name(name)),
            Expr::Model { selector, body } => {
                out.push_str("(/ ");
                out.push_str(selector.as_str());
                out.push(' ');
                write(body, out, depth);
                out.push(')');
            }
            Expr::Effort { level, body } => {
                out.push_str("(: ");
                out.push_str(&level.to_string());
                out.push(' ');
                write(body, out, depth);
                out.push(')');
            }
            Expr::Quote(inner) => {
                out.push('\'');
                write(inner, out, depth);
            }
            Expr::Learn(body) => {
                out.push_str("(' ");
                write(body, out, depth);
                out.push(')');
            }
            Expr::Quasi(inner) => {
                out.push('`');
                write(inner, out, depth);
            }
            Expr::Unquote(inner) => {
                out.push(',');
                write(inner, out, depth);
            }
            // A close holds sub-programs, so it spreads over rows like a group.
            Expr::Close(items) => {
                out.push_str("(</>");
                for item in items {
                    child(item, out, depth + 1);
                }
                out.push(')');
            }
            // Its operands are text to read, so they stay on one line like `?`.
            Expr::Items(items) => {
                out.push_str("(?#");
                for item in items {
                    out.push(' ');
                    write(item, out, depth);
                }
                out.push(')');
            }
            Expr::Rescue { body, fallback } => {
                out.push_str("(%?");
                child(body, out, depth + 1);
                child(fallback, out, depth + 1);
                out.push(')');
            }
            Expr::Invert(inner) => {
                out.push_str("(^");
                child(inner, out, depth + 1);
                out.push(')');
            }
            Expr::Compose(items) => {
                out.push('(');
                for item in items {
                    child(item, out, depth + 1);
                }
                out.push(')');
            }
            Expr::Supersede { topic, body } => {
                out.push_str("(* ");
                write(topic, out, depth);
                child(body, out, depth + 1);
                out.push(')');
            }
            Expr::Invariant { check, body } => {
                out.push_str("(@ ");
                write(check, out, depth);
                child(body, out, depth + 1);
                out.push(')');
            }
            // Arithmetic reads on one line: its operands are quantities, not
            // sub-programs to lay out over rows.
            Expr::Numeric(items) => {
                out.push('|');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    write(item, out, depth);
                }
                out.push('|');
            }
            // An imaginary space holds sub-programs, so it spreads over rows
            // exactly as the compose boundary it is.
            Expr::Imaginary(items) => {
                out.push('{');
                for item in items {
                    child(item, out, depth + 1);
                }
                out.push('}');
            }
            // Its operands are the text of a prompt, so they read on one line
            // like `$` — what it GENERATES is not in the source to lay out.
            Expr::Meta(items) => {
                out.push_str("(><");
                for item in items {
                    out.push(' ');
                    write(item, out, depth);
                }
                out.push(')');
            }
            // A composition reads best on one line: its operands are text
            // fragments, not sub-programs to spread over rows.
            Expr::Concat(items) => {
                out.push_str("($");
                for item in items {
                    out.push(' ');
                    write(item, out, depth);
                }
                out.push(')');
            }
            // A flashback's operands are a topic, not a program: keep them on
            // one line like `$`, so recall reads as the short phrase it is.
            Expr::ContextSelect(items) => write_context_selection(items, out, true),
            Expr::Flashback(items) | Expr::ContextSearch(items) => {
                out.push_str(if matches!(expr, Expr::ContextSearch(_)) {
                    "(?~"
                } else {
                    "(?"
                });
                for item in items {
                    out.push(' ');
                    write(item, out, depth);
                }
                out.push(')');
            }
            Expr::Dream(body) => {
                out.push_str("(! ");
                write(body, out, depth);
                out.push(')');
            }
            Expr::Thought(body) => {
                out.push_str("(<-> ");
                write(body, out, depth);
                out.push(')');
            }
            Expr::Unthought(body) => {
                out.push_str("(>-< ");
                write(body, out, depth);
                out.push(')');
            }
            Expr::Bind { name, value, body } => {
                out.push_str("(= ");
                out.push_str(source_name(name));
                out.push(' ');
                write(value, out, depth);
                out.push(' ');
                write(body, out, depth);
                out.push(')');
            }
            Expr::Ask => out.push_str("(&)"),
            Expr::Load(path) => {
                out.push_str("(&: ");
                write(path, out, depth);
                out.push(')');
            }
            Expr::Context { context, body } => {
                out.push_str("(+ ");
                write(context, out, depth);
                out.push(' ');
                write(body, out, depth);
                out.push(')');
            }
            Expr::Square { mediator, branches } => {
                out.push_str("([");
                write(mediator, out, depth + 1);
                out.push(']');
                for branch in branches {
                    child(branch, out, depth + 1);
                }
                out.push(')');
            }
            Expr::Conditional {
                condition,
                when_yes,
                when_no,
            } => {
                out.push_str("(%");
                child(condition, out, depth + 1);
                child(when_yes, out, depth + 1);
                child(when_no, out, depth + 1);
                out.push(')');
            }
            Expr::Forward(a, b) => {
                out.push_str("(->");
                child(a, out, depth + 1);
                child(b, out, depth + 1);
                out.push(')');
            }
            Expr::Backflow(a, b) => {
                out.push_str("(<-");
                child(a, out, depth + 1);
                child(b, out, depth + 1);
                out.push(')');
            }
            Expr::Identity => out.push_str("(.)"),
            Expr::Function { name, params, body } => {
                out.push_str("(~ ");
                if !name.is_empty() {
                    out.push_str(name);
                    out.push(' ');
                }
                out.push('(');
                out.push_str(&params.join(" "));
                out.push(')');
                child(body, out, depth + 1);
                out.push(')');
            }
            Expr::Call { name, args } => {
                out.push('(');
                out.push_str(name);
                for arg in args {
                    child(arg, out, depth + 1);
                }
                out.push(')');
            }
            Expr::Import { module } => {
                out.push_str("(# ");
                out.push_str(module.as_str());
                out.push(')');
            }
        }
    }

    let mut out = String::new();
    write(expr, &mut out, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `(kind, slice)` view of every token, for concise assertions.
    fn token_view(src: &str) -> Vec<(TokenKind, &str)> {
        tokens(src)
            .into_iter()
            .map(|token| (token.kind, &src[token.start..token.end]))
            .collect()
    }

    #[test]
    fn tokens_span_the_whole_source_losslessly() {
        // Every byte belongs to exactly one token, in order, with no gaps — the
        // property a highlighter relies on.
        let src = "(-> a \"hi\") ; note\n($ x)";
        let toks = tokens(src);
        assert_eq!(toks.first().map(|t| t.start), Some(0));
        assert_eq!(toks.last().map(|t| t.end), Some(src.len()));
        for pair in toks.windows(2) {
            assert_eq!(pair[0].end, pair[1].start, "tokens must be contiguous");
        }
        let rebuilt: String = toks.iter().map(|t| &src[t.start..t.end]).collect();
        assert_eq!(rebuilt, src);
    }

    #[test]
    fn tokens_classify_every_operator_and_trivia() {
        assert_eq!(
            token_view("(% (^ a) b c) ; c"),
            vec![
                (TokenKind::Paren, "("),
                (TokenKind::Percent, "%"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Paren, "("),
                (TokenKind::Invert, "^"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Symbol, "a"),
                (TokenKind::Paren, ")"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Symbol, "b"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Symbol, "c"),
                (TokenKind::Paren, ")"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Comment, "; c"),
            ]
        );
    }

    #[test]
    fn syntax_inverter_parses_formats_and_is_involutive() {
        let source = "(^ (-> a (<- b c)))";
        let expression = parse(source).unwrap();
        assert_eq!(format(&expression), source);
        assert_eq!(parse(&pretty_format(&expression)).unwrap(), expression);

        let Expr::Invert(inner) = expression else {
            panic!("expected inverter form")
        };
        let dual = invert_syntax(&inner);
        assert_eq!(format(&dual), "(<- a (-> b c))");
        assert_eq!(invert_syntax(&dual), *inner);
    }

    #[test]
    fn syntax_inverter_has_exactly_one_operand_and_caret_is_reserved() {
        for source in ["(^)", "(^ a b)", "^"] {
            assert!(parse(source).is_err(), "accepted {source}");
        }
        assert_eq!(
            parse("(^)").unwrap_err().message,
            "a `^` syntax inverter needs exactly one operand"
        );
    }

    #[test]
    fn syntax_inverter_leaves_atoms_and_text_composition_fixed() {
        for source in ["atom", "\"prompt\"", "($ (-> a b) \"text\")", "(# tools)"] {
            let expression = parse(source).unwrap();
            assert_eq!(invert_syntax(&expression), expression, "changed {source}");
        }

        let call = parse("(work a)").unwrap();
        assert_eq!(invert_syntax(&invert_syntax(&call)), call);
    }

    #[test]
    fn percent_conditionals_parse_format_and_invert_recursively() {
        let expression = parse("(% a (-> b c) d)").unwrap();
        assert_eq!(format(&expression), "(% a (-> b c) d)");
        assert_eq!(parse(&pretty_format(&expression)).unwrap(), expression);
        let dual = invert_syntax(&expression);
        assert_eq!(format(&dual), "(% a (<- b c) d)");
        assert_eq!(invert_syntax(&dual), expression);
    }

    #[test]
    fn percent_conditionals_require_exactly_three_operands() {
        for source in ["(%)", "(% condition 1)", "(% condition 1 0 extra)", "%"] {
            assert!(parse(source).is_err(), "accepted {source}");
        }
        assert_eq!(
            parse("(% condition yes)").unwrap_err().message,
            "a `%` binary gate needs exactly three operands"
        );
    }

    #[test]
    fn tokens_keep_a_dollar_inside_a_prompt_as_prompt_text() {
        // The lexer never peeks into a string: `$` there is part of the prompt.
        assert_eq!(
            token_view("\"it cost $100\""),
            vec![(TokenKind::Prompt, "\"it cost $100\"")]
        );
    }

    #[test]
    fn an_unterminated_prompt_still_spans_as_a_prompt_token() {
        // Highlighting stays sane mid-typing; parse is what rejects it.
        assert_eq!(token_view("\"open"), vec![(TokenKind::Prompt, "\"open")]);
        assert!(parse("\"open").is_err());
    }

    #[test]
    fn tokens_and_parse_agree_on_arrow_versus_word_boundaries() {
        // `a->b` is three tokens; a lone `-` stays inside a word.
        assert_eq!(
            token_view("a->b a-b"),
            vec![
                (TokenKind::Symbol, "a"),
                (TokenKind::Forward, "->"),
                (TokenKind::Symbol, "b"),
                (TokenKind::Whitespace, " "),
                (TokenKind::Symbol, "a-b"),
            ]
        );
    }

    #[test]
    fn dollar_composition_parses_and_round_trips() {
        let expr = parse("($ \"hi \" name)").unwrap();
        assert_eq!(
            expr,
            Expr::Concat(vec![
                Expr::Prompt("hi ".into()),
                Expr::Symbol("name".into()),
            ])
        );
        assert_eq!(format(&expr), "($ \"hi \" name)");
        assert_eq!(parse(&format(&expr)).unwrap(), expr);
    }

    #[test]
    fn dollar_inside_a_prompt_stays_literal_text() {
        // The operator never peeks inside a string: `$` in a prompt is content.
        assert_eq!(
            parse("\"it cost $100\"").unwrap(),
            Expr::Prompt("it cost $100".into())
        );
    }

    #[test]
    fn empty_composition_is_a_syntax_error() {
        assert!(parse("($)").is_err());
    }

    #[test]
    fn let_is_not_a_keyword_and_stays_an_ordinary_call() {
        // The base language has no `let` sugar: `(let …)` is just a call to a
        // macro named `let`, like any other symbol head.
        assert_eq!(
            parse("(let a b)").unwrap(),
            Expr::Call {
                name: "let".into(),
                args: vec![Expr::Symbol("a".into()), Expr::Symbol("b".into())],
            }
        );
    }

    #[test]
    fn parses_parameterized_square() {
        let expr = parse("([\"Combine reports\"] \"Inspect code\" \"Trace failure\")").unwrap();
        let Expr::Square { mediator, branches } = expr else {
            panic!()
        };
        assert_eq!(*mediator, Expr::Prompt("Combine reports".into()));
        assert_eq!(branches.len(), 2);
    }
    #[test]
    fn prompts_are_quoted_and_symbols_are_distinct() {
        assert_eq!(
            parse("(\"hello hello\" (identity \"bye\"))").unwrap(),
            Expr::Compose(vec![
                Expr::Prompt("hello hello".into()),
                Expr::Call {
                    name: "identity".into(),
                    args: vec![Expr::Prompt("bye".into())]
                }
            ])
        );
    }

    #[test]
    fn parses_lisp_style_top_level_forms_as_an_implicit_program() {
        let source = "(~ investigate (topic) (-> topic \"Investigate deeply\"))\n\n\
                      ([\"Build an app\"]\n\
                        (investigate \"fibonacci\")\n\
                        (investigate \"chaos magic\"))";
        let expression = parse(source).unwrap();
        let Expr::Program(forms) = &expression else {
            panic!("multiple top-level forms must produce a program")
        };
        assert_eq!(forms.len(), 2);
        assert!(matches!(forms[0], Expr::Function { .. }));
        assert!(matches!(forms[1], Expr::Square { .. }));
        assert_eq!(parse(&format(&expression)).unwrap(), expression);
        assert_eq!(parse(&pretty_format(&expression)).unwrap(), expression);
    }

    #[test]
    fn pretty_format_is_multiline_and_round_trips() {
        let expr = parse("((~ pair (a b) '(-> ,a ,b)) (pair \"left\" \"right\"))").unwrap();
        let rendered = pretty_format(&expr);
        assert!(rendered.lines().count() > 4);
        assert_ne!(rendered.lines().last().unwrap().trim(), ")");
        assert!(rendered.ends_with("))"));
        assert_eq!(parse(&rendered).unwrap(), expr);
    }
    #[test]
    fn mediator_may_be_a_whole_program() {
        let src = "([ (-> \"Compare reports\" \"Write result\") ] \"Inspect code\" \"Trace bug\")";
        let expr = parse(src).unwrap();
        assert_eq!(parse(&format(&expr)).unwrap(), expr);
    }
    #[test]
    fn a_mediator_may_be_generative() {
        // `><` is an ordinary expression, so a mediator's bracket may hold
        // it: the mediator's own firing answers with Rebis, and that answer
        // runs, its result becoming the square's value — a judge that may
        // write and run a program instead of only choosing one. See
        // `std/escalate`, which builds on exactly this.
        let expr = parse(
            "([(>< \"Decide which result is correct and write a program that returns it\")] \
             \"attempt one\" \"attempt two\")",
        )
        .unwrap();
        let Expr::Square { mediator, branches } = expr else {
            panic!("expected a mediator square")
        };
        assert_eq!(
            *mediator,
            Expr::Meta(vec![Expr::Prompt(
                "Decide which result is correct and write a program that returns it".into()
            )])
        );
        assert_eq!(branches.len(), 2);
    }
    #[test]
    fn punctuation_is_raw_prompt_text() {
        assert_eq!(
            parse("\"Fix parser.rs: handle UTF-8 correctly!\"").unwrap(),
            Expr::Prompt("Fix parser.rs: handle UTF-8 correctly!".into())
        );
    }
    #[test]
    fn arrows_and_errors() {
        assert!(matches!(
            parse("(-> \"one\" \"two\")").unwrap(),
            Expr::Forward(..)
        ));
        assert!(parse("([] a b)").is_err()); // empty mediator
        assert!(parse("([x])").is_err()); // mediator, no branches
        assert!(parse("([x] \"a\")").is_ok());
        assert!(parse("[a]").is_err()); // a mediator square needs its `(` wrapper
    }
    #[test]
    fn parses_function_definition_and_call() {
        let src = "((~ inspect (target) (-> target \"Write report\")) (inspect \"the parser\"))";
        let expr = parse(src).unwrap();
        assert_eq!(parse(&format(&expr)).unwrap(), expr);
    }

    #[test]
    fn parses_and_formats_quote_and_unquote() {
        let src = "(~ twice (work) '(-> ,work ,work))";
        let expr = parse(src).unwrap();
        assert_eq!(parse(&format(&expr)).unwrap(), expr);
        let Expr::Function { body, .. } = expr else {
            panic!()
        };
        assert!(matches!(body.as_ref(), Expr::Quote(_)));
    }
}
