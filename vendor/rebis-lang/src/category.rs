//! Rebis's type system: a category **enriched over cost**.
//!
//! The `__` kernel checks and reduces pure categorical terms and validates
//! supplied equality certificates. The surrounding effectful language uses
//! structural contracts and rank-one inference, paired with lower bounds on
//! model calls. Named model responses remain assumed contracts; they are not
//! constructors of the pure calculus. Its equational laws cannot justify
//! regrouping host effects, invariant checks, or execution traces.
//!
//! ## The enrichment
//!
//! The cost operations are not invented for this checker. Each one is
//! forced by a semantics `docs/ALGEBRA.md` already proved:
//!
//! | Form | Cost | Why |
//! |---|---|---|
//! | `(.)` | `0` | `run_identity` fires nothing. The identity of the morphism monoid is the identity of the cost monoid too. |
//! | `"a prompt"` | `1` | One model call. |
//! | `(-> a b)` | `cost(a) + cost(b)` | Composition runs both, in order. |
//! | `([m] a b …)` | `cost(m) + Σ cost(branch)` | A product runs **every** branch — `run_square`'s proven isolation means all of them, independently. |
//! | `(% c y n)` | `cost(c) + min(cost(y), cost(n))` | A coproduct runs **exactly one** branch. Lazily: the other never fires. |
//!
//! Product **sums**; coproduct **mins**. That is not decoration on top of
//! the categorical duality — it *is* the duality, now carrying weight: the
//! construct that runs everything accumulates, the construct that chooses
//! one commits to only what every choice must spend.
//!
//! ## A floor, never a guess
//!
//! Cost inference computes a **provable lower bound** on model calls: the
//! number this program cannot avoid firing. Anything the checker cannot
//! see through — a host builtin, a `><` generation, an unresolved module —
//! contributes `0` rather than a guess, so the floor is always sound and
//! never invents a cost that might not happen. A declared ceiling is
//! refused only when the floor *already* exceeds it, which cannot be a
//! false alarm: the program provably spends more than it promised.
//!
//! This is `RuntimeLimits`' own "measure before you spend" discipline,
//! moved ahead of the run: `(_ pipeline A B * 3)` declares that
//! `pipeline` fires at most three times, and a `pipeline` whose own
//! structure guarantees five refuses the whole program before firing the
//! first.
//!
//! ## The ordinary categorical part
//!
//! Objects are written in Rebis's own operators, recursively, rather than
//! a separate type grammar:
//!
//! - a bare name — `Number`, `Verdict` — the leaf case;
//! - `(-> A B)` / `(<- B A)` — the type of a *morphism itself*;
//! - `([Tag] A B …)` — a tagged product, `[]`'s own shape reused;
//! - `(* Tag A)` — `A`, marked or refined by `Tag`;
//! - `(.. (* Tag1 A1) (* Tag2 A2) …)` — an n-ary tagged sum;
//! - `(? Name)` — a generic variable, scoped to its own declaration and
//!   instantiated fresh at every use (ordinary let-polymorphism).
//!
//! ## Total, not partial
//!
//! Every expression gets a type. Where a type is not yet known, the
//! checker uses a **fresh unification variable**, never a silent "don't
//! check" — so an unknown composes by being *solved*, not by being
//! skipped. A failed unification reports once and yields
//! [`Object::Error`], which unifies with everything silently, so one root
//! cause produces one diagnostic rather than one per site it touches.
//!
//! Macros are solved in dependency order (callees before callers), and an
//! undeclared macro's inferred signature is generalized exactly like a
//! declared generic one — there is no second-class inferred type.
//!
//! **Opt-in, but enforced once opted into.** A program with no `_`
//! declarations is checked (cheaply — a pure read of `expr`, no model
//! calls), finds nothing, and runs exactly as it always did. A program
//! that *does* declare is held to it: `run_orchestration` refuses to run a
//! program whose own declarations disagree — no engine constructed,
//! nothing fired.
//!
//! See `docs/CATEGORY.md` for worked examples and `paper/category-paper.md`
//! for the underlying theory.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::syntax::Expr;

mod kernel;
pub use kernel::{check_categorical, normalize_categorical};
pub(crate) use kernel::{is_categorical_template, normalize_with_aliases};

// ── objects ─────────────────────────────────────────────────────────────

/// A type — an object in the category — built recursively from Rebis's own
/// operators rather than a separate type grammar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    /// `1`: the terminal object (the empty product).
    Unit,
    /// A bare name — the leaf case.
    Named(String),
    /// `(-> A B)`: the type of a *morphism itself*, for a macro whose
    /// parameter or answer is another macro rather than a plain value.
    Arrow(Box<Object>, Box<Object>),
    /// `([Tag] A B …)`: a tagged product of factors — `[]`'s own shape.
    Product(String, Vec<Object>),
    /// `(* Tag A)`: `A`, marked or refined by `Tag`.
    Tagged(String, Box<Object>),
    /// `(.. (* Tag1 A1) …)`: an n-ary tagged sum.
    Coproduct(Vec<(String, Object)>),
    /// A unification variable — read from an explicit `(? Name)`, or
    /// synthesized for anything not yet known. Never written by hand
    /// outside a declaration.
    Var(u32),
    /// A **rigid** variable: a declared universal, while the definition
    /// that promised it is being checked.
    ///
    /// `Var` and `Rigid` are the two readings of the same `(? A)`, and
    /// conflating them is unsound. At a *use* site `(? A)` means "the
    /// caller picks", so it must be a solvable hole — that is
    /// let-polymorphism, and `instantiate` makes a fresh `Var` for it. At
    /// a *definition* site it means the opposite: "the body must work for
    /// every A the caller might pick", so nothing the body does may
    /// choose one. A `Var` there lets the body pick, and a declaration of
    /// `∀A. A → A` implemented by a `Number → Number` helper was accepted
    /// — with the declaration then silently rewritten to `Number →
    /// Number`, so the checker both accepted a lie and reported it as the
    /// author's own words.
    ///
    /// A `Rigid` unifies with itself and with nothing else. This is
    /// skolemization, and the split is the reason it can be stated at all.
    Rigid(u32),
    /// The error object. Produced by a failed unification *after* that
    /// failure has been reported once, and unifies with everything
    /// silently thereafter — so a single root cause yields a single
    /// diagnostic instead of one per site it reaches. The standard
    /// technique every production type checker uses to stop cascades.
    Error,
}

/// Render one variable id as a short, stable name — `a`, `b`, …, `a1`, ….
fn var_name(id: u32) -> String {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
    let letter = LETTERS[(id % 26) as usize] as char;
    let suffix = id / 26;
    if suffix == 0 {
        letter.to_string()
    } else {
        format!("{letter}{suffix}")
    }
}

/// `Object`'s [`std::fmt::Display`] renders real category-theory notation, so a
/// diagnostic reads as the mathematics it is naming:
///
/// | Rebis source | Notation |
/// |---|---|
/// | `(-> A B)` | `A → B` |
/// | `([Tag] A B)` | `Tag⟨A, B⟩` |
/// | `(* Tag A)` | `Tag A` |
/// | `(.. (* X A) (* Y B))` | `X A + Y B` |
/// | `(? A)` | `?a` |
impl fmt::Display for Object {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Object::Unit => formatter.write_str("1"),
            Object::Named(name) => formatter.write_str(name),
            Object::Var(id) => write!(formatter, "?{}", var_name(*id)),
            // `!a` rather than `?a`: a rigid is the one variable a
            // mismatch may NOT be resolved by choosing a type for.
            Object::Rigid(id) => write!(formatter, "!{}", var_name(*id)),
            Object::Error => formatter.write_str("<error>"),
            Object::Arrow(domain, codomain) => {
                if matches!(domain.as_ref(), Object::Arrow(..)) {
                    write!(formatter, "({domain}) → {codomain}")
                } else {
                    write!(formatter, "{domain} → {codomain}")
                }
            }
            Object::Product(tag, factors) => {
                write!(formatter, "{tag}⟨")?;
                for (index, factor) in factors.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(", ")?;
                    }
                    write!(formatter, "{factor}")?;
                }
                formatter.write_str("⟩")
            }
            Object::Tagged(tag, inner) => {
                if matches!(inner.as_ref(), Object::Arrow(..) | Object::Tagged(..)) {
                    write!(formatter, "{tag} ({inner})")
                } else {
                    write!(formatter, "{tag} {inner}")
                }
            }
            Object::Coproduct(variants) => {
                if variants.is_empty() {
                    return formatter.write_str("0");
                }
                for (index, (tag, payload)) in variants.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(" + ")?;
                    }
                    if matches!(payload, Object::Arrow(..) | Object::Tagged(..)) {
                        write!(formatter, "{tag} ({payload})")?;
                    } else {
                        write!(formatter, "{tag} {payload}")?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl Object {
    /// Render `self` back as the literal, parseable Rebis source it would
    /// have been read from — the inverse of the internal `parse_object` reader.
    #[must_use]
    pub fn to_rebis(&self) -> String {
        match self {
            Object::Unit => "1".to_string(),
            Object::Named(name) => name.clone(),
            // Rigidity is a fact about where a variable is being
            // CHECKED, not about the source it was read from: both write
            // back as the `(? …)` the author typed.
            Object::Var(id) | Object::Rigid(id) => format!("(? {})", var_name(*id)),
            Object::Error => "<error>".to_string(),
            Object::Arrow(domain, codomain) => {
                format!("(-> {} {})", domain.to_rebis(), codomain.to_rebis())
            }
            Object::Product(tag, factors) => {
                let factors: Vec<String> = factors.iter().map(Object::to_rebis).collect();
                format!("([{}] {})", label_source(tag), factors.join(" "))
            }
            Object::Tagged(tag, inner) => {
                format!("(* {} {})", label_source(tag), inner.to_rebis())
            }
            Object::Coproduct(variants) => {
                let variants: Vec<String> = variants
                    .iter()
                    .map(|(tag, payload)| {
                        Object::Tagged(tag.clone(), Box::new(payload.clone())).to_rebis()
                    })
                    .collect();
                format!("(.. {})", variants.join(" "))
            }
        }
    }
}

fn label_source(tag: &str) -> String {
    match crate::syntax::parse(tag) {
        Ok(Expr::Symbol(name)) if name == tag => tag.to_string(),
        _ => crate::syntax::format(&Expr::Prompt(tag.to_string())),
    }
}

// ── cost: the enrichment ────────────────────────────────────────────────

/// What running a morphism provably spends.
///
/// A **floor**, never a guess: anything the checker cannot see through
/// contributes [`Cost::FREE`] rather than an invented number, so a
/// violation reported against a declared ceiling can never be a false
/// alarm — the program genuinely cannot avoid spending that much.
///
/// Two components, because "one model call" is not one price. A `(: max
/// …)` deliberation and a one-token classification both fire once and
/// cost wildly different amounts, so counting calls alone understates
/// exactly the programs that spend the most:
///
/// - `fires` — model calls, the count.
/// - `weight` — the same calls, each multiplied by the deliberation its
///   enclosing effort rung asks for.
///
/// This is a **product quantale**: a product of quantales is a quantale,
/// with `⊗` and `⊕` taken componentwise, so the enrichment of
/// `docs/CATEGORY.md` extends to the pair unchanged. [`Cost::then`] (`+`,
/// identity `0`) applies to everything that runs in sequence or in full —
/// composition, and a product's branches — and [`Cost::choose`] (`min`)
/// to a coproduct's branches, where exactly one of them ever runs. The
/// quantale uses reversed numerical order, in which componentwise minimum
/// is a join. `PartialOrd` uses ordinary numerical order for budget checks.
/// The minimum is a floor in every component, though a choice may take its two
/// components from different branches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    /// Model calls this morphism cannot avoid firing.
    pub fires: u32,
    /// The same calls, weighted by the deliberation each one asks for.
    /// Equal to `fires` for a program that declares no effort at all,
    /// which is what keeps a declared budget's meaning unchanged for
    /// every program written before weighting existed.
    pub weight: u32,
}

impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        use std::cmp::Ordering;
        match (self.fires.cmp(&other.fires), self.weight.cmp(&other.weight)) {
            (Ordering::Equal, order) | (order, Ordering::Equal) => Some(order),
            (Ordering::Less, Ordering::Less) => Some(Ordering::Less),
            (Ordering::Greater, Ordering::Greater) => Some(Ordering::Greater),
            _ => None,
        }
    }
}

impl Cost {
    /// The identity of sequential composition: what `(.)` costs, and what anything
    /// the checker cannot see through contributes.
    pub const FREE: Cost = Cost {
        fires: 0,
        weight: 0,
    };

    /// The greatest representable cost, and identity of [`Cost::choose`].
    pub const MAX: Cost = Cost {
        fires: u32::MAX,
        weight: u32::MAX,
    };

    /// The deliberation multiplier for one effort rung. Doubling per rung:
    /// the ladder is four wide and each step is a real step, so a `max`
    /// call is treated as eight ordinary ones rather than as one.
    ///
    /// An effort selector resolved at run time (`,name`) is unknown here,
    /// and an unwrapped call takes the host's own default — both are
    /// charged [`Cost::UNWEIGHTED`], the cheapest rung, because a floor
    /// may under-count and must never over-count.
    pub const UNWEIGHTED: u32 = 1;

    #[must_use]
    const fn rung(level: crate::syntax::Effort) -> u32 {
        match level {
            crate::syntax::Effort::Low => 1,
            crate::syntax::Effort::Medium => 2,
            crate::syntax::Effort::High => 4,
            crate::syntax::Effort::Max => 8,
        }
    }

    /// One model call, at the given deliberation weight.
    #[must_use]
    pub const fn one(weight: u32) -> Cost {
        Cost { fires: 1, weight }
    }

    /// Sequential composition: both run, so both are paid for. The monoid
    /// operation for `->`, `<-`, and a `[]` product's branches.
    #[must_use]
    pub fn then(self, other: Cost) -> Cost {
        Cost {
            fires: self.fires.saturating_add(other.fires),
            weight: self.weight.saturating_add(other.weight),
        }
    }

    /// Lazy choice: exactly one branch runs, so the floor is whichever
    /// branch spends least. The monoid operation for `%`'s coproduct.
    #[must_use]
    pub fn choose(self, other: Cost) -> Cost {
        Cost {
            fires: self.fires.min(other.fires),
            weight: self.weight.min(other.weight),
        }
    }
}

impl fmt::Display for Cost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.fires, self.weight) {
            (0, _) => formatter.write_str("free"),
            (1, 1) => formatter.write_str("1 call"),
            (n, w) if n == w => write!(formatter, "{n} calls"),
            (1, w) => write!(formatter, "1 call, weight {w}"),
            (n, w) => write!(formatter, "{n} calls, weight {w}"),
        }
    }
}

// ── signatures ──────────────────────────────────────────────────────────

/// A declared morphism signature: `f : domain -> codomain`, plus the
/// budgets `f` promised to stay inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// What `f` consumes.
    pub domain: Object,
    /// What `f` answers with.
    pub codomain: Object,
    /// `(_ f A B MAX)`: a character ceiling on `f`'s own answer. Checked
    /// at run time — the checker cannot know an answer's length before one
    /// exists. See `run_orchestration`'s use of this field.
    pub max_chars: Option<usize>,
    /// `(_ f A B MAX FIRES)`: a ceiling on how many model calls `f` may
    /// make. Unlike `max_chars`, this **is** checkable ahead of the run:
    /// [`typecheck`] computes `f`'s provable cost floor from its own
    /// structure and refuses the program when the floor already exceeds
    /// the ceiling.
    pub max_fires: Option<u32>,
}

/// One violation this checker found, naming both sides of the mismatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryDiagnostic {
    /// A plain-language description of what failed.
    pub message: String,
}

impl CategoryDiagnostic {
    fn new(message: impl Into<String>) -> Self {
        CategoryDiagnostic {
            message: message.into(),
        }
    }
}

/// A generalized signature: the variables quantified over, plus the shape.
/// Declared generics (`(? A)`) and inferred macro types are the *same*
/// kind of thing — there is no second-class inferred type.
#[derive(Clone, Debug)]
struct Scheme {
    quantified: BTreeSet<u32>,
    domain: Object,
    codomain: Object,
}

// ── reading a type expression ───────────────────────────────────────────

/// Every direct child of `expr` this checker recurses into.
fn children(expr: &Expr) -> Vec<&Expr> {
    if kernel::is_categorical(expr) {
        return Vec::new();
    }
    match expr {
        Expr::Program(items)
        | Expr::Compose(items)
        | Expr::Numeric(items)
        | Expr::Imaginary(items)
        | Expr::Concat(items)
        | Expr::Meta(items)
        | Expr::Close(items)
        | Expr::Items(items)
        | Expr::ContextSelect(items)
        | Expr::ContextSearch(items)
        | Expr::Flashback(items) => items.iter().collect(),
        Expr::Quote(inner) | Expr::Quasi(inner) | Expr::Unquote(inner) | Expr::Invert(inner) => {
            vec![inner]
        }
        Expr::Rescue { body, fallback } => vec![body.as_ref(), fallback.as_ref()],
        Expr::Square { mediator, branches } => {
            let mut out = Vec::with_capacity(branches.len() + 1);
            out.push(mediator.as_ref());
            out.extend(branches.iter());
            out
        }
        Expr::Dream(body)
        | Expr::Thought(body)
        | Expr::Learn(body)
        | Expr::Unthought(body)
        | Expr::Load(body)
        | Expr::Effort { body, .. }
        | Expr::Model { body, .. }
        | Expr::Function { body, .. } => vec![body.as_ref()],
        Expr::Bind { value, body, .. } => vec![value.as_ref(), body.as_ref()],
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => vec![condition, when_yes, when_no],
        Expr::Forward(a, b) | Expr::Backflow(a, b) => vec![a.as_ref(), b.as_ref()],
        Expr::Context { context, body } => vec![context.as_ref(), body.as_ref()],
        Expr::Supersede { topic, body } => vec![topic.as_ref(), body.as_ref()],
        Expr::Invariant { check, body } => vec![check.as_ref(), body.as_ref()],
        Expr::Call { args, .. } => args.iter().collect(),
        Expr::Source
        | Expr::Prompt(_)
        | Expr::Symbol(_)
        | Expr::Identity
        | Expr::Ask
        | Expr::Import { .. } => Vec::new(),
    }
}

