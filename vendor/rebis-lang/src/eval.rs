//! The calculus: evaluating expressions against a record, with or without a
//! model in the square.

use std::collections::BTreeSet;

use crate::record::{content_tokens, Concept, Record};
use crate::syntax::{invert_syntax, parse, Error, Expr};

/// Where a call's reasoning goes, set by `<->` and `>-<` over a subtree.
///
/// Not part of [`ExecutionScope`], deliberately: a scope is a branch's identity
/// and hosts key branch-local resources off it, so two calls in one branch that
/// differ only in how they think must remain the SAME scope. This rides beside
/// the model selector instead, which is the other thing a lexical wrapper sets
/// over a subtree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Thinking {
    /// No wrapper is in scope: the host decides, as it always did.
    #[default]
    Unsaid,
    /// `(<-> A)` — deliberate, and keep the deliberation out of the answer.
    ///
    /// The host is asked to retain the reasoning somewhere a program can look
    /// at it later, and to hand back only the answer. A host with nowhere to
    /// put it may drop it; the program still means the same thing, which is
    /// why this is a wrapper and not a store.
    Kept,
    /// `(>-< A)` — do not deliberate.
    ///
    /// A reasoning model shares one budget between thinking and answering, so
    /// this is what leaves room for the reply at a gate that needs one token.
    Closed,
}

/// How many evidence lines one flashback recalls.
///
/// A fib bound, like every other budget in the language: enough that a topic
/// with several distinct prior answers returns all of them, small enough that a
/// recall stays a quotation rather than a dump of the whole record.
pub const FLASHBACK_LINES: usize = 8;

/// How many characters those lines may spend between them.
///
/// The line cap alone never bounded a recall's size. A line is whatever text a
/// model put a newline after, so one finding is a single line in prose and
/// eight in bullets: counting lines let a verbose answer buy slots from a terse
/// one, and let eight paragraphs pass for a quotation. This is the bound that
/// holds, and it is a fib like the rest — roughly a screen of evidence, enough
/// to carry several distinct prior answers and far short of the record itself.
pub const FLASHBACK_CHARS: usize = 1597;

/// Scores are approximate ratios and record collections are memory-bounded in
/// every host; converting their lengths to the public `f32` score is intentional.
#[allow(clippy::cast_precision_loss)]
fn ratio(part: usize, whole: usize) -> f32 {
    part as f32 / whole as f32
}

/// A one-term set, for asking the record about a single token.
fn once(term: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    set.insert(term.to_string());
    set
}

/// Refine `target` by `by`: keep the part of `target`'s evidence that
/// broadened `by` reaches. The score is the surviving fraction of the target;
/// with no resolvable evidence it degrades to direct term coverage so thin
/// records fail soft.
fn refine(target: &Concept, by: &Concept, record: &Record) -> Concept {
    let tb = record.broaden(&by.terms);
    let eb = record.evidence(&tb);
    let kept: BTreeSet<usize> = target.evidence.intersection(&eb).copied().collect();
    let score = if target.evidence.is_empty() {
        let covered = target.terms.iter().filter(|t| tb.contains(*t)).count();
        if target.terms.is_empty() {
            0.0
        } else {
            ratio(covered, target.terms.len())
        }
    } else {
        ratio(kept.len(), target.evidence.len())
    };
    Concept {
        terms: target.terms.clone(),
        evidence: kept,
        score,
    }
}

/// The square: broaden both occupants and return their common ground —
/// shared evidence, scored by overlap, terms replaced by the bridge.
fn collide(ca: &Concept, cb: &Concept, record: &Record) -> Concept {
    let ta = record.broaden(&ca.terms);
    let tb = record.broaden(&cb.terms);
    let ea = record.evidence(&ta);
    let eb = record.evidence(&tb);
    let shared: BTreeSet<usize> = ea.intersection(&eb).copied().collect();
    let union = ea.union(&eb).count();
    if union == 0 {
        // the record resolves neither occupant: degrade to composition so the
        // atoms survive the collision (thin records fail soft)
        let mut terms = ca.terms.clone();
        terms.extend(cb.terms.iter().cloned());
        return Concept {
            terms,
            evidence: BTreeSet::new(),
            score: 0.0,
        };
    }
    let score = ratio(shared.len(), union);
    let mut bridge = BTreeSet::new();
    for id in &shared {
        if let Some(line) = record.line(*id) {
            for t in ta.union(&tb) {
                if line.contains(t) {
                    bridge.insert(t.clone());
                }
            }
        }
    }
    Concept {
        terms: bridge,
        evidence: shared,
        score,
    }
}

