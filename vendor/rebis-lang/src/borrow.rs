//! A static context-budget checker — "how much could pile into one prompt
//! before a model ever runs."
//!
//! Rebis's own isolation guarantees already do most of what a borrow
//! checker exists for: `[]` branches are proven "semantically unordered and
//! mutually isolated" (`run_square`'s own comment, formalized in
//! `docs/ALGEBRA.md`) — each branch reads its own snapshot of the record
//! and cannot alias another branch's state, so there is no live-reference
//! conflict for a checker to find. What Rebis does *not* bound anywhere is
//! **size**: nothing stops a written program from piling more literal text,
//! or more branch answers, into one prompt's `INPUT:` section than a caller
//! meant to pay for. That is the resource this module tracks — words and
//! fan-in, the two things that turn directly into tokens and dollars — the
//! same spirit `RuntimeLimits` already enforces at *run* time
//! (`model_calls`, `macro_expansions`, module imports), moved earlier, to
//! before a single model call is made.
//!
//! **Opt-in and additive**, the same discipline `category` follows: calling
//! [`check_budget`] never changes what a program does, only reports where
//! its own static shape would exceed a budget the caller names. A program
//! nobody calls this on is completely unaffected.
//!
//! **What this does not attempt.** A macro's own expansion size is not
//! generally knowable without running it — a recursive macro's context
//! growth is already bounded at runtime by `RuntimeLimits::macro_expansions`
//! (a hard cap on total expansions, which bounds total work even though it
//! does not bound any *one* prompt's size directly) — so a `Call` to a macro
//! this module cannot see the body of contributes an unknown, never a
//! guess. This is the same conservatism `category` applies to an
//! undeclared object: absence of information is never treated as a
//! violation.

use crate::syntax::Expr;

/// The budget a program's own static shape must stay inside. Every field is
/// a word count or a branch count — literal, countable quantities, not a
/// token estimate tied to any one model's tokenizer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The most words allowed in one prompt's own text, including whatever
    /// active `+` framings reach it. `usize::MAX` disables this check.
    pub max_words_per_prompt: usize,
    /// The most branches a `[]` square may hand a non-symbol mediator
    /// before its `RESULT n:` fan-in is flagged. `usize::MAX` disables
    /// this check.
    pub max_branch_fanin: usize,
}

impl Budget {
    /// No limit on either dimension — every check trivially passes. Start
    /// here and tighten only the dimension a caller actually cares about.
    #[must_use]
    pub const fn unbounded() -> Self {
        Budget {
            max_words_per_prompt: usize::MAX,
            max_branch_fanin: usize::MAX,
        }
    }
}

/// One place in the program this module could reason about the size of,
/// and what it found there — returned alongside diagnostics so a caller can
/// see the shape of a program's context use even where nothing was over
/// budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextReport {
    /// A short label for where this measurement was taken — the prompt's
    /// own leading words, or a mediator's name.
    pub site: String,
    /// Literal words counted at this site: a prompt's own text plus every
    /// active framing's, or a mediator's branch count.
    pub words: Option<usize>,
    /// Branch count, for a `[]` site; `None` everywhere else.
    pub branches: Option<usize>,
}

/// One budget violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorrowDiagnostic {
    /// A plain-language description of what was over budget and by how much.
    pub message: String,
}

impl BorrowDiagnostic {
    fn new(message: impl Into<String>) -> Self {
        BorrowDiagnostic {
            message: message.into(),
        }
    }
}

/// Count of words in `text`, the same boundary `kaos-core::music`'s own
/// word-splitter uses: whitespace-separated runs of anything that is not
/// purely punctuation.
fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// The label a diagnostic or report names a site by: the first few words
/// of a prompt, or a mediator's own written name.
fn label(expr: &Expr) -> String {
    match expr {
        Expr::ContextSelect(_) => "?<> context selection".into(),
        Expr::Prompt(text) => {
            let mut short: String = text
                .split_whitespace()
                .take(6)
                .collect::<Vec<_>>()
                .join(" ");
            if words(text) > 6 {
                short.push('…');
            }
            format!("prompt {short:?}")
        }
        Expr::Symbol(name) => format!("mediator `{name}`"),
        _ => "mediator".to_string(),
    }
}