/// Every `(_ Name TYPE)` alias in a program: a name standing for a type
/// expression, expanded wherever it appears in a type position.
pub(crate) type Aliases = BTreeMap<String, Expr>;

/// Collect every two-operand `(_ Name TYPE)` declaration — a **type
/// alias**. The operand count is what distinguishes it from a morphism
/// declaration: `(_ f A B)` says what `f` consumes and answers, while
/// `(_ Name TYPE)` says that `Name` *is* `TYPE`, so no new head and no
/// grammar change is needed to tell them apart.
pub(crate) fn collect_aliases(program: &Expr, out: &mut Aliases) {
    if let Expr::Call { name, args } = program {
        if name == "_" {
            if let [Expr::Symbol(alias), body] = args.as_slice() {
                out.insert(alias.clone(), body.clone());
            }
            return;
        }
    }
    for child in children(program) {
        collect_aliases(child, out);
    }
}

/// Read one type expression into an [`Object`]. `None` means `expr` is not
/// a finite shape this module reads as a type. Declaration collection
/// reports every failed read, including aliases and expansion limits.
///
/// `var_scope`/`next_var` give `(? Name)` its per-declaration scoping:
/// the same map is threaded through one declaration's domain and codomain,
/// and is fresh for every other declaration.
pub(crate) fn parse_object(
    expr: &Expr,
    var_scope: &mut BTreeMap<String, u32>,
    next_var: &mut u32,
    aliases: &Aliases,
    expanding: &mut BTreeSet<String>,
) -> Option<Object> {
    // Source nesting alone does not bound an alias expansion: a shallow
    // sequence of aliases can describe a very deep or exponential object.
    parse_object_bounded(
        expr,
        var_scope,
        next_var,
        aliases,
        expanding,
        &mut 16_384,
        0,
    )
}