/// Evaluate an expression against the record — the pure calculus.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn eval(expr: &Expr, record: &Record) -> Concept {
    match expr {
        Expr::Prompt(word) | Expr::Symbol(word) => {
            let mut terms = BTreeSet::new();
            terms.insert(word.clone());
            let evidence = record.evidence(&terms);
            Concept {
                terms,
                evidence,
                score: 1.0,
            }
        }
        // Three wrappers that are exactly their bodies here.
        //
        // Syntax values are inert in the record calculus, and unquote only has
        // meaning while expanding a quoted macro body. A dream fires nothing
        // and changes no answer — it only asks the host to keep what came out,
        // and whether a machine has a durable memory is not something a
        // deterministic reading of the source can know. Scoring it as anything
        // but its body would make the score depend on which machine read it.
        // Framing is text and contributes no claim of its own, so a framed
        // body is its body — the same reading quote, unquote and a dream get.
        // A rescue's claim is its attempt's: the repair runs only when the
        // attempt said nothing, which a reading of the source cannot know.
        Expr::Quote(inner)
        | Expr::Quasi(inner)
        | Expr::Unquote(inner)
        | Expr::Rescue { body: inner, .. }
        | Expr::Dream(inner)
        | Expr::Thought(inner)
        | Expr::Learn(inner)
        | Expr::Unthought(inner)
        | Expr::Effort { body: inner, .. }
        | Expr::Context { body: inner, .. }
        | Expr::Supersede { body: inner, .. }
        | Expr::Invariant { body: inner, .. } => eval(inner, record),
        // An obtained value is external: what a host hands over, or what a
        // file says, is not a reading of the source and cannot be one.
        // The program is not evidence about itself, and recursing into it
        // here would not terminate: a deterministic reading of the source
        // cannot read the source it is a reading of.
        // What a generator will write is not a reading of what is written.
        // A quantity is not a claim about the record either: the numeric plane
        // reads rather than asserts.
        // An identity answers with whatever `input` was, decided by whoever
        // called it — the same "external, not a reading of the source"
        // reasoning as `Ask`.
        // Items read an answer's shape rather than asserting anything.
        Expr::Source
        | Expr::Meta(_)
        | Expr::Items(_)
        | Expr::Numeric(_)
        | Expr::Ask
        | Expr::Load(_)
        | Expr::Identity
        | Expr::Import { .. } => Concept {
            terms: BTreeSet::new(),
            evidence: BTreeSet::new(),
            score: 1.0,
        },
        Expr::Invert(inner) => {
            // Macro expansion belongs to orchestration. With no lexical macro
            // environment, an unresolved call is a fixed point; every other
            // form can be dualized immediately and evaluated normally.
            if matches!(inner.as_ref(), Expr::Call { .. }) {
                eval(inner, record)
            } else {
                eval(&invert_syntax(inner), record)
            }
        }
        // A composition's meaning is the union of its operands' — the same
        // shape as a group in the record calculus, since scoring cares about
        // the terms present, not how the text is assembled at runtime.
        // A binding is the work of producing the value plus the work of the
        // body that uses it — the same reading a group gets, because that is
        // what it is: two things that run, the second one's answer being the
        // form's. The static calculus does not resolve the name to the value's
        // concept; it cannot, without an environment, and inventing one here
        // would make the score depend on a reading the runtime does not share.
        Expr::Bind { value, body, .. } => {
            let (value, body) = (eval(value, record), eval(body, record));
            let mut terms = value.terms;
            terms.extend(body.terms);
            let mut evidence = value.evidence;
            evidence.extend(body.evidence);
            Concept {
                terms,
                evidence,
                score: body.score,
            }
        }
        // What a close answers with is a group like any other.
        Expr::Program(items)
        | Expr::Compose(items)
        | Expr::Imaginary(items)
        | Expr::Close(items)
        | Expr::Concat(items) => {
            let mut terms = BTreeSet::new();
            let mut evidence = BTreeSet::new();
            for item in items {
                let c = eval(item, record);
                terms.extend(c.terms);
                evidence.extend(c.evidence);
            }
            Concept {
                terms,
                evidence,
                score: 1.0,
            }
        }
        // A flashback's meaning is what it recalls: the broadened topic and the
        // evidence it reaches. Its score is the fraction of the asked-for terms
        // the record could answer — 1.0 when memory held every one, 0.0 when the
        // topic is new. Unlike every other form this is not a claim about what
        // WILL run; it is a reading of what already did.
        Expr::ContextSelect(_) => Concept {
            terms: BTreeSet::new(),
            evidence: BTreeSet::new(),
            score: 0.0,
        },
        Expr::ContextSearch(items) => {
            let topic = items
                .iter()
                .map(|item| match item {
                    Expr::Prompt(text) | Expr::Symbol(text) => text.clone(),
                    _ => crate::format(item),
                })
                .collect::<String>();
            let hits = record.context().search(&topic, 8);
            Concept {
                terms: record.tokens(&topic),
                evidence: BTreeSet::new(),
                score: if hits.is_empty() { 0.0 } else { 1.0 },
            }
        }
        Expr::Flashback(items) => {
            let mut topic = BTreeSet::new();
            for item in items {
                topic.extend(eval(item, record).terms);
            }
            let asked: BTreeSet<String> =
                topic.iter().flat_map(|term| record.tokens(term)).collect();
            let recalled = record.recall(
                &asked.iter().cloned().collect::<Vec<_>>().join(" "),
                FLASHBACK_LINES,
                FLASHBACK_CHARS,
            );
            let answered = asked
                .iter()
                .filter(|term| !record.evidence(&once(term)).is_empty())
                .count();
            let score = if asked.is_empty() {
                0.0
            } else {
                ratio(answered, asked.len())
            };
            Concept {
                terms: recalled.terms,
                evidence: recalled.lines.into_iter().collect(),
                score,
            }
        }
        Expr::Square { mediator, branches } => {
            let mut branch = Concept {
                terms: BTreeSet::new(),
                evidence: BTreeSet::new(),
                score: 1.0,
            };
            for item in branches {
                let concept = eval(item, record);
                branch.terms.extend(concept.terms);
                branch.evidence.extend(concept.evidence);
            }
            collide(&eval(mediator, record), &branch, record)
        }
        // `%` is a lazy runtime gate. The pure record calculus has no oracle
        // answer with which to choose a branch, so its static meaning is the
        // condition that controls the gate; orchestration evaluates exactly
        // one continuation after the condition answers `0` or `1`.
        Expr::Conditional { condition, .. } => eval(condition, record),
        // one arrow, two readings: `(-> a b)` refines b by a, `(<- a b)`
        // refines a by b — the law (-> a b) ≡ (<- b a) holds by construction
        Expr::Forward(a, b) => refine(&eval(b, record), &eval(a, record), record),
        Expr::Backflow(a, b) => refine(&eval(a, record), &eval(b, record), record),
        // All three are transparent to the calculus: a model binding changes
        // only the host route, an input value is absent from the static record,
        // and a function is a name for its body.
        Expr::Model { body, .. } | Expr::Function { body, .. } => eval(body, record),
        Expr::Call { args, .. } => eval(&Expr::Compose(args.clone()), record),
    }
}