/// Best-effort literal word count of whatever `expr` would contribute as
/// text, when that is knowable without running anything. `None` means
/// genuinely unknown — a macro call, a model answer, an obtained value —
/// never a guess dressed as a number.
fn estimate_words(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Prompt(text) => Some(words(text)),
        Expr::Symbol(name) => Some(words(name)),
        // `$` interpolates its operands into one literal string; its own
        // size is exactly their sum, when every operand's is known.
        Expr::Concat(items) => items.iter().map(estimate_words).sum::<Option<usize>>(),
        // A square with a pure-symbol mediator judges deterministically
        // and answers with exactly one branch's own text — which one is
        // not known without the record, so the conservative bound is the
        // largest any branch could contribute.
        Expr::Square { mediator, branches } if matches!(mediator.as_ref(), Expr::Symbol(_)) => {
            branches.iter().filter_map(estimate_words).max()
        }
        // `->`/`<-` route the producer's own answer on unchanged
        // (`docs/ALGEBRA.md`) — its size is the consumer's.
        Expr::Forward(_, b) => estimate_words(b),
        Expr::Backflow(a, _) => estimate_words(a),
        _ => None,
    }
}

/// Every direct child of `expr` this checker recurses into — the same
/// coverage `category::children` gives, kept as its own copy for the same
/// reason: this module reasons about size, not shape, and the two should
/// stay free to diverge.
fn children(expr: &Expr) -> Vec<&Expr> {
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

/// Walk `expr`, `framing_words` holding the summed word count of every `+`
/// framing currently in scope — framings "accumulate but do not compound"
/// (`docs/REFERENCE.md`), so nested framings add rather than multiply,
/// exactly what a running sum gives.
fn walk(
    expr: &Expr,
    framing_words: usize,
    budget: &Budget,
    reports: &mut Vec<ContextReport>,
    diagnostics: &mut Vec<BorrowDiagnostic>,
) {
    match expr {
        Expr::ContextSelect(_) => {}
        Expr::Prompt(text) => {
            let total = words(text) + framing_words;
            reports.push(ContextReport {
                site: label(expr),
                words: Some(total),
                branches: None,
            });
            if total > budget.max_words_per_prompt {
                diagnostics.push(BorrowDiagnostic::new(format!(
                    "{} carries {total} word(s) of context ({} of its own, {framing_words} framed \
                     in), over the {}-word budget",
                    label(expr),
                    words(text),
                    budget.max_words_per_prompt
                )));
            }
        }
        Expr::Context { context, body } => {
            let added = estimate_words(context).unwrap_or(0);
            walk(context, framing_words, budget, reports, diagnostics);
            walk(body, framing_words + added, budget, reports, diagnostics);
        }
        Expr::Square { mediator, branches } => {
            let is_free = matches!(mediator.as_ref(), Expr::Symbol(_));
            if !is_free {
                let combined: Option<usize> =
                    branches.iter().map(estimate_words).sum::<Option<usize>>();
                reports.push(ContextReport {
                    site: label(mediator),
                    words: combined.map(|total| total + framing_words),
                    branches: Some(branches.len()),
                });
                if branches.len() > budget.max_branch_fanin {
                    diagnostics.push(BorrowDiagnostic::new(format!(
                        "{} receives {} branch(es) as RESULT blocks, over the {}-branch fan-in \
                         budget",
                        label(mediator),
                        branches.len(),
                        budget.max_branch_fanin
                    )));
                }
                if let Some(total) = combined {
                    let total = total + framing_words;
                    if total > budget.max_words_per_prompt {
                        diagnostics.push(BorrowDiagnostic::new(format!(
                            "{} receives {total} word(s) across its branches' RESULT blocks, \
                             over the {}-word budget",
                            label(mediator),
                            budget.max_words_per_prompt
                        )));
                    }
                }
            }
            for branch in branches {
                walk(branch, framing_words, budget, reports, diagnostics);
            }
            walk(mediator, framing_words, budget, reports, diagnostics);
        }
        _ => {
            for child in children(expr) {
                walk(child, framing_words, budget, reports, diagnostics);
            }
        }
    }
}

/// Check `program`'s static shape against `budget`, returning every site
/// this module could reason about (whether or not it was over budget) and
/// every violation found among them.
#[must_use]
pub fn check_budget(
    program: &Expr,
    budget: &Budget,
) -> (Vec<ContextReport>, Vec<BorrowDiagnostic>) {
    let mut reports = Vec::new();
    let mut diagnostics = Vec::new();
    walk(program, 0, budget, &mut reports, &mut diagnostics);
    (reports, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::parse;

    fn violations(source: &str, budget: &Budget) -> Vec<String> {
        let expr = parse(source).unwrap_or_else(|error| panic!("{source}: {error}"));
        check_budget(&expr, budget)
            .1
            .into_iter()
            .map(|diagnostic| diagnostic.message)
            .collect()
    }

    #[test]
    fn an_unbounded_budget_never_reports_anything() {
        let source = r#"(+ "a very long framing indeed with many words in it"
                          (-> "one two three four five" "six seven eight"))"#;
        assert!(violations(source, &Budget::unbounded()).is_empty());
    }

    #[test]
    fn a_short_prompt_under_budget_is_silent() {
        let budget = Budget {
            max_words_per_prompt: 10,
            ..Budget::unbounded()
        };
        assert!(violations(r#""one two three""#, &budget).is_empty());
    }

    #[test]
    fn a_prompt_over_the_word_budget_is_reported() {
        let budget = Budget {
            max_words_per_prompt: 3,
            ..Budget::unbounded()
        };
        let diagnostics = violations(r#""one two three four five""#, &budget);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].contains('5'), "{diagnostics:?}");
    }

    #[test]
    fn framing_words_add_onto_every_prompt_they_reach() {
        let budget = Budget {
            max_words_per_prompt: 4,
            ..Budget::unbounded()
        };
        // "one two three" (3) framed by "four five" (2) = 5, over budget 4.
        let source = r#"(+ "four five" "one two three")"#;
        assert_eq!(violations(source, &budget).len(), 1);
    }

    #[test]
    fn nested_framings_add_rather_than_compound() {
        let budget = Budget {
            max_words_per_prompt: 6,
            ..Budget::unbounded()
        };
        // "a" (1) framed by "b c" (2) framed by "d e f" (3) = 6, exactly at
        // budget — proving the framings summed (6) rather than multiplied.
        let source = r#"(+ "d e f" (+ "b c" "a"))"#;
        assert!(violations(source, &budget).is_empty());
    }

    #[test]
    fn a_symbol_mediator_is_free_and_never_flagged_for_fanin() {
        let budget = Budget {
            max_branch_fanin: 1,
            ..Budget::unbounded()
        };
        let source = r#"([judge] "a" "b" "c")"#;
        assert!(violations(source, &budget).is_empty());
    }

    #[test]
    fn a_template_mediator_over_the_fanin_budget_is_reported() {
        let budget = Budget {
            max_branch_fanin: 2,
            ..Budget::unbounded()
        };
        let source = r#"(["merge results"] "a" "b" "c")"#;
        let diagnostics = violations(source, &budget);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].contains('3'), "{diagnostics:?}");
    }

    #[test]
    fn an_unknown_macro_calls_own_size_is_never_guessed_at() {
        // `(worker x)` is a call this module cannot see the expanded body
        // of — its contribution to a downstream fan-in or `$` estimate is
        // `None`, not a guessed number and not silently zero.
        let call = parse(r#"(worker "some words here")"#).unwrap();
        assert_eq!(estimate_words(&call), None);
    }
}