#[allow(clippy::too_many_arguments)]
fn parse_object_bounded(
    expr: &Expr,
    var_scope: &mut BTreeMap<String, u32>,
    next_var: &mut u32,
    aliases: &Aliases,
    expanding: &mut BTreeSet<String>,
    fuel: &mut usize,
    depth: usize,
) -> Option<Object> {
    if depth >= crate::syntax::MAX_SYNTAX_DEPTH {
        return None;
    }
    // Labels are owned by the expanded tree too. Counting just nodes allows
    // a large label behind a short alias to be copied thousands of times.
    let label_bytes = match expr {
        Expr::Symbol(name) => name.len(),
        Expr::Square {
            mediator: label, ..
        }
        | Expr::Supersede { topic: label, .. } => match label.as_ref() {
            Expr::Symbol(name) | Expr::Prompt(name) => name.len(),
            _ => 0,
        },
        Expr::Flashback(args) => match args.as_slice() {
            [Expr::Symbol(name)] => name.len(),
            _ => 0,
        },
        _ => 0,
    };
    *fuel = fuel.checked_sub(1 + label_bytes.div_ceil(64))?;
    let mut read = |expr: &Expr, expanding: &mut BTreeSet<String>| {
        parse_object_bounded(
            expr,
            var_scope,
            next_var,
            aliases,
            expanding,
            fuel,
            depth + 1,
        )
    };
    match expr {
        Expr::Symbol(name) if name == "1" => Some(Object::Unit),
        Expr::Symbol(name) if name == "0" => Some(Object::Coproduct(Vec::new())),
        // A name that stands for a type expands to it. Aliases are
        // **transparent**: the expansion IS the object, so an alias and
        // the type it names are the same object and compose
        // interchangeably. `expanding` breaks a cycle — a self-referential
        // alias is left as a plain leaf rather than expanded forever, and
        // `solve` reports it.
        Expr::Symbol(name) => {
            if let Some(body) = aliases.get(name) {
                if expanding.insert(name.clone()) {
                    let expanded = read(body, expanding);
                    expanding.remove(name);
                    return expanded;
                }
            }
            Some(Object::Named(name.clone()))
        }
        Expr::Forward(domain, codomain) => Some(Object::Arrow(
            Box::new(read(domain, expanding)?),
            Box::new(read(codomain, expanding)?),
        )),
        // `(<- a b) ≡ (-> b a)` exactly — the same reading, pre-swapped.
        Expr::Backflow(consumer, producer) => Some(Object::Arrow(
            Box::new(read(producer, expanding)?),
            Box::new(read(consumer, expanding)?),
        )),
        Expr::Square { mediator, branches } => {
            let (Expr::Symbol(tag) | Expr::Prompt(tag)) = mediator.as_ref() else {
                return None;
            };
            let factors = branches
                .iter()
                .map(|branch| read(branch, expanding))
                .collect::<Option<Vec<_>>>()?;
            Some(Object::Product(tag.clone(), factors))
        }
        Expr::Supersede { topic, body } => {
            let tag = match topic.as_ref() {
                Expr::Symbol(name) => name.clone(),
                Expr::Prompt(text) => text.clone(),
                _ => return None,
            };
            Some(Object::Tagged(tag, Box::new(read(body, expanding)?)))
        }
        // `(? Name)`: a generic variable — an ordinary call, read
        // specially only in type position, so this needed no grammar
        // change at all.
        Expr::Flashback(args) => match args.as_slice() {
            [Expr::Symbol(var)] => {
                let id = *var_scope.entry(var.clone()).or_insert_with(|| {
                    let id = *next_var;
                    *next_var += 1;
                    id
                });
                Some(Object::Var(id))
            }
            _ => None,
        },
        // `(.. (* Tag1 A1) …)`: an n-ary tagged sum.
        Expr::Call { name, args } if name == ".." => {
            let mut variants = BTreeMap::new();
            for arg in args {
                match read(arg, expanding)? {
                    Object::Tagged(tag, inner) => {
                        if variants.insert(tag, *inner).is_some() {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            Some(Object::Coproduct(variants.into_iter().collect()))
        }
        _ => None,
    }
}

/// Read a budget operand: a bare unsigned integer, or the word `*`
/// meaning "no ceiling here" — which is what lets a caller declare a
/// firing ceiling without also declaring a character one:
/// `(_ f A B * 3)`.
///
/// The two layers answer two different questions, which is why they are
/// not collapsed: the outer says whether this operand is a budget at all
/// (`None` leaves the whole declaration unrecorded, the same conservatism
/// applied to every shape this module does not recognize), and the inner
/// says whether that budget names a ceiling or declines to.
#[allow(clippy::option_option)]
fn parse_budget(expr: &Expr) -> Option<Option<usize>> {
    match expr {
        Expr::Symbol(word) if word == "*" => Some(None),
        Expr::Symbol(word) => word.parse::<usize>().ok().map(Some),
        _ => None,
    }
}

/// How a budget operand failed to be one, for a diagnostic that can say
/// which of the two it was rather than "malformed".
fn budget_problem(expr: &Expr, which: &str, name: &str) -> Option<String> {
    if parse_budget(expr).is_some() {
        return None;
    }
    let written = crate::syntax::format(expr);
    // A number too large for the machine is a different mistake from a
    // word that was never a number, and telling them apart is the whole
    // reason this is not one message.
    let overflowed = matches!(expr, Expr::Symbol(word)
        if word.chars().all(|c| c.is_ascii_digit()) && !word.is_empty());
    Some(if overflowed {
        format!(
            "declaration budget out of range in `{name}`: the {which} ceiling \
             `{written}` does not fit in this machine's counter — hint: a ceiling \
             is a `usize`; write a smaller number, or `*` for no ceiling at all \
             (docs/CATEGORY.md)"
        )
    } else {
        format!(
            "malformed declaration budget in `{name}`: the {which} ceiling is \
             `{written}`, which is not a number — hint: write a whole number, or \
             `*` to declare no ceiling on that channel (docs/CATEGORY.md)"
        )
    })
}

/// Collect every `(_ f DOMAIN CODOMAIN [MAX [FIRES]])` declaration
/// reachable in `program`, keyed by `f`. A name declared twice keeps its
/// last declaration, the same shadowing rule `~` already follows.
///
/// **Fail closed.** Every syntactically present `_` leaves either a
/// signature in `out` or a message in `problems`; none is dropped. The
/// distinction matters more here than almost anywhere else in the module:
/// a declaration is the only thing that can *refuse* a program, so a
/// declaration silently discarded is a contract that looks enforced and
/// is not. Before this, `(_ f A B notanumber)` and a ceiling too large to
/// fit a `usize` both vanished, and the program ran unbudgeted.
#[allow(clippy::match_same_arms)]
/// What reading the declarations produced, besides the declarations.
#[derive(Default)]
struct Reading {
    /// One message per `_` that could not be read as anything.
    problems: Vec<String>,
    /// The name the author gave each declared variable, so a diagnostic
    /// about `(? Answer)` can say `Answer` instead of the `?a` the
    /// solver happens to number it. A variable's whole purpose is to be
    /// referred to; renaming it in the one place the author reads is a
    /// small betrayal of that.
    var_names: BTreeMap<u32, String>,
}

#[allow(clippy::too_many_lines)] // All declaration shapes share the same validation.
fn collect_signatures(
    program: &Expr,
    next_var: &mut u32,
    aliases: &Aliases,
    out: &mut BTreeMap<String, Signature>,
    reading: &mut Reading,
) {
    if let Expr::Call { name, args } = program {
        if name == "_" {
            let written = crate::syntax::format(program);
            let (target, domain_expr, codomain_expr, max_chars, max_fires) = match args.as_slice() {
                // Two operands is a type alias, not a morphism — handled
                // by `collect_aliases`, and deliberately not a signature.
                [Expr::Symbol(alias), body] => {
                    let object = parse_object(
                        body,
                        &mut BTreeMap::new(),
                        next_var,
                        aliases,
                        &mut BTreeSet::new(),
                    );
                    if object.is_none() || matches!(alias.as_str(), "0" | "1") {
                        reading.problems.push(format!(
                            "malformed type alias `{alias}`: `{}` is not a finite type \
                             within the expansion limits, or the name is reserved — \
                             hint: use named objects, `0`, `1`, `(? A)`, `(-> A B)`, \
                             `([Tag] A B)`, `(* Tag A)`, or `(.. (* Tag A) ...)` \
                             with distinct variant tags (docs/CATEGORY.md)",
                            crate::syntax::format(body)
                        ));
                    }
                    return;
                }
                [Expr::Symbol(target), domain, codomain] => (target, domain, codomain, None, None),
                [Expr::Symbol(target), domain, codomain, chars] => {
                    let Some(max_chars) = parse_budget(chars) else {
                        reading
                            .problems
                            .extend(budget_problem(chars, "character", target));
                        return;
                    };
                    (target, domain, codomain, max_chars, None)
                }
                [Expr::Symbol(target), domain, codomain, chars, fires] => {
                    let (Some(max_chars), Some(max_fires)) =
                        (parse_budget(chars), parse_budget(fires))
                    else {
                        reading
                            .problems
                            .extend(budget_problem(chars, "character", target));
                        reading
                            .problems
                            .extend(budget_problem(fires, "firing", target));
                        return;
                    };
                    // A firing ceiling wider than `u32` is not "no
                    // ceiling": silently dropping it is the fail-open bug
                    // this function exists to close, so it is refused.
                    let fires_fit = max_fires.map(|f| u32::try_from(f).ok());
                    if matches!(fires_fit, Some(None)) {
                        reading.problems.push(format!(
                            "declaration budget out of range in `{target}`: the firing \
                             ceiling `{}` is larger than a firing counter can hold — \
                             hint: a firing ceiling is a `u32`; write a smaller number, \
                             or `*` to declare no firing ceiling (docs/CATEGORY.md)",
                            crate::syntax::format(fires)
                        ));
                        return;
                    }
                    (target, domain, codomain, max_chars, fires_fit.flatten())
                }
                // A target that is not a bare name cannot be defined by
                // `~` either, so nothing could ever satisfy it.
                [other, ..] if !matches!(other, Expr::Symbol(_)) => {
                    reading.problems.push(format!(
                        "malformed declaration `{written}`: the name being declared is \
                         `{}`, which is not a bare name — hint: `_` declares a macro by \
                         name, as in `(_ f A B)`; only a name `~` could also define is \
                         declarable (docs/CATEGORY.md)",
                        crate::syntax::format(other)
                    ));
                    return;
                }
                operands => {
                    reading.problems.push(format!(
                        "malformed declaration `{written}`: `_` takes two operands for a \
                         type alias or three to five for a morphism, but this one has \
                         {} — hint: `(_ Name TYPE)` names a type; `(_ f A B)` declares a \
                         morphism, optionally followed by a character ceiling and a \
                         firing ceiling (docs/CATEGORY.md)",
                        operands.len()
                    ));
                    return;
                }
            };
            let mut var_scope = BTreeMap::new();
            let mut expanding = BTreeSet::new();
            let domain = parse_object(
                domain_expr,
                &mut var_scope,
                next_var,
                aliases,
                &mut expanding,
            );
            let codomain = parse_object(
                codomain_expr,
                &mut var_scope,
                next_var,
                aliases,
                &mut expanding,
            );
            for (side, parsed, source) in [
                ("domain", &domain, domain_expr),
                ("codomain", &codomain, codomain_expr),
            ] {
                if parsed.is_none() {
                    reading.problems.push(format!(
                        "malformed type in `{target}`'s declaration: the {side} `{}` is \
                         not a type — hint: a type is a bare name, `(-> A B)`, \
                         `([Tag] A …)`, `(* Tag A)`, `(.. (* Tag A) …)`, or \
                         `(? Name)` (docs/CATEGORY.md)",
                        crate::syntax::format(source)
                    ));
                }
            }
            for (written, id) in var_scope {
                reading.var_names.entry(id).or_insert(written);
            }
            if let (Some(domain), Some(codomain)) = (domain, codomain) {
                out.insert(
                    target.clone(),
                    Signature {
                        domain,
                        codomain,
                        max_chars,
                        max_fires,
                    },
                );
            }
            return;
        }
    }
    for child in children(program) {
        collect_signatures(child, next_var, aliases, out, reading);
    }
}

/// The declared signatures in `program`, for a host enforcing
/// [`Signature::max_chars`] at run time rather than merely reading the
/// diagnostics [`typecheck`] reports.
///
/// A pure read of `program` — no model calls, and an empty map for a
/// program with no `_` declarations at all.
#[must_use]
pub fn signatures(program: &Expr) -> BTreeMap<String, Signature> {
    let mut out = BTreeMap::new();
    let mut next_var = 0u32;
    let mut aliases = Aliases::new();
    collect_aliases(program, &mut aliases);
    // A host reading declarations wants the ones that parsed; what did
    // not is `solve`'s to report, and reporting it twice would put a
    // parse problem in front of a caller that asked only for signatures.
    let mut discarded = Reading::default();
    collect_signatures(program, &mut next_var, &aliases, &mut out, &mut discarded);
    out
}

// ── unification ─────────────────────────────────────────────────────────

type Subst = BTreeMap<u32, Object>;

/// Follow `obj` through `subst` as far as it currently resolves.
fn resolve(subst: &Subst, obj: &Object) -> Object {
    match obj {
        Object::Var(id) => match subst.get(id) {
            Some(bound) => resolve(subst, bound),
            None => obj.clone(),
        },
        Object::Unit | Object::Named(_) | Object::Rigid(_) | Object::Error => obj.clone(),
        Object::Arrow(domain, codomain) => Object::Arrow(
            Box::new(resolve(subst, domain)),
            Box::new(resolve(subst, codomain)),
        ),
        Object::Product(tag, factors) => Object::Product(
            tag.clone(),
            factors.iter().map(|f| resolve(subst, f)).collect(),
        ),
        Object::Tagged(tag, inner) => Object::Tagged(tag.clone(), Box::new(resolve(subst, inner))),
        Object::Coproduct(variants) => Object::Coproduct(
            variants
                .iter()
                .map(|(tag, payload)| (tag.clone(), resolve(subst, payload)))
                .collect(),
        ),
    }
}

/// Whether variable `id` occurs inside `obj` — refused as a binding
/// target, since `?a = ?a → X` would build an infinite object.
fn occurs(id: u32, obj: &Object, subst: &Subst) -> bool {
    match resolve(subst, obj) {
        Object::Var(other) => other == id,
        Object::Unit | Object::Named(_) | Object::Rigid(_) | Object::Error => false,
        Object::Arrow(domain, codomain) => {
            occurs(id, &domain, subst) || occurs(id, &codomain, subst)
        }
        Object::Product(_, factors) => factors.iter().any(|f| occurs(id, f, subst)),
        Object::Tagged(_, inner) => occurs(id, &inner, subst),
        Object::Coproduct(variants) => variants.iter().any(|(_, p)| occurs(id, p, subst)),
    }
}

/// Unify `a` and `b`, extending `subst` with whatever made it succeed.
/// [`Object::Error`] unifies with everything — the cascade stopper.
fn unify(subst: &mut Subst, a: &Object, b: &Object) -> bool {
    // Transactional. A structural unification that fails HALFWAY —
    // `Tag<A, B>` against `Tag<A, C>` solves the first factor before
    // discovering the second cannot be solved — used to leave the first
    // factor's binding behind in the substitution. Every later check then
    // read a substitution shaped by a unification that was reported as
    // failed, which is how one honest mismatch becomes a page of
    // consequential ones that name types the author never wrote.
    //
    // The trail works because a binding is only ever inserted for a
    // variable `resolve` just found unbound: no insert overwrites an
    // existing one, so undoing means removing exactly the ids recorded.
    let mut trail = Vec::new();
    if unify_trail(subst, a, b, &mut trail) {
        return true;
    }
    for id in trail {
        subst.remove(&id);
    }
    false
}

fn unify_trail(subst: &mut Subst, a: &Object, b: &Object, trail: &mut Vec<u32>) -> bool {
    let a = resolve(subst, a);
    let b = resolve(subst, b);
    match (&a, &b) {
        (Object::Error, _) | (_, Object::Error) | (Object::Unit, Object::Unit) => true,
        (Object::Var(i), Object::Var(j)) if i == j => true,
        (Object::Var(i), _) => {
            if occurs(*i, &b, subst) {
                return false;
            }
            subst.insert(*i, b);
            trail.push(*i);
            true
        }
        (_, Object::Var(j)) => {
            if occurs(*j, &a, subst) {
                return false;
            }
            subst.insert(*j, a);
            trail.push(*j);
            true
        }
        // A rigid unifies with itself and with nothing else. This single
        // line is what makes a declared universal a promise rather than a
        // suggestion: the body cannot discharge `∀A. A → A` by deciding
        // that A is `Number`, because there is no binding to make.
        (Object::Rigid(i), Object::Rigid(j)) => i == j,
        (Object::Named(x), Object::Named(y)) => x == y,
        (Object::Arrow(a1, b1), Object::Arrow(a2, b2)) => {
            unify_trail(subst, a1, a2, trail) && unify_trail(subst, b1, b2, trail)
        }
        (Object::Product(t1, f1), Object::Product(t2, f2)) => {
            t1 == t2
                && f1.len() == f2.len()
                && f1
                    .iter()
                    .zip(f2)
                    .all(|(x, y)| unify_trail(subst, x, y, trail))
        }
        (Object::Tagged(t1, i1), Object::Tagged(t2, i2)) => {
            t1 == t2 && unify_trail(subst, i1, i2, trail)
        }
        (Object::Coproduct(v1), Object::Coproduct(v2)) => {
            v1.len() == v2.len()
                && v1
                    .iter()
                    .zip(v2)
                    .all(|((t1, o1), (t2, o2))| t1 == t2 && unify_trail(subst, o1, o2, trail))
        }
        _ => false,
    }
}

/// Whether `obj` mentions the leaf name `name` anywhere — used only to
/// report a self-referential alias, which `parse_object` leaves as a bare
/// leaf rather than expanding forever.
fn mentions(obj: &Object, name: &str) -> bool {
    match obj {
        Object::Named(n) => n == name,
        Object::Unit | Object::Var(_) | Object::Rigid(_) | Object::Error => false,
        Object::Arrow(d, c) => mentions(d, name) || mentions(c, name),
        Object::Product(_, factors) => factors.iter().any(|f| mentions(f, name)),
        Object::Tagged(_, inner) => mentions(inner, name),
        Object::Coproduct(variants) => variants.iter().any(|(_, p)| mentions(p, name)),
    }
}

fn free_vars(obj: &Object, out: &mut BTreeSet<u32>) {
    match obj {
        Object::Var(id) => {
            out.insert(*id);
        }
        // A rigid is already bound — by the declaration that introduced
        // it. Generalizing over it again would re-quantify a variable
        // that is being held fixed precisely so it cannot be chosen.
        Object::Unit | Object::Named(_) | Object::Rigid(_) | Object::Error => {}
        Object::Arrow(domain, codomain) => {
            free_vars(domain, out);
            free_vars(codomain, out);
        }
        Object::Product(_, factors) => factors.iter().for_each(|f| free_vars(f, out)),
        Object::Tagged(_, inner) => free_vars(inner, out),
        Object::Coproduct(variants) => variants.iter().for_each(|(_, p)| free_vars(p, out)),
    }
}

fn substitute_vars(obj: &Object, mapping: &BTreeMap<u32, Object>) -> Object {
    match obj {
        Object::Var(id) => mapping.get(id).cloned().unwrap_or_else(|| obj.clone()),
        // Instantiation replaces the variables a scheme QUANTIFIES, and a
        // rigid is bound elsewhere — by the definition being checked, not
        // by the scheme being instantiated.
        Object::Unit | Object::Named(_) | Object::Rigid(_) | Object::Error => obj.clone(),
        Object::Arrow(domain, codomain) => Object::Arrow(
            Box::new(substitute_vars(domain, mapping)),
            Box::new(substitute_vars(codomain, mapping)),
        ),
        Object::Product(tag, factors) => Object::Product(
            tag.clone(),
            factors
                .iter()
                .map(|f| substitute_vars(f, mapping))
                .collect(),
        ),
        Object::Tagged(tag, inner) => {
            Object::Tagged(tag.clone(), Box::new(substitute_vars(inner, mapping)))
        }
        Object::Coproduct(variants) => Object::Coproduct(
            variants
                .iter()
                .map(|(tag, p)| (tag.clone(), substitute_vars(p, mapping)))
                .collect(),
        ),
    }
}

// ── the checking context ────────────────────────────────────────────────

struct Ctx {
    /// The same transparent aliases are visible to the pure core.
    aliases: Aliases,
    /// Declared and inferred alike — one uniform namespace.
    schemes: BTreeMap<String, Scheme>,
    /// Declared budgets, kept beside the schemes since they are not part
    /// of an object's shape.
    declared: BTreeMap<String, Signature>,
    /// Every macro's own provable cost floor, once solved.
    costs: BTreeMap<String, Cost>,
    /// The macro body currently being checked, so a self-reference costs
    /// nothing rather than recursing forever.
    solving: BTreeSet<String>,
    /// How many parameters each macro takes. A macro has TWO input
    /// channels — its arguments, and whatever `->` routes into it — and
    /// which one a declared domain describes depends on this count. See
    /// `routed_domain`.
    arity: BTreeMap<String, usize>,
    /// Macros whose last parameter is written `,rest`, and therefore
    /// GATHER. The evaluator treats gathering as itself the request to
    /// spread — a list handed to such a macro arrives as its contents —
    /// so neither the argument count nor the argument positions are
    /// knowable here. Recorded so the checker can decline to check what
    /// it cannot see, rather than checking the list as if it were one
    /// argument.
    gathers: BTreeSet<String>,
    /// Every macro's parameters and body, so a call can be priced by
    /// EXPANDING it rather than by guessing what its arguments cost.
    ///
    /// Guessing cannot be made right. Rebis substitutes rather than
    /// evaluates, so an argument's price depends entirely on where its
    /// parameter sits in the body: unmentioned, it never runs at all;
    /// inside a `$`, it is interpolated as text and still never fires;
    /// inside a `%` branch, it fires only if that branch is chosen. Every
    /// one of those is a different number, and none of them is "what the
    /// argument costs on its own". Expanding asks the question the
    /// evaluator will actually answer.
    bodies: BTreeMap<String, (Vec<String>, Expr)>,
    /// This body's parameters, bound to fresh variables.
    locals: BTreeMap<String, Object>,
    /// Names bound by `=`, to the object their value produced.
    ///
    /// Kept apart from `locals` deliberately. A macro parameter is
    /// *syntax*, substituted afresh at every call site, so a conflict
    /// between two of its uses is not the author's mistake and is
    /// deliberately not reported. A `=` binding is the opposite: one
    /// expression runs once and its answer is named, so the name has
    /// exactly one type and a use that disagrees with it IS a mistake.
    /// Putting them in one map would extend the parameter's silence to
    /// bindings, and the whole value of typing `=` is that it does not
    /// stay silent.
    values: BTreeMap<String, Object>,
    /// Explicit parameter contracts must hold at every use in their body.
    checking_declared: bool,
    subst: Subst,
    next_var: u32,
    diagnostics: Vec<CategoryDiagnostic>,
    /// Expansion back to the alias that named it, so a diagnostic can say
    /// `CodedCase` where a caller wrote `CodedCase`, instead of unfolding
    /// four levels of a type the caller deliberately gave a name to. A
    /// list rather than a map: a program has a handful of aliases, and
    /// scanning them is cheaper than making `Object` orderable for it.
    alias_names: Vec<(Object, String)>,
    /// The author's own name for each declared variable — see
    /// [`Reading::var_names`].
    var_names: BTreeMap<u32, String>,
}

impl Ctx {
    fn fresh(&mut self) -> Object {
        let id = self.next_var;
        self.next_var += 1;
        Object::Var(id)
    }

    /// Render an object for a diagnostic: resolved as far as it is known,
    /// then folded back through any alias that names it — at every depth,
    /// so a nested alias reads by its name too.
    fn show(&self, obj: &Object) -> String {
        self.render(&resolve(&self.subst, obj))
    }

    fn render(&self, obj: &Object) -> String {
        if let Some((_, name)) = self.alias_names.iter().find(|(shape, _)| shape == obj) {
            return name.clone();
        }
        match obj {
            Object::Arrow(domain, codomain) => {
                let left = self.render(domain);
                let right = self.render(codomain);
                if matches!(domain.as_ref(), Object::Arrow(..)) {
                    format!("({left}) → {right}")
                } else {
                    format!("{left} → {right}")
                }
            }
            Object::Product(tag, factors) => {
                let inner: Vec<String> = factors.iter().map(|f| self.render(f)).collect();
                format!("{tag}⟨{}⟩", inner.join(", "))
            }
            Object::Tagged(tag, inner) => {
                let rendered = self.render(inner);
                if matches!(inner.as_ref(), Object::Arrow(..) | Object::Tagged(..)) {
                    format!("{tag} ({rendered})")
                } else {
                    format!("{tag} {rendered}")
                }
            }
            Object::Coproduct(variants) => variants
                .iter()
                .map(|(tag, payload)| {
                    let rendered = self.render(payload);
                    if matches!(payload, Object::Arrow(..) | Object::Tagged(..)) {
                        format!("{tag} ({rendered})")
                    } else {
                        format!("{tag} {rendered}")
                    }
                })
                .collect::<Vec<_>>()
                .join(" + "),
            // A variable the author named reads by that name. `!` still
            // marks it rigid, because "expected `A`, found `Number`"
            // otherwise looks like two ordinary objects that happen to
            // differ, rather than a promise about every object at all.
            Object::Var(id) | Object::Rigid(id) => match self.var_names.get(id) {
                Some(written) if matches!(obj, Object::Rigid(_)) => format!("!{written}"),
                Some(written) => format!("?{written}"),
                None => obj.to_string(),
            },
            other => other.to_string(),
        }
    }

    /// Report one mismatch and yield [`Object::Error`], so every site
    /// downstream of this root cause stays silent.
    fn fail(&mut self, message: String) -> Object {
        self.diagnostics.push(CategoryDiagnostic::new(message));
        Object::Error
    }
}

/// Fresh-instantiate a scheme: every quantified variable is replaced by a
/// brand-new one, shared between domain and codomain exactly where the
/// scheme shared it. This is the actual mechanism of let-polymorphism, and
/// it runs on *every* lookup, so two call sites never interfere.
fn instantiate(ctx: &mut Ctx, scheme: &Scheme) -> (Object, Object) {
    let mapping: BTreeMap<u32, Object> = scheme
        .quantified
        .iter()
        .map(|id| (*id, ctx.fresh()))
        .collect();
    (
        substitute_vars(&scheme.domain, &mapping),
        substitute_vars(&scheme.codomain, &mapping),
    )
}

/// Look up `name`'s type — the one place every other function reads a
/// macro's type from.
fn lookup(ctx: &mut Ctx, name: &str) -> Option<(Object, Object)> {
    let scheme = ctx.schemes.get(name).cloned()?;
    Some(instantiate(ctx, &scheme))
}

fn is_identity(expr: &Expr) -> bool {
    matches!(expr, Expr::Identity)
        || matches!(expr, Expr::Call { name, args } if name == "." && args.is_empty())
}

/// What a call to `name` consumes *through an arrow*, as opposed to
/// through its arguments.
///
/// Rebis feeds a macro two ways, and they are not the same channel. `(f a
/// b)` substitutes arguments into the body; `(-> p (f))` routes `p`'s
/// answer in as the call's input. One declared domain cannot always
/// describe both.
///
/// Which channel a domain describes is decided by its SHAPE, so a caller
/// chooses:
///
/// - A **plain** domain describes what the macro consumes, by whichever
///   channel it uses. `(_ classify Incident Severity)` reads the ordinary
///   way, and every `->` boundary check in this module rests on it.
/// - A domain that is a **product of exactly the macro's own arity**
///   describes the PARAMETER LIST instead (§"Typing a macro's
///   parameters"). Then the arguments are checked positionally and the
///   routed input is left free, because a macro that names its own
///   subject through a parameter does not also constrain what an arrow
///   may hand it.
///
/// The second reading matters at arity one as much as at arity three. An
/// effort rung `(~ l-considered (work) '(: high ,work))` answers whatever
/// `work` answers and ignores what is routed in, which `(_ l-considered
/// ([Rung] (? A)) (? A))` says exactly and `(_ l-considered (? A)
/// (? A))` gets wrong — the latter claims the routed input is the
/// answer, and refuses `(-> shape (l-considered ...))` for producing
/// something other than a shape.
///
/// Checking an arrow against a parameter product would demand that a
/// caller route in the whole tuple, which is never what such a macro
/// means, so the routed domain is a fresh variable there.
fn routed_domain(ctx: &mut Ctx, name: &str, declared: &Object) -> Object {
    let Some(&arity) = ctx.arity.get(name) else {
        return declared.clone();
    };
    // Nothing to name a parameter with, so the domain can only be what an
    // arrow routes in.
    if arity == 0 {
        return declared.clone();
    }
    // An INFERRED domain was solved from how the parameter is used, so it
    // describes the parameter — the solver had nothing else to solve it
    // from. Only a domain a caller wrote by hand, plainly, is a statement
    // about what an arrow may deliver.
    if !ctx.declared.contains_key(name) {
        return ctx.fresh();
    }
    match resolve(&ctx.subst, declared) {
        Object::Product(_, factors) if factors.len() == arity => ctx.fresh(),
        _ => declared.clone(),
    }
}

fn mediator_name(mediator: &Expr) -> Option<&str> {
    match mediator {
        Expr::Symbol(name) => Some(name),
        Expr::Call { name, .. } if !is_identity(mediator) => Some(name),
        _ => None,
    }
}

/// Whether `expr` is a declaration — inert, and never itself a stage.
fn is_declaration(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { name, .. } if name == "_")
}

/// Whether `expr` is a bare reference to one of this body's own
/// parameters, seen through any quoting.
///
/// A parameter is *syntax substituted at each call site*, not a value with
/// one type of its own — `'(-> (f ,x) (g ,x))` splices the same argument
/// into two stages that legitimately consume different objects, and the
/// real check there is the composition between `f` and `g`, not what each
/// was handed. Binding a parameter's type from whichever call happened to
/// come first in the body would invent a constraint the language does not
/// have. `,x` is still `x` for this purpose, which is why the quoting is
/// peeled first.
/// Whether `expr` is a **spread** argument: `,name` where `name` is not
/// one of this body's parameters.
///
/// The distinction is the evaluator's own. Inside a macro body a written
/// `,x` on a parameter is consumed by substitution and never reaches the
/// call as a comma; a `,x` on anything else — a name bound by `=`, most
/// often — survives, and `apply` then takes that list apart into
/// arguments. So the same syntax means two different things depending on
/// what the name is, and only the second supplies an unknown number of
/// arguments.
///
/// A spread is checked neither positionally nor for arity, because
/// neither is knowable: one argument here may become five. Saying nothing
/// is the honest answer, and is what a floor-shaped checker owes.
fn is_spread_argument(expr: &Expr, ctx: &Ctx) -> bool {
    matches!(expr, Expr::Unquote(inner)
        if matches!(inner.as_ref(), Expr::Symbol(name) if !ctx.locals.contains_key(name)))
}

fn is_bare_parameter(expr: &Expr, ctx: &Ctx) -> bool {
    match expr {
        Expr::Quote(inner) | Expr::Unquote(inner) => is_bare_parameter(inner, ctx),
        Expr::Symbol(name) => ctx.locals.contains_key(name) && !ctx.values.contains_key(name),
        _ => false,
    }
}

// ── cost inference: the enrichment, computed ────────────────────────────

/// The provable floor on what `expr` spends in model calls.
///
/// Sound by construction: every form the checker cannot see through
/// contributes [`Cost::FREE`], so this never invents a cost that might not
/// be paid. See the module docs' table for why each case is what it is.
/// How many macro expansions deep a cost computation will go before it
/// stops and charges nothing.
///
/// Recursion is handled by the cycle check, not by this — a floor must
/// not depend on a constant chosen here. This only bounds the work a
/// deeply nested but finite chain of distinct macros can ask for, and
/// stopping early under-counts, which is the safe direction.
const EXPANSION_DEPTH: u32 = 12;

fn cost_of(expr: &Expr, ctx: &Ctx) -> Cost {
    cost_at(expr, ctx, Cost::UNWEIGHTED, 0, &BTreeSet::new())
}

/// [`cost_of`], carrying the deliberation weight of the enclosing effort
/// rung so each prompt is charged what its own rung asks for.
///
/// Several arms answer [`Cost::FREE`] and are still written separately:
/// each states WHY that particular form is free, and the reasons are not
/// the same reason. Collapsing them would delete the argument and leave a
/// list of names.
// One arm per form, like every exhaustive walk here: the length tracks the
// language.
#[allow(clippy::match_same_arms, clippy::too_many_lines)]
fn cost_at(expr: &Expr, ctx: &Ctx, weight: u32, depth: u32, expanding: &BTreeSet<String>) -> Cost {
    if kernel::is_categorical(expr) {
        return Cost::FREE;
    }
    match expr {
        // One prompt is one model call — the whole reason cost exists.
        Expr::Prompt(_) => Cost::one(weight),
        // `run_identity` fires nothing: the identity of the cost monoid.
        Expr::Identity => Cost::FREE,
        // A reference to a macro, not a call to one. Nothing runs.
        Expr::Symbol(_)
        | Expr::Source
        | Expr::Ask
        | Expr::Import { .. }
        | Expr::Numeric(_)
        | Expr::Load(_) => Cost::FREE,
        // Quoted syntax is inert until it is expanded and run somewhere
        // else; charging it here would double-count the site that does.
        // A quasiquote only fills holes, which is not work either.
        Expr::Quote(_) | Expr::Quasi(_) => Cost::FREE,
        // `?#` reads an answer's items by `$`'s interpolation rules and
        // fires nothing, like every other reading form.
        Expr::Items(_) => Cost::FREE,
        // A rescue's repair runs only when its attempt answered nothing,
        // which is not knowable here: the attempt is the floor.
        Expr::Rescue { body, .. } => cost_at(body, ctx, weight, depth, expanding),
        // `?` recalls from the record and `+` only prefixes context —
        // neither fires on its own (`docs/SPEC.md`).
        Expr::Flashback(_) | Expr::ContextSearch(_) | Expr::ContextSelect(_) => Cost::FREE,
        Expr::Context { body, .. } => cost_at(body, ctx, weight, depth, expanding),
        // `$` INTERPOLATES its operands into one string — "pure text
        // construction, nothing inside it fires" (`run_node`'s own words)
        // — and that one assembled string then fires once, exactly as a
        // written literal would. Summing the operands over-counts, which
        // a floor may never do: a caller would be refused a budget for
        // calls the program never makes.
        //
        // One further case keeps this sound rather than merely closer.
        // When EVERY operand is a list, `$` is the list monoid instead and
        // fires nothing at all — a list literal is written `'(…)`, a quote,
        // so that is the shape to look for. Any other `$` assembles text and
        // fires once, whatever its operands were: `($ (.) (.))` still sends
        // one prompt, and pricing it at nothing was an under-count found by
        // differencing this checker against a second implementation.
        Expr::Concat(items) => {
            // A bound name may hold a list, too. Only a definitely non-list
            // operand proves that this is text construction and fires.
            if !items.is_empty()
                && items
                    .iter()
                    .all(|item| matches!(item, Expr::Quote(_) | Expr::Symbol(_)))
            {
                Cost::FREE
            } else {
                Cost::one(weight)
            }
        }
        // `><` interpolates its operands to one prompt exactly as `$`
        // does and fires that once. What the generated program then costs
        // is unknowable here — it does not exist yet — so it contributes
        // nothing, which is the floor's own discipline.
        Expr::Meta(_) => Cost::one(weight),
        // `*`'s topic interpolates by `$`'s rules and never fires
        // (`run_node` calls `interpolate` on it); only the body runs.
        Expr::Supersede { body, .. } => cost_at(body, ctx, weight, depth, expanding),
        // Only the body is counted. Whether an invariant's own check
        // fires is not something this module should assume, and
        // under-counting is sound where over-counting is not.
        Expr::Invariant { body, .. } => cost_at(body, ctx, weight, depth, expanding),
        // Composition: both stages run, so both are paid for — unless the
        // stage that runs first may close its boundary, in which case the
        // second may never run and a floor must not charge for it.
        Expr::Forward(a, b) | Expr::Backflow(b, a) => {
            let first = cost_at(a, ctx, weight, depth, expanding);
            if may_close(a, ctx, &mut BTreeSet::new()) {
                first
            } else {
                first.then(cost_at(b, ctx, weight, depth, expanding))
            }
        }
        // A product runs EVERY branch — `run_square`'s proven isolation
        // means all of them, independently — so their costs sum.
        Expr::Square { mediator, branches } => {
            // A mediator written as a bare NAME runs, unlike a bare name
            // anywhere else — everywhere else a symbol is a reference to
            // a macro and nothing happens, which is why `Expr::Symbol`
            // costs nothing. In this one position it is the macro that
            // converges the branches, so its own floor is payable and was
            // being left out of every square in the library.
            let mediation = match mediator.as_ref() {
                Expr::Symbol(name) if !ctx.solving.contains(name) && !expanding.contains(name) => {
                    ctx.costs.get(name).copied().unwrap_or(Cost::FREE)
                }
                other => cost_at(other, ctx, weight, depth, expanding),
            };
            // A branch that may close ends the square before the mediator —
            // and, run sequentially, before the branches after it.
            let mut total = Cost::FREE;
            for branch in branches {
                total = total.then(cost_at(branch, ctx, weight, depth, expanding));
                if may_close(branch, ctx, &mut BTreeSet::new()) {
                    return total;
                }
            }
            total.then(mediation)
        }
        // A coproduct runs EXACTLY ONE branch, lazily: the floor is
        // whichever branch spends least, plus the condition that chooses.
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => {
            let deciding = cost_at(condition, ctx, weight, depth, expanding);
            if may_close(condition, ctx, &mut BTreeSet::new()) {
                return deciding;
            }
            deciding.then(
                cost_at(when_yes, ctx, weight, depth, expanding)
                    .choose(cost_at(when_no, ctx, weight, depth, expanding)),
            )
        }
        // A call costs whatever the callee's own body provably costs. A
        // self- or mutually-recursive reference contributes nothing, which
        // keeps the floor sound (a floor may under-count; it may never
        // over-count) and keeps this terminating.
        Expr::Call { name, args } => {
            if is_identity(expr) || is_declaration(expr) {
                return Cost::FREE;
            }
            // Priced by EXPANDING the call, which is what the evaluator
            // will do with it. Everything else is a guess about where the
            // arguments end up, and where they end up is the whole
            // question: `(~ ignore (x) "fixed")` never runs its argument,
            // and `(~ use (x) ($ "wrap" x))` interpolates it into one
            // prompt so it does not fire either. Charging an argument for
            // what it would cost standing alone made the floor larger
            // than the program's largest possible spend, and a budget is
            // refused against that floor — so a refusal could be a false
            // alarm, which is the one thing this enrichment promises
            // cannot happen.
            //
            // `depth` is what makes this terminate. A recursive macro
            // expands forever otherwise, and beyond the limit the call
            // contributes nothing — an under-count, which is the safe
            // direction and the same discipline every other unseeable
            // construct here follows.
            // A macro already being expanded on this path, or being
            // solved right now, is RECURSION. Expanding it further would
            // make the floor a function of how deep this checker happens
            // to go, and a floor has to be a property of the program: a
            // limit of 12 would report a self-calling macro at 13. So the
            // cycle contributes nothing and the recursion is left
            // unpriced, which under-counts and stays sound.
            let recursive = ctx.solving.contains(name) || expanding.contains(name);
            if !recursive && depth < EXPANSION_DEPTH && !ctx.gathers.contains(name) {
                if let Some((params, body)) = ctx.bodies.get(name) {
                    if params.len() == args.len() {
                        let bindings: BTreeMap<String, Expr> =
                            params.iter().cloned().zip(args.iter().cloned()).collect();
                        let expanded =
                            crate::agents::normalize(crate::agents::substitute(body, &bindings));
                        let mut inside = expanding.clone();
                        inside.insert(name.clone());
                        return cost_at(&expanded, ctx, weight, depth + 1, &inside);
                    }
                }
            }
            // No body to expand — a host builtin, a gathering macro whose
            // spread this module does not model, or an arity that will
            // not bind. The callee's own solved floor stands, and the
            // arguments contribute nothing: without the body there is
            // nothing to say whether they run, and silence under-counts.
            if ctx.solving.contains(name) {
                Cost::FREE
            } else {
                ctx.costs.get(name).copied().unwrap_or(Cost::FREE)
            }
        }
        // A definition does not run where it is written.
        Expr::Function { .. } => Cost::FREE,
        // Everything else passes its cost through from what it wraps.
        // An effort rung re-weights every model call inside it: this is
        // the one form that changes what a call costs rather than whether
        // it happens. A rung named at run time (`,name`) is unknown here,
        // so it charges the cheapest rung, keeping the floor sound.
        Expr::Effort { level, body } => {
            let inner = match level {
                crate::syntax::EffortSelector::Said(rung) => Cost::rung(*rung),
                crate::syntax::EffortSelector::Named(_) => Cost::UNWEIGHTED,
            };
            cost_at(body, ctx, inner, depth, expanding)
        }
        // Everything else runs its children in order. A child that may
        // close its boundary may be the last thing that runs, so nothing
        // after it is charged: a floor may under-count, never over-count.
        _ => {
            let mut total = Cost::FREE;
            for child in children(expr) {
                total = total.then(cost_at(child, ctx, weight, depth, expanding));
                if may_close(child, ctx, &mut BTreeSet::new()) {
                    break;
                }
            }
            total
        }
    }
}

/// Could running `expr` close the boundary it sits in with `</>`?
///
/// An over-approximation, because it only ever REMOVES cost from a floor:
/// saying yes when the answer is no under-counts, which is sound. So a
/// `><` answers yes — what it writes may close — and a call answers yes
/// when its arguments or its body might. An imaginary space answers no: it
/// catches every close inside it, so its own continuation always runs.
/// Quoted syntax and definitions answer no, because they do not run here.
fn may_close(expr: &Expr, ctx: &Ctx, seen: &mut BTreeSet<String>) -> bool {
    match expr {
        Expr::Close(_) | Expr::Meta(_) => true,
        Expr::Imaginary(_) | Expr::Quote(_) | Expr::Quasi(_) | Expr::Function { .. } => false,
        Expr::Call { name, args } => {
            if args.iter().any(|arg| may_close(arg, ctx, seen)) {
                return true;
            }
            // The one operator name a flat operand list can build a close
            // from, written as a value.
            if name == "</>"
                || (name == "operate"
                    && matches!(args.first(), Some(Expr::Prompt(op)) if op == "</>"))
            {
                return true;
            }
            if !seen.insert(name.clone()) {
                return false;
            }
            ctx.bodies
                .get(name)
                .is_some_and(|(_, body)| may_close(body, ctx, seen))
        }
        other => children(other)
            .into_iter()
            .any(|child| may_close(child, ctx, seen)),
    }
}

// ── the typing judgment: total ──────────────────────────────────────────

/// Infer `expr`'s `(domain, codomain)`. **Total** — every expression gets a
/// type, and where one is not yet known the result is a fresh unification
/// variable rather than a silent "unchecked": an unknown composes by being
/// solved, not by being skipped.
#[allow(clippy::too_many_lines, clippy::match_same_arms)]
fn infer(expr: &Expr, ctx: &mut Ctx) -> (Object, Object) {
    if kernel::is_categorical(expr) {
        return match kernel::check_with_aliases(expr, &ctx.aliases) {
            Ok(object) => {
                let mut variables = BTreeSet::new();
                free_vars(&object, &mut variables);
                let mapping = variables.into_iter().map(|id| (id, ctx.fresh())).collect();
                (ctx.fresh(), substitute_vars(&object, &mapping))
            }
            Err(problem) => {
                let error = ctx.fail(problem.message);
                (error.clone(), error)
            }
        };
    }
    match expr {
        // `(.)` is genuinely polymorphic — one fresh variable on both
        // sides is exactly `∀a. a → a`, which is what `(-> a .) ≡ a` and
        // `(-> . a) ≡ a` mean at the type level.
        _ if is_identity(expr) => {
            let any = ctx.fresh();
            (any.clone(), any)
        }
        // A declaration is inert: it is not a stage in any composition.
        _ if is_declaration(expr) => {
            let any = ctx.fresh();
            (any.clone(), any)
        }
        Expr::Call { name, args } => {
            // A parameter may occupy the head without a comma, too. Resolve
            // that local morphism before looking in the global macro table.
            if ctx.values.contains_key(name) || ctx.locals.contains_key(name) {
                let mut items = vec![Expr::Symbol(name.clone())];
                items.extend(args.iter().cloned());
                if let Some(result) = applied(&items, ctx) {
                    return result;
                }
            }
            // A call's arguments are checked against what the callee
            // declared it consumes: one argument against the whole domain,
            // several against a product domain of matching arity — the
            // same positional reading `solve_macro` gives a parameter list,
            // from the caller's side.
            //
            // Explicit parameter contracts constrain every use. Undeclared
            // syntax parameters retain the gradual inference behavior, since
            // their expansion may depend on where the caller substitutes them.
            let arguments: Vec<((Object, Object), bool)> = args
                .iter()
                .map(|arg| {
                    let bare = is_bare_parameter(arg, ctx);
                    (infer(arg, ctx), !bare || ctx.checking_declared)
                })
                .collect();
            // A spread supplies an unknown number of arguments, and a
            // gathering callee asks for exactly that. Either one makes
            // both the count and the positions unknowable, so both checks
            // below stand down rather than guess.
            let spread = args.iter().any(|arg| is_spread_argument(arg, ctx));
            let gathers = ctx.gathers.contains(name);
            // Arity, mirroring `apply`'s own rule exactly: a gathering
            // macro's parameter count is a floor, any other's is an
            // equality. This is a runtime `ArityMismatch` the checker can
            // see coming, and every such failure it can prove it should
            // refuse before the program fires anything.
            if let Some(&parameters) = ctx.arity.get(name) {
                let required = if gathers { parameters - 1 } else { parameters };
                let wrong = if gathers {
                    args.len() < required
                } else {
                    args.len() != parameters
                };
                if wrong && !spread {
                    let expected = if gathers {
                        format!("at least {required}")
                    } else {
                        format!("exactly {parameters}")
                    };
                    let error = ctx.fail(format!(
                        "arity mismatch in call: `{name}` takes {expected} argument(s), \
                         but this call gives {} — hint: this call cannot run as \
                         written; the evaluator refuses it with the same count \
                         (docs/CATEGORY.md)",
                        args.len()
                    ));
                    return (error.clone(), error);
                }
            }
            let Some((domain, codomain)) = lookup(ctx, name) else {
                let d = ctx.fresh();
                let c = ctx.fresh();
                return (d, c);
            };
            // A parameter product is read factor-by-factor; a plain
            // domain describes what one argument supplies. The product
            // reading is tried first at every arity, so a one-factor
            // product — an effort rung, a wrapper that answers whatever
            // its working answers — is checked against its factor rather
            // than against the tuple that names it.
            let expected: Vec<Object> = if arguments.is_empty() || spread || gathers {
                Vec::new()
            } else {
                match resolve(&ctx.subst, &domain) {
                    Object::Product(_, factors) if factors.len() == arguments.len() => factors,
                    _ if arguments.len() == 1 => vec![domain.clone()],
                    _ => Vec::new(),
                }
            };
            let positional = expected.len() > 1;
            for (index, (expect, ((_, actual), report))) in
                expected.iter().zip(&arguments).enumerate()
            {
                let want = ctx.show(expect);
                let got = ctx.show(actual);
                if unify(&mut ctx.subst, expect, actual) || !report {
                    continue;
                }
                let where_ = if positional {
                    format!(" at position {} (counting from 1)", index + 1)
                } else {
                    String::new()
                };
                let error = ctx.fail(format!(
                    "type mismatch in call: `{name}` is declared to consume \
                     `{want}`{where_}, but this argument answers `{got}` — hint: a \
                     call's own arguments are checked against the callee's declared \
                     domain, the same way a `->` composition's boundary is \
                     (docs/CATEGORY.md)"
                ));
                return (error, codomain);
            }
            (routed_domain(ctx, name, &domain), codomain)
        }
        // `(<- b a) ≡ (-> a b)`, so `Backflow` checks identically with its
        // operands pre-swapped.
        Expr::Forward(a, b) | Expr::Backflow(b, a) => compose(a, b, ctx),
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => {
            infer(condition, ctx);
            branch_agreement(when_yes, when_no, ctx)
        }
        Expr::Square { mediator, branches } => check_square(mediator, branches, ctx),
        // A bare name: a parameter, or a reference to the *morphism
        // itself*, unapplied — `review` passed by name where a domain
        // declares `(-> Evidence X)` is exactly this case, and its type is
        // that arrow object, not `X`: `review` has not run.
        Expr::Symbol(name) => {
            // A `=` name stands for one answer, so it is that object on
            // both sides — the same reading a parameter gets, for the
            // same reason: nothing has run here, a name was mentioned.
            if let Some(bound) = ctx.values.get(name).cloned() {
                return (ctx.fresh(), bound);
            }
            if let Some(local) = ctx.locals.get(name).cloned() {
                return (local.clone(), local);
            }
            let Some((domain, codomain)) = lookup(ctx, name) else {
                let any = ctx.fresh();
                return (any.clone(), any);
            };
            let morphism = Object::Arrow(Box::new(domain), Box::new(codomain));
            (ctx.fresh(), morphism)
        }
        // Wrappers pass their body's type straight through: an effort
        // rung, a model binding, a context prefix, an invariant, a dream
        // — none of them change *what* the body answers, only how it runs.
        // Reading through them is what lets a declared macro whose real
        // work sits inside `(: low …)` still be checked against its own
        // promise.
        Expr::Effort { body, .. }
        | Expr::Model { body, .. }
        | Expr::Dream(body)
        | Expr::Thought(body)
        | Expr::Learn(body)
        | Expr::Unthought(body)
        | Expr::Quote(body)
        | Expr::Quasi(body)
        | Expr::Unquote(body) => infer(body, ctx),
        // `%?` answers either what its attempt answered or what its repair
        // did, so whatever composes after it is owed one object from both —
        // the coproduct's promise, with the failure as the case analysis.
        // The repair's domain is the failure it reads, not the attempt's.
        Expr::Rescue { body, fallback } => {
            let (domain, answered) = infer(body, ctx);
            let (_, repaired) = infer(fallback, ctx);
            let answered_shown = ctx.show(&answered);
            let repaired_shown = ctx.show(&repaired);
            if !unify(&mut ctx.subst, &answered, &repaired) {
                let error = ctx.fail(format!(
                    "type mismatch in `%?`: the attempt answers `{answered_shown}` but the \
                     repair answers `{repaired_shown}` — hint: a rescue answers with one or the \
                     other, so both must honor the same promise to whatever composes after it \
                     (docs/CATEGORY.md)"
                ));
                return (domain, error);
            }
            (domain, answered)
        }
        // A READ is not a wrapper. `(&: path)` answers what the source
        // CONTAINS, which is a different object from the path naming it —
        // grouping it with the pass-through wrappers typed a read as its
        // own argument, so `(= read (&: ,source) (,work read))` handed
        // `work` the path where the contents were meant to go. Nothing
        // caught it until `=` started carrying a type from the value to
        // the body; before that the binding lost the claim on the way.
        //
        // What a read answers is not knowable here — it depends on a file
        // this checker will not open — so it is a fresh variable, solved
        // by whatever consumes it. The path is still checked.
        Expr::Load(path) => {
            infer(path, ctx);
            let contents = ctx.fresh();
            (ctx.fresh(), contents)
        }
        Expr::Context { context, body } => {
            infer(context, ctx);
            infer(body, ctx)
        }
        Expr::Supersede { topic, body } => {
            infer(topic, ctx);
            infer(body, ctx)
        }
        Expr::Invariant { check, body } => {
            infer(check, ctx);
            infer(body, ctx)
        }
        // `=` runs its value once and names the answer for the body.
        // Typing it is what closes the gap between a value's producer and
        // its consumer: `(= v (mk "q") (want v))` with `mk : A → Number`
        // and `want : Text → Text` used to pass, because the name carried
        // nothing from one side to the other. The binding is popped
        // afterwards, restoring any outer name it shadowed, so a scope
        // does not leak into its siblings.
        Expr::Bind { name, value, body } => {
            let (_, produced) = infer(value, ctx);
            let shadowed = ctx.values.insert(name.clone(), produced);
            let result = infer(body, ctx);
            match shadowed {
                Some(outer) => ctx.values.insert(name.clone(), outer),
                None => ctx.values.remove(name),
            };
            result
        }
        // A group's answer is its last item's — everything before it is
        // checked, but what leaves the group is what left the last stage.
        // Unless the group is really an APPLICATION: see `applied`.
        Expr::Program(items) | Expr::Compose(items) => {
            if let Some(result) = applied(items, ctx) {
                return result;
            }
            let mut last = None;
            for item in items {
                let ty = infer(item, ctx);
                if !is_declaration(item) && !matches!(item, Expr::Function { .. }) {
                    last = Some(ty);
                }
            }
            last.unwrap_or_else(|| {
                let any = ctx.fresh();
                (any.clone(), any)
            })
        }
        _ => {
            for child in children(expr) {
                infer(child, ctx);
            }
            let d = ctx.fresh();
            let c = ctx.fresh();
            (d, c)
        }
    }
}

/// A group whose head is a **parameter holding a morphism** is an
/// application, not a group: `'(,worker ,value)` calls the worker.
///
/// `crate::agents::normalize` rewrites `(f x)` into a call only when `f`
/// is a bare symbol, because that is the reading the evaluator commits to
/// — an unquoted head is a runtime value, not a name it can resolve ahead
/// of time. At the type level the head's type IS known: if a parameter is
/// declared `(-> A B)`, applying it to an `A` answers a `B`, and reading
/// the form as an ordinary group instead collapses the answer onto the
/// argument's type.
///
/// This is what makes the higher-order idiom typeable — `std-apply`,
/// `std-compose`, and every combinator that receives a working and calls
/// it — rather than only inferring a degenerate signature for it. `None`
/// when the head is not a morphism-typed parameter, which leaves the
/// ordinary group reading in place.
fn applied(items: &[Expr], ctx: &mut Ctx) -> Option<(Object, Object)> {
    fn parameter(expr: &Expr) -> Option<&str> {
        match expr {
            Expr::Quote(inner) | Expr::Unquote(inner) => parameter(inner),
            Expr::Symbol(name) => Some(name),
            _ => None,
        }
    }
    let [head, arguments @ ..] = items else {
        return None;
    };
    let name = parameter(head)?.to_string();
    let bound = ctx
        .values
        .get(&name)
        .or_else(|| ctx.locals.get(&name))
        .cloned()?;
    let Object::Arrow(domain, codomain) = resolve(&ctx.subst, &bound) else {
        return None;
    };

    let supplied: Vec<((Object, Object), bool)> = arguments
        .iter()
        .map(|argument| {
            let bare = is_bare_parameter(argument, ctx);
            (infer(argument, ctx), !bare || ctx.checking_declared)
        })
        .collect();

    if supplied.is_empty() {
        return Some((*domain, *codomain));
    }
    let expected = match domain.as_ref() {
        Object::Product(_, factors) if factors.len() == supplied.len() => factors.clone(),
        _ if supplied.len() == 1 => vec![*domain],
        _ => {
            let error = ctx.fail(format!(
                "arity mismatch in application: `{name}` consumes `{}`, but received \
                 {} arguments — hint: multiple arguments require a product domain \
                 with one factor per argument (docs/CATEGORY.md)",
                ctx.show(&domain),
                supplied.len()
            ));
            return Some((error.clone(), error));
        }
    };
    for (domain, ((_, actual), report)) in expected.iter().zip(&supplied) {
        let want = ctx.show(domain);
        let got = ctx.show(actual);
        if !unify(&mut ctx.subst, domain, actual) && *report {
            let error = ctx.fail(format!(
                "type mismatch in application: `{name}` is declared to consume `{want}`, \
                 but this argument answers `{got}` — hint: a parameter holding a morphism \
                 is applied to its argument, and the two must agree exactly as they would \
                 at an ordinary call (docs/CATEGORY.md)"
            ));
            return Some((error, *codomain));
        }
    }
    let consumed = ctx.fresh();
    Some((consumed, *codomain))
}

/// Check one `(-> a b)`: the object `a` answers must unify with the object
/// `b` consumes.
fn compose(a: &Expr, b: &Expr, ctx: &mut Ctx) -> (Object, Object) {
    let (a_domain, a_codomain) = infer(a, ctx);
    let (b_domain, b_codomain) = infer(b, ctx);
    let want = ctx.show(&b_domain);
    let got = ctx.show(&a_codomain);
    if !unify(&mut ctx.subst, &a_codomain, &b_domain) {
        let error = ctx.fail(format!(
            "type mismatch in `->`: expected `{want}` (what the next stage consumes), \
             found `{got}` (what the producer answers) — hint: the two sides of a \
             composition must name the same object; declare a matching signature, or \
             route through a stage that converts one into the other (docs/CATEGORY.md)"
        ));
        return (a_domain, error);
    }
    (a_domain, b_codomain)
}

/// Check a `%` conditional's two branches against each other — the dual of
/// [`compose`]'s check, for the dual construct. A composition's two *sides*
/// must agree on the object passing between them; a coproduct's two *cases*
/// must agree on the object each independently answers, since only one of
/// them ever runs and whatever composes after is written against one
/// promise, not two.
fn branch_agreement(when_yes: &Expr, when_no: &Expr, ctx: &mut Ctx) -> (Object, Object) {
    let (yes_domain, yes_codomain) = infer(when_yes, ctx);
    let (no_domain, no_codomain) = infer(when_no, ctx);

    let yes_shown = ctx.show(&yes_codomain);
    let no_shown = ctx.show(&no_codomain);
    if !unify(&mut ctx.subst, &yes_codomain, &no_codomain) {
        let error = ctx.fail(format!(
            "type mismatch in `%`: the two branches of a conditional must answer with the \
             same object, since only one of them actually runs — found `{yes_shown}` when \
             the condition holds and `{no_shown}` when it does not — hint: a conditional \
             is a coproduct's case analysis, and every case must honor the same promise to \
             whatever composes after it (docs/CATEGORY.md)"
        ));
        return (yes_domain, error);
    }
    let yes_shown = ctx.show(&yes_domain);
    let no_shown = ctx.show(&no_domain);
    if !unify(&mut ctx.subst, &yes_domain, &no_domain) {
        let error = ctx.fail(format!(
            "type mismatch in `%`: the two branches of a conditional are declared over \
             different domains — found `{yes_shown}` when the condition holds and \
             `{no_shown}` when it does not — the two cases of a coproduct must agree on \
             what each consumes, the same way they must agree on what each answers \
             (docs/CATEGORY.md)"
        ));
        return (error, yes_codomain);
    }
    (yes_domain, yes_codomain)
}

/// Check a `[]` mediator declared over a product: each branch's codomain
/// must unify with the corresponding factor, in source order — the same
/// order `run_square` labels branches' `RESULT n` blocks in.
fn check_square(mediator: &Expr, branches: &[Expr], ctx: &mut Ctx) -> (Object, Object) {
    let branch_types: Vec<(Object, Object)> =
        branches.iter().map(|branch| infer(branch, ctx)).collect();

    // Every branch of a `[]` is handed THE SAME input — `run_square`
    // gives each one the square's own input, in isolation from the others
    // — so their domains are one object, and unifying them is what makes
    // the square's external input knowable at all. Without this a square
    // whose branches consume different things passed silently, and the
    // square then reported the MEDIATOR's product as its own domain,
    // which is the shape it hands the mediator, not the shape it asks a
    // caller for.
    // Three kinds of branch say nothing about the square's input, and are
    // passed over rather than unified into it.
    //
    // `(.)` consumes whatever it is handed. A bare NAME is a morphism
    // passed unrun — the mediator receives `review` itself, not what
    // `review` answers, which is exactly what a mediator declaring
    // `(-> Evidence …)` at that position asks for. And a bare PARAMETER
    // is syntax substituted afresh at every call site, so what it
    // consumes is not one thing: `'([(.)] ,a ,b)` legitimately gathers
    // two branches that consume different objects, and unifying them
    // would invent a constraint the language does not have. That is the
    // same rule a call's arguments already follow, for the same reason.
    let unconstrained: Vec<bool> = branches
        .iter()
        .map(|branch| {
            is_identity(branch)
                || matches!(branch, Expr::Symbol(_))
                || is_bare_parameter(branch, ctx)
        })
        .collect();
    let common_input = ctx.fresh();
    for (index, (branch_domain, _)) in branch_types.iter().enumerate() {
        if unconstrained[index] {
            continue;
        }
        let want = ctx.show(&common_input);
        let got = ctx.show(branch_domain);
        if !unify(&mut ctx.subst, &common_input, branch_domain) {
            ctx.fail(format!(
                "type mismatch in `[]`: branch {} consumes `{got}`, but the other \
                 branches consume `{want}` — hint: every branch of a product is \
                 handed the same input, so they must agree on what that is; route \
                 the odd one through a stage that converts, or split the square \
                 (docs/CATEGORY.md)",
                index + 1
            ));
            break;
        }
    }

    let Some(name) = mediator_name(mediator).map(str::to_string) else {
        let d = ctx.fresh();
        let c = ctx.fresh();
        return (d, c);
    };
    let Some((domain, codomain)) = lookup(ctx, &name) else {
        let d = ctx.fresh();
        let c = ctx.fresh();
        return (d, c);
    };
    let resolved = resolve(&ctx.subst, &domain);
    let shown = ctx.show(&domain);
    let Object::Product(_, factors) = &resolved else {
        // Declared, but not as a product — a `[]` square is not the shape
        // this signature describes, and guessing which factor a branch was
        // meant to be is exactly the guess this module refuses to make.
        return (domain, codomain);
    };
    if factors.len() != branches.len() {
        ctx.fail(format!(
            "arity mismatch in `[]`: mediator `{name}` is declared `{shown}`, a \
             {}-factor product, but was given {} branch(es) — hint: add or remove a \
             branch until the count matches the declared product, or correct the \
             declaration (docs/CATEGORY.md)",
            factors.len(),
            branches.len()
        ));
        return (domain, codomain);
    }
    let factors = factors.clone();
    for (index, ((_, actual), expected)) in branch_types.iter().zip(&factors).enumerate() {
        if is_identity(&branches[index]) {
            continue;
        }
        let got = ctx.show(actual);
        let want = ctx.show(expected);
        if !unify(&mut ctx.subst, actual, expected) {
            ctx.fail(format!(
                "type mismatch in `[]`: mediator `{name}`'s product `{shown}` expects \
                 `{want}` at position {} (counting from 1), found `{got}` — hint: the \
                 branch, in source order, must answer exactly the factor the mediator \
                 declared there (docs/CATEGORY.md)",
                index + 1,
            ));
        }
    }
    // The square's own domain is what its BRANCHES consume, not what its
    // mediator does: a caller routes into the branches, and the mediator
    // is handed their gathered results.
    (common_input, codomain)
}

// ── kinds: a tag is used one way, or it is a mistake ────────────────────

/// Check that every tag is used consistently across the whole program: a
/// product tag always at the same arity, and never also as a unary marker.
/// This is the smallest real kind check — `Pair` cannot be both `Pair⟨A,
/// B⟩` and `Pair⟨A, B, C⟩`, and cannot be both a product and a `(* Pair
/// A)` marker, any more than a function can take two arguments in one
/// place and three in another.
fn check_kinds(objects: &[Object], ctx: &mut Ctx) {
    let mut product_arity: BTreeMap<String, usize> = BTreeMap::new();
    let mut markers: BTreeSet<String> = BTreeSet::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<&Object> = objects.iter().collect();
    let mut conflicts: Vec<String> = Vec::new();

    while let Some(object) = queue.pop() {
        match object {
            Object::Product(tag, factors) => {
                match product_arity.get(tag) {
                    Some(&seen) if seen != factors.len() => {
                        if reported.insert(tag.clone()) {
                            conflicts.push(format!(
                                "kind mismatch: tag `{tag}` is used as a {seen}-factor \
                                 product in one declaration and a {}-factor product in \
                                 another — a tag names one shape everywhere it appears, \
                                 the same way a macro has one arity (docs/CATEGORY.md)",
                                factors.len()
                            ));
                        }
                    }
                    None => {
                        product_arity.insert(tag.clone(), factors.len());
                    }
                    _ => {}
                }
                queue.extend(factors.iter());
            }
            Object::Tagged(tag, inner) => {
                markers.insert(tag.clone());
                queue.push(inner);
            }
            Object::Arrow(domain, codomain) => {
                queue.push(domain);
                queue.push(codomain);
            }
            Object::Coproduct(variants) => {
                for (tag, payload) in variants {
                    markers.insert(tag.clone());
                    queue.push(payload);
                }
            }
            // A variable carries no tag, rigid or not.
            Object::Unit | Object::Named(_) | Object::Var(_) | Object::Rigid(_) | Object::Error => {
            }
        }
    }
    for tag in markers {
        if let Some(arity) = product_arity.get(&tag) {
            if reported.insert(tag.clone()) {
                conflicts.push(format!(
                    "kind mismatch: tag `{tag}` is used both as a {arity}-factor product \
                     `([{tag}] …)` and as a unary marker `(* {tag} …)` — one tag, one \
                     kind (docs/CATEGORY.md)"
                ));
            }
        }
    }
    for conflict in conflicts {
        ctx.fail(conflict);
    }
}

// ── solving, in dependency order ────────────────────────────────────────

/// Every `~` definition in the program, in source order.
fn collect_definitions<'a>(expr: &'a Expr, out: &mut Vec<(&'a str, &'a Expr)>) {
    if is_declaration(expr) {
        return;
    }
    if let Expr::Function { name, body, .. } = expr {
        out.push((name, body));
    }
    for child in children(expr) {
        collect_definitions(child, out);
    }
}

/// Every macro name `expr` references, so the solver can order callees
/// before callers.
///
/// A call and a bare mention are both references and record the same
/// thing, but they are different shapes — one runs the macro, one passes
/// it — and the graph wants both, so the arms stay apart.
#[allow(clippy::match_same_arms)]
fn referenced_names(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Call { name, .. } => {
            out.insert(name.clone());
        }
        Expr::Symbol(name) => {
            out.insert(name.clone());
        }
        _ => {}
    }
    for child in children(expr) {
        referenced_names(child, out);
    }
}

/// Solve one macro: check its body, tie the body's answer to the macro's
/// own promise, and record what it provably costs.
/// Rewrite every variable a DECLARED scheme quantifies into a rigid one,
/// so the body being checked cannot choose a type for it.
///
/// Only declared schemes. An inferred macro's variables are exactly the
/// holes its own body is supposed to solve — making those rigid would
/// refuse every inferred macro that does anything at all.
fn skolemize(obj: &Object, quantified: &BTreeSet<u32>) -> Object {
    match obj {
        Object::Var(id) if quantified.contains(id) => Object::Rigid(*id),
        Object::Var(_) | Object::Unit | Object::Named(_) | Object::Rigid(_) | Object::Error => {
            obj.clone()
        }
        Object::Arrow(domain, codomain) => Object::Arrow(
            Box::new(skolemize(domain, quantified)),
            Box::new(skolemize(codomain, quantified)),
        ),
        Object::Product(tag, factors) => Object::Product(
            tag.clone(),
            factors.iter().map(|f| skolemize(f, quantified)).collect(),
        ),
        Object::Tagged(tag, inner) => {
            Object::Tagged(tag.clone(), Box::new(skolemize(inner, quantified)))
        }
        Object::Coproduct(variants) => Object::Coproduct(
            variants
                .iter()
                .map(|(tag, payload)| (tag.clone(), skolemize(payload, quantified)))
                .collect(),
        ),
    }
}

#[allow(clippy::too_many_lines)] // Keep signature inference and checking together.
fn solve_macro(name: &str, body: &Expr, params: &[String], ctx: &mut Ctx) {
    let normalized = match body {
        Expr::Quote(template) => crate::agents::normalize((**template).clone()),
        other => crate::agents::normalize(other.clone()),
    };

    // A DECLARED universal is a promise about every type a caller might
    // choose, so while this body is checked its variables are held rigid:
    // the body must work for all of them, and may pick none. Checking the
    // body against the ordinary solvable scheme instead let a `∀A. A → A`
    // be discharged by a `Number → Number` helper, and then — because the
    // generalization step below reads the substitution back — reported
    // the declaration as `Number → Number`, which is not what the author
    // wrote. Both halves of that were the same missing distinction.
    let rigid_scheme = ctx
        .declared
        .contains_key(name)
        .then_some(())
        .and_then(|()| {
            let scheme = ctx.schemes.get(name)?.clone();
            Some(Scheme {
                domain: skolemize(&scheme.domain, &scheme.quantified),
                codomain: skolemize(&scheme.codomain, &scheme.quantified),
                quantified: scheme.quantified.clone(),
            })
        });
    // The declaration as written, kept aside so the solved substitution
    // can never overwrite it.
    let promised = rigid_scheme
        .as_ref()
        .and_then(|_| ctx.schemes.get(name).cloned());
    if let Some(rigid) = rigid_scheme.clone() {
        ctx.schemes.insert(name.to_string(), rigid);
    }

    let saved = std::mem::take(&mut ctx.locals);
    // Bind this macro's parameters, so a use of one inside the body says
    // something about the macro's own type rather than being opaque.
    //
    // One parameter is bound to the macro's whole domain: that is the same
    // identification the single-argument call check already makes — `(f
    // arg)` checks `arg` against `f`'s domain — applied from the other
    // side, and it is what turns codomain-only inference into inference of
    // both halves.
    //
    // SEVERAL parameters are bound positionally against a product domain
    // of matching arity: `(_ std-gate ([Gate] Topic (? A)) (? A))`
    // says the first parameter is a Topic and the second is a working
    // answering `A`. This is `[]`'s own product shape reused a second
    // time — it already describes a mediator's branches, and a parameter
    // list is the same kind of thing: an ordered tuple of what a macro is
    // handed. Without it, every multi-parameter macro is untypeable, which
    // is most of a structural standard library.
    //
    // A mediator macro is unaffected: it takes ONE parameter (the gathered
    // reports) while declaring a product domain over its BRANCHES, so its
    // arity does not match and the whole-domain rule applies instead.
    // Anything else gets fresh variables, which commit to nothing.
    let own_domain = ctx.schemes.get(name).map(|scheme| scheme.domain.clone());
    let factors = match (&own_domain, params.len()) {
        (Some(domain), n) if n >= 1 => match resolve(&ctx.subst, domain) {
            Object::Product(_, factors) if factors.len() == n => Some(factors),
            _ => None,
        },
        _ => None,
    };
    for (index, param) in params.iter().enumerate() {
        let ty = match (&factors, &own_domain) {
            (Some(factors), _) => factors[index].clone(),
            (None, Some(domain)) if params.len() == 1 => domain.clone(),
            _ => ctx.fresh(),
        };
        ctx.locals.insert(param.clone(), ty);
    }
    ctx.solving.insert(name.to_string());

    let saved_declared = ctx.checking_declared;
    ctx.checking_declared = ctx.declared.contains_key(name);
    let (actual_domain, actual) = infer(&normalized, ctx);
    ctx.checking_declared = saved_declared;

    ctx.solving.remove(name);
    ctx.locals = saved;

    // The macro's own promise. A declared codomain is enforced; an
    // inferred one is *bound* by this — that is how it becomes known.
    if let Some(scheme) = ctx.schemes.get(name).cloned() {
        let declared = ctx.declared.contains_key(name);
        // With no parameters the declaration describes the routed input.
        // Both ends must be checked: an identity cannot promise A -> B.
        if params.is_empty() && !unify(&mut ctx.subst, &actual_domain, &scheme.domain) {
            ctx.fail(format!(
                "type mismatch in definition: `{name}` promises input `{}`, but its \
                 body consumes `{}` — hint: the routed input must satisfy the body's \
                 domain (docs/CATEGORY.md)",
                ctx.show(&scheme.domain),
                ctx.show(&actual_domain)
            ));
        }
        let want = ctx.show(&scheme.codomain);
        let got = ctx.show(&actual);
        if !unify(&mut ctx.subst, &actual, &scheme.codomain) && declared {
            let domain = ctx.show(&scheme.domain);
            // A rigid on either side means the body did not merely answer
            // the wrong object — it answered a *particular* one where the
            // declaration promised to work for every one. Saying so is
            // the difference between an error the author can act on and a
            // mismatch between two things they thought were the same.
            let generic = matches!(scheme.codomain, Object::Rigid(_))
                || want.contains('!')
                || got.contains('!');
            let hint = if generic {
                "hint: this declaration is generic — `(? …)` promises the macro works \
                 for EVERY object a caller might choose, so its body may not commit to \
                 one. A helper that consumes a specific object cannot implement it. \
                 Either declare the concrete object the body actually produces, or make \
                 the body generic too (docs/CATEGORY.md)"
            } else {
                "hint: a definition is checked against its own promise, not only its call \
                 sites; correct the body, or correct the declared codomain \
                 (docs/CATEGORY.md)"
            };
            ctx.fail(format!(
                "type mismatch in definition: `{name}` is declared `{domain} → {want}`, but \
                 its own body answers `{got}` — {hint}"
            ));
        }
    }

    // The enrichment: what this macro provably spends, recorded before any
    // caller's own cost is computed — which is exactly why callees are
    // solved first.
    // Seeded with this macro's OWN name. `solving` was cleared above,
    // before the codomain check, so without this the cost pass would
    // expand the macro into itself once and report a self-calling macro
    // at one firing more than it can prove — a number about this
    // checker's traversal rather than about the program.
    let mut own = BTreeSet::new();
    own.insert(name.to_string());
    let cost = cost_at(&normalized, ctx, Cost::UNWEIGHTED, 0, &own);
    ctx.costs.insert(name.to_string(), cost);

    // A declared firing ceiling is checkable ahead of the run, unlike a
    // character ceiling: refuse only when the provable floor ALREADY
    // exceeds it, which can never be a false alarm.
    // A declared ceiling is checked against the WEIGHTED count, which is
    // the honest measure: a `(: max …)` call and a one-token
    // classification both fire once and cost very differently. With no
    // effort declared anywhere, weight equals fires, so this is exactly
    // the old check for every program written before weighting existed.
    if let Some(ceiling) = ctx.declared.get(name).and_then(|sig| sig.max_fires) {
        if cost.weight > ceiling {
            let measure = if cost.weight == cost.fires {
                format!("at least {}", cost.fires)
            } else {
                format!(
                    "at least {} weighted ({} call(s), deliberating above the lowest rung)",
                    cost.weight, cost.fires
                )
            };
            ctx.fail(format!(
                "budget exceeded in `{name}`: declared to fire at most {ceiling} model \
                 call(s), but its own structure guarantees {measure} — hint: this is a \
                 floor, not an estimate; the program cannot avoid spending it. Lower the \
                 work, drop an effort rung, or raise the declared ceiling \
                 (docs/CATEGORY.md)"
            ));
        }
    }

    // A DECLARED scheme is restored exactly as written. It was never the
    // solver's to improve on: the author stated the contract, the body
    // was just checked against it, and whatever the substitution learned
    // while checking describes this one body — not the promise every
    // caller was given. Reading it back is how `∀A. A → A` used to be
    // reported as `Number → Number`, which turned a lie the checker
    // failed to catch into a lie the checker itself told.
    if let Some(promised) = promised {
        ctx.schemes.insert(name.to_string(), promised);
    }
}

/// Generalize a recursive binding group only after every body has contributed
/// its constraints. Variables free in the surrounding environment stay fixed.
fn generalize_group(names: &[&str], ctx: &mut Ctx) {
    let mut environment: BTreeSet<u32> = BTreeSet::new();
    for (name, scheme) in &ctx.schemes {
        if names.contains(&name.as_str()) {
            continue;
        }
        let mut free = BTreeSet::new();
        free_vars(&resolve(&ctx.subst, &scheme.domain), &mut free);
        free_vars(&resolve(&ctx.subst, &scheme.codomain), &mut free);
        environment.extend(free.difference(&scheme.quantified).copied());
    }
    for name in names {
        if ctx.declared.contains_key(*name) {
            continue;
        }
        if let Some(scheme) = ctx.schemes.get(*name).cloned() {
            let domain = resolve(&ctx.subst, &scheme.domain);
            let codomain = resolve(&ctx.subst, &scheme.codomain);
            let mut quantified = BTreeSet::new();
            free_vars(&domain, &mut quantified);
            free_vars(&codomain, &mut quantified);
            quantified.retain(|id| !environment.contains(id));
            ctx.schemes.insert(
                (*name).to_string(),
                Scheme {
                    quantified,
                    domain,
                    codomain,
                },
            );
        }
    }
}

/// Type-check `program`, returning one diagnostic per thing that does not
/// line up — objects that do not compose, tags used at two kinds, and
/// declared firing budgets a program's own structure already exceeds.
///
/// An empty result means either "everything checks out" or "nothing
/// declared anything" — both are the same answer a checker that only ever
/// adds information should give. Called by `run_orchestration` before any
/// program runs.
#[must_use]
pub fn typecheck(program: &Expr) -> Vec<CategoryDiagnostic> {
    solve(program).diagnostics
}

/// Everything the checker worked out about a program: its solved types,
/// its provable costs, and whatever did not line up.
///
/// This is what makes the type system something to *look at* rather than
/// only something to pass — `mandala_typed` renders a program from exactly
/// this, and `rebis typecheck` prints it.
pub struct Solved {
    /// Every macro's solved signature, declared or inferred alike.
    pub types: BTreeMap<String, Signature>,
    /// Every macro's provable cost floor.
    pub costs: BTreeMap<String, Cost>,
    /// Which names were written down by hand rather than inferred.
    pub declared: BTreeSet<String>,
    /// The whole program's own provable cost floor.
    pub program_cost: Cost,
    /// Each alias's expansion beside the name it was given, so a rendered
    /// signature reads back in the caller's own vocabulary.
    aliases: Vec<(Object, String)>,
    /// Everything that did not line up.
    pub diagnostics: Vec<CategoryDiagnostic>,
}

impl Solved {
    /// A one-line rendering of what `name` promises and what it spends —
    /// `classify : Incident → Severity  ·  2 calls` — or `None` for a name
    /// this program says nothing about.
    #[must_use]
    pub fn label(&self, name: &str) -> Option<String> {
        let signature = self.types.get(name)?;
        let cost = self.costs.get(name).copied().unwrap_or(Cost::FREE);
        let mark = if self.declared.contains(name) {
            ""
        } else {
            " ?"
        };
        Some(format!(
            "{name}{mark} : {} → {}  ·  {cost}",
            self.render(&signature.domain),
            self.render(&signature.codomain)
        ))
    }

    /// Render an object folded back through any alias that names it, at
    /// every depth — the same reading a diagnostic gets.
    fn render(&self, obj: &Object) -> String {
        if let Some((_, name)) = self.aliases.iter().find(|(shape, _)| shape == obj) {
            return name.clone();
        }
        match obj {
            Object::Arrow(domain, codomain) => {
                let left = self.render(domain);
                let right = self.render(codomain);
                if matches!(domain.as_ref(), Object::Arrow(..)) {
                    format!("({left}) → {right}")
                } else {
                    format!("{left} → {right}")
                }
            }
            Object::Product(tag, factors) => {
                let inner: Vec<String> = factors.iter().map(|f| self.render(f)).collect();
                format!("{tag}⟨{}⟩", inner.join(", "))
            }
            Object::Tagged(tag, inner) => {
                let rendered = self.render(inner);
                if matches!(inner.as_ref(), Object::Arrow(..) | Object::Tagged(..)) {
                    format!("{tag} ({rendered})")
                } else {
                    format!("{tag} {rendered}")
                }
            }
            other => other.to_string(),
        }
    }
}

/// Solve `program` completely: collect declarations, check kinds, solve
/// every macro in dependency order, then check everything left at the top
/// level.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn solve(program: &Expr) -> Solved {
    let mut next_var = 0u32;
    let mut aliases = Aliases::new();
    collect_aliases(program, &mut aliases);
    let mut declared = BTreeMap::new();
    let mut reading = Reading::default();
    collect_signatures(
        program,
        &mut next_var,
        &aliases,
        &mut declared,
        &mut reading,
    );

    // The reverse map, for diagnostics. Built by expanding each alias the
    // same way a declaration's own operands are expanded, so what is
    // folded back is exactly what was unfolded.
    let mut alias_names: Vec<(Object, String)> = Vec::new();
    let mut cyclic: Vec<String> = Vec::new();
    for (name, body) in &aliases {
        let mut var_scope = BTreeMap::new();
        let mut expanding = BTreeSet::new();
        expanding.insert(name.clone());
        if let Some(expanded) = parse_object(
            body,
            &mut var_scope,
            &mut next_var,
            &aliases,
            &mut expanding,
        ) {
            if mentions(&expanded, name) {
                cyclic.push(name.clone());
            }
            if !alias_names.iter().any(|(shape, _)| shape == &expanded) {
                alias_names.push((expanded, name.clone()));
            }
        }
    }

    let mut params_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    collect_params(program, &mut params_of);

    // Every macro's body, so a call can be priced by expanding it.
    let mut bodies: Vec<(&str, &Expr)> = Vec::new();
    collect_definitions(program, &mut bodies);

    let mut ctx = Ctx {
        aliases: aliases.clone(),
        schemes: BTreeMap::new(),
        declared: declared.clone(),
        costs: BTreeMap::new(),
        solving: BTreeSet::new(),
        arity: params_of
            .iter()
            .map(|(name, params)| (name.clone(), params.len()))
            .collect(),
        gathers: params_of
            .iter()
            .filter(|(_, params)| params.last().is_some_and(|p| p.starts_with(',')))
            .map(|(name, _)| name.clone())
            .collect(),
        bodies: bodies
            .iter()
            .filter_map(|(name, body)| {
                let params = params_of.get(*name)?.clone();
                // A body written `'(…)` has its outer quote stripped at
                // definition; substitution runs on what is inside.
                let template = match body {
                    Expr::Quote(inner) => inner.as_ref().clone(),
                    other => (*other).clone(),
                };
                Some(((*name).to_string(), (params, template)))
            })
            .collect(),
        locals: BTreeMap::new(),
        values: BTreeMap::new(),
        checking_declared: false,
        subst: Subst::new(),
        next_var,
        diagnostics: Vec::new(),
        alias_names,
        var_names: reading.var_names.clone(),
    };
    // Reported before anything is inferred: a malformed declaration is a
    // fact about the source, not about any solved type, and a reader
    // should see it before whatever the solver made of the rest.
    for problem in reading.problems {
        ctx.fail(problem);
    }
    for name in cyclic {
        ctx.fail(format!(
            "recursive type alias `{name}`: a type may not be defined in terms of \
             itself, since expanding it would never finish — hint: give the \
             recursive position its own leaf object; `(.. (* Tag A) ...)` describes \
             finite alternatives, not recursive types (docs/CATEGORY.md)"
        ));
    }

    // A declared signature's own variables are quantified from the start:
    // `(? A)` is generic at every use, which is the whole point of
    // writing it.
    for (name, signature) in &declared {
        let mut quantified = BTreeSet::new();
        free_vars(&signature.domain, &mut quantified);
        free_vars(&signature.codomain, &mut quantified);
        ctx.schemes.insert(
            name.clone(),
            Scheme {
                quantified,
                domain: signature.domain.clone(),
                codomain: signature.codomain.clone(),
            },
        );
    }

    let declared_objects: Vec<Object> = declared
        .values()
        .flat_map(|s| [s.domain.clone(), s.codomain.clone()])
        .chain(ctx.alias_names.iter().map(|(object, _)| object.clone()))
        .collect();
    check_kinds(&declared_objects, &mut ctx);

    // Every `~` macro with no declaration starts monomorphic and fresh,
    // and is generalized once its body is solved.
    let mut definitions = Vec::new();
    collect_definitions(program, &mut definitions);

    for (name, _) in &definitions {
        if !ctx.schemes.contains_key(*name) {
            let domain = ctx.fresh();
            let codomain = ctx.fresh();
            ctx.schemes.insert(
                (*name).to_string(),
                Scheme {
                    quantified: BTreeSet::new(),
                    domain,
                    codomain,
                },
            );
        }
    }

    // Dependency order: callees before callers, so a caller's cost and
    // type are computed against callees already solved. A recursive cycle
    // is one strongly connected binding group. Its inferred schemes stay
    // monomorphic until every member has been checked.
    let mut graph: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (name, body) in &definitions {
        let mut referenced = BTreeSet::new();
        referenced_names(body, &mut referenced);
        graph.insert(name, referenced);
    }
    let groups = dependency_groups(&graph);
    let bodies: BTreeMap<&str, &Expr> = definitions.iter().copied().collect();
    for group in groups {
        for name in &group {
            if let Some(body) = bodies.get(name) {
                let params = params_of.get(*name).cloned().unwrap_or_default();
                solve_macro(name, body, &params, &mut ctx);
            }
        }
        generalize_group(&group, &mut ctx);
    }

    // Everything outside a macro body: top-level compositions, calls, and
    // squares, checked with every macro's type already solved.
    walk_top_level(program, &mut ctx);

    let program_cost = cost_of(program, &ctx);

    let mut types = BTreeMap::new();
    for (name, scheme) in &ctx.schemes {
        let signature = declared.get(name);
        types.insert(
            name.clone(),
            Signature {
                domain: resolve(&ctx.subst, &scheme.domain),
                codomain: resolve(&ctx.subst, &scheme.codomain),
                max_chars: signature.and_then(|s| s.max_chars),
                max_fires: signature.and_then(|s| s.max_fires),
            },
        );
    }

    Solved {
        types,
        costs: ctx.costs,
        declared: declared.keys().cloned().collect(),
        program_cost,
        aliases: ctx.alias_names,
        diagnostics: ctx.diagnostics,
    }
}