/// Parse and evaluate a source string against a record.
///
/// # Errors
///
/// Returns a syntax error when `src` is not a valid Rebis program.
pub fn run(src: &str, record: &Record) -> Result<Concept, Error> {
    Ok(eval(&parse(src)?, record))
}

// ── the model seam ──

/// The stable structural location of one concurrently evaluated square branch.
///
/// A scope is empty at the orchestration root. Each nested element records the
/// square occurrence within its parent scope and the branch's source-order
/// position within that square. Hosts can use the value as a map key for
/// branch-local resources such as sessions, sandboxes, or Git worktrees.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExecutionScope(Vec<(usize, usize)>);

impl ExecutionScope {
    /// The orchestration root, before any parallel square branch is entered.
    #[must_use]
    pub const fn root() -> Self {
        Self(Vec::new())
    }

    /// Whether this scope is the orchestration root.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Derive a branch scope for a square occurrence and zero-based branch.
    ///
    /// Hosts normally receive already-derived scopes through
    /// [`Oracle::begin_parallel`]; this is public for wrappers that need to
    /// mirror the runtime's structural naming.
    #[must_use]
    pub fn branch(&self, square: usize, branch: usize) -> Self {
        let mut path = self.0.clone();
        path.push((square, branch));
        Self(path)
    }
}

impl std::fmt::Display for ExecutionScope {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_root() {
            return formatter.write_str("root");
        }
        for (index, (square, branch)) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("/")?;
            }
            write!(formatter, "s{square}:b{branch}")?;
        }
        Ok(())
    }
}

/// How a host answered when asked to judge a mediator square.
///
/// A square whose head is pure symbols is judged by the calculus: each branch
/// answer is scored by round-trip holonomy onto the mediator's own tokens and
/// the lowest wins. That is the whole of Rebis's mediation, and it is
/// deliberately free — it fires nothing and reads nothing outside the run.
///
/// Some judgements cannot be made that way. Counting how many branches agreed
/// is arithmetic on the answers, not a similarity score. Handing each answer to
/// a test suite is a fact about the world. Neither can be spelled with the 22
/// operators, and neither is worth a twenty-third: they are things the HOST
/// knows and the language does not, which is exactly what a seam is for.
///
/// So a host may claim a mediator by name. `[vote]` and `[check]` are symbol
/// mediators like any other as far as the parser, the formatter, the canvas and
/// the record are concerned; only the judgement changes, and only for a host
/// that says it owns the word. Every host that has not thought about this
/// returns [`Mediation::Declined`] and the language behaves exactly as before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mediation {
    /// Not a name this host supplies. The calculus judges the square as usual.
    ///
    /// The default, and the answer a host must give for any word it does not
    /// recognise — otherwise a program's ordinary `[merger]` or `[judge]` would
    /// stop meaning what it means everywhere else.
    Declined,
    /// The host owns the name and chose this answer, by zero-based index into
    /// the accepted branch answers it was given.
    Chose(usize),
    /// The host owns the name and no branch survived it.
    ///
    /// Not a failure. A gate that can refuse is the point of having one, and a
    /// square that mediates to nothing is a shape the language already has —
    /// it is what the calculus does when no branch round-trips at all.
    Refused {
        /// What to tell a reader of the trace.
        why: String,
    },
    /// The host owns the name and could not run it.
    ///
    /// A missing verifier, a gate the run holds no authority for, a subprocess
    /// that would not start. Reported as an oracle diagnostic, and the square
    /// answers nothing — deliberately NOT the same outcome as a clean refusal,
    /// because "the gate said no" and "there was no gate" must not look alike.
    Failed {
        /// Host-defined explanation.
        message: String,
    },
}

/// One structurally assembled model call. The optional input span identifies
/// only data delivered by an arrow/mediator; literal prompt text cannot forge
/// it. Hosts may project that data for a provider while retaining the original
/// prompt for archives, diagnostics and checkpoint identity.
#[derive(Clone, Copy, Debug)]
pub struct OracleCall<'a> {
    /// Complete original prompt, including framing and delivered data.
    pub prompt: &'a str,
    /// Exclusive UTF-8 byte span of the delivered data, if present.
    pub input: Option<(usize, usize)>,
    /// Files supplied by the enclosing input scopes.
    pub attached: &'a [Attachment],
    /// Effective lexical model route, or the host default.
    pub model: Option<&'a str>,
    /// Scoped thought modality.
    pub thinking: Thinking,
    /// Scoped reasoning effort, or the provider default.
    pub effort: Option<crate::syntax::Effort>,
    /// Structural branch identity.
    pub scope: &'a ExecutionScope,
    /// Zero-based call position within this branch.
    pub call: usize,
}

/// One call of a learned function `(' block)`.
///
/// The block is the function's definition and its teacher; its canonical source
/// names the function, and the routed input is its argument. A host keys whatever
/// it learns by [`LearnCall::function`] and answers or observes through
/// [`Oracle::try_recall`] and [`Oracle::observe`].
#[derive(Clone, Copy, Debug)]
pub struct LearnCall<'a> {
    /// Stable identity: `lf-` and the FNV-1a 64-bit hash of [`LearnCall::source`].
    /// The same block written anywhere, in any program, is the same function.
    pub function: &'a str,
    /// The block's canonical source, after macro expansion: what defines it.
    pub source: &'a str,
    /// The argument: the value an arrow routed into the block, if any.
    pub input: Option<&'a str>,
    /// Structural branch identity, as for [`OracleCall::scope`].
    pub scope: &'a ExecutionScope,
    /// The block's model graph as s-expressions ([`crate::ModelGraph::to_sexp`]): the
    /// architecture a learner can build for it, module by module.
    pub graph: &'a str,
}

/// What one module of a learned function's model graph answered while the block taught: the
/// teacher's trace, so a learner can supervise every module and not only the final answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeAnswer {
    /// The module's path id in the model graph (`"0.1"`).
    pub node: String,
    /// The module's name: its prompt text.
    pub name: String,
    /// What it answered.
    pub answer: String,
}

/// The identity of the learned function whose definition is `source` (canonical
/// Rebis text): `lf-` and 16 hex digits of its FNV-1a 64-bit hash. Stable across
/// runs, hosts and machines, so a learner can key what it has learned by it.
#[must_use]
pub fn learned_function_id(source: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("lf-{hash:016x}")
}

/// The model seam used by orchestration: fire a prompt and receive text.
/// Hosts adapt their model client to this; tests script it. Default methods
/// preserve the program's prompt and `INPUT:`/`RESULT n:` transport labels.
/// A provider host can project input data through [`Oracle::try_fire_call`].
pub trait Oracle {
    /// Answer one prompt, or decline.
    fn fire(&self, prompt: &str) -> Option<String>;