/// Strongly connected components in dependency order, using iterative
/// Kosaraju traversal so a long, shallow source cannot exhaust the stack.
fn dependency_groups<'a>(graph: &BTreeMap<&'a str, BTreeSet<String>>) -> Vec<Vec<&'a str>> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for &root in graph.keys() {
        let mut stack = vec![(root, false)];
        while let Some((name, finish)) = stack.pop() {
            if finish {
                order.push(name);
            } else if seen.insert(name) {
                stack.push((name, true));
                for callee in &graph[name] {
                    if let Some((&key, _)) = graph.get_key_value(callee.as_str()) {
                        stack.push((key, false));
                    }
                }
            }
        }
    }
    let mut reverse: BTreeMap<&str, Vec<&str>> = graph.keys().map(|&n| (n, Vec::new())).collect();
    for (&name, callees) in graph {
        for callee in callees {
            if let Some(callers) = reverse.get_mut(callee.as_str()) {
                callers.push(name);
            }
        }
    }
    seen.clear();
    let mut groups = Vec::new();
    for root in order.into_iter().rev() {
        if seen.contains(root) {
            continue;
        }
        let mut group = Vec::new();
        let mut stack = vec![root];
        while let Some(name) = stack.pop() {
            if seen.insert(name) {
                group.push(name);
                stack.extend(reverse[name].iter().copied());
            }
        }
        group.sort_unstable();
        groups.push(group);
    }
    groups.reverse();
    groups
}