    /// Answer a learned function `(' block)` from what the host has learned, or
    /// decline so the block runs as its own teacher.
    ///
    /// `Ok(Some(answer))` replaces running the block: the answer enters the
    /// record exactly as the block's answer would have. `Ok(None)` — the
    /// default, and what any host that learns nothing returns — runs the block.
    /// Return an answer only when the host trusts it; how confident is enough is
    /// host policy, never the language's.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the learner fails; the runtime reports
    /// it and runs the block, so a broken learner never loses the answer.
    fn try_recall(&self, _call: LearnCall<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// See a learned function's block answer its argument, so the host can learn
    /// it. Called once per taught call, after the block produced an answer; never
    /// called for a recalled answer or when the block produced nothing. The
    /// default ignores it.
    fn observe(&self, _call: LearnCall<'_>, _answer: &str) {}

    /// [`Oracle::observe`] with the teacher's trace: what each module of the block's model graph
    /// answered on the way to `answer`, in the order they answered. The default forwards to
    /// `observe`, so a host that learns only final answers implements that alone.
    fn observe_trace(&self, call: LearnCall<'_>, answer: &str, _nodes: &[NodeAnswer]) {
        self.observe(call, answer);
    }

    /// Backend context boundary. By default, preserve the complete prompt and
    /// the existing routing/attachment/effort ladder. No language syntax is
    /// added and deterministic hosts need not enable lossy projection.
    ///
    /// # Errors
    /// Returns the host's projection or provider failure.
    fn try_fire_call(&self, request: OracleCall<'_>) -> Result<Option<String>, String> {
        self.try_fire_effort(
            request.prompt,
            request.attached,
            request.model,
            request.thinking,
            request.effort,
            request.scope,
            request.call,
        )
    }

    /// Answer one prompt while preserving host/provider failures.
    ///
    /// Existing infallible adapters only need to implement [`Oracle::fire`].
    /// Production hosts should override this method so execution can distinguish
    /// an intentional decline (`Ok(None)`) from a failed model call (`Err`).
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the provider cannot complete the call.
    fn try_fire(&self, prompt: &str) -> Result<Option<String>, String> {
        Ok(self.fire(prompt))
    }

    /// Answer a prompt within a stable structural branch scope.
    ///
    /// The default preserves the one-method Oracle contract by forwarding to
    /// [`Oracle::try_fire`]. A host that gives parallel branches isolated
    /// resources can override this method and select them by `scope`. `call`
    /// is the zero-based prompt position within that scope and is stable
    /// regardless of branch completion order.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the provider cannot complete the
    /// call.
    fn try_fire_scoped(
        &self,
        prompt: &str,
        _scope: &ExecutionScope,
        _call: usize,
    ) -> Result<Option<String>, String> {
        self.try_fire(prompt)
    }

    /// Answer a prompt with an optional host-defined model selector.
    ///
    /// `model` is `Some` inside a `(/ provider:model expr)` subtree and `None`
    /// when the program inherits the host's default. The default deliberately
    /// ignores the selector and forwards to [`Oracle::try_fire_scoped`], so
    /// existing hosts remain source-compatible; routing-aware hosts override
    /// only this method.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the selected provider cannot
    /// complete the call.
    fn try_fire_routed(
        &self,
        prompt: &str,
        _model: Option<&str>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.try_fire_scoped(prompt, scope, call)
    }

    /// Answer a prompt with files in scope.
    ///
    /// `attached` is everything supplied by the enclosing `(& port …)` forms,
    /// outermost first. Defaulted to [`Oracle::try_fire_routed`], so a
    /// text-only host is untouched and a program that attaches a picture still
    /// runs — the prompt fires, the picture is simply not seen. A host that
    /// can carry them puts them on the wire here.
    ///
    /// The prompt is unchanged by attachment: what a model reads is still the
    /// program's own text, and the files are beside it rather than described
    /// into it. The runtime authors no prompt text of its own, here as
    /// everywhere.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the provider cannot complete the
    /// call.
    fn try_fire_attached(
        &self,
        prompt: &str,
        _attached: &[Attachment],
        model: Option<&str>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        self.try_fire_routed(prompt, model, scope, call)
    }

    /// Answer a prompt under a thought modality the program asked for.
    ///
    /// The default ignores `thinking` and behaves exactly as before, so every
    /// existing adapter keeps working and a program using `<->` or `>-<` on a
    /// host that has no notion of reasoning still means what it says — the
    /// wrappers change where thinking is kept, never what is computed.
    ///
    /// A host with reasoning levels should override this: `Closed` is worth
    /// honouring on any gate, and `Kept` is the one that needs somewhere to put
    /// what it keeps.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the provider cannot complete the call.
    fn try_fire_thinking(
        &self,
        prompt: &str,
        attached: &[Attachment],
        model: Option<&str>,
        thinking: Thinking,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        let _ = thinking;
        self.try_fire_attached(prompt, attached, model, scope, call)
    }

    /// Fire with the effort `(: level …)` asked for, in addition to everything
    /// above.
    ///
    /// The last rung on the ladder, and the only one that says how much work to
    /// do rather than what to do it with. `None` is no `:` in scope: the host
    /// spends whatever it would have spent, which is what every host did before
    /// the form existed.
    ///
    /// `thinking` still arrives beside it and still means what it meant. The two
    /// are orthogonal — `(: max (<-> A))` asks for a lot of reasoning AND for it
    /// to be kept apart — so a host that honours both should read both. Where
    /// they conflict the narrower one wins: `Thinking::Closed` asked for no
    /// deliberation at all, and there is no effort that overrides that.
    ///
    /// # Errors
    ///
    /// Returns a host-defined message when the provider cannot complete the call.
    // Eight, because the ladder adds one parameter per rung and this is the
    // bottom of it. Grouping them into a struct would make the defaulted
    // overrides above — the whole point of the ladder — impossible to write.
    #[allow(clippy::too_many_arguments)]
    fn try_fire_effort(
        &self,
        prompt: &str,
        attached: &[Attachment],
        model: Option<&str>,
        thinking: Thinking,
        effort: Option<crate::syntax::Effort>,
        scope: &ExecutionScope,
        call: usize,
    ) -> Result<Option<String>, String> {
        let _ = effort;
        self.try_fire_thinking(prompt, attached, model, thinking, scope, call)
    }

    /// May a run route itself to this model?
    ///
    /// Asked only for a selector the RUN chose — `(/ ,name …)` — never for one
    /// written on the page. A written selector is a person's decision and needs
    /// no sanction; a computed one is the program's, and a program that can
    /// pick its own backend can pick an expensive one nobody agreed to.
    ///
    /// The default permits everything, so a host that has not thought about it
    /// behaves exactly as before. A host that meters its own spending should
    /// override this and answer for the models it is willing to pay for.
    ///
    /// Refusal is not an error: the route is declined, a diagnostic says so,
    /// and the run continues on whatever model was already in scope. A run
    /// stopped dead by a policy it could not have known about would be worse
    /// than one that carried on under the model it was already using.
    fn permits_model(&self, _model: &str) -> bool {
        true
    }

    /// Judge a mediator square this host claims by name.
    ///
    /// `mediator` is the square's head as written — the same string the
    /// calculus scores against, so `[check]` arrives as `"check"`. `branches`
    /// are the accepted branch answers in source order, which is the only
    /// thing a judgement is entitled to see.
    ///
    /// Note what a host is **not** given: any way for the program to hand it a
    /// command. A square's head is one atom, so `[check]` can name a gate and
    /// cannot carry `"rm -rf /"` into one. Where a hosted mediator runs
    /// something, what it runs is the host's configuration and the operator's
    /// decision, never a string the program wrote. That is a narrower feature
    /// than it might have been, and it is narrower on purpose.
    ///
    /// Return [`Mediation::Declined`] for every word this host does not own,
    /// which is what the default does and why an existing host is unaffected.
    ///
    /// **This is an authority surface.** A host that resolves a name to a
    /// subprocess has given a written program the ability to start one, so a
    /// host must decide per name whether the run is entitled to it and answer
    /// [`Mediation::Failed`] when it is not. The language does not and cannot
    /// make that decision: it does not know what the run is allowed to do.
    ///
    /// Cost stays readable. Whatever a host does here, the square has already
    /// fired exactly the branches written on the page — a judgement spends no
    /// firings, so `[vote]` and `[check …]` cost what `[merger]` costs and the
    /// price of a program is still countable by reading it.
    fn mediate(&self, _mediator: &str, _branches: &[String]) -> Mediation {
        Mediation::Declined
    }

    /// Prepare resources for the children of one parallel square.
    ///
    /// Returning `Ok(true)` permits concurrent evaluation. `Ok(false)` asks
    /// the runtime to execute this square sequentially in `parent` instead,
    /// which lets optional isolation hosts fall back safely. The default
    /// needs no resources and permits ordinary in-memory parallelism.
    ///
    /// # Errors
    ///
    /// Returns a host-defined setup failure. Rebis reports it as an oracle
    /// diagnostic and evaluates the square sequentially.
    fn begin_parallel(
        &self,
        _parent: &ExecutionScope,
        _children: &[ExecutionScope],
    ) -> Result<bool, String> {
        Ok(true)
    }

    /// Reconcile and release resources after parallel square children finish.
    ///
    /// Rebis calls this after every child has completed and before the
    /// mediator runs. The default has nothing to reconcile.
    ///
    /// # Errors
    ///
    /// Returns a host-defined reconciliation failure, reported as an oracle
    /// diagnostic. The mediator still runs so it can report or repair the
    /// host-visible state when appropriate.
    fn finish_parallel(
        &self,
        _parent: &ExecutionScope,
        _children: &[ExecutionScope],
    ) -> Result<(), String> {
        Ok(())
    }
}

/// A file handed to a model alongside a prompt.
///
/// The core never reads one, sniffs one, or decides what a model can do with
/// one — a host supplies these through [`Inlet::ask`] and a host
/// puts them on the wire through [`Oracle::try_fire_attached`]. What the language
/// contributes is the one thing a host cannot decide for itself: **where an
/// attachment is in scope**, which is the extent of the `(& port …)` that
/// received it.
///
/// That scope rule is the whole design. Tracking an attachment along the value
/// path instead — so a prompt receiving the port's text as `INPUT:` also
/// received its bytes — would make what a model can see depend on where an
/// answer happened to flow, which is invisible in the source. Scoped to the
/// body, a reader can point at exactly the prompts that see the picture: the
/// ones written inside the boundary.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attachment {
    /// IANA media type, e.g. `image/png`. Host policy: the core does not
    /// inspect the bytes and does not know which types a model accepts.
    pub media_type: String,
    /// What the file was called, for the trace and for a host that wants to
    /// name it to the model.
    pub name: String,
    /// The bytes, exactly as the host read them.
    pub bytes: Vec<u8>,
}

/// A value received on a port, and anything attached to it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Received {
    /// The text the port binds to. A file with no useful text — a picture —
    /// gives its name here, so a program that mentions the port still reads as
    /// something rather than as a hole.
    pub text: String,
    /// Files in scope for the body of the receiving `&`.
    pub attachments: Vec<Attachment>,
}

/// The input seam used by `(&)` and `(&: source)`.
///
/// The language core never reads a file, a socket, or another process. It
/// decides only *when* a value is obtained — where the operator is written —
/// and hands the decision of *how* to the host.
///
/// The two methods are the two forms. [`Inlet::ask`] is `(&)`: no source is
/// named, so the host chooses one — a prompt, a queue, a line of stdin — and
/// may block until a value arrives, which is what makes `&` the language's
/// "stop until it receives input". [`Inlet::load`] is `(&: source)`: the
/// program named something, and the host decides whether that name may be
/// read at all.
///
/// That split is also the security boundary. A program can *name* a file; it
/// cannot open one. A host that permits no reads implements only `ask`, and a
/// program that asks for a path simply obtains nothing — diagnosed, and the
/// program's structure intact.
pub trait Inlet {
    /// Obtain a value with no source named.
    ///
    /// `label` is the name the value is about to be bound to, when the obtain
    /// sits in a `(= name …)` — so a host that must ask a person can say what
    /// it is asking for. It is a courtesy, not addressing: nothing routes on
    /// it, and a host that ignores it is correct.
    fn ask(&self, label: Option<&str>) -> Option<Received>;

    /// Obtain the value of a source the program named.
    ///
    /// Defaults to `None`, so a host grants filesystem access by writing this
    /// method rather than by forgetting to forbid it.
    fn load(&self, source: &str) -> Option<Received> {
        let _ = source;
        None
    }
}