fn collect_params(expr: &Expr, out: &mut BTreeMap<String, Vec<String>>) {
    if let Expr::Function { name, params, .. } = expr {
        out.insert(name.clone(), params.clone());
    }
    for child in children(expr) {
        collect_params(child, out);
    }
}

/// Check every expression that is not inside a macro body — those were
/// already solved, in dependency order, by [`solve_macro`].
fn walk_top_level(expr: &Expr, ctx: &mut Ctx) {
    match expr {
        Expr::Function { .. } => {}
        // Inferred as ONE expression, not descended into. For `=` that
        // is the whole difference: descending through `children` visits
        // the value and the body as unrelated siblings, so the name the
        // body uses is never connected to the value that produced it —
        // the checker's scopes stop matching the evaluator's exactly
        // where a binding is what makes the two halves one program.
        Expr::Forward(..)
        | Expr::Backflow(..)
        | Expr::Square { .. }
        | Expr::Conditional { .. }
        | Expr::Rescue { .. }
        | Expr::Bind { .. }
        | Expr::Call { .. } => {
            infer(expr, ctx);
        }
        _ => {
            for child in children(expr) {
                walk_top_level(child, ctx);
            }
        }
    }
}

#[cfg(test)]
// Every test source in this module is written `r#"..."#`. Most of them
// contain a quote and need the hashes; a handful do not, and clippy asks
// for those to be spelled `r"..."`. One notation for one kind of thing
// reads better here than four exceptions to it.
#[allow(clippy::needless_raw_string_hashes)]
mod tests {
    use super::*;
    use crate::agents::orchestrate;
    use crate::eval::Oracle;
    use crate::record::Record;
    use crate::syntax::parse;

    struct CountFirings(std::cell::Cell<usize>);

    impl Oracle for CountFirings {
        fn fire(&self, prompt: &str) -> Option<String> {
            self.0.set(self.0.get() + 1);
            Some(prompt.to_string())
        }
    }

    fn check(source: &str) -> Vec<String> {
        let expr = parse(source).unwrap_or_else(|error| panic!("{source}: {error}"));
        typecheck(&expr)
            .into_iter()
            .map(|diagnostic| diagnostic.message)
            .collect()
    }

    fn cost(source: &str) -> u32 {
        let expr = parse(source).unwrap_or_else(|error| panic!("{source}: {error}"));
        solve(&expr).program_cost.fires
    }

    // ── the enrichment ───────────────────────────────────────────────────

    #[test]
    fn the_identity_is_free_and_a_prompt_costs_one() {
        assert_eq!(cost("(.)"), 0);
        assert_eq!(cost(r#""one prompt""#), 1);
    }

    #[test]
    fn composition_sums_because_both_stages_run() {
        assert_eq!(cost(r#"(-> "a" "b")"#), 2);
        assert_eq!(cost(r#"(-> "a" "b" "c")"#), 3);
        // The identity contributes nothing on either side, exactly as
        // `(-> a .) ≡ a` requires.
        assert_eq!(cost(r#"(-> "a" (.))"#), 1);
        assert_eq!(cost(r#"(-> (.) "a")"#), 1);
    }

    #[test]
    fn a_product_sums_its_branches_because_every_branch_runs() {
        // `[]`'s branches are independent and all of them run, so their
        // costs add — the mediator's own judging is free here.
        assert_eq!(cost(r#"([judge] "a" "b")"#), 2);
        assert_eq!(cost(r#"([judge] "a" "b" "c")"#), 3);
    }

    #[test]
    fn a_coproduct_takes_the_cheaper_branch_because_only_one_runs() {
        // The floor: the condition always fires, then exactly one branch.
        // The expensive branch cannot be counted — it may never run.
        assert_eq!(cost(r#"(% "c" "yes" "no")"#), 2);
        assert_eq!(cost(r#"(% "c" (-> "a" "b" "c") "no")"#), 2);
        assert_eq!(cost(r#"(% "c" (.) "no")"#), 1);
    }

    #[test]
    fn product_and_coproduct_differ_exactly_where_the_semantics_differ() {
        // The same two branches: summed under `[]`, minimised under `%`.
        // This is the categorical duality carrying weight, not decoration.
        let branches = r#"(-> "a" "b" "c")"#;
        let product = format!(r#"([judge] {branches} "x")"#);
        let coproduct = format!(r#"(% "c" {branches} "x")"#);
        assert_eq!(cost(&product), 4);
        assert_eq!(cost(&coproduct), 2);
    }

    #[test]
    fn an_interpolating_form_costs_one_call_not_one_per_operand() {
        // The floor must never OVER-count, or a budget is refused for
        // spending the program will not do. `$` assembles its operands
        // into one string — nothing inside it fires — and that one string
        // fires once. `><` interpolates the same way and fires once to
        // generate. `?` answers from the record and fires nothing. Each of
        // these was previously charged once per operand.
        assert_eq!(cost(r#"($ "one" "two" "three")"#), 1);
        assert_eq!(cost(r#"(>< "make" "a" "program")"#), 1);
        assert_eq!(cost(r#"(? "topic" "other")"#), 0);
        // `*`'s topic interpolates by the same rules and never fires;
        // only the body runs.
        assert_eq!(cost(r#"(* "a topic" "the body")"#), 1);
    }

    #[test]
    fn a_list_append_fires_nothing_but_everything_else_fires_once() {
        // `$` over lists is the list monoid, not a prompt — it fires
        // nothing, and every operand has to be one for that reading to
        // apply.
        assert_eq!(cost("($ '(1 2) '(3 4))"), 0);
        // Anything else assembles text and sends it, whatever the operands
        // were. Pricing these at nothing was an under-count: the identity
        // fires nothing itself, but a `$` around it still sends a prompt.
        assert_eq!(cost(r#"($ "text=" '(1 2))"#), 1);
        assert_eq!(cost("($ (.) (.))"), 1);
        assert_eq!(cost("($ (.) '(1 2))"), 1);
        assert_eq!(cost(r#"($ "a" "b")"#), 1);
    }

    #[test]
    fn a_macros_cost_flows_into_its_callers() {
        let source = r#"
          ((~ pair () ([judge] "a" "b"))
           (~ twice () (-> (pair) (pair)))
           (twice))
        "#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.costs["pair"].fires, 2);
        assert_eq!(solved.costs["twice"].fires, 4);
    }

    #[test]
    fn an_effort_rung_reweights_every_call_inside_it() {
        // The critique this answers: counting calls alone says a `(: max
        // …)` deliberation and a one-token classification cost the same,
        // which is exactly backwards for the programs that spend most.
        let plain = r#"((~ f () ([j] "a" "b" "c")) (f))"#;
        let expr = parse(plain).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.costs["f"].fires, 3);
        assert_eq!(
            solved.costs["f"].weight, 3,
            "no rung declared is the cheapest rung"
        );

        for (rung, weight) in [("low", 3), ("medium", 6), ("high", 12), ("max", 24)] {
            let source = format!(r#"((~ f () (: {rung} ([j] "a" "b" "c"))) (f))"#);
            let expr = parse(&source).unwrap();
            let solved = solve(&expr);
            assert_eq!(solved.costs["f"].fires, 3, "{rung}");
            assert_eq!(solved.costs["f"].weight, weight, "{rung}");
        }
    }

    #[test]
    fn a_rung_named_at_run_time_is_charged_the_cheapest_rung() {
        // Unknown here, so it must under-count rather than over-count —
        // the floor's whole discipline.
        let source = r#"((= level "max" (~ f () (: ,level ([j] "a" "b")))) (f))"#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.costs["f"].weight, solved.costs["f"].fires);
    }

    #[test]
    fn a_budget_is_checked_against_the_weighted_count() {
        // Three calls at the lowest rung sit inside a ceiling of three.
        let cheap = r#"
          ((_ cheap A B * 3)
           (~ cheap (x) '(-> ,x ([j] "a" "b" "c"))))
        "#;
        assert!(check(cheap).is_empty(), "{:?}", check(cheap));

        // The same three calls, deliberated at the top rung, do not.
        let costly = r#"
          ((_ costly A B * 3)
           (~ costly (x) '(: max (-> ,x ([j] "a" "b" "c")))))
        "#;
        let diagnostics = check(costly);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0].contains("budget exceeded"),
            "{diagnostics:?}"
        );
        assert!(diagnostics[0].contains("24"), "{diagnostics:?}");
    }

    #[test]
    fn a_declared_firing_ceiling_is_refused_only_when_the_floor_exceeds_it() {
        // Provably four calls, three declared: refused before anything runs.
        let over = r#"
          ((_ pipeline A B * 3)
           (~ pipeline (x) ([judge] "a" "b" "c" "d")))
        "#;
        let diagnostics = check(over);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0].contains("budget exceeded"),
            "{diagnostics:?}"
        );
        assert!(diagnostics[0].contains('3'), "{diagnostics:?}");
        assert!(diagnostics[0].contains('4'), "{diagnostics:?}");

        // Exactly at the ceiling is fine — a floor equal to the budget is
        // a program that spends what it promised, not more.
        let exact = r#"
          ((_ pipeline A B * 3)
           (~ pipeline (x) ([judge] "a" "b" "c")))
        "#;
        assert!(check(exact).is_empty(), "{:?}", check(exact));
    }

    #[test]
    fn a_lazy_branch_is_never_counted_against_a_budget_it_might_not_spend() {
        // Six calls sit in the expensive branch, but only one branch ever
        // runs — the floor is the condition plus the cheap branch, so a
        // ceiling of 2 is honoured. A checker that summed here would
        // refuse a program that is genuinely within budget.
        let source = r#"
          ((_ maybe A B * 2)
           (~ maybe (x)
             (% "which?" ([judge] "a" "b" "c" "d" "e" "f") "cheap")))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_char_ceiling_still_parses_alongside_a_firing_ceiling() {
        let expr = parse("((_ f A B 200 3) (~ f (x) \"f\"))").unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.types["f"].max_chars, Some(200));
        assert_eq!(solved.types["f"].max_fires, Some(3));

        // `*` declares a firing ceiling without a character one.
        let expr = parse("((_ f A B * 3) (~ f (x) \"f\"))").unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.types["f"].max_chars, None);
        assert_eq!(solved.types["f"].max_fires, Some(3));
    }

    // ── enforcement ──────────────────────────────────────────────────────

    #[test]
    fn a_declaration_left_in_an_orchestrated_program_is_inert() {
        let expr = parse(r#"((_ f A B) "the real work")"#).unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let oracle = CountFirings(std::cell::Cell::new(0));
        let result = orchestrate(&expr, &mut record, &oracle);
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert_eq!(oracle.0.get(), 1);
        assert_eq!(result.output.as_deref(), Some("the real work"));
    }

    #[test]
    fn a_declared_type_mismatch_refuses_to_run_at_all() {
        let expr = parse(
            r#"
              ((_ f Number Verdict) (_ g Report Summary)
               (~ f (x) "f") (~ g (x) "g")
               (-> (f 1) (g 2)))
            "#,
        )
        .unwrap();
        let mut record = Record::from_texts::<&str>(&[]);
        let oracle = CountFirings(std::cell::Cell::new(0));
        let result = orchestrate(&expr, &mut record, &oracle);
        assert_eq!(oracle.0.get(), 0, "a refused run must fire nothing");
        assert_eq!(result.output, None);
        assert!(result.firings.is_empty());
        assert_eq!(result.diagnostics.len(), 1);
        assert!(
            matches!(
                &result.diagnostics[0],
                crate::agents::RuntimeDiagnostic::TypeMismatch { message }
                    if message.contains("Verdict") && message.contains("Report")
            ),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn the_declaration_head_cannot_be_redefined_or_rebound() {
        assert!(parse("(~ _ (a b c) a)").is_err());
        assert!(parse("(= _ \"x\" _)").is_err());
    }

    // ── objects ──────────────────────────────────────────────────────────

    #[test]
    fn an_untyped_program_never_reports_anything() {
        assert!(check(r#"(-> "a" "b")"#).is_empty());
        assert!(check(r#"(-> (-> "a" "b") "c")"#).is_empty());
        assert!(check(r#"([judge] "a" "b")"#).is_empty());
    }

    #[test]
    fn a_matching_composition_reports_nothing() {
        let source = r#"
          ((_ f Number Verdict)
           (_ g Verdict Report)
           (~ f (x) "f")
           (~ g (x) "g")
           (-> (f 1) (g 2)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_mismatched_composition_is_reported_once_not_once_per_site() {
        let source = r#"
          ((_ f Number Verdict)
           (_ g Report Summary)
           (~ f (x) "f")
           (~ g (x) "g")
           (-> (f 1) (g 2)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Verdict"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn one_root_cause_does_not_cascade_into_every_stage_after_it() {
        // Without an error object, the bad boundary between `f` and `g`
        // would poison `g`→`h` and `h`→`k` too, and one mistake would read
        // as four. `Object::Error` unifies silently, so it reports once.
        let source = r#"
          ((_ f A B) (_ g X C) (_ h C D) (_ k D E)
           (~ f (x) "f") (~ g (x) "g") (~ h (x) "h") (~ k (x) "k")
           (-> (f 1) (g 2) (h 3) (k 4)))
        "#;
        assert_eq!(check(source).len(), 1, "{:?}", check(source));
    }

    #[test]
    fn a_declared_macros_own_promise_is_not_falsely_broken_by_an_undeclared_wrapper() {
        let source = r#"
          ((_ step Built Measurement)
           (_ f Built Verdict)
           (~ step (x) "s")
           (~ f (built) (-> (step built) (wrap "judge")))
           (f 1))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_mismatch_inside_a_quoted_macro_body_is_reported() {
        let source = r#"
          ((_ f Number Verdict)
           (_ g Verdict Report)
           (_ h Number Report)
           (~ f (x) '"f")
           (~ g () '"g")
           (~ h (x) '(-> (f ,x) (g))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));

        let mismatched = r#"
          ((_ f Number Verdict)
           (_ g Report Summary)
           (_ h Number Summary)
           (~ f (x) '"f")
           (~ g () '"g")
           (~ h (x) '(-> (f ,x) (g))))
        "#;
        let diagnostics = check(mismatched);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Verdict"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn a_quoted_bodys_own_codomain_is_checked_against_its_declaration() {
        let source = r#"
          ((_ g Verdict Report)
           (_ f Number Report)
           (~ g () '"g")
           (~ f (x) '(g)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));

        let source = r#"
          ((_ g Verdict Report)
           (_ f Number Summary)
           (~ g () '"g")
           (~ f (x) '(g)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Summary"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn percent_is_a_coproducts_case_analysis() {
        let matching = r#"
          ((_ yes X Verdict) (_ no X Verdict)
           (~ yes (x) '"y") (~ no (x) '"n")
           (~ h (v) '(% ,v (yes v) (no v))))
        "#;
        assert!(check(matching).is_empty(), "{:?}", check(matching));

        let mismatched_codomain = r#"
          ((_ yes X Verdict) (_ no X Report)
           (~ yes (x) '"y") (~ no (x) '"n")
           (~ h (v) '(% ,v (yes v) (no v))))
        "#;
        let diagnostics = check(mismatched_codomain);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("`%`"), "{diagnostics:?}");

        let mismatched_domain = r#"
          ((_ yes X Verdict) (_ no Y Verdict)
           (~ yes (x) '"y") (~ no (x) '"n")
           (~ h (v) '(% ,v (yes v) (no v))))
        "#;
        let diagnostics = check(mismatched_domain);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains('X'), "{diagnostics:?}");
        assert!(diagnostics[0].contains('Y'), "{diagnostics:?}");
    }

    #[test]
    fn percent_with_an_undeclared_branch_reports_nothing() {
        let source = r#"
          ((_ yes X Verdict)
           (~ yes (x) '"y")
           (~ h (v) '(% ,v (yes v) (log v))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_three_stage_chain_checks_every_boundary() {
        let good = r#"
          ((_ f A B) (_ g B C) (_ h C D)
           (~ f (x) "f") (~ g (x) "g") (~ h (x) "h")
           (-> (f 1) (g 2) (h 3)))
        "#;
        assert!(check(good).is_empty(), "{:?}", check(good));

        let bad = r#"
          ((_ f A B) (_ g X C) (_ h C D)
           (~ f (x) "f") (~ g (x) "g") (~ h (x) "h")
           (-> (f 1) (g 2) (h 3)))
        "#;
        assert_eq!(check(bad).len(), 1);
    }

    #[test]
    fn backflow_checks_in_its_own_argument_order() {
        let mismatched = r#"
          ((_ f A B) (_ g X C)
           (~ f (x) "f") (~ g (x) "g")
           (<- (g 2) (f 1)))
        "#;
        assert_eq!(check(mismatched).len(), 1);

        let matched = r#"
          ((_ f A B) (_ g B C)
           (~ f (x) "f") (~ g (x) "g")
           (<- (g 2) (f 1)))
        "#;
        assert!(check(matched).is_empty(), "{:?}", check(matched));
    }

    #[test]
    fn the_identity_composes_with_anything_on_either_side() {
        let source = r#"
          ((_ f A B)
           (~ f (x) "f")
           (-> (f 1) (.)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));

        let other_side = r#"
          ((_ f A B)
           (~ f (x) "f")
           (-> (.) (f 1)))
        "#;
        assert!(check(other_side).is_empty(), "{:?}", check(other_side));
    }

    #[test]
    fn a_product_mediator_checks_each_branch_against_its_factor() {
        let good = r#"
          ((_ left Number A)
           (_ right Number B)
           (_ merge ([pair] A B) X)
           (~ left (x) "l") (~ right (x) "r")
           ([merge] (left 1) (right 2)))
        "#;
        assert!(check(good).is_empty(), "{:?}", check(good));

        let bad = r#"
          ((_ left Number A)
           (_ right Number Q)
           (_ merge ([pair] A B) X)
           (~ left (x) "l") (~ right (x) "r")
           ([merge] (left 1) (right 2)))
        "#;
        assert_eq!(check(bad).len(), 1);
    }

    #[test]
    fn a_call_headed_mediator_is_checked_the_same_way_a_symbol_mediator_is() {
        let good = r#"
          ((_ left Number A) (_ right Number B) (_ synth ([pair] A B) X)
           (~ left (x) "l") (~ right (x) "r") (~ synth () "s")
           ([(synth)] (left 1) (right 2)))
        "#;
        assert!(check(good).is_empty(), "{:?}", check(good));

        let bad = r#"
          ((_ left Number A) (_ right Number Q) (_ synth ([pair] A B) X)
           (~ left (x) "l") (~ right (x) "r") (~ synth () "s")
           ([(synth)] (left 1) (right 2)))
        "#;
        assert_eq!(check(bad).len(), 1);
    }

    #[test]
    fn a_product_mediator_reports_an_arity_mismatch() {
        let source = r#"
          ((_ merge ([pair] A B) X)
           ([merge] "one"))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].contains('2'), "{diagnostics:?}");
        assert!(diagnostics[0].contains('1'), "{diagnostics:?}");
    }

    #[test]
    fn a_definition_that_cannot_deliver_its_own_declared_codomain_is_reported() {
        let source = r#"
          ((_ f A B) (_ h X Y)
           (~ h (x) "h")
           (~ f (x) (h 1)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains('B'), "{diagnostics:?}");
        assert!(diagnostics[0].contains('Y'), "{diagnostics:?}");
    }

    #[test]
    fn a_definition_that_delivers_its_declared_codomain_is_silent() {
        let source = r#"
          ((_ f A B) (_ h X B)
           (~ h (x) "h")
           (~ f (x) (h 1)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_mistyped_arrow_nested_inside_an_untyped_wrapper_is_still_found() {
        let source = r#"
          ((_ f A B) (_ g X C)
           (~ f (x) "f") (~ g (x) "g")
           (+ "context" (-> (f 1) (g 2))))
        "#;
        assert_eq!(check(source).len(), 1);
    }

    #[test]
    fn a_higher_order_domain_is_parsed_and_checked() {
        let source = r#"
          ((_ apply-twice (-> A A) A)
           (_ step A A)
           (~ step (x) "step")
           (~ apply-twice (worker) "applied"))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_tagged_product_composes_with_a_matching_tagged_consumer() {
        let source = r#"
          ((_ classify Incident ([Escalation] Severity Owner))
           (_ route ([Escalation] Severity Owner) Plan)
           (~ classify (x) "c")
           (~ route (x) "r")
           (-> (classify 1) (route 2)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_squares_declared_codomain_is_checked_against_the_next_stage() {
        let source = r#"
          ((_ gather-a Repo Diff)
           (_ gather-b Repo TestReport)
           (_ synth ([Findings] Diff TestReport) Assessment)
           (_ decide Report Verdict)
           (~ gather-a (x) "a")
           (~ gather-b (x) "b")
           (~ synth () "s")
           (~ decide () "d")
           (-> ([(synth)] (gather-a 1) (gather-b 1)) (decide)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Assessment"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn a_square_whose_declared_codomain_matches_the_next_stage_is_silent() {
        let source = r#"
          ((_ gather-a Repo Diff)
           (_ gather-b Repo TestReport)
           (_ synth ([Findings] Diff TestReport) Assessment)
           (_ decide Assessment Verdict)
           (~ gather-a (x) "a")
           (~ gather-b (x) "b")
           (~ synth () "s")
           (~ decide () "d")
           (-> ([(synth)] (gather-a 1) (gather-b 1)) (decide)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_tagged_product_does_not_compose_with_a_differently_tagged_consumer() {
        let source = r#"
          ((_ classify Incident ([Escalation] Severity Owner))
           (_ route ([Bundle] Severity Owner) Plan)
           (~ classify (x) "c")
           (~ route (x) "r")
           (-> (classify 1) (route 2)))
        "#;
        assert_eq!(check(source).len(), 1);
    }

    #[test]
    fn a_tagged_type_composes_only_with_the_same_tag() {
        let source = r#"
          ((_ f X (* Verified A))
           (_ g A Y)
           (~ f (x) "f") (~ g (x) "g")
           (-> (f 1) (g 2)))
        "#;
        assert_eq!(check(source).len(), 1);

        let matched = r#"
          ((_ f X (* Verified A))
           (_ g (* Verified A) Y)
           (~ f (x) "f") (~ g (x) "g")
           (-> (f 1) (g 2)))
        "#;
        assert!(check(matched).is_empty(), "{:?}", check(matched));
    }

    #[test]
    fn a_deeply_nested_type_expression_is_read_correctly() {
        let source = r#"
          ((_ f (-> A ([Pair] B (* Marked C))) D)
           (~ f (worker) "f"))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));

        let matching = r#"
          ((_ f (-> A ([Pair] B (* Marked C))) D)
           (_ produce Number (-> A ([Pair] B (* Marked C))))
           (~ f (worker) "f") (~ produce (x) "p")
           (-> (produce 1) (f 2)))
        "#;
        assert!(check(matching).is_empty(), "{:?}", check(matching));

        let mismatched_leaf = r#"
          ((_ f (-> A ([Pair] B (* Marked C))) D)
           (_ produce Number (-> A ([Pair] B (* Different C))))
           (~ f (worker) "f") (~ produce (x) "p")
           (-> (produce 1) (f 2)))
        "#;
        assert_eq!(check(mismatched_leaf).len(), 1);
    }

    const ARBITRATE_SIGNATURE: &str = r"
      (_ arbitrate
         ([Panel]
           (-> Evidence (* PeerReviewed ([Finding] Claim Confidence)))
           (-> Evidence (* PeerReviewed ([Finding] Claim Confidence)))
           (* Certified ([Verdict] Ruling Rationale)))
         (* Notarized ([Receipt] Signature Timestamp)))
    ";

    #[test]
    fn a_hypercomplex_signature_parses_and_a_matching_call_typechecks() {
        let source = format!(
            r#"
              ({ARBITRATE_SIGNATURE}
               (_ review Evidence (* PeerReviewed ([Finding] Claim Confidence)))
               (_ pre-certify Evidence (* Certified ([Verdict] Ruling Rationale)))
               (~ review (e) "review") (~ pre-certify (e) "certify") (~ arbitrate (panel) "rule")
               ([(arbitrate)] review review (pre-certify 3)))
            "#
        );
        assert!(check(&source).is_empty(), "{:?}", check(&source));
    }

    #[test]
    fn a_mismatch_five_levels_deep_inside_a_hypercomplex_signature_is_still_caught() {
        let source = format!(
            r#"
              ({ARBITRATE_SIGNATURE}
               (_ review Evidence (* PeerReviewed ([Finding] Claim Confidence)))
               (_ review-alt Evidence (* PeerReviewed ([Finding] Claim Certainty)))
               (_ pre-certify Evidence (* Certified ([Verdict] Ruling Rationale)))
               (~ review (e) "review") (~ review-alt (e) "review")
               (~ pre-certify (e) "certify") (~ arbitrate (panel) "rule")
               ([(arbitrate)] review review-alt (pre-certify 3)))
            "#
        );
        let diagnostics = check(&source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Confidence"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Certainty"), "{diagnostics:?}");
    }

    // ── generics ─────────────────────────────────────────────────────────

    #[test]
    fn a_generic_declaration_is_reused_at_two_different_concrete_types() {
        let source = r#"
          ((_ echo (? A) (? A))
           (_ produce-number X Number)
           (_ produce-report Y Report)
           (~ echo (x) x)
           (~ produce-number (x) "n")
           (~ produce-report (x) "r")
           (echo (produce-number 1))
           (echo (produce-report 1)))
        "#;
        // Written `(echo …)` and not `(-> … (echo))`. A macro's parameter
        // is filled by an ARGUMENT; what an arrow routes in is the other
        // channel, reaching the prompts inside the body. So a
        // one-parameter macro called with no arguments is an
        // `ArityMismatch` the evaluator refuses — which is what these
        // tests used to be written on top of, asserting a clean type
        // check for a program that could never run.
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_generic_declaration_still_catches_a_genuine_mismatch() {
        let source = r#"
          ((_ echo (? A) (? A))
           (_ produce-number X Number)
           (_ want-report Report Summary)
           (~ echo (x) x)
           (~ produce-number (x) "n")
           (~ want-report (x) "w")
           (-> (echo (produce-number 1)) (want-report 2)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Number"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn two_declarations_using_the_same_letter_do_not_share_a_variable() {
        let source = r#"
          ((_ echo (? A) (? A))
           (_ mirror (? A) (? A))
           (_ produce-number X Number)
           (_ want-report Report Summary)
           (~ echo (x) x) (~ mirror (x) x)
           (~ produce-number (x) "n") (~ want-report (x) "w")
           (echo (produce-number 1))
           (~ downstream (r) (mirror (want-report r))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_plain_call_with_one_argument_is_checked_against_the_declared_domain() {
        let good = r#"
          ((_ f Number Verdict)
           (_ produce X Number)
           (~ f (x) "f") (~ produce (x) "p")
           (f (produce 1)))
        "#;
        assert!(check(good).is_empty(), "{:?}", check(good));

        let bad = r#"
          ((_ f Number Verdict)
           (_ produce X Report)
           (~ f (x) "f") (~ produce (x) "p")
           (f (produce 1)))
        "#;
        let diagnostics = check(bad);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Number"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
    }

    #[test]
    fn an_undeclared_macro_is_inferred_and_checked_by_composition() {
        let good = r#"
          ((_ g Verdict Report)
           (~ g (x) "g")
           (~ f (x) (g x))
           (_ h Report Summary)
           (~ h (x) "h")
           (-> (f 1) (h 2)))
        "#;
        assert!(check(good).is_empty(), "{:?}", check(good));

        let bad = r#"
          ((_ g Verdict Report)
           (~ g (x) "g")
           (~ f (x) (g x))
           (_ h Different Summary)
           (~ h (x) "h")
           (-> (f 1) (h 2)))
        "#;
        let diagnostics = check(bad);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Report"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Different"), "{diagnostics:?}");
    }

    #[test]
    fn an_inferred_signature_is_reported_and_marked_as_inferred() {
        let source = r#"
          ((_ g Verdict Report)
           (~ g (x) "g")
           (~ f (x) (g x)))
        "#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.types["f"].codomain, Object::Named("Report".into()));
        assert!(!solved.declared.contains("f"));
        assert!(solved.declared.contains("g"));
        assert!(
            solved.label("f").unwrap().contains('?'),
            "{:?}",
            solved.label("f")
        );
    }

    #[test]
    fn callees_are_solved_before_callers_regardless_of_source_order() {
        // `f` is defined BEFORE `g` here, and uses it. A single-pass
        // checker would bind `f`'s variables from the call site rather
        // than from `g`'s own declaration; dependency ordering solves `g`
        // first either way.
        let source = r#"
          ((~ f (x) (g x))
           (_ g Verdict Report)
           (~ g (x) "g"))
        "#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.types["f"].codomain, Object::Named("Report".into()));
    }

    #[test]
    fn a_recursive_macro_terminates_and_costs_what_it_can_prove() {
        // Self-reference contributes nothing to the floor — sound, since a
        // floor may under-count but must never over-count — and the solver
        // must not loop.
        let source = r#"((~ loop (x) (-> "a" (loop x))) (loop 1))"#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert_eq!(solved.costs["loop"].fires, 1);
        assert!(solved.diagnostics.is_empty(), "{:?}", solved.diagnostics);
    }

    // ── coproducts ───────────────────────────────────────────────────────

    #[test]
    fn a_coproduct_domain_parses_and_an_exhaustive_dispatch_is_silent() {
        let source = r#"
          ((_ dispatch (.. (* Click A) (* Key B) (* Resize C)) Reply)
           (_ handle-click X Reply) (_ handle-key X Reply) (_ handle-resize X Reply)
           (~ handle-click (x) "c") (~ handle-key (x) "k") (~ handle-resize (x) "r")
           (~ dispatch (e)
             (% (is-click)
                (handle-click 1)
                (% (is-key) (handle-key 1) (handle-resize 1)))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_predicate_tree_does_not_claim_tag_exhaustiveness() {
        let source = r#"
          ((_ dispatch (.. (* Click A) (* Key B) (* Resize C)) Reply)
           (_ handle-click X Reply) (_ handle-key X Reply)
           (~ handle-click (x) "c") (~ handle-key (x) "k")
           (~ dispatch (e) (% (is-click) (handle-click 1) (handle-key 1))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_body_that_is_not_a_percent_tree_is_not_checked_for_exhaustiveness() {
        let source = r#"
          ((_ f (.. (* Click A) (* Key B)) Reply)
           (~ f (e) "just answer plainly"))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    // ── kinds ────────────────────────────────────────────────────────────

    #[test]
    fn a_tag_used_at_two_arities_is_a_kind_mismatch() {
        let source = r#"
          ((_ f X ([Pair] A B))
           (_ g ([Pair] A B C) Y))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("kind mismatch"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Pair"), "{diagnostics:?}");
    }

    #[test]
    fn a_tag_used_as_both_a_product_and_a_marker_is_a_kind_mismatch() {
        let source = r#"
          ((_ f X ([Wrap] A B))
           (_ g (* Wrap A) Y))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("kind mismatch"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("Wrap"), "{diagnostics:?}");
    }

    #[test]
    fn a_tag_used_consistently_reports_nothing() {
        let source = r#"
          ((_ f X ([Pair] A B))
           (_ g ([Pair] A B) Y)
           (_ h (* Marked A) (* Marked B)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    // ── type aliases ─────────────────────────────────────────────────────

    #[test]
    fn an_alias_and_the_type_it_names_are_the_same_object() {
        // Transparent, not nominal: a macro declared over the alias
        // composes with one declared over the written-out type, in either
        // direction, because they ARE the same object.
        let source = r#"
          ((_ CodedCase (* Coded ([Case] Narrative Term)))
           (_ produce Report CodedCase)
           (_ consume (* Coded ([Case] Narrative Term)) Verdict)
           (~ produce (r) '(-> ,r "p")) (~ consume (c) '(-> ,c "c"))
           (-> (produce 1) (consume 2)))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn an_alias_still_catches_a_genuine_mismatch_and_names_itself() {
        // The point of naming a type is that the diagnostic uses the name:
        // unfolding four levels of a type the caller deliberately gave a
        // name to is exactly what a reader does not need.
        let source = r#"
          ((_ CodedCase   (* Coded ([Case] Narrative Term)))
           (_ ScoredCause (* Scored ([Causality] Score Rationale)))
           (_ produce Report CodedCase)
           (_ consume ScoredCause Verdict)
           (~ produce (r) '(-> ,r "p")) (~ consume (c) '(-> ,c "c"))
           (-> (produce 1) (consume 2)))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("ScoredCause"), "{diagnostics:?}");
        assert!(diagnostics[0].contains("CodedCase"), "{diagnostics:?}");
        assert!(!diagnostics[0].contains("Causality"), "{diagnostics:?}");
    }

    #[test]
    fn an_alias_may_name_an_arrow_and_nest_inside_another_alias() {
        let source = r#"
          ((_ CodedCase   (* Coded ([Case] Narrative Term)))
           (_ ScoredCause (* Scored ([Causality] Score Rationale)))
           (_ Method      (-> CodedCase ScoredCause))
           (_ naranjo CodedCase ScoredCause)
           (_ adjudicate ([Assessment] Method CodedCase) ScoredCause)
           (~ naranjo (c) '(-> ,c "n"))
           (~ adjudicate (p) '(-> ,p "a"))
           (~ assess (c) '([(adjudicate)] naranjo (fetch ,c))))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));

        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        // Rendered back in the caller's own vocabulary, at every depth.
        assert_eq!(
            solved.label("adjudicate").unwrap(),
            "adjudicate : Assessment\u{27e8}Method, CodedCase\u{27e9} \u{2192} ScoredCause  \u{b7}  1 call"
        );
    }

    #[test]
    fn a_recursive_alias_is_refused_rather_than_expanded_forever() {
        let source = r#"
          ((_ Loop (* Wrap Loop))
           (_ f Loop Verdict)
           (~ f (x) "f"))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(
            diagnostics[0].contains("recursive type alias"),
            "{diagnostics:?}"
        );
        assert!(diagnostics[0].contains("Loop"), "{diagnostics:?}");
    }

    #[test]
    fn a_two_operand_declaration_is_an_alias_and_never_a_signature() {
        // `(_ Name TYPE)` must not be read as a macro named `Name`
        // consuming `TYPE`; arity is the whole disambiguation.
        let expr = parse("((_ CodedCase (* Coded Case)) (~ CodedCase (x) \"x\"))").unwrap();
        let solved = solve(&expr);
        assert!(
            !solved.declared.contains("CodedCase"),
            "{:?}",
            solved.declared
        );
        assert!(solved.diagnostics.is_empty(), "{:?}", solved.diagnostics);
    }

    #[test]
    fn an_alias_carries_a_generic_variable_through() {
        // `Boxed`'s own `(? A)` shares the scope of the declaration that
        // expands it, so `wrap : ?a -> Box ?a` ties its two halves the way
        // the caller meant.
        let source = r#"
          ((_ Boxed (* Box (? A)))
           (_ wrap (? A) Boxed)
           (~ wrap (x) '(-> ,x "box it")))
        "#;
        assert!(check(source).is_empty(), "{:?}", check(source));
    }

    #[test]
    fn a_body_that_merely_returns_its_argument_cannot_claim_to_have_wrapped_it() {
        // The dual of the test above, and a real lie the checker catches
        // only once a parameter is bound to its macro's own domain: `wrap`
        // answers exactly what it was handed, so `?a -> Box ?a` cannot
        // hold — no substitution makes `?a` equal `Box ?a`, which is what
        // the occurs check is for.
        let source = r#"
          ((_ Boxed (* Box (? A)))
           (_ wrap (? A) Boxed)
           (~ wrap (x) x))
        "#;
        let diagnostics = check(source);
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert!(diagnostics[0].contains("Box"), "{diagnostics:?}");
    }

    #[test]
    fn a_macros_own_domain_is_inferred_from_how_its_parameter_is_used() {
        // Before a parameter was bound to its macro's domain, both of
        // these solved only their codomain and left the domain an
        // unconstrained variable — "inference" that inferred half a type.
        let source = r#"
          ((_ g Verdict Report)
           (~ g (x) '(-> ,x "g"))
           (~ f (x) '(g ,x))
           (_ a Alpha Beta) (_ b Beta Gamma)
           (~ a (x) '(-> ,x "a")) (~ b (x) '(-> ,x "b"))
           (~ h (x) '(-> (a ,x) (b ,x))))
        "#;
        let expr = parse(source).unwrap();
        let solved = solve(&expr);
        assert!(solved.diagnostics.is_empty(), "{:?}", solved.diagnostics);
        assert_eq!(solved.types["f"].domain, Object::Named("Verdict".into()));
        assert_eq!(solved.types["f"].codomain, Object::Named("Report".into()));
        assert_eq!(solved.types["h"].domain, Object::Named("Alpha".into()));
        assert_eq!(solved.types["h"].codomain, Object::Named("Gamma".into()));
    }
}