// ── the gate application: round-trip fidelity, expressed in the language ──

/// Extract the first well-formed group or structural context expression embedded in
/// text (a model reply may wrap it in prose). None when nothing parses.
#[must_use]
pub fn parse_embedded(text: &str) -> Option<Expr> {
    for (start, opening) in text.char_indices() {
        if opening == '?' && text[start..].starts_with("?<") {
            if let Some(expression) = embedded_context(&text[start..]) {
                return Some(expression);
            }
        }
        if opening != '(' {
            continue;
        }
        let mut depth = 0usize;
        let mut in_prompt = false;
        let mut escaped = false;
        let mut in_comment = false;
        for (relative, character) in text[start..].char_indices() {
            if in_comment {
                if character == '\n' {
                    in_comment = false;
                }
                continue;
            }
            if in_prompt {
                if escaped {
                    escaped = false;
                } else {
                    match character {
                        '\\' => escaped = true,
                        '"' => in_prompt = false,
                        _ => {}
                    }
                }
                continue;
            }
            match character {
                '"' => in_prompt = true,
                // Parentheses inside a `;` comment are not structure.
                ';' => in_comment = true,
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let end = start + relative + character.len_utf8();
                        if let Ok(expression) = parse(&text[start..end]) {
                            return Some(expression);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

// Use the language lexer so quoted angles, comments and ordinary operators in
// selector expressions have exactly the same boundaries as executable source.
fn embedded_context(text: &str) -> Option<Expr> {
    use crate::syntax::{tokens, TokenKind, MAX_SOURCE_BYTES};
    let mut end = text.len().min(MAX_SOURCE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let candidate = &text[..end];
    let mut depth = 0usize;
    for token in tokens(candidate) {
        match token.kind {
            TokenKind::ContextSelect => depth += 1,
            TokenKind::ContextAngle if &candidate[token.start..token.end] == "<" => depth += 1,
            TokenKind::ContextAngle => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return parse(&candidate[..token.end]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

/// What a `%` binary gate read out of an answer.
///
/// See [`gate_answer`] for the reading itself and for why it is a reading
/// rather than an equality test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateAnswer {
    /// Exactly one verdict token, and it was `1`.
    One,
    /// Exactly one verdict token, and it was `0`.
    Zero,
    /// No `0` and no `1` anywhere. The answer was about something else.
    Absent,
    /// More than one verdict token, so the answer decided nothing.
    Ambiguous,
}

/// Read a `%` gate's verdict out of a model's answer.
///
/// The gate accepts an answer **containing exactly one** `0`-or-`1` token,
/// rather than an answer that is nothing else. A model told to return one
/// character routinely returns `"The correct result is 0."`, which is the right
/// verdict wearing a sentence; refusing it spends two calls to decide nothing.
///
/// Uniqueness is the whole safety property, and it is why this is not "find the
/// first digit". `"I found 0 issues, so the answer is 1"` holds both tokens and
/// its leading digit is the wrong one — that answer is [`GateAnswer::Ambiguous`]
/// and still runs neither branch.
///
/// A token is a whitespace-separated word with non-alphanumerics trimmed from
/// its ends, matched exactly. Trimming only the ends is what keeps `1.000` and
/// `10` out: both survive as themselves, neither equals `0` or `1`, and both are
/// ignored. `"**1**"`, `"`0`"`, and `"0."` are the same token wearing markup.
///
/// What this deliberately does NOT do is read words. `"Yes"` is [`GateAnswer::Absent`],
/// because matching English would be both endless and untrue of the next
/// language. And no reading catches negation: `"The answer is not 1."` holds one
/// token and reads as one. A gate is a place to spend a compliant model or a
/// constrained sampler, and this reading is what makes the common case free.
#[must_use]
pub fn gate_answer(answer: &str) -> GateAnswer {
    let mut seen: Option<bool> = None;
    for word in answer.split_whitespace() {
        let token = word.trim_matches(|character: char| !character.is_ascii_alphanumeric());
        let verdict = match token {
            "0" => false,
            "1" => true,
            _ => continue,
        };
        if seen.is_some() && seen != Some(verdict) {
            return GateAnswer::Ambiguous;
        }
        seen = Some(verdict);
    }
    match seen {
        Some(true) => GateAnswer::One,
        Some(false) => GateAnswer::Zero,
        None => GateAnswer::Absent,
    }
}

/// Round-trip holonomy of an echo against a task, evaluated on the record —
/// written in the language itself:
///
/// ```text
/// holonomy = 1 − score( (<- task echo) )
/// ```
///
/// how much of the task's evidence the echo fails to explain when flowed
/// backwards. An echo containing no well-formed expression scores 1.0:
/// outside the language there is no round trip.
#[must_use]
pub fn holonomy(task: &str, echo: &str, record: &Record) -> f32 {
    let want = content_tokens(task);
    if want.is_empty() {
        return 0.0;
    }
    let Some(echo_expr) = parse_embedded(echo) else {
        return 1.0;
    };
    let task_expr = Expr::Compose(want.into_iter().map(Expr::Symbol).collect());
    let refined = eval(
        &Expr::Backflow(Box::new(task_expr), Box::new(echo_expr)),
        record,
    );
    1.0 - refined.score
}

/// Deterministic reflection — edge two of the holonomy triangle, with no
/// model and no prompt. The calculus's own tokenizer compresses a candidate
/// answer to the expression of its content tokens.
#[must_use]
pub fn reflect(candidate: &str) -> Expr {
    Expr::Compose(
        content_tokens(candidate)
            .into_iter()
            .map(Expr::Symbol)
            .collect(),
    )
}

/// Promptless holonomy: transport a candidate around the full triangle —
/// task → candidate → [`reflect`] → back onto the task through the record —
/// entirely in the calculus. `0.0` means the loop closes (a faithful answer);
/// `1.0` means it cannot round-trip at all. A candidate with no content
/// tokens scores `1.0`.
#[must_use]
pub fn holonomy_reflected(task: &str, candidate: &str, record: &Record) -> f32 {
    let want = content_tokens(task);
    if want.is_empty() {
        return 0.0;
    }
    let echo = reflect(candidate);
    if matches!(&echo, Expr::Compose(items) if items.is_empty()) {
        return 1.0;
    }
    let task_expr = Expr::Compose(want.into_iter().map(Expr::Symbol).collect());
    let refined = eval(&Expr::Backflow(Box::new(task_expr), Box::new(echo)), record);
    1.0 - refined.score
}
